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
//!   what plays, with a pause between two, and never drops them. Never on
//!   a connection that counts its data (a phone's hotspot), at most
//!   [`PINNED_CAP`] of them (the newest likes), and not for hours once the
//!   server pushed back.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use crate::audio_cache::AudioCache;
use crate::connect::auth::{ApiError, Store, now_ms};
use crate::mylib::{Doc, Lib, Write};
use crate::services::CoreServices;

/// How often the other devices' changes are asked for, while signed in and
/// the window is on screen (never otherwise).
const PULL_EVERY: Duration = Duration::from_secs(60);
/// The most the downloaded liked songs take on a computer: 4 GB. Over it,
/// the newest likes are the ones kept.
pub const PINNED_CAP: u64 = 4_000_000_000;
/// What a song is counted as before its size is known (about 5 MB).
const SONG_GUESS: u64 = 5_000_000;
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
/// The window is on screen: only then does time alone start a sync.
static VISIBLE: AtomicBool = AtomicBool::new(true);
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

/// The first of `pins` (the newest likes) that fit in `cap` bytes. `size`
/// is a song's size once its file is here; one not fetched yet counts as
/// the others do on average. At least one song is kept.
pub fn capped(pins: &[String], size: impl Fn(&str) -> Option<u64>, cap: u64) -> Vec<String> {
    let known: Vec<u64> = pins.iter().filter_map(|id| size(id)).collect();
    let guess = if known.is_empty() { SONG_GUESS } else { (known.iter().sum::<u64>() / known.len() as u64).max(1) };
    let mut total = 0u64;
    let mut kept = Vec::new();
    for id in pins {
        total = total.saturating_add(size(id).unwrap_or(guess));
        if total > cap && !kept.is_empty() {
            break;
        }
        kept.push(id.clone());
    }
    kept
}

/// Tells a cache which songs to keep: the liked ones, as many of the newest as fit under [`PINNED_CAP`].
pub fn pin_in(cache: &AudioCache, lib: &Lib) {
    // (Never in the background on a connection that counts its data: a phone's hotspot.)
    cache.set_pinned_on_metered(false);
    let pins = capped(&pins_of(lib), |id| cache.bytes_of(id), PINNED_CAP);
    if cache.pinned() != pins {
        cache.set_pinned(&pins);
    }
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

/// The window came on screen, or left it (hidden, minimized): off screen,
/// nothing is asked of the server on a timer. What changes here still goes up.
pub fn set_visible(on: bool) {
    if VISIBLE.swap(on, Ordering::AcqRel) != on && on {
        shared().kick.notify_one();
    }
}

pub fn social_on() -> bool {
    read(|lib| lib.social)
}

/// Friends and messages on or off (kept for the next launch).
pub fn set_social(on: bool) {
    if social_on() != on {
        edit(|lib| lib.social = on);
    }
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
            // (Songs fetched since the last look have their real size now.)
            pin(&lock(&shared.lib));
            wake();
        }
        // Time alone starts a sync only while signed in and on screen; a
        // change here, a sign-in or the window coming back wake it otherwise.
        let timed = store.signed_in() && VISIBLE.load(Ordering::Acquire);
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
            _ = tokio::time::sleep(wait), if timed => {}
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

/// Why the downloads wait, in place of [`line_of`]'s "Waiting".
pub fn line_held(line: String, held: Option<crate::audio_cache::Held>) -> String {
    use crate::audio_cache::Held;
    let Some(start) = line.strip_suffix("Waiting") else { return line };
    let why = match held {
        Some(Held::Metered) => "Paused on a metered connection",
        Some(Held::Offline) => "Waiting for a connection",
        Some(Held::Blocked) => "Paused for a few hours: YouTube asked to slow down",
        None => "Waiting",
    };
    format!("{start}{why}")
}

/// [`line_of`], and when not every liked song fits under the cap, that the newest are the ones kept.
pub fn line_with_cap(line: String, enabled: bool, pinned: usize, liked: usize) -> String {
    if enabled && pinned > 0 && pinned < liked {
        format!("{line} · The newest {pinned} of {liked} likes ({} at most)", size_text(PINNED_CAP))
    } else {
        line
    }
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
        line: line_with_cap(
            line_held(line_of(enabled, downloads.pinned, downloads.on_disk.len(), downloads.bytes, downloading, liked), downloads.held),
            enabled,
            downloads.pinned,
            liked,
        ),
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
        assert!(!cache.pinned_on_metered(), "never in the background on a metered connection");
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
    fn the_newest_likes_are_kept_under_the_cap() {
        let pins: Vec<String> = (0..10).map(|i| format!("song{i}")).collect();
        // Nothing fetched yet: each counts as about 5 MB.
        assert_eq!(capped(&pins, |_| None, 22_000_000).len(), 4);
        assert_eq!(capped(&pins, |_| None, PINNED_CAP), pins);
        // Sizes known: the newest that fit, in their order; the older ones are left out.
        let size = |id: &str| Some(if id == "song1" { 30 } else { 10 });
        assert_eq!(capped(&pins, size, 55), pins[..3].to_vec());
        // Some known: the others count as the known ones do on average (8 here).
        let some = |id: &str| (id == "song0" || id == "song2").then_some(8);
        assert_eq!(capped(&pins, some, 40).len(), 5);
        // One song bigger than the cap is still kept, alone.
        assert_eq!(capped(&pins, |_| Some(100), 50), pins[..1].to_vec());
        assert!(capped(&[], |_| None, 50).is_empty());
        // And the line says so.
        let line = line_with_cap("780 of 800 songs · 3.9 GB · Downloading".into(), true, 800, 1200);
        assert_eq!(line, "780 of 800 songs · 3.9 GB · Downloading · The newest 800 of 1200 likes (4.0 GB at most)");
        assert_eq!(line_with_cap("All 3 songs · 15 MB".into(), true, 3, 3), "All 3 songs · 15 MB");
        assert_eq!(line_with_cap("Off".into(), false, 0, 9), "Off");
    }

    #[test]
    fn the_downloads_are_said_in_a_line() {
        assert_eq!(line_of(false, 3, 1, 5, true, 3), "Off");
        assert_eq!(line_of(true, 0, 0, 0, false, 0), "Like a song to keep it on this computer");
        assert_eq!(line_of(true, 1, 1, 4_200_000, false, 1), "1 song · 4 MB");
        assert_eq!(line_of(true, 80, 80, 1_240_000_000, false, 80), "All 80 songs · 1.2 GB");
        assert_eq!(line_of(true, 80, 12, 340_000_000, true, 80), "12 of 80 songs · 340 MB · Downloading");
        assert_eq!(line_of(true, 2, 1, 1, false, 2), "1 of 2 songs · 1 MB · Waiting");
        use crate::audio_cache::Held;
        let waiting = || line_of(true, 2, 1, 1, false, 2);
        assert_eq!(line_held(waiting(), Some(Held::Metered)), "1 of 2 songs · 1 MB · Paused on a metered connection");
        assert_eq!(line_held(waiting(), Some(Held::Blocked)), "1 of 2 songs · 1 MB · Paused for a few hours: YouTube asked to slow down");
        assert_eq!(line_held(waiting(), Some(Held::Offline)), "1 of 2 songs · 1 MB · Waiting for a connection");
        assert_eq!(line_held("All 2 songs · 1 MB".into(), Some(Held::Metered)), "All 2 songs · 1 MB");
        assert_eq!(size_text(0), "0 MB");
    }
}
