//! Profiles, follows, blocks, suggestions and listening activity. The contract is docs/social.md;
//! the rules that matter most are the privacy ones:
//!
//! - a profile's content (likes, playlists, listening, follower lists) is shown only when the
//!   profile is *visible*: it is public, or the viewer follows it (accepted), or it is the viewer's;
//! - a block removes the follows both ways and makes each user unknown to the other (404);
//! - nothing derived from a private profile's content (a shared artist, say) is shown to a stranger.
//!
//! Likes and playlists are read from the synced library (library.rs, kinds `like` and `playlist`),
//! so the app uploads nothing more.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post},
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
    live::Limit,
    messages::{followed, push_unread},
};

/// Listening that was "playing" but not updated for this long counts as stopped.
pub const STALE: Duration = Duration::minutes(15);
const LIST_MAX: i64 = 200;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/me/profile", get(my_profile).patch(patch_profile))
        .route("/v1/users/search", get(search))
        .route("/v1/users/suggested", get(suggested))
        .route("/v1/users/{name}", get(profile))
        .route("/v1/users/{name}/followers", get(followers))
        .route("/v1/users/{name}/following", get(following))
        .route("/v1/users/{name}/playlists/{id}", get(playlist))
        .route("/v1/users/{name}/follow", post(follow).delete(unfollow))
        .route("/v1/users/{name}/block", post(block).delete(unblock))
        .route("/v1/users/{name}/report", post(report))
        .route("/v1/me/requests", get(requests))
        .route("/v1/me/requests/{name}/accept", post(accept))
        .route("/v1/me/requests/{name}", delete(decline))
        .route("/v1/me/followers/{name}", delete(remove_follower))
        .route("/v1/me/blocks", get(blocks))
        .route("/v1/me/now", post(set_now))
        .route("/v1/me/friends/now", get(friends_now))
}

/// `u` is the other user, `$1` the viewer: neither blocked the other.
const NOT_BLOCKED: &str = "not exists (select 1 from blocks x where (x.blocker = $1 and x.blocked = u.id) or (x.blocker = u.id and x.blocked = $1))";

// ------------------------------------------------------------------ cards

#[derive(Serialize, Clone, Debug)]
pub struct Rel {
    /// "none", "requested" or "yes": whether the viewer follows this user.
    pub following: &'static str,
    pub follows_me: bool,
}

/// What anyone who can find a user sees of them.
#[derive(Serialize, Clone, Debug)]
pub struct UserCard {
    pub id: Uuid,
    pub name: String,
    pub display: Option<String>,
    pub bio: Option<String>,
    pub seed: String,
    pub public: bool,
    pub followers: i64,
    pub following: i64,
    pub rel: Rel,
    #[serde(skip)]
    pub share_listening: bool,
}

impl UserCard {
    /// Whether the viewer the card was made for may see this profile's content.
    pub fn visible_to(&self, viewer: Uuid) -> bool {
        self.id == viewer || self.public || self.rel.following == "yes"
    }

    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

type CardRow = (Uuid, String, Option<String>, Option<String>, bool, bool, i64, i64, Option<bool>, bool);

/// The cards of `ids` as `viewer` sees them, in the order of `ids` (unknown ids are left out).
/// Blocks are the caller's business: a card says nothing about them.
pub async fn cards(db: &PgPool, viewer: Uuid, ids: &[Uuid]) -> ApiResult<Vec<UserCard>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let rows: Vec<CardRow> = sqlx::query_as(
        "select u.id, coalesce(u.name, u.id::text), u.display, u.bio, u.public, u.share_listening,
                (select count(*) from follows f where f.followee = u.id and f.accepted),
                (select count(*) from follows f where f.follower = u.id and f.accepted),
                (select f.accepted from follows f where f.follower = $1 and f.followee = u.id),
                exists (select 1 from follows f where f.follower = u.id and f.followee = $1 and f.accepted)
         from unnest($2::uuid[]) with ordinality as t (id, ord)
         join users u on u.id = t.id
         order by t.ord",
    )
    .bind(viewer)
    .bind(ids)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, display, bio, public, share_listening, followers, following, mine, follows_me)| UserCard {
            id,
            name,
            display,
            bio,
            seed: id.to_string(),
            public,
            followers,
            following,
            rel: Rel {
                following: match mine {
                    Some(true) => "yes",
                    Some(false) => "requested",
                    None => "none",
                },
                follows_me,
            },
            share_listening,
        })
        .collect())
}

pub async fn card(db: &PgPool, viewer: Uuid, id: Uuid) -> ApiResult<UserCard> {
    cards(db, viewer, &[id]).await?.pop().ok_or(ApiError::NotFound)
}

fn cards_json(cards: Vec<UserCard>) -> Json<Value> {
    Json(Value::Array(cards.iter().map(UserCard::json).collect()))
}

/// The user called `name` (whatever the case); an account without a name answers to its id.
pub async fn resolve(db: &PgPool, name: &str) -> ApiResult<Uuid> {
    let name = name.trim();
    let by_id = Uuid::parse_str(name).ok();
    sqlx::query_scalar("select id from users where lower(name) = lower($1) or id = $2")
        .bind(name)
        .bind(by_id)
        .fetch_optional(db)
        .await?
        .ok_or(ApiError::NotFound)
}

/// Whether either blocked the other.
pub async fn blocked(db: &PgPool, a: Uuid, b: Uuid) -> ApiResult<bool> {
    Ok(sqlx::query_scalar(
        "select exists (select 1 from blocks where (blocker = $1 and blocked = $2) or (blocker = $2 and blocked = $1))",
    )
    .bind(a)
    .bind(b)
    .fetch_one(db)
    .await?)
}

/// The user called `name`, as long as neither blocked the other: a blocked user looks unknown.
pub async fn target(db: &PgPool, me: Uuid, name: &str) -> ApiResult<Uuid> {
    let them = resolve(db, name).await?;
    if them != me && blocked(db, me, them).await? {
        return Err(ApiError::NotFound);
    }
    Ok(them)
}

/// A track as the app shows it (`TrackView`), from whatever a client sent: only these fields, bounded.
pub fn track(v: &Value) -> Option<Value> {
    let o = v.as_object()?;
    let id = o.get("id")?.as_str()?;
    if id.is_empty() || id.len() > 64 {
        return None;
    }
    let s = |k: &str, max: usize| o.get(k).and_then(Value::as_str).map(|s| s.chars().take(max).collect::<String>());
    Some(json!({
        "id": id,
        "title": s("title", 300).unwrap_or_default(),
        "artist": s("artist", 300).unwrap_or_default(),
        "cover": s("cover", 1000),
        "duration": o.get("duration").and_then(Value::as_f64),
    }))
}

// ------------------------------------------------------------------ profiles

fn mine_json(card: &UserCard) -> Json<Value> {
    let mut v = card.json();
    v["share_listening"] = json!(card.share_listening);
    Json(v)
}

async fn my_profile(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Value>> {
    let card = cards(&s.db, me, &[me]).await?.pop().ok_or(ApiError::Unauthorized)?;
    Ok(mine_json(&card))
}

/// A text field of the profile patch: absent = unchanged, null or "" = cleared.
fn text_field(body: &serde_json::Map<String, Value>, key: &str, max: usize, too_long: &'static str) -> ApiResult<Option<Option<String>>> {
    match body.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(Value::String(raw)) => {
            let t = raw.trim();
            if t.chars().count() > max {
                return Err(ApiError::BadRequest(too_long));
            }
            Ok(Some((!t.is_empty()).then(|| t.to_string())))
        }
        Some(_) => Err(ApiError::BadRequest("display and bio are text")),
    }
}

fn bool_field(body: &serde_json::Map<String, Value>, key: &str) -> ApiResult<Option<bool>> {
    match body.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(ApiError::BadRequest("public and share_listening are true or false")),
    }
}

async fn patch_profile(State(s): State<AppState>, AuthUser(me): AuthUser, Json(req): Json<Value>) -> ApiResult<Json<Value>> {
    let body = req.as_object().ok_or(ApiError::BadRequest("a profile change is an object"))?;
    let display = text_field(body, "display", 40, "a display name is at most 40 characters")?;
    let bio = text_field(body, "bio", 150, "a bio is at most 150 characters")?;
    let public = bool_field(body, "public")?;
    let share = bool_field(body, "share_listening")?;

    let mut tx = s.db.begin().await?;
    let (was_public, was_sharing): (bool, bool) = sqlx::query_as("select public, share_listening from users where id = $1 for update")
        .bind(me)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    sqlx::query(
        "update users set
           display = case when $2 then $3 else display end,
           bio = case when $4 then $5 else bio end,
           public = coalesce($6, public),
           share_listening = coalesce($7, share_listening)
         where id = $1",
    )
    .bind(me)
    .bind(display.is_some())
    .bind(display.flatten())
    .bind(bio.is_some())
    .bind(bio.flatten())
    .bind(public)
    .bind(share)
    .execute(&mut *tx)
    .await?;
    // Going public accepts everyone who was waiting.
    let accepted: Vec<Uuid> = if public == Some(true) && !was_public {
        sqlx::query_scalar("update follows set accepted = true where followee = $1 and not accepted returning follower")
            .bind(me)
            .fetch_all(&mut *tx)
            .await?
    } else {
        vec![]
    };
    tx.commit().await?;

    for follower in &accepted {
        now_follows(&s, *follower, me).await;
    }
    if !accepted.is_empty() {
        push_unread(&s, me).await;
    }
    // Followers stop seeing the listening when it is turned off, and see it again when it is back.
    match share {
        Some(false) if was_sharing => broadcast_now(&s, me, None).await,
        Some(true) if !was_sharing => broadcast_now(&s, me, now_of(&s.db, me).await.ok().flatten()).await,
        _ => {}
    }
    Ok(mine_json(&card(&s.db, me, me).await?))
}

/// The newest likes of a user as tracks (the app's like document is `{track, at}`).
async fn likes_of(db: &PgPool, user: Uuid) -> ApiResult<Vec<Value>> {
    let bodies: Vec<Value> = sqlx::query_scalar(
        "select body from library
         where user_id = $1 and kind = 'like' and not deleted and body is not null
         order by case when jsonb_typeof(body -> 'at') = 'number' then (body ->> 'at')::numeric end desc nulls last, seq desc
         limit 30",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(bodies.iter().filter_map(|b| track(&b["track"])).collect())
}

/// A user's playlists without their tracks: `{id, name, count, cover}`, last changed first.
async fn playlists_of(db: &PgPool, user: Uuid) -> ApiResult<Vec<Value>> {
    let rows: Vec<(String, Option<String>, i32, Option<String>)> = sqlx::query_as(
        "select key, body ->> 'name',
                case when jsonb_typeof(body -> 'tracks') = 'array' then jsonb_array_length(body -> 'tracks') else 0 end,
                body -> 'tracks' -> 0 ->> 'cover'
         from library
         where user_id = $1 and kind = 'playlist' and not deleted and body is not null
         order by updated_at desc, seq desc
         limit 50",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, count, cover)| json!({ "id": id, "name": name.unwrap_or_default(), "count": count, "cover": cover }))
        .collect())
}

fn now_json(track: Value, playing: bool, at: DateTime<Utc>) -> Value {
    json!({ "track": track, "playing": playing && Utc::now() - at < STALE, "at": at.timestamp_millis() })
}

/// What a user plays (or played last), whoever asks: the caller checks who may see it.
async fn now_of(db: &PgPool, user: Uuid) -> ApiResult<Option<Value>> {
    let row: Option<(Value, bool, DateTime<Utc>)> = sqlx::query_as("select track, playing, at from now_playing where user_id = $1")
        .bind(user)
        .fetch_optional(db)
        .await?;
    Ok(row.map(|(track, playing, at)| now_json(track, playing, at)))
}

async fn profile(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    let them = target(&s.db, me, &name).await?;
    let card = card(&s.db, me, them).await?;
    let visible = card.visible_to(me);
    let mut v = card.json();
    v["visible"] = json!(visible);
    if visible {
        v["likes"] = Value::Array(likes_of(&s.db, them).await?);
        v["playlists"] = Value::Array(playlists_of(&s.db, them).await?);
        v["now"] = if them == me || card.share_listening { json!(now_of(&s.db, them).await?) } else { Value::Null };
    } else {
        v["likes"] = Value::Null;
        v["playlists"] = Value::Null;
        v["now"] = Value::Null;
    }
    Ok(Json(v))
}

/// The user called `name` if the viewer may see their content: 404 unknown or blocked, 403 not visible.
async fn visible_target(db: &PgPool, me: Uuid, name: &str) -> ApiResult<Uuid> {
    let them = target(db, me, name).await?;
    if !card(db, me, them).await?.visible_to(me) {
        return Err(ApiError::Forbidden("this profile is private"));
    }
    Ok(them)
}

/// One playlist of a visible profile, with its tracks.
async fn playlist(State(s): State<AppState>, AuthUser(me): AuthUser, Path((name, id)): Path<(String, String)>) -> ApiResult<Json<Value>> {
    let them = visible_target(&s.db, me, &name).await?;
    let body: Value = sqlx::query_scalar("select body from library where user_id = $1 and kind = 'playlist' and key = $2 and not deleted and body is not null")
        .bind(them)
        .bind(&id)
        .fetch_optional(&s.db)
        .await?
        .ok_or(ApiError::NotFound)?;
    let tracks: Vec<Value> = body["tracks"].as_array().map(|t| t.iter().filter_map(track).collect()).unwrap_or_default();
    Ok(Json(json!({ "id": id, "name": body["name"].as_str().unwrap_or_default(), "tracks": tracks })))
}

async fn follow_list(s: &AppState, me: Uuid, name: &str, sql: &str) -> ApiResult<Json<Value>> {
    let them = visible_target(&s.db, me, name).await?;
    let ids: Vec<Uuid> = sqlx::query_scalar(sql).bind(me).bind(them).bind(LIST_MAX).fetch_all(&s.db).await?;
    Ok(cards_json(cards(&s.db, me, &ids).await?))
}

async fn followers(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    let sql = format!(
        "select u.id from follows f join users u on u.id = f.follower
         where f.followee = $2 and f.accepted and {NOT_BLOCKED} order by f.created_at desc limit $3"
    );
    follow_list(&s, me, &name, &sql).await
}

async fn following(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    let sql = format!(
        "select u.id from follows f join users u on u.id = f.followee
         where f.follower = $2 and f.accepted and {NOT_BLOCKED} order by f.created_at desc limit $3"
    );
    follow_list(&s, me, &name, &sql).await
}

// ------------------------------------------------------------------ search and suggestions

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

async fn search(State(s): State<AppState>, AuthUser(me): AuthUser, Query(q): Query<SearchQuery>) -> ApiResult<Json<Value>> {
    let q: String = q.q.trim().to_lowercase().chars().take(40).collect();
    if q.is_empty() {
        return Ok(Json(json!([])));
    }
    let like = q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    let sql = format!(
        r"select u.id from users u
          where u.id <> $1 and u.name is not null
            and (lower(u.name) like $2 escape '\' or lower(u.display) like $2 escape '\')
            and {NOT_BLOCKED}
          order by (lower(u.name) = $3) desc, (lower(u.name) like $4 escape '\') desc, lower(u.name)
          limit 20"
    );
    let ids: Vec<Uuid> = sqlx::query_scalar(&sql)
        .bind(me)
        .bind(format!("%{like}%"))
        .bind(&q)
        .bind(format!("{like}%"))
        .fetch_all(&s.db)
        .await?;
    Ok(cards_json(cards(&s.db, me, &ids).await?))
}

async fn suggested(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Value>> {
    // `u` may be suggested to `$1`: not me, has a name, not followed or requested already, no block.
    let eligible = format!(
        "u.id <> $1 and u.name is not null
         and not exists (select 1 from follows x where x.follower = $1 and x.followee = u.id)
         and {NOT_BLOCKED}"
    );
    let mut picks: Vec<(Uuid, String)> = vec![];

    // Followed by people I follow (whose following lists I may see), most in common first.
    let friends: Vec<(Uuid, i64, String)> = sqlx::query_as(&format!(
        "select u.id, count(*), (array_agg(coalesce(v.name, v.id::text) order by lower(v.name)))[1]
         from follows mine
         join follows theirs on theirs.follower = mine.followee and theirs.accepted
         join users v on v.id = mine.followee
         join users u on u.id = theirs.followee
         where mine.follower = $1 and mine.accepted and {eligible}
         group by u.id order by count(*) desc, u.id limit 20"
    ))
    .bind(me)
    .fetch_all(&s.db)
    .await?;
    for (id, n, via) in friends {
        picks.push((id, if n > 1 { format!("Followed by {via} and {} more", n - 1) } else { format!("Followed by {via}") }));
    }

    // People who like the artists I like. Public profiles only: a private profile's likes are
    // its content, and a reason like "Also likes X" would show it to a stranger.
    let artists: Vec<(Uuid, i64, String)> = sqlx::query_as(&format!(
        "with mine as (
           select distinct lower(body -> 'track' ->> 'artist') as artist from library
           where user_id = $1 and kind = 'like' and not deleted and coalesce(body -> 'track' ->> 'artist', '') <> ''
           limit 300)
         select u.id, count(distinct mine.artist), min(l.body -> 'track' ->> 'artist')
         from mine
         join library l on l.kind = 'like' and not l.deleted and lower(l.body -> 'track' ->> 'artist') = mine.artist
         join users u on u.id = l.user_id
         where u.public and {eligible}
         group by u.id order by count(distinct mine.artist) desc, u.id limit 20"
    ))
    .bind(me)
    .fetch_all(&s.db)
    .await?;
    for (id, _, artist) in artists {
        picks.push((id, format!("Also likes {artist}")));
    }

    let recent: Vec<Uuid> = sqlx::query_scalar(&format!("select u.id from users u where u.public and {eligible} order by u.created_at desc limit 20"))
        .bind(me)
        .fetch_all(&s.db)
        .await?;
    picks.extend(recent.into_iter().map(|id| (id, "New on Kinora".to_string())));

    // The first reason found for each user wins, in the order above.
    let mut seen = std::collections::HashSet::new();
    picks.retain(|(id, _)| seen.insert(*id));
    picks.truncate(20);
    let ids: Vec<Uuid> = picks.iter().map(|(id, _)| *id).collect();
    let reasons: std::collections::HashMap<Uuid, String> = picks.into_iter().collect();
    let out = cards(&s.db, me, &ids)
        .await?
        .iter()
        .map(|c| {
            let mut v = c.json();
            v["reason"] = json!(reasons.get(&c.id));
            v
        })
        .collect();
    Ok(Json(Value::Array(out)))
}

// ------------------------------------------------------------------ follows

/// `follower` now follows `followee` for good (followed a public profile, or was accepted).
/// A message request from someone you then follow is no longer a request.
async fn now_follows(s: &AppState, follower: Uuid, followee: Uuid) {
    followed(s, follower, followee).await;
    if s.live.online(follower) {
        if let Ok(c) = card(&s.db, follower, followee).await {
            s.live.send(follower, &json!({ "t": "accepted", "user": c.json() }));
        }
    }
}

async fn follow(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<Json<Value>> {
    let them = target(&s.db, me, &name).await?;
    if them == me {
        return Err(ApiError::BadRequest("you can't follow yourself"));
    }
    s.live.allow(me, Limit::Follow)?;
    // A public profile is followed at once, a private one gets a request.
    let made: Option<bool> = sqlx::query_scalar(
        "insert into follows (follower, followee, accepted)
         select $1, u.id, u.public from users u where u.id = $2
         on conflict do nothing returning accepted",
    )
    .bind(me)
    .bind(them)
    .fetch_optional(&s.db)
    .await?;
    let accepted = match made {
        Some(accepted) => {
            if accepted {
                // No "accepted" event for me: the answer says it.
                followed(&s, me, them).await;
            }
            if s.live.online(them) {
                if let Ok(c) = card(&s.db, them, me).await {
                    s.live.send(them, &json!({ "t": "follow", "user": c.json(), "requested": !accepted }));
                }
                if !accepted {
                    push_unread(&s, them).await;
                }
            }
            accepted
        }
        // Already there: say what it is.
        None => sqlx::query_scalar("select accepted from follows where follower = $1 and followee = $2")
            .bind(me)
            .bind(them)
            .fetch_optional(&s.db)
            .await?
            .unwrap_or(false),
    };
    Ok(Json(json!({ "following": if accepted { "yes" } else { "requested" } })))
}

async fn unfollow(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    s.live.allow(me, Limit::Follow)?;
    let gone = sqlx::query("delete from follows where follower = $1 and followee = $2").bind(me).bind(them).execute(&s.db).await?;
    if gone.rows_affected() > 0 {
        // A cancelled request leaves their badge.
        push_unread(&s, them).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn requests(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Value>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("select follower from follows where followee = $1 and not accepted order by created_at desc limit $2")
        .bind(me)
        .bind(LIST_MAX)
        .fetch_all(&s.db)
        .await?;
    Ok(cards_json(cards(&s.db, me, &ids).await?))
}

async fn accept(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    let done = sqlx::query("update follows set accepted = true where follower = $1 and followee = $2 and not accepted")
        .bind(them)
        .bind(me)
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::NotFound);
    }
    now_follows(&s, them, me).await;
    push_unread(&s, me).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn decline(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    sqlx::query("delete from follows where follower = $1 and followee = $2 and not accepted").bind(them).bind(me).execute(&s.db).await?;
    push_unread(&s, me).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_follower(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    sqlx::query("delete from follows where follower = $1 and followee = $2").bind(them).bind(me).execute(&s.db).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ blocks and reports

async fn block(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    if them == me {
        return Err(ApiError::BadRequest("you can't block yourself"));
    }
    s.live.allow(me, Limit::Follow)?;
    let mut tx = s.db.begin().await?;
    sqlx::query("insert into blocks (blocker, blocked) values ($1, $2) on conflict do nothing").bind(me).bind(them).execute(&mut *tx).await?;
    // Follows and requests, both ways.
    sqlx::query("delete from follows where (follower = $1 and followee = $2) or (follower = $2 and followee = $1)")
        .bind(me)
        .bind(them)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    // Their conversation and requests leave both badges.
    push_unread(&s, me).await;
    push_unread(&s, them).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn unblock(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    sqlx::query("delete from blocks where blocker = $1 and blocked = $2").bind(me).bind(them).execute(&s.db).await?;
    push_unread(&s, me).await;
    push_unread(&s, them).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn blocks(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Value>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("select blocked from blocks where blocker = $1 order by created_at desc limit $2")
        .bind(me)
        .bind(LIST_MAX)
        .fetch_all(&s.db)
        .await?;
    Ok(cards_json(cards(&s.db, me, &ids).await?))
}

#[derive(Deserialize)]
struct Report {
    reason: String,
}

async fn report(State(s): State<AppState>, AuthUser(me): AuthUser, Path(name): Path<String>, Json(req): Json<Report>) -> ApiResult<StatusCode> {
    let them = resolve(&s.db, &name).await?;
    let reason = req.reason.trim();
    if them == me || reason.is_empty() || reason.chars().count() > 500 {
        return Err(ApiError::BadRequest("a report names someone else and gives a reason of at most 500 characters"));
    }
    s.live.allow(me, Limit::Follow)?;
    sqlx::query("insert into reports (reporter, reported, reason) values ($1, $2, $3)").bind(me).bind(them).bind(reason).execute(&s.db).await?;
    tracing::warn!(reporter = %me, reported = %them, "user reported");
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------------ listening activity

/// Tells the connected followers of `user` what they play now (`None`: nothing they may see).
async fn broadcast_now(s: &AppState, user: Uuid, now: Option<Value>) {
    let online = s.live.everyone();
    if online.is_empty() {
        return;
    }
    let viewers: Result<Vec<(Uuid, bool)>, _> = sqlx::query_as(
        "select f.follower, exists (select 1 from follows g where g.follower = $1 and g.followee = f.follower and g.accepted)
         from follows f where f.followee = $1 and f.accepted and f.follower = any($2)",
    )
    .bind(user)
    .bind(&online)
    .fetch_all(&s.db)
    .await;
    let Ok(viewers) = viewers else { return };
    if viewers.is_empty() {
        return;
    }
    // One card, and for each follower their own side of it.
    let Ok(mut c) = card(&s.db, user, user).await else { return };
    for (viewer, follows_them) in viewers {
        c.rel = Rel { following: "yes", follows_me: follows_them };
        s.live.send(viewer, &json!({ "t": "now", "user": c.json(), "now": now }));
    }
}

#[derive(Deserialize)]
struct NowBody {
    track: Option<Value>,
    #[serde(default)]
    playing: bool,
}

async fn set_now(State(s): State<AppState>, AuthUser(me): AuthUser, Json(req): Json<NowBody>) -> ApiResult<StatusCode> {
    let now = match req.track.filter(|t| !t.is_null()) {
        None => {
            sqlx::query("delete from now_playing where user_id = $1").bind(me).execute(&s.db).await?;
            None
        }
        Some(t) => {
            let t = track(&t).ok_or(ApiError::BadRequest("a track needs an id"))?;
            let at: DateTime<Utc> = sqlx::query_scalar(
                "insert into now_playing (user_id, track, playing) values ($1, $2, $3)
                 on conflict (user_id) do update set track = excluded.track, playing = excluded.playing, at = now()
                 returning at",
            )
            .bind(me)
            .bind(&t)
            .bind(req.playing)
            .fetch_one(&s.db)
            .await?;
            Some(now_json(t, req.playing, at))
        }
    };
    let sharing: bool = sqlx::query_scalar("select share_listening from users where id = $1").bind(me).fetch_optional(&s.db).await?.unwrap_or(false);
    if sharing {
        broadcast_now(&s, me, now).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// What the people I follow play: those playing now first, then what the others played last.
async fn friends_now(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Value>> {
    let rows: Vec<(Uuid, Value, bool, DateTime<Utc>)> = sqlx::query_as(
        "select n.user_id, n.track, n.playing, n.at
         from follows f
         join users u on u.id = f.followee and u.share_listening
         join now_playing n on n.user_id = f.followee
         where f.follower = $1 and f.accepted
         order by (n.playing and n.at > now() - make_interval(secs => $2)) desc, n.at desc
         limit 50",
    )
    .bind(me)
    .bind(STALE.num_seconds() as f64)
    .fetch_all(&s.db)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let cards: std::collections::HashMap<Uuid, UserCard> = cards(&s.db, me, &ids).await?.into_iter().map(|c| (c.id, c)).collect();
    let out = rows
        .into_iter()
        .filter_map(|(id, track, playing, at)| {
            let mut v = now_json(track, playing, at);
            v["user"] = cards.get(&id)?.json();
            Some(v)
        })
        .collect();
    Ok(Json(Value::Array(out)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_keep_only_the_apps_fields() {
        let t = track(&json!({ "id": "abc", "title": "T", "artist": "A", "cover": null, "duration": 200, "secret": 1 })).unwrap();
        assert_eq!(t, json!({ "id": "abc", "title": "T", "artist": "A", "cover": null, "duration": 200.0 }));
        assert!(track(&json!({ "title": "no id" })).is_none());
        assert!(track(&json!("abc")).is_none());
        assert!(track(&json!({ "id": "x".repeat(65) })).is_none());
    }

    #[test]
    fn playing_goes_stale() {
        let fresh = now_json(json!({}), true, Utc::now() - Duration::minutes(14));
        let stale = now_json(json!({}), true, Utc::now() - Duration::minutes(16));
        assert_eq!((fresh["playing"].as_bool(), stale["playing"].as_bool()), (Some(true), Some(false)));
    }
}
