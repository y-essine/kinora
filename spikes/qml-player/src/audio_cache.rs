//! One download per song: a disk cache of whole audio files.
//!
//! A file is fetched with parallel range requests (1 MiB pieces, six at a
//! time for the track being heard, two behind it for what is only coming up)
//! into `<id>.<ext>.part`, with a small `.part.map` beside it that says which
//! pieces are in. When every piece is there the file is synced and renamed to
//! `<id>.<ext>`: a file without `.part` is always whole. A partial file of the
//! same stream (same size and format) is resumed; any other is thrown away.
//!
//! Everything that reads a song (the deck, the beats, the waveform, the
//! sections) opens the file this gives, so a song is downloaded at most once.
//! The folder is kept under a size limit by dropping the least recently used
//! files; what is being played or fetched is never dropped.
//!
//! On a metered connection nothing is fetched at all: [`AudioCache::fetch`]
//! refuses, and the caller streams what is played.
//!
//! # Pinned songs (the liked songs that play offline)
//!
//! A song can be *pinned* ([`AudioCache::set_pinned`]): its file is never
//! dropped by the size limit and does not count towards it, and when it is
//! not on disk it is fetched in the background ([`AudioCache::start_downloads`]):
//! one song at a time, in the order of the pins, behind everything that is
//! played or coming up ([`Priority::Background`]), and only on a connection
//! that does not count its data unless [`AudioCache::set_pinned_on_metered`]
//! says otherwise. The pins are kept in `.pinned.json` in the folder, so they
//! hold from the first moment of the next run. Unpinning only hands the file
//! back to the size limit; [`AudioCache::remove_pinned`] deletes the files.
//!
//! Links and headers are only used here, never logged or put in an error.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};

/// The size of one range request.
pub const CHUNK: u64 = 1 << 20;
/// Requests in flight for a track that is heard (or about to be).
const STREAMS_NOW: usize = 6;
/// ...and for one that is only coming up.
const STREAMS_LATER: usize = 2;
/// ...and for a pinned song fetched in the background.
const STREAMS_BACKGROUND: usize = 2;
/// The pins, kept in the folder. (The leading dot keeps it from being read as a song.)
const PINNED_FILE: &str = ".pinned.json";
/// A piece is tried this many times before the download gives up.
const TRIES: u32 = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
/// Partial files older than this are not worth resuming.
const STALE_PART: Duration = Duration::from_secs(3 * 24 * 3600);
/// The default size limit: 2 GB.
pub const DEFAULT_LIMIT: u64 = 2_000_000_000;
/// How often a use is written to the file's modification time.
const TOUCH_EVERY: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    /// Heard now or next: all the streams it can use.
    Now,
    /// Coming up: two streams, and none while something is heard that is
    /// not whole yet.
    Later,
    /// A pinned song, for some day: two streams, and none while anything
    /// heard or coming up is being fetched. Not stopped by
    /// [`AudioCache::cancel_later_except`], and fetched on a metered
    /// connection too (the download queue decides that itself).
    Background,
}

impl Priority {
    /// 0 is the most urgent.
    fn rank(self) -> u8 {
        match self {
            Self::Now => 0,
            Self::Later => 1,
            Self::Background => 2,
        }
    }

    fn of(rank: u8) -> Self {
        match rank {
            0 => Self::Now,
            1 => Self::Later,
            _ => Self::Background,
        }
    }

    fn streams(self) -> usize {
        let full = match self {
            Self::Now => STREAMS_NOW,
            Self::Later => STREAMS_LATER,
            Self::Background => STREAMS_BACKGROUND,
        };
        // (Light: half as many requests at once, so a weak machine keeps up.)
        if crate::perf::light() { (full / 2).max(1) } else { full }
    }
}

/// Where a song comes from.
#[derive(Clone)]
pub struct Source {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The file's size, when known (else the first answer says).
    pub size: Option<u64>,
    /// `webm`, `m4a`...
    pub ext: String,
    /// Names the stream (the format): a partial file is only resumed for the
    /// same key and size.
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The connection counts its data: nothing is fetched.
    Metered,
    /// The link no longer works (403, 404, 410): resolve the song again.
    Expired,
    Cancelled,
    /// The server pushed back (a bot or sign-in check, too many requests):
    /// the background queue stops for hours.
    Blocked(String),
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Metered => f.write_str("metered connection"),
            Self::Expired => f.write_str("the link expired"),
            Self::Cancelled => f.write_str("cancelled"),
            Self::Blocked(why) => write!(f, "held back: {why}"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// `done` of `total` pieces are in.
    Running { done: usize, total: usize },
    Done(PathBuf),
    Failed(Error),
}

struct Complete {
    path: PathBuf,
    size: u64,
    /// When it was last used (the file's own time at first).
    used: SystemTime,
    /// What the file's modification time says.
    persisted: SystemTime,
}

struct Job {
    priority: AtomicU8,
    cancel: AtomicBool,
    state: watch::Sender<State>,
}

impl Job {
    fn priority(&self) -> Priority {
        Priority::of(self.priority.load(Ordering::Relaxed))
    }

    /// Takes `priority` when it is more urgent than what the job has.
    fn raise(&self, priority: Priority) {
        self.priority.fetch_min(priority.rank(), Ordering::Relaxed);
    }
}

/// The pinned songs and their download queue.
#[derive(Default)]
struct Pins {
    /// In the order they are fetched.
    order: Vec<String>,
    set: HashSet<String>,
    /// Pinned songs are fetched on a metered connection too.
    on_metered: bool,
    /// Songs that could not be fetched: how often, and when to try again.
    failed: HashMap<String, (u32, Instant)>,
    /// The song the queue is fetching.
    active: Option<String>,
    /// Why the queue waits, if it does.
    held: Option<Held>,
    /// The queue was started (once).
    started: bool,
    /// The server pushed back: nothing is fetched in the background until
    /// then (Unix seconds; kept, so a restart does not try sooner).
    blocked_until: u64,
}

/// What `.pinned.json` says.
#[derive(Default, Serialize, Deserialize)]
struct PinnedFile {
    #[serde(default)]
    ids: Vec<String>,
    #[serde(default)]
    on_metered: bool,
    #[serde(default)]
    blocked_until: u64,
}

/// The connection, as the download queue of the pinned songs needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// Does not count its data (Wi-Fi).
    Free,
    /// Counts its data (cellular, a phone's hotspot).
    Metered,
    Offline,
}

/// Why the download queue waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    Offline,
    /// The connection counts its data, and the pins are not fetched on such.
    Metered,
    /// The server pushed back (a bot or sign-in check, too many requests):
    /// the queue waits for hours.
    Blocked,
}

/// How the download queue of the pinned songs is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Downloads {
    /// How many songs are pinned.
    pub pinned: usize,
    /// The pinned songs that are whole on disk, in the order of the pins.
    pub on_disk: Vec<String>,
    /// The size of those files, in bytes.
    pub bytes: u64,
    /// The song being fetched: its id and how many of its pieces are in.
    pub active: Option<(String, usize, usize)>,
    pub held: Option<Held>,
    /// Songs that could not be fetched and wait for another try.
    pub failed: usize,
}

type Answer<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// What the download queue of the pinned songs needs from its owner.
pub trait PinSource: Send + Sync + 'static {
    /// Where a song is fetched from (resolves its stream).
    fn locate(&self, id: String) -> Answer<Result<Source, Error>>;
    /// The connection now. May take a moment: it is asked off the runtime.
    fn link(&self) -> Link;
    /// A pinned song was fetched (its file), or could not be.
    fn ended(&self, _id: &str, _outcome: &Result<PathBuf, Error>) {}
}

/// The download queue's waits.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// Between two songs, at least: the queue is in no hurry, and a server is not hammered.
    pub gap: Duration,
    /// ...and at most: each pause is somewhere between the two, never the same twice in a row.
    pub gap_most: Duration,
    /// How long the queue stops once the server pushed back.
    pub blocked: Duration,
    /// How often a held queue looks at the connection again.
    pub held: Duration,
    /// How often it looks whether what is played has been fetched.
    pub busy: Duration,
    /// A song that failed is tried again after this, four times as long
    /// after each further failure, up to `retry_most`.
    pub retry: Duration,
    pub retry_most: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            gap: Duration::from_secs(20),
            gap_most: Duration::from_secs(60),
            blocked: Duration::from_secs(6 * 3600),
            held: Duration::from_secs(20),
            busy: Duration::from_millis(500),
            retry: Duration::from_secs(30),
            retry_most: Duration::from_secs(3600),
        }
    }
}

#[derive(Default)]
struct Inner {
    complete: HashMap<String, Complete>,
    jobs: HashMap<String, Arc<Job>>,
    /// Never dropped by the size limit.
    protected: HashSet<String>,
    pins: Pins,
}

pub struct AudioCache {
    dir: PathBuf,
    limit: u64,
    handle: Handle,
    metered: Box<dyn Fn() -> bool + Send + Sync>,
    client: OnceLock<reqwest::Client>,
    inner: Mutex<Inner>,
    /// Wakes the download queue of the pinned songs.
    wake: Notify,
}

/// What the `.part.map` file says.
#[derive(Serialize, Deserialize)]
struct PartMap {
    size: u64,
    chunk: u64,
    key: String,
    done: Vec<u32>,
}

/// A pause somewhere between `least` and `most`, different each time.
pub(crate) fn between(least: Duration, most: Duration) -> Duration {
    use std::hash::{BuildHasher, Hasher};
    let spread = most.saturating_sub(least).as_millis() as u64;
    if spread == 0 {
        return least;
    }
    // (std's per-process random keys, and the clock: no generator to carry.)
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u128(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()));
    least + Duration::from_millis(hasher.finish() % (spread + 1))
}

/// Whether what a server or a lookup said is it pushing back: a bot or
/// sign-in check, or too many requests.
pub fn pushed_back(said: &str) -> bool {
    let said = said.to_lowercase();
    ["not a bot", "sign in to confirm", "login_required", "sign in to continue", "429", "too many requests", "rate limit", "rate-limit"]
        .iter()
        .any(|mark| said.contains(mark))
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn safe_ext(ext: &str) -> bool {
    !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric())
}

impl AudioCache {
    /// Files under `dir`, at most `limit` bytes of them. `metered` says
    /// whether the connection counts its data; it is asked before each fetch.
    pub fn new(
        dir: PathBuf,
        limit: u64,
        handle: Handle,
        metered: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Arc<Self> {
        let cache = Arc::new(Self {
            dir,
            limit,
            handle,
            metered: Box::new(metered),
            client: OnceLock::new(),
            inner: Mutex::new(Inner::default()),
            wake: Notify::new(),
        });
        cache.scan();
        cache.read_pins();
        cache
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn client(&self) -> &reqwest::Client {
        self.client.get_or_init(|| {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(8))
                .pool_max_idle_per_host(STREAMS_NOW)
                .build()
                .unwrap_or_default()
        })
    }

    /// Reads what is on disk: whole files (and their age), and removes the
    /// partial ones nobody will resume.
    fn scan(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut inner = self.inner();
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            if name.ends_with(".part") || name.ends_with(".part.map") {
                if modified.elapsed().is_ok_and(|age| age > STALE_PART) {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            let Some((id, ext)) = name.split_once('.') else {
                continue;
            };
            if safe_id(id) && safe_ext(ext) && meta.is_file() {
                inner.complete.insert(
                    id.to_owned(),
                    Complete { path, size: meta.len(), used: modified, persisted: modified },
                );
            }
        }
    }

    /// The whole file of a song, if it is on disk. Counts as a use.
    pub fn path_of(&self, id: &str) -> Option<PathBuf> {
        let mut inner = self.inner();
        let entry = inner.complete.get_mut(id)?;
        if !entry.path.exists() {
            inner.complete.remove(id);
            return None;
        }
        let now = SystemTime::now();
        entry.used = now;
        if now.duration_since(entry.persisted).is_ok_and(|age| age > TOUCH_EVERY) {
            entry.persisted = now;
            if let Ok(file) = OpenOptions::new().write(true).open(&entry.path) {
                let _ = file.set_modified(now);
            }
        }
        Some(entry.path.clone())
    }

    /// The size of a song's whole file, in bytes; `None` when it is not (all) here.
    pub fn bytes_of(&self, id: &str) -> Option<u64> {
        self.inner().complete.get(id).map(|entry| entry.size)
    }

    /// The size limit, in bytes (for the songs that are not pinned).
    pub fn limit(&self) -> u64 {
        self.limit
    }

    /// The size of the whole files that are not pinned (the songs that were
    /// only played), in bytes: what the size limit counts.
    pub fn unpinned_bytes(&self) -> u64 {
        let inner = self.inner();
        inner.complete.iter().filter(|(id, _)| !inner.pins.set.contains(*id)).map(|(_, entry)| entry.size).sum()
    }

    /// Deletes the whole files that are not pinned, except what is played or
    /// queued. Partial files (fetches on their way, or to resume) are left
    /// alone. Returns the bytes freed.
    pub fn clear_unpinned(&self) -> u64 {
        let mut inner = self.inner();
        let inner = &mut *inner;
        let gone: Vec<String> = inner
            .complete
            .keys()
            .filter(|id| !inner.pins.set.contains(*id) && !inner.protected.contains(*id) && !inner.jobs.contains_key(*id))
            .cloned()
            .collect();
        let mut freed = 0;
        for id in gone {
            if let Some(entry) = inner.complete.remove(&id) {
                let _ = std::fs::remove_file(&entry.path);
                freed += entry.size;
            }
        }
        freed
    }

    /// Whether the whole file of a song is on disk. Not a use.
    pub fn has(&self, id: &str) -> bool {
        self.inner().complete.get(id).is_some_and(|entry| entry.path.exists())
    }

    /// Sizes of the whole files, in bytes.
    #[cfg(test)]
    pub fn size_on_disk(&self) -> u64 {
        self.inner().complete.values().map(|entry| entry.size).sum()
    }

    /// Songs that the size limit leaves alone (the ones playing or queued).
    pub fn protect(&self, ids: &[String]) {
        self.inner().protected = ids.iter().cloned().collect();
    }

    /// Fetches a song, or joins the fetch that is on its way (taking the
    /// higher priority). The receiver says how it goes, ending in
    /// [`State::Done`] or [`State::Failed`]. A whole file on disk is done at
    /// once. Never blocks.
    pub fn fetch(
        self: &Arc<Self>,
        id: &str,
        source: Source,
        priority: Priority,
    ) -> Result<watch::Receiver<State>, Error> {
        if !safe_id(id) || !safe_ext(&source.ext) {
            return Err(Error::Failed("not a song this cache keeps".into()));
        }
        if let Some(path) = self.path_of(id) {
            return Ok(watch::channel(State::Done(path)).1);
        }
        let job = {
            let mut inner = self.inner();
            if let Some(job) = inner.jobs.get(id) {
                job.raise(priority);
                return Ok(job.state.subscribe());
            }
            // (The queue of the pinned songs asks about the connection itself.)
            if priority != Priority::Background && (self.metered)() {
                return Err(Error::Metered);
            }
            let job = Arc::new(Job {
                priority: AtomicU8::new(priority.rank()),
                cancel: AtomicBool::new(false),
                state: watch::channel(State::Running { done: 0, total: 0 }).0,
            });
            inner.jobs.insert(id.to_owned(), job.clone());
            job
        };
        let receiver = job.state.subscribe();
        let (cache, id) = (self.clone(), id.to_owned());
        self.handle.spawn(async move {
            let outcome = cache.download(&id, &source, &job).await;
            let final_state = match outcome {
                Ok(path) => State::Done(path),
                Err(e) => State::Failed(e),
            };
            cache.inner().jobs.remove(&id);
            job.state.send_replace(final_state);
            cache.evict();
        });
        Ok(receiver)
    }

    /// Stops every fetch that is only coming up and is not in `keep`.
    pub fn cancel_later_except(&self, keep: &[String]) {
        for (id, job) in &self.inner().jobs {
            if job.priority() == Priority::Later && !keep.contains(id) {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    /// Stops the fetch of `id`, whatever it was for. What came is kept, to go on from.
    pub fn cancel(&self, id: &str) {
        if let Some(job) = self.inner().jobs.get(id) {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// `id` is being fetched.
    pub fn fetching(&self, id: &str) -> bool {
        self.inner().jobs.contains_key(id)
    }

    /// Deletes what there is of `id`: its whole file and anything partial.
    /// (Not while it is being fetched: [`Self::cancel`] first.) Says how
    /// many bytes of whole file went.
    pub fn remove(&self, id: &str) -> u64 {
        if !safe_id(id) {
            return 0;
        }
        let freed = self.inner().complete.remove(id).map_or(0, |entry| {
            let _ = std::fs::remove_file(&entry.path);
            entry.size
        });
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return freed };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.split_once('.').is_some_and(|(stem, _)| stem == id) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        freed
    }

    /// The ids of the whole files on disk.
    pub fn whole(&self) -> Vec<String> {
        self.inner().complete.keys().cloned().collect()
    }

    /// A song is being fetched (heard or coming up; not a pinned one in the background).
    pub fn busy(&self) -> bool {
        self.inner().jobs.values().any(|job| job.priority() != Priority::Background)
    }

    /// Something more urgent than `priority` is being fetched.
    fn busier_than(&self, priority: Priority) -> bool {
        self.inner().jobs.values().any(|job| job.priority().rank() < priority.rank())
    }

    // ---- The size limit ----

    /// Drops the least recently used whole files until the folder fits.
    /// Pinned songs stay, and are not counted: the limit is for what was
    /// only played.
    pub fn evict(&self) {
        let mut inner = self.inner();
        let inner = &mut *inner;
        let pinned = &inner.pins.set;
        let mut total: u64 = inner.complete.iter().filter(|(id, _)| !pinned.contains(*id)).map(|(_, entry)| entry.size).sum();
        if total <= self.limit {
            return;
        }
        let mut order: Vec<(String, SystemTime)> = inner
            .complete
            .iter()
            .filter(|(id, _)| !pinned.contains(*id))
            .map(|(id, entry)| (id.clone(), entry.used))
            .collect();
        order.sort_by_key(|(_, used)| *used);
        for (id, _) in order {
            if total <= self.limit {
                break;
            }
            if inner.protected.contains(&id) || inner.jobs.contains_key(&id) {
                continue;
            }
            if let Some(entry) = inner.complete.remove(&id) {
                let _ = std::fs::remove_file(&entry.path);
                total = total.saturating_sub(entry.size);
            }
        }
    }

    // ---- Pinned songs ----

    fn read_pins(&self) {
        let kept: PinnedFile = std::fs::read_to_string(self.dir.join(PINNED_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let mut inner = self.inner();
        inner.pins.order = kept.ids.into_iter().filter(|id| safe_id(id)).collect();
        inner.pins.set = inner.pins.order.iter().cloned().collect();
        inner.pins.on_metered = kept.on_metered;
        inner.pins.blocked_until = kept.blocked_until;
    }

    fn write_pins(&self, pins: &Pins) {
        let kept = PinnedFile { ids: pins.order.clone(), on_metered: pins.on_metered, blocked_until: pins.blocked_until };
        let Ok(text) = serde_json::to_string(&kept) else {
            return;
        };
        let _ = std::fs::create_dir_all(&self.dir);
        let temporary = self.dir.join(format!("{PINNED_FILE}.tmp"));
        if std::fs::write(&temporary, text).is_ok() {
            let _ = std::fs::rename(&temporary, self.dir.join(PINNED_FILE));
        }
    }

    /// The pinned songs are these now, fetched in this order. A song that is
    /// no longer pinned keeps its file until the size limit wants the room;
    /// its download, if it was the queue's, stops.
    pub fn set_pinned(&self, ids: &[String]) {
        let mut order: Vec<String> = Vec::with_capacity(ids.len());
        let mut set = HashSet::with_capacity(ids.len());
        for id in ids {
            if safe_id(id) && set.insert(id.clone()) {
                order.push(id.clone());
            }
        }
        {
            let mut inner = self.inner();
            if inner.pins.order == order {
                return;
            }
            for (id, job) in &inner.jobs {
                if job.priority() == Priority::Background && !set.contains(id) {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            inner.pins.failed.retain(|id, _| set.contains(id));
            inner.pins.order = order;
            inner.pins.set = set;
            self.write_pins(&inner.pins);
        }
        self.wake.notify_one();
        // (What was unpinned counts towards the limit again.)
        self.evict();
    }

    /// The pinned songs, in the order they are fetched.
    pub fn pinned(&self) -> Vec<String> {
        self.inner().pins.order.clone()
    }

    pub fn is_pinned(&self, id: &str) -> bool {
        self.inner().pins.set.contains(id)
    }

    /// Whether pinned songs are fetched on a metered connection too (kept, like the pins).
    pub fn set_pinned_on_metered(&self, on: bool) {
        {
            let mut inner = self.inner();
            if inner.pins.on_metered == on {
                return;
            }
            inner.pins.on_metered = on;
            self.write_pins(&inner.pins);
        }
        self.wake.notify_one();
    }

    pub fn pinned_on_metered(&self) -> bool {
        self.inner().pins.on_metered
    }

    /// Unpins everything and deletes the files (not the ones that are played
    /// or queued: those are left to the size limit). Returns the bytes freed.
    pub fn remove_pinned(&self) -> u64 {
        let mut freed = 0;
        {
            let mut inner = self.inner();
            let inner = &mut *inner;
            for job in inner.jobs.values() {
                if job.priority() == Priority::Background {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            for id in std::mem::take(&mut inner.pins.order) {
                if inner.protected.contains(&id) || inner.jobs.contains_key(&id) {
                    continue;
                }
                if let Some(entry) = inner.complete.remove(&id) {
                    let _ = std::fs::remove_file(&entry.path);
                    freed += entry.size;
                }
            }
            inner.pins.set.clear();
            inner.pins.failed.clear();
            self.write_pins(&inner.pins);
        }
        self.wake.notify_one();
        self.evict();
        freed
    }

    /// The connection changed, or something else the download queue waits
    /// for: it looks again now.
    pub fn poke_downloads(&self) {
        self.wake.notify_one();
    }

    /// How the pinned songs and their download queue are doing.
    pub fn downloads(&self) -> Downloads {
        let inner = self.inner();
        let mut out = Downloads { pinned: inner.pins.order.len(), held: inner.pins.held, ..Downloads::default() };
        for id in &inner.pins.order {
            if let Some(entry) = inner.complete.get(id) {
                out.on_disk.push(id.clone());
                out.bytes += entry.size;
            }
        }
        let now = Instant::now();
        out.failed = inner.pins.failed.iter().filter(|(id, (_, again))| *again > now && !inner.complete.contains_key(*id)).count();
        out.active = inner.pins.active.as_ref().map(|id| {
            let (done, total) = match inner.jobs.get(id).map(|job| job.state.borrow().clone()) {
                Some(State::Running { done, total }) => (done, total),
                _ => (0, 0),
            };
            (id.clone(), done, total)
        });
        out
    }

    /// Starts the download queue of the pinned songs (once): whatever is
    /// pinned and not on disk is fetched, one song after the other. See the
    /// module's text for when it waits.
    pub fn start_downloads(self: &Arc<Self>, source: Arc<dyn PinSource>, pace: Pace) {
        if std::mem::replace(&mut self.inner().pins.started, true) {
            return;
        }
        let cache = self.clone();
        self.handle.spawn(async move {
            loop {
                cache.download_next(&source, pace).await;
            }
        });
    }

    /// The next pinned song to fetch, or how long until one may be tried again.
    fn next_pinned(&self) -> Result<String, Option<Duration>> {
        let inner = self.inner();
        let now = Instant::now();
        let mut soonest: Option<Duration> = None;
        for id in &inner.pins.order {
            if inner.complete.contains_key(id) {
                continue;
            }
            match inner.pins.failed.get(id) {
                Some((_, again)) if *again > now => {
                    let wait = *again - now;
                    soonest = Some(soonest.map_or(wait, |known| known.min(wait)));
                }
                _ => return Ok(id.clone()),
            }
        }
        Err(soonest)
    }

    fn hold(&self, held: Option<Held>) {
        self.inner().pins.held = held;
    }

    /// Sleeps, unless the queue is woken first.
    async fn nap(&self, most: Duration) {
        let _ = tokio::time::timeout(most, self.wake.notified()).await;
    }

    /// How much longer the queue stays stopped after the server pushed back.
    pub fn blocked_for(&self) -> Option<Duration> {
        let until = self.inner().pins.blocked_until;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        (until > now).then(|| Duration::from_secs(until - now))
    }

    fn block(&self, long: Duration) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let mut inner = self.inner();
        inner.pins.blocked_until = now + long.as_secs().max(1);
        inner.pins.held = Some(Held::Blocked);
        self.write_pins(&inner.pins);
    }

    /// One step of the download queue.
    async fn download_next(self: &Arc<Self>, source: &Arc<dyn PinSource>, pace: Pace) {
        if let Some(left) = self.blocked_for() {
            self.hold(Some(Held::Blocked));
            // (Not woken by a new like: the stop is for the whole queue.)
            tokio::time::sleep(left.min(Duration::from_secs(600))).await;
            return;
        }
        let id = match self.next_pinned() {
            Ok(id) => id,
            Err(wait) => {
                self.hold(None);
                match wait {
                    Some(wait) => self.nap(wait).await,
                    None => self.wake.notified().await,
                }
                return;
            }
        };
        let asked = source.clone();
        let link = tokio::task::spawn_blocking(move || asked.link()).await.unwrap_or(Link::Offline);
        let held = match link {
            Link::Offline => Some(Held::Offline),
            Link::Metered if !self.pinned_on_metered() => Some(Held::Metered),
            _ => None,
        };
        self.hold(held);
        if held.is_some() {
            self.nap(pace.held).await;
            return;
        }
        // Behind what is played and what comes next.
        if self.busy() {
            tokio::time::sleep(pace.busy).await;
            return;
        }
        self.inner().pins.active = Some(id.clone());
        let outcome = self.download_pinned(&id, source).await;
        {
            let mut inner = self.inner();
            inner.pins.active = None;
            match &outcome {
                // (Cancelled: unpinned, or asked for by a deck and dropped
                // with its queue. Not the song's fault.)
                Ok(_) | Err(Error::Cancelled) | Err(Error::Blocked(_)) => {
                    inner.pins.failed.remove(&id);
                }
                Err(_) => {
                    let tries = inner.pins.failed.get(&id).map_or(0, |(tries, _)| *tries) + 1;
                    let wait = pace.retry.saturating_mul(4u32.saturating_pow(tries - 1)).min(pace.retry_most);
                    inner.pins.failed.insert(id.clone(), (tries, Instant::now() + wait));
                }
            }
        }
        source.ended(&id, &outcome);
        if matches!(outcome, Err(Error::Blocked(_))) {
            // The first push-back stops the queue: no second try, no other song.
            self.block(pace.blocked);
            return;
        }
        tokio::time::sleep(between(pace.gap, pace.gap_most)).await;
    }

    // (One song at a time: the loop awaits each before it looks for the next.)
    async fn download_pinned(self: &Arc<Self>, id: &str, source: &Arc<dyn PinSource>) -> Result<PathBuf, Error> {
        if let Some(path) = self.path_of(id) {
            return Ok(path);
        }
        let found = source.locate(id.to_owned()).await?;
        if !self.is_pinned(id) {
            return Err(Error::Cancelled);
        }
        let mut receiver = self.fetch(id, found, Priority::Background)?;
        loop {
            let state = receiver.borrow_and_update().clone();
            match state {
                State::Running { .. } => {}
                State::Done(path) => return Ok(path),
                State::Failed(error) => return Err(error),
            }
            if receiver.changed().await.is_err() {
                return match receiver.borrow().clone() {
                    State::Done(path) => Ok(path),
                    State::Failed(error) => Err(error),
                    State::Running { .. } => Err(Error::Failed("the download stopped".into())),
                };
            }
        }
    }

    // ---- Downloading ----

    fn files_of(&self, id: &str, ext: &str) -> (PathBuf, PathBuf, PathBuf) {
        let whole = self.dir.join(format!("{id}.{ext}"));
        let part = self.dir.join(format!("{id}.{ext}.part"));
        let map = self.dir.join(format!("{id}.{ext}.part.map"));
        (whole, part, map)
    }

    /// One piece, from `start` to `end` inclusive, written at its place.
    async fn piece(&self, source: &Source, file: &File, start: u64, end: u64, job: &Job) -> Result<(), Error> {
        let mut request = self
            .client()
            .get(&source.url)
            .header(reqwest::header::RANGE, format!("bytes={start}-{end}"))
            .timeout(REQUEST_TIMEOUT);
        for (name, value) in &source.headers {
            // (The range is ours, and the rest of the request is reqwest's.)
            if !matches!(name.to_ascii_lowercase().as_str(), "range" | "host" | "content-length" | "accept-encoding") {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let mut response = request.send().await.map_err(|e| Error::Failed(scrub(&e.to_string())))?;
        match response.status().as_u16() {
            206 => {}
            200 if start == 0 => {}
            429 => return Err(Error::Blocked("too many requests".into())),
            403 | 404 | 410 => return Err(Error::Expired),
            code => return Err(Error::Failed(format!("answered {code}"))),
        }
        let wanted = end - start + 1;
        let mut at = start;
        while let Some(bytes) = response.chunk().await.map_err(|e| Error::Failed(scrub(&e.to_string())))? {
            if job.cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            // (A server that ignores the range sends the whole file.)
            let take = (bytes.len() as u64).min(end + 1 - at) as usize;
            file.write_all_at(&bytes[..take], at).map_err(|e| Error::Failed(e.to_string()))?;
            at += take as u64;
            if at > end {
                break;
            }
        }
        if at - start == wanted { Ok(()) } else { Err(Error::Failed("a piece came short".into())) }
    }

    /// The size, when the source does not say: the first range's answer.
    async fn size_of(&self, source: &Source) -> Result<u64, Error> {
        let mut request = self
            .client()
            .get(&source.url)
            .header(reqwest::header::RANGE, "bytes=0-0")
            .timeout(REQUEST_TIMEOUT);
        for (name, value) in &source.headers {
            if !matches!(name.to_ascii_lowercase().as_str(), "range" | "host" | "content-length" | "accept-encoding") {
                request = request.header(name.as_str(), value.as_str());
            }
        }
        let response = request.send().await.map_err(|e| Error::Failed(scrub(&e.to_string())))?;
        match response.status().as_u16() {
            206 => response
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(|text| text.rsplit('/').next())
                .and_then(|total| total.parse().ok())
                .ok_or_else(|| Error::Failed("no size".into())),
            429 => Err(Error::Blocked("too many requests".into())),
            403 | 404 | 410 => Err(Error::Expired),
            200 => Err(Error::Failed("no ranges".into())),
            code => Err(Error::Failed(format!("answered {code}"))),
        }
    }

    async fn download(self: &Arc<Self>, id: &str, source: &Source, job: &Arc<Job>) -> Result<PathBuf, Error> {
        std::fs::create_dir_all(&self.dir).map_err(|e| Error::Failed(e.to_string()))?;
        let size = match source.size {
            Some(size) if size > 0 => size,
            _ => self.size_of(source).await?,
        };
        let (whole, part, map) = self.files_of(id, &source.ext);
        let total = size.div_ceil(CHUNK) as usize;

        // A partial file of this very stream is resumed; another is dropped.
        let kept: Option<PartMap> = std::fs::read_to_string(&map)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .filter(|kept: &PartMap| kept.size == size && kept.chunk == CHUNK && kept.key == source.key)
            .filter(|_| std::fs::metadata(&part).is_ok_and(|meta| meta.len() == size));
        let file = if kept.is_some() {
            OpenOptions::new().write(true).open(&part)
        } else {
            let _ = std::fs::remove_file(&map);
            File::create(&part).and_then(|file| file.set_len(size).map(|()| file))
        }
        .map_err(|e| Error::Failed(e.to_string()))?;
        let file = Arc::new(file);

        let mut done = vec![false; total];
        for index in kept.iter().flat_map(|kept| kept.done.iter()) {
            if let Some(slot) = done.get_mut(*index as usize) {
                *slot = true;
            }
        }
        let todo: Vec<usize> = (0..total).filter(|index| !done[*index]).collect();
        let run = Arc::new(Run {
            todo,
            next: AtomicUsize::new(0),
            done: Mutex::new(done),
            failure: Mutex::new(None),
        });
        let _ = job.state.send_replace(State::Running { done: total - run.todo.len(), total });

        let mut workers = Vec::new();
        for slot in 0..STREAMS_NOW {
            let (cache, source, job, file, run) =
                (self.clone(), source.clone(), job.clone(), file.clone(), run.clone());
            let (map, key) = (map.clone(), source.key.clone());
            workers.push(self.handle.spawn(async move {
                cache.work(slot, &source, &job, &file, &run, size, total, &map, &key).await;
            }));
        }
        for worker in workers {
            let _ = worker.await;
        }

        let missing = run.done.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|done| !done);
        let failure = run.failure.lock().unwrap_or_else(|e| e.into_inner()).take();
        if job.cancel.load(Ordering::Relaxed) || failure.is_some() || missing {
            // What came is kept, to go on from.
            self.write_map(&map, size, &source.key, &run);
            return Err(failure.unwrap_or(if job.cancel.load(Ordering::Relaxed) {
                Error::Cancelled
            } else {
                Error::Failed("pieces missing".into())
            }));
        }

        // Whole: on disk before it has its name, so a file with a name is whole.
        let synced = file.clone();
        tokio::task::spawn_blocking(move || synced.sync_data())
            .await
            .map_err(|e| Error::Failed(e.to_string()))?
            .map_err(|e| Error::Failed(e.to_string()))?;
        std::fs::rename(&part, &whole).map_err(|e| Error::Failed(e.to_string()))?;
        let _ = std::fs::remove_file(&map);
        let now = SystemTime::now();
        self.inner().complete.insert(
            id.to_owned(),
            Complete { path: whole.clone(), size, used: now, persisted: now },
        );
        Ok(whole)
    }

    #[allow(clippy::too_many_arguments)]
    async fn work(
        &self,
        slot: usize,
        source: &Source,
        job: &Job,
        file: &File,
        run: &Run,
        size: u64,
        total: usize,
        map: &Path,
        key: &str,
    ) {
        loop {
            if job.cancel.load(Ordering::Relaxed)
                || run.next.load(Ordering::Relaxed) >= run.todo.len()
                || run.failure.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            {
                return;
            }
            let priority = job.priority();
            // Behind a song that is heard, a fetch that only prepares waits
            // (and a pinned song behind both).
            if slot >= priority.streams() || self.busier_than(priority) {
                tokio::time::sleep(Duration::from_millis(60)).await;
                continue;
            }
            let claimed = run.next.fetch_add(1, Ordering::Relaxed);
            let Some(&index) = run.todo.get(claimed) else {
                return;
            };
            let start = index as u64 * CHUNK;
            let end = (start + CHUNK).min(size) - 1;
            let mut tried = 0;
            let result = loop {
                match self.piece(source, file, start, end, job).await {
                    Err(Error::Failed(_)) if tried + 1 < TRIES => {
                        tried += 1;
                        tokio::time::sleep(Duration::from_millis(150 * u64::from(tried))).await;
                    }
                    other => break other,
                }
            };
            match result {
                Ok(()) => {
                    let finished = {
                        let mut done = run.done.lock().unwrap_or_else(|e| e.into_inner());
                        done[index] = true;
                        done.iter().filter(|done| **done).count()
                    };
                    job.state.send_replace(State::Running { done: finished, total });
                    if finished % 4 == 0 {
                        self.write_map_with(map, size, key, run);
                    }
                }
                Err(Error::Cancelled) => return,
                Err(e) => {
                    *run.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(e);
                    return;
                }
            }
        }
    }

    fn write_map(&self, map: &Path, size: u64, key: &str, run: &Run) {
        self.write_map_with(map, size, key, run);
    }

    fn write_map_with(&self, map: &Path, size: u64, key: &str, run: &Run) {
        let done: Vec<u32> = run
            .done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .enumerate()
            .filter(|(_, done)| **done)
            .map(|(index, _)| index as u32)
            .collect();
        let text = serde_json::to_string(&PartMap { size, chunk: CHUNK, key: key.to_owned(), done });
        if let Ok(text) = text {
            let temporary = map.with_extension("map.tmp");
            if std::fs::write(&temporary, text).is_ok() {
                let _ = std::fs::rename(&temporary, map);
            }
        }
    }
}

/// The pieces of one download.
struct Run {
    /// The pieces still to fetch, in order.
    todo: Vec<usize>,
    next: AtomicUsize,
    done: Mutex<Vec<bool>>,
    failure: Mutex<Option<Error>>,
}

/// An error text without a link in it.
fn scrub(text: &str) -> String {
    text.split_whitespace()
        .map(|word| if word.contains("://") { "<link>" } else { word })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
pub mod test_server {
    //! A tiny HTTP/1.1 server with ranges, for the downloads' tests.

    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[derive(Default)]
    pub struct Stats {
        pub requests: AtomicUsize,
        pub bytes: AtomicUsize,
        pub active: AtomicUsize,
        pub most_active: AtomicUsize,
        pub refuse_from: AtomicUsize,
        pub delay_ms: AtomicUsize,
        pub agents: std::sync::Mutex<Vec<String>>,
    }

    pub struct Server {
        pub url: String,
        pub stats: Arc<Stats>,
    }

    /// Serves `body` at `/song`; any other path is a 404.
    pub fn serve(body: Vec<u8>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/song", listener.local_addr().unwrap());
        let stats = Arc::new(Stats { refuse_from: AtomicUsize::new(usize::MAX), ..Stats::default() });
        let (body, shared) = (Arc::new(body), stats.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (body, stats) = (body.clone(), shared.clone());
                std::thread::spawn(move || {
                    let _ = connection(stream, &body, &stats);
                });
            }
        });
        Server { url, stats }
    }

    fn connection(mut stream: TcpStream, body: &[u8], stats: &Stats) -> std::io::Result<()> {
        stream.set_read_timeout(Some(Duration::from_secs(10)))?;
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
            let number = stats.requests.fetch_add(1, Ordering::SeqCst);
            let now = stats.active.fetch_add(1, Ordering::SeqCst) + 1;
            stats.most_active.fetch_max(now, Ordering::SeqCst);
            let header = |name: &str| {
                text.lines()
                    .find_map(|line| line.to_ascii_lowercase().strip_prefix(&format!("{name}:")).map(|_| line[name.len() + 1..].trim().to_owned()))
            };
            if let Some(agent) = header("user-agent") {
                stats.agents.lock().unwrap().push(agent);
            }
            std::thread::sleep(Duration::from_millis(stats.delay_ms.load(Ordering::SeqCst) as u64));
            let path = text.split_whitespace().nth(1).unwrap_or("");
            let result = if path != "/song" || number >= stats.refuse_from.load(Ordering::SeqCst) {
                let status = if path != "/song" { "404 Not Found" } else { "403 Forbidden" };
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes())
            } else if let Some(range) = header("range").and_then(|r| r.strip_prefix("bytes=").map(str::to_owned)) {
                let (from, to) = range.split_once('-').unwrap();
                let from: usize = from.parse().unwrap();
                let to: usize = to.parse::<usize>().unwrap_or(usize::MAX).min(body.len() - 1);
                let slice = &body[from..=to];
                stats.bytes.fetch_add(slice.len(), Ordering::SeqCst);
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{to}/{}\r\nContent-Length: {}\r\n\r\n",
                            body.len(),
                            slice.len()
                        )
                        .as_bytes(),
                    )
                    .and_then(|()| stream.write_all(slice))
            } else {
                stats.bytes.fetch_add(body.len(), Ordering::SeqCst);
                stream
                    .write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes())
                    .and_then(|()| stream.write_all(body))
            };
            stats.active.fetch_sub(1, Ordering::SeqCst);
            result?;
        }
    }

    /// Deterministic bytes that differ from place to place.
    pub fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i.wrapping_mul(31).wrapping_add(i >> 8)) as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use super::test_server::{Server, pattern, serve};
    use super::*;

    struct Rig {
        runtime: tokio::runtime::Runtime,
        dir: PathBuf,
    }

    impl Rig {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("kq-cache-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            Self { runtime, dir }
        }

        fn cache(&self, limit: u64, metered: bool) -> Arc<AudioCache> {
            AudioCache::new(self.dir.clone(), limit, self.runtime.handle().clone(), move || metered)
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn source(server: &Server, size: Option<u64>) -> Source {
        Source {
            url: server.url.clone(),
            headers: vec![("User-Agent".into(), "KinoraTest/1".into())],
            size,
            ext: "webm".into(),
            key: "251".into(),
        }
    }

    fn finish(rig: &Rig, mut receiver: watch::Receiver<State>) -> State {
        rig.runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), async {
                loop {
                    let state = receiver.borrow_and_update().clone();
                    if !matches!(state, State::Running { .. }) {
                        return state;
                    }
                    if receiver.changed().await.is_err() {
                        return receiver.borrow().clone();
                    }
                }
            })
            .await
            .expect("the download ends")
        })
    }

    #[test]
    fn a_song_comes_in_parallel_ranges_and_gets_its_name_whole() {
        let rig = Rig::new("parallel");
        let body = pattern(5 * CHUNK as usize + 12_345);
        let server = serve(body.clone());
        server.stats.delay_ms.store(60, Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let State::Done(path) = finish(&rig, cache.fetch("abcdefghijk", source(&server, Some(body.len() as u64)), Priority::Now).unwrap())
        else {
            panic!("not done");
        };
        assert_eq!(std::fs::read(&path).unwrap(), body);
        assert_eq!(path.file_name().unwrap(), "abcdefghijk.webm");
        assert_eq!(server.stats.requests.load(Ordering::SeqCst), 6, "one request per piece");
        assert!(server.stats.most_active.load(Ordering::SeqCst) >= 4, "pieces came in parallel");
        assert!(server.stats.agents.lock().unwrap().iter().all(|agent| agent == "KinoraTest/1"));
        // No half-way file is left behind.
        let names: Vec<_> = std::fs::read_dir(&rig.dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["abcdefghijk.webm"]);
        // The second ask is the file itself: no request.
        assert_eq!(cache.path_of("abcdefghijk"), Some(path));
        let before = server.stats.requests.load(Ordering::SeqCst);
        assert!(matches!(finish(&rig, cache.fetch("abcdefghijk", source(&server, None), Priority::Now).unwrap()), State::Done(_)));
        assert_eq!(server.stats.requests.load(Ordering::SeqCst), before);
    }

    #[test]
    fn the_size_comes_from_the_server_when_unknown() {
        let rig = Rig::new("size");
        let body = pattern(CHUNK as usize + 7);
        let server = serve(body.clone());
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let State::Done(path) = finish(&rig, cache.fetch("sizeunknown", source(&server, None), Priority::Now).unwrap()) else {
            panic!("not done");
        };
        assert_eq!(std::fs::read(path).unwrap(), body);
    }

    #[test]
    fn a_fetch_that_stops_leaves_a_partial_file_that_is_resumed() {
        let rig = Rig::new("resume");
        let body = pattern(8 * CHUNK as usize);
        let server = serve(body.clone());
        // The server turns away from the fifth request on.
        server.stats.refuse_from.store(4, Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let state = finish(&rig, cache.fetch("resumeme-01", source(&server, Some(body.len() as u64)), Priority::Now).unwrap());
        assert_eq!(state, State::Failed(Error::Expired));
        assert!(cache.path_of("resumeme-01").is_none(), "a partial file has no name");
        assert!(rig.dir.join("resumeme-01.webm.part").exists());
        assert!(rig.dir.join("resumeme-01.webm.part.map").exists());

        // A new run (the app started again) fetches only what is missing.
        server.stats.refuse_from.store(usize::MAX, Ordering::SeqCst);
        let before = server.stats.requests.load(Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let State::Done(path) = finish(&rig, cache.fetch("resumeme-01", source(&server, Some(body.len() as u64)), Priority::Now).unwrap()) else {
            panic!("not done");
        };
        assert_eq!(std::fs::read(path).unwrap(), body);
        let fetched = server.stats.requests.load(Ordering::SeqCst) - before;
        assert!(fetched < 8, "only the missing pieces were fetched: {fetched}");
        assert!(!rig.dir.join("resumeme-01.webm.part.map").exists());
    }

    #[test]
    fn a_partial_file_of_another_stream_is_discarded() {
        let rig = Rig::new("discard");
        let body = pattern(3 * CHUNK as usize);
        let server = serve(body.clone());
        std::fs::create_dir_all(&rig.dir).unwrap();
        // A partial file of another size, one of the same size in another format,
        // and a map without its file.
        for (size, key) in [(3 * CHUNK + 1, "251"), (3 * CHUNK, "140")] {
            std::fs::write(rig.dir.join("discardme-1.webm.part"), vec![0xAAu8; size as usize]).unwrap();
            let map = PartMap { size, chunk: CHUNK, key: key.into(), done: vec![0, 1, 2] };
            std::fs::write(rig.dir.join("discardme-1.webm.part.map"), serde_json::to_string(&map).unwrap()).unwrap();
            let cache = rig.cache(DEFAULT_LIMIT, false);
            let State::Done(path) = finish(&rig, cache.fetch("discardme-1", source(&server, Some(body.len() as u64)), Priority::Now).unwrap()) else {
                panic!("not done");
            };
            assert_eq!(std::fs::read(&path).unwrap(), body, "nothing of the old file is in it ({key})");
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn the_least_recently_used_files_go_first_and_protected_ones_stay() {
        let rig = Rig::new("lru");
        let body = pattern(300_000);
        let server = serve(body.clone());
        // Room for two of the three.
        let cache = rig.cache(700_000, false);
        for id in ["song-aaaaaa", "song-bbbbbb", "song-cccccc"] {
            if id == "song-cccccc" {
                // a is used again: b is the oldest now.
                std::thread::sleep(Duration::from_millis(30));
                assert!(cache.path_of("song-aaaaaa").is_some());
            }
            assert!(matches!(finish(&rig, cache.fetch(id, source(&server, Some(300_000)), Priority::Now).unwrap()), State::Done(_)));
            std::thread::sleep(Duration::from_millis(30));
        }
        // (The eviction runs when a download ends.)
        std::thread::sleep(Duration::from_millis(100));
        assert!(cache.path_of("song-aaaaaa").is_some());
        assert!(cache.path_of("song-bbbbbb").is_none(), "the least recently used went");
        assert!(cache.path_of("song-cccccc").is_some());
        assert!(cache.size_on_disk() <= 700_000);

        // Protected: stays even though it is the oldest.
        cache.protect(&["song-aaaaaa".to_owned()]);
        std::thread::sleep(Duration::from_millis(30));
        assert!(cache.path_of("song-cccccc").is_some());
        assert!(matches!(finish(&rig, cache.fetch("song-dddddd", source(&server, Some(300_000)), Priority::Now).unwrap()), State::Done(_)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(cache.path_of("song-aaaaaa").is_some(), "protected");
        assert!(cache.path_of("song-dddddd").is_some());
        assert!(cache.path_of("song-cccccc").is_none());

        // After a restart the order is the files' own times.
        let again = rig.cache(700_000, false);
        assert!(again.path_of("song-aaaaaa").is_some() && again.path_of("song-dddddd").is_some());
    }

    #[test]
    fn a_metered_connection_fetches_nothing() {
        let rig = Rig::new("metered");
        let server = serve(pattern(CHUNK as usize));
        let cache = rig.cache(DEFAULT_LIMIT, true);
        assert_eq!(cache.fetch("meteredsong", source(&server, Some(CHUNK)), Priority::Now).err(), Some(Error::Metered));
        assert_eq!(cache.fetch("meteredsong", source(&server, Some(CHUNK)), Priority::Later).err(), Some(Error::Metered));
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(server.stats.requests.load(Ordering::SeqCst), 0, "not a single request");
        assert!(!rig.dir.join("meteredsong.webm.part").exists());
        // Files that are there are still served.
        let free = rig.cache(DEFAULT_LIMIT, false);
        assert!(matches!(finish(&rig, free.fetch("meteredsong", source(&server, Some(CHUNK)), Priority::Now).unwrap()), State::Done(_)));
        let metered = rig.cache(DEFAULT_LIMIT, true);
        assert!(matches!(finish(&rig, metered.fetch("meteredsong", source(&server, Some(CHUNK)), Priority::Now).unwrap()), State::Done(_)));
    }

    #[test]
    fn a_fetch_for_later_waits_for_one_that_is_heard_and_can_be_cancelled() {
        let rig = Rig::new("later");
        let body = pattern(6 * CHUNK as usize);
        let server = serve(body.clone());
        server.stats.delay_ms.store(80, Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let later = cache.fetch("laterlater1", source(&server, Some(body.len() as u64)), Priority::Later).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        assert!(server.stats.most_active.load(Ordering::SeqCst) <= STREAMS_LATER, "two streams behind");
        cache.cancel_later_except(&["something-else".to_owned()]);
        assert_eq!(finish(&rig, later), State::Failed(Error::Cancelled));
        assert!(cache.path_of("laterlater1").is_none());

        // Kept ids are left alone, and a fetch asked for again is promoted.
        let kept = cache.fetch("laterlater2", source(&server, Some(body.len() as u64)), Priority::Later).unwrap();
        cache.cancel_later_except(&["laterlater2".to_owned()]);
        let again = cache.fetch("laterlater2", source(&server, Some(body.len() as u64)), Priority::Now).unwrap();
        assert!(matches!(finish(&rig, kept), State::Done(_)));
        assert!(matches!(finish(&rig, again), State::Done(_)));
    }

    // ---- Pinned songs and their download queue ----

    /// The owner of a download queue: every song is the test server's, the
    /// connection is what the test says, and what was asked and ended is kept.
    struct Owner {
        url: String,
        size: u64,
        link: Mutex<Link>,
        /// Songs that have no stream.
        broken: Mutex<HashSet<String>>,
        /// Songs the server answers with a bot check.
        checked: Mutex<HashSet<String>>,
        located: Mutex<Vec<String>>,
        ended: Mutex<Vec<(String, bool)>>,
    }

    impl Owner {
        fn new(server: &Server, size: usize, link: Link) -> Arc<Self> {
            Arc::new(Self {
                url: server.url.clone(),
                size: size as u64,
                link: Mutex::new(link),
                broken: Mutex::new(HashSet::new()),
                checked: Mutex::new(HashSet::new()),
                located: Mutex::new(Vec::new()),
                ended: Mutex::new(Vec::new()),
            })
        }

        fn located(&self) -> Vec<String> {
            self.located.lock().unwrap().clone()
        }

        fn fetched(&self) -> Vec<String> {
            self.ended.lock().unwrap().iter().filter(|(_, ok)| *ok).map(|(id, _)| id.clone()).collect()
        }
    }

    impl PinSource for Owner {
        fn locate(&self, id: String) -> Answer<Result<Source, Error>> {
            self.located.lock().unwrap().push(id.clone());
            let found = if self.checked.lock().unwrap().contains(&id) {
                Err(Error::Blocked("Sign in to confirm you're not a bot".into()))
            } else if self.broken.lock().unwrap().contains(&id) {
                Err(Error::Failed("no stream".into()))
            } else {
                Ok(Source { url: self.url.clone(), headers: Vec::new(), size: Some(self.size), ext: "webm".into(), key: "251".into() })
            };
            Box::pin(async move { found })
        }

        fn link(&self) -> Link {
            *self.link.lock().unwrap()
        }

        fn ended(&self, id: &str, outcome: &Result<PathBuf, Error>) {
            self.ended.lock().unwrap().push((id.to_owned(), outcome.is_ok()));
        }
    }

    /// The queue's waits, short enough for a test.
    fn quick() -> Pace {
        Pace {
            gap: Duration::from_millis(5),
            gap_most: Duration::from_millis(15),
            blocked: Duration::from_secs(3600),
            held: Duration::from_millis(20),
            busy: Duration::from_millis(10),
            retry: Duration::from_millis(150),
            retry_most: Duration::from_millis(600),
        }
    }

    fn ids(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < until, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn pinned_songs_are_never_dropped_and_do_not_count_towards_the_limit() {
        let rig = Rig::new("pinned");
        let body = pattern(300_000);
        let server = serve(body.clone());
        // Room for two songs that were only played.
        let cache = rig.cache(700_000, false);
        cache.set_pinned(&ids(&["pin-aaaaaaa", "pin-bbbbbbb"]));
        for id in ["pin-aaaaaaa", "pin-bbbbbbb", "song-ccccc", "song-ddddd", "song-eeeee"] {
            assert!(matches!(finish(&rig, cache.fetch(id, source(&server, Some(300_000)), Priority::Now).unwrap()), State::Done(_)));
            std::thread::sleep(Duration::from_millis(30));
        }
        std::thread::sleep(Duration::from_millis(100));
        // The two pinned songs are the oldest, and stay; of the three others, two fit.
        assert!(cache.path_of("pin-aaaaaaa").is_some() && cache.path_of("pin-bbbbbbb").is_some(), "pinned songs stay");
        assert!(cache.path_of("song-ccccc").is_none(), "the oldest of the others went");
        assert!(cache.path_of("song-ddddd").is_some() && cache.path_of("song-eeeee").is_some(), "the pins took no room from them");
        let state = cache.downloads();
        assert_eq!((state.pinned, state.on_disk.clone(), state.bytes), (2, ids(&["pin-aaaaaaa", "pin-bbbbbbb"]), 600_000));

        // Unpinned: the file stays, but the size limit may take it now. It is
        // the least recently used, so it goes at once (b, d and e are 900 kB).
        cache.set_pinned(&ids(&["pin-bbbbbbb"]));
        assert!(cache.path_of("pin-bbbbbbb").is_some());
        assert!(!rig.dir.join("pin-aaaaaaa.webm").exists(), "unpinned and over the limit: dropped");
        assert!(cache.path_of("song-ddddd").is_some() && cache.path_of("song-eeeee").is_some());
        assert!(cache.is_pinned("pin-bbbbbbb") && !cache.is_pinned("pin-aaaaaaa"));
    }

    #[test]
    fn the_pins_are_kept_for_the_next_run() {
        let rig = Rig::new("pins-kept");
        let body = pattern(300_000);
        let server = serve(body.clone());
        let cache = rig.cache(250_000, false);
        // (Not a name this cache keeps: left out.)
        cache.set_pinned(&ids(&["keep-me-001", "../etc/passwd", "keep-me-002", "keep-me-001"]));
        cache.set_pinned_on_metered(true);
        assert!(matches!(finish(&rig, cache.fetch("keep-me-001", source(&server, Some(300_000)), Priority::Now).unwrap()), State::Done(_)));
        std::thread::sleep(Duration::from_millis(100));

        // A new run: the pins hold before anybody says anything, and their
        // file is not taken for a song.
        let again = rig.cache(250_000, false);
        assert_eq!(again.pinned(), ids(&["keep-me-001", "keep-me-002"]));
        assert!(again.pinned_on_metered());
        assert!(again.path_of("pinned").is_none() && again.path_of("").is_none());
        again.evict();
        assert!(again.path_of("keep-me-001").is_some(), "over the limit, but pinned");
        assert!(rig.dir.join(PINNED_FILE).exists());

        // Nothing pinned: an empty list is kept too.
        again.set_pinned(&[]);
        assert!(rig.cache(250_000, false).pinned().is_empty());
        assert!(!rig.dir.join("keep-me-001.webm").exists(), "unpinned and over the limit");
    }

    #[test]
    fn pinned_songs_are_fetched_one_at_a_time_in_their_order() {
        let rig = Rig::new("queue");
        let body = pattern(2 * CHUNK as usize + 99);
        let server = serve(body.clone());
        server.stats.delay_ms.store(20, Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let owner = Owner::new(&server, body.len(), Link::Free);
        // One is there already: it is not fetched again.
        assert!(matches!(finish(&rig, cache.fetch("queue-bbbbb", source(&server, Some(body.len() as u64)), Priority::Now).unwrap()), State::Done(_)));
        let before = server.stats.requests.load(Ordering::SeqCst);
        server.stats.most_active.store(0, Ordering::SeqCst);

        cache.start_downloads(owner.clone(), quick());
        cache.start_downloads(owner.clone(), quick());
        let wanted = ids(&["queue-aaaaa", "queue-bbbbb", "queue-ccccc", "queue-ddddd"]);
        cache.set_pinned(&wanted);
        wait("all on disk", || cache.downloads().on_disk.len() == 4);
        wait("the queue rests", || cache.downloads().active.is_none() && owner.fetched().len() == 3);
        assert_eq!(owner.located(), ids(&["queue-aaaaa", "queue-ccccc", "queue-ddddd"]), "in the order of the pins, each once");
        assert_eq!(owner.fetched(), ids(&["queue-aaaaa", "queue-ccccc", "queue-ddddd"]));
        assert_eq!(server.stats.requests.load(Ordering::SeqCst) - before, 9, "three pieces a song, none twice");
        assert!(server.stats.most_active.load(Ordering::SeqCst) <= STREAMS_BACKGROUND, "one song at a time, on two streams");
        for id in &wanted {
            assert_eq!(std::fs::read(cache.path_of(id).unwrap()).unwrap(), body);
        }
        let state = cache.downloads();
        assert_eq!((state.pinned, state.bytes, state.held, state.failed), (4, 4 * body.len() as u64, None, 0));

        // Pinned later (a song was liked): fetched too, without a new start.
        cache.set_pinned(&ids(&["queue-eeeee", "queue-aaaaa", "queue-bbbbb", "queue-ccccc", "queue-ddddd"]));
        wait("the new one", || cache.path_of("queue-eeeee").is_some());
    }

    #[test]
    fn the_first_push_back_stops_the_queue_for_hours() {
        let rig = Rig::new("queue-blocked");
        let body = pattern(CHUNK as usize);
        let server = serve(body.clone());
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let owner = Owner::new(&server, body.len(), Link::Free);
        owner.checked.lock().unwrap().insert("stop-bbbbbb".into());
        cache.start_downloads(owner.clone(), quick());
        cache.set_pinned(&ids(&["stop-aaaaaa", "stop-bbbbbb", "stop-cccccc"]));
        wait("stopped", || cache.downloads().held == Some(Held::Blocked));
        let requests = server.stats.requests.load(Ordering::SeqCst);
        // Not tried again, the next one not started, a new like not either.
        cache.set_pinned(&ids(&["stop-dddddd", "stop-aaaaaa", "stop-bbbbbb", "stop-cccccc"]));
        cache.poke_downloads();
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(owner.located(), ids(&["stop-aaaaaa", "stop-bbbbbb"]), "asked once, and nothing after it");
        assert_eq!(server.stats.requests.load(Ordering::SeqCst), requests, "not a request more");
        assert!(cache.path_of("stop-aaaaaa").is_some() && cache.path_of("stop-cccccc").is_none());
        let state = cache.downloads();
        assert_eq!((state.held, state.failed, state.active), (Some(Held::Blocked), 0, None));
        assert!(cache.blocked_for().is_some_and(|left| left > Duration::from_secs(3000)), "for hours");
        // A restart does not try sooner: the stop is kept with the pins.
        let again = rig.cache(DEFAULT_LIMIT, false);
        assert!(again.blocked_for().is_some_and(|left| left > Duration::from_secs(3000)));
        // What is played is not the queue: it is still fetched when asked for.
        assert!(matches!(finish(&rig, again.fetch("stop-cccccc", source(&server, Some(body.len() as u64)), Priority::Now).unwrap()), State::Done(_)));
    }

    #[test]
    fn a_push_back_is_told_from_another_failure_and_the_pauses_vary() {
        for said in ["Sign in to confirm you're not a bot", "YouTube asked to confirm this is not a bot", "HTTP Error 429: Too Many Requests", "LOGIN_REQUIRED"] {
            assert!(pushed_back(said), "{said}");
        }
        for said in ["Video unavailable", "the link expired", "timed out", "it has no file to fetch, only a stream"] {
            assert!(!pushed_back(said), "{said}");
        }
        let (least, most) = (Duration::from_secs(20), Duration::from_secs(60));
        let pauses: Vec<Duration> = (0..40).map(|_| between(least, most)).collect();
        assert!(pauses.iter().all(|pause| *pause >= least && *pause <= most));
        assert!(pauses.iter().collect::<HashSet<_>>().len() > 10, "not the same pause every time");
        assert_eq!(between(least, least), least);
        let pace = Pace::default();
        assert!(pace.gap >= Duration::from_secs(20) && pace.gap_most <= Duration::from_secs(60) && pace.blocked >= Duration::from_secs(3 * 3600));
    }

    #[test]
    fn the_queue_waits_for_a_connection_that_does_not_count_its_data() {
        let rig = Rig::new("queue-metered");
        let body = pattern(CHUNK as usize);
        let server = serve(body.clone());
        // (The cache itself is on a metered connection as well: nothing that
        // is played is fetched, and the pins only when they may.)
        let cache = rig.cache(DEFAULT_LIMIT, true);
        let owner = Owner::new(&server, body.len(), Link::Offline);
        cache.start_downloads(owner.clone(), quick());
        cache.set_pinned(&ids(&["held-aaaaaa"]));
        wait("held: offline", || cache.downloads().held == Some(Held::Offline));
        *owner.link.lock().unwrap() = Link::Metered;
        cache.poke_downloads();
        wait("held: metered", || cache.downloads().held == Some(Held::Metered));
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(server.stats.requests.load(Ordering::SeqCst), 0, "not a single request");
        assert!(owner.located().is_empty(), "not even its stream was asked for");

        // Allowed on a metered connection: it comes.
        cache.set_pinned_on_metered(true);
        wait("fetched on the metered connection", || cache.path_of("held-aaaaaa").is_some());
        assert_eq!(cache.downloads().held, None);

        // Not allowed any more, then Wi-Fi: the next one waits for it.
        cache.set_pinned_on_metered(false);
        cache.set_pinned(&ids(&["held-aaaaaa", "held-bbbbbb"]));
        wait("held again", || cache.downloads().held == Some(Held::Metered));
        assert!(cache.path_of("held-bbbbbb").is_none());
        *owner.link.lock().unwrap() = Link::Free;
        cache.poke_downloads();
        wait("fetched on Wi-Fi", || cache.path_of("held-bbbbbb").is_some());
    }

    #[test]
    fn the_queue_stays_behind_what_is_played_and_outlives_a_change_of_the_queue() {
        let rig = Rig::new("queue-behind");
        let body = pattern(6 * CHUNK as usize);
        let server = serve(body.clone());
        server.stats.delay_ms.store(60, Ordering::SeqCst);
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let owner = Owner::new(&server, body.len(), Link::Free);
        cache.start_downloads(owner.clone(), quick());
        cache.set_pinned(&ids(&["behind-aaaa"]));
        wait("the pinned song is on its way", || matches!(cache.downloads().active, Some((_, done, _)) if done >= 1));
        assert!(!cache.busy(), "a pinned song in the background holds nothing up");
        assert!(server.stats.most_active.load(Ordering::SeqCst) <= STREAMS_BACKGROUND);

        // The DJ's queue changed: fetches for later are stopped, not this one.
        cache.cancel_later_except(&[]);
        // A song is played: the pinned one makes room until it is whole.
        let heard = cache.fetch("heard-aaaaa", source(&server, Some(body.len() as u64)), Priority::Now).unwrap();
        let pieces_before = match cache.downloads().active {
            Some((_, done, _)) => done,
            None => panic!("the pinned song is still being fetched"),
        };
        assert!(matches!(finish(&rig, heard), State::Done(_)));
        let pieces_after = cache.downloads().active.map_or(6, |(_, done, _)| done);
        assert!(pieces_after <= pieces_before + STREAMS_BACKGROUND, "it waited: {pieces_before} then {pieces_after}");
        wait("then it goes on", || cache.path_of("behind-aaaa").is_some());
        assert_eq!(std::fs::read(cache.path_of("behind-aaaa").unwrap()).unwrap(), body);

        // Asked for by a deck while it is fetched in the background: the same
        // download, with the deck's hurry.
        cache.set_pinned(&ids(&["behind-aaaa", "behind-bbbb"]));
        wait("the second is on its way", || cache.downloads().active.is_some_and(|(id, _, _)| id == "behind-bbbb"));
        let before = server.stats.requests.load(Ordering::SeqCst);
        let joined = cache.fetch("behind-bbbb", source(&server, Some(body.len() as u64)), Priority::Now).unwrap();
        assert!(matches!(finish(&rig, joined), State::Done(_)));
        assert!(server.stats.requests.load(Ordering::SeqCst) - before <= 6, "one download, not two");
    }

    #[test]
    fn a_song_that_cannot_be_fetched_does_not_hold_up_the_others_and_is_tried_again() {
        let rig = Rig::new("queue-failed");
        let body = pattern(CHUNK as usize / 2);
        let server = serve(body.clone());
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let owner = Owner::new(&server, body.len(), Link::Free);
        owner.broken.lock().unwrap().insert("broken-aaaa".to_owned());
        cache.start_downloads(owner.clone(), quick());
        cache.set_pinned(&ids(&["broken-aaaa", "fine-aaaaaa"]));
        wait("the other one", || cache.path_of("fine-aaaaaa").is_some());
        assert!(cache.path_of("broken-aaaa").is_none());
        assert_eq!(cache.downloads().failed, 1);
        // Tried again, later and later (150 ms, then 600 ms): not in a loop.
        std::thread::sleep(Duration::from_millis(500));
        let tries = owner.located().iter().filter(|id| *id == "broken-aaaa").count();
        assert!((2..=3).contains(&tries), "{tries} tries in half a second");
        // It has a stream again.
        owner.broken.lock().unwrap().clear();
        wait("fetched after all", || cache.path_of("broken-aaaa").is_some());
        assert_eq!(cache.downloads().failed, 0);
    }

    #[test]
    fn unpinning_stops_the_download_and_removing_deletes_the_files() {
        let rig = Rig::new("queue-remove");
        let body = pattern(4 * CHUNK as usize);
        let server = serve(body.clone());
        let cache = rig.cache(DEFAULT_LIMIT, false);
        let owner = Owner::new(&server, body.len(), Link::Free);
        cache.start_downloads(owner.clone(), quick());
        cache.set_pinned(&ids(&["remove-aaaa", "remove-bbbb"]));
        wait("both", || cache.downloads().on_disk.len() == 2);
        // One of them is playing: its file is left alone.
        cache.protect(&ids(&["remove-bbbb"]));
        assert_eq!(cache.remove_pinned(), body.len() as u64);
        assert!(cache.pinned().is_empty() && cache.path_of("remove-aaaa").is_none());
        assert!(!rig.dir.join("remove-aaaa.webm").exists());
        assert!(cache.path_of("remove-bbbb").is_some(), "what is played keeps its file");
        assert!(rig.cache(DEFAULT_LIMIT, false).pinned().is_empty(), "and nothing is pinned at the next run");

        // Unpinned while it is being fetched: the download stops.
        server.stats.delay_ms.store(80, Ordering::SeqCst);
        cache.set_pinned(&ids(&["remove-cccc"]));
        wait("on its way", || matches!(cache.downloads().active, Some((_, _, total)) if total > 0));
        cache.set_pinned(&[]);
        wait("stopped", || cache.downloads().active.is_none() && !cache.inner().jobs.contains_key("remove-cccc"));
        assert!(cache.path_of("remove-cccc").is_none());
        let asked = owner.located().len();
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(owner.located().len(), asked, "and it is not asked for again");
    }

    #[test]
    fn clearing_deletes_what_was_only_played_and_nothing_else() {
        let rig = Rig::new("clear");
        let body = pattern(300_000);
        let server = serve(body.clone());
        let cache = rig.cache(DEFAULT_LIMIT, false);
        cache.set_pinned(&ids(&["clear-liked"]));
        for id in ["clear-liked", "clear-old-1", "clear-old-2", "clear-heard"] {
            assert!(matches!(finish(&rig, cache.fetch(id, source(&server, Some(300_000)), Priority::Now).unwrap()), State::Done(_)));
        }
        // A fetch that stopped half-way: its partial file is not a cached song.
        std::fs::write(rig.dir.join("clear-part1.webm.part"), b"half").unwrap();
        cache.protect(&ids(&["clear-heard"]));
        assert_eq!(cache.unpinned_bytes(), 900_000, "the liked song does not count");

        assert_eq!(cache.clear_unpinned(), 600_000);
        assert!(cache.path_of("clear-old-1").is_none() && cache.path_of("clear-old-2").is_none());
        assert!(!rig.dir.join("clear-old-1.webm").exists() && !rig.dir.join("clear-old-2.webm").exists());
        assert!(cache.path_of("clear-liked").is_some(), "pinned: stays");
        assert!(cache.path_of("clear-heard").is_some(), "played now: stays");
        assert!(rig.dir.join("clear-part1.webm.part").exists(), "partial files are left alone");
        assert!(rig.dir.join(PINNED_FILE).exists());
        assert_eq!(cache.unpinned_bytes(), 300_000);
        assert_eq!(cache.clear_unpinned(), 0);
    }

    #[test]
    fn no_link_is_in_an_error() {
        assert_eq!(scrub("error sending request for url https://x.invalid/a?sig=secret refused"), "error sending request for url <link> refused");
    }
}
