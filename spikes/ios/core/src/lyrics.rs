//! Synced lyrics from LRCLIB (<https://lrclib.net>), cached on disk.
//!
//! A port of the desktop widget's `lyrics.py` (lookup, `pick` scoring, `parse_lrc`, the cache rules),
//! plus [`normalize`] for tracks that come from YouTube, whose titles and channel names are noisy.
//! Only the track's artist, title, album and duration are sent, with a generic User-Agent.
//!
//! Found lyrics are cached for good, misses for a day, errors not at all. The result is JSON:
//! `{"status":"synced","lines":[[sec,"text"],...],"plain":"...","match":{...}}`, `plain`,
//! `instrumental`, `{"status":"none"}` or `{"status":"error","message":"..."}`.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde::{Deserialize, Serialize};

const API: &str = "https://lrclib.net/api";
const UA: &str = "kinora/0.1 (+https://github.com/y-essine/kinora)";
const MISS_TTL: u64 = 24 * 3600;
const TIMEOUT: Duration = Duration::from_secs(8);

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a fixed pattern")
}

/// What the app asks for.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    /// Seconds; 0 or less when unknown.
    pub duration: f64,
}

/// Which LRCLIB record the lyrics are from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Match {
    pub track_name: Option<String>,
    pub artist_name: Option<String>,
    pub album_name: Option<String>,
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Lyrics {
    Synced {
        lines: Vec<(f64, String)>,
        plain: String,
        #[serde(rename = "match")]
        matched: Match,
    },
    Plain {
        plain: String,
        #[serde(rename = "match")]
        matched: Match,
    },
    Instrumental {
        #[serde(rename = "match")]
        matched: Match,
    },
    None,
    Error {
        message: String,
    },
}

/// What is written to disk and handed to the app: the result, when it was fetched, whether it came
/// from the cache.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Answer {
    #[serde(flatten)]
    pub lyrics: Lyrics,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached: Option<bool>,
}

/// One LRCLIB record (`/get` answers with one, `/search` with a list).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Record {
    track_name: Option<String>,
    artist_name: Option<String>,
    album_name: Option<String>,
    duration: Option<f64>,
    instrumental: bool,
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Names

/// Case-folded, single-spaced, for comparing names.
fn norm(s: &str) -> String {
    s.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Song (feat. X) - 2011 Remaster" -> "Song".
pub fn clean_title(t: &str) -> String {
    static BRACKETED: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)\s*[(\[][^)\]]*(feat\.?|ft\.?|with |remaster|version|edit|live|mono|stereo|mix)[^)\]]*[)\]]")
    });
    static DASHED: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?is)\s+-\s+.*(remaster|version|edit|live|mono|stereo|mix|feat).*$"));
    let t = BRACKETED.replace_all(t, "");
    let t2 = DASHED.replace(&t, "");
    let t2 = t2.trim();
    if t2.is_empty() { t.to_string() } else { t2.to_string() }
}

/// "A, B" / "A & B" / "A feat. B" / "A x B" -> "A".
pub fn first_artist(a: &str) -> String {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| re(r"(?i),\s*|\s+&\s+|\s+feat\.?\s+|\s+ft\.?\s+|\s+x\s+"));
    SPLIT.splitn(a, 2).next().unwrap_or("").trim().to_string()
}

/// Words that make a bracket pure noise when nothing else is in it.
const NOISE_WORDS: &[&str] = &[
    "official", "video", "videoclip", "audio", "music", "lyrics", "lyric", "lyrical", "visualizer", "visualiser",
    "hd", "hq", "4k", "8k", "1080p", "720p", "explicit", "clean", "uncensored", "mv", "m", "v", "oficial",
    "officiel", "clip", "letra", "paroles", "subtitulado", "subtitulos", "sub", "subs", "español", "espanol",
    "eng", "english", "with", "full", "song", "new", "out", "now", "premiere", "animated", "art", "promo",
    "teaser", "stream", "free", "download", "only", "and",
];

fn is_noise_bracket(content: &str) -> bool {
    static PROD: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)^\s*(prod\b|produced\b|beat by\b)"));
    if PROD.is_match(content) {
        return true;
    }
    let lower = content.to_lowercase();
    let mut words = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).peekable();
    words.peek().is_some() && words.all(|w| NOISE_WORDS.contains(&w))
}

/// Remix/edit/feat info, which the first, exact try keeps.
fn has_mix_info(s: &str) -> bool {
    static MIX: LazyLock<Regex> =
        LazyLock::new(|| re(r"(?i)\b(remix|mix|edit|feat|ft|featuring|vip|bootleg|flip|rework|version|remaster(ed)?)\b"));
    MIX.is_match(s)
}

/// A title with its bracketed noise, "| Official Audio" tails and trailing "Official Video" removed.
fn strip_noise(title: &str) -> String {
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| re(r"[(\[【（「『]([^)\]】）」』]*)[)\]】）」』]"));
    // Needs a separator before it ("Title - Audio", "Title | HD").
    static TAIL_SEP: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)\s*[-–—|:/]\s*(?:official\s+)?(?:(?:music|lyric|hd|full)\s+)?(?:video(?:\s+clip)?|audio(?:\s+only)?|lyrics?(?:\s+video)?|visuali[sz]er|mv|hd|hq|4k)\s*$")
    });
    // Specific enough to go without one ("Title Official Video", "Title Lyrics").
    static TAIL: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)\s+(?:official\s+(?:music\s+|lyric\s+|hd\s+)?(?:video|audio|visuali[sz]er|lyrics?)|lyrics?(?:\s+video)?|lyric\s+video|visuali[sz]er|4k|hd)\s*$")
    });
    static PROD_TAIL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s+(?:-\s*)?prod\.?(?:\s+by)?\s+.*$"));

    // "Title | Remix": the first part is the title; a later one stays only if it carries remix info.
    let mut parts = title.split(" | ").map(str::trim).filter(|p| !p.is_empty());
    let first = parts.next().unwrap_or("");
    let mut out = strip_noise_part(first, &BRACKET, &TAIL_SEP, &TAIL, &PROD_TAIL);
    for part in parts {
        let part = strip_noise_part(part, &BRACKET, &TAIL_SEP, &TAIL, &PROD_TAIL);
        if has_mix_info(&part) && !part.is_empty() {
            out = if part.starts_with('(') { format!("{out} {part}") } else { format!("{out} ({part})") };
        }
    }
    out
}

fn strip_noise_part(s: &str, bracket: &Regex, tail_sep: &Regex, tail: &Regex, prod_tail: &Regex) -> String {
    let mut s = bracket
        .replace_all(s, |c: &regex::Captures| {
            if is_noise_bracket(&c[1]) { String::new() } else { c[0].to_string() }
        })
        .into_owned();
    loop {
        let before = s.len();
        for r in [prod_tail, tail_sep, tail] {
            let cut = r.find(&s).map(|m| m.start()).filter(|&at| !s[..at].trim().is_empty());
            if let Some(at) = cut {
                s.truncate(at);
            }
        }
        if s.len() == before {
            break;
        }
    }
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.trim_matches(|c: char| c.is_whitespace() || "-–—|:/".contains(c)).to_string()
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    for (open, close) in [('"', '"'), ('“', '”'), ('‘', '’'), ('\'', '\''), ('«', '»')] {
        if let Some(inner) = s.strip_prefix(open).and_then(|r| r.strip_suffix(close)) {
            if !inner.is_empty() && !inner.contains(open) {
                return inner.trim().to_string();
            }
        }
    }
    s.to_string()
}

fn looks_like_channel(artist: &str) -> bool {
    static CHANNEL: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)(\bvevo$|\s-\stopic$|\b(official|records|recordings|music|entertainment|tv|channel|network|label|lyrics|audio|videos?|productions?|studios?|media)\b|(vevo|music|official|records)$)")
    });
    CHANNEL.is_match(artist.trim())
}

/// "DaftPunkVEVO" -> "Daft Punk"; "Taylor Swift - Topic" -> "Taylor Swift".
fn clean_artist(artist: &str) -> String {
    static TOPIC: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s*-\s*topic\s*$"));
    static VEVO: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\s*vevo\s*$"));
    static CAMEL: LazyLock<Regex> = LazyLock::new(|| re(r"(\p{Ll})(\p{Lu})"));
    let a = artist.split(" • ").next().unwrap_or("").trim();
    let a = TOPIC.replace(a, "");
    if VEVO.is_match(&a) {
        let a = VEVO.replace(&a, "");
        return if a.contains(' ') { a.trim().to_string() } else { CAMEL.replace_all(a.trim(), "$1 $2").into_owned() };
    }
    a.trim().to_string()
}

/// A part after the dash that is a version of the song, not a title: "Radio Edit", "2011 Remaster".
fn is_version_suffix(s: &str, with_remix: bool) -> bool {
    static STRICT: LazyLock<Regex> = LazyLock::new(|| {
        re(r"(?i)^(\d{4}\s+)?(remaster(ed)?(\s+\d{4})?|live\b.*|radio edit|single version|album version|mono|stereo|extended\b.*|acoustic)$")
    });
    static MIXED: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(^|\s)(remix|mix|edit|version|vip|bootleg)$"));
    STRICT.is_match(s.trim()) || (with_remix && MIXED.is_match(s.trim()))
}

/// Tracks from YouTube name things badly: "Artist - Title (Official Video)" by "ArtistVEVO",
/// "Title [Lyrics]", "XYZ - Topic". Returns the `(artist, title)` to look up. Remix/edit/feat info
/// stays (the first, exact try wants it); [`lookup`]'s looser tries drop it with [`clean_title`].
pub fn normalize(title: &str, artist: &str) -> (String, String) {
    let channel = looks_like_channel(artist);
    let mut artist = clean_artist(artist);
    let stripped = strip_noise(title.trim());
    let mut title = unquote(if stripped.is_empty() { title.trim() } else { &stripped });

    let dash = [" - ", " – ", " — "].iter().filter_map(|d| title.find(d).map(|at| (at, d.len()))).min();
    if let Some((at, len)) = dash {
        let left = title[..at].trim().to_string();
        let right = title[at + len..].trim().to_string();
        let (l, r, a) = (norm(&left), norm(&right), norm(&artist));
        if !left.is_empty() && !right.is_empty() {
            if a.is_empty() || l == a || l.contains(&a) || a.contains(&l) {
                // "Artist - Title", on the artist's own channel or under its name.
                artist = left;
                title = unquote(&right);
            } else if channel && !is_version_suffix(&right, false) {
                artist = left;
                title = unquote(&right);
            } else if !channel && r.contains(&a) && !is_version_suffix(&right, true) && !has_mix_info(&right) {
                // "Title - Artist".
                title = left;
            }
        }
    }
    (artist.trim().to_string(), title.trim().to_string())
}

// ---------------------------------------------------------------------------------------------
// LRC

/// LRC -> `[(seconds, line)]`, sorted; several stamps per line, `[offset:]` and inline
/// `<mm:ss.xx>` word stamps are handled. Lines without a stamp (credits, headers) are dropped;
/// stamped empty lines stay (they mark the gaps).
pub fn parse_lrc(text: &str) -> Vec<(f64, String)> {
    static TAG: LazyLock<Regex> = LazyLock::new(|| re(r"^\[(\d{1,3}):(\d{1,2})(?:[.:](\d{1,3}))?\]"));
    static OFFSET: LazyLock<Regex> = LazyLock::new(|| re(r"(?im)^\s*\[offset:\s*([+-]?\d+)\s*\]"));
    static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"<\d{1,3}:\d{1,2}(?:[.:]\d{1,3})?>"));

    let offset = OFFSET
        .captures(text)
        .and_then(|c| c[1].parse::<f64>().ok())
        .map_or(0.0, |ms| ms / 1000.0);
    let mut out = Vec::new();
    for raw in text.lines() {
        let (mut stamps, mut pos) = (Vec::new(), 0);
        while let Some(c) = TAG.captures(&raw[pos..]) {
            let frac = c.get(3).map_or("0", |m| m.as_str());
            let secs = c[1].parse::<f64>().unwrap_or(0.0) * 60.0
                + c[2].parse::<f64>().unwrap_or(0.0)
                + frac.parse::<f64>().unwrap_or(0.0) / 10f64.powi(frac.len() as i32);
            stamps.push(secs);
            pos += c.get(0).map_or(0, |m| m.end());
            // "[00:01.00] [00:02.00] text": one space between stamps is skipped.
            while raw[pos..].starts_with(' ') && TAG.is_match(&raw[pos + 1..]) {
                pos += 1;
            }
        }
        if stamps.is_empty() {
            continue;
        }
        let words = WORD.replace_all(&raw[pos..], "").trim().to_string();
        for s in stamps {
            out.push((((s - offset).max(0.0) * 1000.0).round() / 1000.0, words.clone()));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn match_of(r: &Record) -> Match {
    Match {
        track_name: r.track_name.clone(),
        artist_name: r.artist_name.clone(),
        album_name: r.album_name.clone(),
        duration: r.duration,
    }
}

fn to_result(r: &Record) -> Option<Lyrics> {
    let matched = match_of(r);
    if r.instrumental {
        return Some(Lyrics::Instrumental { matched });
    }
    let lines = parse_lrc(r.synced_lyrics.as_deref().unwrap_or(""));
    let mut plain = r.plain_lyrics.as_deref().unwrap_or("").trim().to_string();
    if !lines.is_empty() && lines.iter().any(|(_, t)| !t.is_empty()) {
        if plain.is_empty() {
            plain = lines.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
        }
        return Some(Lyrics::Synced { lines, plain, matched });
    }
    (!plain.is_empty()).then_some(Lyrics::Plain { plain, matched })
}

/// The best search hit: right duration, then synced, then the closest name match.
fn pick<'a>(results: &'a [Record], title: &str, artist: &str, duration: f64) -> Option<&'a Record> {
    let want_t = norm(&clean_title(title));
    let want_a = norm(&first_artist(artist));
    let mut best: Option<(&Record, (bool, u8, u8, u8, f64))> = None;
    for r in results {
        let synced = r.synced_lyrics.as_deref().is_some_and(|s| !s.is_empty());
        let plain = r.plain_lyrics.as_deref().is_some_and(|s| !s.is_empty());
        if !(synced || plain || r.instrumental) {
            continue;
        }
        let dd = if duration > 0.0 { (r.duration.unwrap_or(0.0) - duration).abs() } else { 0.0 };
        if duration > 0.0 && dd > 10.0 {
            continue;
        }
        let rt = norm(&clean_title(r.track_name.as_deref().unwrap_or("")));
        let ra = norm(r.artist_name.as_deref().unwrap_or(""));
        let score = (
            dd > 3.0, // a different cut of the song would be out of sync
            if synced { 0 } else if r.instrumental { 1 } else { 2 },
            u8::from(rt != want_t),
            u8::from(want_a.is_empty() || !ra.contains(&want_a)),
            dd,
        );
        let better = best.as_ref().is_none_or(|(_, b)| {
            (score.0, score.1, score.2, score.3).cmp(&(b.0, b.1, b.2, b.3)).then(score.4.total_cmp(&b.4)).is_lt()
        });
        if better {
            best = Some((r, score));
        }
    }
    best.map(|(r, _)| r)
}

// ---------------------------------------------------------------------------------------------
// LRCLIB

struct Api {
    client: reqwest::Client,
    base: String,
}

impl Api {
    fn new(base: &str) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .user_agent(UA)
            .timeout(TIMEOUT)
            .build()
            .map_err(|e| format!("Couldn't set up the connection ({e})"))?;
        Ok(Self { client, base: base.trim_end_matches('/').to_string() })
    }

    /// `None` for 400/404 (LRCLIB refused the query, or has nothing).
    async fn json<T: serde::de::DeserializeOwned>(&self, path: &str, params: &[(&str, String)]) -> Result<Option<T>, String> {
        let response = self
            .client
            .get(format!("{}{path}", self.base))
            .query(params)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| format!("Couldn't reach LRCLIB ({})", short(&e)))?;
        let status = response.status();
        if status == 400 || status == 404 {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(format!("LRCLIB answered {}", status.as_u16()));
        }
        let body = response.bytes().await.map_err(|e| format!("Couldn't reach LRCLIB ({})", short(&e)))?;
        serde_json::from_slice(&body).map(Some).map_err(|_| "LRCLIB sent something unreadable".to_string())
    }

    async fn search(&self, params: &[(&str, String)]) -> Result<Vec<Record>, String> {
        Ok(self.json::<Vec<Record>>("/search", params).await?.unwrap_or_default())
    }
}

fn short(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "timed out".into()
    } else if e.is_connect() {
        "no connection".into()
    } else {
        "network error".into()
    }
}

/// The widget's lookup: `/get` with the duration, then `/search`, loosening the query each time.
async fn lookup(api: &Api, q: &Query) -> Result<Lyrics, String> {
    let (artist, title) = normalize(&q.title, &q.artist);
    let album = q.album.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let duration = q.duration;

    let mut got: Option<Record> = None;
    if duration > 0.0 && !artist.is_empty() {
        let mut params = vec![
            ("artist_name", artist.clone()),
            ("track_name", title.clone()),
            ("duration", format!("{}", duration.round() as i64)),
        ];
        if let Some(album) = album {
            params.push(("album_name", album.to_string()));
        }
        got = api.json("/get", &params).await?;
        if got.is_none() && album.is_some() {
            params.pop();
            got = api.json("/get", &params).await?;
        }
    }
    let exact = got.as_ref().and_then(to_result);
    if let Some(found @ (Lyrics::Synced { .. } | Lyrics::Instrumental { .. })) = &exact {
        return Ok(found.clone());
    }

    // Search, loosening the query each time, and prefer a synced version.
    let (ct, fa) = (clean_title(&title), first_artist(&artist));
    let mut tries: Vec<Vec<(&str, String)>> = Vec::new();
    if !artist.is_empty() {
        tries.push(vec![("track_name", title.clone()), ("artist_name", artist.clone())]);
        if (ct.as_str(), fa.as_str()) != (title.as_str(), artist.as_str()) {
            tries.push(vec![("track_name", ct.clone()), ("artist_name", fa.clone())]);
        }
    }
    tries.push(vec![("q", format!("{fa} {ct}").trim().to_string())]);
    for params in tries {
        let results = api.search(&params).await?;
        if let Some(hit) = pick(&results, &title, &artist, duration) {
            if let Some(res) = to_result(hit) {
                if !matches!(res, Lyrics::Plain { .. }) || exact.is_none() {
                    return Ok(res);
                }
            }
            break;
        }
    }
    Ok(exact.unwrap_or(Lyrics::None))
}

// ---------------------------------------------------------------------------------------------
// Cache

fn cache_path(dir: &Path, q: &Query) -> PathBuf {
    let key = format!("{}\n{}\n{}", norm(&q.artist), norm(&q.title), q.duration.round() as i64);
    // FNV-1a: stable across builds, unlike the std hasher.
    let digest = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
    let mut slug = String::new();
    for c in norm(&format!("{} {}", q.artist, q.title)).chars() {
        match c {
            'a'..='z' | '0'..='9' => slug.push(c),
            _ if !slug.ends_with('-') => slug.push('-'),
            _ => {}
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(48).collect();
    let name = if slug.is_empty() { format!("{digest:016x}.json") } else { format!("{slug}-{digest:016x}.json") };
    dir.join(name)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn read_cache(path: &Path) -> Option<Answer> {
    let cached: Answer = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let fresh = !matches!(cached.lyrics, Lyrics::None) || now().saturating_sub(cached.fetched.unwrap_or(0)) < MISS_TTL;
    fresh.then_some(Answer { cached: Some(true), ..cached })
}

fn write_cache(path: &Path, answer: &Answer) {
    let Some(dir) = path.parent() else { return };
    let _ = std::fs::create_dir_all(dir);
    let tmp = path.with_extension("json.tmp");
    if serde_json::to_vec(answer).ok().is_some_and(|bytes| std::fs::write(&tmp, bytes).is_ok()) {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("kq-lyrics")
            .enable_all()
            .build()
            .expect("the lyrics runtime starts")
    })
}

/// Lyrics for a track, from the cache in `dir` or LRCLIB. Blocks (call it off the main thread).
pub fn find(dir: &Path, q: &Query) -> Answer {
    find_at(dir, API, q)
}

fn find_at(dir: &Path, base: &str, q: &Query) -> Answer {
    let plain = |lyrics| Answer { lyrics, fetched: None, cached: None };
    if q.title.trim().is_empty() {
        return plain(Lyrics::None);
    }
    let path = cache_path(dir, q);
    if let Some(hit) = read_cache(&path) {
        return hit;
    }
    let outcome = match Api::new(base) {
        Ok(api) => runtime().block_on(lookup(&api, q)),
        Err(e) => Err(e),
    };
    match outcome {
        Ok(lyrics) => {
            let answer = Answer { lyrics, fetched: Some(now()), cached: None };
            write_cache(&path, &answer);
            answer
        }
        Err(message) => plain(Lyrics::Error { message }),
    }
}

/// The app's request (JSON `{title, artist, album?, duration}`) to the answer's JSON.
pub fn find_json(dir: &Path, request: &str) -> String {
    let answer = match serde_json::from_str::<Query>(request) {
        Ok(q) => find(dir, &q),
        Err(e) => Answer { lyrics: Lyrics::Error { message: format!("bad request: {e}") }, fetched: None, cached: None },
    };
    serde_json::to_string(&answer).unwrap_or_else(|_| r#"{"status":"error","message":"unreadable"}"#.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn rec(title: &str, artist: &str, duration: f64, synced: bool, plain: bool) -> Record {
        Record {
            track_name: Some(title.into()),
            artist_name: Some(artist.into()),
            album_name: None,
            duration: Some(duration),
            instrumental: false,
            synced_lyrics: synced.then(|| "[00:01.00] la".to_string()),
            plain_lyrics: plain.then(|| "la".to_string()),
        }
    }

    // --- LRC ---

    #[test]
    fn lrc_stamps_and_fractions() {
        let lrc = "[ar: Someone]\n[00:12.34] first\n[01:02.5] second\n[00:03] third\n[00:04:50] fourth\n[00:05.123] fifth";
        assert_eq!(
            parse_lrc(lrc),
            vec![
                (3.0, "third".into()),
                (4.5, "fourth".into()),
                (5.123, "fifth".into()),
                (12.34, "first".into()),
                (62.5, "second".into()),
            ]
        );
    }

    #[test]
    fn lrc_several_stamps_per_line() {
        let lrc = "[00:10.00][00:50.00] chorus\n[00:20.00] [00:40.00] verse\n[00:30.00]  [00:31.00] two spaces";
        let lines = parse_lrc(lrc);
        let at = |t: f64| lines.iter().find(|l| l.0 == t).map(|l| l.1.as_str());
        assert_eq!(at(10.0), Some("chorus"));
        assert_eq!(at(50.0), Some("chorus"));
        assert_eq!(at(20.0), Some("verse"));
        assert_eq!(at(40.0), Some("verse"));
        // The widget only skips a single space between stamps; a second one ends them.
        assert_eq!(at(30.0), Some("[00:31.00] two spaces"));
        assert!(lines.windows(2).all(|w| w[0].0 <= w[1].0), "sorted");
    }

    #[test]
    fn lrc_offset_shifts_and_clamps() {
        // A positive offset makes the lyrics appear earlier.
        let lines = parse_lrc("[offset: +500]\n[00:01.00] a\n[00:10.00] b");
        assert_eq!(lines, vec![(0.5, "a".into()), (9.5, "b".into())]);
        let lines = parse_lrc("[offset:-250]\n[00:01.00] a");
        assert_eq!(lines, vec![(1.25, "a".into())]);
        assert_eq!(parse_lrc("[offset:5000]\n[00:01.00] a"), vec![(0.0, "a".into())]);
    }

    #[test]
    fn lrc_word_stamps_are_removed() {
        let lines = parse_lrc("[00:01.00] <00:01.00>Hel<00:01.40>lo <00:02.00>world\n[00:05.00]<00:05.00>Bye");
        assert_eq!(lines, vec![(1.0, "Hello world".into()), (5.0, "Bye".into())]);
    }

    #[test]
    fn lrc_empty_lines_stay_and_bare_text_goes() {
        let lines = parse_lrc("Title line without a stamp\n[00:01.00] a\n[00:05.00]\n[00:06.00]   \n\n[00:09.00] b\r\n");
        assert_eq!(
            lines,
            vec![(1.0, "a".into()), (5.0, "".into()), (6.0, "".into()), (9.0, "b".into())]
        );
        assert!(parse_lrc("").is_empty());
        assert!(parse_lrc("just\nwords").is_empty());
    }

    #[test]
    fn lrc_unicode_text_is_kept() {
        let lines = parse_lrc("[00:01.00] café – ça va ?\n[00:02.00] 日本語");
        assert_eq!(lines[0].1, "café – ça va ?");
        assert_eq!(lines[1].1, "日本語");
    }

    // --- names ---

    #[test]
    fn clean_title_and_first_artist() {
        assert_eq!(clean_title("Song (feat. X)"), "Song");
        assert_eq!(clean_title("Song - 2011 Remaster"), "Song");
        assert_eq!(clean_title("Song [Live at Wembley]"), "Song");
        assert_eq!(clean_title("Song (Radio Edit)"), "Song");
        assert_eq!(clean_title("Plain Song"), "Plain Song");
        assert_eq!(clean_title("Song - Live"), "Song");
        assert_eq!(first_artist("A, B"), "A");
        assert_eq!(first_artist("A & B"), "A");
        assert_eq!(first_artist("A feat. B"), "A");
        assert_eq!(first_artist("A ft B"), "A");
        assert_eq!(first_artist("A x B"), "A");
        assert_eq!(first_artist("Simon & Garfunkel Trio"), "Simon");
        assert_eq!(first_artist("Max"), "Max");
    }

    // --- pick ---

    #[test]
    fn pick_prefers_the_right_cut_then_synced_then_names() {
        let rs = vec![
            rec("Song", "Band", 230.0, true, true),   // a different cut: 20 s off
            rec("Song", "Band", 205.0, false, true),  // right length, plain only
            rec("Song", "Band", 202.0, true, true),   // right length, synced
            rec("Other", "Band", 200.0, true, true),  // synced, wrong title
        ];
        let hit = pick(&rs, "Song", "Band", 200.0).expect("a hit");
        assert_eq!(hit.duration, Some(202.0));
        assert_eq!(hit.track_name.as_deref(), Some("Song"));
    }

    #[test]
    fn pick_cuts_over_three_seconds_lose_to_exact_cuts() {
        let rs = vec![rec("Song", "Band", 207.0, true, true), rec("Song", "Band", 200.5, false, true)];
        // 7 s off (synced) loses to 0.5 s off (plain): the lines would drift.
        assert_eq!(pick(&rs, "Song", "Band", 200.0).unwrap().duration, Some(200.5));
    }

    #[test]
    fn pick_drops_what_is_too_far_or_empty() {
        let rs = vec![rec("Song", "Band", 215.0, true, true), rec("Song", "Band", 200.0, false, false)];
        assert!(pick(&rs, "Song", "Band", 200.0).is_none());
        // Unknown duration: no cut is rejected.
        assert!(pick(&rs[..1], "Song", "Band", 0.0).is_some());
        assert!(pick(&[], "Song", "Band", 200.0).is_none());
    }

    #[test]
    fn pick_matches_names_loosely_and_ranks_artists() {
        let rs = vec![
            rec("Song (Remastered 2011)", "Somebody Else", 200.0, true, true),
            rec("Song - 2011 Remaster", "The Band & Friends", 200.0, true, true),
        ];
        let hit = pick(&rs, "Song (feat. Z)", "The Band, Z", 200.0).unwrap();
        assert_eq!(hit.artist_name.as_deref(), Some("The Band & Friends"));
    }

    #[test]
    fn pick_takes_instrumentals_after_synced() {
        let mut inst = rec("Song", "Band", 200.0, false, false);
        inst.instrumental = true;
        let plain = rec("Song", "Band", 200.0, false, true);
        let synced = rec("Song", "Band", 200.0, true, false);
        assert!(pick(&[plain.clone(), inst.clone()], "Song", "Band", 200.0).unwrap().instrumental);
        assert!(pick(&[plain, inst, synced], "Song", "Band", 200.0).unwrap().synced_lyrics.is_some());
    }

    #[test]
    fn results_from_records() {
        let r = rec("Song", "Band", 200.0, true, false);
        match to_result(&r) {
            Some(Lyrics::Synced { lines, plain, matched }) => {
                assert_eq!(lines, vec![(1.0, "la".to_string())]);
                assert_eq!(plain, "la", "plain falls back to the synced text");
                assert_eq!(matched.track_name.as_deref(), Some("Song"));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(to_result(&rec("S", "B", 1.0, false, true)), Some(Lyrics::Plain { .. })));
        assert!(to_result(&rec("S", "B", 1.0, false, false)).is_none());
        let stamps_only = Record { synced_lyrics: Some("[00:01.00]\n[00:02.00]".into()), ..Record::default() };
        assert!(to_result(&stamps_only).is_none(), "stamps with no words are not lyrics");
    }

    #[test]
    fn answer_json_has_the_widgets_shape() {
        let a = Answer {
            lyrics: Lyrics::Synced {
                lines: vec![(1.5, "hi".into())],
                plain: "hi".into(),
                matched: Match { track_name: Some("T".into()), ..Match::default() },
            },
            fetched: None,
            cached: None,
        };
        let v: serde_json::Value = serde_json::to_value(&a).unwrap();
        assert_eq!(v["status"], "synced");
        assert_eq!(v["lines"][0][0], 1.5);
        assert_eq!(v["lines"][0][1], "hi");
        assert_eq!(v["plain"], "hi");
        assert_eq!(v["match"]["trackName"], "T");
        assert!(v.get("fetched").is_none() && v.get("cached").is_none());
        assert_eq!(serde_json::to_string(&Answer { lyrics: Lyrics::None, fetched: None, cached: None }).unwrap(), r#"{"status":"none"}"#);
        let e = serde_json::to_value(Answer { lyrics: Lyrics::Error { message: "x".into() }, fetched: None, cached: None }).unwrap();
        assert_eq!(e, serde_json::json!({"status": "error", "message": "x"}));
    }

    // --- normalize ---

    #[test]
    fn normalize_youtube_titles() {
        // (title, artist) -> (artist, title)
        let cases: &[((&str, &str), (&str, &str))] = &[
            (("Daft Punk - Get Lucky (Official Video)", "DaftPunkVEVO"), ("Daft Punk", "Get Lucky")),
            (("Blinding Lights", "The Weeknd - Topic"), ("The Weeknd", "Blinding Lights")),
            (("Shape of You [Lyrics]", "Ed Sheeran"), ("Ed Sheeran", "Shape of You")),
            (("Pursuit | Official Audio", "Gesaffelstein - Topic"), ("Gesaffelstein", "Pursuit")),
            (("Sandstorm | Darude Remix", "Some Channel"), ("Some Channel", "Sandstorm (Darude Remix)")),
            (("Drake - Hotline Bling (Official Video)", "Drake"), ("Drake", "Hotline Bling")),
            (("Skrillex & Rick Ross - Purple Lamborghini [Official Audio]", "Skrillex"), ("Skrillex & Rick Ross", "Purple Lamborghini")),
            (("Billie Eilish - bad guy (Official Music Video)", "BillieEilishVEVO"), ("Billie Eilish", "bad guy")),
            (("The Weeknd - Starboy ft. Daft Punk (Official Video)", "TheWeekndVEVO"), ("The Weeknd", "Starboy ft. Daft Punk")),
            (("Avicii - Levels (Skrillex Remix) [HD]", "Some Records"), ("Avicii", "Levels (Skrillex Remix)")),
            (("Song Name (Lyric Video)", "Artist"), ("Artist", "Song Name")),
            (("Artist - Song 4K", "Artist Official"), ("Artist", "Song")),
            (("Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)", "Rick Astley"), ("Rick Astley", "Never Gonna Give You Up (4K Remaster)")),
            (("Bohemian Rhapsody - Remastered 2011", "Queen"), ("Queen", "Bohemian Rhapsody - Remastered 2011")),
            (("(I Can't Get No) Satisfaction", "The Rolling Stones"), ("The Rolling Stones", "(I Can't Get No) Satisfaction")),
            (("Music Box (Official Audio)", "Dreams - Topic"), ("Dreams", "Music Box")),
            (("PARTYNEXTDOOR - Come and See (feat. Drake) (Explicit)", "PARTYNEXTDOOR"), ("PARTYNEXTDOOR", "Come and See (feat. Drake)")),
            (("Kendrick Lamar - HUMBLE.", "Kendrick Lamar"), ("Kendrick Lamar", "HUMBLE.")),
            (("【MV】Lisa - Gurenge", "LiSA Official"), ("Lisa", "Gurenge")),
            (("Calvin Harris - Feel So Close - Radio Edit", "Calvin Harris"), ("Calvin Harris", "Feel So Close - Radio Edit")),
            (("Sandstorm - Darude Remix", "Darude"), ("Darude", "Sandstorm - Darude Remix")),
            (("Hotline Bling - Drake", "Drake"), ("Drake", "Hotline Bling")),
            (("Travis Scott - SICKO MODE ft. Drake (prod. by Tay Keith)", "Travis Scott"), ("Travis Scott", "SICKO MODE ft. Drake")),
            (("Artist - Song", "Artist, Other • Some Album"), ("Artist", "Song")),
            (("Title (Official Visualizer)", "Someone VEVO"), ("Someone", "Title")),
            (("Dua Lipa - Levitating Featuring DaBaby (Official Music Video)", "Dua Lipa"), ("Dua Lipa", "Levitating Featuring DaBaby")),
            (("Artist - \"Quoted Title\" (Official Video)", "ArtistVEVO"), ("Artist", "Quoted Title")),
            (("Eminem - Lose Yourself [HD]", "EminemMusic"), ("Eminem", "Lose Yourself")),
            (("Lose Yourself Official Video", "Eminem"), ("Eminem", "Lose Yourself")),
            (("Just A Title", ""), ("", "Just A Title")),
            (("Song - Audio", "Band"), ("Band", "Song")),
            (("Sleepyhead (Official Music Video)", "Passion Pit"), ("Passion Pit", "Sleepyhead")),
            (("Song [Live at Wembley]", "Band"), ("Band", "Song [Live at Wembley]")),
        ];
        for ((title, artist), (want_artist, want_title)) in cases {
            let got = normalize(title, artist);
            assert_eq!(got, (want_artist.to_string(), want_title.to_string()), "normalize({title:?}, {artist:?})");
        }
    }

    #[test]
    fn normalize_keeps_mix_info_that_the_loose_tries_drop() {
        let (artist, title) = normalize("Avicii - Levels (Skrillex Remix) [Official Video]", "AviciiVEVO");
        assert_eq!((artist.as_str(), title.as_str()), ("Avicii", "Levels (Skrillex Remix)"));
        assert_eq!(clean_title(&title), "Levels");
        let (_, title) = normalize("Song (feat. Guest) (Lyrics)", "Band");
        assert_eq!(title, "Song (feat. Guest)");
        assert_eq!(clean_title(&title), "Song");
    }

    #[test]
    fn normalize_never_empties_the_title() {
        assert_eq!(normalize("(Official Video)", "Band").1, "(Official Video)");
        assert_eq!(normalize("Lyrics", "Band"), ("Band".to_string(), "Lyrics".to_string()));
        assert_eq!(normalize("", ""), (String::new(), String::new()));
    }

    // --- the lookup against a local server ---

    type Handler = dyn Fn(&str) -> (u16, String) + Send + Sync;

    /// A one-thread HTTP server answering from `handler(path_and_query)`; returns its URL and the
    /// requests seen.
    fn serve(handler: Box<Handler>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/api", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = vec![0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                assert!(head.to_lowercase().contains("user-agent: kinora/0.1"), "generic user agent: {head}");
                log.lock().unwrap().push(path.clone());
                let (code, body) = handler(&path);
                let reply = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (url, seen)
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target").join("lyrics-tests").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn q(title: &str, artist: &str, duration: f64) -> Query {
        Query { title: title.into(), artist: artist.into(), album: None, duration }
    }

    const HIT: &str = r#"{"trackName":"Get Lucky","artistName":"Daft Punk","albumName":"RAM","duration":248.0,"instrumental":false,"plainLyrics":"We've come too far","syncedLyrics":"[00:10.00] We've come too far\n[00:14.00] to give up"}"#;

    #[test]
    fn get_then_cache() {
        let dir = scratch("get");
        let (url, seen) = serve(Box::new(|p| if p.starts_with("/api/get?") { (200, HIT.to_string()) } else { (404, "{}".into()) }));
        let query = q("Daft Punk - Get Lucky (Official Video)", "DaftPunkVEVO", 249.0);
        let first = find_at(&dir, &url, &query);
        assert!(matches!(&first.lyrics, Lyrics::Synced { lines, .. } if lines.len() == 2), "{first:?}");
        assert_eq!(first.cached, None);
        let sent = seen.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains("artist_name=Daft+Punk") && sent[0].contains("track_name=Get+Lucky") && sent[0].contains("duration=249"), "{sent:?}");
        let second = find_at(&dir, &url, &query);
        assert_eq!(second.cached, Some(true));
        assert_eq!(second.lyrics, first.lyrics);
        assert_eq!(seen.lock().unwrap().len(), 1, "no second request");
    }

    #[test]
    fn search_loosens_and_prefers_synced() {
        let dir = scratch("search");
        let results = format!(
            "[{},{}]",
            r#"{"trackName":"Song","artistName":"Band","duration":200.0,"instrumental":false,"plainLyrics":"x","syncedLyrics":null}"#,
            r#"{"trackName":"Song","artistName":"Band","duration":201.0,"instrumental":false,"plainLyrics":"x","syncedLyrics":"[00:01.00] x"}"#
        );
        let (url, seen) = serve(Box::new(move |p| {
            if p.starts_with("/api/search?q=") { (200, results.clone()) } else if p.starts_with("/api/search?") { (200, "[]".into()) } else { (404, "{}".into()) }
        }));
        let r = find_at(&dir, &url, &q("Song (feat. Z) [Lyrics]", "Band, Z", 200.0));
        assert!(matches!(&r.lyrics, Lyrics::Synced { matched, .. } if matched.duration == Some(201.0)), "{r:?}");
        let sent = seen.lock().unwrap().clone();
        // get, search (exact), search (cleaned), search (q): each loosened.
        assert_eq!(sent.len(), 4, "{sent:?}");
        assert!(sent[0].starts_with("/api/get?"));
        assert!(sent[1].contains("track_name=Song+%28feat.+Z%29") || sent[1].contains("track_name=Song+%28feat"), "exact keeps the feat: {}", sent[1]);
        assert!(sent[2].contains("track_name=Song&") && sent[2].contains("artist_name=Band"), "{}", sent[2]);
        assert!(sent[3].contains("q=Band+Song"), "{}", sent[3]);
    }

    #[test]
    fn plain_exact_is_kept_when_search_only_has_plain() {
        let dir = scratch("plain");
        let plain = r#"{"trackName":"Song","artistName":"Band","duration":200.0,"instrumental":false,"plainLyrics":"words","syncedLyrics":null}"#;
        let (url, _) = serve(Box::new(move |p| {
            if p.starts_with("/api/get?") { (200, plain.to_string()) } else { (200, format!("[{plain}]")) }
        }));
        let r = find_at(&dir, &url, &q("Song", "Band", 200.0));
        assert!(matches!(r.lyrics, Lyrics::Plain { .. }), "{r:?}");
    }

    #[test]
    fn misses_are_cached_for_a_day_and_errors_never() {
        let dir = scratch("miss");
        let (url, seen) = serve(Box::new(|_| (404, "{}".into())));
        let query = q("Nothing Here", "Nobody", 100.0);
        assert_eq!(find_at(&dir, &url, &query).lyrics, Lyrics::None);
        let n = seen.lock().unwrap().len();
        assert!(n >= 2);
        let again = find_at(&dir, &url, &query);
        assert_eq!((again.lyrics, again.cached), (Lyrics::None, Some(true)));
        assert_eq!(seen.lock().unwrap().len(), n);
        // A miss older than a day is looked up again.
        let path = cache_path(&dir, &query);
        let mut old: Answer = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        old.fetched = Some(now() - MISS_TTL - 10);
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(find_at(&dir, &url, &query).cached, None);
        assert!(seen.lock().unwrap().len() > n);

        // A found result is kept however old it is.
        let hit = Answer { lyrics: Lyrics::Instrumental { matched: Match::default() }, fetched: Some(1), cached: None };
        write_cache(&path, &hit);
        assert_eq!(find_at(&dir, &url, &query).cached, Some(true));

        // Errors: nothing written, and the next call tries again.
        let dir = scratch("error");
        let (url, seen) = serve(Box::new(|_| (503, "busy".into())));
        let r = find_at(&dir, &url, &query);
        assert_eq!(r.lyrics, Lyrics::Error { message: "LRCLIB answered 503".into() });
        assert!(!cache_path(&dir, &query).exists());
        find_at(&dir, &url, &query);
        assert_eq!(seen.lock().unwrap().len(), 2);
        let r = find_at(&dir, "http://127.0.0.1:1/api", &query);
        assert!(matches!(r.lyrics, Lyrics::Error { ref message } if message.starts_with("Couldn't reach LRCLIB")), "{r:?}");
    }

    #[test]
    fn json_entry_point() {
        let dir = scratch("json");
        let none = find_json(&dir, r#"{"title":"  ","artist":"x","duration":10}"#);
        assert_eq!(none, r#"{"status":"none"}"#);
        let bad = find_json(&dir, "nope");
        assert!(bad.contains(r#""status":"error""#) && bad.contains("bad request"), "{bad}");
    }

    // --- the real LRCLIB: `cargo test -p kinora-ios-core lyrics -- --ignored --nocapture` ---

    #[test]
    #[ignore = "calls lrclib.net"]
    fn live_lookups() {
        let dir = scratch("live");
        let cases = [
            ("Daft Punk - Get Lucky (Official Video)", "DaftPunkVEVO", 248.0),
            ("Blinding Lights", "The Weeknd - Topic", 200.0),
            ("Billie Eilish - bad guy (Official Music Video)", "BillieEilishVEVO", 194.0),
            ("Rick Astley - Never Gonna Give You Up (Official Video) (4K Remaster)", "Rick Astley", 213.0),
            ("Eminem - Lose Yourself [HD]", "EminemMusic", 326.0),
        ];
        for (title, artist, duration) in cases {
            let a = find(&dir, &q(title, artist, duration));
            let shown = match &a.lyrics {
                Lyrics::Synced { lines, matched, .. } => format!("synced {} lines <- {matched:?}", lines.len()),
                other => format!("{other:?}"),
            };
            println!("{title:?} / {artist:?} ({duration}s) -> {shown}");
        }
    }
}
