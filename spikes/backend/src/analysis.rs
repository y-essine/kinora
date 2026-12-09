//! Track analysis shared between everyone: beat grid, structure, loudness, key for a YouTube
//! video, under the analysis version that made it. The first upload is kept; later identical
//! uploads only count as confirmations.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
};

const MAX_BODY: usize = 512 * 1024;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/analysis/lookup", post(lookup))
        .route("/v1/analysis/{video}", get(fetch).put(store))
}

pub fn valid_video(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Deserialize)]
struct Version {
    version: i32,
}

async fn fetch(State(s): State<AppState>, _: AuthUser, Path(video): Path<String>, Query(v): Query<Version>) -> ApiResult<Json<Value>> {
    if !valid_video(&video) {
        return Err(ApiError::BadRequest("not a YouTube video id"));
    }
    let body: Option<Value> = sqlx::query_scalar("select body from analysis where video_id = $1 and version = $2")
        .bind(&video)
        .bind(v.version)
        .fetch_optional(&s.db)
        .await?;
    body.map(Json).ok_or(ApiError::NotFound)
}

#[derive(Serialize, Deserialize)]
pub struct Stored {
    /// False when someone had uploaded it already (then this upload confirmed it).
    pub new: bool,
    pub confirmations: i32,
}

async fn store(
    State(s): State<AppState>,
    AuthUser(user): AuthUser,
    Path(video): Path<String>,
    Query(v): Query<Version>,
    Json(body): Json<Value>,
) -> ApiResult<Json<Stored>> {
    if !valid_video(&video) {
        return Err(ApiError::BadRequest("not a YouTube video id"));
    }
    if !body.is_object() || body.to_string().len() > MAX_BODY {
        return Err(ApiError::BadRequest("analysis must be a JSON object under 512 KB"));
    }
    let (inserted, confirmations): (bool, i32) = sqlx::query_as(
        "insert into analysis (video_id, version, body, uploaded_by) values ($1, $2, $3, $4)
         on conflict (video_id, version) do update set confirmations = analysis.confirmations + 1
         returning (xmax = 0), confirmations",
    )
    .bind(&video)
    .bind(v.version)
    .bind(&body)
    .bind(user)
    .fetch_one(&s.db)
    .await?;
    Ok(Json(Stored { new: inserted, confirmations }))
}

#[derive(Deserialize)]
struct LookupBody {
    ids: Vec<String>,
    version: i32,
}

/// Many at once (a queue being prepared): the ones known, by id.
async fn lookup(State(s): State<AppState>, _: AuthUser, Json(req): Json<LookupBody>) -> ApiResult<Json<HashMap<String, Value>>> {
    if req.ids.len() > 100 || !req.ids.iter().all(|i| valid_video(i)) {
        return Err(ApiError::BadRequest("up to 100 YouTube video ids"));
    }
    let rows: Vec<(String, Value)> = sqlx::query_as("select video_id, body from analysis where video_id = any($1) and version = $2")
        .bind(&req.ids)
        .bind(req.version)
        .fetch_all(&s.db)
        .await?;
    Ok(Json(rows.into_iter().collect()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn video_ids() {
        assert!(super::valid_video("dQw4w9WgXcQ"));
        assert!(super::valid_video("a-b_c123456"));
        assert!(!super::valid_video("short"));
        assert!(!super::valid_video("dQw4w9WgXc'"));
    }
}
