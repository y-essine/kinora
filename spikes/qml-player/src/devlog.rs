//! The developer log: what the DJ decided and why, kept on disk even in the
//! installed app, so that a mix that sounded wrong can be looked up after.
//!
//! `$XDG_STATE_HOME/kinora-spike/dev.log` (else `~/.local/state/...`), one
//! line an event: `<local time> <kind> <text>`. It rolls over to `dev.log.1`
//! past [`MOST_BYTES`]. Lines are written by a thread of their own: the
//! engine never waits on the disk.
//!
//! How much goes in is the "Dev log" setting ([`Level`]); `KQ_LOG=off|mixes|all`
//! overrides it. Kinds: `app`, `settings`, `mix` (the engine's decisions and
//! the summary of each transition), `flag` (the user's "that one was bad"),
//! and with `all`, every stage of every track (see [`crate::timing`]).

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock};

/// The log rolls over past this.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    Off,
    /// The DJ's decisions and a summary of each transition.
    #[default]
    Mixes,
    /// And every stage of every track (fetching, analysis).
    All,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Off, Level::Mixes, Level::All];

    pub fn name(self) -> &'static str {
        match self {
            Level::Off => "off",
            Level::Mixes => "mixes",
            Level::All => "all",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|level| level.name() == name)
    }
}

/// Unset: not told yet (nothing is written before the settings are read).
static LEVEL: AtomicU8 = AtomicU8::new(u8::MAX);

fn env_level() -> Option<Level> {
    static ENV: OnceLock<Option<Level>> = OnceLock::new();
    *ENV.get_or_init(|| std::env::var("KQ_LOG").ok().and_then(|name| Level::from_name(name.trim())))
}

/// How much is logged from now on (`KQ_LOG` wins).
pub fn set_level(level: Level) {
    let level = env_level().unwrap_or(level);
    LEVEL.store(level as u8, Ordering::Relaxed);
    line("settings", &format!("dev log: {}", level.name()));
}

pub fn level() -> Level {
    match LEVEL.load(Ordering::Relaxed) {
        0 => Level::Off,
        2 => Level::All,
        _ => Level::Mixes,
    }
}

fn on(kind: &str) -> bool {
    match LEVEL.load(Ordering::Relaxed) {
        u8::MAX | 0 => false,
        1 => kind != "track",
        _ => true,
    }
}

/// Where the log is.
pub fn path() -> Option<PathBuf> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("kinora-spike").join("dev.log"))
}

fn writer() -> Option<&'static Mutex<Sender<String>>> {
    static WRITER: OnceLock<Option<Mutex<Sender<String>>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let path = path()?;
            std::fs::create_dir_all(path.parent()?).ok()?;
            let (send, receive) = channel::<String>();
            std::thread::Builder::new()
                .name("devlog".into())
                .spawn(move || {
                    let mut file: Option<File> = None;
                    for line in receive {
                        let big = std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MOST_BYTES);
                        if big {
                            file = None;
                            let _ = std::fs::rename(&path, path.with_extension("log.1"));
                        }
                        if file.is_none() {
                            file = OpenOptions::new().create(true).append(true).open(&path).ok();
                        }
                        if let Some(file) = file.as_mut() {
                            let _ = writeln!(file, "{line}");
                        }
                    }
                })
                .ok()?;
            Some(Mutex::new(send))
        })
        .as_ref()
}

/// One line of `kind`, if the level lets it in.
pub fn line(kind: &str, text: &str) {
    if !on(kind) {
        return;
    }
    if let Some(writer) = writer() {
        let line = format!("{} {kind} {}", clock(), text.replace('\n', " | "));
        let _ = writer.lock().unwrap_or_else(|e| e.into_inner()).send(line);
    }
}

/// The local time of day, to the millisecond (`date` gives the zone once).
fn clock() -> String {
    static OFFSET: OnceLock<i64> = OnceLock::new();
    let offset = *OFFSET.get_or_init(|| {
        std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|out| {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                let sign = if text.starts_with('-') { -1 } else { 1 };
                let digits = text.trim_start_matches(['+', '-']);
                let (hours, minutes) = (digits.get(0..2)?.parse::<i64>().ok()?, digits.get(2..4)?.parse::<i64>().ok()?);
                Some(sign * (hours * 3600 + minutes * 60))
            })
            .unwrap_or(0)
    });
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let seconds = (now.as_secs() as i64 + offset).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}.{:03}", seconds / 3600, seconds / 60 % 60, seconds % 60, now.subsec_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_have_names_both_ways() {
        for level in Level::ALL {
            assert_eq!(Level::from_name(level.name()), Some(level));
        }
        assert_eq!(Level::from_name("loud"), None);
    }

    #[test]
    fn the_clock_reads_as_a_time_of_day() {
        let clock = clock();
        assert_eq!(clock.len(), 12, "{clock}");
        assert_eq!(&clock[2..3], ":");
    }
}
