//! Offline videos: videos saved to this computer to watch with no
//! connection. A list of its own, nothing to do with YouTube's Watch later,
//! and the account is never told.
//!
//! A saved video is two files, as YouTube hands a video out and as the
//! player plays one: the picture at the height asked for (`v/<id>.<ext>`)
//! and the sound (`a/<id>.<ext>`). mpv opens the pair like it opens the two
//! links of a video that streams, so nothing is muxed. Both are fetched by
//! the song cache's own code ([`AudioCache`]: range requests into a `.part`
//! file with a map of the pieces that are in, renamed when whole, gone on
//! with after a restart). Beside them: the card's picture (`thumb/`), one
//! caption track (`subs/`), and what the player needs without a network
//! (`meta/`: description, chapters, the marked parts). `index.json` lists
//! what is saved; no link to a stream and no cookie is ever written.
//!
//! The queue is gentle on purpose ([`Pace`]): one video at a time, a pause
//! between two, nothing on a connection that counts its data (a download
//! under way stops when the connection becomes one, and goes on from what it
//! has later), a failed try is made again twice at most (30 s, then 2 min),
//! then the video waits for "Retry"; and when YouTube pushes back (a bot
//! check, too many requests) everything stops for hours.
//!
//! No Qt here: [`Finder`] is what looks a video's streams up (the Watch
//! backend, anonymously, as for playing), and [`folder_server`] is a small
//! local server for the made-up videos and the tests.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kinora_core::watch::{Chapter, Clip};
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use crate::audio_cache::{self, AudioCache, Priority, Source};
use crate::sponsor::Segment;
use crate::watch::{CaptionView, Play};

/// A failed try is made again this many times.
pub const RETRIES: u32 = 2;
/// What Auto saves at; in Light (`crate::perf`).
pub const AUTO_HEIGHT: u32 = 1080;
pub const LIGHT_HEIGHT: u32 = 720;
const SMALL_TIMEOUT: Duration = Duration::from_secs(10);
/// A card's picture or a caption track is never larger than this.
const SMALL_LIMIT: usize = 4 << 20;

/// The height a new download asks for: the setting, or Auto's.
pub fn wanted_height(setting: u32) -> u32 {
    if setting > 0 {
        setting
    } else if crate::perf::light() {
        LIGHT_HEIGHT
    } else {
        AUTO_HEIGHT
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Queued,
    Downloading,
    Done,
    Failed,
}

/// A video that was saved, and where its download stands.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub clip: Clip,
    pub state: State,
    /// 0 to 1 while it downloads.
    #[serde(default)]
    pub progress: f64,
    /// On disk once it is done.
    #[serde(default)]
    pub bytes: u64,
    /// The picture's height: the one asked for until the real one is known.
    #[serde(default)]
    pub height: u32,
    /// When it was saved, in seconds since 1970.
    #[serde(default)]
    pub at: u64,
    /// Tries that failed since it was saved (or since Retry).
    #[serde(default)]
    pub tries: u32,
    /// Why it failed, in a few words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The caption language to keep with it, when the video has it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lang: String,
    /// Not tried before this (the wait between two tries).
    #[serde(skip)]
    not_before: Option<Instant>,
}

/// What a saved video plays with when there is no network.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub description: String,
    pub seconds: f64,
    pub views: Option<u64>,
    pub chapters: Vec<Chapter>,
    /// The caption track kept with it (its text is in `subs/`; no link here).
    pub caption: Option<CaptionView>,
    pub segments: Vec<Segment>,
}

/// A video's streams, looked up for a download.
pub struct Found {
    pub video: Source,
    /// The sound, when it comes apart from the picture.
    pub audio: Option<Source>,
    pub height: u32,
    /// What the files' server expects to be asked by; empty for none.
    pub user_agent: String,
    pub meta: Meta,
    /// The caption tracks there are, with where their text is.
    pub captions: Vec<CaptionView>,
}

/// Why a lookup gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Miss {
    /// YouTube pushed back (a bot check, too many requests): everything stops.
    Blocked,
    /// It cannot be saved, now or later (live, private, age-restricted).
    Never(String),
    /// Worth another try.
    Later(String),
}

/// Looks videos up for the queue. Both calls block.
pub trait Finder: Send + Sync + 'static {
    /// The streams of `id`, the picture at `height` at most; `fresh` asks
    /// again instead of using links handed out before.
    fn find(&self, id: &str, height: u32, fresh: bool) -> Result<Found, Miss>;
    /// The parts of it people marked as not the video; none when unknown.
    fn segments(&self, _id: &str) -> Vec<Segment> {
        Vec::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Up,
    /// It counts its data: nothing is downloaded.
    Metered,
    /// There is no connection.
    Down,
}

/// Why nothing downloads though something waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Waiting {
    #[default]
    Nothing,
    Metered,
    Connection,
    /// YouTube pushed back: the queue is stopped for a while.
    Held,
}

/// The queue's waits.
#[derive(Debug, Clone)]
pub struct Pace {
    /// Between two videos: somewhere between the two.
    pub gap: Duration,
    pub gap_most: Duration,
    /// Before the second and the third try.
    pub backoff: [Duration; RETRIES as usize],
    /// How long everything stops once YouTube pushed back.
    pub held: Duration,
    /// How often the connection is looked at, waiting and downloading.
    pub link: Duration,
    /// How often a download's progress is read.
    pub poll: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            gap: Duration::from_secs(20),
            gap_most: Duration::from_secs(45),
            backoff: [Duration::from_secs(30), Duration::from_secs(120)],
            held: Duration::from_secs(6 * 3600),
            link: Duration::from_secs(4),
            poll: Duration::from_millis(400),
        }
    }
}

impl Pace {
    /// No waits to speak of: the made-up videos (`KQ_OFFLINE_PACE=fast`) and the tests.
    pub fn fast() -> Self {
        Self {
            gap: Duration::from_millis(60),
            gap_most: Duration::from_millis(90),
            backoff: [Duration::from_millis(80), Duration::from_millis(160)],
            held: Duration::from_secs(3600),
            link: Duration::from_millis(60),
            poll: Duration::from_millis(15),
        }
    }
}

#[derive(Default)]
struct Wake {
    pokes: u64,
    stop: bool,
}

struct Shared {
    dir: PathBuf,
    video: Arc<AudioCache>,
    audio: Arc<AudioCache>,
    runtime: Mutex<Option<Runtime>>,
    handle: tokio::runtime::Handle,
    finder: Arc<dyn Finder>,
    link: Box<dyn Fn() -> Link + Send + Sync>,
    pace: Pace,
    list: Mutex<Vec<Saved>>,
    wake: Mutex<Wake>,
    woken: Condvar,
    waiting: Mutex<Waiting>,
    held_until: Mutex<Option<Instant>>,
    /// Not before this: the pause after a video.
    rest_until: Mutex<Option<Instant>>,
    /// The marked parts are asked for and kept (Settings › Skip sponsors).
    sponsor: AtomicBool,
    changed: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

/// The saved videos and their queue. Dropping it stops the queue (a
/// download under way is left as it is, to go on from).
pub struct Offline {
    shared: Arc<Shared>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// "84 MB", "1.2 GB".
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{} MB", (bytes as f64 / 1e6).round() as u64)
    } else if bytes > 0 {
        "1 MB".to_owned()
    } else {
        String::new()
    }
}

/// The caption track kept with a video: `wanted`'s language when the video
/// has it, else the language it is spoken in (the one YouTube wrote captions
/// for by machine), the system's, English, the first. A track somebody
/// wrote goes before the machine's of the same language.
pub fn pick_caption<'a>(captions: &'a [CaptionView], wanted: &str, system: &str) -> Option<&'a CaptionView> {
    let base = |lang: &str| lang.to_lowercase().split(['-', '_', '.']).next().unwrap_or("").to_owned();
    let of = |lang: &str| {
        let lang = base(lang);
        if lang.is_empty() || lang == "c" {
            return None;
        }
        captions.iter().filter(|c| base(&c.lang) == lang).min_by_key(|c| c.auto)
    };
    let spoken = captions.iter().find(|c| c.auto).map(|c| c.lang.clone()).unwrap_or_default();
    of(wanted).or_else(|| of(&spoken)).or_else(|| of(system)).or_else(|| of("en")).or_else(|| captions.iter().min_by_key(|c| c.auto))
}

impl Offline {
    /// The saved videos under `dir`, and their queue, started. `link` says
    /// what the connection is now (it may take a moment: it is asked off the
    /// UI thread).
    pub fn open(dir: PathBuf, finder: Arc<dyn Finder>, link: impl Fn() -> Link + Send + Sync + 'static, pace: Pace) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kq-offline-io")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let handle = runtime.handle().clone();
        // (No size limit of the cache's own: nothing saved is ever dropped. Its
        // metered check is not used either: the queue asks, before and during.)
        let cache = |name: &str| AudioCache::new(dir.join(name), u64::MAX, handle.clone(), || false);
        let shared = Arc::new(Shared {
            video: cache("v"),
            audio: cache("a"),
            dir,
            runtime: Mutex::new(Some(runtime)),
            handle,
            finder,
            link: Box::new(link),
            pace,
            list: Mutex::default(),
            wake: Mutex::default(),
            woken: Condvar::new(),
            waiting: Mutex::default(),
            held_until: Mutex::default(),
            rest_until: Mutex::default(),
            sponsor: AtomicBool::new(true),
            changed: Mutex::default(),
        });
        // (There from the start: Settings can open it before anything is saved.)
        let _ = std::fs::create_dir_all(&shared.dir);
        shared.load();
        let worker = shared.clone();
        std::thread::Builder::new().name("kq-offline".into()).spawn(move || worker.run()).map_err(|e| e.to_string())?;
        Ok(Self { shared })
    }

    /// `told` is called (on any thread) whenever the list changed.
    pub fn on_change(&self, told: impl Fn() + Send + Sync + 'static) {
        *locked(&self.shared.changed) = Some(Box::new(told));
    }

    pub fn set_sponsor(&self, on: bool) {
        self.shared.sponsor.store(on, Ordering::Relaxed);
    }

    /// Where the files are.
    pub fn folder(&self) -> &Path {
        &self.shared.dir
    }

    /// Every saved video, the newest first.
    pub fn list(&self) -> Vec<Saved> {
        let mut list = locked(&self.shared.list).clone();
        list.sort_by(|a, b| b.at.cmp(&a.at));
        list
    }

    pub fn get(&self, id: &str) -> Option<Saved> {
        locked(&self.shared.list).iter().find(|s| s.clip.id == id).cloned()
    }

    /// The bytes of the videos that are whole on disk.
    pub fn bytes(&self) -> u64 {
        locked(&self.shared.list).iter().filter(|s| s.state == State::Done).map(|s| s.bytes).sum()
    }

    pub fn waiting(&self) -> Waiting {
        if locked(&self.shared.list).iter().any(|s| s.state == State::Queued) { *locked(&self.shared.waiting) } else { Waiting::Nothing }
    }

    /// One line on where a video stands: "On this computer · 84 MB · 720p",
    /// "Downloading 42%", "Waiting for an unmetered connection"...
    pub fn line(&self, saved: &Saved) -> String {
        match saved.state {
            State::Done => {
                let mut parts = vec!["On this computer".to_owned()];
                parts.extend([size_text(saved.bytes), if saved.height > 0 { format!("{}p", saved.height) } else { String::new() }].into_iter().filter(|p| !p.is_empty()));
                parts.join(" · ")
            }
            State::Downloading => format!("Downloading {}%", (saved.progress * 100.0).round() as u32),
            State::Failed if saved.error.is_empty() => "The download failed".to_owned(),
            State::Failed => saved.error.clone(),
            State::Queued => match *locked(&self.shared.waiting) {
                Waiting::Connection => "Waiting for a connection",
                Waiting::Metered => "Waiting for an unmetered connection",
                Waiting::Held => "Paused: YouTube asked for a check",
                Waiting::Nothing if saved.tries > 0 => "Trying again soon",
                Waiting::Nothing => "Waiting its turn",
            }
            .to_owned(),
        }
    }

    /// Saves a video: it joins the queue and downloads when its turn comes.
    /// `height`: the setting (0: Auto). `limit`: the room offline videos may
    /// take, in bytes (0: no limit); at the limit nothing new is saved, and
    /// nothing is deleted. The answer is a line to say, either way.
    pub fn save(&self, clip: &Clip, height: u32, limit: u64, lang: &str) -> Result<String, String> {
        if !safe_id(&clip.id) {
            return Err("This video cannot be saved".to_owned());
        }
        if clip.live {
            return Err("Live videos cannot be saved".to_owned());
        }
        if self.get(&clip.id).is_some() {
            return Err("Already saved offline".to_owned());
        }
        if limit > 0 && self.bytes() >= limit {
            return Err(format!("Offline videos are at their {} limit", size_text(limit)));
        }
        locked(&self.shared.list).push(Saved {
            clip: clip.clone(),
            state: State::Queued,
            progress: 0.0,
            bytes: 0,
            height: wanted_height(height),
            at: crate::library::now(),
            tries: 0,
            error: String::new(),
            lang: lang.to_owned(),
            not_before: None,
        });
        self.shared.keep();
        self.shared.tell();
        self.shared.poke();
        Ok(match (self.shared.link)() {
            Link::Metered => "Saved. Downloads when the connection is not metered",
            Link::Down => "Saved. Downloads when you are back online",
            Link::Up => "Saving offline",
        }
        .to_owned())
    }

    /// "Retry" on one that failed: two more tries. (A hand that asks again
    /// also ends the stop after a push back: one lookup, by a person.)
    pub fn retry(&self, id: &str) {
        let found = self.shared.patch(id, |s| {
            s.state = State::Queued;
            s.tries = 0;
            s.error.clear();
            s.progress = 0.0;
            s.not_before = None;
        });
        if found {
            self.shared.hold(None);
            self.shared.keep();
            self.shared.tell();
            self.shared.poke();
        }
    }

    /// Deletes a saved video from the disk, or stops its download.
    pub fn remove(&self, id: &str) -> bool {
        let had = {
            let mut list = locked(&self.shared.list);
            let before = list.len();
            list.retain(|s| s.clip.id != id);
            list.len() != before
        };
        if !had {
            return false;
        }
        // (One that downloads is stopped by the queue, which then clears up.)
        self.shared.video.cancel(id);
        self.shared.audio.cancel(id);
        if !self.shared.video.fetching(id) && !self.shared.audio.fetching(id) {
            self.shared.delete_files(id);
        }
        self.shared.keep();
        self.shared.tell();
        self.shared.poke();
        true
    }

    /// Deletes the saved videos `watched` says were seen to the end; says how many.
    pub fn remove_watched(&self, watched: impl Fn(&str) -> bool) -> usize {
        let gone: Vec<String> = locked(&self.shared.list).iter().filter(|s| s.state == State::Done && watched(&s.clip.id)).map(|s| s.clip.id.clone()).collect();
        gone.iter().filter(|id| self.remove(id)).count()
    }

    /// The video is whole on this disk.
    pub fn has(&self, id: &str) -> bool {
        self.get(id).is_some_and(|s| s.state == State::Done) && self.shared.video.path_of(id).is_some()
    }

    pub fn meta(&self, id: &str) -> Option<Meta> {
        if !safe_id(id) {
            return None;
        }
        serde_json::from_str(&std::fs::read_to_string(self.shared.meta_path(id)).ok()?).ok()
    }

    /// The card's picture on this disk, as a `file://` link.
    pub fn thumb(&self, id: &str) -> Option<String> {
        let path = self.shared.thumb_path(id);
        (safe_id(id) && path.exists()).then(|| format!("file://{}", path.display()))
    }

    /// How a saved video plays: from its files, with what was kept beside
    /// them. `None` when it is not (whole) on this disk.
    pub fn play(&self, id: &str) -> Option<Play> {
        let saved = self.get(id).filter(|s| s.state == State::Done)?;
        let video = self.shared.video.path_of(id)?;
        let audio = self.shared.audio.path_of(id);
        let meta = self.meta(id).unwrap_or_default();
        let subs = self.shared.subs_path(id);
        let captions = meta.caption.clone().filter(|_| subs.exists()).map(|c| CaptionView { url: subs.display().to_string(), ..c }).into_iter().collect();
        let or = |kept: &str, card: &str| if kept.is_empty() { card.to_owned() } else { kept.to_owned() };
        Some(Play {
            id: id.to_owned(),
            video: video.display().to_string(),
            audio: audio.map(|path| path.display().to_string()).unwrap_or_default(),
            height: saved.height,
            heights: if saved.height > 0 { vec![saved.height] } else { Vec::new() },
            captions,
            title: or(&meta.title, &saved.clip.title),
            channel: or(&meta.channel, &saved.clip.channel),
            channel_id: or(&meta.channel_id, &saved.clip.channel_id),
            description: meta.description,
            views: meta.views.or(saved.clip.views),
            seconds: if meta.seconds > 0.0 { meta.seconds } else { saved.clip.seconds },
            offline: true,
            ..Play::default()
        })
    }
}

impl Drop for Offline {
    fn drop(&mut self) {
        // (The queue's thread writes down what came of a download under way, then lets the runtime go.)
        locked(&self.shared.wake).stop = true;
        self.shared.woken.notify_all();
    }
}

/// How a download of one file ended.
enum Pull {
    Done,
    /// The video was removed meanwhile.
    Removed,
    /// The connection counts its data now, or is gone.
    Held,
    Stopped,
    Failed(audio_cache::Error),
}

enum Step {
    Sleep(Duration),
    Fetch(Saved),
}

impl Shared {
    fn index_path(&self) -> PathBuf {
        self.dir.join("index.json")
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.dir.join("meta").join(format!("{id}.json"))
    }

    fn thumb_path(&self, id: &str) -> PathBuf {
        self.dir.join("thumb").join(format!("{id}.jpg"))
    }

    fn subs_path(&self, id: &str) -> PathBuf {
        self.dir.join("subs").join(format!("{id}.vtt"))
    }

    fn delete_files(&self, id: &str) {
        if !safe_id(id) {
            return;
        }
        self.video.remove(id);
        self.audio.remove(id);
        for path in [self.meta_path(id), self.thumb_path(id), self.subs_path(id)] {
            let _ = std::fs::remove_file(path);
        }
    }

    /// At start: what is on the disk decides.
    fn load(&self) {
        let mut list: Vec<Saved> = std::fs::read_to_string(self.index_path()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        list.retain(|s| safe_id(&s.clip.id));
        let mut dirty = false;
        for saved in &mut list {
            let whole = self.video.path_of(&saved.clip.id).is_some();
            match saved.state {
                // The app was closed under it: it goes on from what it has.
                State::Downloading => {
                    saved.state = State::Queued;
                    dirty = true;
                }
                // (Deleted by hand, or the folder is another one.)
                State::Done if !whole => {
                    saved.state = State::Failed;
                    saved.progress = 0.0;
                    saved.bytes = 0;
                    saved.tries = RETRIES + 1;
                    saved.error = "No longer on this computer".to_owned();
                    dirty = true;
                }
                _ => {}
            }
        }
        // Whole files nothing lists any more.
        for cache in [&self.video, &self.audio] {
            for id in cache.whole() {
                if !list.iter().any(|s| s.clip.id == id) {
                    cache.remove(&id);
                }
            }
        }
        *locked(&self.list) = list;
        if dirty {
            self.keep();
        }
        // A pause YouTube asked for outlasts a restart: closing the app is no way around it.
        let until = std::fs::read_to_string(self.hold_path()).ok().and_then(|text| text.trim().parse::<u64>().ok()).unwrap_or(0);
        let left = until.saturating_sub(crate::library::now()).min(self.pace.held.as_secs());
        if left > 0 {
            *locked(&self.held_until) = Some(Instant::now() + Duration::from_secs(left));
        } else {
            let _ = std::fs::remove_file(self.hold_path());
        }
    }

    fn hold_path(&self) -> PathBuf {
        self.dir.join("held")
    }

    /// Nothing is asked of YouTube for `long` (kept on the disk too); `None` ends that.
    fn hold(&self, long: Option<Duration>) {
        *locked(&self.held_until) = long.map(|long| Instant::now() + long);
        match long {
            Some(long) => {
                let _ = std::fs::write(self.hold_path(), (crate::library::now() + long.as_secs()).to_string());
            }
            None => {
                let _ = std::fs::remove_file(self.hold_path());
            }
        }
    }

    /// Written beside and moved in: a reader never sees half a file.
    fn keep(&self) {
        let Ok(text) = serde_json::to_string(&*locked(&self.list)) else { return };
        let (path, partial) = (self.index_path(), self.dir.join("index.json.part"));
        let kept = std::fs::create_dir_all(&self.dir).and_then(|()| std::fs::write(&partial, text)).and_then(|()| std::fs::rename(&partial, &path));
        if let Err(e) = kept {
            eprintln!("Offline: could not keep the list: {e}");
        }
    }

    fn tell(&self) {
        if let Some(told) = locked(&self.changed).as_ref() {
            told();
        }
    }

    fn poke(&self) {
        locked(&self.wake).pokes += 1;
        self.woken.notify_all();
    }

    fn stopped(&self) -> bool {
        locked(&self.wake).stop
    }

    /// Waits `most`, or until something changed since `seen` pokes.
    fn nap(&self, most: Duration, seen: u64) {
        let wake = locked(&self.wake);
        let _ = self.woken.wait_timeout_while(wake, most, |wake| wake.pokes == seen && !wake.stop);
    }

    fn patch(&self, id: &str, change: impl FnOnce(&mut Saved)) -> bool {
        let mut list = locked(&self.list);
        let Some(saved) = list.iter_mut().find(|s| s.clip.id == id) else { return false };
        change(saved);
        true
    }

    fn listed(&self, id: &str) -> bool {
        locked(&self.list).iter().any(|s| s.clip.id == id)
    }

    fn wait_for(&self, why: Waiting) {
        let was = std::mem::replace(&mut *locked(&self.waiting), why);
        if was != why {
            self.tell();
        }
    }

    fn run(&self) {
        while !self.stopped() {
            // (Read before looking: a change made meanwhile is not slept through.)
            let seen = locked(&self.wake).pokes;
            match self.next() {
                Step::Sleep(long) => self.nap(long, seen),
                Step::Fetch(saved) => self.fetch(saved),
            }
        }
        if let Some(runtime) = locked(&self.runtime).take() {
            runtime.shutdown_background();
        }
    }

    /// What the queue does now: the oldest video that waits, when nothing holds it back.
    fn next(&self) -> Step {
        const IDLE: Duration = Duration::from_secs(3600);
        let now = Instant::now();
        let mut queued: Vec<Saved> = locked(&self.list).iter().filter(|s| s.state == State::Queued).cloned().collect();
        if queued.is_empty() {
            self.wait_for(Waiting::Nothing);
            return Step::Sleep(IDLE);
        }
        if let Some(until) = *locked(&self.held_until) {
            if until > now {
                self.wait_for(Waiting::Held);
                return Step::Sleep(until - now);
            }
            self.hold(None);
        }
        queued.sort_by_key(|s| s.at);
        let Some(next) = queued.iter().find(|s| s.not_before.is_none_or(|at| at <= now)) else {
            self.wait_for(Waiting::Nothing);
            let soonest = queued.iter().filter_map(|s| s.not_before).min().unwrap_or(now);
            return Step::Sleep(soonest.saturating_duration_since(now) + Duration::from_millis(5));
        };
        let rest = *locked(&self.rest_until);
        if let Some(until) = rest.filter(|until| *until > now) {
            return Step::Sleep(until - now);
        }
        match (self.link)() {
            Link::Up => {}
            link => {
                self.wait_for(if link == Link::Metered { Waiting::Metered } else { Waiting::Connection });
                return Step::Sleep(self.pace.link);
            }
        }
        self.wait_for(Waiting::Nothing);
        Step::Fetch(next.clone())
    }

    /// A try failed: again later, twice at most; then it waits for "Retry".
    fn missed(&self, id: &str, why: &str) {
        let pace = &self.pace;
        self.patch(id, |s| {
            s.tries += 1;
            s.progress = 0.0;
            if s.tries > RETRIES {
                s.state = State::Failed;
                s.error = why.to_owned();
                s.not_before = None;
            } else {
                s.state = State::Queued;
                s.error.clear();
                s.not_before = Some(Instant::now() + pace.backoff[(s.tries as usize - 1).min(pace.backoff.len() - 1)]);
            }
        });
        eprintln!("Offline: {id} did not download: {why}");
        self.keep();
        self.tell();
    }

    /// It cannot be had: failed at once, "Retry" is all that is left.
    fn failed(&self, id: &str, why: &str) {
        self.patch(id, |s| {
            s.state = State::Failed;
            s.tries = RETRIES + 1;
            s.progress = 0.0;
            s.error = why.to_owned();
            s.not_before = None;
        });
        eprintln!("Offline: {id} failed: {why}");
        self.keep();
        self.tell();
    }

    /// YouTube pushed back: this one failed, and nothing more is asked for hours.
    fn pushed_back(&self, id: &str) {
        self.hold(Some(self.pace.held));
        self.failed(id, "YouTube wants to check that this is not a robot. Downloads are paused for a while");
        crate::devlog::line("watch", "offline: YouTube pushed back, the queue stops");
    }

    fn fetch(&self, saved: Saved) {
        let id = saved.clip.id.clone();
        let found = match self.finder.find(&id, saved.height, saved.tries > 0) {
            Ok(found) => found,
            Err(_) if !self.listed(&id) => return,
            Err(Miss::Blocked) => return self.pushed_back(&id),
            Err(Miss::Never(why)) => return self.failed(&id, &why),
            Err(Miss::Later(why)) => return self.missed(&id, &why),
        };
        // (Removed, or the connection changed, while it was looked up.)
        if !self.listed(&id) || self.stopped() || (self.link)() != Link::Up {
            return;
        }
        self.keep_beside(&saved, &found);
        self.patch(&id, |s| {
            s.state = State::Downloading;
            s.height = found.height;
            s.error.clear();
        });
        self.keep();
        self.tell();

        // The sound first (it is small), then the picture: one file at a time.
        let sizes = (found.audio.as_ref().and_then(|a| a.size), found.video.size);
        let share = match sizes {
            (Some(audio), Some(video)) if audio + video > 0 => audio as f64 / (audio + video) as f64,
            _ if found.audio.is_some() => 0.08,
            _ => 0.0,
        };
        let parts = [(self.audio.clone(), found.audio.clone(), 0.0, share), (self.video.clone(), Some(found.video.clone()), share, 1.0 - share)];
        for (cache, source, from, span) in parts {
            let Some(source) = source else { continue };
            match self.pull(&cache, &id, source, from, span) {
                Pull::Done => {}
                Pull::Stopped => return,
                Pull::Removed => return self.delete_files(&id),
                Pull::Held => {
                    // Not a failed try: it goes on from what it has when the connection allows.
                    self.patch(&id, |s| s.state = State::Queued);
                    self.keep();
                    return self.tell();
                }
                Pull::Failed(audio_cache::Error::Blocked(_)) => return self.pushed_back(&id),
                Pull::Failed(audio_cache::Error::Expired) => return self.missed(&id, "The download's link ran out"),
                Pull::Failed(error) => {
                    let said = error.to_string();
                    let dropped = ["sending request", "connect", "timed out", "dns", "a piece came short", "pieces missing"].iter().any(|mark| said.contains(mark));
                    return self.missed(&id, if dropped { "The connection dropped" } else { "The download failed" });
                }
            }
        }
        let bytes = self.video.bytes_of(&id).unwrap_or(0) + self.audio.bytes_of(&id).unwrap_or(0);
        self.patch(&id, |s| {
            s.state = State::Done;
            s.progress = 1.0;
            s.bytes = bytes;
            s.tries = 0;
            s.error.clear();
            s.not_before = None;
        });
        eprintln!("Offline: {id} saved ({}, {}p)", size_text(bytes), found.height);
        *locked(&self.rest_until) = Some(Instant::now() + audio_cache::between(self.pace.gap, self.pace.gap_most));
        self.keep();
        self.tell();
    }

    /// Fetches one file of a video, telling how far it is (`from` to
    /// `from + span` of the whole).
    fn pull(&self, cache: &Arc<AudioCache>, id: &str, source: Source, from: f64, span: f64) -> Pull {
        let state = match cache.fetch(id, source, Priority::Background) {
            Ok(state) => state,
            Err(error) => return Pull::Failed(error),
        };
        let ended = |cache: &AudioCache| {
            // (What came is written down before the files are touched, or the app is left.)
            let began = Instant::now();
            while cache.fetching(id) && began.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(self.pace.poll.min(Duration::from_millis(50)));
            }
        };
        let mut looked = Instant::now();
        let mut shown = -1.0;
        loop {
            let now = state.borrow().clone();
            match now {
                audio_cache::State::Done(_) => return Pull::Done,
                audio_cache::State::Failed(error) => return Pull::Failed(error),
                audio_cache::State::Running { done, total } if total > 0 => {
                    let progress = from + span * done as f64 / total as f64;
                    if progress - shown >= 0.01 {
                        shown = progress;
                        self.patch(id, |s| s.progress = progress);
                        self.tell();
                    }
                }
                audio_cache::State::Running { .. } => {}
            }
            if self.stopped() {
                cache.cancel(id);
                ended(cache);
                return Pull::Stopped;
            }
            if !self.listed(id) {
                cache.cancel(id);
                ended(cache);
                return Pull::Removed;
            }
            if looked.elapsed() >= self.pace.link {
                looked = Instant::now();
                if (self.link)() != Link::Up {
                    cache.cancel(id);
                    ended(cache);
                    return Pull::Held;
                }
            }
            std::thread::sleep(self.pace.poll);
        }
    }

    /// What the video needs to play without a network, kept before its
    /// download begins: its picture, one caption track, the marked parts.
    fn keep_beside(&self, saved: &Saved, found: &Found) {
        let id = &saved.clip.id;
        let mut meta = found.meta.clone();
        let system = std::env::var("LC_ALL").or_else(|_| std::env::var("LC_MESSAGES")).or_else(|_| std::env::var("LANG")).unwrap_or_default();
        meta.caption = None;
        if let Some(track) = pick_caption(&found.captions, &saved.lang, &system) {
            let subs = self.subs_path(id);
            if subs.exists() || self.small(&track.url, &found.user_agent).is_some_and(|text| write_whole(&subs, &text)) {
                meta.caption = Some(CaptionView { url: String::new(), ..track.clone() });
            }
        }
        if self.sponsor.load(Ordering::Relaxed) {
            meta.segments = self.finder.segments(id);
        }
        let thumb = self.thumb_path(id);
        if !thumb.exists() && !saved.clip.thumb.is_empty() {
            if let Some(picture) = self.small(&saved.clip.thumb, "") {
                write_whole(&thumb, &picture);
            }
        }
        if let Ok(text) = serde_json::to_vec(&meta) {
            write_whole(&self.meta_path(id), &text);
        }
    }

    /// A small file (a picture, a caption track): from this disk or over HTTP.
    fn small(&self, from: &str, user_agent: &str) -> Option<Vec<u8>> {
        if let Some(path) = from.strip_prefix("file://").or_else(|| from.starts_with('/').then_some(from)) {
            return std::fs::read(path).ok().filter(|bytes| bytes.len() <= SMALL_LIMIT);
        }
        if !from.starts_with("http") {
            return None;
        }
        let (from, user_agent) = (from.to_owned(), user_agent.to_owned());
        let asked = self.handle.spawn(async move {
            let client = reqwest::Client::builder().timeout(SMALL_TIMEOUT).build().ok()?;
            let mut request = client.get(&from);
            if !user_agent.is_empty() {
                request = request.header(reqwest::header::USER_AGENT, user_agent);
            }
            let answer = request.send().await.ok()?;
            if !answer.status().is_success() {
                return None;
            }
            let bytes = answer.bytes().await.ok()?;
            (bytes.len() <= SMALL_LIMIT).then(|| bytes.to_vec())
        });
        self.handle.block_on(asked).ok().flatten()
    }
}

fn write_whole(path: &Path, bytes: &[u8]) -> bool {
    let partial = path.with_extension("part");
    path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&partial, bytes)).and_then(|()| std::fs::rename(&partial, path)).is_ok()
}

pub mod folder_server {
    //! A tiny HTTP/1.1 server with ranges over the files of one folder, on
    //! this machine only: what the made-up videos (`KQ_WATCH_DEMO`) are
    //! downloaded from, and the downloads' tests.

    use std::io::{Read, Seek, SeekFrom, Write};
    use std::net::{TcpListener, TcpStream};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::time::Duration;

    #[derive(Default)]
    pub struct Knobs {
        /// Every answer waits this long (so a download can be looked at).
        pub delay_ms: AtomicU64,
        /// Answer everything with this status instead (0: serve).
        pub status: AtomicUsize,
        /// From this request on, see `status` (counted from 0)...
        pub refuse_from: AtomicUsize,
        /// ...up to this one, which is served again (0: every one after).
        pub refuse_until: AtomicUsize,
        pub requests: AtomicUsize,
    }

    pub struct Server {
        /// `http://127.0.0.1:PORT/`; a file is at its name under it.
        pub base: String,
        pub knobs: Arc<Knobs>,
    }

    pub fn serve(dir: PathBuf) -> std::io::Result<Server> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let base = format!("http://{}/", listener.local_addr()?);
        let knobs = Arc::new(Knobs::default());
        let shared = knobs.clone();
        std::thread::Builder::new().name("kq-folder-server".into()).spawn(move || {
            for stream in listener.incoming().flatten() {
                let (dir, knobs) = (dir.clone(), shared.clone());
                let _ = std::thread::Builder::new().name("kq-folder-conn".into()).spawn(move || {
                    let _ = connection(stream, &dir, &knobs);
                });
            }
        })?;
        Ok(Server { base, knobs })
    }

    fn connection(mut stream: TcpStream, dir: &Path, knobs: &Knobs) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        let mut pending = Vec::new();
        loop {
            let mut chunk = [0u8; 2048];
            let head = loop {
                if let Some(end) = pending.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pending.drain(..end + 4).collect::<Vec<u8>>();
                }
                let count = stream.read(&mut chunk)?;
                if count == 0 {
                    return Ok(());
                }
                pending.extend_from_slice(&chunk[..count]);
            };
            let text = String::from_utf8_lossy(&head).into_owned();
            let number = knobs.requests.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(knobs.delay_ms.load(Ordering::SeqCst)));
            let name = text.split_whitespace().nth(1).unwrap_or("").trim_start_matches('/').to_owned();
            // (Only a file of the folder itself, by its plain name.)
            let plain = !name.is_empty() && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
            let until = knobs.refuse_until.load(Ordering::SeqCst);
            let refused = Some(knobs.status.load(Ordering::SeqCst))
                .filter(|status| *status > 0 && number >= knobs.refuse_from.load(Ordering::SeqCst) && (until == 0 || number < until));
            let file = if plain && refused.is_none() { std::fs::File::open(dir.join(&name)).ok() } else { None };
            let Some(mut file) = file else {
                let status = refused.unwrap_or(404);
                stream.write_all(format!("HTTP/1.1 {status} No\r\nContent-Length: 0\r\n\r\n").as_bytes())?;
                continue;
            };
            let size = file.metadata()?.len();
            let range = text
                .lines()
                .find_map(|line| line.to_ascii_lowercase().strip_prefix("range:").map(|value| value.trim().to_owned()))
                .and_then(|value| value.strip_prefix("bytes=").map(str::to_owned))
                .and_then(|range| {
                    let (from, to) = range.split_once('-')?;
                    Some((from.parse::<u64>().ok()?, to.parse::<u64>().unwrap_or(u64::MAX)))
                });
            let (from, to) = match range {
                Some((from, to)) if size > 0 && from < size => (from, to.min(size - 1)),
                Some(_) => {
                    stream.write_all(b"HTTP/1.1 416 No\r\nContent-Length: 0\r\n\r\n")?;
                    continue;
                }
                None => (0, size.saturating_sub(1)),
            };
            let length = if size == 0 { 0 } else { to - from + 1 };
            let head = match range {
                Some(_) => format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{size}\r\nContent-Length: {length}\r\n\r\n"),
                None => format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n"),
            };
            stream.write_all(head.as_bytes())?;
            file.seek(SeekFrom::Start(from))?;
            std::io::copy(&mut file.take(length), &mut stream)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::audio_cache::test_server::pattern;

    /// A made-up YouTube: one video's two files in a folder, served locally.
    struct Rig {
        dir: PathBuf,
        server: folder_server::Server,
        link: Arc<Mutex<Link>>,
        finds: Arc<AtomicUsize>,
        miss: Arc<Mutex<Option<Miss>>>,
    }

    struct Local {
        base: String,
        finds: Arc<AtomicUsize>,
        miss: Arc<Mutex<Option<Miss>>>,
    }

    impl Finder for Local {
        fn find(&self, id: &str, height: u32, _fresh: bool) -> Result<Found, Miss> {
            self.finds.fetch_add(1, Ordering::SeqCst);
            if let Some(miss) = locked(&self.miss).clone() {
                return Err(miss);
            }
            let source = |name: &str, ext: &str| Source { url: format!("{}{name}", self.base), headers: Vec::new(), size: None, ext: ext.to_owned(), key: name.to_owned() };
            Ok(Found {
                video: source("picture.mp4", "mp4"),
                audio: Some(source("sound.m4a", "m4a")),
                height: height.min(720),
                user_agent: String::new(),
                meta: Meta {
                    title: format!("Video {id}"),
                    channel: "A channel".to_owned(),
                    description: "0:00 Intro\n1:00 The rest".to_owned(),
                    seconds: 120.0,
                    chapters: vec![Chapter { name: "Intro".to_owned(), start: 0.0 }, Chapter { name: "The rest".to_owned(), start: 60.0 }],
                    ..Meta::default()
                },
                captions: vec![
                    CaptionView { url: format!("{}en.vtt", self.base), lang: "en".to_owned(), name: "English".to_owned(), auto: false },
                    CaptionView { url: format!("{}fr.vtt", self.base), lang: "fr".to_owned(), name: "French".to_owned(), auto: false },
                ],
            })
        }

        fn segments(&self, _id: &str) -> Vec<Segment> {
            vec![Segment { start: 10.0, end: 20.0, category: "sponsor".to_owned() }]
        }
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kq-offline-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let files = dir.join("served");
            std::fs::create_dir_all(&files).unwrap();
            // (Three pieces and a bit of picture, a bit of sound.)
            std::fs::write(files.join("picture.mp4"), pattern(3 * (1 << 20) + 4321)).unwrap();
            std::fs::write(files.join("sound.m4a"), pattern(70_000)).unwrap();
            std::fs::write(files.join("en.vtt"), "WEBVTT\n\n00:00.000 --> 00:02.000\nHello\n").unwrap();
            std::fs::write(files.join("fr.vtt"), "WEBVTT\n\n00:00.000 --> 00:02.000\nBonjour\n").unwrap();
            std::fs::write(files.join("card.jpg"), pattern(900)).unwrap();
            let server = folder_server::serve(files).unwrap();
            Self { dir, server, link: Arc::new(Mutex::new(Link::Up)), finds: Arc::default(), miss: Arc::default() }
        }

        fn open(&self) -> Offline {
            let link = self.link.clone();
            let finder = Local { base: self.server.base.clone(), finds: self.finds.clone(), miss: self.miss.clone() };
            Offline::open(self.dir.join("offline"), Arc::new(finder), move || *locked(&link), Pace::fast()).unwrap()
        }

        fn clip(&self, id: &str) -> Clip {
            Clip { id: id.to_owned(), title: format!("Video {id}"), channel: "A channel".to_owned(), thumb: format!("{}card.jpg", self.server.base), seconds: 120.0, ..Clip::default() }
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < Duration::from_secs(20), "waited too long for: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn state(offline: &Offline, id: &str) -> Option<State> {
        offline.get(id).map(|s| s.state)
    }

    #[test]
    fn a_saved_video_is_two_whole_files_and_what_it_plays_with() {
        let rig = Rig::new("whole");
        let offline = rig.open();
        assert_eq!(offline.save(&rig.clip("abc"), 720, 0, "fr").unwrap(), "Saving offline");
        assert!(offline.save(&rig.clip("abc"), 720, 0, "").is_err(), "not twice");
        until("the download", || state(&offline, "abc") == Some(State::Done));

        let play = offline.play("abc").expect("it plays from its files");
        assert!(play.offline && play.height == 720 && play.heights == [720]);
        assert_eq!(std::fs::read(&play.video).unwrap(), pattern(3 * (1 << 20) + 4321));
        assert_eq!(std::fs::read(&play.audio).unwrap(), pattern(70_000));
        assert!(play.video.ends_with("/v/abc.mp4") && play.audio.ends_with("/a/abc.m4a"));
        // The language asked for, its text on this disk.
        assert_eq!(play.captions.len(), 1);
        assert_eq!(play.captions[0].lang, "fr");
        assert!(std::fs::read_to_string(&play.captions[0].url).unwrap().contains("Bonjour"));
        let meta = offline.meta("abc").unwrap();
        assert_eq!(meta.chapters.len(), 2);
        assert_eq!(meta.segments.len(), 1);
        assert!(offline.thumb("abc").is_some_and(|thumb| thumb.starts_with("file://")));
        let saved = offline.get("abc").unwrap();
        assert_eq!(saved.bytes, 3 * (1 << 20) + 4321 + 70_000);
        assert_eq!(offline.bytes(), saved.bytes);
        assert_eq!(offline.line(&saved), "On this computer · 3 MB · 720p");

        // Nothing partial is left, and no link to a stream was written down.
        let folder = offline.folder().to_owned();
        for kept in ["index.json", "meta/abc.json"] {
            let text = std::fs::read_to_string(folder.join(kept)).unwrap();
            assert!(!text.contains("picture.mp4") && !text.contains("sound.m4a") && !text.contains(".vtt"), "{kept} names a stream: {text}");
        }
        let parts: Vec<_> = ["v", "a"].iter().flat_map(|d| std::fs::read_dir(folder.join(d)).unwrap().flatten()).filter(|e| e.file_name().to_string_lossy().contains(".part")).collect();
        assert!(parts.is_empty());

        // The next start finds it there.
        drop(offline);
        let again = rig.open();
        assert!(again.has("abc"));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 1, "nothing was looked up again");
    }

    #[test]
    fn one_video_at_a_time_in_the_order_they_were_saved() {
        let rig = Rig::new("order");
        rig.server.knobs.delay_ms.store(40, Ordering::SeqCst);
        let offline = rig.open();
        for id in ["one", "two", "three"] {
            offline.save(&rig.clip(id), 0, 0, "").unwrap();
            // (Saved a second apart, as a hand would.)
            offline.shared.patch(id, |s| s.at = ["one", "two", "three"].iter().position(|other| *other == id).unwrap() as u64);
        }
        let mut most = 0;
        let mut order = Vec::new();
        until("all three", || {
            let list = offline.list();
            most = most.max(list.iter().filter(|s| s.state == State::Downloading).count());
            for saved in &list {
                if saved.state == State::Done && !order.contains(&saved.clip.id) {
                    order.push(saved.clip.id.clone());
                }
            }
            order.len() == 3
        });
        assert_eq!(most, 1);
        assert_eq!(order, ["one", "two", "three"]);
    }

    #[test]
    fn nothing_downloads_on_a_metered_connection_and_one_under_way_stops() {
        let rig = Rig::new("metered");
        *locked(&rig.link) = Link::Metered;
        let offline = rig.open();
        assert_eq!(offline.save(&rig.clip("abc"), 0, 0, "").unwrap(), "Saved. Downloads when the connection is not metered");
        until("the queue to look", || offline.waiting() == Waiting::Metered);
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 0, "nothing was asked of YouTube");
        assert_eq!(rig.server.knobs.requests.load(Ordering::SeqCst), 0);
        assert_eq!(offline.line(&offline.get("abc").unwrap()), "Waiting for an unmetered connection");

        // It begins once the connection allows, and stops when it no longer does.
        rig.server.knobs.delay_ms.store(150, Ordering::SeqCst);
        *locked(&rig.link) = Link::Up;
        until("the download to begin", || offline.get("abc").is_some_and(|s| s.state == State::Downloading && s.progress > 0.0));
        *locked(&rig.link) = Link::Metered;
        until("the download to stop", || state(&offline, "abc") == Some(State::Queued) && offline.waiting() == Waiting::Metered);
        assert_eq!(offline.get("abc").unwrap().tries, 0, "not a failed try");
        let asked = rig.server.knobs.requests.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(rig.server.knobs.requests.load(Ordering::SeqCst), asked, "nothing more was fetched");

        // And goes on from what it has.
        rig.server.knobs.delay_ms.store(0, Ordering::SeqCst);
        *locked(&rig.link) = Link::Up;
        until("the rest", || state(&offline, "abc") == Some(State::Done));
        assert_eq!(std::fs::read(offline.play("abc").unwrap().video).unwrap(), pattern(3 * (1 << 20) + 4321));
    }

    #[test]
    fn a_partial_file_is_gone_on_with_after_a_restart() {
        let rig = Rig::new("resume");
        rig.server.knobs.delay_ms.store(120, Ordering::SeqCst);
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        // (The sound is in, and a piece of the picture.)
        until("some of it", || offline.get("abc").is_some_and(|s| s.state == State::Downloading && s.progress > 0.3));
        drop(offline);
        std::thread::sleep(Duration::from_millis(400));
        let folder = rig.dir.join("offline");
        assert!(folder.join("v/abc.mp4.part").exists() && folder.join("v/abc.mp4.part.map").exists(), "what came is kept");
        assert!(std::fs::read_to_string(folder.join("index.json")).unwrap().contains("\"downloading\""));

        rig.server.knobs.delay_ms.store(0, Ordering::SeqCst);
        let before = rig.server.knobs.requests.load(Ordering::SeqCst);
        let again = rig.open();
        assert_eq!(state(&again, "abc"), Some(State::Queued));
        until("the rest", || state(&again, "abc") == Some(State::Done));
        assert_eq!(std::fs::read(again.play("abc").unwrap().video).unwrap(), pattern(3 * (1 << 20) + 4321));
        // The size, and the pieces that were missing: not the whole file again.
        let pieces = rig.server.knobs.requests.load(Ordering::SeqCst) - before;
        assert!(pieces <= 4, "{pieces} requests for the rest");
    }

    #[test]
    fn a_failed_download_is_tried_twice_more_then_waits_for_retry() {
        let rig = Rig::new("retry");
        *locked(&rig.miss) = Some(Miss::Later("YouTube gave no stream".to_owned()));
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("it to give up", || state(&offline, "abc") == Some(State::Failed));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 3, "one try and two more");
        let saved = offline.get("abc").unwrap();
        assert_eq!(saved.error, "YouTube gave no stream");
        assert_eq!(offline.line(&saved), "YouTube gave no stream");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 3, "and then nothing by itself");

        *locked(&rig.miss) = None;
        offline.retry("abc");
        until("the retry", || state(&offline, "abc") == Some(State::Done));
    }

    #[test]
    fn a_link_that_ran_out_is_looked_up_again() {
        let rig = Rig::new("expired");
        // The picture's first answer is refused, as a link that ran out is
        // (after the caption, the card's picture, and the sound's two).
        rig.server.knobs.status.store(403, Ordering::SeqCst);
        rig.server.knobs.refuse_from.store(4, Ordering::SeqCst);
        rig.server.knobs.refuse_until.store(5, Ordering::SeqCst);
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("the download", || state(&offline, "abc") == Some(State::Done));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 2, "one more lookup, for new links");
        assert_eq!(offline.get("abc").unwrap().tries, 0);
    }

    #[test]
    fn a_bot_check_stops_everything_at_once() {
        let rig = Rig::new("bot");
        *locked(&rig.miss) = Some(Miss::Blocked);
        let offline = rig.open();
        offline.save(&rig.clip("one"), 0, 0, "").unwrap();
        offline.save(&rig.clip("two"), 0, 0, "").unwrap();
        until("the first to fail", || offline.list().iter().any(|s| s.state == State::Failed));
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 1, "one lookup, no retry, and the other is not asked for");
        assert_eq!(offline.waiting(), Waiting::Held);
        let (failed, waits): (Vec<Saved>, Vec<Saved>) = offline.list().into_iter().partition(|s| s.state == State::Failed);
        assert!(failed[0].error.contains("not a robot"));
        assert_eq!(offline.line(&waits[0]), "Paused: YouTube asked for a check");
        assert_eq!(rig.server.knobs.requests.load(Ordering::SeqCst), 0);
        // Closing the app is no way around it: the pause is still on after a restart...
        drop(offline);
        let offline = rig.open();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!((offline.waiting(), rig.finds.load(Ordering::SeqCst)), (Waiting::Held, 1));
        // ...until Retry is pressed.
        *locked(&rig.miss) = None;
        offline.retry(&failed[0].clip.id);
        until("both to come", || offline.list().iter().all(|s| s.state == State::Done));

        // Too many requests from the files' server is the same push back.
        let rig = Rig::new("bot-429");
        rig.server.knobs.status.store(429, Ordering::SeqCst);
        let offline = rig.open();
        offline.save(&rig.clip("one"), 0, 0, "").unwrap();
        until("it to fail", || state(&offline, "one") == Some(State::Failed));
        assert_eq!(offline.get("one").unwrap().tries, RETRIES + 1);
        assert_eq!(rig.finds.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn what_cannot_be_saved_says_so_and_is_not_tried_again() {
        let rig = Rig::new("never");
        *locked(&rig.miss) = Some(Miss::Never("This video is private.".to_owned()));
        let offline = rig.open();
        let live = Clip { live: true, ..rig.clip("live") };
        assert_eq!(offline.save(&live, 0, 0, "").unwrap_err(), "Live videos cannot be saved");
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("it to fail", || state(&offline, "abc") == Some(State::Failed));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 1);
        assert_eq!(offline.get("abc").unwrap().error, "This video is private.");
    }

    #[test]
    fn removing_deletes_the_files_and_a_download_under_way() {
        let rig = Rig::new("remove");
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("the download", || state(&offline, "abc") == Some(State::Done));
        let folder = offline.folder().to_owned();
        assert!(offline.remove("abc") && !offline.remove("abc"));
        for gone in ["v/abc.mp4", "a/abc.m4a", "meta/abc.json", "thumb/abc.jpg", "subs/abc.vtt"] {
            assert!(!folder.join(gone).exists(), "{gone} is still there");
        }
        assert!(offline.play("abc").is_none() && offline.bytes() == 0);

        // "Cancel download": what came goes too.
        rig.server.knobs.delay_ms.store(120, Ordering::SeqCst);
        offline.save(&rig.clip("def"), 0, 0, "").unwrap();
        until("some of it", || offline.get("def").is_some_and(|s| s.state == State::Downloading && s.progress > 0.2));
        offline.remove("def");
        until("the files to go", || std::fs::read_dir(folder.join("v")).unwrap().count() == 0 && std::fs::read_dir(folder.join("a")).unwrap().count() == 0);
        assert!(offline.list().is_empty());
    }

    #[test]
    fn the_limit_blocks_new_saves_and_deletes_nothing() {
        let rig = Rig::new("limit");
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("the download", || state(&offline, "abc") == Some(State::Done));
        assert_eq!(offline.save(&rig.clip("def"), 0, 1_000_000, "").unwrap_err(), "Offline videos are at their 1 MB limit");
        assert!(offline.has("abc"));
        // Watched ones can be cleared out.
        assert_eq!(offline.remove_watched(|id| id == "zzz"), 0);
        assert_eq!(offline.remove_watched(|id| id == "abc"), 1);
        assert!(offline.save(&rig.clip("def"), 0, 1_000_000, "").is_ok());
    }

    #[test]
    fn a_file_deleted_by_hand_is_said_at_the_next_start() {
        let rig = Rig::new("gone");
        let offline = rig.open();
        offline.save(&rig.clip("abc"), 0, 0, "").unwrap();
        until("the download", || state(&offline, "abc") == Some(State::Done));
        let video = offline.play("abc").unwrap().video;
        drop(offline);
        std::fs::remove_file(video).unwrap();
        let again = rig.open();
        let saved = again.get("abc").unwrap();
        assert_eq!((saved.state, saved.error.as_str()), (State::Failed, "No longer on this computer"));
        assert!(again.play("abc").is_none());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(rig.finds.load(Ordering::SeqCst), 1, "it is not fetched again by itself");
    }

    #[test]
    fn the_caption_kept_is_the_language_in_use_then_the_one_spoken() {
        let track = |lang: &str, auto: bool| CaptionView { url: String::new(), lang: lang.to_owned(), name: lang.to_owned(), auto };
        let all = [track("en", true), track("de", false), track("fr", false), track("en-GB", false)];
        let pick = |wanted: &str, system: &str| pick_caption(&all, wanted, system).map(|c| (c.lang.as_str(), c.auto));
        assert_eq!(pick("fr", "de_DE.UTF-8"), Some(("fr", false)));
        // Nothing asked for: the language it is spoken in, by a person's hand before the machine's.
        assert_eq!(pick("", "de_DE.UTF-8"), Some(("en-GB", false)));
        assert_eq!(pick("ja", ""), Some(("en-GB", false)));
        assert_eq!(pick_caption(&all[1..3], "", "fr_FR.UTF-8").map(|c| c.lang.as_str()), Some("fr"));
        assert_eq!(pick_caption(&all[1..2], "", "C").map(|c| c.lang.as_str()), Some("de"));
        assert!(pick_caption(&[], "en", "en").is_none());
    }

    #[test]
    fn sizes_read_as_a_person_says_them() {
        assert_eq!(size_text(0), "");
        assert_eq!(size_text(40_000), "1 MB");
        assert_eq!(size_text(84_400_000), "84 MB");
        assert_eq!(size_text(1_240_000_000), "1.2 GB");
    }
}
