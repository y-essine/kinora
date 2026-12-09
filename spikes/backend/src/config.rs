use std::{env, net::SocketAddr};

/// Settings from the environment (see deploy/.env.example).
#[derive(Clone, Debug)]
pub struct Config {
    pub bind: SocketAddr,
    pub database_url: String,
    /// Signs access tokens (HS256). At least 32 bytes.
    pub jwt_secret: String,
    /// Mixed into sign-in code hashes, so a database dump alone can't test codes.
    pub code_pepper: String,
    /// Log sign-in codes instead of mailing them (development only).
    pub log_codes: bool,
    /// The Ed25519 public key app updates must be signed with (ota.rs). Without it nothing can be published.
    pub ota_pubkey: Option<[u8; 32]>,
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        let get = |k: &str| env::var(k).map_err(|_| format!("{k} is not set"));
        let jwt_secret = get("KINORA_JWT_SECRET")?;
        if jwt_secret.len() < 32 {
            return Err("KINORA_JWT_SECRET must be at least 32 characters".into());
        }
        Ok(Self {
            bind: env::var("KINORA_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into()).parse().map_err(|e| format!("KINORA_BIND: {e}"))?,
            database_url: get("DATABASE_URL")?,
            jwt_secret,
            code_pepper: get("KINORA_CODE_PEPPER")?,
            log_codes: env::var("KINORA_LOG_CODES").is_ok_and(|v| v == "1"),
            ota_pubkey: env::var("KINORA_OTA_PUBKEY").ok().filter(|v| !v.trim().is_empty()).map(|v| crate::ota::parse_pubkey(&v)).transpose()?,
        })
    }
}
