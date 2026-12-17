//! DeArrow (dearrow.ajay.app): titles its users wrote in place of clickbait.
//! Off unless turned on in Settings › Watch.
//!
//! A title is asked for by the first four hex digits of the SHA-256 of the
//! video's id (`/api/branding/<prefix>`, the same private lookup as
//! SponsorBlock's): the service answers for every video sharing them and is
//! never told which one is on screen. Titles only: a replacement thumbnail
//! could only be asked for by the video's id, so none is.
//!
//! Nothing waits for it: a card shows YouTube's title at once and changes
//! when the answer comes. Answers are kept a week (also "nothing for this
//! video"), one lookup runs at a time on a thread of its own, the newest
//! card first, and after a lookup that fails nothing is asked for five
//! minutes. Never asked for the made-up videos (`demo`, which makes titles
//! up) nor from a test.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::sponsor::{is_id, sha256_hex};

const BASE: &str = "https://sponsor.ajay.app/api/branding/";
const FRESH: u64 = 7 * 24 * 3600;
const KEEP: usize = 800;
const TIMEOUT: Duration = Duration::from_secs(6);
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// Cards that wait for an answer; the oldest are let go.
const WAITING: usize = 60;

/// What is asked: the hash's first four digits, never the id.
pub fn lookup_url(id: &str) -> String {
    format!("{BASE}{}", &sha256_hex(id.as_bytes())[..4])
}

/// The title of `id` out of an answer that lists every video of its prefix;
/// `None` when it has none worth showing. Only the first title counts, and
/// only once trusted: locked by a moderator, or not voted down.
pub fn pick(body: &str, id: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(body).ok()?;
    let first = answer.get(id)?.get("titles")?.get(0)?;
    let trusted = first["original"].as_bool() != Some(true) && (first["locked"].as_bool() == Some(true) || first["votes"].as_i64().unwrap_or(0) >= 0);
    let title = clean(first["title"].as_str()?);
    (trusted && !title.is_empty()).then_some(title)
}

/// (">" before a word only tells DeArrow's own formatter to leave it as written.)
fn clean(title: &str) -> String {
    title.split_whitespace().map(|word| if word.len() > 1 { word.strip_prefix('>').unwrap_or(word) } else { word }).collect::<Vec<_>>().join(" ")
}

#[derive(Default)]
struct State {
    /// By video: when it was asked, and the title ("" for none).
    kept: HashMap<String, (u64, String)>,
    loaded: bool,
    dirty: bool,
    waiting: Vec<String>,
    asked: HashSet<String>,
    working: bool,
    paused_until: Option<Instant>,
}

struct Shared {
    /// Where the answers are kept; `None` keeps nothing and asks nothing (the made-up videos).
    file: Option<PathBuf>,
    state: Mutex<State>,
    told: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

#[derive(Clone)]
pub struct DeArrow {
    shared: Arc<Shared>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl DeArrow {
    /// Answers kept in `file`.
    pub fn new(file: PathBuf) -> Self {
        Self { shared: Arc::new(Shared { file: Some(file), state: Mutex::default(), told: Mutex::default() }) }
    }

    /// The made-up videos' own: every other one has a plainer title, and nothing is asked.
    pub fn demo() -> Self {
        Self { shared: Arc::new(Shared { file: None, state: Mutex::default(), told: Mutex::default() }) }
    }

    /// `told` is called (on any thread) when a title arrived.
    pub fn on_title(&self, told: impl Fn() + Send + Sync + 'static) {
        *locked(&self.shared.told) = Some(Box::new(told));
    }

    /// The titles known now, by video.
    pub fn titles(&self) -> BTreeMap<String, String> {
        let now = crate::library::now();
        let mut state = locked(&self.shared.state);
        self.shared.load(&mut state);
        state.kept.iter().filter(|(_, (at, title))| !title.is_empty() && now.saturating_sub(*at) < FRESH).map(|(id, (_, title))| (id.clone(), title.clone())).collect()
    }

    /// A card with this video shows: its title is asked for unless known.
    pub fn want(&self, id: &str) {
        let Some(_) = &self.shared.file else {
            return self.make_up(id);
        };
        if !is_id(id) {
            return;
        }
        let now = crate::library::now();
        let start = {
            let mut state = locked(&self.shared.state);
            self.shared.load(&mut state);
            let known = state.kept.get(id).is_some_and(|(at, _)| now.saturating_sub(*at) < FRESH);
            if known || state.asked.contains(id) || state.paused_until.is_some_and(|until| until > Instant::now()) {
                return;
            }
            state.asked.insert(id.to_owned());
            state.waiting.push(id.to_owned());
            if state.waiting.len() > WAITING {
                let old = state.waiting.remove(0);
                state.asked.remove(&old);
            }
            !std::mem::replace(&mut state.working, true)
        };
        if start {
            let shared = self.shared.clone();
            if std::thread::Builder::new().name("kq-dearrow".into()).spawn(move || shared.work()).is_err() {
                locked(&self.shared.state).working = false;
            }
        }
    }

    fn make_up(&self, id: &str) {
        const TITLES: [&str; 6] = [
            "How a mechanical watch works",
            "Walking the ridge trail for a week",
            "Night Bus Radio 041",
            "Restoring a film projector from 1974",
            "A two-hour deep house set",
            "A folding bicycle, reviewed",
        ];
        let number: Option<usize> = id.strip_prefix("demo-").and_then(|rest| rest.get(..2)).and_then(|n| n.parse().ok());
        let Some(number) = number.filter(|n| n % 2 == 0) else { return };
        let fresh = locked(&self.shared.state).kept.insert(id.to_owned(), (crate::library::now(), TITLES[(number / 2) % TITLES.len()].to_owned())).is_none();
        if fresh {
            self.shared.tell();
        }
    }
}

impl Shared {
    fn tell(&self) {
        if let Some(told) = locked(&self.told).as_ref() {
            told();
        }
    }

    fn load(&self, state: &mut State) {
        if std::mem::replace(&mut state.loaded, true) {
            return;
        }
        let Some(file) = &self.file else { return };
        if let Some(kept) = std::fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()) {
            state.kept = kept;
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        let text = {
            let mut state = locked(&self.state);
            if !std::mem::take(&mut state.dirty) {
                return;
            }
            if state.kept.len() > KEEP {
                let mut ages: Vec<u64> = state.kept.values().map(|(at, _)| *at).collect();
                ages.sort_unstable();
                let oldest = ages[ages.len() - KEEP];
                state.kept.retain(|_, (at, _)| *at >= oldest);
            }
            serde_json::to_string(&state.kept).unwrap_or_default()
        };
        let partial = file.with_extension("json.part");
        let _ = file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&partial, text)).and_then(|()| std::fs::rename(&partial, file));
    }

    /// Asks for what waits, the newest first, until nothing does.
    fn work(&self) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().ok();
        loop {
            let id = {
                let mut state = locked(&self.state);
                let next = state.waiting.pop();
                if next.is_none() {
                    state.working = false;
                }
                next
            };
            let Some(id) = id else { break };
            let answer = runtime.as_ref().and_then(|runtime| runtime.block_on(ask(&id)));
            let mut state = locked(&self.state);
            match answer {
                Some(title) => {
                    let found = title.is_some();
                    state.kept.insert(id.clone(), (crate::library::now(), title.unwrap_or_default()));
                    state.dirty = true;
                    state.asked.remove(&id);
                    drop(state);
                    if found {
                        self.tell();
                    }
                }
                // The service is down or there is no network: nothing more is asked for a while.
                None => {
                    state.paused_until = Some(Instant::now() + PAUSE);
                    state.asked.clear();
                    state.waiting.clear();
                    state.working = false;
                    break;
                }
            }
        }
        self.save();
    }
}

/// `None`: no answer. `Some(None)`: answered, and there is no title for it.
async fn ask(id: &str) -> Option<Option<String>> {
    let client = reqwest::Client::builder().timeout(TIMEOUT).build().ok()?;
    let answer = client.get(lookup_url(id)).send().await.ok()?;
    // 404: nothing under this prefix.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Some(None);
    }
    if !answer.status().is_success() {
        return None;
    }
    Some(pick(&answer.text().await.ok()?, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lookup_names_a_prefix_never_the_video() {
        let url = lookup_url("dQw4w9WgXcQ");
        assert!(!url.contains("dQw4w9WgXcQ"));
        assert_eq!(url, format!("https://sponsor.ajay.app/api/branding/{}", &sha256_hex(b"dQw4w9WgXcQ")[..4]));
        assert_eq!(url.rsplit('/').next().unwrap().len(), 4);
    }

    #[test]
    fn the_first_trusted_title_of_the_video_is_picked_out_of_its_prefix() {
        let body = r#"{
            "aaaaaaaaaaa": { "titles": [{ "title": "Another video", "votes": 3, "locked": false, "original": false }], "thumbnails": [] },
            "dQw4w9WgXcQ": { "titles": [
                { "title": "A man sings about >NOT giving you up", "votes": 2, "locked": false, "original": false },
                { "title": "Second best", "votes": 1, "locked": false, "original": false }
            ], "thumbnails": [{ "timestamp": 12.5, "votes": 4, "locked": false, "original": false }], "randomTime": 0.4, "videoDuration": 212 }
        }"#;
        assert_eq!(pick(body, "dQw4w9WgXcQ").as_deref(), Some("A man sings about NOT giving you up"));
        assert_eq!(pick(body, "aaaaaaaaaaa").as_deref(), Some("Another video"));
        assert_eq!(pick(body, "bbbbbbbbbbb"), None);
        assert_eq!(pick("not json", "dQw4w9WgXcQ"), None);
    }

    #[test]
    fn a_title_voted_down_or_the_original_is_not_shown() {
        let of = |title: &str| format!(r#"{{ "dQw4w9WgXcQ": {{ "titles": [{title}] }} }}"#);
        assert_eq!(pick(&of(r#"{ "title": "Voted down", "votes": -1, "locked": false, "original": false }"#), "dQw4w9WgXcQ"), None);
        assert_eq!(pick(&of(r#"{ "title": "Locked in", "votes": -1, "locked": true, "original": false }"#), "dQw4w9WgXcQ").as_deref(), Some("Locked in"));
        assert_eq!(pick(&of(r#"{ "title": "The uploader's own", "votes": 5, "locked": false, "original": true }"#), "dQw4w9WgXcQ"), None);
        assert_eq!(pick(&of(""), "dQw4w9WgXcQ"), None);
        // (A lone ">" is a word of the title.)
        assert_eq!(clean("5 > 3, said >NASA"), "5 > 3, said NASA");
    }

    #[test]
    fn the_made_up_videos_get_made_up_titles_and_nothing_is_asked() {
        let titles = DeArrow::demo();
        let told = Arc::new(Mutex::new(0));
        let count = told.clone();
        titles.on_title(move || *count.lock().unwrap() += 1);
        for id in ["demo-00-a", "demo-01-b", "demo-02-c", "demo-00-a", "dQw4w9WgXcQ"] {
            titles.want(id);
        }
        let known = titles.titles();
        assert_eq!(known.len(), 2);
        assert_eq!(known["demo-00-a"], "How a mechanical watch works");
        assert!(!known.contains_key("demo-01-b"));
        assert_eq!(*told.lock().unwrap(), 2);
        assert!(!locked(&titles.shared.state).working, "no thread, no lookup");
    }
}
