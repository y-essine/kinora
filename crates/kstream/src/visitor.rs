//! YouTube's visitor id: the anonymous device identity that makes a client
//! look like a returning device instead of a fresh one on every request.
//!
//! The id is handed out by YouTube itself (in `responseContext.visitorData`)
//! and cached next to the app's other caches. It is not a cookie and is not
//! tied to an account; it is the same thing a browser stores after its first
//! visit. A stable id means fewer "confirm you're not a bot" challenges.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::Error;
use crate::profile::ProfileId;

const FILE: &str = "kstream-visitor.json";
const MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    visitor_data: String,
    fetched_at: i64,
}

fn path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(FILE)
}

/// The cached visitor id, if there is a fresh one.
pub fn load(cache_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path(cache_dir)).ok()?;
    let stored: Stored = serde_json::from_str(&text).ok()?;
    if stored.visitor_data.is_empty() {
        return None;
    }
    if chrono::Utc::now().timestamp() - stored.fetched_at > MAX_AGE_SECS {
        return None;
    }
    Some(stored.visitor_data)
}

/// Keep the id YouTube handed us. Best effort: a read-only cache is fine.
pub fn store(cache_dir: &Path, visitor_data: &str) {
    if visitor_data.is_empty() {
        return;
    }
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(cache_dir)?;
        let stored = Stored {
            visitor_data: visitor_data.to_owned(),
            fetched_at: chrono::Utc::now().timestamp(),
        };
        let tmp = cache_dir.join(format!("{FILE}.part"));
        std::fs::write(&tmp, serde_json::to_vec(&stored)?)?;
        std::fs::rename(tmp, path(cache_dir))
    })();
    if let Err(e) = result {
        log::debug!("kstream: could not cache the visitor id: {e}");
    }
}

/// Ask YouTube for a fresh visitor id (`/youtubei/v1/visitor_id`). Used by
/// the account's browser-like requests, which need a stable id before the
/// first playback happens. The playback client gets one for free from its
/// first response, so it never spends a request on this.
pub async fn fetch(http: &reqwest::Client, cache_dir: Option<&Path>) -> Result<String, Error> {
    let body = serde_json::json!({
        "context": {
            "client": ProfileId::Web.context(),
        }
    });
    let response = http
        .post("https://www.youtube.com/youtubei/v1/visitor_id?prettyPrint=false")
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::USER_AGENT, ProfileId::Web.user_agent())
        .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
        .header("Origin", "https://www.youtube.com")
        .timeout(Duration::from_secs(6))
        .body(serde_json::to_vec(&body).map_err(|e| Error::new(e.to_string(), Vec::new()))?)
        .send()
        .await
        .map_err(|e| Error::new(format!("visitor id request failed: {e}"), Vec::new()))?;
    let status = response.status();
    let bytes = response
        .bytes()
        .await
        .map_err(|e| Error::new(format!("visitor id response failed: {e}"), Vec::new()))?;
    if !status.is_success() {
        return Err(Error::new(
            format!("visitor id request answered {status}"),
            Vec::new(),
        ));
    }
    let json: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| Error::new(format!("visitor id was not JSON: {e}"), Vec::new()))?;
    let visitor = json["responseContext"]["visitorData"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::new("YouTube sent no visitor id", Vec::new()))?
        .to_owned();
    if let Some(dir) = cache_dir {
        store(dir, &visitor);
    }
    Ok(visitor)
}

/// The cached id, or a fresh one (and keep it).
pub async fn load_or_fetch(http: &reqwest::Client, cache_dir: Option<&Path>) -> Option<String> {
    if let Some(dir) = cache_dir {
        if let Some(visitor) = load(dir) {
            return Some(visitor);
        }
    }
    match fetch(http, cache_dir).await {
        Ok(visitor) => Some(visitor),
        Err(e) => {
            log::debug!("kstream: no visitor id: {e}");
            None
        }
    }
}
