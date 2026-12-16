//! SponsorBlock: the parts of a video that people marked as not the video
//! (a sponsor's word, "subscribe!", the intro), to skip or to offer to skip.
//!
//! The lookup never names the video: SponsorBlock is asked for every video
//! whose id hashes (SHA-256) to the same first four hex digits, and the one
//! that plays is picked from the answer here. One question per video a day
//! ([`Cache`]); anything that goes wrong (no connection, 404, a slow answer)
//! is "no segments", said to nobody.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Skipped without asking, then offered as a pill, in the order asked for.
pub const CATEGORIES: [&str; 6] = ["sponsor", "selfpromo", "interaction", "intro", "outro", "preview"];
/// An answer is good for a day.
const FRESH: u64 = 24 * 60 * 60;
const TIMEOUT: Duration = Duration::from_secs(6);
/// Shorter than this is not worth a jump.
const SHORTEST: f64 = 1.0;
const BASE: &str = "https://sponsor.ajay.app/api/skipSegments/";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    /// One of [`CATEGORIES`].
    pub category: String,
}

/// SHA-256 of `data`, as lowercase hex (FIPS 180-4; the one place it is needed
/// is the lookup's prefix, so no crate for it).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
        0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
        0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
        0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
        0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (sum, add) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *sum = sum.wrapping_add(add);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

/// A YouTube video id, and nothing that could leave the cache's folder.
pub fn is_id(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What is asked: the hash's first four digits, never the id.
pub fn lookup_url(id: &str) -> String {
    let wanted: Vec<String> = CATEGORIES.iter().map(|category| format!("%22{category}%22")).collect();
    format!("{BASE}{}?categories=%5B{}%5D", &sha256_hex(id.as_bytes())[..4], wanted.join("%2C"))
}

/// The segments of `id` out of an answer that lists every video of its
/// prefix: only whole skips of the known kinds, in order, none inside another.
pub fn pick(body: &str, id: &str) -> Vec<Segment> {
    let Ok(Value::Array(videos)) = serde_json::from_str::<Value>(body) else { return Vec::new() };
    let Some(video) = videos.iter().find(|video| video["videoID"].as_str() == Some(id)) else { return Vec::new() };
    let mut found: Vec<Segment> = video["segments"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|one| {
                    let category = one["category"].as_str()?;
                    if !CATEGORIES.contains(&category) || one["actionType"].as_str().is_some_and(|action| action != "skip") {
                        return None;
                    }
                    let (start, end) = (one["segment"][0].as_f64()?, one["segment"][1].as_f64()?);
                    (start.is_finite() && end.is_finite() && start >= 0.0 && end - start >= SHORTEST)
                        .then(|| Segment { start, end, category: category.to_owned() })
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Two people marked the same part: the first one stands.
    let mut kept: Vec<Segment> = Vec::new();
    for segment in found {
        if kept.last().is_none_or(|last| segment.start >= last.end - 0.5) {
            kept.push(segment);
        }
    }
    kept
}

#[derive(Serialize, Deserialize)]
struct Kept {
    at: u64,
    segments: Vec<Segment>,
}

/// One small file per video, good for a day.
pub struct Cache {
    dir: PathBuf,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    pub fn get(&self, id: &str, now: u64) -> Option<Vec<Segment>> {
        if !is_id(id) {
            return None;
        }
        let kept: Kept = serde_json::from_str(&std::fs::read_to_string(self.path(id)).ok()?).ok()?;
        (now.saturating_sub(kept.at) < FRESH).then_some(kept.segments)
    }

    pub fn put(&self, id: &str, segments: &[Segment], now: u64) {
        if !is_id(id) {
            return;
        }
        let Ok(text) = serde_json::to_string(&Kept { at: now, segments: segments.to_vec() }) else { return };
        let (path, partial) = (self.path(id), self.dir.join(format!("{id}.part")));
        let _ = std::fs::create_dir_all(&self.dir).and_then(|()| std::fs::write(&partial, text)).and_then(|()| std::fs::rename(&partial, &path));
    }

    /// Answers older than a day go, so the folder does not grow for ever.
    pub fn sweep(&self, now: u64) {
        let Ok(files) = std::fs::read_dir(&self.dir) else { return };
        for file in files.flatten() {
            let old = file
                .metadata()
                .and_then(|data| data.modified())
                .ok()
                .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                .is_some_and(|at| now.saturating_sub(at.as_secs()) > FRESH);
            if old {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// Asks SponsorBlock. `None`: no answer (nothing is kept, the next time asks
/// again); a 404 is an answer: nobody marked anything under that prefix.
pub async fn fetch(id: &str) -> Option<Vec<Segment>> {
    if !is_id(id) {
        return None;
    }
    let client = reqwest::Client::builder().timeout(TIMEOUT).build().ok()?;
    let answer = client.get(lookup_url(id)).send().await.ok()?;
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Some(Vec::new());
    }
    if !answer.status().is_success() {
        return None;
    }
    Some(pick(&answer.text().await.ok()?, id))
}

/// The segments of a video: the day's answer when there is one, else asked
/// now and kept. Blocks (on `runtime`); never fails.
pub fn segments(dir: &Path, runtime: &tokio::runtime::Runtime, id: &str, now: u64) -> Vec<Segment> {
    let cache = Cache::new(dir.to_owned());
    if let Some(kept) = cache.get(id, now) {
        return kept;
    }
    let Some(found) = runtime.block_on(fetch(id)) else { return Vec::new() };
    cache.put(id, &found, now);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_is_the_standard_one() {
        assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        // Two blocks.
        assert_eq!(
            sha256_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn the_lookup_names_a_prefix_not_the_video() {
        let url = lookup_url("dQw4w9WgXcQ");
        assert!(!url.contains("dQw4w9WgXcQ"));
        let prefix = &sha256_hex(b"dQw4w9WgXcQ")[..4];
        assert!(url.starts_with(&format!("https://sponsor.ajay.app/api/skipSegments/{prefix}?categories=%5B%22sponsor%22%2C")));
        assert!(url.ends_with("%22preview%22%5D"));
        assert!(is_id("dQw4w9WgXcQ") && !is_id("../../etc/pw") && !is_id("short"));
    }

    const ANSWER: &str = r#"[
      {"videoID":"otherVideo1","segments":[{"segment":[1,50],"category":"sponsor","actionType":"skip"}]},
      {"videoID":"dQw4w9WgXcQ","segments":[
        {"segment":[120.5,150.25],"category":"sponsor","actionType":"skip","UUID":"x"},
        {"segment":[0,12],"category":"intro","actionType":"skip"},
        {"segment":[125,140],"category":"selfpromo","actionType":"skip"},
        {"segment":[200,230],"category":"sponsor","actionType":"mute"},
        {"segment":[300,300.4],"category":"interaction","actionType":"skip"},
        {"segment":[400,410],"category":"music_offtopic","actionType":"skip"},
        {"segment":[500,520],"category":"outro"},
        {"segment":["a",3],"category":"sponsor"}
      ]}
    ]"#;

    #[test]
    fn the_video_is_picked_from_the_answers_of_its_prefix() {
        let found = pick(ANSWER, "dQw4w9WgXcQ");
        let seen: Vec<(&str, f64, f64)> = found.iter().map(|s| (s.category.as_str(), s.start, s.end)).collect();
        // In order; a mute, a kind not asked for, one too short, one inside another and one unreadable are left out.
        assert_eq!(seen, [("intro", 0.0, 12.0), ("sponsor", 120.5, 150.25), ("outro", 500.0, 520.0)]);
        assert!(pick(ANSWER, "notInThere1").is_empty());
        assert!(pick("<html>busy</html>", "dQw4w9WgXcQ").is_empty());
        assert!(pick("{}", "dQw4w9WgXcQ").is_empty());
    }

    #[test]
    fn an_answer_is_kept_for_a_day() {
        let dir = std::env::temp_dir().join(format!("kq-sponsor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cache = Cache::new(dir.clone());
        assert!(cache.get("dQw4w9WgXcQ", 1000).is_none());
        let found = pick(ANSWER, "dQw4w9WgXcQ");
        cache.put("dQw4w9WgXcQ", &found, 1000);
        assert_eq!(cache.get("dQw4w9WgXcQ", 1000 + FRESH - 1), Some(found));
        assert!(cache.get("dQw4w9WgXcQ", 1000 + FRESH).is_none());
        // "Nothing marked" is an answer too.
        cache.put("aaaaaaaaaaa", &[], 1000);
        assert_eq!(cache.get("aaaaaaaaaaa", 1001), Some(Vec::new()));
        // Not an id: nothing is written outside the folder.
        cache.put("../escape", &[], 1000);
        assert!(!dir.parent().unwrap().join("escape.json").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
