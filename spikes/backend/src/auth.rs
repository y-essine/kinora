//! Accounts without passwords: an email gets a 6-digit code, the code gets a pair of tokens.
//! Access tokens are short JWTs checked without the database; refresh tokens are opaque,
//! stored hashed, and rotate on every use (a reused one revokes its whole family).

use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, request::Parts},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{Duration, Utc};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rand::{Rng, RngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

pub const ACCESS_TTL: Duration = Duration::minutes(15);
pub const REFRESH_TTL: Duration = Duration::days(60);
const CODE_TTL: Duration = Duration::minutes(10);
const CODE_TRIES: i32 = 5;
const CODES_PER_HOUR: i64 = 5;
const PAIR_TTL: Duration = Duration::minutes(5);
/// New accounts and pairing claims per client IP per hour (Cloudflare's `cf-connecting-ip`).
const OPEN_PER_HOUR: u32 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/v1/auth/code", post(send_code))
        .route("/v1/auth/verify", post(verify))
        .route("/v1/auth/refresh", post(refresh))
        .route("/v1/auth/logout", post(logout))
        .route("/v1/auth/register", post(register))
        .route("/v1/auth/pair", post(pair))
        .route("/v1/auth/pair/claim", post(claim))
        .route("/v1/me", get(me).patch(rename))
}

pub fn sha256_hex(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(h.finalize())
}

/// Equal-time comparison of two hashes.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn normalize_email(raw: &str) -> Option<String> {
    let email = raw.trim().to_lowercase();
    let (local, domain) = email.split_once('@')?;
    let ok = !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && email.len() <= 254
        && !email.chars().any(|c| c.is_whitespace() || c.is_control());
    ok.then_some(email)
}

#[derive(Deserialize)]
struct CodeRequest {
    email: String,
}

async fn send_code(State(s): State<AppState>, Json(req): Json<CodeRequest>) -> ApiResult<StatusCode> {
    let email = normalize_email(&req.email).ok_or(ApiError::BadRequest("that is not an email address"))?;
    let recent: i64 = sqlx::query_scalar("select count(*) from login_codes where email = $1 and created_at > now() - interval '1 hour'")
        .bind(&email)
        .fetch_one(&s.db)
        .await?;
    if recent >= CODES_PER_HOUR {
        return Err(ApiError::TooMany);
    }
    let code = format!("{:06}", OsRng.gen_range(0..1_000_000));
    sqlx::query("insert into login_codes (email, code_hash, expires_at) values ($1, $2, $3)")
        .bind(&email)
        .bind(sha256_hex(&[&s.cfg.code_pepper, &email, &code]))
        .bind(Utc::now() + CODE_TTL)
        .execute(&s.db)
        .await?;
    s.mailer.send_code(&email, &code);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct VerifyRequest {
    email: String,
    code: String,
    device: Option<String>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
    pub expires_in: i64,
    pub user: UserView,
}

#[derive(Serialize, Deserialize, Debug, sqlx::FromRow)]
pub struct UserView {
    pub id: Uuid,
    pub email: Option<String>,
    pub name: Option<String>,
}

async fn verify(State(s): State<AppState>, Json(req): Json<VerifyRequest>) -> ApiResult<Json<Tokens>> {
    let email = normalize_email(&req.email).ok_or(ApiError::BadRequest("that is not an email address"))?;
    let code = req.code.trim();
    let mut tx = s.db.begin().await?;
    let row: Option<(i64, String, i32)> = sqlx::query_as(
        "select id, code_hash, tries from login_codes
         where email = $1 and not used and expires_at > now()
         order by created_at desc limit 1 for update",
    )
    .bind(&email)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((id, hash, tries)) = row else {
        return Err(ApiError::Unauthorized);
    };
    if tries >= CODE_TRIES {
        sqlx::query("update login_codes set used = true where id = $1").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        return Err(ApiError::TooMany);
    }
    if !same(&hash, &sha256_hex(&[&s.cfg.code_pepper, &email, code])) {
        sqlx::query("update login_codes set tries = tries + 1 where id = $1").bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        return Err(ApiError::Unauthorized);
    }
    sqlx::query("update login_codes set used = true where id = $1").bind(id).execute(&mut *tx).await?;
    let user: UserView = sqlx::query_as(
        "insert into users (id, email) values ($1, $2)
         on conflict (email) do update set email = excluded.email
         returning id, email, name",
    )
    .bind(Uuid::new_v4())
    .bind(&email)
    .fetch_one(&mut *tx)
    .await?;
    let tokens = issue(&s, &mut tx, user, Uuid::new_v4(), req.device.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(tokens))
}

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    iat: i64,
    exp: i64,
}

pub fn access_token(secret: &str, user: Uuid) -> String {
    let now = Utc::now();
    let claims = Claims { sub: user, iat: now.timestamp(), exp: (now + ACCESS_TTL).timestamp() };
    jsonwebtoken::encode(&Header::new(Algorithm::HS256), &claims, &EncodingKey::from_secret(secret.as_bytes()))
        .expect("HS256 encoding cannot fail")
}

pub fn check_access(secret: &str, token: &str) -> Option<Uuid> {
    let mut v = Validation::new(Algorithm::HS256);
    v.leeway = 5;
    jsonwebtoken::decode::<Claims>(token, &DecodingKey::from_secret(secret.as_bytes()), &v).ok().map(|d| d.claims.sub)
}

async fn issue(
    s: &AppState,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: UserView,
    family: Uuid,
    device: Option<&str>,
) -> ApiResult<Tokens> {
    let mut raw = [0u8; 32];
    OsRng.fill_bytes(&mut raw);
    let refresh = URL_SAFE_NO_PAD.encode(raw);
    sqlx::query(
        "insert into refresh_tokens (id, user_id, family, token_hash, device, expires_at) values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(family)
    .bind(sha256_hex(&[&refresh]))
    .bind(device.map(|d| d.chars().take(80).collect::<String>()))
    .bind(Utc::now() + REFRESH_TTL)
    .execute(&mut **tx)
    .await?;
    Ok(Tokens { access: access_token(&s.cfg.jwt_secret, user.id), refresh, expires_in: ACCESS_TTL.num_seconds(), user })
}

#[derive(Deserialize)]
struct RefreshRequest {
    refresh: String,
}

async fn refresh(State(s): State<AppState>, Json(req): Json<RefreshRequest>) -> ApiResult<Json<Tokens>> {
    let mut tx = s.db.begin().await?;
    let row: Option<(Uuid, Uuid, Uuid, Option<String>, bool, bool, chrono::DateTime<Utc>)> = sqlx::query_as(
        "select id, user_id, family, device, used, revoked, expires_at from refresh_tokens where token_hash = $1 for update",
    )
    .bind(sha256_hex(&[&req.refresh]))
    .fetch_optional(&mut *tx)
    .await?;
    let Some((id, user_id, family, device, used, revoked, expires)) = row else {
        return Err(ApiError::Unauthorized);
    };
    if used {
        // Someone kept an old token: end every session of this family.
        sqlx::query("update refresh_tokens set revoked = true where family = $1").bind(family).execute(&mut *tx).await?;
        tx.commit().await?;
        tracing::warn!(%user_id, %family, "refresh token reused: family revoked");
        return Err(ApiError::Unauthorized);
    }
    if revoked || expires < Utc::now() {
        return Err(ApiError::Unauthorized);
    }
    sqlx::query("update refresh_tokens set used = true where id = $1").bind(id).execute(&mut *tx).await?;
    let user: UserView = sqlx::query_as("select id, email, name from users where id = $1").bind(user_id).fetch_one(&mut *tx).await?;
    let tokens = issue(&s, &mut tx, user, family, device.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(tokens))
}

async fn logout(State(s): State<AppState>, Json(req): Json<RefreshRequest>) -> ApiResult<StatusCode> {
    sqlx::query(
        "update refresh_tokens set revoked = true
         where family = (select family from refresh_tokens where token_hash = $1)",
    )
    .bind(sha256_hex(&[&req.refresh]))
    .execute(&s.db)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(State(s): State<AppState>, AuthUser(id): AuthUser) -> ApiResult<Json<UserView>> {
    let user = sqlx::query_as("select id, email, name from users where id = $1")
        .bind(id)
        .fetch_optional(&s.db)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    Ok(Json(user))
}

#[derive(Deserialize)]
struct Rename {
    name: String,
}

/// The name other people see in a session (see `valid_name`), unique.
async fn rename(State(s): State<AppState>, AuthUser(id): AuthUser, Json(req): Json<Rename>) -> ApiResult<Json<UserView>> {
    let name = valid_name(&req.name)?;
    let user = sqlx::query_as("update users set name = $2 where id = $1 returning id, email, name")
        .bind(id)
        .bind(&name)
        .fetch_optional(&s.db)
        .await
        .map_err(|e| taken(e, &name))?
        .ok_or(ApiError::Unauthorized)?;
    Ok(Json(user))
}

/// A name: 2 to 24 letters, digits, `_` or `.` (unique, whatever the case).
pub fn valid_name(raw: &str) -> ApiResult<String> {
    let name = raw.trim();
    let n = name.chars().count();
    if !(2..=24).contains(&n) || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
        return Err(ApiError::BadRequest("a name is 2 to 24 letters, digits, _ or ."));
    }
    // These would hide behind /v1/users/search and /v1/users/suggested.
    if ["search", "suggested"].contains(&name.to_lowercase().as_str()) {
        return Err(ApiError::BadRequest("that name is reserved"));
    }
    Ok(name.to_string())
}

/// A unique-name violation is a 409 for that name; anything else stays an error.
fn taken(e: sqlx::Error, name: &str) -> ApiError {
    match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => ApiError::Conflict(serde_json::json!({ "name": name, "taken": true })),
        _ => e.into(),
    }
}

/// Counts opens (new accounts, pairing claims) per client IP in this process; Cloudflare tells the IP.
fn open_allowed(headers: &HeaderMap) -> bool {
    static SEEN: std::sync::OnceLock<dashmap::DashMap<String, (i64, u32)>> = std::sync::OnceLock::new();
    let ip = headers
        .get("cf-connecting-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or("").trim().to_string())
        .unwrap_or_default();
    let hour = Utc::now().timestamp() / 3600;
    let seen = SEEN.get_or_init(Default::default);
    let mut e = seen.entry(ip).or_insert((hour, 0));
    if e.0 != hour {
        *e = (hour, 0);
    }
    e.1 += 1;
    e.1 <= OPEN_PER_HOUR
}

#[derive(Deserialize)]
struct RegisterRequest {
    name: String,
    device: Option<String>,
}

/// A new account with just a name; this device gets its tokens.
async fn register(State(s): State<AppState>, headers: HeaderMap, Json(req): Json<RegisterRequest>) -> ApiResult<Json<Tokens>> {
    let name = valid_name(&req.name)?;
    if !open_allowed(&headers) {
        return Err(ApiError::TooMany);
    }
    let mut tx = s.db.begin().await?;
    let user: UserView = sqlx::query_as("insert into users (id, name) values ($1, $2) returning id, email, name")
        .bind(Uuid::new_v4())
        .bind(&name)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| taken(e, &name))?;
    let tokens = issue(&s, &mut tx, user, Uuid::new_v4(), req.device.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(tokens))
}

#[derive(Serialize, Deserialize)]
pub struct PairCode {
    pub code: String,
    pub expires_in: i64,
}

/// A signed-in device asks for a code to show; another device claims it within 5 minutes.
async fn pair(State(s): State<AppState>, AuthUser(user): AuthUser) -> ApiResult<Json<PairCode>> {
    let code = crate::sessions::new_code();
    sqlx::query("insert into pair_codes (code_hash, user_id, expires_at) values ($1, $2, $3)")
        .bind(sha256_hex(&[&s.cfg.code_pepper, "pair", &code]))
        .bind(user)
        .bind(Utc::now() + PAIR_TTL)
        .execute(&s.db)
        .await?;
    Ok(Json(PairCode { code, expires_in: PAIR_TTL.num_seconds() }))
}

#[derive(Deserialize)]
struct ClaimRequest {
    code: String,
    device: Option<String>,
}

async fn claim(State(s): State<AppState>, headers: HeaderMap, Json(req): Json<ClaimRequest>) -> ApiResult<Json<Tokens>> {
    if !open_allowed(&headers) {
        return Err(ApiError::TooMany);
    }
    let code = req.code.trim().to_uppercase();
    let mut tx = s.db.begin().await?;
    let user: Option<UserView> = sqlx::query_as(
        "with c as (update pair_codes set used = true
                    where code_hash = $1 and not used and expires_at > now() returning user_id)
         select u.id, u.email, u.name from users u join c on c.user_id = u.id",
    )
    .bind(sha256_hex(&[&s.cfg.code_pepper, "pair", &code]))
    .fetch_optional(&mut *tx)
    .await?;
    let user = user.ok_or(ApiError::Unauthorized)?;
    let tokens = issue(&s, &mut tx, user, Uuid::new_v4(), req.device.as_deref()).await?;
    tx.commit().await?;
    Ok(Json(tokens))
}

/// The signed-in user, from `Authorization: Bearer <access token>`.
pub struct AuthUser(pub Uuid);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, s: &AppState) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(ApiError::Unauthorized)?;
        check_access(&s.cfg.jwt_secret, token).map(AuthUser).ok_or(ApiError::Unauthorized)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails_are_normalized_and_checked() {
        assert_eq!(normalize_email("  Me@Example.COM "), Some("me@example.com".into()));
        for bad in ["", "me", "@example.com", "me@", "me@example", "me@.com", "me@example.", "m e@example.com"] {
            assert_eq!(normalize_email(bad), None, "{bad}");
        }
    }

    #[test]
    fn access_tokens_round_trip_and_reject_other_secrets() {
        let id = Uuid::new_v4();
        let t = access_token("a-secret-that-is-long-enough-1234567890", id);
        assert_eq!(check_access("a-secret-that-is-long-enough-1234567890", &t), Some(id));
        assert_eq!(check_access("another-secret-that-is-long-enough-12345", &t), None);
        assert_eq!(check_access("a-secret-that-is-long-enough-1234567890", "garbage"), None);
    }
}
