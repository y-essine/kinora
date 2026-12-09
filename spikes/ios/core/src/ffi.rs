//! The C API the app's Swift module calls. Everything crosses as JSON text:
//! strings returned here are freed with [`kinora_free`].
//!
//! - `kinora_start(home, listener)`: starts the DJ once; `listener` is called
//!   (from the DJ thread) whenever there is something new to show.
//! - `kinora_command(json)`: `{"cmd": "toggle"}`, see [`Wire`].
//! - `kinora_snapshot()`: the engine's newest state ([`Snapshot`]).
//! - `kinora_search(query)`: blocks; `{"tracks": [...], ...}` or `{"error": "..."}`.
//! - `kinora_lyrics(request)`: blocks; synced lyrics from LRCLIB, see [`crate::lyrics`].

use std::ffi::{CStr, CString, c_char};
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use kinora_core::dj::{Artist, DjSeed, Track, TrackKind};
use serde::Deserialize;

use crate::engine::api::{Command, DjDriver, Energy, Phase, Snapshot, Transition};
use crate::engine::decode::MpvDecoder;
use crate::engine::dj::DjEngine;
use crate::engine::mpv_deck::MpvDeck;
use crate::library::{Backend, CoreBackend, Item};
use crate::services::CoreServices;
use crate::settings::{Saver, Settings};

const TICK: Duration = Duration::from_millis(20);
const IDLE_TICK: Duration = Duration::from_millis(250);
/// How often progress alone is told to the app.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
const START_VOLUME: f64 = 0.5;
/// Blend over 4 bars: what mixes best on the phone so far (the user's pick, 2026-12-09).
const START_FADE_BARS: u32 = 4;
const START_TRANSITION: Transition = Transition::Blend;

struct App {
    commands: Mutex<Sender<Command>>,
    latest: Arc<Mutex<Snapshot>>,
    library: CoreBackend,
    saver: Saver,
}

static APP: OnceLock<App> = OnceLock::new();

/// One command from the app.
#[derive(Debug, Deserialize)]
#[serde(tag = "cmd", rename_all = "camelCase")]
enum Wire {
    /// A session from a video id, a playlist id or a link.
    Start { seed: String },
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Seek { seconds: f64 },
    Volume { level: f64 },
    FadeBars { bars: u32 },
    MatchBeats { on: bool },
    Transition { transition: Transition },
    Energy { energy: Energy },
    /// Crossfades into this track now.
    PlayNow { item: Item },
    PlayNext { item: Item },
    Enqueue { item: Item },
    Remove { id: String },
    MoveTo { id: String, index: usize },
    Flag { note: String },
}

fn track_of(item: Item) -> Track {
    Track {
        id: item.iid,
        title: item.title,
        artists: (!item.subtitle.is_empty())
            .then(|| Artist { name: item.subtitle.split(" • ").next().unwrap_or_default().to_owned(), channel_id: None })
            .into_iter()
            .collect(),
        album: None,
        duration: (item.seconds.is_finite() && item.seconds > 0.0).then(|| Duration::from_secs_f64(item.seconds)),
        thumbnail: item.cover.parse().ok(),
        year: None,
        kind: TrackKind::Video,
    }
}

fn seed_of(text: &str) -> Option<DjSeed> {
    let text = text.trim();
    if text == "mymix" {
        return Some(DjSeed::MyMix);
    }
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if text.len() == 11 && text.chars().all(is_id) {
        return Some(DjSeed::Video(text.to_owned()));
    }
    if let Some((_, rest)) = text.split_once("list=") {
        return DjSeed::playlist(rest.split(['&', '#']).next().unwrap_or(""), None);
    }
    if let Some((_, rest)) = text.split_once("v=").or_else(|| text.split_once("youtu.be/")) {
        let id: String = rest.chars().take_while(|&c| is_id(c)).collect();
        return (id.len() == 11).then_some(DjSeed::Video(id));
    }
    DjSeed::playlist(text, None)
}

fn commands_of(wire: Wire) -> Vec<Command> {
    match wire {
        Wire::Start { seed } => seed_of(&seed).map(Command::Start).into_iter().collect(),
        Wire::Play => vec![Command::Play],
        Wire::Pause => vec![Command::Pause],
        Wire::Toggle => vec![Command::TogglePlay],
        Wire::Next => vec![Command::Next],
        Wire::Previous => vec![Command::Previous],
        Wire::Seek { seconds } => vec![Command::Seek(seconds)],
        Wire::Volume { level } => vec![Command::SetMaster(level.clamp(0.0, 1.0))],
        Wire::FadeBars { bars } => vec![Command::SetFadeBars(bars)],
        Wire::MatchBeats { on } => vec![Command::SetMatchBeats(on)],
        Wire::Transition { transition } => vec![Command::SetTransition(transition)],
        Wire::Energy { energy } => vec![Command::SetEnergy(energy)],
        Wire::PlayNow { item } => vec![Command::PlayNextTrack(track_of(item)), Command::Next],
        Wire::PlayNext { item } => vec![Command::PlayNextTrack(track_of(item))],
        Wire::Enqueue { item } => vec![Command::Enqueue(track_of(item))],
        Wire::Remove { id } => vec![Command::Remove(id)],
        Wire::MoveTo { id, index } => vec![Command::MoveTo(id, index)],
        Wire::Flag { note } => vec![Command::Flag(note)],
    }
}

/// Points the XDG folders the shared code uses into the app's sandbox
/// (`$HOME/Library/...`); the container's top level is not writable.
fn use_sandbox(home: &str) {
    let library = PathBuf::from(home).join("Library");
    let support = library.join("Application Support");
    for (name, dir) in [
        ("XDG_CACHE_HOME", library.join("Caches")),
        ("XDG_CONFIG_HOME", support.join("config")),
        ("XDG_STATE_HOME", support.join("state")),
    ] {
        let _ = std::fs::create_dir_all(&dir);
        // SAFETY: called once, before any thread of ours reads the environment.
        unsafe { std::env::set_var(name, dir) };
    }
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("kinora")
}

type Listener = extern "C" fn();

/// Where the signed-in account's cookies (Netscape cookies.txt) are kept.
fn cookies_path() -> PathBuf {
    support_dir().join("youtube-cookies.txt")
}

/// The app's own files (settings live in their own folder).
fn support_dir() -> PathBuf {
    let dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("kinora");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn start(home: &str, listener: Option<Listener>) -> Result<App, String> {
    use_sandbox(home);
    if cookies_path().exists() {
        crate::account::Account::shared().set(&format!("file:{}", cookies_path().display()));
    }
    let services = CoreServices::new(cache_dir(), crate::account::Account::shared(), Arc::new(MpvDecoder))?;
    crate::decks::install(services.streams());
    let mut engine = DjEngine::new(MpvDeck::new()?, MpvDeck::new()?, Arc::new(services));
    let path = crate::settings::default_path();
    let saved = Settings::load(&path);
    engine.command(Command::SetMaster(saved.volume.unwrap_or(START_VOLUME)));
    engine.command(Command::SetFadeBars(saved.fade_bars.unwrap_or(START_FADE_BARS)));
    engine.command(Command::SetMatchBeats(saved.match_beats.unwrap_or(true)));
    if let Some(on) = saved.start_on_beat {
        engine.command(Command::SetStartOnBeat(on));
    }
    engine.command(Command::SetTransition(saved.transition.unwrap_or(START_TRANSITION)));
    if let Some(energy) = saved.energy {
        engine.command(Command::SetEnergy(energy));
    }
    engine.command(Command::SetDevLog(saved.dev_log.unwrap_or_default()));
    let saver = Saver::spawn(path, Settings::of(&engine.snapshot()));
    let latest = Arc::new(Mutex::new(engine.snapshot()));
    let commands = drive(Box::new(engine), Arc::clone(&latest), saver.clone(), listener);
    let library = CoreBackend::new(cache_dir().join("library"), crate::account::Account::shared())?;
    Ok(App { commands: Mutex::new(commands), latest, library, saver })
}

/// The DJ's thread: commands at once, a tick every 20 ms while playing, and
/// the listener told of changes (progress at most ten times a second).
fn drive(
    mut driver: Box<dyn DjDriver>,
    latest: Arc<Mutex<Snapshot>>,
    saver: Saver,
    listener: Option<Listener>,
) -> Sender<Command> {
    let (commands, inbox) = mpsc::channel::<Command>();
    std::thread::Builder::new()
        .name("kq-dj".into())
        .spawn(move || {
            let mut due = Instant::now();
            let mut told = Instant::now();
            let mut behind = false;
            let mut kept = Settings::of(&latest.lock().unwrap_or_else(|e| e.into_inner()));
            loop {
                let mut changed = false;
                match inbox.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(command) => {
                        driver.command(command);
                        changed = true;
                        due = Instant::now();
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
                let now = Instant::now();
                if now >= due {
                    driver.tick();
                }
                let snapshot = driver.snapshot();
                let busy = !matches!(snapshot.phase, Phase::Idle | Phase::Paused | Phase::Error);
                if now >= due {
                    due = now + if busy { TICK } else { IDLE_TICK };
                }
                let settings = Settings::of(&snapshot);
                {
                    let mut shared = latest.lock().unwrap_or_else(|e| e.into_inner());
                    let mut old = std::mem::replace(&mut *shared, snapshot);
                    behind |= old.position != shared.position || old.mix != shared.mix || old.beat != shared.beat;
                    (old.position, old.mix, old.beat) = (shared.position, shared.mix, shared.beat);
                    changed |= old != *shared;
                }
                if settings != kept {
                    kept = settings;
                    saver.offer(settings);
                }
                if changed || (behind && now.duration_since(told) >= PROGRESS_EVERY) {
                    told = now;
                    behind = false;
                    if let Some(listener) = listener {
                        listener();
                    }
                }
            }
        })
        .expect("the DJ thread starts");
    commands
}

fn text_of(ptr: *const c_char) -> Option<String> {
    // SAFETY: the caller passes a NUL-terminated string or null.
    (!ptr.is_null()).then(|| unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned())
}

fn give(text: String) -> *mut c_char {
    CString::new(text.replace('\0', "")).map(CString::into_raw).unwrap_or(std::ptr::null_mut())
}

fn error_json(error: &str) -> *mut c_char {
    give(serde_json::json!({ "error": error }).to_string())
}

/// Starts the DJ (once). Returns null, or an error message to free.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_start(home: *const c_char, listener: Option<Listener>) -> *mut c_char {
    if APP.get().is_some() {
        return std::ptr::null_mut();
    }
    let Some(home) = text_of(home) else { return give("no home folder".into()) };
    match start(&home, listener) {
        Ok(app) => {
            let _ = APP.set(app);
            std::ptr::null_mut()
        }
        Err(e) => give(e),
    }
}

/// Applies one command (JSON). Returns null, or an error message to free.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_command(json: *const c_char) -> *mut c_char {
    let Some(app) = APP.get() else { return give("not started".into()) };
    let Some(json) = text_of(json) else { return give("no command".into()) };
    let wire: Wire = match serde_json::from_str(&json) {
        Ok(wire) => wire,
        Err(e) => return give(format!("bad command {json}: {e}")),
    };
    let commands = commands_of(wire);
    if commands.is_empty() {
        return give(format!("nothing to play in {json}"));
    }
    let sender = app.commands.lock().unwrap_or_else(|e| e.into_inner());
    for command in commands {
        if sender.send(command).is_err() {
            return give("the DJ stopped".into());
        }
    }
    std::ptr::null_mut()
}

/// The engine's newest state as JSON (free it).
#[unsafe(no_mangle)]
pub extern "C" fn kinora_snapshot() -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let latest = app.latest.lock().unwrap_or_else(|e| e.into_inner());
    serde_json::to_string(&*latest).map(give).unwrap_or_else(|e| error_json(&e.to_string()))
}

/// Searches YouTube (blocks: call it off the main thread). JSON (free it).
#[unsafe(no_mangle)]
pub extern "C" fn kinora_search(query: *const c_char) -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let Some(query) = text_of(query) else { return error_json("no query") };
    match app.library.search(&query) {
        Ok(found) => serde_json::to_string(&found).map(give).unwrap_or_else(|e| error_json(&e.to_string())),
        Err(e) => error_json(&e),
    }
}

/// Lyrics for `{"title", "artist", "album"?, "duration"}` (blocks: call it off the main thread).
/// JSON `{"status": "synced" | "plain" | "instrumental" | "none" | "error", ...}` (free it).
#[unsafe(no_mangle)]
pub extern "C" fn kinora_lyrics(request: *const c_char) -> *mut c_char {
    let reply = match (APP.get(), text_of(request)) {
        (None, _) => r#"{"status":"error","message":"not started"}"#.to_string(),
        (_, None) => r#"{"status":"error","message":"no request"}"#.to_string(),
        (Some(_), Some(request)) => crate::lyrics::find_json(&cache_dir().join("lyrics"), &request),
    };
    give(reply)
}

/// Saves any setting still waiting; call when the app goes to the background.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_flush() {
    if let Some(app) = APP.get() {
        app.saver.flush();
    }
}

/// Frees a string this library returned.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: made by CString::into_raw here, freed once.
        drop(unsafe { CString::from_raw(text) });
    }
}

/// The Decks view opened (`true`) or closed.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_decks_watch(on: bool) {
    crate::decks::watch(on);
}

/// Both decks now, with their tracks' analyses (JSON; free it).
#[unsafe(no_mangle)]
pub extern "C" fn kinora_decks() -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let snapshot = app.latest.lock().unwrap_or_else(|e| e.into_inner()).clone();
    crate::decks::text_ptr(crate::decks::now(&snapshot))
}

/// A track's waveform so far (JSON; free it).
#[unsafe(no_mangle)]
pub extern "C" fn kinora_waveform(id: *const c_char) -> *mut c_char {
    let Some(id) = text_of(id) else { return error_json("no id") };
    crate::decks::text_ptr(crate::decks::waveform_of(&id))
}

fn page_json(page: Result<crate::library::FeedPage, String>) -> *mut c_char {
    match page {
        Ok(page) => give(
            serde_json::json!({ "videos": page.videos, "lists": page.lists, "chips": page.chips, "next": page.next }).to_string(),
        ),
        Err(e) => error_json(&e),
    }
}

/// The account's Home: a chip's feed (`chip` its token, or null for the first).
/// Blocks. JSON `{videos, lists, chips, next}` or `{error}`.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_home(chip: *const c_char) -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let chip = text_of(chip).filter(|c| !c.is_empty());
    page_json(app.library.home(chip.as_deref()))
}

/// The next page of a feed. Blocks.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_home_more(token: *const c_char) -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let Some(token) = text_of(token) else { return error_json("no token") };
    page_json(app.library.more(&token))
}

/// The account's playlists (Liked and Watch Later among them). Blocks.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_playlists() -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    match app.library.playlists() {
        Ok(items) => give(serde_json::json!({ "items": items }).to_string()),
        Err(e) => error_json(&e),
    }
}

/// The playlist id an album plays as. Blocks.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_album(id: *const c_char) -> *mut c_char {
    let Some(app) = APP.get() else { return error_json("not started") };
    let Some(id) = text_of(id) else { return error_json("no id") };
    match app.library.album(&id) {
        Ok(list) => give(serde_json::json!({ "playlist": list }).to_string()),
        Err(e) => error_json(&e),
    }
}

/// Where the app writes the cookies after signing in.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_cookies_path() -> *mut c_char {
    give(cookies_path().display().to_string())
}

/// Signs in with the cookies now in [`cookies_path`] (`on`), or signs out
/// and deletes them.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_set_signed_in(on: bool) {
    let path = cookies_path();
    if on && path.exists() {
        crate::account::Account::shared().set(&format!("file:{}", path.display()));
    } else {
        let _ = std::fs::remove_file(&path);
        crate::account::Account::shared().set("");
    }
}

/// Whether an account is set up.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_signed_in() -> bool {
    crate::account::Account::shared().get().is_connected()
}

fn kept_path(name: &str) -> Option<PathBuf> {
    let safe = !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| support_dir().join(format!("kept-{name}.json")))
}

/// Keeps `text` under `name` (letters, digits, - and _), for the next start.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_keep(name: *const c_char, text: *const c_char) {
    if let (Some(path), Some(text)) = (text_of(name).as_deref().and_then(kept_path), text_of(text)) {
        let _ = std::fs::write(path, text);
    }
}

/// What was kept under `name`, or null.
#[unsafe(no_mangle)]
pub extern "C" fn kinora_kept(name: *const c_char) -> *mut c_char {
    text_of(name)
        .as_deref()
        .and_then(kept_path)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(give)
        .unwrap_or(std::ptr::null_mut())
}
