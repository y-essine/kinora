//! The library between devices: documents (kind, key) -> JSON with a version each.
//! A device pulls "everything after seq N" and pushes writes with the version it last saw;
//! a stale write gets 409 with the current document, to merge and retry.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
};

const KINDS: &[&str] = &["like", "playlist", "history", "setting", "source"];
const MAX_BODY: usize = 64 * 1024;
const MAX_PAGE: i64 = 1000;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/library", get(changes))
        .route("/v1/library/batch", post(batch))
        .route("/v1/library/{kind}/{key}", put(put_doc).delete(delete_doc))
}

#[derive(Serialize, Deserialize, Debug, Clone, sqlx::FromRow)]
pub struct Doc {
    pub kind: String,
    pub key: String,
    pub body: Option<Value>,
    pub deleted: bool,
    pub version: i32,
    pub seq: i64,
}

#[derive(Deserialize)]
struct Since {
    #[serde(default)]
    since: i64,
    limit: Option<i64>,
}

#[derive(Serialize, Deserialize)]
pub struct Changes {
    pub changes: Vec<Doc>,
    /// Pass back as `since` next time.
    pub cursor: i64,
    pub more: bool,
}

async fn changes(State(s): State<AppState>, AuthUser(user): AuthUser, Query(q): Query<Since>) -> ApiResult<Json<Changes>> {
    let limit = q.limit.unwrap_or(500).clamp(1, MAX_PAGE);
    let mut changes: Vec<Doc> = sqlx::query_as(
        "select kind, key, body, deleted, version, seq from library
         where user_id = $1 and seq > $2 order by seq limit $3",
    )
    .bind(user)
    .bind(q.since)
    .bind(limit + 1)
    .fetch_all(&s.db)
    .await?;
    let more = changes.len() as i64 > limit;
    changes.truncate(limit as usize);
    let cursor = changes.last().map_or(q.since, |d| d.seq);
    Ok(Json(Changes { changes, cursor, more }))
}

fn check(kind: &str, key: &str, body: Option<&Value>) -> ApiResult<()> {
    if !KINDS.contains(&kind) {
        return Err(ApiError::BadRequest("unknown kind"));
    }
    if key.is_empty() || key.len() > 200 {
        return Err(ApiError::BadRequest("key must be 1 to 200 characters"));
    }
    if body.is_some_and(|b| b.to_string().len() > MAX_BODY) {
        return Err(ApiError::BadRequest("document too large"));
    }
    Ok(())
}

/// Writes (or deletes, with `body: None`) one document; `None` back means the version was stale.
async fn write(s: &AppState, user: uuid::Uuid, kind: &str, key: &str, body: Option<&Value>, if_version: Option<i32>) -> ApiResult<Option<Doc>> {
    let doc = sqlx::query_as(
        "insert into library (user_id, kind, key, body, deleted) values ($1, $2, $3, $4, $5)
         on conflict (user_id, kind, key) do update set
           body = excluded.body, deleted = excluded.deleted, version = library.version + 1,
           seq = nextval('library_seq'), updated_at = now()
         where $6::int is null or library.version = $6
         returning kind, key, body, deleted, version, seq",
    )
    .bind(user)
    .bind(kind)
    .bind(key)
    .bind(body)
    .bind(body.is_none())
    .bind(if_version)
    .fetch_optional(&s.db)
    .await?;
    Ok(doc)
}

async fn current(s: &AppState, user: uuid::Uuid, kind: &str, key: &str) -> ApiResult<Value> {
    let doc: Option<Doc> = sqlx::query_as("select kind, key, body, deleted, version, seq from library where user_id = $1 and kind = $2 and key = $3")
        .bind(user)
        .bind(kind)
        .bind(key)
        .fetch_optional(&s.db)
        .await?;
    Ok(serde_json::to_value(doc).unwrap_or(Value::Null))
}

#[derive(Deserialize)]
struct PutBody {
    body: Value,
    if_version: Option<i32>,
}

async fn put_doc(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    Path((kind, key)): Path<(String, String)>,
    Json(req): Json<PutBody>,
) -> ApiResult<Json<Doc>> {
    check(&kind, &key, Some(&req.body))?;
    match write(&s, user, &kind, &key, Some(&req.body), req.if_version).await? {
        Some(doc) => Ok(Json(doc)),
        None => Err(ApiError::Conflict(current(&s, user, &kind, &key).await?)),
    }
}

#[derive(Deserialize)]
struct IfVersion {
    if_version: Option<i32>,
}

async fn delete_doc(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    Path((kind, key)): Path<(String, String)>,
    Query(q): Query<IfVersion>,
) -> ApiResult<Json<Doc>> {
    check(&kind, &key, None)?;
    match write(&s, user, &kind, &key, None, q.if_version).await? {
        Some(doc) => Ok(Json(doc)),
        None => Err(ApiError::Conflict(current(&s, user, &kind, &key).await?)),
    }
}

#[derive(Deserialize)]
struct BatchWrite {
    kind: String,
    key: String,
    /// `null` deletes.
    body: Option<Value>,
    if_version: Option<i32>,
}

#[derive(Deserialize)]
struct BatchBody {
    writes: Vec<BatchWrite>,
}

#[derive(Serialize, Deserialize)]
pub struct BatchResult {
    pub written: Vec<Doc>,
    /// The current documents of writes that were stale.
    pub conflicts: Vec<Value>,
}

async fn batch(State(s): State<AppState>, AuthUser(user): AuthUser, Json(req): Json<BatchBody>) -> ApiResult<Json<BatchResult>> {
    if req.writes.len() > 500 {
        return Err(ApiError::BadRequest("at most 500 writes per batch"));
    }
    for w in &req.writes {
        check(&w.kind, &w.key, w.body.as_ref())?;
    }
    let mut out = BatchResult { written: vec![], conflicts: vec![] };
    for w in &req.writes {
        match write(&s, user, &w.kind, &w.key, w.body.as_ref(), w.if_version).await? {
            Some(doc) => out.written.push(doc),
            None => out.conflicts.push(current(&s, user, &w.kind, &w.key).await?),
        }
    }
    Ok(Json(out))
}
