//! Conversations between two users, with message requests (docs/social.md, "Messages").
//!
//! Each side has its own view of a conversation (`conversation_members.state`):
//! - `active`: in the inbox, counted in the unread badge;
//! - `request`: the other wrote first and this user doesn't follow them. Listed apart, no unread
//!   count, and reading it tells the sender nothing, until this user accepts (or answers, or
//!   follows the sender);
//! - `declined`: this user declined the request. The sender is refused until they follow each other.
//!
//! "Delete for me" hides the messages up to now for one side (`cleared_upto`); a conversation with
//! nothing to show is not listed. A block hides the conversation from both and refuses messages.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
    live::Limit,
    social::{self, UserCard},
};

const MAX_TEXT: usize = 2000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/conversations", get(list).post(open))
        .route("/v1/conversations/{id}", axum::routing::delete(remove))
        .route("/v1/conversations/{id}/messages", get(messages).post(send))
        .route("/v1/conversations/{id}/read", post(read))
        .route("/v1/conversations/{id}/accept", post(accept))
        .route("/v1/me/unread", get(unread))
}

/// `m` is my side, `o` the other's, `$1` me: neither blocked the other.
const NOT_BLOCKED: &str = "not exists (select 1 from blocks x where (x.blocker = $1 and x.blocked = o.user_id) or (x.blocker = o.user_id and x.blocked = $1))";

// ------------------------------------------------------------------ unread counts

/// The numbers behind the tab badges.
#[derive(Serialize, sqlx::FromRow, Debug, PartialEq)]
pub struct Counts {
    /// Unread messages in the inbox (requests don't count).
    pub messages: i64,
    /// Message requests waiting.
    pub requests: i64,
    /// Follow requests waiting.
    pub follow_requests: i64,
}

impl Counts {
    pub fn event(&self) -> Value {
        json!({ "t": "unread", "messages": self.messages, "requests": self.requests, "follow_requests": self.follow_requests })
    }
}

pub async fn unread_of(db: &PgPool, user: Uuid) -> Result<Counts, sqlx::Error> {
    sqlx::query_as(&format!(
        "select
           coalesce((
             select sum((select count(*) from messages x
                         where x.conversation_id = m.conversation_id and x.author <> $1
                           and x.id > greatest(m.read_upto, m.cleared_upto)))
             from conversation_members m
             join conversation_members o on o.conversation_id = m.conversation_id and o.user_id <> $1
             where m.user_id = $1 and m.state = 'active' and {NOT_BLOCKED}), 0)::bigint as messages,
           (select count(*)
             from conversation_members m
             join conversations c on c.id = m.conversation_id
             join conversation_members o on o.conversation_id = m.conversation_id and o.user_id <> $1
             where m.user_id = $1 and m.state = 'request' and c.last_message > m.cleared_upto and {NOT_BLOCKED}) as requests,
           (select count(*) from follows where followee = $1 and not accepted) as follow_requests"
    ))
    .bind(user)
    .fetch_one(db)
    .await
}

/// Sends `user` their counts, if a device of theirs is connected. Called after anything that may change them.
pub async fn push_unread(s: &AppState, user: Uuid) {
    if !s.live.online(user) {
        return;
    }
    match unread_of(&s.db, user).await {
        Ok(counts) => s.live.send(user, &counts.event()),
        Err(e) => tracing::error!(%e, "unread counts"),
    }
}

async fn unread(State(s): State<AppState>, AuthUser(me): AuthUser) -> ApiResult<Json<Counts>> {
    Ok(Json(unread_of(&s.db, me).await?))
}

/// `follower` now follows `followee` (accepted): a message request from them becomes a conversation.
pub async fn followed(s: &AppState, follower: Uuid, followee: Uuid) {
    let promoted = sqlx::query(
        "update conversation_members m set state = 'active' from conversations c
         where c.id = m.conversation_id and m.user_id = $1 and m.state = 'request'
           and c.a = least($1, $2) and c.b = greatest($1, $2)",
    )
    .bind(follower)
    .bind(followee)
    .execute(&s.db)
    .await;
    match promoted {
        Ok(r) if r.rows_affected() > 0 => push_unread(s, follower).await,
        Ok(_) => {}
        Err(e) => tracing::error!(%e, "message request not promoted"),
    }
}

// ------------------------------------------------------------------ views

fn message_json(id: i64, conversation: Uuid, author: Uuid, text: Option<String>, track: Option<Value>, at: DateTime<Utc>) -> Value {
    json!({
        "id": id,
        "conversation": conversation,
        "author": author,
        "at": at.timestamp_millis(),
        "kind": if track.is_some() { "track" } else { "text" },
        "text": text,
        "track": track,
    })
}

#[derive(sqlx::FromRow)]
struct ViewRow {
    id: Uuid,
    state: String,
    other: Uuid,
    seen: i64,
    unread: i64,
    last_id: Option<i64>,
    last_author: Option<Uuid>,
    last_text: Option<String>,
    last_track: Option<Value>,
    last_at: Option<DateTime<Utc>>,
}

enum Which {
    /// The inbox (`false`) or the message requests (`true`): only conversations with something to show.
    Listed { requests: bool },
    One(Uuid),
}

/// Conversations as `me` sees them, newest activity first.
async fn views(db: &PgPool, me: Uuid, which: Which) -> ApiResult<Vec<Value>> {
    let filter = match which {
        Which::Listed { .. } => format!("m.state = $2 and c.last_message > m.cleared_upto and {NOT_BLOCKED}"),
        Which::One(_) => "c.id = $2".to_string(),
    };
    let sql = format!(
        "select c.id, m.state, o.user_id as other, o.read_upto as seen,
                (select count(*) from messages x
                 where x.conversation_id = c.id and x.author <> $1 and x.id > greatest(m.read_upto, m.cleared_upto)) as unread,
                l.id as last_id, l.author as last_author, l.text as last_text, l.track as last_track, l.at as last_at
         from conversation_members m
         join conversations c on c.id = m.conversation_id
         join conversation_members o on o.conversation_id = c.id and o.user_id <> $1
         left join messages l on l.id = c.last_message and l.id > m.cleared_upto
         where m.user_id = $1 and {filter}
         order by m.last_at desc limit 100"
    );
    let q = sqlx::query_as::<_, ViewRow>(&sql).bind(me);
    let rows = match which {
        Which::Listed { requests } => q.bind(if requests { "request" } else { "active" }),
        Which::One(id) => q.bind(id),
    }
    .fetch_all(db)
    .await?;
    let others: Vec<Uuid> = rows.iter().map(|r| r.other).collect();
    let cards: std::collections::HashMap<Uuid, UserCard> = social::cards(db, me, &others).await?.into_iter().map(|c| (c.id, c)).collect();
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let request = r.state == "request";
            let last = match (r.last_id, r.last_author, r.last_at) {
                (Some(id), Some(author), Some(at)) => message_json(id, r.id, author, r.last_text, r.last_track, at),
                _ => Value::Null,
            };
            Some(json!({
                "id": r.id,
                "with": cards.get(&r.other)?.json(),
                "last": last,
                // A request has no unread count, and the sender never learns it was read.
                "unread": if request { 0 } else { r.unread },
                "request": request,
                // The newest message the other side has read (null: none yet).
                "seen": (r.seen > 0).then_some(r.seen),
            }))
        })
        .collect())
}

async fn view(db: &PgPool, me: Uuid, id: Uuid) -> ApiResult<Value> {
    views(db, me, Which::One(id)).await?.pop().ok_or(ApiError::NotFound)
}

#[derive(Deserialize)]
struct ListQuery {
    requests: Option<String>,
}

async fn list(State(s): State<AppState>, AuthUser(me): AuthUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let requests = matches!(q.requests.as_deref(), Some("1" | "true"));
    Ok(Json(Value::Array(views(&s.db, me, Which::Listed { requests }).await?)))
}

// ------------------------------------------------------------------ access

/// My side of a conversation, and the other's. Only its two members ever get one.
#[derive(sqlx::FromRow)]
struct Side {
    state: String,
    read_upto: i64,
    other: Uuid,
    other_state: String,
    last_message: Option<i64>,
}

const SIDE: &str = "select m.state, m.read_upto, o.user_id as other, o.state as other_state, c.last_message
     from conversation_members m
     join conversations c on c.id = m.conversation_id
     join conversation_members o on o.conversation_id = c.id and o.user_id <> m.user_id
     where m.conversation_id = $1 and m.user_id = $2";

/// 404 for anyone who is not in the conversation: it doesn't exist for them.
async fn side(db: &PgPool, me: Uuid, id: Uuid) -> ApiResult<Side> {
    sqlx::query_as(SIDE).bind(id).bind(me).fetch_optional(db).await?.ok_or(ApiError::NotFound)
}

// ------------------------------------------------------------------ routes

#[derive(Deserialize)]
struct Open {
    to: String,
}

async fn open(State(s): State<AppState>, AuthUser(me): AuthUser, Json(req): Json<Open>) -> ApiResult<Json<Value>> {
    let them = social::target(&s.db, me, &req.to).await?;
    if them == me {
        return Err(ApiError::BadRequest("a conversation is with someone else"));
    }
    let find = "select id from conversations where a = least($1, $2) and b = greatest($1, $2)";
    let existing: Option<Uuid> = sqlx::query_scalar(find).bind(me).bind(them).fetch_optional(&s.db).await?;
    let id = match existing {
        Some(id) => id,
        None => {
            s.live.allow(me, Limit::Open)?;
            let mut tx = s.db.begin().await?;
            sqlx::query("insert into conversations (id, a, b) values ($1, least($2, $3), greatest($2, $3)) on conflict (a, b) do nothing")
                .bind(Uuid::new_v4())
                .bind(me)
                .bind(them)
                .execute(&mut *tx)
                .await?;
            let id: Uuid = sqlx::query_scalar(find).bind(me).bind(them).fetch_one(&mut *tx).await?;
            // The other side starts as a request unless they follow me (settled again on the first message).
            sqlx::query(
                "insert into conversation_members (conversation_id, user_id, state) values
                   ($1, $2, 'active'),
                   ($1, $3, case when exists (select 1 from follows where follower = $3 and followee = $2 and accepted)
                                 then 'active' else 'request' end)
                 on conflict do nothing",
            )
            .bind(id)
            .bind(me)
            .bind(them)
            .execute(&mut *tx)
            .await?;
            tx.commit().await?;
            id
        }
    };
    Ok(Json(view(&s.db, me, id).await?))
}

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
    limit: Option<i64>,
}

async fn messages(State(s): State<AppState>, AuthUser(me): AuthUser, Path(id): Path<Uuid>, Query(q): Query<Page>) -> ApiResult<Json<Value>> {
    let mine = side(&s.db, me, id).await?;
    if social::blocked(&s.db, me, mine.other).await? {
        return Err(ApiError::NotFound);
    }
    let mut rows: Vec<(i64, Uuid, Option<String>, Option<Value>, DateTime<Utc>)> = sqlx::query_as(
        "select x.id, x.author, x.text, x.track, x.at
         from messages x
         join conversation_members m on m.conversation_id = x.conversation_id and m.user_id = $2
         where x.conversation_id = $1 and x.id > m.cleared_upto and ($3::bigint is null or x.id < $3)
         order by x.id desc limit $4",
    )
    .bind(id)
    .bind(me)
    .bind(q.before)
    .bind(q.limit.unwrap_or(50).clamp(1, 100))
    .fetch_all(&s.db)
    .await?;
    rows.reverse();
    Ok(Json(Value::Array(rows.into_iter().map(|(mid, author, text, track, at)| message_json(mid, id, author, text, track, at)).collect())))
}

#[derive(Deserialize)]
struct Send {
    text: Option<String>,
    track: Option<Value>,
}

async fn send(State(s): State<AppState>, AuthUser(me): AuthUser, Path(id): Path<Uuid>, Json(req): Json<Send>) -> ApiResult<Json<Value>> {
    let text = req.text.as_deref().map(str::trim).filter(|t| !t.is_empty());
    if text.is_some_and(|t| t.chars().count() > MAX_TEXT) {
        return Err(ApiError::BadRequest("a message is at most 2000 characters"));
    }
    let track = match req.track.filter(|t| !t.is_null()) {
        Some(t) => Some(social::track(&t).ok_or(ApiError::BadRequest("a track needs an id"))?),
        None => None,
    };
    if text.is_none() && track.is_none() {
        return Err(ApiError::BadRequest("a message needs a text or a track"));
    }
    let other = side(&s.db, me, id).await?.other;
    if social::blocked(&s.db, me, other).await? {
        return Err(ApiError::Forbidden("you can't message this person"));
    }
    s.live.allow(me, Limit::Message)?;

    let mut tx = s.db.begin().await?;
    // Both sides locked: messages of one conversation are settled one at a time.
    sqlx::query("select 1 from conversation_members where conversation_id = $1 order by user_id for update").bind(id).execute(&mut *tx).await?;
    let mine: Side = sqlx::query_as(SIDE).bind(id).bind(me).fetch_one(&mut *tx).await?;
    let (they_follow_me, i_follow_them): (bool, bool) = sqlx::query_as(
        "select exists (select 1 from follows where follower = $2 and followee = $1 and accepted),
                exists (select 1 from follows where follower = $1 and followee = $2 and accepted)",
    )
    .bind(me)
    .bind(other)
    .fetch_one(&mut *tx)
    .await?;
    let their_state = match mine.other_state.as_str() {
        // They declined my request: only once we follow each other.
        "declined" if they_follow_me && i_follow_them => "active",
        "declined" => return Err(ApiError::Forbidden("they declined your message request")),
        // The first message decides where it lands for them.
        _ if mine.last_message.is_none() => {
            if they_follow_me {
                "active"
            } else {
                "request"
            }
        }
        "request" if they_follow_me => "active",
        "request" => "request",
        _ => "active",
    };
    let (mid, at): (i64, DateTime<Utc>) = sqlx::query_as("insert into messages (conversation_id, author, text, track) values ($1, $2, $3, $4) returning id, at")
        .bind(id)
        .bind(me)
        .bind(text)
        .bind(&track)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query("update conversations set last_message = $2 where id = $1").bind(id).bind(mid).execute(&mut *tx).await?;
    // Writing is answering: my side is a conversation now, read up to here.
    sqlx::query(
        "update conversation_members set
           last_at = $4,
           state = case when user_id = $2 then 'active' else $5 end,
           read_upto = case when user_id = $2 then $3 else read_upto end
         where conversation_id = $1",
    )
    .bind(id)
    .bind(me)
    .bind(mid)
    .bind(at)
    .bind(their_state)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    let message = message_json(mid, id, me, text.map(str::to_string), track, at);
    // To the other's devices, and to mine (the other ones show it too; this one knows the id).
    for user in [other, me] {
        if s.live.online(user) {
            if let Ok(conversation) = view(&s.db, user, id).await {
                s.live.send(user, &json!({ "t": "message", "message": message, "conversation": conversation }));
            }
        }
    }
    push_unread(&s, other).await;
    // Answering read everything before: my other devices' badge follows.
    push_unread(&s, me).await;
    Ok(Json(message))
}

/// A message id, as a number or as text.
fn message_id(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.parse().ok())
}

#[derive(Deserialize)]
struct Read {
    upto: Value,
}

async fn read(State(s): State<AppState>, AuthUser(me): AuthUser, Path(id): Path<Uuid>, Json(req): Json<Read>) -> ApiResult<StatusCode> {
    let upto = message_id(&req.upto).ok_or(ApiError::BadRequest("upto is a message id"))?;
    let mine = side(&s.db, me, id).await?;
    if social::blocked(&s.db, me, mine.other).await? {
        return Err(ApiError::NotFound);
    }
    let upto = upto.min(mine.last_message.unwrap_or(0));
    // Looking at a request is not reading it: the sender learns nothing until it is accepted.
    if mine.state != "active" || upto <= mine.read_upto {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query("update conversation_members set read_upto = greatest(read_upto, $3) where conversation_id = $1 and user_id = $2")
        .bind(id)
        .bind(me)
        .bind(upto)
        .execute(&s.db)
        .await?;
    s.live.send(mine.other, &json!({ "t": "read", "conversation": id, "upto": upto, "by": me }));
    push_unread(&s, me).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn accept(State(s): State<AppState>, AuthUser(me): AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    let mine = side(&s.db, me, id).await?;
    if mine.state == "declined" || social::blocked(&s.db, me, mine.other).await? {
        return Err(ApiError::NotFound);
    }
    sqlx::query("update conversation_members set state = 'active' where conversation_id = $1 and user_id = $2 and state = 'request'")
        .bind(id)
        .bind(me)
        .execute(&s.db)
        .await?;
    push_unread(&s, me).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Delete for me; on a request, decline it.
async fn remove(State(s): State<AppState>, AuthUser(me): AuthUser, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    side(&s.db, me, id).await?;
    sqlx::query(
        "update conversation_members m set
           state = case when m.state = 'request' then 'declined' else m.state end,
           cleared_upto = greatest(m.cleared_upto, coalesce(c.last_message, 0))
         from conversations c
         where c.id = m.conversation_id and m.conversation_id = $1 and m.user_id = $2",
    )
    .bind(id)
    .bind(me)
    .execute(&s.db)
    .await?;
    push_unread(&s, me).await;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_ids_come_as_numbers_or_text() {
        assert_eq!(message_id(&json!(12)), Some(12));
        assert_eq!(message_id(&json!("12")), Some(12));
        assert_eq!(message_id(&json!("x")), None);
        assert_eq!(message_id(&json!(null)), None);
    }
}
