//! Live sessions. One host, members who joined with a 6-letter code, and an ordered event log
//! relayed over WebSockets. The server never plays anything: the host's engine decides (what plays,
//! where each mix starts, at which server time) and every device carries it out itself.
//!
//! Modes and who may send what:
//! - `remote`: the host's own devices drive one player (members send nothing but chat).
//! - `party`: guests add to the queue, vote and react; the host's phone plays.
//! - `listen`: everyone plays the same mix in sync; guests only chat and react.
//!
//! Protocol (JSON text frames), client to server:
//!   {"t":"hello","after":<seq>}            catch up from <seq> (0 = everything)
//!   {"t":"event","body":{"kind":...,...}}  append an event (checked against the mode)
//!   {"t":"ping","c":<client ms>}           clock sync
//!   {"t":"state","body":{...}}             host only: its playback now (what plays, where, at which
//!                                          server time). Relayed to everyone, never stored: only the
//!                                          newest matters, and it comes every couple of seconds.
//! server to client:
//!   {"t":"welcome","you","host","mode","seq","events":[...],"members":[...],"state":<last state or null>}
//!   {"t":"state","author","body","s":<server ms when relayed>}
//!   {"t":"event","seq","author","body","at"}
//!   {"t":"presence","members":[...]}
//!   {"t":"pong","c":<client ms>,"s":<server ms>}
//!   {"t":"error","message"}

use std::{
    collections::HashMap,
    sync::Arc,
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    response::Response,
    routing::{get, post},
};
use chrono::Utc;
use dashmap::DashMap;
use futures::{SinkExt, StreamExt};
use rand::{Rng, rngs::OsRng};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::{Mutex, broadcast};
use uuid::Uuid;

use crate::{
    AppState,
    auth::{AuthUser, check_access},
    error::{ApiError, ApiResult},
};

pub const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const MAX_EVENT: usize = 16 * 1024;
const CATCH_UP: i64 = 500;
const MAX_STATE: usize = 2 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/sessions", post(create))
        .route("/v1/sessions/join", post(join))
        .route("/v1/sessions/{id}", get(info))
        .route("/v1/sessions/{id}/close", post(close))
        .route("/v1/sessions/{id}/ws", get(socket))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[serde(rename_all = "lowercase")]
#[sqlx(type_name = "text", rename_all = "lowercase")]
pub enum Mode {
    Remote,
    Party,
    Listen,
}

/// Whether a member may append an event of this kind.
pub fn allowed(mode: Mode, is_host: bool, kind: &str) -> bool {
    if is_host {
        return true;
    }
    match mode {
        Mode::Remote => matches!(kind, "chat"),
        Mode::Party => matches!(kind, "queue.add" | "vote" | "chat" | "reaction"),
        Mode::Listen => matches!(kind, "chat" | "reaction"),
    }
}

#[derive(Serialize, Deserialize, Debug, sqlx::FromRow)]
pub struct SessionView {
    pub id: Uuid,
    pub code: String,
    pub mode: Mode,
    pub host: Uuid,
    pub closed: bool,
}

/// Rooms with someone connected, in memory: the next seq and the live fan-out.
#[derive(Default)]
pub struct Hub {
    rooms: DashMap<Uuid, Arc<Room>>,
}

pub struct Room {
    mode: Mode,
    host: Uuid,
    /// The last seq written; held while appending so events keep their order.
    last: Mutex<i64>,
    tx: broadcast::Sender<Arc<str>>,
    /// Connections per user.
    present: DashMap<Uuid, usize>,
    /// The host's newest playback state (the relayed frame), for whoever connects next.
    state: std::sync::Mutex<Option<Arc<str>>>,
}

impl Room {
    fn members(&self) -> Vec<Uuid> {
        let mut m: Vec<Uuid> = self.present.iter().filter(|e| *e.value() > 0).map(|e| *e.key()).collect();
        m.sort();
        m
    }
}

impl Hub {
    async fn room(&self, db: &sqlx::PgPool, s: &SessionView) -> ApiResult<Arc<Room>> {
        if let Some(r) = self.rooms.get(&s.id) {
            return Ok(r.clone());
        }
        let last: i64 = sqlx::query_scalar("select coalesce(max(seq), 0) from session_events where session_id = $1")
            .bind(s.id)
            .fetch_one(db)
            .await?;
        let room = Arc::new(Room {
            mode: s.mode,
            host: s.host,
            last: Mutex::new(last),
            tx: broadcast::channel(256).0,
            present: DashMap::new(),
            state: Default::default(),
        });
        Ok(self.rooms.entry(s.id).or_insert(room).clone())
    }

    fn leave(&self, id: Uuid, room: &Room, user: Uuid) {
        if let Some(mut n) = room.present.get_mut(&user) {
            *n = n.saturating_sub(1);
        }
        room.present.retain(|_, n| *n > 0);
        if room.present.is_empty() {
            self.rooms.remove_if(&id, |_, r| r.present.is_empty());
        }
    }
}

pub fn new_code() -> String {
    (0..6).map(|_| CODE_ALPHABET[OsRng.gen_range(0..CODE_ALPHABET.len())] as char).collect()
}

#[derive(Deserialize)]
struct CreateBody {
    mode: Mode,
}

async fn create(State(s): State<AppState>, AuthUser(user): AuthUser, Json(req): Json<CreateBody>) -> ApiResult<Json<SessionView>> {
    for _ in 0..5 {
        let id = Uuid::new_v4();
        let made: Option<SessionView> = sqlx::query_as(
            "insert into sessions (id, code, mode, host) values ($1, $2, $3, $4)
             on conflict (code) do nothing returning id, code, mode, host, closed",
        )
        .bind(id)
        .bind(new_code())
        .bind(req.mode)
        .bind(user)
        .fetch_optional(&s.db)
        .await?;
        if let Some(session) = made {
            sqlx::query("insert into session_members (session_id, user_id) values ($1, $2)").bind(id).bind(user).execute(&s.db).await?;
            return Ok(Json(session));
        }
    }
    Err(ApiError::Internal("no free session code".into()))
}

async fn load(s: &AppState, id: Uuid) -> ApiResult<SessionView> {
    sqlx::query_as("select id, code, mode, host, closed from sessions where id = $1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or(ApiError::NotFound)
}

async fn is_member(s: &AppState, id: Uuid, user: Uuid) -> ApiResult<bool> {
    Ok(sqlx::query_scalar::<_, bool>("select exists(select 1 from session_members where session_id = $1 and user_id = $2)")
        .bind(id)
        .bind(user)
        .fetch_one(&s.db)
        .await?)
}

#[derive(Deserialize)]
struct JoinBody {
    code: String,
}

async fn join(State(s): State<AppState>, AuthUser(user): AuthUser, Json(req): Json<JoinBody>) -> ApiResult<Json<SessionView>> {
    let code = req.code.trim().to_uppercase();
    let session: SessionView = sqlx::query_as("select id, code, mode, host, closed from sessions where code = $1 and not closed")
        .bind(&code)
        .fetch_optional(&s.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    if session.mode == Mode::Remote && session.host != user {
        return Err(ApiError::Forbidden("a remote session is only for the host's own devices"));
    }
    sqlx::query("insert into session_members (session_id, user_id) values ($1, $2) on conflict do nothing")
        .bind(session.id)
        .bind(user)
        .execute(&s.db)
        .await?;
    Ok(Json(session))
}

#[derive(Serialize)]
struct Info {
    #[serde(flatten)]
    session: SessionView,
    members: Vec<Uuid>,
    online: Vec<Uuid>,
    /// What to call each member: their chosen name, else the start of their email.
    names: HashMap<Uuid, String>,
}

async fn info(State(s): State<AppState>, AuthUser(user): AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<Value>> {
    let session = load(&s, id).await?;
    if !is_member(&s, id, user).await? {
        return Err(ApiError::NotFound);
    }
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select m.user_id, coalesce(u.name, split_part(u.email, '@', 1)) from session_members m
         join users u on u.id = m.user_id where m.session_id = $1 order by m.joined_at",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    let members = rows.iter().map(|(u, _)| *u).collect();
    let names = rows.into_iter().collect();
    let online = s.hub.rooms.get(&id).map(|r| r.members()).unwrap_or_default();
    Ok(Json(serde_json::to_value(Info { session, members, online, names }).unwrap_or_default()))
}

async fn close(State(s): State<AppState>, AuthUser(user): AuthUser, Path(id): Path<Uuid>) -> ApiResult<Json<SessionView>> {
    let session = load(&s, id).await?;
    if session.host != user {
        return Err(ApiError::Forbidden("only the host closes a session"));
    }
    let closed: SessionView = sqlx::query_as("update sessions set closed = true where id = $1 returning id, code, mode, host, closed")
        .bind(id)
        .fetch_one(&s.db)
        .await?;
    if let Some(room) = s.hub.rooms.get(&id) {
        let _ = room.tx.send(json!({"t": "closed"}).to_string().into());
    }
    Ok(Json(closed))
}

#[derive(Deserialize)]
struct WsAuth {
    /// The access token (browsers can't set headers on a WebSocket).
    token: String,
}

async fn socket(State(s): State<AppState>, Path(id): Path<Uuid>, Query(q): Query<WsAuth>, ws: WebSocketUpgrade) -> ApiResult<Response> {
    let user = check_access(&s.cfg.jwt_secret, &q.token).ok_or(ApiError::Unauthorized)?;
    let session = load(&s, id).await?;
    if session.closed {
        return Err(ApiError::NotFound);
    }
    if !is_member(&s, id, user).await? {
        return Err(ApiError::Forbidden("join the session first"));
    }
    let room = s.hub.room(&s.db, &session).await?;
    Ok(ws.max_message_size(64 * 1024).on_upgrade(move |socket| run(s, id, room, user, socket)))
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum ClientMsg {
    Hello { after: Option<i64> },
    Event { body: Value },
    Ping { c: f64 },
    State { body: Value },
}

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

async fn run(s: AppState, id: Uuid, room: Arc<Room>, user: Uuid, socket: WebSocket) {
    let (mut out, mut inc) = socket.split();
    let mut live = room.tx.subscribe();
    *room.present.entry(user).or_insert(0) += 1;
    let _ = room.tx.send(json!({"t": "presence", "members": room.members()}).to_string().into());
    let is_host = user == room.host;

    // Our own frames go through this channel so replies and the fan-out share one writer.
    let (reply, mut replies) = tokio::sync::mpsc::channel::<String>(64);
    let writer = tokio::spawn(async move {
        loop {
            let text: String = tokio::select! {
                Some(r) = replies.recv() => r,
                got = live.recv() => match got {
                    Ok(m) => m.to_string(),
                    // Too slow: it reconnects and catches up with hello.
                    Err(broadcast::error::RecvError::Lagged(_)) => break,
                    Err(broadcast::error::RecvError::Closed) => break,
                },
                else => break,
            };
            if out.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Ok(Some(Ok(msg))) = tokio::time::timeout(Duration::from_secs(90), inc.next()).await {
        let Message::Text(text) = msg else {
            if matches!(msg, Message::Close(_)) {
                break;
            }
            continue;
        };
        let answer = match serde_json::from_str::<ClientMsg>(&text) {
            Err(_) => Some(json!({"t": "error", "message": "unknown message"})),
            Ok(ClientMsg::Ping { c }) => Some(json!({"t": "pong", "c": c, "s": now_ms()})),
            Ok(ClientMsg::State { body }) => {
                if !is_host {
                    Some(json!({"t": "error", "message": "only the host sends its playback state"}))
                } else if !body.is_object() || body.to_string().len() > MAX_STATE {
                    Some(json!({"t": "error", "message": "a state is an object under 2 KB"}))
                } else {
                    let frame: Arc<str> = json!({"t": "state", "author": user, "body": body, "s": now_ms()}).to_string().into();
                    *room.state.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame.clone());
                    let _ = room.tx.send(frame);
                    None
                }
            }
            Ok(ClientMsg::Hello { after }) => Some(welcome(&s, id, &room, user, after.unwrap_or(0)).await),
            Ok(ClientMsg::Event { body }) => {
                let kind = body.get("kind").and_then(Value::as_str).unwrap_or_default();
                if kind.is_empty() || body.to_string().len() > MAX_EVENT {
                    Some(json!({"t": "error", "message": "an event needs a kind and must be under 16 KB"}))
                } else if !allowed(room.mode, is_host, kind) {
                    Some(json!({"t": "error", "message": format!("{kind} is not allowed for you in this session")}))
                } else if let Err(e) = append(&s, id, &room, user, body).await {
                    tracing::error!(%e, "session event not stored");
                    Some(json!({"t": "error", "message": "event not stored"}))
                } else {
                    None
                }
            }
        };
        if let Some(a) = answer {
            if reply.send(a.to_string()).await.is_err() {
                break;
            }
        }
    }
    writer.abort();
    s.hub.leave(id, &room, user);
    let _ = room.tx.send(json!({"t": "presence", "members": room.members()}).to_string().into());
}

async fn welcome(s: &AppState, id: Uuid, room: &Room, user: Uuid, after: i64) -> Value {
    let events: Vec<(i64, Option<Uuid>, Value, chrono::DateTime<Utc>)> = sqlx::query_as(
        "select seq, author, body, at from session_events where session_id = $1 and seq > $2 order by seq limit $3",
    )
    .bind(id)
    .bind(after)
    .bind(CATCH_UP)
    .fetch_all(&s.db)
    .await
    .unwrap_or_default();
    let seq = *room.last.lock().await;
    let state: Option<Value> = room.state.lock().unwrap_or_else(|e| e.into_inner()).as_deref().and_then(|f| serde_json::from_str(f).ok());
    json!({
        "t": "welcome",
        "you": user,
        "host": room.host,
        "mode": room.mode,
        "seq": seq,
        "server_ms": now_ms(),
        "events": events.into_iter().map(|(seq, author, body, at)| json!({"seq": seq, "author": author, "body": body, "at": at})).collect::<Vec<_>>(),
        "members": room.members(),
        "state": state,
    })
}

async fn append(s: &AppState, id: Uuid, room: &Room, user: Uuid, body: Value) -> Result<(), sqlx::Error> {
    let mut last = room.last.lock().await;
    let seq = *last + 1;
    let at = Utc::now();
    sqlx::query("insert into session_events (session_id, seq, author, body, at) values ($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(seq)
        .bind(user)
        .bind(&body)
        .bind(at)
        .execute(&s.db)
        .await?;
    *last = seq;
    let _ = room.tx.send(json!({"t": "event", "seq": seq, "author": user, "body": body, "at": at}).to_string().into());
    Ok(())
}

/// Number of rooms live in memory (for /health).
pub fn live_rooms(hub: &Hub) -> HashMap<&'static str, usize> {
    HashMap::from([("rooms", hub.rooms.len())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_send_what() {
        assert!(allowed(Mode::Listen, true, "play"));
        assert!(!allowed(Mode::Listen, false, "play"));
        assert!(allowed(Mode::Listen, false, "reaction"));
        assert!(allowed(Mode::Party, false, "queue.add"));
        assert!(!allowed(Mode::Party, false, "skip"));
        assert!(!allowed(Mode::Remote, false, "queue.add"));
    }

    #[test]
    fn codes_are_six_unambiguous_letters() {
        let c = new_code();
        assert_eq!(c.len(), 6);
        assert!(c.bytes().all(|b| CODE_ALPHABET.contains(&b)));
    }
}
