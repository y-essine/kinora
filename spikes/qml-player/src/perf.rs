//! How much the machine can take: Full, or Light (a low-spec mode).
//!
//! Automatic (the default) looks at what is known of the machine and turns
//! Light on when any of these holds:
//!
//! - the window is drawn by the CPU (llvmpipe, softpipe, swrast; or
//!   `LIBGL_ALWAYS_SOFTWARE`), known once the first frame is drawn
//!   (`kq_perf_renderer`, from `cpp/mpv_item.cpp`);
//! - fewer than 4 CPU cores, or little speed in all (cores × top GHz under 6);
//! - 4 GB of memory or less (under 4.5 GB reported);
//! - videos are decoded without the graphics chip: no render node, a virtual
//!   GPU, or mpv said so for a video that played (`saw_decoder`);
//! - power-profiles-daemon's "power-saver" (or the firmware's low-power
//!   profile), or the battery is low and running down. These two are watched
//!   while the app runs (every 10 s), so Light comes and goes with them.
//!
//! The user may pick Full or Light instead (Settings › Performance, kept in
//! `window.ini` as `[window] performance=auto|full|light`); `KQ_TIER=light|full`
//! wins over both (development, tests).
//!
//! Rust reads [`light`] where it decides something (downloads side by side,
//! analysis threads, the video height Auto plays); QML reads it through
//! `PerfController` (`src/perf_bridge.rs`), as `Theme.lite`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::Duration;

/// Below this many cores the machine is light.
const LEAST_CORES: usize = 4;
/// Cores × top speed (GHz) under this: light (two cores at 2.8 GHz are).
const LEAST_SPEED: f64 = 6.0;
/// Memory under this (GB): light, so a "4 GB" machine (it reports about 3.7) is.
const LEAST_MEMORY_GB: f64 = 4.5;
/// A battery at or under this, running down, counts as a battery saver.
const LOW_BATTERY: u32 = 20;
/// How often the power profile and the battery are looked at again.
const POWER_EVERY: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Choice {
    #[default]
    Auto,
    Full,
    Light,
}

impl Choice {
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim() {
            "auto" => Some(Self::Auto),
            "full" => Some(Self::Full),
            "light" | "lite" => Some(Self::Light),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Full => "full",
            Self::Light => "light",
        }
    }
}

/// What is known of the machine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub cores: usize,
    /// The fastest core's top speed; `None` when the system does not say.
    pub ghz: Option<f64>,
    pub memory_gb: f64,
    /// What draws the window (`GL_RENDERER`); empty until the first frame.
    pub renderer: String,
    /// The window is drawn by the CPU.
    pub software: bool,
    /// Videos can be decoded by the graphics chip: `None` while not known.
    pub video_hw: Option<bool>,
    /// Why `video_hw` is false, in a few words.
    pub video_why: String,
    /// "power-saver", "balanced", "performance"; empty when not known.
    pub profile: String,
    /// Running on battery: its charge.
    pub battery: Option<u32>,
}

/// The tier and why.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Verdict {
    pub light: bool,
    /// Why Automatic is light; when it is not, one line on what was seen.
    pub reasons: Vec<String>,
}

/// What Automatic makes of `facts`.
pub fn judge(facts: &Facts) -> Verdict {
    let mut reasons = Vec::new();
    if facts.software {
        let what = if facts.renderer.is_empty() { "software".to_owned() } else { short_renderer(&facts.renderer) };
        reasons.push(format!("The window is drawn by the CPU ({what})"));
    }
    if facts.cores > 0 && facts.cores < LEAST_CORES {
        reasons.push(format!("{} CPU cores", facts.cores));
    } else if let Some(ghz) = facts.ghz.filter(|ghz| facts.cores > 0 && facts.cores as f64 * ghz < LEAST_SPEED) {
        reasons.push(format!("{} CPU cores at {ghz:.1} GHz", facts.cores));
    }
    if facts.memory_gb > 0.0 && facts.memory_gb < LEAST_MEMORY_GB {
        reasons.push(format!("{:.1} GB of memory", facts.memory_gb));
    }
    if facts.video_hw == Some(false) {
        reasons.push(format!("No hardware video decoding ({})", facts.video_why));
    }
    if facts.profile == "power-saver" {
        reasons.push("Power saver is on".to_owned());
    }
    if let Some(charge) = facts.battery.filter(|charge| *charge <= LOW_BATTERY) {
        reasons.push(format!("On battery at {charge} %"));
    }
    if !reasons.is_empty() {
        return Verdict { light: true, reasons };
    }
    Verdict { light: false, reasons: vec![summary(facts)] }
}

/// One line on the machine: "12 cores at 4.1 GHz · 19 GB · Mesa Intel(R) Graphics".
pub fn summary(facts: &Facts) -> String {
    let mut parts = Vec::new();
    if facts.cores > 0 {
        parts.push(match facts.ghz {
            Some(ghz) => format!("{} cores at {ghz:.1} GHz", facts.cores),
            None => format!("{} cores", facts.cores),
        });
    }
    if facts.memory_gb > 0.0 {
        parts.push(format!("{:.0} GB", facts.memory_gb));
    }
    if !facts.renderer.is_empty() {
        parts.push(short_renderer(&facts.renderer));
    }
    if facts.video_hw == Some(true) {
        parts.push("hardware video".to_owned());
    }
    if !facts.profile.is_empty() {
        parts.push(format!("power: {}", facts.profile));
    }
    parts.join(" · ")
}

/// "llvmpipe (LLVM 23.1.3, 256 bits)" → "llvmpipe"; "Mesa Intel(R) Graphics (ADL GT2)" stays.
fn short_renderer(renderer: &str) -> String {
    let lower = renderer.to_lowercase();
    for soft in ["llvmpipe", "softpipe", "swrast", "lavapipe"] {
        if lower.contains(soft) {
            return soft.to_owned();
        }
    }
    // (What comes after the name is the driver's detail: "AMD Radeon Graphics (radeonsi, renoir, ...)".)
    let name = renderer.split(" (").next().unwrap_or(renderer).trim();
    name.chars().take(48).collect()
}

/// Whether a `GL_RENDERER` string is a CPU rasteriser.
pub fn is_software(renderer: &str) -> bool {
    let lower = renderer.to_lowercase();
    ["llvmpipe", "softpipe", "swrast", "software rasterizer", "lavapipe", "swiftshader"].iter().any(|s| lower.contains(s))
}

struct State {
    choice: Choice,
    /// `KQ_TIER`.
    forced: Option<bool>,
    facts: Facts,
    verdict: Verdict,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static LIGHT: AtomicBool = AtomicBool::new(false);
static LISTENERS: Mutex<Vec<Box<dyn Fn() + Send>>> = Mutex::new(Vec::new());
static STARTED: Once = Once::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Light is on: do less. Cheap (one atomic read); Full until [`start`].
pub fn light() -> bool {
    LIGHT.load(Ordering::Relaxed)
}

/// Videos are known to be decoded on the CPU.
pub fn software_video() -> bool {
    lock(&STATE).as_ref().is_some_and(|state| state.facts.video_hw == Some(false))
}

/// What the tier is and why, for Settings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub light: bool,
    pub choice: Choice,
    /// "light" or "full" when `KQ_TIER` decides; empty otherwise.
    pub forced: String,
    /// What Automatic decides, and why.
    pub auto: Verdict,
    pub summary: String,
}

pub fn report() -> Report {
    start();
    let state = lock(&STATE);
    let Some(state) = state.as_ref() else { return Report::default() };
    Report {
        light: light(),
        choice: state.choice,
        forced: state.forced.map(|light| if light { "light" } else { "full" }).unwrap_or_default().to_owned(),
        auto: state.verdict.clone(),
        summary: summary(&state.facts),
    }
}

/// Is told (from any thread) when the tier or what it is based on changes.
pub fn on_change(listener: Box<dyn Fn() + Send>) {
    lock(&LISTENERS).push(listener);
}

/// Works the tier out again after `change`, and tells whoever listens when anything moved.
fn update(change: impl FnOnce(&mut State)) {
    start();
    let moved = {
        let mut guard = lock(&STATE);
        let Some(state) = guard.as_mut() else { return };
        let before = (state.choice, state.facts.clone());
        change(state);
        state.verdict = judge(&state.facts);
        let now = match (state.forced, state.choice) {
            (Some(light), _) => light,
            (None, Choice::Full) => false,
            (None, Choice::Light) => true,
            (None, Choice::Auto) => state.verdict.light,
        };
        let was = LIGHT.swap(now, Ordering::Relaxed);
        if was != now {
            eprintln!("Performance: {} ({})", if now { "light" } else { "full" }, state.verdict.reasons.join("; "));
        }
        was != now || before != (state.choice, state.facts.clone())
    };
    if moved {
        for listener in lock(&LISTENERS).iter() {
            listener();
        }
    }
}

/// Reads what is known of the machine and the saved choice, and starts
/// watching the power profile. Runs once; anything that asks starts it.
pub fn start() {
    STARTED.call_once(|| {
        let forced = std::env::var("KQ_TIER").ok().and_then(|v| Choice::from_name(&v)).and_then(|c| match c {
            Choice::Auto => None,
            Choice::Full => Some(false),
            Choice::Light => Some(true),
        });
        // (The power profile and the battery are read by the watcher, at once: the
        // system bus and some power supplies' files cost tens of milliseconds
        // that the first frame need not wait for.)
        let facts = machine();
        let choice = saved_choice();
        let verdict = judge(&facts);
        let light = forced.unwrap_or(match choice {
            Choice::Auto => verdict.light,
            Choice::Full => false,
            Choice::Light => true,
        });
        LIGHT.store(light, Ordering::Relaxed);
        eprintln!(
            "Performance: {} ({}{})",
            if light { "light" } else { "full" },
            if forced.is_some() { "KQ_TIER; " } else if choice != Choice::Auto { "picked; " } else { "" },
            verdict.reasons.join("; ")
        );
        *lock(&STATE) = Some(State { choice, forced, facts, verdict });
        let _ = std::thread::Builder::new().name("kq-power".into()).spawn(watch_power);
    });
}

/// The user's pick (Settings › Performance).
pub fn choose(choice: Choice) {
    update(|state| state.choice = choice);
}

/// What draws the window, once its first frame is drawn.
pub fn set_renderer(renderer: &str) {
    let renderer = renderer.trim().to_owned();
    eprintln!("Performance: drawn by {renderer}");
    update(|state| {
        state.facts.software = state.facts.software || is_software(&renderer);
        state.facts.renderer = renderer;
    });
}

/// mpv's `hwdec-current` for a video that plays ("no" or empty: decoded on the CPU).
pub fn saw_decoder(hwdec: &str) {
    let hw = !matches!(hwdec.trim(), "" | "no");
    update(|state| {
        // (What a frame showed overrides a guess from the files.)
        state.facts.video_hw = Some(hw);
        state.facts.video_why = if hw { String::new() } else { "mpv decodes videos on the CPU".to_owned() };
    });
}

/// `/proc`, `/sys` and the environment: what the machine is.
fn machine() -> Facts {
    let cores = std::thread::available_parallelism().map_or(0, usize::from);
    let ghz = (0..cores.max(1))
        .filter_map(|cpu| std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{cpu}/cpufreq/cpuinfo_max_freq")).ok())
        .filter_map(|text| text.trim().parse::<f64>().ok())
        .map(|khz| khz / 1e6)
        .fold(None, |best: Option<f64>, ghz| Some(best.map_or(ghz, |b| b.max(ghz))));
    let memory_gb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            let line = text.lines().find(|line| line.starts_with("MemTotal:"))?;
            line.split_whitespace().nth(1)?.parse::<f64>().ok()
        })
        .map_or(0.0, |kb| kb * 1024.0 / 1e9);
    let env = |name: &str| std::env::var(name).unwrap_or_default().to_lowercase();
    let software = matches!(env("LIBGL_ALWAYS_SOFTWARE").as_str(), "1" | "true" | "yes")
        || matches!(env("GALLIUM_DRIVER").as_str(), "llvmpipe" | "softpipe" | "swrast")
        || env("QT_QUICK_BACKEND") == "software";
    let (video_hw, video_why) = video_guess();
    Facts { cores, ghz, memory_gb, software, video_hw, video_why, ..Facts::default() }
}

/// A first guess at hardware video decoding, from the graphics drivers.
fn video_guess() -> (Option<bool>, String) {
    if let Ok(said) = std::env::var("KQ_HWDEC") {
        // (Development: pretend there is, or is not.)
        return match said.as_str() {
            "no" | "0" => (Some(false), "KQ_HWDEC=no".to_owned()),
            _ => (Some(true), String::new()),
        };
    }
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else { return (None, String::new()) };
    let drivers: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .filter_map(|e| std::fs::read_link(e.path().join("device/driver")).ok())
        .filter_map(|link| link.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    if drivers.is_empty() {
        return (Some(false), "no graphics render device".to_owned());
    }
    const VIRTUAL: &[&str] = &["virtio_gpu", "virtio-pci", "vmwgfx", "vboxvideo", "qxl", "bochs-drm", "cirrus", "simpledrm", "vkms", "vgem"];
    if drivers.iter().all(|d| VIRTUAL.contains(&d.as_str())) {
        return (Some(false), format!("{} has none", drivers[0]));
    }
    (None, String::new())
}

/// The saved choice, from the file QML keeps it in (`[window] performance=`).
fn saved_choice() -> Choice {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    let Some(text) = base.and_then(|base| std::fs::read_to_string(base.join("kinora-qml").join("window.ini")).ok()) else {
        return Choice::Auto;
    };
    choice_in_ini(&text)
}

pub fn choice_in_ini(text: &str) -> Choice {
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if section == "window"
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "performance"
        {
            return Choice::from_name(value).unwrap_or_default();
        }
    }
    Choice::Auto
}

/// The power profile ("power-saver", ...) and, on battery, its charge.
fn power() -> (String, Option<u32>) {
    (profile().unwrap_or_default(), battery())
}

#[cfg(target_os = "linux")]
fn profile() -> Option<String> {
    use std::sync::OnceLock;
    use zbus::blocking::{Connection, Proxy};
    if let Ok(said) = std::env::var("KQ_POWER_PROFILE") {
        return Some(said);
    }
    // (One connection for the app's life: asked every 10 s.)
    static BUS: OnceLock<Option<Connection>> = OnceLock::new();
    let bus = BUS.get_or_init(|| Connection::system().ok()).as_ref();
    let asked = bus.and_then(|bus| {
        [
            ("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"),
            ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles"),
        ]
        .iter()
        .find_map(|(name, path)| {
            let proxy = Proxy::new(bus, *name, *path, *name).ok()?;
            proxy.get_property::<String>("ActiveProfile").ok()
        })
    });
    asked.or_else(|| {
        // No daemon: the firmware's own profile.
        let firmware = std::fs::read_to_string("/sys/firmware/acpi/platform_profile").ok()?;
        Some(if matches!(firmware.trim(), "low-power" | "quiet" | "cool") { "power-saver".to_owned() } else { String::new() })
    })
}

#[cfg(not(target_os = "linux"))]
fn profile() -> Option<String> {
    std::env::var("KQ_POWER_PROFILE").ok()
}

/// The charge of a battery that runs down; `None` on mains or without one.
fn battery() -> Option<u32> {
    if let Ok(said) = std::env::var("KQ_BATTERY") {
        return said.parse().ok();
    }
    let entries = std::fs::read_dir("/sys/class/power_supply").ok()?;
    entries.flatten().find_map(|e| {
        let path = e.path();
        let kind = std::fs::read_to_string(path.join("type")).ok()?;
        let status = std::fs::read_to_string(path.join("status")).ok()?;
        if kind.trim() != "Battery" || status.trim() != "Discharging" {
            return None;
        }
        std::fs::read_to_string(path.join("capacity")).ok()?.trim().parse().ok()
    })
}

fn watch_power() {
    let mut first = true;
    loop {
        if !std::mem::take(&mut first) {
            std::thread::sleep(POWER_EVERY);
        }
        let (profile, battery) = power();
        let same = lock(&STATE).as_ref().is_some_and(|s| s.facts.profile == profile && s.facts.battery == battery);
        if !same {
            update(|state| {
                state.facts.profile = profile;
                state.facts.battery = battery;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strong() -> Facts {
        Facts { cores: 8, ghz: Some(3.6), memory_gb: 16.0, renderer: "Mesa Intel(R) Graphics".into(), ..Facts::default() }
    }

    #[test]
    fn a_strong_machine_is_full_and_says_what_it_saw() {
        let verdict = judge(&strong());
        assert!(!verdict.light);
        assert_eq!(verdict.reasons, ["8 cores at 3.6 GHz · 16 GB · Mesa Intel(R) Graphics"]);
    }

    #[test]
    fn each_weakness_alone_makes_it_light_and_is_named() {
        let cases: Vec<(Facts, &str)> = vec![
            (Facts { software: true, renderer: "llvmpipe (LLVM 23.1.3, 256 bits)".into(), ..strong() }, "drawn by the CPU (llvmpipe)"),
            (Facts { cores: 2, ..strong() }, "2 CPU cores"),
            (Facts { cores: 4, ghz: Some(1.1), ..strong() }, "4 CPU cores at 1.1 GHz"),
            (Facts { memory_gb: 3.7, ..strong() }, "3.7 GB of memory"),
            (Facts { video_hw: Some(false), video_why: "mpv decodes videos on the CPU".into(), ..strong() }, "No hardware video decoding"),
            (Facts { profile: "power-saver".into(), ..strong() }, "Power saver is on"),
            (Facts { battery: Some(15), ..strong() }, "On battery at 15 %"),
        ];
        for (facts, said) in cases {
            let verdict = judge(&facts);
            assert!(verdict.light, "{facts:?}");
            assert_eq!(verdict.reasons.len(), 1, "{:?}", verdict.reasons);
            assert!(verdict.reasons[0].contains(said), "{:?} lacks {said}", verdict.reasons);
        }
        // Not weak: a quad core at 2.7 GHz, a battery that is full enough, an unknown decoder.
        for facts in [Facts { cores: 4, ghz: Some(2.7), ..strong() }, Facts { battery: Some(60), ..strong() }, Facts { video_hw: None, ..strong() }] {
            assert!(!judge(&facts).light, "{facts:?}");
        }
    }

    #[test]
    fn renderers_and_the_saved_choice_are_read() {
        assert!(is_software("llvmpipe (LLVM 23.1.3, 256 bits)") && is_software("Software Rasterizer"));
        assert!(!is_software("Mesa Intel(R) Graphics (ADL GT2)") && !is_software("AMD Radeon Graphics (radeonsi, renoir)"));
        assert_eq!(choice_in_ini("[window]\nwindowAlpha=0.8\nperformance=light\n"), Choice::Light);
        assert_eq!(choice_in_ini("[watch]\nperformance=light\n[window]\nmode=music\n"), Choice::Auto);
        assert_eq!(choice_in_ini("[window]\nperformance=full"), Choice::Full);
        assert_eq!(choice_in_ini("garbage"), Choice::Auto);
    }
}
