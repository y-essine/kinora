//! The InnerTube `player` request: one POST, no JavaScript, no browser.
//!
//! A stock iOS client sends a JSON body with its own `context.client`, plus
//! `X-YouTube-Client-Name`/`-Version` and its user agent. YouTube answers with
//! `streamingData.adaptiveFormats[].url`: direct, signed CDN links that need no
//! signature deciphering. That is the whole trick. We never send cookies, so
//! playback is not attributable to an account.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT_LANGUAGE, CONTENT_TYPE, USER_AGENT};
use serde_json::{Value, json};
use url::Url;

use crate::model::{Caption, Tracking};
use crate::profile::ProfileId;
use crate::visitor;
use crate::{Attempt, Error, Playback, Stream};

const PLAYER_URL: &str = "https://www.youtube.com/youtubei/v1/player?prettyPrint=false";
/// The endpoint the native iOS/Android clients use (Google API format 2).
const GAPIS_PLAYER_URL: &str =
    "https://youtubei.googleapis.com/youtubei/v1/player?prettyPrint=false";
const ORIGIN: &str = "https://www.youtube.com";
/// A consent cookie is what a browser in the EU sends before it can play.
const CONSENT: &str = "CONSENT=YES+cb";

/// How the lookup runs.
#[derive(Debug, Clone)]
pub struct PlayerOptions {
    /// Client profiles to try, in order.
    pub profiles: Vec<ProfileId>,
    /// Where the visitor id is cached (`None`: nothing is written).
    pub cache_dir: Option<PathBuf>,
    /// One request's timeout.
    pub timeout: Duration,
}

impl Default for PlayerOptions {
    fn default() -> Self {
        Self {
            profiles: ProfileId::PLAYBACK.to_vec(),
            cache_dir: None,
            timeout: Duration::from_secs(12),
        }
    }
}

impl PlayerOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cache_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = Some(dir.into());
        self
    }

    pub fn profiles(mut self, profiles: Vec<ProfileId>) -> Self {
        self.profiles = profiles;
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }
}

/// A reusable YouTube client: one HTTP/2 connection pool, one stable visitor
/// id, and a small in-memory cache of fresh links.
pub struct Youtube {
    http: reqwest::Client,
    cache_dir: Option<PathBuf>,
    profiles: Vec<ProfileId>,
    memo: Mutex<HashMap<String, Playback>>,
    visitor: Mutex<Option<String>>,
}

impl Youtube {
    /// Build the client. The HTTP pool and TLS sessions are reused for every
    /// video, which is most of the difference between ~0.2 s and ~0.5 s.
    pub fn new(options: PlayerOptions) -> Result<Self, Error> {
        if options.profiles.is_empty() {
            return Err(Error::new("no client profile to try", Vec::new()));
        }
        let http = reqwest::Client::builder()
            .user_agent(ProfileId::Ios.user_agent())
            .gzip(true)
            .connect_timeout(Duration::from_secs(4))
            .timeout(options.timeout)
            .pool_idle_timeout(Duration::from_secs(300))
            .tcp_keepalive(Duration::from_secs(60))
            .http2_adaptive_window(true)
            .redirect(reqwest::redirect::Policy::limited(3))
            .build()
            .map_err(|e| Error::new(format!("could not build the HTTP client: {e}"), Vec::new()))?;
        let visitor = options.cache_dir.as_deref().and_then(visitor::load);
        Ok(Self {
            http,
            cache_dir: options.cache_dir,
            profiles: options.profiles,
            memo: Mutex::new(HashMap::new()),
            visitor: Mutex::new(visitor),
        })
    }

    /// A client with no visitor cache (the lab's benchmarks, tests).
    pub fn ephemeral(profiles: Vec<ProfileId>) -> Result<Self, Error> {
        Self::new(PlayerOptions::new().profiles(profiles))
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn cache_dir(&self) -> Option<&std::path::Path> {
        self.cache_dir.as_deref()
    }

    /// The visitor id in use, if one is known.
    pub fn visitor_data(&self) -> Option<String> {
        self.visitor.lock().unwrap().clone()
    }

    /// Load the cached visitor id or ask YouTube for one. The playback path
    /// does not need this: it picks the id out of the first response.
    pub async fn ensure_visitor(&self) -> Option<String> {
        let current = self.visitor_data();
        if current.is_some() {
            return current;
        }
        let fetched = visitor::load_or_fetch(&self.http, self.cache_dir.as_deref()).await;
        if let Some(found) = &fetched {
            *self.visitor.lock().unwrap() = Some(found.clone());
        }
        fetched
    }

    /// A video's streams, from the cache when the links are still fresh.
    pub async fn player(&self, video_id: &str) -> Result<Playback, Error> {
        if let Some(cached) = self.memo.lock().unwrap().get(video_id).cloned() {
            if !cached.expired() {
                log::debug!(
                    "kstream: reusing links for {} ({} left)",
                    video_id,
                    cached
                        .expires_at
                        .saturating_duration_since(Instant::now())
                        .as_secs()
                );
                return Ok(cached);
            }
        }
        let (playback, _) = self.player_with(video_id, &self.profiles).await?;
        self.memo
            .lock()
            .unwrap()
            .insert(video_id.to_owned(), playback.clone());
        Ok(playback)
    }

    /// Ignore the cached links and ask YouTube again (a stream URL that
    /// started answering 403, or a stall).
    pub async fn refresh(&self, video_id: &str) -> Result<Playback, Error> {
        self.invalidate(video_id);
        self.player(video_id).await
    }

    pub fn invalidate(&self, video_id: &str) {
        self.memo.lock().unwrap().remove(video_id);
    }

    /// Try `profiles` in order and return the first answer together with what
    /// every profile said (the lab's `probe` shows the whole list).
    pub async fn player_with(
        &self,
        video_id: &str,
        profiles: &[ProfileId],
    ) -> Result<(Playback, Vec<Attempt>), Error> {
        let video_id = video_id.trim();
        if video_id.is_empty() || video_id.len() > 20 {
            return Err(Error::new("not a YouTube video id", Vec::new()));
        }
        let mut attempts = Vec::with_capacity(profiles.len());
        for profile in profiles {
            let started = Instant::now();
            match self.attempt(video_id, *profile).await {
                Ok(playback) => {
                    let attempt = Attempt::ok(*profile, playback.summary(), started.elapsed());
                    log::debug!(
                        "kstream: {} via {} in {:.2}s",
                        video_id,
                        profile.label(),
                        started.elapsed().as_secs_f64()
                    );
                    attempts.push(attempt);
                    return Ok((playback, attempts));
                }
                Err(result) => {
                    log::debug!(
                        "kstream: {} via {} failed: {} ({:.2}s)",
                        video_id,
                        profile.label(),
                        result,
                        started.elapsed().as_secs_f64()
                    );
                    let status = result
                        .strip_prefix("HTTP ")
                        .and_then(|s| s.split_whitespace().next())
                        .and_then(|s| s.parse::<u16>().ok());
                    attempts.push(Attempt::error(*profile, status, result, started.elapsed()));
                }
            }
        }
        Err(Error::new(
            format!(
                "YouTube gave no playable streams for {video_id} ({} tried)",
                profiles.len()
            ),
            attempts,
        ))
    }

    /// One request with one profile. `Err` carries a printable reason.
    async fn attempt(&self, video_id: &str, profile: ProfileId) -> Result<Playback, String> {
        let visitor = self.visitor_data();
        let mut client = profile.context();
        // A real client sends its visitor id both in the context and as the
        // matching header, so do the same.
        if let Some(visitor) = &visitor {
            client["visitorData"] = json!(visitor);
        }
        let body = json!({
            "context": { "client": client },
            "videoId": video_id,
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let body = serde_json::to_vec(&body)
            .map_err(|e| format!("could not build the request body: {e}"))?;

        let endpoint = if profile.is_mobile() {
            GAPIS_PLAYER_URL
        } else {
            PLAYER_URL
        };
        let mut request = self
            .http
            .post(endpoint)
            .header(CONTENT_TYPE, "application/json")
            .header("X-YouTube-Client-Name", profile.client_number())
            .header("X-YouTube-Client-Version", profile.client_version())
            .header(USER_AGENT, profile.user_agent())
            .header(ACCEPT_LANGUAGE, "en-US,en;q=0.9");
        if profile.is_mobile() {
            request = request.header("X-Goog-Api-Format-Version", "2");
        } else {
            request = request.header("Origin", ORIGIN);
            if profile == ProfileId::Web {
                request = request
                    .header("Referer", format!("{ORIGIN}/"))
                    .header("Cookie", CONSENT);
            }
        }
        if let Some(visitor) = &visitor {
            request = request
                .header("X-Goog-EOM-Visitor-Id", visitor)
                .header("X-Goog-Visitor-Id", visitor);
        }

        let response = request
            .body(body)
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = response.status();
        let bytes = response
            .bytes()
            .await
            .map_err(|e| format!("could not read the response: {e}"))?;
        if !status.is_success() {
            let text = String::from_utf8_lossy(&bytes);
            return Err(format!(
                "HTTP {status}: {}",
                text.chars().take(160).collect::<String>()
            ));
        }
        let json: Value = serde_json::from_slice(&bytes)
            .map_err(|e| format!("the response was not JSON: {e}"))?;

        // A visitor id from YouTube is a better identity than one we invent.
        if let Some(visitor) = json["responseContext"]["visitorData"]
            .as_str()
            .filter(|v| !v.is_empty())
        {
            let mut current = self.visitor.lock().unwrap();
            if current.as_deref() != Some(visitor) {
                if let Some(dir) = &self.cache_dir {
                    visitor::store(dir, visitor);
                }
                *current = Some(visitor.to_owned());
            }
        }

        let playability = &json["playabilityStatus"];
        let playability_status = playability["status"].as_str().unwrap_or("UNKNOWN");
        if playability_status != "OK" {
            let reason = playability["reason"]
                .as_str()
                .or_else(|| {
                    playability["errorScreen"]["playerErrorMessageRenderer"]["reason"]["simpleText"]
                        .as_str()
                })
                .unwrap_or("");
            let detail =
                playability["errorScreen"]["playerErrorMessageRenderer"]["subreason"]["simpleText"]
                    .as_str()
                    .unwrap_or("");
            let message = [reason, detail]
                .iter()
                .filter(|s| !s.is_empty())
                .cloned()
                .collect::<Vec<_>>()
                .join(" ");
            return Err(if message.is_empty() {
                playability_status.to_owned()
            } else {
                format!("{playability_status}: {message}")
            });
        }

        let streaming = &json["streamingData"];
        let mut formats: Vec<&Value> = Vec::new();
        for key in ["adaptiveFormats", "formats"] {
            if let Some(list) = streaming[key].as_array() {
                formats.extend(list);
            }
        }
        let mut audio = Vec::new();
        let mut video = Vec::new();
        for format in &formats {
            if let Some(stream) = parse_stream(format) {
                if stream.is_audio() {
                    audio.push(stream);
                } else if stream.is_video() {
                    video.push(stream);
                }
            }
        }

        let hls_url = streaming["hlsManifestUrl"]
            .as_str()
            .and_then(|url| Url::parse(url).ok());
        if audio.is_empty() && video.is_empty() && hls_url.is_none() {
            if streaming["serverAbrStreamingUrl"].is_string() {
                return Err(
                    "OK but server-ABR only (this client version has no direct URLs)".to_owned(),
                );
            }
            return Err("OK but no playable streams".to_owned());
        }

        let expires_in = parse_u64(&streaming["expiresInSeconds"]).unwrap_or(21_600);
        let duration = parse_f64(&json["videoDetails"]["lengthSeconds"]);
        let live = json["videoDetails"]["isLiveContent"]
            .as_bool()
            .unwrap_or(false)
            || playability["liveStreamability"].is_object();

        let playback = Playback {
            video_id: video_id.to_owned(),
            profile,
            title: json["videoDetails"]["title"]
                .as_str()
                .unwrap_or("")
                .to_owned(),
            duration,
            live,
            hls_url,
            expires_in,
            expires_at: Instant::now()
                + Duration::from_secs(expires_in.saturating_sub(600).max(60)),
            audio,
            video,
            visitor_data: self.visitor_data(),
            format_count: formats.len(),
            tracking: parse_tracking(&json["playbackTracking"]),
            author: text_of(&json["videoDetails"]["author"]),
            channel_id: text_of(&json["videoDetails"]["channelId"]),
            description: text_of(&json["videoDetails"]["shortDescription"]),
            views: parse_u64(&json["videoDetails"]["viewCount"]),
            captions: parse_captions(&json["captions"]),
        };
        Ok(playback)
    }
}

/// Parse one `adaptiveFormats` entry. `None` for DRM-only or unusable entries.
fn parse_stream(format: &Value) -> Option<Stream> {
    if format["drmFamilies"]
        .as_array()
        .is_some_and(|d| !d.is_empty())
        || format["drmInfos"].as_array().is_some_and(|d| !d.is_empty())
    {
        return None;
    }
    let mime = format["mimeType"].as_str().unwrap_or("");
    if !(mime.starts_with("audio/") || mime.starts_with("video/")) {
        return None;
    }

    let (mut url, ciphered) = match format["url"].as_str().filter(|u| !u.is_empty()) {
        Some(url) => (url.to_owned(), false),
        None => {
            // `signatureCipher` is a form-encoded query with a `url` field.
            let cipher = format["signatureCipher"]
                .as_str()
                .or_else(|| format["cipher"].as_str())?;
            let url = url::form_urlencoded::parse(cipher.as_bytes())
                .find(|(key, _)| key == "url")
                .map(|(_, value)| value.into_owned())?;
            (url, true)
        }
    };
    if url.starts_with("//") {
        url.insert_str(0, "https:");
    }
    let url = Url::parse(&url).ok()?;

    let audio_track = format["audioTrack"]["displayName"]
        .as_str()
        .map(str::to_owned);
    let audio_default = match format["audioTrack"]["audioIsDefault"].as_bool() {
        Some(default) => default,
        // No track information: the only track is the original one.
        None => true,
    };

    Some(Stream {
        itag: parse_u64(&format["itag"]).unwrap_or(0) as u32,
        mime: mime.to_owned(),
        codec: codec_of(mime),
        bitrate: parse_u64(&format["bitrate"]).unwrap_or(0),
        width: parse_u64(&format["width"]).map(|v| v as u32),
        height: parse_u64(&format["height"]).map(|v| v as u32),
        fps: parse_u64(&format["fps"]).map(|v| v as u32),
        url,
        init_range: parse_range(&format["initRange"]),
        index_range: parse_range(&format["indexRange"]),
        content_length: parse_u64(&format["contentLength"]),
        audio_track,
        audio_default,
        hdr: is_hdr(format),
        ciphered,
    })
}

fn text_of(value: &Value) -> String {
    value.as_str().unwrap_or("").to_owned()
}

/// The caption tracks of a player response (`captions`), as WebVTT links:
/// the uploader's own tracks first, the automatic ones after.
fn parse_captions(value: &Value) -> Vec<Caption> {
    let Some(tracks) = value["playerCaptionsTracklistRenderer"]["captionTracks"].as_array() else {
        return Vec::new();
    };
    let mut captions: Vec<Caption> = tracks
        .iter()
        .filter_map(|track| {
            let mut url = Url::parse(track["baseUrl"].as_str()?).ok()?;
            if !url.scheme().starts_with("http") {
                return None;
            }
            let pairs: Vec<(String, String)> = url
                .query_pairs()
                .filter(|(key, _)| key != "fmt")
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect();
            url.query_pairs_mut().clear().extend_pairs(pairs).append_pair("fmt", "vtt");
            let lang = text_of(&track["languageCode"]);
            let name = track["name"]["simpleText"]
                .as_str()
                .or_else(|| track["name"]["runs"][0]["text"].as_str())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or(&lang)
                .trim()
                .to_owned();
            Some(Caption {
                url,
                lang,
                name,
                auto: track["kind"].as_str() == Some("asr"),
            })
        })
        .collect();
    captions.sort_by_key(|caption| caption.auto);
    captions
}

fn parse_tracking(value: &Value) -> Option<Tracking> {
    Some(Tracking {
        playback_url: Url::parse(value["videostatsPlaybackUrl"]["baseUrl"].as_str()?).ok()?,
        watchtime_url: Url::parse(value["videostatsWatchtimeUrl"]["baseUrl"].as_str()?).ok()?,
    })
}

fn codec_of(mime: &str) -> String {
    mime.split("codecs=")
        .nth(1)
        .map(|codec| codec.trim_matches(|c| c == '"' || c == ' ').to_owned())
        .unwrap_or_default()
}

fn parse_range(value: &Value) -> Option<(u64, u64)> {
    Some((parse_u64(&value["start"])?, parse_u64(&value["end"])?))
}

fn parse_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn parse_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// `colorInfo.primaries` is absent or `BT709` for SDR; HDR says otherwise.
fn is_hdr(format: &Value) -> bool {
    match format["colorInfo"]["primaries"].as_str() {
        Some(primaries) => !primaries.eq_ignore_ascii_case("BT709"),
        None => format["isHdr"].as_bool().unwrap_or(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn caption_tracks_come_as_webvtt_links_the_uploaders_first() {
        let captions = parse_captions(&json!({ "playerCaptionsTracklistRenderer": { "captionTracks": [
            { "baseUrl": "https://www.youtube.com/api/timedtext?v=abc&lang=en&kind=asr&fmt=srv3",
              "name": { "runs": [{ "text": "English (auto-generated)" }] }, "languageCode": "en", "kind": "asr" },
            { "baseUrl": "https://www.youtube.com/api/timedtext?v=abc&lang=fr",
              "name": { "simpleText": "French" }, "languageCode": "fr" },
            { "baseUrl": "not a link", "languageCode": "de" },
        ] } }));
        assert_eq!(captions.len(), 2);
        assert_eq!((captions[0].name.as_str(), captions[0].lang.as_str(), captions[0].auto), ("French", "fr", false));
        assert!(captions[0].url.as_str().ends_with("v=abc&lang=fr&fmt=vtt"));
        assert!(captions[1].auto);
        assert!(captions[1].url.as_str().ends_with("fmt=vtt") && !captions[1].url.as_str().contains("srv3"));
        assert!(parse_captions(&json!(null)).is_empty());
    }

    #[test]
    fn parses_a_direct_stream() {
        let format = json!({
            "itag": 140,
            "mimeType": "audio/mp4; codecs=\"mp4a.40.2\"",
            "bitrate": 130677,
            "url": "https://rr1---sn-x.googlevideo.com/videoplayback?itag=140&x=1",
            "initRange": { "start": "0", "end": "722" },
            "indexRange": { "start": "723", "end": "1018" },
            "contentLength": "3449447",
        });
        let stream = parse_stream(&format).unwrap();
        assert_eq!(stream.itag, 140);
        assert_eq!(stream.codec, "mp4a.40.2");
        assert_eq!(stream.init_range, Some((0, 722)));
        assert!(stream.dash_ready());
        assert!(stream.audio_default);
    }

    #[test]
    fn recognises_a_ciphered_stream_without_using_it() {
        let format = json!({
            "itag": 251,
            "mimeType": "audio/webm; codecs=\"opus\"",
            "bitrate": 136544,
            "signatureCipher": "s=abc&sp=sig&url=https%3A%2F%2Frr1---sn-x.googlevideo.com%2Fvideoplayback%3Fitag%3D251",
        });
        let stream = parse_stream(&format).unwrap();
        assert!(stream.ciphered);
        assert!(!stream.dash_ready());
    }

    #[test]
    fn ranges_accept_numbers_and_strings() {
        assert_eq!(parse_range(&json!({"start": 0, "end": "9"})), Some((0, 9)));
        assert_eq!(parse_range(&json!({"start": "x", "end": 9})), None);
    }

    #[test]
    fn tracking_urls_are_parsed() {
        let tracking = parse_tracking(&json!({
            "videostatsPlaybackUrl": { "baseUrl": "https://s.youtube.com/api/stats/playback?len=10" },
            "videostatsWatchtimeUrl": { "baseUrl": "https://s.youtube.com/api/stats/watchtime?len=10" }
        }))
        .unwrap();
        assert_eq!(tracking.playback_url.host_str(), Some("s.youtube.com"));
        assert_eq!(tracking.watchtime_url.path(), "/api/stats/watchtime");
        assert!(parse_tracking(&json!({})).is_none());
    }

    #[test]
    fn hdr_is_read_from_the_colour_info() {
        assert!(!is_hdr(&json!({})));
        assert!(!is_hdr(&json!({"colorInfo": {"primaries": "BT709"}})));
        assert!(is_hdr(&json!({"colorInfo": {"primaries": "BT2020"}})));
    }
}
