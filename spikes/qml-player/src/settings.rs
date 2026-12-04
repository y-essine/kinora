//! What the user sets and expects to find again: volume, crossfade length and
//! the two beat options, kept in a small JSON file under
//! `$XDG_CONFIG_HOME/kinora-qml/` (`~/.config/kinora-qml/`).
//!
//! Loading never fails: a missing, unreadable or damaged file, or a value out
//! of range, just leaves the default for that setting. Saving is the job of
//! [`Saver`]: the DJ thread hands it the current values (cheap, never blocks
//! on the disk), and a thread of its own writes them once they have been
//! still for a moment, to a temporary file that is then renamed over the old
//! one, so a crash or a power cut never leaves half a file.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::engine::api::{Energy, Snapshot, Transition};

/// How long the values have to stay as they are before they are written.
const QUIET: Duration = Duration::from_millis(600);
/// A slider that never rests is written at least this often.
const LONGEST_WAIT: Duration = Duration::from_secs(3);
const FILE: &str = "settings.json";

/// What is remembered. `None`: not set yet, so the program's own default holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Linear amplitude, `0.0..=1.0`.
    pub volume: Option<f64>,
    /// Seconds, `0.0..=12.0`.
    pub crossfade: Option<f64>,
    /// How many bars a mix lasts, one of 0 (cuts), 4, 8 or 16; wins over `crossfade`.
    pub fade_bars: Option<u32>,
    pub match_beats: Option<bool>,
    pub start_on_beat: Option<bool>,
    /// How the outgoing track leaves a mix.
    pub transition: Option<Transition>,
    pub energy: Option<Energy>,
    pub dev_log: Option<crate::devlog::Level>,
}

impl Settings {
    /// What a snapshot says is set now.
    pub fn of(snapshot: &Snapshot) -> Self {
        Self {
            volume: Some(snapshot.master),
            crossfade: Some(snapshot.crossfade),
            fade_bars: Some(snapshot.fade_bars),
            match_beats: Some(snapshot.match_beats),
            start_on_beat: Some(snapshot.start_on_beat),
            transition: Some(snapshot.transition),
            energy: Some(snapshot.energy),
            dev_log: Some(snapshot.dev_log),
        }
        .sane()
    }

    /// Drops what cannot be right (not a number, out of range).
    fn sane(self) -> Self {
        let within = |v: Option<f64>, max: f64| v.filter(|v| v.is_finite() && (0.0..=max).contains(v));
        Self {
            volume: within(self.volume, 1.0),
            crossfade: within(self.crossfade, 12.0),
            fade_bars: self.fade_bars.filter(|bars| crate::engine::api::FADE_BAR_CHOICES.contains(bars)),
            ..self
        }
    }

    /// The values in `text`, whatever else it says; nothing for text that is no JSON object.
    pub fn parse(text: &str) -> Self {
        // Field by field, so one wrongly typed value costs only itself.
        let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(text) else {
            return Self::default();
        };
        Self {
            volume: map.get("volume").and_then(|v| v.as_f64()),
            crossfade: map.get("crossfade").and_then(|v| v.as_f64()),
            fade_bars: map.get("fade_bars").and_then(|v| v.as_u64()).and_then(|v| u32::try_from(v).ok()),
            match_beats: map.get("match_beats").and_then(|v| v.as_bool()),
            start_on_beat: map.get("start_on_beat").and_then(|v| v.as_bool()),
            transition: map.get("transition").and_then(|v| v.as_str()).and_then(Transition::from_name),
            energy: map.get("energy").and_then(|v| v.as_str()).and_then(Energy::from_name),
            dev_log: map.get("dev_log").and_then(|v| v.as_str()).and_then(crate::devlog::Level::from_name),
        }
        .sane()
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    fn to_text(self) -> String {
        let mut text = serde_json::to_string_pretty(&self).unwrap_or_else(|_| "{}".into());
        text.push('\n');
        text
    }

    /// Writes next to `path` and renames over it.
    pub fn save(self, path: &Path) -> std::io::Result<()> {
        let dir = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(dir)?;
        let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
        let written = std::fs::write(&temporary, self.to_text()).and_then(|()| std::fs::rename(&temporary, path));
        if written.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        written
    }
}

/// `$XDG_CONFIG_HOME/kinora-qml/settings.json`, else `~/.config/kinora-qml/settings.json`.
pub fn default_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("kinora-qml").join(FILE)
}

struct State {
    /// Waiting to be written, and since when the first of its changes came.
    pending: Option<(Settings, Instant)>,
    changed: Instant,
    /// What the file holds, as far as is known.
    written: Settings,
}

struct Shared {
    path: PathBuf,
    state: Mutex<State>,
    wake: Condvar,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes settings in the background, a moment after they stop changing.
#[derive(Clone)]
pub struct Saver {
    shared: Arc<Shared>,
}

impl Saver {
    /// `known`: what the file holds already, so that only changes are written.
    pub fn spawn(path: PathBuf, known: Settings) -> Saver {
        let shared = Arc::new(Shared {
            path,
            state: Mutex::new(State { pending: None, changed: Instant::now(), written: known }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        let started = std::thread::Builder::new().name("kq-settings".into()).spawn(move || worker.run());
        if let Err(e) = started {
            eprintln!("settings: no thread to save with ({e}); they will be saved on exit only");
        }
        Saver { shared }
    }

    /// The values as they are now. Cheap; never waits for the disk.
    pub fn offer(&self, now: Settings) {
        let mut state = lock(&self.shared.state);
        let known = state.pending.map_or(state.written, |(s, _)| s);
        if known == now {
            return;
        }
        let first = state.pending.map_or_else(Instant::now, |(_, first)| first);
        state.changed = Instant::now();
        state.pending = if now == state.written { None } else { Some((now, first)) };
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Writes what waits, now, on this thread (for the exit).
    pub fn flush(&self) {
        let pending = lock(&self.shared.state).pending.take();
        if let Some((settings, _)) = pending {
            self.shared.write(settings);
        }
    }
}

impl Shared {
    fn write(&self, settings: Settings) {
        match settings.save(&self.path) {
            Ok(()) => lock(&self.state).written = settings,
            Err(e) => eprintln!("settings: could not save {}: {e}", self.path.display()),
        }
    }

    fn run(self: Arc<Self>) {
        let mut state = lock(&self.state);
        loop {
            let Some((settings, first)) = state.pending else {
                // Nothing to do until a value changes.
                state = self.wake.wait_timeout(state, Duration::from_secs(3600)).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            };
            let due = (state.changed + QUIET).min(first + LONGEST_WAIT);
            let now = Instant::now();
            if now < due {
                state = self.wake.wait_timeout(state, due - now).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            state.pending = None;
            drop(state);
            self.write(settings);
            state = lock(&self.state);
            // A failed write is not retried until the values change again.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join("dev")
            .join(format!("settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn all(volume: f64) -> Settings {
        Settings { volume: Some(volume), crossfade: Some(8.0), fade_bars: Some(4), match_beats: Some(false), start_on_beat: Some(true), transition: Some(Transition::Echo), energy: Some(Energy::Punchy), dev_log: Some(crate::devlog::Level::All) }
    }

    #[test]
    fn a_saved_file_comes_back_as_it_was() {
        let dir = folder("roundtrip");
        let path = dir.join("nested").join(FILE);
        all(0.25).save(&path).unwrap();
        assert_eq!(Settings::load(&path), all(0.25));
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, [std::ffi::OsString::from(FILE)], "no temporary file is left");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_missing_or_damaged_file_leaves_the_defaults() {
        let dir = folder("damaged");
        assert_eq!(Settings::load(&dir.join("none.json")), Settings::default());
        for text in ["", "{", "[1,2]", "null", "\u{0}\u{1}", "{\"volume\": \"loud\"}"] {
            let path = dir.join("bad.json");
            std::fs::write(&path, text).unwrap();
            assert_eq!(Settings::load(&path), Settings::default(), "{text:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn one_bad_value_costs_only_itself() {
        let got = Settings::parse(r#"{"volume": 0.4, "crossfade": 99, "match_beats": "yes", "start_on_beat": false, "transition": "swirl", "energy": "loud", "extra": 1}"#);
        assert_eq!(got, Settings { volume: Some(0.4), crossfade: None, fade_bars: None, match_beats: None, start_on_beat: Some(false), transition: None, energy: None, dev_log: None });
        assert_eq!(Settings::parse(r#"{"transition": "filter"}"#).transition, Some(Transition::Filter));
        assert_eq!(Settings::parse(r#"{"energy": "punchy"}"#).energy, Some(Energy::Punchy));
        assert_eq!(Settings::parse(r#"{"volume": -1}"#).volume, None);
        assert_eq!(Settings::parse(r#"{"volume": 1e999}"#).volume, None);
        assert_eq!(Settings::parse(r#"{"volume": 0}"#).volume, Some(0.0), "silence is a setting");
    }

    #[test]
    fn the_folder_follows_the_xdg_rules() {
        // Only the shape: the environment is shared with other tests, so it is not changed here.
        let path = default_path();
        assert!(path.ends_with("kinora-qml/settings.json"), "{}", path.display());
    }

    fn wait_for(path: &Path, want: Settings) -> bool {
        let end = Instant::now() + Duration::from_secs(8);
        while Instant::now() < end {
            if Settings::load(path) == want {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn changes_are_written_after_a_quiet_moment_and_in_one_go() {
        let dir = folder("debounce");
        let path = dir.join(FILE);
        let saver = Saver::spawn(path.clone(), Settings::default());
        let started = Instant::now();
        // A slider being dragged: many values in quick succession.
        for step in 0..30 {
            saver.offer(all(f64::from(step) / 100.0));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!path.exists(), "nothing is written while the value still moves");
        assert!(wait_for(&path, all(0.29)));
        assert!(started.elapsed() >= QUIET, "written only once it rested");
        // The same values again write nothing new.
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        saver.offer(all(0.29));
        std::thread::sleep(QUIET + Duration::from_millis(300));
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_change_that_is_undone_is_never_written() {
        let dir = folder("undone");
        let path = dir.join(FILE);
        let saver = Saver::spawn(path.clone(), all(0.5));
        saver.offer(all(0.7));
        saver.offer(all(0.5));
        std::thread::sleep(QUIET + Duration::from_millis(300));
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn flush_writes_at_once_and_a_failing_disk_does_not_panic() {
        let dir = folder("flush");
        let path = dir.join(FILE);
        let saver = Saver::spawn(path.clone(), Settings::default());
        saver.offer(all(0.9));
        saver.flush();
        assert_eq!(Settings::load(&path), all(0.9));

        // A folder where a file has to go cannot be written; nothing breaks.
        let blocked = dir.join("blocked");
        std::fs::create_dir_all(blocked.join(FILE)).unwrap();
        let saver = Saver::spawn(blocked.join(FILE), Settings::default());
        saver.offer(all(0.1));
        saver.flush();
        assert!(blocked.join(FILE).is_dir());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_offer_never_waits_for_the_disk() {
        let dir = folder("fast");
        let saver = Saver::spawn(dir.join(FILE), Settings::default());
        let started = Instant::now();
        for step in 0..10_000 {
            saver.offer(all(f64::from(step % 100) / 100.0));
        }
        assert!(started.elapsed() < Duration::from_millis(500), "{:?}", started.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }
}
