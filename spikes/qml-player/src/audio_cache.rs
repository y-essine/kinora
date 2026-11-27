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
//! Links and headers are only used here, never logged or put in an error.

use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::sync::watch;

/// The size of one range request.
pub const CHUNK: u64 = 1 << 20;
/// Requests in flight for a track that is heard (or about to be).
const STREAMS_NOW: usize = 6;
/// ...and for one that is only coming up.
const STREAMS_LATER: usize = 2;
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
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Metered => f.write_str("metered connection"),
            Self::Expired => f.write_str("the link expired"),
            Self::Cancelled => f.write_str("cancelled"),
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
        if self.priority.load(Ordering::Relaxed) == 0 { Priority::Now } else { Priority::Later }
    }

    fn set(&self, priority: Priority) {
        self.priority.store(u8::from(priority == Priority::Later), Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Inner {
    complete: HashMap<String, Complete>,
    jobs: HashMap<String, Arc<Job>>,
    /// Never dropped by the size limit.
    protected: HashSet<String>,
}

pub struct AudioCache {
    dir: PathBuf,
    limit: u64,
    handle: Handle,
    metered: Box<dyn Fn() -> bool + Send + Sync>,
    client: OnceLock<reqwest::Client>,
    inner: Mutex<Inner>,
}

/// What the `.part.map` file says.
#[derive(Serialize, Deserialize)]
struct PartMap {
    size: u64,
    chunk: u64,
    key: String,
    done: Vec<u32>,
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
        });
        cache.scan();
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
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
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
                if priority == Priority::Now {
                    job.set(Priority::Now);
                }
                return Ok(job.state.subscribe());
            }
            if (self.metered)() {
                return Err(Error::Metered);
            }
            let job = Arc::new(Job {
                priority: AtomicU8::new(u8::from(priority == Priority::Later)),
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

    /// A song is being fetched (heard or coming up).
    pub fn busy(&self) -> bool {
        !self.inner().jobs.is_empty()
    }

    fn busy_now(&self) -> bool {
        self.inner().jobs.values().any(|job| job.priority() == Priority::Now)
    }

    // ---- The size limit ----

    /// Drops the least recently used whole files until the folder fits.
    pub fn evict(&self) {
        let mut inner = self.inner();
        let mut total: u64 = inner.complete.values().map(|entry| entry.size).sum();
        if total <= self.limit {
            return;
        }
        let mut order: Vec<(String, SystemTime)> =
            inner.complete.iter().map(|(id, entry)| (id.clone(), entry.used)).collect();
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
            let streams = match job.priority() {
                Priority::Now => STREAMS_NOW,
                Priority::Later => STREAMS_LATER,
            };
            // Behind a song that is heard, a fetch that only prepares waits.
            if slot >= streams || (job.priority() == Priority::Later && self.busy_now()) {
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

    #[test]
    fn no_link_is_in_an_error() {
        assert_eq!(scrub("error sending request for url https://x.invalid/a?sig=secret refused"), "error sending request for url <link> refused");
    }
}
