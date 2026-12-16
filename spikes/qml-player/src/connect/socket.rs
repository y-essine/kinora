//! The account's socket (`/v1/me/socket`), as a Kinora Connect device: says
//! hello with a fresh access token and who this device is, pings every 25 s
//! (the proxy in front of the server closes a quiet socket at 100 s), and
//! comes back by itself with a growing delay. What arrives is handed on as
//! [`Event`]s; what the driver has to say comes in on a channel.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::Message;

use super::auth::Store;
use super::driver::Event;
use super::proto::{Out, devices_of};

pub struct Pace {
    pub ping: Duration,
    /// The first wait before coming back; doubles up to `longest`.
    pub retry: Duration,
    pub longest: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self { ping: Duration::from_secs(25), retry: Duration::from_secs(1), longest: Duration::from_secs(30) }
    }
}

enum End {
    /// Signed out, or in as someone else.
    Account,
    /// The server did not take the token.
    Refused,
    /// A newer connection has this device's id: not fought for.
    Replaced,
    Dropped { was_ready: bool },
    /// The app is ending.
    Over,
}

/// What one text from the server means.
fn read(text: &str, ready: bool) -> Option<Result<Event, End>> {
    let value: Value = serde_json::from_str(text).ok()?;
    let id = || value.get("id").and_then(Value::as_str).map(str::to_owned);
    match value.get("t")?.as_str()? {
        "ready" => Some(Ok(Event::Up)),
        // Refused (a token that just ended): the server closes, and the next
        // try takes a fresh one. Once signed in, an error is about one
        // command only (to a device that left): it stays.
        "error" if !ready => Some(Err(End::Refused)),
        "error" => {
            let error = value.get("error").and_then(Value::as_str).unwrap_or("error").to_owned();
            Some(Ok(Event::Ack { id: id()?, ok: false, error: Some(error) }))
        }
        "replaced" => Some(Err(End::Replaced)),
        "devices" => Some(Ok(Event::Devices(devices_of(value.get("devices")?)))),
        "command" => Some(Ok(Event::Command { id: id()?, cmd: value.get("cmd").cloned().unwrap_or(Value::Null) })),
        "command.ack" => Some(Ok(Event::Ack {
            id: id()?,
            ok: value.get("ok").and_then(Value::as_bool).unwrap_or(true),
            error: value.get("error").and_then(Value::as_str).map(str::to_owned),
        })),
        "forgotten" => Some(Ok(Event::Forgotten)),
        _ => None,
    }
}

/// A text from the server that is about people, not devices (a message, a
/// follow, what a friend plays, the unread counts): it goes to the screen as
/// it is. Anything else unknown is dropped.
pub fn social_of(text: &str) -> Option<&str> {
    let value: Value = serde_json::from_str(text).ok()?;
    matches!(value.get("t")?.as_str()?, "message" | "read" | "follow" | "accepted" | "now" | "unread").then_some(text)
}

fn text(value: String) -> Message {
    Message::Text(value.into())
}

async fn session(
    store: &Store,
    token: &str,
    pace: &Pace,
    out: &mut UnboundedReceiver<Out>,
    ready: &AtomicBool,
    events: &(dyn Fn(Event) + Send + Sync),
    signs: &mut tokio::sync::watch::Receiver<u64>,
) -> End {
    let url = format!("{}/v1/me/socket", store.base().replacen("http", "ws", 1));
    let dropped = End::Dropped { was_ready: false };
    let Ok(Ok((socket, _))) = tokio::time::timeout(Duration::from_secs(15), tokio_tungstenite::connect_async(url)).await else {
        return dropped;
    };
    let (mut sink, mut stream) = socket.split();
    let hello = json!({ "t": "hello", "token": token, "device": store.hello() });
    if sink.send(text(hello.to_string())).await.is_err() {
        return dropped;
    }
    let mut ping = tokio::time::interval_at(tokio::time::Instant::now() + pace.ping, pace.ping);
    let mut is_ready = false;
    let end = loop {
        tokio::select! {
            message = stream.next() => {
                let said = match message {
                    Some(Ok(Message::Text(said))) => said,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break End::Dropped { was_ready: is_ready },
                    Some(Ok(_)) => continue,
                };
                match read(said.as_str(), is_ready) {
                    Some(Ok(event)) => {
                        if event == Event::Up {
                            is_ready = true;
                            ready.store(true, Ordering::Release);
                        }
                        events(event);
                    }
                    Some(Err(end)) => break end,
                    None => {
                        if is_ready && let Some(event) = social_of(said.as_str()) {
                            super::pushed(event.to_owned());
                        }
                    }
                }
            }
            message = out.recv() => {
                let Some(message) = message else { break End::Over };
                if is_ready && let Ok(json) = serde_json::to_string(&message) && sink.send(text(json)).await.is_err() {
                    break End::Dropped { was_ready: is_ready };
                }
            }
            _ = ping.tick() => {
                if sink.send(text(r#"{"t":"ping"}"#.to_owned())).await.is_err() {
                    break End::Dropped { was_ready: is_ready };
                }
            }
            _ = signs.changed() => break End::Account,
        }
    };
    ready.store(false, Ordering::Release);
    let _ = sink.close().await;
    end
}

/// Runs for as long as the app does: connected whenever an account is signed in.
pub async fn run(store: Arc<Store>, pace: Pace, mut out: UnboundedReceiver<Out>, ready: Arc<AtomicBool>, events: Arc<dyn Fn(Event) + Send + Sync>) {
    let mut signs = store.signs();
    let mut tries = 0u32;
    // The access token the server just turned down, if it did.
    let mut refused: Option<String> = None;
    loop {
        if !store.signed_in() {
            tries = 0;
            if signs.changed().await.is_err() {
                return;
            }
            continue;
        }
        signs.borrow_and_update();
        let end = match store.access(refused.take().as_deref()).await {
            Ok(Some(token)) => {
                // (What was said to a connection that is gone is not for this one.)
                while out.try_recv().is_ok() {}
                let end = session(&store, &token, &pace, &mut out, &ready, events.as_ref(), &mut signs).await;
                events(Event::Down);
                if matches!(end, End::Refused) {
                    refused = Some(token);
                }
                end
            }
            // Signed out by the refusal: the top of the loop waits for a sign-in.
            Ok(None) => continue,
            Err(_) => End::Dropped { was_ready: false },
        };
        match end {
            End::Account => {
                events(Event::Reset);
                tries = 0;
                continue;
            }
            End::Over => return,
            End::Refused => {}
            End::Replaced => tries = tries.max(5),
            End::Dropped { was_ready: true } => tries = 0,
            End::Dropped { was_ready: false } => {}
        }
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
        let jitter = 0.8 + 0.4 * f64::from(nanos % 1000) / 1000.0;
        let wait = pace.retry.saturating_mul(1u32 << tries.min(10)).min(pace.longest).mul_f64(jitter);
        tries += 1;
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = signs.changed() => {
                events(Event::Reset);
                tries = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicU32;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
    use tokio_tungstenite::WebSocketStream;
    use tokio_tungstenite::tungstenite::handshake::derive_accept_key;
    use tokio_tungstenite::tungstenite::protocol::Role;

    use super::*;
    use crate::connect::auth::ApiError;
    use crate::connect::proto::{Cmd, StateOut};

    /// A pretend server: pairing, refresh, logout, rename, and the socket.
    #[derive(Default)]
    struct Mock {
        /// Access tokens given so far (`access-1`, ...); only the last is taken.
        issued: AtomicU32,
        refreshes: AtomicU32,
        /// The refresh token that works now.
        refresh: Mutex<String>,
        requests: Mutex<Vec<(String, Value)>>,
        /// What sockets said after their hello.
        heard: Mutex<Vec<Value>>,
        hellos: Mutex<Vec<Value>>,
        /// Texts to say to the socket that is open.
        say: Mutex<Option<UnboundedSender<String>>>,
        /// Close the next socket right after `ready`.
        drop_next: AtomicBool,
    }

    impl Mock {
        fn tokens(&self) -> Value {
            let n = self.issued.fetch_add(1, Ordering::SeqCst) + 1;
            let refresh = format!("refresh-{n}");
            *self.refresh.lock().unwrap() = refresh.clone();
            json!({ "access": format!("access-{n}"), "refresh": refresh, "expires_in": 900, "user": { "id": "u1", "email": null, "name": "tester" } })
        }

        fn answer(&self, method: &str, path: &str, body: &Value, bearer: Option<&str>) -> (u16, Value) {
            self.requests.lock().unwrap().push((format!("{method} {path}"), body.clone()));
            let current = format!("access-{}", self.issued.load(Ordering::SeqCst));
            match (method, path) {
                ("POST", "/v1/auth/pair/claim") if body["code"] == "ABC123" => (200, self.tokens()),
                ("POST", "/v1/auth/pair/claim") => (401, json!({ "message": "unauthorized" })),
                ("POST", "/v1/auth/refresh") => {
                    self.refreshes.fetch_add(1, Ordering::SeqCst);
                    if body["refresh"] == *self.refresh.lock().unwrap() { (200, self.tokens()) } else { (401, json!({ "message": "unauthorized" })) }
                }
                ("POST", "/v1/auth/logout") => (204, Value::Null),
                // By email: only tester@example.com has an account, and its code is 123456.
                ("POST", "/v1/auth/code") if body["email"] == "tester@example.com" && body["existing"] == true => (204, Value::Null),
                ("POST", "/v1/auth/code") => (404, json!({ "error": "not_found", "message": "not found" })),
                ("POST", "/v1/auth/verify") if body["email"] == "tester@example.com" && body["code"] == "123456" => (200, self.tokens()),
                ("POST", "/v1/auth/verify") => (401, json!({ "error": "unauthorized", "message": "unauthorized" })),
                ("PATCH", path) if path.starts_with("/v1/me/devices/") && bearer == Some(current.as_str()) => (200, json!({ "devices": [] })),
                ("PATCH", _) => (401, json!({ "message": "unauthorized" })),
                // The social side: anything under a user or the account, as the account.
                (_, path) if (path.starts_with("/v1/users/") || path.starts_with("/v1/me/") || path.starts_with("/v1/conversations")) && bearer != Some(current.as_str()) => {
                    (401, json!({ "message": "unauthorized" }))
                }
                ("POST", "/v1/me/email") if body["email"] == "taken@example.com" => (409, json!({ "error": "conflict", "message": "conflict" })),
                ("POST", "/v1/me/email") => (204, Value::Null),
                ("POST", "/v1/me/email/verify") if body["code"] == "654321" => (200, json!({ "id": "u1", "email": body["email"], "name": "tester" })),
                ("POST", "/v1/me/email/verify") => (400, json!({ "error": "bad_request", "message": "That code is wrong or expired." })),
                ("GET", "/v1/users/search?q=mi") => (200, json!([{ "id": "u2", "name": "mira" }])),
                ("POST", "/v1/users/mira/follow") => (200, json!({ "following": "requested" })),
                ("DELETE", "/v1/users/mira/follow") => (204, Value::Null),
                ("GET", "/v1/users/hidden/followers") => (403, json!({ "error": "forbidden", "message": "this profile is private" })),
                _ => (404, json!({ "message": "not found" })),
            }
        }
    }

    async fn serve(mock: Arc<Mock>, mut stream: TcpStream) {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read_exact(&mut byte).await.is_err() {
                return;
            }
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head).to_string();
        let mut lines = head.lines();
        let mut first = lines.next().unwrap_or("").split(' ');
        let (method, path) = (first.next().unwrap_or("").to_owned(), first.next().unwrap_or("").to_owned());
        let header = |name: &str| {
            head.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                key.eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
            })
        };
        if let Some(key) = header("sec-websocket-key") {
            let accept = derive_accept_key(key.as_bytes());
            let answer = format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n");
            if stream.write_all(answer.as_bytes()).await.is_err() {
                return;
            }
            let mut socket = WebSocketStream::from_raw_socket(stream, Role::Server, None).await;
            let Some(Ok(Message::Text(hello))) = socket.next().await else { return };
            let hello: Value = serde_json::from_str(hello.as_str()).unwrap_or(Value::Null);
            let current = format!("access-{}", mock.issued.load(Ordering::SeqCst));
            if hello["token"] != current {
                let _ = socket.send(text(json!({ "t": "error", "message": "unauthorized" }).to_string())).await;
                return;
            }
            mock.hellos.lock().unwrap().push(hello.clone());
            let _ = socket.send(text(json!({ "t": "ready", "user": "u1" }).to_string())).await;
            let _ = socket.send(text(json!({ "t": "unread", "messages": 0 }).to_string())).await;
            if mock.drop_next.swap(false, Ordering::SeqCst) {
                return;
            }
            let (say, mut said) = unbounded_channel();
            *mock.say.lock().unwrap() = Some(say);
            let me = json!({ "id": hello["device"]["id"], "name": hello["device"]["name"], "kind": "desktop", "app": "kinora-desktop", "play": true, "online": true, "state": null, "since": 1 });
            let _ = socket.send(text(json!({ "t": "devices", "devices": [me] }).to_string())).await;
            loop {
                tokio::select! {
                    message = socket.next() => match message {
                        Some(Ok(Message::Text(heard))) => {
                            let heard: Value = serde_json::from_str(heard.as_str()).unwrap_or(Value::Null);
                            if heard["t"] == "ping" {
                                let _ = socket.send(text(json!({ "t": "pong" }).to_string())).await;
                            }
                            mock.heard.lock().unwrap().push(heard);
                        }
                        Some(Ok(_)) => {}
                        _ => return,
                    },
                    line = said.recv() => match line {
                        Some(line) if line == "close" => return,
                        Some(line) => {
                            let _ = socket.send(text(line)).await;
                        }
                        None => return,
                    },
                }
            }
        }
        let length: usize = header("content-length").and_then(|v| v.parse().ok()).unwrap_or(0);
        let mut body = vec![0u8; length];
        if stream.read_exact(&mut body).await.is_err() {
            return;
        }
        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        let bearer = header("authorization").and_then(|v| v.strip_prefix("Bearer ").map(str::to_owned));
        let (status, answer) = mock.answer(&method, &path, &body, bearer.as_deref());
        let answer = if answer.is_null() { String::new() } else { answer.to_string() };
        let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
        let _ = stream.write_all(reply.as_bytes()).await;
        let _ = stream.shutdown().await;
    }

    struct World {
        mock: Arc<Mock>,
        store: Arc<Store>,
        dir: std::path::PathBuf,
        events: Arc<Mutex<Vec<Event>>>,
        out: UnboundedSender<Out>,
        ready: Arc<AtomicBool>,
    }

    async fn world(name: &str) -> World {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mock = Arc::new(Mock::default());
        let serving = mock.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(serving.clone(), stream));
            }
        });
        let dir = std::env::temp_dir().join(format!("kq-connect-socket-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = Arc::new(Store::open(dir.clone(), base));
        let events = Arc::new(Mutex::new(Vec::new()));
        let seen = events.clone();
        let (out, inbox) = unbounded_channel();
        let ready = Arc::new(AtomicBool::new(false));
        let pace = Pace { ping: Duration::from_millis(150), retry: Duration::from_millis(40), longest: Duration::from_millis(200) };
        tokio::spawn(run(store.clone(), pace, inbox, ready.clone(), Arc::new(move |event| seen.lock().unwrap().push(event))));
        World { mock, store, dir, events, out, ready }
    }

    impl World {
        async fn until(&self, what: &str, done: impl Fn(&World) -> bool) {
            for _ in 0..400 {
                if done(self) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("never happened: {what}; events {:?}", self.events.lock().unwrap());
        }

        fn count(&self, pick: impl Fn(&Event) -> bool) -> usize {
            self.events.lock().unwrap().iter().filter(|event| pick(event)).count()
        }

        fn say(&self, value: Value) {
            self.mock.say.lock().unwrap().as_ref().unwrap().send(value.to_string()).unwrap();
        }

        fn end(self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pairing_signs_in_and_the_socket_says_who_this_is() {
        let w = world("pair").await;
        assert_eq!(w.store.claim("nope12").await.err(), Some(ApiError::Status(401, "unauthorized".into())));
        assert!(!w.store.signed_in());
        let user = w.store.claim(" abc123 ").await.expect("the code is taken, trimmed and in capitals");
        assert_eq!(user.label(), "tester");
        let claimed = w.mock.requests.lock().unwrap().last().cloned().unwrap();
        assert_eq!(claimed.0, "POST /v1/auth/pair/claim");
        assert_eq!(claimed.1["code"], "ABC123");
        assert!(claimed.1["device"].as_str().is_some_and(|name| !name.is_empty()));

        w.until("the socket is up", |w| w.count(|e| matches!(e, Event::Devices(_))) == 1).await;
        assert!(w.ready.load(Ordering::Acquire));
        let hello = w.mock.hellos.lock().unwrap()[0].clone();
        assert_eq!(hello["t"], "hello");
        assert_eq!(hello["device"]["id"], w.store.device_id());
        assert_eq!(hello["device"]["kind"], "desktop");
        assert_eq!(hello["device"]["app"], "kinora-desktop");
        assert_eq!(hello["device"]["play"], true);
        assert_eq!(w.events.lock().unwrap()[0], Event::Up);

        // Both ways.
        w.out.send(Out::State { state: StateOut { track: None, position: 0.0, playing: false, volume: 0.4, queue: Vec::new(), mixing: false, video: None } }).unwrap();
        w.out.send(Out::Command { to: "other".into(), id: "c1".into(), cmd: Cmd::Pause }).unwrap();
        w.until("the server hears it", |w| w.mock.heard.lock().unwrap().iter().filter(|m| m["t"] != "ping").count() == 2).await;
        let heard = w.mock.heard.lock().unwrap().clone();
        assert_eq!(heard.iter().find(|m| m["t"] == "command").unwrap()["cmd"]["c"], "pause");
        w.say(json!({ "t": "command", "from": "other", "id": "x1", "cmd": { "c": "seek", "to": 5 } }));
        w.say(json!({ "t": "command.ack", "id": "c1", "ok": false, "error": "gone" }));
        w.say(json!({ "t": "error", "error": "not your device", "id": "c9", "message": "not your device" }));
        w.say(json!({ "t": "now", "user": {} }));
        w.until("events arrive", |w| w.count(|e| matches!(e, Event::Ack { .. })) == 2).await;
        let events = w.events.lock().unwrap().clone();
        assert!(events.contains(&Event::Command { id: "x1".into(), cmd: json!({ "c": "seek", "to": 5 }) }));
        assert!(events.contains(&Event::Ack { id: "c1".into(), ok: false, error: Some("gone".into()) }));
        assert!(events.contains(&Event::Ack { id: "c9".into(), ok: false, error: Some("not your device".into()) }));

        // Pings keep it open.
        w.until("a ping", |w| w.mock.heard.lock().unwrap().iter().any(|m| m["t"] == "ping")).await;
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn it_comes_back_after_a_drop_and_not_in_a_hurry_after_being_replaced() {
        let w = world("drop").await;
        w.store.claim("ABC123").await.unwrap();
        w.until("up", |w| w.count(|e| matches!(e, Event::Devices(_))) == 1).await;
        w.mock.say.lock().unwrap().as_ref().unwrap().send("close".into()).unwrap();
        w.until("down then up again", |w| w.count(|e| *e == Event::Up) == 2 && w.count(|e| *e == Event::Down) >= 1).await;
        assert!(w.count(|e| *e == Event::Reset) == 0, "a drop is no sign-out");
        // Replaced: the newer connection is this device too.
        w.until("listed again", |w| w.count(|e| matches!(e, Event::Devices(_))) == 2).await;
        w.say(json!({ "t": "replaced" }));
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(w.count(|e| *e == Event::Up), 2, "no reconnect right away");
        w.until("back in the end", |w| w.count(|e| *e == Event::Up) == 3).await;
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn signing_out_closes_the_socket_and_forgets_the_tokens() {
        let w = world("out").await;
        w.store.claim("ABC123").await.unwrap();
        w.until("up", |w| w.ready.load(Ordering::Acquire)).await;
        w.store.sign_out().await;
        w.until("reset", |w| w.count(|e| *e == Event::Reset) == 1).await;
        assert!(!w.store.signed_in() && !w.ready.load(Ordering::Acquire));
        assert!(!w.dir.join("kinora-account.json").exists());
        assert!(w.mock.requests.lock().unwrap().iter().any(|(what, _)| what == "POST /v1/auth/logout"));
        // And in again: a new connection.
        w.store.claim("ABC123").await.unwrap();
        w.until("up again", |w| w.count(|e| *e == Event::Up) == 2).await;
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_refused_token_is_renewed_once_for_everyone_and_a_refused_refresh_signs_out() {
        let w = world("refresh").await;
        w.store.claim("ABC123").await.unwrap();
        w.until("up", |w| w.ready.load(Ordering::Acquire)).await;
        // The server stops taking the access token (as after 15 minutes).
        w.mock.issued.fetch_add(1, Ordering::SeqCst);
        let before = w.mock.refreshes.load(Ordering::SeqCst);
        let (a, b) = tokio::join!(w.store.rename("Desk"), w.store.rename("Desk"));
        assert_eq!((a, b), (Ok(()), Ok(())));
        assert_eq!(w.mock.refreshes.load(Ordering::SeqCst) - before, 1, "one refresh for both");
        assert_eq!(w.store.device_name(), "Desk");
        // The refresh token stops working: signed out here.
        *w.mock.refresh.lock().unwrap() = "another".into();
        let current = w.store.access(None).await.unwrap().unwrap();
        assert_eq!(w.store.access(Some(&current)).await, Ok(None));
        assert!(!w.store.signed_in());
        assert_eq!(w.store.rename("Again").await, Err(ApiError::SignedOut));
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn social_calls_go_out_as_the_account_with_one_refresh_between_them() {
        use reqwest::Method;
        let w = world("social").await;
        assert_eq!(w.store.call(Method::GET, "/v1/users/search?q=mi", None).await, Err(ApiError::SignedOut));
        w.store.claim("ABC123").await.unwrap();
        w.until("up", |w| w.ready.load(Ordering::Acquire)).await;
        assert_eq!(w.store.call(Method::GET, "/v1/users/search?q=mi", None).await.unwrap()[0]["name"], "mira");
        // The access token ends while three screens ask at once: one refresh, and all three answered.
        w.mock.issued.fetch_add(1, Ordering::SeqCst);
        let before = w.mock.refreshes.load(Ordering::SeqCst);
        let (found, followed, hidden) = tokio::join!(
            w.store.call(Method::GET, "/v1/users/search?q=mi", None),
            w.store.call(Method::POST, "/v1/users/mira/follow", None),
            w.store.call(Method::GET, "/v1/users/hidden/followers", None),
        );
        assert_eq!(w.mock.refreshes.load(Ordering::SeqCst) - before, 1, "one refresh for the three");
        assert_eq!(found.unwrap()[0]["id"], "u2");
        assert_eq!(followed.unwrap()["following"], "requested");
        assert_eq!(hidden, Err(ApiError::Status(403, "this profile is private".into())));
        // Nothing in an answer (204) is no error.
        assert_eq!(w.store.call(Method::DELETE, "/v1/users/mira/follow", None).await, Ok(Value::Null));
        // The refresh token was used once: the one kept now is the server's newest.
        let sent: Vec<Value> = w.mock.requests.lock().unwrap().iter().filter(|(what, _)| what == "POST /v1/auth/refresh").map(|(_, body)| body["refresh"].clone()).collect();
        let mut once = sent.clone();
        once.dedup();
        assert_eq!(sent, once, "no refresh token is sent twice");
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_email_code_signs_in_and_an_email_is_added_without_signing_out() {
        use crate::connect::mail_why;
        let w = world("email").await;
        // No account has that email; nothing is signed in.
        let unknown = w.store.request_code("nobody@example.com").await.unwrap_err();
        assert_eq!(mail_why(&unknown, false), "No Kinora account has that email.");
        assert_eq!(w.store.request_code(" tester@example.com ").await, Ok(()));
        let wrong = w.store.verify_code("tester@example.com", "000000").await.unwrap_err();
        assert_eq!(mail_why(&wrong, false), "That code is wrong or expired.");
        assert!(!w.store.signed_in());
        // The right code: signed in, and the socket comes up as with a pairing.
        let user = w.store.verify_code("tester@example.com", "123456").await.unwrap();
        assert_eq!(user.label(), "tester");
        w.until("up", |w| w.ready.load(Ordering::Acquire)).await;
        let sent = w.mock.requests.lock().unwrap().iter().rfind(|(what, _)| what == "POST /v1/auth/code").unwrap().1.clone();
        assert_eq!(sent, json!({ "email": "tester@example.com", "existing": true }));

        // Adding an email to the account.
        let taken = w.store.add_email("taken@example.com").await.unwrap_err();
        assert_eq!(mail_why(&taken, true), "Another account already has that email.");
        assert_eq!(w.store.add_email("new@example.com").await, Ok(()));
        let wrong = w.store.confirm_email("new@example.com", "111111").await.unwrap_err();
        assert_eq!(mail_why(&wrong, true), "That code is wrong or expired.");
        assert_eq!(w.store.user().unwrap().email, None);
        let ups = w.count(|e| *e == Event::Up);
        let user = w.store.confirm_email("new@example.com", "654321").await.unwrap();
        assert_eq!(user.email.as_deref(), Some("new@example.com"));
        assert_eq!(w.store.user().unwrap().email.as_deref(), Some("new@example.com"));
        // Still the same sign-in: the tokens work, and the socket was not restarted.
        assert_eq!(w.store.rename("Desk").await, Ok(()));
        assert_eq!(w.count(|e| *e == Event::Up), ups);
        // It is kept for the next launch.
        let again = Store::open(w.dir.clone(), w.store.base().to_owned());
        assert_eq!(again.user().unwrap().email.as_deref(), Some("new@example.com"));
        w.end();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn what_the_socket_says_about_people_reaches_the_screen() {
        let w = world("pushed").await;
        w.store.claim("ABC123").await.unwrap();
        w.until("up", |w| w.ready.load(Ordering::Acquire) && w.mock.say.lock().unwrap().is_some()).await;
        w.say(json!({ "t": "message", "message": { "id": 77123, "conversation": "c-pushed", "text": "hi" }, "conversation": null }));
        w.say(json!({ "t": "something.new", "id": 1 }));
        let mut seen = Vec::new();
        for _ in 0..200 {
            seen.extend(crate::connect::take_social());
            if seen.iter().any(|event: &String| event.contains("c-pushed")) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(seen.iter().any(|event| event.contains("c-pushed")), "the message is handed on as it came");
        assert!(!seen.iter().any(|event| event.contains("something.new")));
        w.end();
    }

    #[test]
    fn only_what_is_about_people_is_handed_on() {
        for t in ["message", "read", "follow", "accepted", "now", "unread"] {
            let text = json!({ "t": t }).to_string();
            assert_eq!(social_of(&text), Some(text.as_str()));
        }
        for t in ["devices", "pong", "ready", "command", "whatever"] {
            assert_eq!(social_of(&json!({ "t": t }).to_string()), None);
        }
        assert_eq!(social_of("not json"), None);
    }
}
