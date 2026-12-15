//! What a `player` response gives us, in a form the app can use.

use std::fmt;
use std::time::{Duration, Instant};

use url::Url;

use crate::profile::ProfileId;

/// One resolved video: metadata plus every direct stream YouTube offered.
#[derive(Debug, Clone)]
pub struct Playback {
    pub video_id: String,
    /// The client profile that answered.
    pub profile: ProfileId,
    pub title: String,
    pub duration: Option<f64>,
    pub live: bool,
    /// The HLS master playlist (live streams, and a last-resort fallback).
    pub hls_url: Option<Url>,
    /// How long YouTube said the direct links are good for.
    pub expires_in: u64,
    pub expires_at: Instant,
    pub audio: Vec<Stream>,
    pub video: Vec<Stream>,
    /// The visitor id YouTube handed out (or confirmed) for this device.
    pub visitor_data: Option<String>,
    /// How many formats the response held, including ones we cannot play.
    pub format_count: usize,
    /// The watch-history beacons the browser would send (see `Tracking`).
    pub tracking: Option<Tracking>,
    /// Who uploaded it, as the player response names them.
    pub author: String,
    pub channel_id: String,
    /// The description as plain text.
    pub description: String,
    pub views: Option<u64>,
    /// The caption tracks YouTube offers, the uploader's own before the
    /// automatic ones.
    pub captions: Vec<Caption>,
}

/// One caption track of a video.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    /// Where its WebVTT text is.
    pub url: Url,
    /// The language code, e.g. `en` or `pt-BR`.
    pub lang: String,
    /// The name to show, e.g. `English (auto-generated)`.
    pub name: String,
    /// Made by speech recognition.
    pub auto: bool,
}

/// The two `s.youtube.com` beacons a browser sends so the account's watch
/// history learns about a video. yt-dlp sends the same two requests (with
/// yt-dlp's own client); Kinora can send them exactly like the browser and
/// without starting Python.
#[derive(Debug, Clone)]
pub struct Tracking {
    pub playback_url: Url,
    pub watchtime_url: Url,
}

impl Tracking {
    /// The two URLs to GET, with the parameters yt-dlp adds (`cpn`, `cmt`,
    /// `ver`, `el`, and `st`/`et` for the watchtime beacon).
    pub fn watch_urls(&self) -> (Url, Url) {
        let cpn = cpn();
        let length = self
            .playback_url
            .query_pairs()
            .find(|(key, _)| key == "len")
            .and_then(|(_, value)| value.parse::<f64>().ok())
            .unwrap_or(2.5);
        let end = format!("{:.1}", (length - 1.0).max(0.0));
        let common = [
            ("ver", "2".to_owned()),
            ("cpn", cpn.clone()),
            ("cmt", end.clone()),
            ("el", "detailpage".to_owned()),
        ];
        let playback = with_query(&self.playback_url, &common);
        let mut watchtime_updates = common.to_vec();
        watchtime_updates.push(("st", "0".to_owned()));
        watchtime_updates.push(("et", end));
        let watchtime = with_query(&self.watchtime_url, &watchtime_updates);
        (playback, watchtime)
    }
}

/// A 16-character client playback nonce, the same alphabet yt-dlp uses.
fn cpn() -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";
    let mut state = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        | 1;
    (0..16)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            ALPHABET[(state & 63) as usize] as char
        })
        .collect()
}

fn with_query(url: &Url, updates: &[(&str, String)]) -> Url {
    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    for (key, value) in updates {
        pairs.retain(|(existing, _)| existing != key);
        pairs.push(((*key).to_owned(), value.clone()));
    }
    let mut url = url.clone();
    url.set_query(None);
    url.query_pairs_mut().extend_pairs(pairs);
    url
}

impl Playback {
    /// Whether the links are past (or close to) their expiry.
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }

    /// Audio streams fit for a DASH manifest: playable, original language,
    /// lowest bitrate first (the player starts low and adapts up).
    pub fn audio_for_manifest(&self) -> Vec<&Stream> {
        let mut streams: Vec<&Stream> = self
            .audio
            .iter()
            .filter(|s| s.dash_ready())
            .filter(|s| s.audio_default)
            .collect();
        if streams.is_empty() {
            streams = self.audio.iter().filter(|s| s.dash_ready()).collect();
        }
        // AAC/MP4 first: GStreamer's DASH demuxer handles SegmentBase + MP4
        // reliably, while WebM/Opus can fail on the init segment ("got eos
        // and didn't receive a complete header object"). Opus is the fallback
        // only when a video has no AAC stream at all.
        let aac: Vec<&Stream> = streams
            .iter()
            .copied()
            .filter(|s| s.codec.starts_with("mp4a"))
            .collect();
        let mut chosen = if aac.is_empty() {
            streams
                .into_iter()
                .filter(|s| s.codec.starts_with("opus"))
                .collect()
        } else {
            aac
        };
        chosen.sort_by_key(|s| s.bitrate);
        chosen
    }

    /// Video streams fit for a DASH manifest: H.264 first (hardware decoding
    /// almost everywhere), then VP9, then AV1; no HDR, no DRM; lowest bitrate
    /// first.
    pub fn video_for_manifest(&self) -> Vec<&Stream> {
        let playable = |codec: &str| {
            let mut streams: Vec<&Stream> = self
                .video
                .iter()
                .filter(|s| s.dash_ready())
                .filter(|s| !s.hdr)
                .filter(|s| s.codec.starts_with(codec))
                .collect();
            streams.sort_by_key(|s| s.bitrate);
            streams
        };
        for codec in ["avc1", "vp09", "av01"] {
            let streams = playable(codec);
            if !streams.is_empty() {
                return streams;
            }
        }
        Vec::new()
    }

    /// The picture heights a player can be given directly, highest first:
    /// what a quality menu lists.
    pub fn heights(&self) -> Vec<u32> {
        let mut heights: Vec<u32> = self
            .video
            .iter()
            .filter(|s| s.direct())
            .filter_map(|s| s.height)
            .collect();
        heights.sort_unstable_by(|a, b| b.cmp(a));
        heights.dedup();
        heights
    }

    /// The video-only stream to play at `max_height` at most (the lowest one
    /// when all are higher): H.264 up to 1080p (decoded by hardware almost
    /// everywhere), then VP9, then AV1; within a codec the higher frame rate,
    /// then the higher bitrate. Never HDR.
    pub fn video_at(&self, max_height: u32) -> Option<&Stream> {
        let heights = self.heights();
        let height = heights
            .iter()
            .copied()
            .find(|h| *h <= max_height)
            .or(heights.last().copied())?;
        let rank = |s: &Stream| {
            let codec = if s.codec.starts_with("avc1") && height <= 1080 {
                3
            } else if s.codec.starts_with("vp09") || s.codec.starts_with("vp9") {
                2
            } else if s.codec.starts_with("av01") {
                1
            } else {
                0
            };
            (codec, s.fps.unwrap_or(30).min(60), s.bitrate)
        };
        self.video
            .iter()
            .filter(|s| s.direct() && s.height == Some(height))
            .max_by_key(|s| rank(s))
    }

    /// The best original-language audio stream (Opus preferred, else AAC).
    pub fn best_audio(&self) -> Option<&Stream> {
        self.audio
            .iter()
            .filter(|s| s.dash_ready() && s.audio_default)
            .max_by_key(|s| (s.codec.starts_with("opus"), s.bitrate))
    }

    /// The best AAC audio stream. MP4 is the most predictable to seek in when
    /// a player is handed a bare URL instead of a manifest.
    pub fn best_mp4_audio(&self) -> Option<&Stream> {
        self.audio
            .iter()
            .filter(|s| s.dash_ready() && s.audio_default && s.codec.starts_with("mp4a"))
            .max_by_key(|s| s.bitrate)
    }

    /// A one-line summary for logs and `probe`.
    pub fn summary(&self) -> String {
        format!(
            "{} | {} | {} audio / {} video | {:.1}s{} | expires in {}m",
            self.title,
            self.profile.label(),
            self.audio.len(),
            self.video.len(),
            self.duration.unwrap_or(0.0),
            if self.live { " | live" } else { "" },
            self.expires_in / 60
        )
    }
}

/// One media stream from `adaptiveFormats`.
#[derive(Debug, Clone)]
pub struct Stream {
    pub itag: u32,
    /// The full `mimeType`, e.g. `audio/mp4; codecs="mp4a.40.2"`.
    pub mime: String,
    /// Just the codec, e.g. `mp4a.40.2`.
    pub codec: String,
    pub bitrate: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<u32>,
    pub url: Url,
    /// Inclusive byte range of the initialization segment.
    pub init_range: Option<(u64, u64)>,
    /// Inclusive byte range of the segment index (`sidx`).
    pub index_range: Option<(u64, u64)>,
    pub content_length: Option<u64>,
    /// The audio track's name, when YouTube sends dubbed tracks.
    pub audio_track: Option<String>,
    /// Whether this is the original/default audio track.
    pub audio_default: bool,
    pub hdr: bool,
    /// The response had only a `signatureCipher`; we cannot play it without
    /// solving YouTube's JavaScript challenge, so it is never handed out.
    pub ciphered: bool,
}

impl Stream {
    pub fn is_audio(&self) -> bool {
        self.mime.starts_with("audio/")
    }

    pub fn is_video(&self) -> bool {
        self.mime.starts_with("video/")
    }

    /// Whether this stream has the URL and byte ranges DASH needs.
    pub fn dash_ready(&self) -> bool {
        !self.ciphered
            && self.init_range.is_some()
            && self.index_range.is_some()
            && self.url.scheme().starts_with("http")
    }

    /// Whether a player can be handed this stream's link as it is.
    pub fn direct(&self) -> bool {
        !self.ciphered && !self.hdr && self.url.scheme().starts_with("http")
    }

    pub fn mime_type(&self) -> &str {
        self.mime.split(';').next().unwrap_or(&self.mime).trim()
    }

    /// A short human description, e.g. `140 audio/mp4 mp4a.40.2 131 kbps`.
    pub fn short(&self) -> String {
        let size = match (self.width, self.height) {
            (Some(w), Some(h)) => format!(" {w}x{h}"),
            _ => String::new(),
        };
        format!(
            "{} {}{} {} {} kbps{}",
            self.itag,
            self.mime_type(),
            size,
            self.codec,
            self.bitrate / 1000,
            if self.ciphered { " (ciphered)" } else { "" }
        )
    }
}

impl fmt::Display for ProfileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One client's answer during a lookup.
#[derive(Debug, Clone)]
pub struct Attempt {
    pub profile: ProfileId,
    pub result: String,
    pub elapsed: Duration,
    pub status: Option<u16>,
    pub ok: bool,
}

impl Attempt {
    pub fn ok(profile: ProfileId, result: impl Into<String>, elapsed: Duration) -> Self {
        Self {
            profile,
            result: result.into(),
            elapsed,
            status: Some(200),
            ok: true,
        }
    }

    pub fn error(
        profile: ProfileId,
        status: Option<u16>,
        result: impl Into<String>,
        elapsed: Duration,
    ) -> Self {
        Self {
            profile,
            result: result.into(),
            elapsed,
            status,
            ok: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn query(url: &Url) -> HashMap<String, String> {
        url.query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect()
    }

    #[test]
    fn watch_urls_carry_what_the_browser_sends() {
        let tracking = Tracking {
            playback_url: Url::parse(
                "https://s.youtube.com/api/stats/playback?docid=abc&len=214&ver=1&cpn=old",
            )
            .unwrap(),
            watchtime_url: Url::parse(
                "https://s.youtube.com/api/stats/watchtime?docid=abc&len=214",
            )
            .unwrap(),
        };
        let (playback, watchtime) = tracking.watch_urls();
        let playback = query(&playback);
        assert_eq!(playback["ver"], "2");
        assert_eq!(playback["el"], "detailpage");
        assert_eq!(playback["cmt"], "213.0");
        assert_eq!(playback["cpn"].len(), 16);
        assert_eq!(playback["docid"], "abc");
        assert!(!playback.contains_key("st"));
        let watchtime = query(&watchtime);
        assert_eq!(watchtime["st"], "0");
        assert_eq!(watchtime["et"], "213.0");
        assert_eq!(watchtime["cmt"], "213.0");
    }
}
