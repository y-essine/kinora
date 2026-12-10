//! The per-user socket of the social layer (docs/social.md, "Realtime"): every device a user has
//! connected gets that user's events (messages, reads, follows, friends' listening, unread counts).
//! Nothing is stored here: a device that was away refetches over HTTP when it reconnects.
//!
//! Client to server: {"t":"hello","token":"<access>"} first (or `?token=` on the URL, like the
//! sessions socket), then {"t":"ping"} every 25 s. Server to client: {"t":"ready","user":id} once
//! signed in, {"t":"pong"}, and the events of social.rs and messages.rs.

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use axum::{
    Router,
    extract::{
        Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::get,
};
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::{
    AppState,
    auth::check_access,
    error::{ApiError, ApiResult},
};

/// Events waiting for one slow device; past that it is dropped and reconnects.
const BACKLOG: usize = 128;
const HELLO_WITHIN: Duration = Duration::from_secs(10);
const SILENCE: Duration = Duration::from_secs(90);

pub fn routes() -> Router<AppState> {
    Router::new().route("/v1/me/socket", get(socket))
}

/// What a user may do only so often (docs/social.md, "Rate limits").
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Limit {
    /// 30 messages a minute.
    Message,
    /// 60 follows, unfollows, blocks and reports an hour.
    Follow,
    /// 60 new conversations an hour.
    Open,
}

impl Limit {
    fn window(self) -> (usize, Duration) {
        match self {
            Limit::Message => (30, Duration::from_secs(60)),
            Limit::Follow | Limit::Open => (60, Duration::from_secs(3600)),
        }
    }
}

/// The connected devices of every user, and the rate-limit windows (both in this process only).
#[derive(Default)]
pub struct Live {
    devices: DashMap<Uuid, Vec<(u64, mpsc::Sender<Arc<str>>)>>,
    next: AtomicU64,
    recent: DashMap<(Uuid, Limit), VecDeque<Instant>>,
}

impl Live {
    /// Sends an event to every device of `user`. A device that is too far behind is dropped
    /// (its socket closes, it reconnects and refetches).
    pub fn send(&self, user: Uuid, event: &Value) {
        let Some(mut devices) = self.devices.get_mut(&user) else {
            return;
        };
        let frame: Arc<str> = event.to_string().into();
        devices.retain(|(_, tx)| tx.try_send(frame.clone()).is_ok());
    }

    pub fn online(&self, user: Uuid) -> bool {
        self.devices.get(&user).is_some_and(|d| !d.is_empty())
    }

    /// Of `users`, the ones with a device connected.
    pub fn online_of(&self, users: &[Uuid]) -> Vec<Uuid> {
        users.iter().copied().filter(|u| self.online(*u)).collect()
    }

    /// Every user with a device connected.
    pub fn everyone(&self) -> Vec<Uuid> {
        self.devices.iter().filter(|e| !e.value().is_empty()).map(|e| *e.key()).collect()
    }

    pub fn sockets(&self) -> usize {
        self.devices.iter().map(|e| e.value().len()).sum()
    }

    fn join(&self, user: Uuid) -> (u64, mpsc::Receiver<Arc<str>>) {
        let (tx, rx) = mpsc::channel(BACKLOG);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.devices.entry(user).or_default().push((id, tx));
        (id, rx)
    }

    fn leave(&self, user: Uuid, id: u64) {
        if let Some(mut d) = self.devices.get_mut(&user) {
            d.retain(|(i, _)| *i != id);
        }
        self.devices.remove_if(&user, |_, d| d.is_empty());
    }

    /// Counts one action; an error when `user` is over the limit (the refused try doesn't count).
    pub fn allow(&self, user: Uuid, limit: Limit) -> ApiResult<()> {
        let (max, window) = limit.window();
        let now = Instant::now();
        let mut seen = self.recent.entry((user, limit)).or_default();
        while seen.front().is_some_and(|t| now.duration_since(*t) >= window) {
            seen.pop_front();
        }
        if seen.len() >= max {
            return Err(ApiError::TooMany);
        }
        seen.push_back(now);
        Ok(())
    }
}

#[derive(Deserialize)]
struct WsAuth {
    token: Option<String>,
}

async fn socket(State(s): State<AppState>, Query(q): Query<WsAuth>, ws: WebSocketUpgrade) -> ApiResult<Response> {
    // A token on the URL signs in at once (and a bad one is refused before the upgrade); without
    // one the first message must be the hello.
    let user = match q.token {
        Some(t) => Some(check_access(&s.cfg.jwt_secret, &t).ok_or(ApiError::Unauthorized)?),
        None => None,
    };
    Ok(ws.max_message_size(16 * 1024).on_upgrade(move |socket| run(s, user, socket)))
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum ClientMsg {
    Hello { token: Option<String> },
    Ping,
}

async fn text(out: &mut (impl SinkExt<Message> + Unpin), v: Value) -> bool {
    out.send(Message::Text(v.to_string().into())).await.is_ok()
}

async fn run(s: AppState, known: Option<Uuid>, socket: WebSocket) {
    let (mut out, mut inc) = socket.split();

    let user = match known {
        Some(u) => u,
        None => {
            let hello = tokio::time::timeout(HELLO_WITHIN, async {
                while let Some(Ok(msg)) = inc.next().await {
                    match msg {
                        Message::Text(t) => return serde_json::from_str::<ClientMsg>(&t).ok(),
                        Message::Close(_) => return None,
                        _ => {}
                    }
                }
                None
            })
            .await
            .ok()
            .flatten();
            let user = match hello {
                Some(ClientMsg::Hello { token: Some(t) }) => check_access(&s.cfg.jwt_secret, &t),
                _ => None,
            };
            let Some(user) = user else {
                let _ = text(&mut out, json!({"t": "error", "message": "unauthorized"})).await;
                let _ = out.close().await;
                return;
            };
            user
        }
    };

    let (id, mut events) = s.live.join(user);
    let (reply, mut replies) = mpsc::channel::<Value>(16);
    let writer = tokio::spawn(async move {
        loop {
            let frame: Message = tokio::select! {
                Some(r) = replies.recv() => Message::Text(r.to_string().into()),
                e = events.recv() => match e {
                    Some(e) => Message::Text(e.to_string().into()),
                    // Dropped by the hub (too slow): close, the device reconnects.
                    None => break,
                },
            };
            if out.send(frame).await.is_err() {
                break;
            }
        }
        let _ = out.close().await;
    });

    let _ = reply.send(json!({"t": "ready", "user": user})).await;
    if let Ok(counts) = crate::messages::unread_of(&s.db, user).await {
        let _ = reply.send(counts.event()).await;
    }

    loop {
        let msg = tokio::select! {
            m = tokio::time::timeout(SILENCE, inc.next()) => match m {
                Ok(Some(Ok(m))) => m,
                _ => break,
            },
            // The writer ended (socket gone, or this device was dropped).
            _ = reply.closed() => break,
        };
        let Message::Text(t) = msg else {
            if matches!(msg, Message::Close(_)) {
                break;
            }
            continue;
        };
        let answer = match serde_json::from_str::<ClientMsg>(&t) {
            Ok(ClientMsg::Ping) => json!({"t": "pong"}),
            // A second hello (a client that sends it whatever the URL): fine.
            Ok(ClientMsg::Hello { .. }) => json!({"t": "ready", "user": user}),
            Err(_) => json!({"t": "error", "message": "unknown message"}),
        };
        if reply.send(answer).await.is_err() {
            break;
        }
    }
    s.live.leave(user, id);
    writer.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_count_per_user_and_kind() {
        let live = Live::default();
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        for _ in 0..30 {
            assert!(live.allow(a, Limit::Message).is_ok());
        }
        assert!(matches!(live.allow(a, Limit::Message), Err(ApiError::TooMany)));
        assert!(live.allow(b, Limit::Message).is_ok());
        assert!(live.allow(a, Limit::Follow).is_ok());
    }

    #[tokio::test]
    async fn every_device_of_a_user_gets_the_event_and_a_stuck_one_is_dropped() {
        let live = Live::default();
        let u = Uuid::new_v4();
        let (one, mut rx1) = live.join(u);
        let (_two, mut rx2) = live.join(u);
        live.send(u, &json!({"t": "x"}));
        assert_eq!(&*rx1.recv().await.unwrap(), r#"{"t":"x"}"#);
        assert_eq!(&*rx2.recv().await.unwrap(), r#"{"t":"x"}"#);
        // The second never reads: once its backlog is full it is dropped, the first keeps going.
        for _ in 0..=BACKLOG {
            live.send(u, &json!({"t": "y"}));
            let _ = rx1.recv().await;
        }
        assert_eq!(live.sockets(), 1);
        live.leave(u, one);
        assert!(!live.online(u));
    }
}
