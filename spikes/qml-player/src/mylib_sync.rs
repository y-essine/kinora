//! The listener's library ([`crate::mylib`]) while the app runs: the one
//! copy everyone reads and changes, its file, its sync with the Kinora
//! account, and the liked songs kept for playing without a connection.
//!
//! - The file is `kinora-library.json` beside the settings, written after
//!   every change.
//! - The sync runs on Kinora Connect's runtime with the account's one HTTP
//!   client ([`crate::connect::auth::Store`]): after every change here, on
//!   signing in, when asked ([`sync_now`]), and every [`PULL_EVERY`] for what
//!   the other devices did. Without an account, or without a connection, the
//!   changes wait.
//! - Offline: the liked songs are pinned in the audio cache
//!   ([`crate::audio_cache`]), which downloads them one at a time behind
//!   what plays and never drops them. A desktop's connection is taken as it
//!   is: the pins are fetched on any connection (the phone waits for Wi-Fi).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::audio_cache::AudioCache;
use crate::connect::auth::{ApiError, Store, now_ms};
use crate::mylib::{Doc, Lib, Write};
use crate::services::CoreServices;

/// How often the other devices' changes are asked for.
const PULL_EVERY: Duration = Duration::from_secs(60);
/// A push whose writes keep coming back stale gives up after this many rounds (until the next sync).
const ROUNDS: usize = 6;
const FILE: &str = "kinora-library.json";

struct Shared {
    lib: Mutex<Lib>,
    path: PathBuf,
    /// Wakes the sync.
    kick: tokio::sync::Notify,
    syncing: AtomicBool,
    /// The last sync did not reach the server.
    offline: AtomicBool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
static STARTED: AtomicBool = AtomicBool::new(false);
/// Tells the Qt side that the library or its downloads changed.
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// The real engine's services: the audio cache, and what a session started
/// from a song on disk knows of it. Not there in the demo.
static ENGINE: OnceLock<Arc<CoreServices>> = OnceLock::new();

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn shared() -> &'static Shared {
    SHARED.get_or_init(|| {
        let path = crate::settings::default_path().with_file_name(FILE);
        Shared { lib: Mutex::new(Lib::load(&path)), path, kick: tokio::sync::Notify::new(), syncing: AtomicBool::new(false), offline: AtomicBool::new(false) }
    })
}

fn wake() {
    if let Some(wake) = lock(&WAKE).as_ref() {
        wake();
    }
}

/// Who to tell (on any thread) that there is something new to show.
pub fn on_wake(call: Box<dyn Fn() + Send>) {
    *lock(&WAKE) = Some(call);
}

/// The real engine is up: its audio cache keeps the liked songs from now on.
pub fn install_engine(services: Arc<CoreServices>) {
    if ENGINE.set(services).is_ok() {
        pin(&lock(&shared().lib));
    }
}

fn cache() -> Option<Arc<AudioCache>> {
    ENGINE.get().map(|services| services.tracks().cache.clone())
}

/// The songs the cache keeps: the liked ones, newest first, or none when
/// downloads are off.
pub fn pins_of(lib: &Lib) -> Vec<String> {
    if !lib.download_likes {
        return Vec::new();
    }
    lib.liked().iter().map(|liked| liked.track.id.clone()).collect()
}

/// Tells a cache which songs to keep.
pub fn pin_in(cache: &AudioCache, lib: &Lib) {
    // (A desktop has no cellular to save: any connection will do.)
    cache.set_pinned_on_metered(true);
    cache.set_pinned(&pins_of(lib));
}

fn pin(lib: &Lib) {
    if let Some(cache) = cache() {
        pin_in(&cache, lib);
    }
}

/// Reads the library.
pub fn read<T>(look: impl FnOnce(&Lib) -> T) -> T {
    look(&lock(&shared().lib))
}

/// Changes the library: kept, pinned, shown, and sent to the account.
pub fn edit<T>(change: impl FnOnce(&mut Lib) -> T) -> T {
    let shared = shared();
    let out = {
        let mut lib = lock(&shared.lib);
        let out = change(&mut lib);
        lib.save(&shared.path);
        pin(&lib);
        out
    };
    wake();
    shared.kick.notify_one();
    out
}

/// The app is about to start with this song: when its file is on disk it
/// plays even if its radio cannot be had (no connection).
pub fn remember(track: &kinora_core::dj::Track) {
    if let Some(services) = ENGINE.get() {
        services.remember(track.clone());
    }
}

/// `off`: no account to sync with; `syncing`; `offline`: the last try did
/// not reach the server; `ok`.
pub fn state() -> &'static str {
    let shared = shared();
    if !crate::connect::store().is_some_and(|store| store.signed_in()) {
        "off"
    } else if shared.syncing.load(Ordering::Relaxed) {
        "syncing"
    } else if shared.offline.load(Ordering::Relaxed) {
        "offline"
    } else {
        "ok"
    }
}

/// Starts the sync (once). Nothing runs without Kinora Connect.
pub fn start() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(store) = crate::connect::store() else { return };
    crate::connect::spawn(run(store));
}

/// Syncs now rather than at the next turn (a screen that shows the library opened).
pub fn sync_now() {
    shared().kick.notify_one();
}

async fn run(store: Arc<Store>) {
    let shared = shared();
    let mut signs = store.signs();
    let mut failures = 0u32;
    loop {
        signs.borrow_and_update();
        if store.signed_in() {
            shared.syncing.store(true, Ordering::Relaxed);
            wake();
            let done = sync_once(&store).await;
            shared.syncing.store(false, Ordering::Relaxed);
            shared.offline.store(matches!(done, Err(ApiError::Offline)), Ordering::Relaxed);
            failures = if done.is_ok() { 0 } else { failures + 1 };
            wake();
        }
        // (After a failure: sooner than the usual turn at first, never more often than it.)
        let wait = if failures == 0 { PULL_EVERY } else { Duration::from_secs(5).saturating_mul(1 << failures.min(4)).min(PULL_EVERY) };
        tokio::select! {
            _ = shared.kick.notified() => {
                // A few changes in a row (a playlist being filled) go up together.
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            changed = signs.changed() => {
                if changed.is_err() {
                    return;
                }
                failures = 0;
                wake();
            }
            _ = tokio::time::sleep(wait) => {}
        }
    }
}

fn docs(value: &Value) -> Vec<Doc> {
    value.as_array().map(|list| list.iter().filter_map(|doc| serde_json::from_value(doc.clone()).ok()).collect()).unwrap_or_default()
}

/// One sync: push, then pull. Only [`Lib`]'s steps decide what happens to the data.
async fn sync_once(store: &Store) -> Result<(), ApiError> {
    let shared = shared();
    let Some(user) = store.user() else { return Ok(()) };
    {
        let mut lib = lock(&shared.lib);
        lib.account(&user.id);
        lib.save(&shared.path);
    }
    for _ in 0..ROUNDS {
        let chunks: Vec<Vec<Write>> = lock(&shared.lib).pending();
        let mut again = false;
        for chunk in chunks {
            let body = json!({ "writes": chunk.iter().map(Write::json).collect::<Vec<_>>() });
            let answer = store.call(reqwest::Method::POST, "/v1/library/batch", Some(body)).await?;
            let conflicts = answer.get("conflicts").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut lib = lock(&shared.lib);
            again |= lib.pushed(&chunk, &docs(&answer["written"]), &conflicts);
            lib.save(&shared.path);
        }
        if !again {
            break;
        }
    }
    loop {
        let cursor = lock(&shared.lib).cursor();
        let page = store.call(reqwest::Method::GET, &format!("/v1/library?since={cursor}&limit=500"), None).await?;
        let changes = docs(&page["changes"]);
        let next = page.get("cursor").and_then(Value::as_i64).unwrap_or(cursor);
        let changed = {
            let mut lib = lock(&shared.lib);
            let changed = lib.pulled(&changes, next);
            if changed || next != cursor {
                lib.save(&shared.path);
            }
            if changed {
                pin(&lib);
            }
            changed
        };
        if changed {
            wake();
        }
        if page.get("more").and_then(Value::as_bool) != Some(true) || next == cursor {
            return Ok(());
        }
    }
}

/// How the songs kept for playing without a connection are doing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Offline {
    /// There is an audio cache (not in the demo).
    pub supported: bool,
    pub enabled: bool,
    pub pinned: usize,
    /// The liked songs whose file is whole on disk.
    pub on_disk: Vec<String>,
    /// Their size, in bytes.
    pub bytes: u64,
    /// The size of the songs that were only played, in bytes.
    pub cached: u64,
    pub downloading: bool,
    /// One line on where the downloads stand.
    pub line: String,
}

/// "1.2 GB", "340 MB".
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes >= 1_000_000 {
        format!("{} MB", (bytes as f64 / 1e6).round())
    } else if bytes > 0 {
        "1 MB".to_owned()
    } else {
        "0 MB".to_owned()
    }
}

/// "12 of 80 songs · 340 MB · Downloading".
pub fn line_of(enabled: bool, pinned: usize, have: usize, bytes: u64, downloading: bool, liked: usize) -> String {
    let songs = |count: usize| if count == 1 { "song" } else { "songs" };
    if !enabled {
        return "Off".to_owned();
    }
    if pinned == 0 {
        return if liked == 0 { "Like a song to keep it on this computer".to_owned() } else { format!("{liked} liked {}", songs(liked)) };
    }
    if have >= pinned {
        return if pinned == 1 { format!("1 song · {}", size_text(bytes)) } else { format!("All {pinned} songs · {}", size_text(bytes)) };
    }
    let so_far = format!("{have} of {pinned} {} · {}", songs(pinned), size_text(bytes));
    if downloading { format!("{so_far} · Downloading") } else { format!("{so_far} · Waiting") }
}

pub fn offline() -> Offline {
    let (enabled, liked) = read(|lib| (lib.download_likes, lib.likes.len()));
    let Some(cache) = cache() else {
        return Offline { enabled, line: line_of(enabled, 0, 0, 0, false, liked), ..Offline::default() };
    };
    let downloads = cache.downloads();
    let downloading = downloads.active.is_some() || (downloads.on_disk.len() + downloads.failed < downloads.pinned && downloads.held.is_none());
    Offline {
        supported: true,
        enabled,
        pinned: downloads.pinned,
        line: line_of(enabled, downloads.pinned, downloads.on_disk.len(), downloads.bytes, downloading, liked),
        on_disk: downloads.on_disk,
        bytes: downloads.bytes,
        cached: cache.unpinned_bytes(),
        downloading,
    }
}

/// Liked songs are downloaded and kept, or not (their files then stay until
/// the cache wants the room).
pub fn set_download_likes(on: bool) {
    edit(|lib| lib.download_likes = on);
}

/// Deletes the downloaded songs and stops keeping likes here (until it is
/// turned on again). They stay liked. Returns the bytes freed.
pub fn remove_downloads() -> u64 {
    // (The files first, while the cache still knows which they are.)
    let freed = cache().map_or(0, |cache| cache.remove_pinned());
    edit(|lib| lib.download_likes = false);
    freed
}

/// Deletes the cached songs that are not liked (what plays or is queued stays).
pub fn clear_cached() -> u64 {
    let freed = cache().map_or(0, |cache| cache.clear_unpinned());
    wake();
    freed
}

/// Milliseconds since 1970, for a like or a playlist made now.
pub fn now() -> f64 {
    now_ms()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mylib::tests::song;

    #[test]
    fn the_liked_songs_are_the_pins_newest_first_and_stay_when_the_cache_is_cleared() {
        let dir = std::env::temp_dir().join(format!("kq-mylib-pins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for id in ["likedold001", "likednew002", "justplayed3"] {
            std::fs::write(dir.join(format!("{id}.webm")), vec![0u8; 1000]).unwrap();
        }
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // (A limit smaller than one song: only what is pinned can stay.)
        let cache = AudioCache::new(dir.clone(), 500, runtime.handle().clone(), || true);
        let mut lib = Lib::new();
        lib.toggle_like(song("likedold001"), 1.0);
        lib.toggle_like(song("likednew002"), 2.0);
        lib.toggle_like(song("notondisk04"), 3.0);
        assert_eq!(pins_of(&lib), ["notondisk04", "likednew002", "likedold001"]);
        pin_in(&cache, &lib);
        assert_eq!(cache.pinned(), pins_of(&lib));
        assert!(cache.pinned_on_metered(), "a desktop downloads on any connection");
        let downloads = cache.downloads();
        assert_eq!((downloads.pinned, downloads.on_disk.len(), downloads.bytes), (3, 2, 2000));
        // The size limit and Clear take what was only played, never a like.
        cache.evict();
        cache.clear_unpinned();
        assert!(cache.has("likedold001") && cache.has("likednew002") && !cache.has("justplayed3"));
        // A like taken back hands its file to the limit; downloads off pins nothing.
        lib.toggle_like(song("likedold001"), 4.0);
        pin_in(&cache, &lib);
        assert!(!cache.has("likedold001") && cache.has("likednew002"));
        lib.download_likes = false;
        assert!(pins_of(&lib).is_empty());
        pin_in(&cache, &lib);
        assert!(cache.pinned().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_downloads_are_said_in_a_line() {
        assert_eq!(line_of(false, 3, 1, 5, true, 3), "Off");
        assert_eq!(line_of(true, 0, 0, 0, false, 0), "Like a song to keep it on this computer");
        assert_eq!(line_of(true, 1, 1, 4_200_000, false, 1), "1 song · 4 MB");
        assert_eq!(line_of(true, 80, 80, 1_240_000_000, false, 80), "All 80 songs · 1.2 GB");
        assert_eq!(line_of(true, 80, 12, 340_000_000, true, 80), "12 of 80 songs · 340 MB · Downloading");
        assert_eq!(line_of(true, 2, 1, 1, false, 2), "1 of 2 songs · 1 MB · Waiting");
        assert_eq!(size_text(0), "0 MB");
    }
}
