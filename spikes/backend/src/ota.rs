//! Over-the-air JavaScript updates for the iOS app.
//!
//! An update is a small JSON manifest, signed with Ed25519 on the publisher's laptop, that lists its
//! files by SHA-256. The app checks that signature and every hash itself, so this server is only a
//! shelf: it can withhold an update but can't forge one. Publishing needs no token either: the server
//! takes a manifest only when the signature matches `KINORA_OTA_PUBKEY`, and a file only when a signed
//! manifest names its hash. Updates are never deleted, so an old one can't be published again; a
//! rollback is a new update pointing at older files.

use std::io::Read;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chrono::{DateTime, Utc};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower_http::limit::RequestBodyLimitLayer;

use crate::{
    AppState,
    auth::AuthUser,
    error::{ApiError, ApiResult},
};

/// One file, gzipped, as uploaded.
const MAX_UPLOAD: usize = 48 * 1024 * 1024;
/// One file, plain.
const MAX_FILE: i64 = 96 * 1024 * 1024;
const MAX_FILES: usize = 2000;
const MAX_MANIFEST: usize = 512 * 1024;

pub fn routes() -> Router<AppState> {
    let small = Router::new()
        .route("/v1/app/update", get(latest))
        .route("/v1/app/seen", axum::routing::post(seen))
        .route("/v1/app/updates", get(list).post(publish))
        .layer(RequestBodyLimitLayer::new(1024 * 1024));
    let blobs = Router::new()
        .route("/v1/app/blobs/{sha256}", get(blob).put(store_blob))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD))
        .layer(RequestBodyLimitLayer::new(MAX_UPLOAD));
    small.merge(blobs)
}

/// What the publisher signs. Unknown fields are allowed (the app and this server read the same bytes).
#[derive(Deserialize)]
struct Manifest {
    v: u32,
    id: String,
    channel: String,
    runtime: String,
    /// Milliseconds since 1970, when it was signed.
    created: i64,
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    files: Vec<File>,
}

#[derive(Deserialize)]
struct File {
    path: String,
    sha256: String,
    size: i64,
}

fn name_ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && !s.starts_with('.') && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn sha_ok(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A relative path of plain names: nothing that could leave the update's folder on the phone.
fn path_ok(p: &str) -> bool {
    p.len() <= 400
        && p.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'@' | b'+'))
        })
}

fn check(m: &Manifest) -> Result<(), &'static str> {
    if m.v != 1 {
        return Err("manifest version must be 1");
    }
    if !name_ok(&m.id, 64) || !name_ok(&m.channel, 32) || !name_ok(&m.runtime, 64) {
        return Err("id, channel and runtime are short names (letters, digits, . _ -)");
    }
    if m.created <= 0 || DateTime::<Utc>::from_timestamp_millis(m.created).is_none() {
        return Err("created is milliseconds since 1970");
    }
    if m.files.len() > MAX_FILES {
        return Err("too many files");
    }
    let mut seen = std::collections::HashSet::new();
    for f in &m.files {
        if !path_ok(&f.path) || !sha_ok(&f.sha256) || f.size < 0 || f.size > MAX_FILE {
            return Err("a file needs a plain relative path, a lowercase sha256 and a size");
        }
        if !seen.insert(f.path.as_str()) {
            return Err("a path is listed twice");
        }
    }
    Ok(())
}

fn verified(key: Option<[u8; 32]>, message: &[u8], signature: &str) -> ApiResult<()> {
    let key = key.ok_or(ApiError::Forbidden("publishing is off on this server (KINORA_OTA_PUBKEY is not set)"))?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| ApiError::Forbidden("the server's update key is not a valid key"))?;
    let bad = ApiError::Forbidden("the signature does not match this server's update key");
    let sig = B64.decode(signature).ok().and_then(|b| Signature::from_slice(&b).ok()).ok_or(ApiError::Forbidden("the signature does not match this server's update key"))?;
    key.verify_strict(message, &sig).map_err(|_| bad)
}

#[derive(Deserialize)]
struct Ask {
    runtime: String,
    #[serde(default)]
    channel: Option<String>,
    /// The update the phone has; no answer when it is still the newest.
    #[serde(default)]
    current: Option<String>,
}

/// The newest update for this native build, or 204 when the phone has it (or there is none).
#[derive(Deserialize)]
struct Seen {
    runtime: String,
    #[serde(default)]
    running: Option<String>,
    #[serde(default)]
    pending: Option<String>,
}

/// A signed-in phone says which update it runs and has waiting (so "did it reach them?" has an answer).
async fn seen(State(s): State<AppState>, AuthUser(user): AuthUser, Json(b): Json<Seen>) -> ApiResult<StatusCode> {
    let short = |v: &Option<String>| v.as_deref().filter(|x| name_ok(x, 64)).map(str::to_owned);
    if !name_ok(&b.runtime, 64) {
        return Err(ApiError::BadRequest("runtime"));
    }
    sqlx::query(
        "insert into ota_seen (user_id, runtime, running, pending) values ($1, $2, $3, $4)
         on conflict (user_id, runtime) do update set running = $3, pending = $4, seen_at = now()",
    )
    .bind(user)
    .bind(&b.runtime)
    .bind(short(&b.running))
    .bind(short(&b.pending))
    .execute(&s.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn latest(State(s): State<AppState>, Query(q): Query<Ask>) -> ApiResult<Response> {
    if name_ok(&q.runtime, 64) {
        let current = q.current.as_deref().filter(|c| name_ok(c, 64)).unwrap_or("");
        let channel = q.channel.as_deref().filter(|c| name_ok(c, 32)).unwrap_or("main");
        // Best effort: a failure here never stops the answer.
        let _ = sqlx::query(
            "insert into ota_asks (runtime, channel, current) values ($1, $2, $3)
             on conflict (runtime, channel, current) do update set asks = ota_asks.asks + 1, last_at = now()",
        )
        .bind(&q.runtime)
        .bind(channel)
        .bind(current)
        .execute(&s.db)
        .await;
    }
    let row: Option<(String, String, String)> = sqlx::query_as(
        "select id, manifest, signature from ota_updates
         where channel = $1 and runtime = $2 and complete order by created_at desc, uploaded_at desc limit 1",
    )
    .bind(q.channel.as_deref().unwrap_or("main"))
    .bind(&q.runtime)
    .fetch_optional(&s.db)
    .await?;
    Ok(match row {
        Some((id, manifest, signature)) if q.current.as_deref() != Some(id.as_str()) => Json(json!({ "manifest": manifest, "signature": signature })).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    })
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    runtime: Option<String>,
    /// With the signed manifests (to publish one again as a rollback).
    #[serde(default)]
    full: Option<bool>,
}

#[derive(Serialize, sqlx::FromRow)]
struct Listed {
    id: String,
    channel: String,
    runtime: String,
    created_at: DateTime<Utc>,
    uploaded_at: DateTime<Utc>,
    size: i64,
    files: i64,
    note: Option<String>,
    complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    manifest: Option<String>,
}

/// The last 50 updates, newest first. Public: there is nothing here the app doesn't download anyway.
async fn list(State(s): State<AppState>, Query(q): Query<ListQuery>) -> ApiResult<Json<Vec<Listed>>> {
    let rows: Vec<Listed> = sqlx::query_as(
        "select u.id, u.channel, u.runtime, u.created_at, u.uploaded_at, u.size, u.note, u.complete,
                (select count(*) from ota_files f where f.update_id = u.id) as files,
                case when $3 then u.manifest end as manifest
         from ota_updates u
         where ($1::text is null or u.channel = $1) and ($2::text is null or u.runtime = $2)
         order by u.created_at desc, u.uploaded_at desc limit 50",
    )
    .bind(q.channel)
    .bind(q.runtime)
    .bind(q.full.unwrap_or(false))
    .fetch_all(&s.db)
    .await?;
    Ok(Json(rows))
}

#[derive(Deserialize)]
struct Publish {
    /// The manifest as the exact text that was signed.
    manifest: String,
    signature: String,
}

/// Stores a signed manifest and says which files the server still needs (`PUT /v1/app/blobs/{sha256}`).
/// The update is offered once none is missing. Publishing the same manifest again is harmless.
async fn publish(State(s): State<AppState>, Json(req): Json<Publish>) -> ApiResult<Json<Value>> {
    if req.manifest.len() > MAX_MANIFEST {
        return Err(ApiError::BadRequest("the manifest is too large"));
    }
    verified(s.cfg.ota_pubkey, req.manifest.as_bytes(), &req.signature)?;
    let m: Manifest = serde_json::from_str(&req.manifest).map_err(|_| ApiError::BadRequest("the manifest is not valid"))?;
    check(&m).map_err(ApiError::BadRequest)?;
    let created = DateTime::<Utc>::from_timestamp_millis(m.created).ok_or(ApiError::BadRequest("created is milliseconds since 1970"))?;

    let mut tx = s.db.begin().await?;
    let inserted = sqlx::query(
        "insert into ota_updates (id, channel, runtime, created_at, manifest, signature, size, note)
         values ($1, $2, $3, $4, $5, $6, $7, $8) on conflict (id) do nothing",
    )
    .bind(&m.id)
    .bind(&m.channel)
    .bind(&m.runtime)
    .bind(created)
    .bind(&req.manifest)
    .bind(&req.signature)
    .bind(m.files.iter().map(|f| f.size).sum::<i64>())
    .bind(m.note.as_deref().map(|n| n.chars().take(200).collect::<String>()))
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 1;
    if inserted {
        for f in &m.files {
            sqlx::query("insert into ota_files (update_id, path, sha256, size) values ($1, $2, $3, $4)")
                .bind(&m.id)
                .bind(&f.path)
                .bind(&f.sha256)
                .bind(f.size)
                .execute(&mut *tx)
                .await?;
        }
    } else {
        // The id is taken: fine when it is this very manifest (an upload being resumed), else refused.
        let same: Option<String> = sqlx::query_scalar("select manifest from ota_updates where id = $1").bind(&m.id).fetch_optional(&mut *tx).await?;
        if same.as_deref() != Some(req.manifest.as_str()) {
            return Err(ApiError::Conflict(json!({ "id": m.id })));
        }
    }
    complete(&mut tx, &m.id).await?;
    let missing: Vec<String> = sqlx::query_scalar(
        "select distinct f.sha256 from ota_files f where f.update_id = $1
         and not exists (select 1 from ota_blobs b where b.sha256 = f.sha256) order by 1",
    )
    .bind(&m.id)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "id": m.id, "new": inserted, "complete": missing.is_empty(), "missing": missing })))
}

/// Marks updates whose files are all stored (one id, or every update naming a hash).
async fn complete(tx: &mut sqlx::Transaction<'_, sqlx::Postgres>, id: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update ota_updates u set complete = true where u.id = $1 and not u.complete and not exists (
           select 1 from ota_files f where f.update_id = u.id and not exists (select 1 from ota_blobs b where b.sha256 = f.sha256))",
    )
    .bind(id)
    .execute(&mut **tx)
    .await
    .map(|_| ())
}

fn gunzip(gz: &[u8], limit: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    // One byte over the limit is enough to know it is too long (a small upload can't expand without end).
    flate2::read::GzDecoder::new(gz).take(limit + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= limit).then_some(out)
}

/// One file's bytes, gzipped. Kept only when a signed manifest names this hash and size, and the
/// bytes hash to it: nobody without the key can make the server store anything.
async fn store_blob(State(s): State<AppState>, Path(sha256): Path<String>, body: Bytes) -> ApiResult<StatusCode> {
    if !sha_ok(&sha256) {
        return Err(ApiError::BadRequest("not a sha256"));
    }
    let size: Option<i64> = sqlx::query_scalar("select size from ota_files where sha256 = $1 limit 1").bind(&sha256).fetch_optional(&s.db).await?;
    let size = size.ok_or(ApiError::NotFound)?;
    let known: bool = sqlx::query_scalar("select exists (select 1 from ota_blobs where sha256 = $1)").bind(&sha256).fetch_one(&s.db).await?;
    if !known {
        let gz = body.clone();
        let want = sha256.clone();
        let ok = tokio::task::spawn_blocking(move || gunzip(&gz, size as u64).is_some_and(|plain| plain.len() as i64 == size && hex::encode(Sha256::digest(&plain)) == want))
            .await
            .map_err(|e| ApiError::Internal(e.to_string()))?;
        if !ok {
            return Err(ApiError::BadRequest("the body is not the gzip of a file with this sha256 and the signed size"));
        }
        sqlx::query("insert into ota_blobs (sha256, size, gzip) values ($1, $2, $3) on conflict (sha256) do nothing")
            .bind(&sha256)
            .bind(size)
            .bind(body.as_ref())
            .execute(&s.db)
            .await?;
    }
    let mut tx = s.db.begin().await?;
    let ids: Vec<String> = sqlx::query_scalar("select distinct update_id from ota_files where sha256 = $1").bind(&sha256).fetch_all(&mut *tx).await?;
    for id in ids {
        complete(&mut tx, &id).await?;
    }
    tx.commit().await?;
    Ok(if known { StatusCode::OK } else { StatusCode::CREATED })
}

/// A file by its hash. Sent gzipped (`Content-Encoding: gzip`), which every HTTP client undoes itself.
async fn blob(State(s): State<AppState>, Path(sha256): Path<String>) -> ApiResult<Response> {
    if !sha_ok(&sha256) {
        return Err(ApiError::NotFound);
    }
    let gz: Option<Vec<u8>> = sqlx::query_scalar("select gzip from ota_blobs where sha256 = $1").bind(&sha256).fetch_optional(&s.db).await?;
    let gz = gz.ok_or(ApiError::NotFound)?;
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, "application/octet-stream".parse().unwrap());
    headers.insert(header::CONTENT_ENCODING, "gzip".parse().unwrap());
    headers.insert(header::CACHE_CONTROL, "public, max-age=31536000, immutable".parse().unwrap());
    Ok((headers, gz).into_response())
}

/// `KINORA_OTA_PUBKEY`: the publisher's Ed25519 public key, 32 bytes in base64.
pub fn parse_pubkey(text: &str) -> Result<[u8; 32], String> {
    let bytes = B64.decode(text.trim()).map_err(|_| "KINORA_OTA_PUBKEY is not base64".to_string())?;
    <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| "KINORA_OTA_PUBKEY must be 32 bytes".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside_the_update() {
        assert!(path_ok("main.jsbundle"));
        assert!(path_ok("assets/node_modules/expo-router/assets/file@2x.png"));
        for bad in ["", "/etc/passwd", "../x", "a/../b", "a//b", "a/./b", "a b", "a\\b", "a/"] {
            assert!(!path_ok(bad), "{bad}");
        }
    }

    #[test]
    fn a_gzip_can_not_expand_past_the_signed_size() {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(&vec![0u8; 1_000_000]).unwrap();
        let gz = enc.finish().unwrap();
        assert!(gunzip(&gz, 1_000_000).is_some());
        assert!(gunzip(&gz, 999_999).is_none());
        assert!(gunzip(b"not gzip", 10).is_none());
    }
}
