//! The social layer (docs/social.md) end to end against a real Postgres, like tests/api.rs.
//! Mostly the privacy rules: who sees what of whom, and what a block, a request or a decline changes.

use std::{sync::Arc, time::Duration};

use futures::{SinkExt, StreamExt};
use kinora_server::{AppState, Config, MIGRATOR, app, mail::MemoryMailer, sessions::Hub};
use reqwest::{Method as M, StatusCode};
use serde_json::{Value, json};
use sqlx::{Connection, PgConnection, PgPool, postgres::PgPoolOptions};
use tokio_tungstenite::tungstenite::Message;

struct Server {
    base: String,
    http: reqwest::Client,
    db: PgPool,
}

struct User {
    id: String,
    name: String,
    token: String,
}

async fn server() -> Server {
    let admin = std::env::var("TEST_DATABASE_URL").expect("TEST_DATABASE_URL (see scripts/test.sh)");
    let name = format!("kt_{}", uuid::Uuid::new_v4().simple());
    let mut conn = PgConnection::connect(&admin).await.unwrap();
    sqlx::query(&format!("create database {name}")).execute(&mut conn).await.unwrap();
    let url = format!("{}/{name}", admin.rsplit_once('/').unwrap().0);
    let db = PgPoolOptions::new().max_connections(5).connect(&url).await.unwrap();
    MIGRATOR.run(&db).await.unwrap();
    let cfg = Config {
        bind: "127.0.0.1:0".parse().unwrap(),
        database_url: url,
        jwt_secret: "test-secret-test-secret-test-secret!".into(),
        code_pepper: "pepper".into(),
        log_codes: false,
        ota_pubkey: None,
    };
    let state = AppState {
        db: db.clone(),
        cfg: Arc::new(cfg),
        mailer: Arc::new(Arc::new(MemoryMailer::default())),
        hub: Arc::new(Hub::default()),
        live: Default::default(),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app(state)).await.unwrap() });
    Server { base, http: reqwest::Client::new(), db }
}

fn song(id: &str, title: &str, artist: &str) -> Value {
    json!({ "id": id, "title": title, "artist": artist, "cover": format!("https://covers.test/{id}.jpg"), "duration": 200.0 })
}

impl Server {
    /// A new name-only account (each from its own address: sign-ups are limited per address).
    async fn user(&self, name: &str) -> User {
        let ip = format!("10.{}.{}.{}", rand::random::<u8>(), rand::random::<u8>(), rand::random::<u8>());
        let res = self
            .http
            .post(format!("{}/v1/auth/register", self.base))
            .header("x-forwarded-for", ip)
            .json(&json!({ "name": name, "device": "test" }))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "register {name}");
        let t: Value = res.json().await.unwrap();
        User { id: t["user"]["id"].as_str().unwrap().into(), name: name.into(), token: t["access"].as_str().unwrap().into() }
    }

    async fn call(&self, method: M, path: &str, user: &User, body: Option<Value>) -> (StatusCode, Value) {
        let mut r = self.http.request(method, format!("{}{path}", self.base)).bearer_auth(&user.token);
        if let Some(b) = body {
            r = r.json(&b);
        }
        let res = r.send().await.unwrap();
        let status = res.status();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str, user: &User) -> (StatusCode, Value) {
        self.call(M::GET, path, user, None).await
    }

    async fn post(&self, path: &str, user: &User, body: Value) -> (StatusCode, Value) {
        self.call(M::POST, path, user, Some(body)).await
    }

    async fn del(&self, path: &str, user: &User) -> StatusCode {
        self.call(M::DELETE, path, user, None).await.0
    }

    /// The body of a GET that must work.
    async fn ok(&self, path: &str, user: &User) -> Value {
        let (s, v) = self.get(path, user).await;
        assert_eq!(s, StatusCode::OK, "GET {path} as {}: {v}", user.name);
        v
    }

    async fn public(&self, user: &User) {
        assert_eq!(self.call(M::PATCH, "/v1/me/profile", user, Some(json!({ "public": true }))).await.0, StatusCode::OK);
    }

    /// `a` follows `b`, whose answer must be `expect` ("yes" or "requested").
    async fn follow(&self, a: &User, b: &User, expect: &str) {
        let (s, v) = self.post(&format!("/v1/users/{}/follow", b.name), a, json!({})).await;
        assert_eq!((s, v["following"].as_str()), (StatusCode::OK, Some(expect)), "{} follows {}", a.name, b.name);
    }

    /// `a` follows `b` for good, whatever `b`'s privacy.
    async fn follows(&self, a: &User, b: &User) {
        let (_, v) = self.post(&format!("/v1/users/{}/follow", b.name), a, json!({})).await;
        if v["following"] == "requested" {
            assert_eq!(self.post(&format!("/v1/me/requests/{}/accept", a.name), b, json!({})).await.0, StatusCode::NO_CONTENT);
        }
    }

    /// Syncs a like the way the app does (library.ts: the document is `{track, at}`).
    async fn like(&self, user: &User, track: Value, at: i64) {
        let key = track["id"].as_str().unwrap().to_string();
        let (s, _) = self.call(M::PUT, &format!("/v1/library/like/{key}"), user, Some(json!({ "body": { "track": track, "at": at } }))).await;
        assert_eq!(s, StatusCode::OK);
    }

    async fn now(&self, user: &User, track: Value, playing: bool) {
        assert_eq!(self.post("/v1/me/now", user, json!({ "track": track, "playing": playing })).await.0, StatusCode::NO_CONTENT);
    }

    /// The conversation between `a` and `b`, as `a` sees it.
    async fn conversation(&self, a: &User, b: &User) -> Value {
        let (s, c) = self.post("/v1/conversations", a, json!({ "to": b.name })).await;
        assert_eq!(s, StatusCode::OK, "{c}");
        c
    }

    async fn say(&self, user: &User, conversation: &Value, text: &str) -> (StatusCode, Value) {
        self.post(&format!("/v1/conversations/{}/messages", conversation["id"].as_str().unwrap()), user, json!({ "text": text })).await
    }

    async fn unread(&self, user: &User) -> Value {
        self.ok("/v1/me/unread", user).await
    }
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|u| u["name"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_private_profile_shows_its_content_only_to_accepted_followers() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    srv.like(&bob, song("l1", "Older", "Tchami"), 1000).await;
    srv.like(&bob, song("l2", "Newer", "Malaa"), 2000).await;
    let list = json!({ "id": "PL1", "name": "Night", "tracks": [song("t1", "One", "A"), song("t2", "Two", "B")], "created": 1, "updated": 2 });
    srv.call(M::PUT, "/v1/library/playlist/PL1", &bob, Some(json!({ "body": list }))).await;
    srv.now(&bob, song("n1", "Playing", "Now"), true).await;

    // A stranger finds the card and nothing else.
    let p = srv.ok("/v1/users/bob", &ana).await;
    assert_eq!((p["name"].as_str(), p["public"].as_bool(), p["visible"].as_bool()), (Some("bob"), Some(false), Some(false)));
    assert_eq!((&p["likes"], &p["playlists"], &p["now"]), (&Value::Null, &Value::Null, &Value::Null));
    assert_eq!(p["rel"], json!({ "following": "none", "follows_me": false }));
    assert_eq!(p["seed"], json!(bob.id));
    for path in ["/v1/users/bob/followers", "/v1/users/bob/following", "/v1/users/bob/playlists/PL1"] {
        assert_eq!(srv.get(path, &ana).await.0, StatusCode::FORBIDDEN, "{path}");
    }
    assert_eq!(srv.get("/v1/users/nobody", &ana).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.post("/v1/users/ana/follow", &ana, json!({})).await.0, StatusCode::BAD_REQUEST);

    // Following a private profile is a request: nothing shows yet, and it can be cancelled or declined.
    srv.follow(&ana, &bob, "requested").await;
    srv.follow(&ana, &bob, "requested").await;
    let p = srv.ok("/v1/users/BOB", &ana).await;
    assert_eq!((p["rel"]["following"].as_str(), &p["likes"], p["followers"].as_i64()), (Some("requested"), &Value::Null, Some(0)));
    assert_eq!(names(&srv.ok("/v1/me/requests", &bob).await), ["ana"]);
    assert_eq!(srv.unread(&bob).await["follow_requests"], 1);
    assert_eq!(srv.del("/v1/users/bob/follow", &ana).await, StatusCode::NO_CONTENT);
    assert!(names(&srv.ok("/v1/me/requests", &bob).await).is_empty());
    srv.follow(&ana, &bob, "requested").await;
    assert_eq!(srv.del("/v1/me/requests/ana", &bob).await, StatusCode::NO_CONTENT);
    let p = srv.ok("/v1/users/bob", &ana).await;
    assert_eq!((p["rel"]["following"].as_str(), p["visible"].as_bool()), (Some("none"), Some(false)));

    // Accepted: the likes (newest first), the playlists, what plays, the lists.
    srv.follow(&ana, &bob, "requested").await;
    assert_eq!(srv.post("/v1/me/requests/ana/accept", &bob, json!({})).await.0, StatusCode::NO_CONTENT);
    assert_eq!(srv.post("/v1/me/requests/ana/accept", &bob, json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.unread(&bob).await["follow_requests"], 0);
    let p = srv.ok("/v1/users/bob", &ana).await;
    assert_eq!((p["visible"].as_bool(), p["rel"]["following"].as_str(), p["followers"].as_i64()), (Some(true), Some("yes"), Some(1)));
    let likes: Vec<_> = p["likes"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(likes, ["l2", "l1"]);
    assert_eq!(p["likes"][0], song("l2", "Newer", "Malaa"));
    assert_eq!(p["playlists"], json!([{ "id": "PL1", "name": "Night", "count": 2, "cover": "https://covers.test/t1.jpg" }]));
    assert_eq!((p["now"]["track"]["id"].as_str(), p["now"]["playing"].as_bool()), (Some("n1"), Some(true)));
    let full = srv.ok("/v1/users/bob/playlists/PL1", &ana).await;
    assert_eq!((full["name"].as_str(), full["tracks"].as_array().unwrap().len()), (Some("Night"), 2));
    assert_eq!(srv.get("/v1/users/bob/playlists/nope", &ana).await.0, StatusCode::NOT_FOUND);
    assert_eq!(names(&srv.ok("/v1/users/bob/followers", &ana).await), ["ana"]);
    assert_eq!(names(&srv.ok("/v1/users/ana/following", &ana).await), ["bob"]);

    // It goes one way: bob doesn't follow ana, so her profile stays closed to him.
    let p = srv.ok("/v1/users/ana", &bob).await;
    assert_eq!((p["visible"].as_bool(), p["rel"]["follows_me"].as_bool(), &p["likes"]), (Some(false), Some(true), &Value::Null));
    assert_eq!(srv.get("/v1/users/ana/following", &bob).await.0, StatusCode::FORBIDDEN);

    // Removed as a follower: closed again.
    assert_eq!(srv.del("/v1/me/followers/ana", &bob).await, StatusCode::NO_CONTENT);
    let p = srv.ok("/v1/users/bob", &ana).await;
    assert_eq!((p["visible"].as_bool(), p["rel"]["following"].as_str(), &p["playlists"], &p["now"]), (Some(false), Some("none"), &Value::Null, &Value::Null));
    assert_eq!(srv.get("/v1/users/bob/playlists/PL1", &ana).await.0, StatusCode::FORBIDDEN);

    // The owner always sees their own.
    let p = srv.ok("/v1/users/bob", &bob).await;
    assert_eq!((p["visible"].as_bool(), p["likes"].as_array().unwrap().len()), (Some(true), 2));
}

#[tokio::test]
async fn going_public_accepts_pending_requests_and_public_profiles_are_open() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let cy = srv.user("cy").await;
    let dee = srv.user("dee").await;
    srv.like(&bob, song("l1", "Song", "Artist"), 1).await;

    let me = srv.ok("/v1/me/profile", &bob).await;
    assert_eq!((me["public"].as_bool(), me["share_listening"].as_bool(), me["name"].as_str()), (Some(false), Some(true), Some("bob")));
    srv.follow(&ana, &bob, "requested").await;

    let (s, me) = srv.call(M::PATCH, "/v1/me/profile", &bob, Some(json!({ "public": true, "display": " Bob B ", "bio": "hi" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((me["public"].as_bool(), me["display"].as_str(), me["bio"].as_str(), me["followers"].as_i64()), (Some(true), Some("Bob B"), Some("hi"), Some(1)));
    assert!(names(&srv.ok("/v1/me/requests", &bob).await).is_empty());
    assert_eq!(srv.ok("/v1/users/bob", &ana).await["rel"]["following"], "yes");

    // A public profile is followed at once, and open to people who don't follow it.
    srv.follow(&cy, &bob, "yes").await;
    let p = srv.ok("/v1/users/bob", &dee).await;
    assert_eq!((p["visible"].as_bool(), p["likes"].as_array().unwrap().len(), p["rel"]["following"].as_str()), (Some(true), 1, Some("none")));
    assert_eq!(names(&srv.ok("/v1/users/bob/followers", &dee).await), ["cy", "ana"]);

    // Private again: the followers stay, strangers are out.
    let (_, me) = srv.call(M::PATCH, "/v1/me/profile", &bob, Some(json!({ "public": false, "bio": "" }))).await;
    assert_eq!((me["public"].as_bool(), &me["bio"], me["display"].as_str()), (Some(false), &Value::Null, Some("Bob B")));
    assert_eq!(srv.ok("/v1/users/bob", &ana).await["visible"], true);
    assert_eq!(srv.ok("/v1/users/bob", &dee).await["likes"], Value::Null);
    srv.follow(&dee, &bob, "requested").await;

    assert_eq!(srv.call(M::PATCH, "/v1/me/profile", &bob, Some(json!({ "bio": "x".repeat(151) }))).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(srv.call(M::PATCH, "/v1/me/profile", &bob, Some(json!({ "public": "yes" }))).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_block_hides_both_from_each_other_everywhere() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    srv.public(&ana).await;
    srv.public(&bob).await;
    srv.follows(&ana, &bob).await;
    srv.follows(&bob, &ana).await;
    let conv = srv.conversation(&ana, &bob).await;
    assert_eq!(srv.say(&ana, &conv, "hello").await.0, StatusCode::OK);
    assert_eq!(srv.unread(&bob).await["messages"], 1);
    let path = format!("/v1/conversations/{}/messages", conv["id"].as_str().unwrap());

    assert_eq!(srv.post("/v1/users/ana/block", &bob, json!({})).await.0, StatusCode::NO_CONTENT);
    assert_eq!(srv.post("/v1/users/bob/block", &bob, json!({})).await.0, StatusCode::BAD_REQUEST);

    // Profiles: unknown to each other.
    assert_eq!(srv.get("/v1/users/bob", &ana).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.get("/v1/users/ana", &bob).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.get("/v1/users/bob/followers", &ana).await.0, StatusCode::NOT_FOUND);
    // Search and suggestions (both are public and new: they would be suggested).
    assert!(names(&srv.ok("/v1/users/search?q=bob", &ana).await).is_empty());
    assert!(names(&srv.ok("/v1/users/search?q=ana", &bob).await).is_empty());
    assert!(names(&srv.ok("/v1/users/suggested", &ana).await).is_empty());
    assert!(names(&srv.ok("/v1/users/suggested", &bob).await).is_empty());
    // The follows are gone both ways, and can't be made again.
    for u in [&ana, &bob] {
        let me = srv.ok("/v1/me/profile", u).await;
        assert_eq!((me["followers"].as_i64(), me["following"].as_i64()), (Some(0), Some(0)));
        assert!(srv.ok("/v1/me/friends/now", u).await.as_array().unwrap().is_empty());
    }
    assert_eq!(srv.post("/v1/users/bob/follow", &ana, json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.post("/v1/users/ana/follow", &bob, json!({})).await.0, StatusCode::NOT_FOUND);
    // Messages are refused both ways, and the conversation is gone from both inboxes and badges.
    assert_eq!(srv.say(&ana, &conv, "still there?").await.0, StatusCode::FORBIDDEN);
    assert_eq!(srv.say(&bob, &conv, "no").await.0, StatusCode::FORBIDDEN);
    assert_eq!(srv.post("/v1/conversations", &ana, json!({ "to": "bob" })).await.0, StatusCode::NOT_FOUND);
    for u in [&ana, &bob] {
        assert_eq!(srv.get(&path, u).await.0, StatusCode::NOT_FOUND);
        assert!(srv.ok("/v1/conversations", u).await.as_array().unwrap().is_empty());
        assert!(srv.ok("/v1/conversations?requests=1", u).await.as_array().unwrap().is_empty());
    }
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 0, "requests": 0, "follow_requests": 0 }));
    // Only the one who blocked sees it in their list.
    assert_eq!(names(&srv.ok("/v1/me/blocks", &bob).await), ["ana"]);
    assert!(names(&srv.ok("/v1/me/blocks", &ana).await).is_empty());

    // A pending request is removed by a block too.
    let cy = srv.user("cy").await;
    srv.follow(&ana, &cy, "requested").await;
    assert_eq!(srv.post("/v1/users/ana/block", &cy, json!({})).await.0, StatusCode::NO_CONTENT);
    assert!(names(&srv.ok("/v1/me/requests", &cy).await).is_empty());

    // Unblocked: findable again, but the follows don't come back.
    assert_eq!(srv.del("/v1/users/ana/block", &bob).await, StatusCode::NO_CONTENT);
    let p = srv.ok("/v1/users/bob", &ana).await;
    assert_eq!(p["rel"], json!({ "following": "none", "follows_me": false }));
    assert_eq!(names(&srv.ok("/v1/users/search?q=bob", &ana).await), ["bob"]);
    assert_eq!(srv.ok(&path, &bob).await.as_array().unwrap().len(), 1);

    // Reports are stored.
    assert_eq!(srv.post("/v1/users/ana/report", &bob, json!({ "reason": "spam" })).await.0, StatusCode::NO_CONTENT);
    assert_eq!(srv.post("/v1/users/ana/report", &bob, json!({ "reason": "x".repeat(501) })).await.0, StatusCode::BAD_REQUEST);
    let stored: i64 = sqlx::query_scalar("select count(*) from reports where reason = 'spam'").fetch_one(&srv.db).await.unwrap();
    assert_eq!(stored, 1);
}

#[tokio::test]
async fn a_message_from_someone_you_dont_follow_is_a_request() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;

    let conv = srv.conversation(&ana, &bob).await;
    assert_eq!((conv["with"]["name"].as_str(), &conv["last"], conv["unread"].as_i64(), conv["request"].as_bool()), (Some("bob"), &Value::Null, Some(0), Some(false)));
    assert_eq!(srv.conversation(&ana, &bob).await["id"], conv["id"]);
    assert_eq!(srv.conversation(&bob, &ana).await["id"], conv["id"]);
    assert_eq!(srv.post("/v1/conversations", &ana, json!({ "to": "ana" })).await.0, StatusCode::BAD_REQUEST);
    // Nothing written yet: nothing listed.
    assert!(srv.ok("/v1/conversations?requests=1", &bob).await.as_array().unwrap().is_empty());

    let (s, first) = srv.say(&ana, &conv, " hi bob ").await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((first["text"].as_str(), first["kind"].as_str(), first["author"].as_str(), &first["conversation"]), (Some("hi bob"), Some("text"), Some(ana.id.as_str()), &conv["id"]));
    let id = conv["id"].as_str().unwrap();

    // For bob it is a request: not in the inbox, no unread count.
    assert!(srv.ok("/v1/conversations", &bob).await.as_array().unwrap().is_empty());
    let reqs = srv.ok("/v1/conversations?requests=1", &bob).await;
    assert_eq!(reqs.as_array().unwrap().len(), 1);
    assert_eq!((reqs[0]["request"].as_bool(), reqs[0]["unread"].as_i64(), reqs[0]["last"]["text"].as_str(), reqs[0]["with"]["name"].as_str()), (Some(true), Some(0), Some("hi bob"), Some("ana")));
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 0, "requests": 1, "follow_requests": 0 }));
    // For ana it is a conversation like any other.
    let mine = srv.ok("/v1/conversations", &ana).await;
    assert_eq!((mine[0]["request"].as_bool(), mine[0]["unread"].as_i64()), (Some(false), Some(0)));
    assert!(srv.ok("/v1/conversations?requests=1", &ana).await.as_array().unwrap().is_empty());

    // Bob looks at it: ana can't tell.
    assert_eq!(srv.ok(&format!("/v1/conversations/{id}/messages"), &bob).await.as_array().unwrap().len(), 1);
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/read"), &bob, json!({ "upto": first["id"] })).await.0, StatusCode::NO_CONTENT);
    assert_eq!(srv.ok("/v1/conversations", &ana).await[0]["seen"], Value::Null);

    // Accepted: in the inbox, counted, and reading now shows.
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/accept"), &bob, json!({})).await.0, StatusCode::NO_CONTENT);
    assert!(srv.ok("/v1/conversations?requests=1", &bob).await.as_array().unwrap().is_empty());
    assert_eq!(srv.ok("/v1/conversations", &bob).await[0]["unread"], 1);
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 1, "requests": 0, "follow_requests": 0 }));
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/read"), &bob, json!({ "upto": first["id"] })).await.0, StatusCode::NO_CONTENT);
    assert_eq!(srv.unread(&bob).await["messages"], 0);
    assert_eq!(srv.ok("/v1/conversations", &ana).await[0]["seen"], first["id"]);
    assert_eq!(srv.say(&bob, &conv, "hi ana").await.0, StatusCode::OK);
    assert_eq!(srv.unread(&ana).await["messages"], 1);

    // A track, and what is refused.
    let (s, m) = srv.post(&format!("/v1/conversations/{id}/messages"), &ana, json!({ "track": { "id": "v1", "title": "T", "artist": "A", "extra": 1 } })).await;
    assert_eq!((s, m["kind"].as_str(), &m["text"]), (StatusCode::OK, Some("track"), &Value::Null));
    assert_eq!(m["track"], json!({ "id": "v1", "title": "T", "artist": "A", "cover": null, "duration": null }));
    for bad in [json!({}), json!({ "text": "  " }), json!({ "text": "x".repeat(2001) }), json!({ "track": { "title": "no id" } })] {
        assert_eq!(srv.post(&format!("/v1/conversations/{id}/messages"), &ana, bad).await.0, StatusCode::BAD_REQUEST);
    }

    // Deleted for ana: gone for her, still there for bob, and back with only what comes after.
    assert_eq!(srv.del(&format!("/v1/conversations/{id}"), &ana).await, StatusCode::NO_CONTENT);
    assert!(srv.ok("/v1/conversations", &ana).await.as_array().unwrap().is_empty());
    assert!(srv.ok(&format!("/v1/conversations/{id}/messages"), &ana).await.as_array().unwrap().is_empty());
    assert_eq!(srv.unread(&ana).await["messages"], 0);
    assert_eq!(srv.ok(&format!("/v1/conversations/{id}/messages"), &bob).await.as_array().unwrap().len(), 3);
    assert_eq!(srv.say(&bob, &conv, "again").await.0, StatusCode::OK);
    let back = srv.ok("/v1/conversations", &ana).await;
    assert_eq!((back[0]["unread"].as_i64(), back[0]["request"].as_bool()), (Some(1), Some(false)));
    let left: Vec<_> = srv.ok(&format!("/v1/conversations/{id}/messages"), &ana).await.as_array().unwrap().iter().map(|m| m["text"].clone()).collect();
    assert_eq!(left, [json!("again")]);
}

#[tokio::test]
async fn a_declined_request_refuses_the_sender_until_they_follow_each_other() {
    let srv = server().await;
    let bob = srv.user("bob").await;
    let cy = srv.user("cy").await;
    let conv = srv.conversation(&cy, &bob).await;
    let id = conv["id"].as_str().unwrap();
    assert_eq!(srv.say(&cy, &conv, "yo").await.0, StatusCode::OK);
    assert_eq!(srv.unread(&bob).await["requests"], 1);

    // Declined: gone for bob, cy is refused and can't tell whether it was read.
    assert_eq!(srv.del(&format!("/v1/conversations/{id}"), &bob).await, StatusCode::NO_CONTENT);
    assert!(srv.ok("/v1/conversations?requests=1", &bob).await.as_array().unwrap().is_empty());
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 0, "requests": 0, "follow_requests": 0 }));
    assert_eq!(srv.say(&cy, &conv, "hello?").await.0, StatusCode::FORBIDDEN);
    assert_eq!(srv.ok("/v1/conversations", &cy).await[0]["seen"], Value::Null);
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/accept"), &bob, json!({})).await.0, StatusCode::NOT_FOUND);

    // One follow is not enough.
    srv.follows(&cy, &bob).await;
    assert_eq!(srv.say(&cy, &conv, "please").await.0, StatusCode::FORBIDDEN);
    // Both: cy may write again, straight to the inbox, and bob only gets what is new.
    srv.follows(&bob, &cy).await;
    assert_eq!(srv.say(&cy, &conv, "friends now").await.0, StatusCode::OK);
    let inbox = srv.ok("/v1/conversations", &bob).await;
    assert_eq!((inbox[0]["request"].as_bool(), inbox[0]["unread"].as_i64()), (Some(false), Some(1)));
    assert_eq!(srv.ok(&format!("/v1/conversations/{id}/messages"), &bob).await.as_array().unwrap().len(), 1);
    assert_eq!(srv.ok(&format!("/v1/conversations/{id}/messages"), &cy).await.as_array().unwrap().len(), 2);

    // Someone bob follows writes straight to his inbox.
    let dee = srv.user("dee").await;
    srv.follows(&bob, &dee).await;
    let c = srv.conversation(&dee, &bob).await;
    assert_eq!(srv.say(&dee, &c, "hey").await.0, StatusCode::OK);
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 2, "requests": 0, "follow_requests": 0 }));

    // A request stops being one when bob follows its sender, or answers it.
    let eve = srv.user("eve").await;
    let c = srv.conversation(&eve, &bob).await;
    srv.say(&eve, &c, "hi").await;
    assert_eq!(srv.unread(&bob).await["requests"], 1);
    srv.follows(&bob, &eve).await;
    assert_eq!(srv.unread(&bob).await, json!({ "messages": 3, "requests": 0, "follow_requests": 0 }));
    let fay = srv.user("fay").await;
    let c = srv.conversation(&fay, &bob).await;
    srv.say(&fay, &c, "hi").await;
    assert_eq!(srv.unread(&bob).await["requests"], 1);
    assert_eq!(srv.say(&bob, &c, "hi fay").await.0, StatusCode::OK);
    assert_eq!(srv.unread(&bob).await["requests"], 0);
    assert_eq!(names(&Value::Array(srv.ok("/v1/conversations", &bob).await.as_array().unwrap().iter().map(|c| c["with"].clone()).collect())), ["fay", "eve", "dee", "cy"]);
}

#[tokio::test]
async fn a_conversation_exists_only_for_its_two_members() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let cy = srv.user("cy").await;
    let conv = srv.conversation(&ana, &bob).await;
    let id = conv["id"].as_str().unwrap();
    let mut ids = vec![];
    for i in 0..5 {
        ids.push(srv.say(&ana, &conv, &format!("m{i}")).await.1["id"].as_i64().unwrap());
    }

    assert_eq!(srv.get(&format!("/v1/conversations/{id}/messages"), &cy).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.say(&cy, &conv, "let me in").await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/read"), &cy, json!({ "upto": ids[4] })).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.post(&format!("/v1/conversations/{id}/accept"), &cy, json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(srv.del(&format!("/v1/conversations/{id}"), &cy).await, StatusCode::NOT_FOUND);
    assert!(srv.ok("/v1/conversations", &cy).await.as_array().unwrap().is_empty());
    assert!(srv.ok("/v1/conversations?requests=1", &cy).await.as_array().unwrap().is_empty());
    assert_eq!(srv.get(&format!("/v1/conversations/{}/messages", uuid::Uuid::new_v4()), &ana).await.0, StatusCode::NOT_FOUND);
    assert_eq!(self::raw_status(&srv, &format!("/v1/conversations/{id}/messages")).await, StatusCode::UNAUTHORIZED);
    // Nothing of it was touched.
    assert_eq!(srv.ok(&format!("/v1/conversations/{id}/messages"), &bob).await.as_array().unwrap().len(), 5);

    // Pages, newest last.
    let page = srv.ok(&format!("/v1/conversations/{id}/messages?limit=2"), &bob).await;
    assert_eq!(page.as_array().unwrap().iter().map(|m| m["id"].as_i64().unwrap()).collect::<Vec<_>>(), ids[3..5]);
    let page = srv.ok(&format!("/v1/conversations/{id}/messages?limit=2&before={}", ids[3]), &bob).await;
    assert_eq!(page.as_array().unwrap().iter().map(|m| m["id"].as_i64().unwrap()).collect::<Vec<_>>(), ids[1..3]);
}

async fn raw_status(srv: &Server, path: &str) -> StatusCode {
    srv.http.get(format!("{}{path}", srv.base)).send().await.unwrap().status()
}

#[tokio::test]
async fn messages_and_follow_actions_are_rate_limited() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let conv = srv.conversation(&ana, &bob).await;
    for i in 0..30 {
        assert_eq!(srv.say(&ana, &conv, &format!("{i}")).await.0, StatusCode::OK, "message {i}");
    }
    let (s, body) = srv.say(&ana, &conv, "one too many").await;
    assert_eq!((s, body["error"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("too_many")));
    // Per sender: bob still writes.
    assert_eq!(srv.say(&bob, &conv, "calm down").await.0, StatusCode::OK);
    assert_eq!(srv.ok(&format!("/v1/conversations/{}/messages?limit=100", conv["id"].as_str().unwrap()), &bob).await.as_array().unwrap().len(), 31);

    for i in 0..30 {
        assert_eq!(srv.post("/v1/users/bob/follow", &ana, json!({})).await.0, StatusCode::OK, "follow {i}");
        assert_eq!(srv.del("/v1/users/bob/follow", &ana).await, StatusCode::NO_CONTENT, "unfollow {i}");
    }
    assert_eq!(srv.post("/v1/users/bob/follow", &ana, json!({})).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(srv.post("/v1/users/bob/block", &ana, json!({})).await.0, StatusCode::TOO_MANY_REQUESTS);
    assert!(names(&srv.ok("/v1/me/requests", &bob).await).is_empty());
}

#[tokio::test]
async fn friends_listening_respects_follows_sharing_and_staleness() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let cy = srv.user("cy").await;
    let dee = srv.user("dee").await;
    let eve = srv.user("eve").await;
    srv.public(&bob).await;
    srv.public(&eve).await;
    srv.follows(&ana, &bob).await;
    srv.follows(&ana, &cy).await;
    srv.follow(&ana, &dee, "requested").await;
    for (u, id) in [(&bob, "b1"), (&cy, "c1"), (&dee, "d1"), (&eve, "e1")] {
        srv.now(u, song(id, "Song", "Artist"), true).await;
    }

    let who = |v: &Value| v.as_array().unwrap().iter().map(|n| (n["user"]["name"].as_str().unwrap().to_string(), n["playing"].as_bool().unwrap())).collect::<Vec<_>>();
    let t = |name: &str, playing: bool| (name.to_string(), playing);
    // Only people I follow for good: not the pending dee, not the public eve I don't follow.
    let now = srv.ok("/v1/me/friends/now", &ana).await;
    assert_eq!(who(&now), [t("cy", true), t("bob", true)]);
    assert_eq!((now[0]["track"]["id"].as_str(), now[0]["user"]["rel"]["following"].as_str()), (Some("c1"), Some("yes")));
    assert!(now[0]["at"].as_i64().unwrap() > 1_700_000_000_000);
    assert_eq!(srv.ok("/v1/users/dee", &ana).await["now"], Value::Null);
    // A public profile shows it on the profile, to anyone.
    assert_eq!(srv.ok("/v1/users/eve", &ana).await["now"]["track"]["id"], "e1");

    // Sharing off: hidden from the feed and from the profile, even for a follower. Still hers.
    assert_eq!(srv.call(M::PATCH, "/v1/me/profile", &cy, Some(json!({ "share_listening": false }))).await.1["share_listening"], false);
    assert_eq!(who(&srv.ok("/v1/me/friends/now", &ana).await), [t("bob", true)]);
    let p = srv.ok("/v1/users/cy", &ana).await;
    assert_eq!((p["visible"].as_bool(), &p["now"]), (Some(true), &Value::Null));
    assert_eq!(srv.ok("/v1/users/cy", &cy).await["now"]["track"]["id"], "c1");
    srv.call(M::PATCH, "/v1/me/profile", &cy, Some(json!({ "share_listening": true }))).await;

    // Stale: playing but silent for over 15 minutes is "played last", after whoever plays now.
    sqlx::query("update now_playing set at = now() - interval '16 minutes' where user_id = $1::uuid").bind(&bob.id).execute(&srv.db).await.unwrap();
    sqlx::query("update now_playing set at = now() - interval '14 minutes' where user_id = $1::uuid").bind(&cy.id).execute(&srv.db).await.unwrap();
    assert_eq!(who(&srv.ok("/v1/me/friends/now", &ana).await), [t("cy", true), t("bob", false)]);
    assert_eq!(srv.ok("/v1/users/bob", &ana).await["now"]["playing"], false);

    // Paused, then cleared.
    srv.now(&cy, song("c2", "Other", "Artist"), false).await;
    srv.now(&bob, song("b2", "Back", "Artist"), true).await;
    let now = srv.ok("/v1/me/friends/now", &ana).await;
    assert_eq!(who(&now), [t("bob", true), t("cy", false)]);
    assert_eq!(now[1]["track"]["id"], "c2");
    assert_eq!(srv.post("/v1/me/now", &bob, json!({ "track": null, "playing": false })).await.0, StatusCode::NO_CONTENT);
    assert_eq!(who(&srv.ok("/v1/me/friends/now", &ana).await), [t("cy", false)]);
    assert_eq!(srv.post("/v1/me/now", &bob, json!({ "track": { "title": "no id" }, "playing": true })).await.0, StatusCode::BAD_REQUEST);

    // Unfollowed (or removed by them): gone.
    srv.del("/v1/users/cy/follow", &ana).await;
    assert!(srv.ok("/v1/me/friends/now", &ana).await.as_array().unwrap().is_empty());
}

#[tokio::test]
async fn suggestions_come_from_friends_shared_artists_and_new_public_profiles() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let lea = srv.user("lea").await;
    let cy = srv.user("cy").await; // private, followed by bob
    let dee = srv.user("dee").await; // public, followed by bob and lea
    let eve = srv.user("eve").await; // public, likes what ana likes
    let fay = srv.user("fay").await; // private, likes what ana likes: must not show
    let gus = srv.user("gus").await; // public, nothing in common
    let _hal = srv.user("hal").await; // private, nothing in common
    let ivy = srv.user("ivy").await; // followed by bob, but ana already asked
    let jo = srv.user("jo").await; // public, blocked by ana
    let kim = srv.user("kim").await; // public, blocked ana
    for u in [&bob, &lea, &dee, &eve, &gus, &jo, &kim] {
        srv.public(u).await;
    }
    srv.follows(&ana, &bob).await;
    srv.follows(&ana, &lea).await;
    srv.follows(&bob, &cy).await;
    srv.follows(&bob, &dee).await;
    srv.follows(&lea, &dee).await;
    srv.follows(&bob, &ivy).await;
    srv.follow(&ana, &ivy, "requested").await;
    srv.follows(&bob, &jo).await;
    srv.post("/v1/users/jo/block", &ana, json!({})).await;
    srv.post("/v1/users/ana/block", &kim, json!({})).await;
    srv.like(&ana, song("a1", "Adieu", "tchami"), 1).await;
    srv.like(&ana, song("a2", "Else", "Someone"), 2).await;
    srv.like(&eve, song("e1", "Buenos Aires", "Tchami"), 1).await;
    srv.like(&fay, song("f1", "Adieu", "Tchami"), 1).await;
    srv.like(&gus, song("g1", "Song", "Nobody"), 1).await;

    let s = srv.ok("/v1/users/suggested", &ana).await;
    let got: Vec<(&str, &str)> = s.as_array().unwrap().iter().map(|u| (u["name"].as_str().unwrap(), u["reason"].as_str().unwrap())).collect();
    assert_eq!(
        got,
        [("dee", "Followed by bob and 1 more"), ("cy", "Followed by bob"), ("eve", "Also likes Tchami"), ("gus", "New on Kinora")],
        "friends of friends, then shared artists, then new public profiles; never me, people I follow or asked, blocks, or a private profile's likes"
    );
    assert_eq!(s[1]["public"], false);
    assert_eq!(s[0]["rel"], json!({ "following": "none", "follows_me": false }));
    let _ = fay;

    // Followed: no longer suggested.
    srv.follows(&ana, &dee).await;
    assert!(!names(&srv.ok("/v1/users/suggested", &ana).await).contains(&"dee"));
}

#[tokio::test]
async fn search_finds_names_and_display_names() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let _bobby = srv.user("Bobby").await;
    let _kabob = srv.user("kabob").await;
    let dj = srv.user("night_owl").await;
    srv.call(M::PATCH, "/v1/me/profile", &dj, Some(json!({ "display": "DJ Bobcat" }))).await;

    // The exact name, then names starting with it, then the rest; private profiles are found too.
    assert_eq!(names(&srv.ok("/v1/users/search?q=BOB", &ana).await), ["bob", "Bobby", "kabob", "night_owl"]);
    assert_eq!(names(&srv.ok("/v1/users/search?q=owl", &ana).await), ["night_owl"]);
    // `_` and `%` are characters, not wildcards.
    assert_eq!(names(&srv.ok("/v1/users/search?q=_", &ana).await), ["night_owl"]);
    assert!(names(&srv.ok("/v1/users/search?q=%25", &ana).await).is_empty());
    // Never me, and nothing for an empty question.
    assert!(names(&srv.ok("/v1/users/search?q=ana", &ana).await).is_empty());
    assert!(names(&srv.ok("/v1/users/search?q=", &ana).await).is_empty());
    assert_eq!(srv.ok("/v1/users/search?q=bob", &ana).await[0]["id"], json!(bob.id));

    // A name can't take the place of these routes.
    let res = srv.http.post(format!("{}/v1/auth/register", srv.base)).header("x-forwarded-for", "10.9.9.9").json(&json!({ "name": "Suggested" })).send().await.unwrap();
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
}

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn ws_send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

/// The next message of type `t`, skipping others.
async fn next(ws: &mut Ws, t: &str) -> Value {
    loop {
        let msg = tokio::time::timeout(Duration::from_secs(5), ws.next()).await.unwrap_or_else(|_| panic!("no {t} in 5 s")).unwrap().unwrap();
        if let Message::Text(text) = msg {
            let v: Value = serde_json::from_str(&text).unwrap();
            if v["t"] == t {
                return v;
            }
        }
    }
}

/// Nothing of type `t` arrives for a moment.
async fn quiet(ws: &mut Ws, t: &str) {
    let got = tokio::time::timeout(Duration::from_millis(300), async {
        loop {
            if let Some(Ok(Message::Text(text))) = ws.next().await {
                let v: Value = serde_json::from_str(&text).unwrap();
                if v["t"] == t {
                    return v;
                }
            }
        }
    })
    .await;
    assert!(got.is_err(), "unexpected {t}: {got:?}");
}

/// The user's socket, signed in with a hello.
async fn socket(srv: &Server, user: &User) -> Ws {
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("{}/v1/me/socket", srv.base.replace("http", "ws"))).await.unwrap();
    ws_send(&mut ws, json!({ "t": "hello", "token": user.token })).await;
    assert_eq!(next(&mut ws, "ready").await["user"], json!(user.id));
    ws
}

#[tokio::test]
async fn the_user_socket_pushes_events_to_every_device() {
    let srv = server().await;
    let ana = srv.user("ana").await;
    let bob = srv.user("bob").await;
    let cy = srv.user("cy").await;
    let url = format!("{}/v1/me/socket", srv.base.replace("http", "ws"));

    // No token, no socket.
    let (mut bad, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    ws_send(&mut bad, json!({ "t": "hello", "token": "nope" })).await;
    assert_eq!(next(&mut bad, "error").await["message"], "unauthorized");
    assert!(tokio_tungstenite::connect_async(format!("{url}?token=nope")).await.is_err());

    // Ana on two devices (one signs in on the URL), bob on one, cy (a stranger) on one.
    let mut phone = socket(&srv, &ana).await;
    assert_eq!(next(&mut phone, "unread").await, json!({ "t": "unread", "messages": 0, "requests": 0, "follow_requests": 0 }));
    let (mut pad, _) = tokio_tungstenite::connect_async(format!("{url}?token={}", ana.token)).await.unwrap();
    assert_eq!(next(&mut pad, "ready").await["user"], json!(ana.id));
    let mut bobs = socket(&srv, &bob).await;
    let mut cys = socket(&srv, &cy).await;
    ws_send(&mut phone, json!({ "t": "ping" })).await;
    next(&mut phone, "pong").await;

    // A follow request reaches both of ana's devices, with her badge.
    srv.follow(&bob, &ana, "requested").await;
    for ws in [&mut phone, &mut pad] {
        let e = next(ws, "follow").await;
        assert_eq!((e["user"]["name"].as_str(), e["requested"].as_bool(), e["user"]["rel"]["follows_me"].as_bool()), (Some("bob"), Some(true), Some(false)));
        assert_eq!(next(ws, "unread").await["follow_requests"], 1);
    }
    srv.post("/v1/me/requests/bob/accept", &ana, json!({})).await;
    let e = next(&mut bobs, "accepted").await;
    assert_eq!((e["user"]["name"].as_str(), e["user"]["rel"]["following"].as_str()), (Some("ana"), Some("yes")));
    assert_eq!(next(&mut phone, "unread").await["follow_requests"], 0);

    // What ana plays goes to her follower, not to a stranger; nothing once she stops sharing.
    srv.now(&ana, song("n1", "Playing", "Now"), true).await;
    let e = next(&mut bobs, "now").await;
    assert_eq!((e["user"]["name"].as_str(), e["now"]["track"]["id"].as_str(), e["now"]["playing"].as_bool()), (Some("ana"), Some("n1"), Some(true)));
    quiet(&mut cys, "now").await;
    srv.call(M::PATCH, "/v1/me/profile", &ana, Some(json!({ "share_listening": false }))).await;
    assert_eq!(next(&mut bobs, "now").await["now"], Value::Null);
    srv.now(&ana, song("n2", "Secret", "Now"), true).await;
    quiet(&mut bobs, "now").await;

    // A message: to both of ana's devices and back to bob's. Ana doesn't follow bob: a request.
    let conv = srv.conversation(&bob, &ana).await;
    let id = conv["id"].as_str().unwrap();
    let (_, sent) = srv.say(&bob, &conv, "hi ana").await;
    for ws in [&mut phone, &mut pad] {
        let e = next(ws, "message").await;
        assert_eq!((e["message"]["id"].clone(), e["message"]["text"].as_str()), (sent["id"].clone(), Some("hi ana")));
        assert_eq!((e["conversation"]["with"]["name"].as_str(), e["conversation"]["request"].as_bool(), e["conversation"]["unread"].as_i64()), (Some("bob"), Some(true), Some(0)));
        assert_eq!(next(ws, "unread").await, json!({ "t": "unread", "messages": 0, "requests": 1, "follow_requests": 0 }));
    }
    let e = next(&mut bobs, "message").await;
    assert_eq!((e["conversation"]["with"]["name"].as_str(), e["conversation"]["request"].as_bool()), (Some("ana"), Some(false)));
    quiet(&mut cys, "message").await;

    // Reading a request tells bob nothing; once accepted it does.
    srv.post(&format!("/v1/conversations/{id}/read"), &ana, json!({ "upto": sent["id"] })).await;
    quiet(&mut bobs, "read").await;
    srv.post(&format!("/v1/conversations/{id}/accept"), &ana, json!({})).await;
    assert_eq!(next(&mut phone, "unread").await, json!({ "t": "unread", "messages": 1, "requests": 0, "follow_requests": 0 }));
    srv.post(&format!("/v1/conversations/{id}/read"), &ana, json!({ "upto": sent["id"] })).await;
    assert_eq!(next(&mut bobs, "read").await, json!({ "t": "read", "conversation": id, "upto": sent["id"], "by": ana.id }));
    // The tablet got the counts too, in order: conversation accepted, then read.
    for messages in [1, 0] {
        assert_eq!(next(&mut pad, "unread").await, json!({ "t": "unread", "messages": messages, "requests": 0, "follow_requests": 0 }));
    }

    // A closed device is forgotten; the other still gets everything.
    drop(pad);
    srv.say(&bob, &conv, "second").await;
    assert_eq!(next(&mut phone, "message").await["message"]["text"], "second");
}
