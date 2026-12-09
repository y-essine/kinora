//! End-to-end tests against a real Postgres: TEST_DATABASE_URL (a server where databases can be
//! created; each test gets a fresh one). `scripts/test.sh` starts one locally.

use std::{sync::Arc, time::Duration};

use futures::{SinkExt, StreamExt};
use kinora_server::{AppState, Config, MIGRATOR, app, auth::Tokens, mail::MemoryMailer, sessions::Hub};
use reqwest::StatusCode;
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, postgres::PgPoolOptions};
use tokio_tungstenite::tungstenite::Message;

struct Server {
    base: String,
    mail: Arc<MemoryMailer>,
    http: reqwest::Client,
}

async fn server() -> Server {
    let admin = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL (see scripts/test.sh)");
    let name = format!("kt_{}", uuid::Uuid::new_v4().simple());
    let mut conn = PgConnection::connect(&admin).await.unwrap();
    sqlx::query(&format!("create database {name}")).execute(&mut conn).await.unwrap();
    let url = format!("{}/{name}", admin.rsplit_once('/').unwrap().0);
    let db = PgPoolOptions::new().max_connections(5).connect(&url).await.unwrap();
    MIGRATOR.run(&db).await.unwrap();
    let mail = Arc::new(MemoryMailer::default());
    let cfg = Config {
        bind: "127.0.0.1:0".parse().unwrap(),
        database_url: url,
        jwt_secret: "test-secret-test-secret-test-secret!".into(),
        code_pepper: "pepper".into(),
        log_codes: false,
    };
    let state = AppState { db, cfg: Arc::new(cfg), mailer: Arc::new(mail.clone()), hub: Arc::new(Hub::default()) };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app(state)).await.unwrap() });
    Server { base, mail, http: reqwest::Client::new() }
}

impl Server {
    async fn post(&self, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        let mut r = self.http.post(format!("{}{path}", self.base)).json(&body);
        if let Some(t) = token {
            r = r.bearer_auth(t);
        }
        let res = r.send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    async fn req(&self, method: reqwest::Method, path: &str, token: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut r = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(token);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let res = r.send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    async fn sign_in(&self, email: &str) -> Tokens {
        let (s, _) = self.post("/v1/auth/code", None, json!({ "email": email })).await;
        assert_eq!(s, StatusCode::NO_CONTENT);
        let code = self.mail.sent.get(&email.to_lowercase()).unwrap().clone();
        let (s, body) = self.post("/v1/auth/verify", None, json!({ "email": email, "code": code, "device": "test" })).await;
        assert_eq!(s, StatusCode::OK, "{body}");
        serde_json::from_value(body).unwrap()
    }
}

#[tokio::test]
async fn sign_in_with_a_code_and_rotate_refresh_tokens() {
    let srv = server().await;
    // A wrong code doesn't sign in.
    srv.post("/v1/auth/code", None, json!({ "email": "Ana@Example.com" })).await;
    let real = srv.mail.sent.get("ana@example.com").unwrap().clone();
    let wrong = if real == "000000" { "111111" } else { "000000" };
    let (s, _) = srv.post("/v1/auth/verify", None, json!({ "email": "ana@example.com", "code": wrong })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let t = srv.sign_in("ana@example.com").await;
    assert_eq!(t.user.email.as_deref(), Some("ana@example.com"));
    let (s, me) = srv.req(reqwest::Method::GET, "/v1/me", &t.access, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(me["email"], "ana@example.com");

    // The same email signs in to the same account.
    let again = srv.sign_in("ana@example.com").await;
    assert_eq!(again.user.id, t.user.id);

    // Refresh rotates; using the old token again revokes the whole family.
    let (s, next) = srv.post("/v1/auth/refresh", None, json!({ "refresh": t.refresh })).await;
    assert_eq!(s, StatusCode::OK);
    let next: Tokens = serde_json::from_value(next).unwrap();
    assert_ne!(next.refresh, t.refresh);
    let (s, _) = srv.post("/v1/auth/refresh", None, json!({ "refresh": t.refresh })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = srv.post("/v1/auth/refresh", None, json!({ "refresh": next.refresh })).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the family is revoked after a reuse");

    // Without a token: 401.
    let (s, _) = srv.req(reqwest::Method::GET, "/v1/me", "nope", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn codes_are_limited_per_hour_and_per_code() {
    let srv = server().await;
    srv.post("/v1/auth/code", None, json!({ "email": "bo@example.com" })).await;
    for _ in 0..5 {
        let (s, _) = srv.post("/v1/auth/verify", None, json!({ "email": "bo@example.com", "code": "abcdef" })).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    // Five wrong tries burn the code, even the right one fails now.
    let code = srv.mail.sent.get("bo@example.com").unwrap().clone();
    let (s, _) = srv.post("/v1/auth/verify", None, json!({ "email": "bo@example.com", "code": code })).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    for _ in 0..4 {
        srv.post("/v1/auth/code", None, json!({ "email": "bo@example.com" })).await;
    }
    let (s, _) = srv.post("/v1/auth/code", None, json!({ "email": "bo@example.com" })).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    let (s, _) = srv.post("/v1/auth/code", None, json!({ "email": "not an email" })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn library_syncs_by_cursor_and_refuses_stale_writes() {
    let srv = server().await;
    let a = srv.sign_in("cy@example.com").await.access;
    let b = srv.sign_in("dee@example.com").await.access;
    use reqwest::Method as M;

    let (s, doc) = srv.req(M::PUT, "/v1/library/like/dQw4w9WgXcQ", &a, Some(json!({ "body": { "title": "Song" } }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(doc["version"], 1);
    let (_, doc2) = srv.req(M::PUT, "/v1/library/playlist/PL1", &a, Some(json!({ "body": { "name": "Night" } }))).await;

    // A second device pulls everything, then only what changed after its cursor.
    let (_, all) = srv.req(M::GET, "/v1/library?since=0", &a, None).await;
    assert_eq!(all["changes"].as_array().unwrap().len(), 2);
    let cursor = all["cursor"].as_i64().unwrap();
    assert_eq!(cursor, doc2["seq"].as_i64().unwrap());
    let (_, none) = srv.req(M::GET, &format!("/v1/library?since={cursor}"), &a, None).await;
    assert!(none["changes"].as_array().unwrap().is_empty());

    // Writing with an old version: 409 with the current document.
    let (s, _) = srv.req(M::PUT, "/v1/library/playlist/PL1", &a, Some(json!({ "body": { "name": "Night 2" }, "if_version": 1 }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, err) = srv.req(M::PUT, "/v1/library/playlist/PL1", &a, Some(json!({ "body": { "name": "Stale" }, "if_version": 1 }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert_eq!(err["current"]["body"]["name"], "Night 2");

    // Deletes are tombstones the other devices see.
    let (s, gone) = srv.req(M::DELETE, "/v1/library/like/dQw4w9WgXcQ", &a, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(gone["deleted"], true);
    let (_, after) = srv.req(M::GET, &format!("/v1/library?since={cursor}"), &a, None).await;
    let kinds: Vec<_> = after["changes"].as_array().unwrap().iter().map(|d| (d["key"].clone(), d["deleted"].clone())).collect();
    assert_eq!(kinds, vec![(json!("PL1"), json!(false)), (json!("dQw4w9WgXcQ"), json!(true))]);

    // Batch, and other users never see it.
    let (s, res) = srv
        .req(M::POST, "/v1/library/batch", &a, Some(json!({ "writes": [
            { "kind": "history", "key": "h1", "body": { "id": "x" } },
            { "kind": "playlist", "key": "PL1", "body": { "name": "x" }, "if_version": 1 },
        ] })))
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(res["written"].as_array().unwrap().len(), 1);
    assert_eq!(res["conflicts"].as_array().unwrap().len(), 1);
    let (_, theirs) = srv.req(M::GET, "/v1/library?since=0", &b, None).await;
    assert!(theirs["changes"].as_array().unwrap().is_empty());
    let (s, _) = srv.req(M::PUT, "/v1/library/secrets/x", &a, Some(json!({ "body": {} }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn analysis_is_shared_between_users() {
    let srv = server().await;
    let a = srv.sign_in("e@example.com").await.access;
    let b = srv.sign_in("f@example.com").await.access;
    use reqwest::Method as M;
    let (s, _) = srv.req(M::GET, "/v1/analysis/dQw4w9WgXcQ?version=10", &b, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let shape = json!({ "bpm": 113.0, "drop": 42.5 });
    let (_, st) = srv.req(M::PUT, "/v1/analysis/dQw4w9WgXcQ?version=10", &a, Some(shape.clone())).await;
    assert_eq!(st, json!({ "new": true, "confirmations": 1 }));
    let (_, st) = srv.req(M::PUT, "/v1/analysis/dQw4w9WgXcQ?version=10", &b, Some(json!({ "bpm": 1 }))).await;
    assert_eq!(st, json!({ "new": false, "confirmations": 2 }));
    let (s, got) = srv.req(M::GET, "/v1/analysis/dQw4w9WgXcQ?version=10", &b, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(got, shape, "the first upload is kept");
    let (_, found) = srv.req(M::POST, "/v1/analysis/lookup", &b, Some(json!({ "ids": ["dQw4w9WgXcQ", "aaaaaaaaaaa"], "version": 10 }))).await;
    assert_eq!(found, json!({ "dQw4w9WgXcQ": shape }));
    let (s, _) = srv.req(M::GET, "/v1/analysis/bad?version=10", &b, None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(srv: &Server, id: &str, token: &str) -> Ws {
    let url = format!("{}/v1/sessions/{id}/ws?token={token}", srv.base.replace("http", "ws"));
    tokio_tungstenite::connect_async(url).await.unwrap().0
}

async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// The next message of type `t`, skipping others.
async fn next(ws: &mut Ws, t: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.expect("no message in 5 s").unwrap().unwrap();
        if let Message::Text(text) = msg {
            let v: Value = serde_json::from_str(&text).unwrap();
            if v["t"] == t {
                return v;
            }
        }
    }
}

#[tokio::test]
async fn a_party_session_relays_events_in_order_and_catches_up() {
    let srv = server().await;
    let host = srv.sign_in("host@example.com").await;
    let guest = srv.sign_in("guest@example.com").await;
    use reqwest::Method as M;

    let (_, session) = srv.req(M::POST, "/v1/sessions", &host.access, Some(json!({ "mode": "party" }))).await;
    let id = session["id"].as_str().unwrap().to_string();
    let code = session["code"].as_str().unwrap().to_lowercase();

    // Not a member yet: no socket.
    let url = format!("{}/v1/sessions/{id}/ws?token={}", srv.base.replace("http", "ws"), guest.access);
    assert!(tokio_tungstenite::connect_async(url).await.is_err());
    let (s, joined) = srv.req(M::POST, "/v1/sessions/join", &guest.access, Some(json!({ "code": code }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(joined["id"], id.as_str());

    let mut h = connect(&srv, &id, &host.access).await;
    send(&mut h, json!({ "t": "hello", "after": 0 })).await;
    let w = next(&mut h, "welcome").await;
    assert_eq!(w["mode"], "party");
    assert_eq!(w["host"], json!(host.user.id));

    let mut g = connect(&srv, &id, &guest.access).await;
    send(&mut g, json!({ "t": "hello", "after": 0 })).await;
    next(&mut g, "welcome").await;
    let p = next(&mut h, "presence").await;
    assert_eq!(p["members"].as_array().unwrap().len(), 2);

    // Names: the chosen one, else the start of the email.
    let (s, me) = srv.req(M::PATCH, "/v1/me", &host.access, Some(json!({ "name": "DJ_Host" }))).await;
    assert_eq!((s, me["name"].as_str()), (StatusCode::OK, Some("DJ_Host")));
    assert_eq!(srv.req(M::PATCH, "/v1/me", &host.access, Some(json!({ "name": "  " }))).await.0, StatusCode::BAD_REQUEST);
    let (_, info) = srv.req(M::GET, &format!("/v1/sessions/{id}"), &guest.access, None).await;
    assert_eq!(info["names"][host.user.id.to_string()], "DJ_Host");
    let guest_local = guest.user.email.as_deref().unwrap().split('@').next().unwrap().to_string();
    assert_eq!(info["names"][guest.user.id.to_string()], json!(guest_local));

    // The host plays; the guest adds a song; the guest may not skip.
    send(&mut h, json!({ "t": "event", "body": { "kind": "play", "track": "dQw4w9WgXcQ", "at_ms": 1 } })).await;
    let e1 = next(&mut g, "event").await;
    assert_eq!((e1["seq"].as_i64(), e1["body"]["kind"].as_str()), (Some(1), Some("play")));
    // The author gets its own event back too: that is its confirmation, with the seq.
    assert_eq!(next(&mut h, "event").await["seq"], 1);
    send(&mut g, json!({ "t": "event", "body": { "kind": "queue.add", "track": "aaaaaaaaaaa" } })).await;
    let e2 = next(&mut h, "event").await;
    assert_eq!(e2["seq"], 2);
    assert_eq!(e2["author"], json!(guest.user.id));
    send(&mut g, json!({ "t": "event", "body": { "kind": "skip" } })).await;
    let err = next(&mut g, "error").await;
    assert!(err["message"].as_str().unwrap().contains("not allowed"));

    // Clock sync.
    send(&mut g, json!({ "t": "ping", "c": 123.5 })).await;
    let pong = next(&mut g, "pong").await;
    assert_eq!(pong["c"], 123.5);
    assert!(pong["s"].as_i64().unwrap() > 1_700_000_000_000);

    // A device that reconnects gets what it missed, in order.
    drop(g);
    send(&mut h, json!({ "t": "event", "body": { "kind": "mix", "into": "aaaaaaaaaaa", "start_ms": 5 } })).await;
    next(&mut h, "event").await;
    let mut g2 = connect(&srv, &id, &guest.access).await;
    send(&mut g2, json!({ "t": "hello", "after": 1 })).await;
    let w2 = next(&mut g2, "welcome").await;
    let seqs: Vec<i64> = w2["events"].as_array().unwrap().iter().map(|e| e["seq"].as_i64().unwrap()).collect();
    assert_eq!(seqs, vec![2, 3]);
    assert_eq!(w2["seq"], 3);

    // Closing tells everyone; the socket can't be reopened.
    let (s, _) = srv.req(M::POST, &format!("/v1/sessions/{id}/close"), &guest.access, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    srv.req(M::POST, &format!("/v1/sessions/{id}/close"), &host.access, None).await;
    next(&mut g2, "closed").await;
}

#[tokio::test]
async fn the_hosts_playback_state_is_relayed_but_never_stored() {
    let srv = server().await;
    let host = srv.sign_in("host@example.com").await;
    let guest = srv.sign_in("guest@example.com").await;
    let late = srv.sign_in("late@example.com").await;
    use reqwest::Method as M;

    let (_, session) = srv.req(M::POST, "/v1/sessions", &host.access, Some(json!({ "mode": "listen" }))).await;
    let id = session["id"].as_str().unwrap().to_string();
    for t in [&guest, &late] {
        srv.req(M::POST, "/v1/sessions/join", &t.access, Some(json!({ "code": session["code"] }))).await;
    }
    let mut h = connect(&srv, &id, &host.access).await;
    send(&mut h, json!({ "t": "hello", "after": 0 })).await;
    assert_eq!(next(&mut h, "welcome").await["state"], Value::Null);
    let mut g = connect(&srv, &id, &guest.access).await;
    send(&mut g, json!({ "t": "hello", "after": 0 })).await;
    next(&mut g, "welcome").await;

    // The host's state reaches everyone, stamped with the server's clock.
    let first = json!({ "track": { "id": "dQw4w9WgXcQ" }, "position": 12.5, "playing": true, "at": 1 });
    send(&mut h, json!({ "t": "state", "body": first })).await;
    let got = next(&mut g, "state").await;
    assert_eq!(got["body"], first);
    assert_eq!(got["author"], json!(host.user.id));
    assert!(got["s"].as_i64().unwrap() > 1_700_000_000_000);

    // A guest's is refused, and so is anything that is not a small object.
    send(&mut g, json!({ "t": "state", "body": { "position": 99 } })).await;
    assert!(next(&mut g, "error").await["message"].as_str().unwrap().contains("only the host"));
    send(&mut h, json!({ "t": "state", "body": "x".repeat(3000) })).await;
    assert!(next(&mut h, "error").await["message"].as_str().unwrap().contains("under 2 KB"));

    // Only the newest is kept, for whoever connects next; the event log never sees it.
    let second = json!({ "track": { "id": "dQw4w9WgXcQ" }, "position": 14.5, "playing": false, "at": 2 });
    send(&mut h, json!({ "t": "state", "body": second })).await;
    assert_eq!(next(&mut g, "state").await["body"], second);
    let mut l = connect(&srv, &id, &late.access).await;
    send(&mut l, json!({ "t": "hello", "after": 0 })).await;
    let w = next(&mut l, "welcome").await;
    assert_eq!(w["state"]["body"], second);
    assert_eq!(w["seq"], 0);
    assert_eq!(w["events"], json!([]));
}

#[tokio::test]
async fn a_remote_session_is_only_for_the_hosts_devices() {
    let srv = server().await;
    let host = srv.sign_in("me@example.com").await;
    let other = srv.sign_in("you@example.com").await;
    use reqwest::Method as M;
    let (_, session) = srv.req(M::POST, "/v1/sessions", &host.access, Some(json!({ "mode": "remote" }))).await;
    let (s, _) = srv.req(M::POST, "/v1/sessions/join", &other.access, Some(json!({ "code": session["code"] }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // The host's second device (same account) joins fine.
    let phone = srv.sign_in("me@example.com").await;
    let (s, _) = srv.req(M::POST, "/v1/sessions/join", &phone.access, Some(json!({ "code": session["code"] }))).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn name_only_accounts_and_pairing_a_second_device() {
    use reqwest::Method as M;
    let srv = server().await;
    let (s, t) = srv.post("/v1/auth/register", None, json!({ "name": "yessine", "device": "phone" })).await;
    assert_eq!(s, StatusCode::OK);
    let t: Tokens = serde_json::from_value(t).unwrap();
    assert_eq!((t.user.name.as_deref(), t.user.email.as_deref()), (Some("yessine"), None));
    // Names are unique whatever the case, and checked.
    let (s, body) = srv.post("/v1/auth/register", None, json!({ "name": "Yessine" })).await;
    assert_eq!((s, body["current"]["taken"].as_bool()), (StatusCode::CONFLICT, Some(true)));
    assert_eq!(srv.post("/v1/auth/register", None, json!({ "name": "a" })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(srv.post("/v1/auth/register", None, json!({ "name": "no spaces" })).await.0, StatusCode::BAD_REQUEST);
    let other = srv.post("/v1/auth/register", None, json!({ "name": "other" })).await.1;
    let other: Tokens = serde_json::from_value(other).unwrap();
    assert_eq!(srv.req(M::PATCH, "/v1/me", &other.access, Some(json!({ "name": "YESSINE" }))).await.0, StatusCode::CONFLICT);

    // A second device: the first shows a code, the second claims it once.
    let (s, pair) = srv.req(M::POST, "/v1/auth/pair", &t.access, None).await;
    assert_eq!(s, StatusCode::OK);
    let code = pair["code"].as_str().unwrap().to_lowercase();
    let (s, second) = srv.post("/v1/auth/pair/claim", None, json!({ "code": code, "device": "ipad" })).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(second["user"]["id"], json!(t.user.id));
    assert_eq!(srv.post("/v1/auth/pair/claim", None, json!({ "code": code })).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(srv.post("/v1/auth/pair/claim", None, json!({ "code": "ZZZZZZ" })).await.0, StatusCode::UNAUTHORIZED);
}
