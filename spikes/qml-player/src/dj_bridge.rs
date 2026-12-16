//! What QML sees of the DJ.
//!
//! Three parts:
//!
//! - [`DjHost`]: a thread that owns a [`DjDriver`], applies [`Command`]s and
//!   ticks it. No Qt in it, so MPRIS and tests use it too.
//! - `DjController`: the QML element. It follows the installed host and only
//!   tells QML what changed, so a paused or idle DJ wakes nothing on the Qt
//!   side.
//! - [`DemoDriver`]: a made-up session (tracks, progress, crossfades, beat
//!   data, locally drawn artwork) for working on the UI without sound or
//!   network. `main` uses it when `KQ_DJ_DEMO` is set.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use kinora_core::dj::{Artist, DjSeed, Track, TrackKind};

use crate::engine::api::{BeatView, Command, DjDriver, Phase, Snapshot, TrackView};
use crate::settings::{Saver, Settings};

/// How often the driver is ticked while sound plays or something is loading.
const TICK: Duration = Duration::from_millis(20);
/// How often it is ticked when nothing plays and nothing loads: commands tick
/// it at once, so this only paces the background work it has noticed.
const IDLE_TICK: Duration = Duration::from_millis(100);
/// How often QML is told of the clock while it plays and is shown but not animating.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// How often it hears of a running crossfade: fine enough for the picture to blend smoothly.
const MIX_EVERY: Duration = Duration::from_millis(33);
/// The same in Light (`crate::perf`).
const LIGHT_PROGRESS_EVERY: Duration = Duration::from_millis(250);
const LIGHT_MIX_EVERY: Duration = Duration::from_millis(100);

/// A running DJ: send it commands, read its latest snapshot.
#[derive(Clone)]
pub struct DjHost {
    pub commands: Sender<Command>,
    pub latest: Arc<Mutex<Snapshot>>,
}

static HOST: OnceLock<DjHost> = OnceLock::new();
/// Called (from a host's thread) whenever QML has something new to show.
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// Whether anyone can see the window. While nobody can, QML is only told of
/// changes that matter (a new track, pause, volume), not of the clock.
static SHOWN: AtomicBool = AtomicBool::new(true);
static SETTINGS: OnceLock<Saver> = OnceLock::new();

/// Makes the settings a host saves go through `saver`; call before `spawn`.
pub fn keep_settings_with(saver: Saver) {
    let _ = SETTINGS.set(saver);
}

/// Writes any setting that is still waiting; call when the application ends.
pub fn flush_settings() {
    if let Some(saver) = SETTINGS.get() {
        saver.flush();
    }
}

/// Whether two snapshots differ in anything but how far along things are.
fn differs_besides_progress(old: &mut Snapshot, new: &Snapshot) -> bool {
    old.position = new.position;
    old.mix = new.mix;
    old.beat = new.beat;
    *old != *new
}

impl DjHost {
    /// Starts the thread that drives `driver`: commands are applied as they
    /// arrive, and it is ticked every 20 ms while it plays.
    ///
    /// `latest` is always the engine's newest state, for whoever reads it
    /// (MPRIS). QML is woken for what it shows only: at once for anything
    /// but progress, and for progress about ten times a second (thirty while
    /// mixing), not at all while the window is not seen.
    pub fn spawn(mut driver: Box<dyn DjDriver>) -> DjHost {
        let (commands, inbox) = mpsc::channel::<Command>();
        let latest = Arc::new(Mutex::new(driver.snapshot()));
        let shared = Arc::clone(&latest);
        std::thread::Builder::new()
            .name("kq-dj".into())
            .spawn(move || {
                let mut due = Instant::now() + TICK;
                let mut last_wake = Instant::now();
                // Progress the screen has not been told of yet.
                let mut behind = false;
                let mut kept = Settings::of(&shared.lock().unwrap_or_else(|e| e.into_inner()));
                loop {
                    let mut ran = false;
                    match inbox.recv_timeout(due.saturating_duration_since(Instant::now())) {
                        Ok(command) => {
                            driver.command(command);
                            ran = true;
                            // Whatever the command set in motion starts at once.
                            due = Instant::now();
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    let now = Instant::now();
                    if now >= due {
                        driver.tick();
                        ran = true;
                    }
                    if !ran {
                        continue;
                    }
                    let snapshot = driver.snapshot();
                    let busy = !matches!(snapshot.phase, Phase::Idle | Phase::Paused | Phase::Error);
                    let mixing = snapshot.phase == Phase::Mixing;
                    // (Another device's music, shown here: its clock needs no finer step.)
                    let remote = snapshot.remote.is_some();
                    if now >= due {
                        due = now + if busy && !remote { TICK } else { IDLE_TICK };
                    }
                    let (structure, progress, settings) = {
                        let mut latest = shared.lock().unwrap_or_else(|e| e.into_inner());
                        let (position, mix, beat) = (latest.position, latest.mix, latest.beat);
                        let mut old = std::mem::replace(&mut *latest, snapshot);
                        let progress = position != latest.position || mix != latest.mix || beat != latest.beat;
                        (differs_besides_progress(&mut old, &latest), progress, Settings::of(&latest))
                    };
                    // (What another device plays at is not this one's to keep.)
                    if settings != kept && !remote {
                        kept = settings;
                        if let Some(saver) = SETTINGS.get() {
                            saver.offer(settings);
                        }
                    }
                    let shown = SHOWN.load(Ordering::Relaxed);
                    behind |= progress;
                    // (Light: the screen shows the clock in whole pixels and a mix in steps
                    // anyway, so it hears of them less often.)
                    let every = match (mixing, crate::perf::light()) {
                        (true, false) => MIX_EVERY,
                        (true, true) => LIGHT_MIX_EVERY,
                        (false, false) => PROGRESS_EVERY,
                        (false, true) => LIGHT_PROGRESS_EVERY,
                    };
                    let pushed = behind && shown && now.duration_since(last_wake) >= every;
                    // (Coming back into view brings the screen up to date by itself.)
                    if structure || pushed {
                        last_wake = now;
                        behind = false;
                        if let Some(wake) = WAKE.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                            wake();
                        }
                    }
                }
            })
            .expect("the DJ thread starts");
        DjHost { commands, latest }
    }
}

/// Makes `host` the one `DjController` follows. Call it before QML loads; a
/// second call is ignored.
pub fn install_host(host: DjHost) {
    let _ = HOST.set(host);
}

/// The installed host, for whoever else follows it (MPRIS).
pub fn host() -> Option<&'static DjHost> {
    HOST.get()
}

/// What a pasted text asks for: a playlist link or id, else a video link or id.
pub fn seed_from_text(text: &str) -> Option<DjSeed> {
    let text = text.trim();
    let video = video_id(text);
    let list = text
        .split_once("list=")
        .map(|(_, rest)| rest.split(['&', '#']).next().unwrap_or(""))
        .filter(|id| !id.is_empty());
    // A watch link inside one of YouTube's own mixes (`RD…`) means the song.
    let own_list = list.is_some_and(|id| !id.starts_with("RD")) || text.contains("/playlist");
    if video.is_none() || own_list {
        let bare = ["PL", "OLAK5uy_", "RD", "VL", "UU", "FL"].iter().any(|p| text.starts_with(p))
            && text.len() > 11
            && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if list.is_some() || bare {
            if let Some(seed) = DjSeed::playlist(text, None) {
                return Some(seed);
            }
        }
    }
    video.map(DjSeed::Video)
}

fn video_id(text: &str) -> Option<String> {
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if text.len() == 11 && text.chars().all(is_id) {
        return Some(text.to_owned());
    }
    ["v=", "youtu.be/", "shorts/", "embed/", "live/"].iter().find_map(|mark| {
        let rest = &text[text.find(mark)? + mark.len()..];
        let id: String = rest.chars().take_while(|c| is_id(*c)).collect();
        (id.len() == 11).then_some(id)
    })
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        /// The DJ, for QML. Everything is a property that only changes when
        /// its value does; the two "sides" (`…A`, `…B`) hold the track that
        /// plays and the one it mixes with, and `blend` says how far the
        /// picture is from A (0) to B (1).
        #[qobject]
        #[qml_element]
        #[qproperty(bool, connected)]
        #[qproperty(QString, phase)]
        #[qproperty(bool, playing)]
        #[qproperty(bool, mixing)]
        #[qproperty(bool, busy)]
        #[qproperty(bool, has_track)]
        #[qproperty(QString, title)]
        #[qproperty(QString, artist)]
        #[qproperty(QString, seed_label)]
        #[qproperty(QString, id_a)]
        #[qproperty(QString, title_a)]
        #[qproperty(QString, artist_a)]
        #[qproperty(QString, cover_a)]
        #[qproperty(QString, id_b)]
        #[qproperty(QString, title_b)]
        #[qproperty(QString, artist_b)]
        #[qproperty(QString, cover_b)]
        #[qproperty(f64, blend)]
        #[qproperty(f64, position)]
        #[qproperty(f64, duration)]
        #[qproperty(f64, mix)]
        #[qproperty(f64, master)]
        #[qproperty(f64, crossfade)]
        #[qproperty(i32, fade_bars)]
        #[qproperty(bool, match_beats)]
        #[qproperty(bool, start_on_beat)]
        /// How the outgoing track leaves: `auto`, `blend`, `filter`, `echo`.
        #[qproperty(QString, transition)]
        #[qproperty(QString, energy)]
        /// How much goes into the developer log: `off`, `mixes`, `all`.
        #[qproperty(QString, dev_log)]
        /// Where that log is.
        #[qproperty(QString, dev_log_path)]
        #[qproperty(bool, can_go_back)]
        #[qproperty(QString, error)]
        #[qproperty(bool, has_beat)]
        #[qproperty(bool, beat_matched)]
        #[qproperty(f64, bpm_out)]
        #[qproperty(f64, bpm_in)]
        #[qproperty(f64, stretch_percent)]
        #[qproperty(f64, beat_error_ms)]
        #[qproperty(QString, queue_json)]
        #[qproperty(i32, queue_count)]
        /// The device whose music this is, when it is not this one's
        /// (Kinora Connect: the buttons then steer that device); "" otherwise.
        #[qproperty(QString, remote_name)]
        type DjController = super::DjControllerRust;

        /// Starts from a pasted link or id (a video or a playlist). Answers
        /// with what is wrong with the text, or nothing when it started.
        #[qinvokable]
        fn start(self: Pin<&mut Self>, text: &QString) -> QString;
        #[qinvokable]
        fn start_video(self: Pin<&mut Self>, id: &QString);
        /// `false` when the text holds no playlist id.
        #[qinvokable]
        fn start_playlist(self: Pin<&mut Self>, link: &QString) -> bool;
        #[qinvokable]
        fn start_mix(self: Pin<&mut Self>);
        /// Starts again from what was last asked for.
        #[qinvokable]
        fn retry(self: Pin<&mut Self>);
        #[qinvokable]
        fn play(self: &Self);
        #[qinvokable]
        fn pause(self: &Self);
        #[qinvokable]
        fn toggle_play(self: &Self);
        #[qinvokable]
        fn next(self: &Self);
        #[qinvokable]
        fn previous(self: &Self);
        #[qinvokable]
        fn seek(self: &Self, seconds: f64);
        #[qinvokable]
        fn set_volume(self: &Self, volume: f64);
        #[qinvokable]
        fn set_crossfade_seconds(self: &Self, seconds: f64);
        #[qinvokable]
        fn set_fade_bars_to(self: &Self, bars: i32);
        #[qinvokable]
        fn set_match(self: &Self, on: bool);
        #[qinvokable]
        fn set_on_beat(self: &Self, on: bool);
        /// `auto`, `blend`, `filter` or `echo`; anything else is ignored.
        #[qinvokable]
        fn set_transition_to(self: &Self, name: &QString);
        /// `smooth` or `punchy`; anything else is ignored.
        #[qinvokable]
        fn set_energy_to(self: &Self, name: &QString);
        /// `off`, `mixes` or `all`; anything else is ignored.
        #[qinvokable]
        fn set_dev_log_to(self: &Self, name: &QString);
        /// "That one sounded wrong": the moment goes into the developer log.
        #[qinvokable]
        fn flag(self: &Self, note: &QString);
        #[qinvokable]
        fn play_next(self: &Self, id: &QString);
        /// Mixes into a queued track now.
        #[qinvokable]
        fn play_now(self: &Self, id: &QString);
        #[qinvokable]
        fn remove(self: &Self, id: &QString);
        #[qinvokable]
        fn move_to(self: &Self, id: &QString, index: i32);
        #[qinvokable]
        fn env(self: &Self, name: &QString) -> QString;
        /// Starts from a playlist, album or mix by id, under its title.
        /// `false` when `id` holds no playlist id.
        #[qinvokable]
        fn start_list(self: Pin<&mut Self>, id: &QString, title: &QString, shuffle: bool) -> bool;
        /// A track from outside the queue (a search result, a card): mixes
        /// into it now, or starts a session from it when nothing plays.
        #[qinvokable]
        fn play_track_now(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64);
        /// The same track, right after the one that plays.
        #[qinvokable]
        fn play_track_next(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64);
        /// The same track, at the end of the queue.
        #[qinvokable]
        fn enqueue_track(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64);
        /// Tells the DJ whether the window can be seen. While it cannot, the
        /// clock and the crossfade are not pushed to QML; coming back brings
        /// everything up to date at once.
        #[qinvokable]
        fn window_seen(self: Pin<&mut Self>, seen: bool);
    }

    impl cxx_qt::Threading for DjController {}
    impl cxx_qt::Initialize for DjController {}
}

#[derive(Default, Clone, PartialEq)]
struct Side {
    id: String,
    title: String,
    artist: String,
    cover: String,
}

impl From<&TrackView> for Side {
    fn from(track: &TrackView) -> Self {
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            cover: track.cover.clone().unwrap_or_default(),
        }
    }
}

#[derive(Default)]
pub struct DjControllerRust {
    connected: bool,
    phase: QString,
    playing: bool,
    mixing: bool,
    busy: bool,
    has_track: bool,
    title: QString,
    artist: QString,
    seed_label: QString,
    id_a: QString,
    title_a: QString,
    artist_a: QString,
    cover_a: QString,
    id_b: QString,
    title_b: QString,
    artist_b: QString,
    cover_b: QString,
    blend: f64,
    position: f64,
    duration: f64,
    mix: f64,
    master: f64,
    crossfade: f64,
    fade_bars: i32,
    match_beats: bool,
    start_on_beat: bool,
    transition: QString,
    energy: QString,
    dev_log: QString,
    dev_log_path: QString,
    can_go_back: bool,
    error: QString,
    has_beat: bool,
    beat_matched: bool,
    bpm_out: f64,
    bpm_in: f64,
    stretch_percent: f64,
    beat_error_ms: f64,
    queue_json: QString,
    queue_count: i32,
    remote_name: QString,

    sides: [Side; 2],
    /// Which side holds the track that plays.
    front: usize,
    queue: Vec<TrackView>,
    last_seed: Option<DjSeed>,
    /// What the last refresh showed, to see what changed besides progress.
    shown: Option<Snapshot>,
}

/// A refresh is already on its way to the Qt thread.
static PENDING: AtomicBool = AtomicBool::new(false);

impl cxx_qt::Initialize for qobject::DjController {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().set_phase(QString::from("idle"));
        self.as_mut().set_queue_json(QString::from("[]"));
        if host().is_none() {
            return;
        }
        self.as_mut().set_connected(true);
        let thread = self.qt_thread();
        *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(move || {
            if !PENDING.swap(true, Ordering::AcqRel) {
                let queued = thread.queue(|controller: Pin<&mut qobject::DjController>| {
                    PENDING.store(false, Ordering::Release);
                    controller.refresh();
                });
                if queued.is_err() {
                    PENDING.store(false, Ordering::Release);
                }
            }
        }));
        self.refresh();
    }
}

fn qs(text: &str) -> QString {
    QString::from(text)
}

impl qobject::DjController {
    fn send(&self, command: Command) {
        if let Some(host) = host() {
            let _ = host.commands.send(command);
        }
    }

    fn begin(mut self: Pin<&mut Self>, seed: DjSeed) {
        let label = match &seed {
            DjSeed::MyMix => "My Mix".to_owned(),
            DjSeed::Video(_) => "Radio of a song".to_owned(),
            DjSeed::Playlist { title, .. } => title.clone().unwrap_or_else(|| "Playlist".to_owned()),
        };
        self.as_mut().set_seed_label(qs(&label));
        self.as_mut().rust_mut().last_seed = Some(seed.clone());
        self.send(Command::Start(seed));
    }

    /// Brings the properties up to the host's latest snapshot.
    fn refresh(mut self: Pin<&mut Self>) {
        let Some(host) = host() else { return };
        let snapshot = {
            let latest = host.latest.lock().unwrap_or_else(|e| e.into_inner());
            // Most wakes only bring progress (the clock, a crossfade's mix):
            // then nothing else is looked at, and nothing is copied.
            if let Some(mut shown) = self.as_mut().rust_mut().shown.take() {
                let progress = (latest.position, latest.mix, latest.beat);
                if !differs_besides_progress(&mut shown, &latest) {
                    drop(latest);
                    let (position, mix, beat) = progress;
                    let incoming = shown.incoming.is_some();
                    self.as_mut().rust_mut().shown = Some(shown);
                    self.as_mut().show_progress(position, mix, incoming);
                    self.show_beat(beat);
                    return;
                }
            }
            latest.clone()
        };
        self.as_mut().rust_mut().shown = Some(snapshot.clone());

        let phase = match snapshot.phase {
            Phase::Idle => "idle",
            Phase::Starting => "starting",
            Phase::Playing => "playing",
            Phase::Paused => "paused",
            Phase::Mixing => "mixing",
            Phase::Error => "error",
        };
        let mixing = snapshot.phase == Phase::Mixing;
        let advancing = matches!(snapshot.phase, Phase::Playing | Phase::Mixing);

        // The sides first, then how they blend, so QML never sees a blend
        // that belongs to other pictures.
        let (mut sides, mut front) = (self.sides.clone(), self.front);
        match &snapshot.current {
            Some(current) => {
                if sides[front].id != current.id {
                    // Either the track that was fading in (already on the
                    // other side: nothing to see), or a cut to a new one.
                    front = 1 - front;
                }
                sides[front] = Side::from(current);
                if let Some(incoming) = &snapshot.incoming {
                    sides[1 - front] = Side::from(incoming);
                }
            }
            None => sides = Default::default(),
        }
        if sides != self.sides || front != self.front {
            let [a, b] = sides.clone();
            self.as_mut().set_id_a(qs(&a.id));
            self.as_mut().set_title_a(qs(&a.title));
            self.as_mut().set_artist_a(qs(&a.artist));
            self.as_mut().set_cover_a(qs(&a.cover));
            self.as_mut().set_id_b(qs(&b.id));
            self.as_mut().set_title_b(qs(&b.title));
            self.as_mut().set_artist_b(qs(&b.artist));
            self.as_mut().set_cover_b(qs(&b.cover));
            let mut rust = self.as_mut().rust_mut();
            rust.sides = sides;
            rust.front = front;
        }
        self.as_mut().set_mixing(mixing);

        let current = snapshot.current.as_ref();
        self.as_mut().set_has_track(current.is_some());
        self.as_mut().set_title(qs(current.map_or("", |t| &t.title)));
        self.as_mut().set_artist(qs(current.map_or("", |t| &t.artist)));

        let duration = snapshot.duration.unwrap_or(0.0);
        self.as_mut().set_duration(duration);
        self.as_mut().set_phase(qs(phase));
        self.as_mut().set_playing(advancing);
        self.as_mut().set_busy(snapshot.phase == Phase::Starting);
        self.as_mut().set_master(snapshot.master);
        self.as_mut().set_crossfade(snapshot.crossfade);
        self.as_mut().set_fade_bars(i32::try_from(snapshot.fade_bars).unwrap_or(0));
        self.as_mut().set_match_beats(snapshot.match_beats);
        self.as_mut().set_start_on_beat(snapshot.start_on_beat);
        if self.transition.to_string() != snapshot.transition.name() {
            self.as_mut().set_transition(qs(snapshot.transition.name()));
        }
        if self.energy.to_string() != snapshot.energy.name() {
            self.as_mut().set_energy(qs(snapshot.energy.name()));
        }
        if self.dev_log.to_string() != snapshot.dev_log.name() {
            self.as_mut().set_dev_log(qs(snapshot.dev_log.name()));
            let path = crate::devlog::path().map(|path| path.display().to_string()).unwrap_or_default();
            self.as_mut().set_dev_log_path(qs(&path));
        }
        self.as_mut().set_can_go_back(snapshot.can_go_back);
        self.as_mut().set_error(qs(snapshot.error.as_deref().unwrap_or("")));
        if self.remote_name.to_string() != snapshot.remote.as_deref().unwrap_or("") {
            self.as_mut().set_remote_name(qs(snapshot.remote.as_deref().unwrap_or("")));
        }

        self.as_mut().show_progress(snapshot.position, snapshot.mix, snapshot.incoming.is_some());
        self.as_mut().show_beat(snapshot.beat);

        if snapshot.queue != self.queue {
            let json = serde_json::to_string(&snapshot.queue).unwrap_or_else(|_| "[]".into());
            self.as_mut().set_queue_count(snapshot.queue.len() as i32);
            self.as_mut().rust_mut().queue = snapshot.queue;
            self.as_mut().set_queue_json(qs(&json));
        }
    }

    /// The clock and the crossfade's progress. The clock is only moved by
    /// about a tenth of a second at a time while it plays (that is fine
    /// enough for the clock and the line); a seek or a stop is shown at once.
    fn show_progress(mut self: Pin<&mut Self>, position: f64, mix: f64, incoming: bool) {
        // How far the picture is from side A (0) to side B (1).
        let towards = if incoming { mix.clamp(0.0, 1.0) } else { 0.0 };
        let blend = if self.front == 0 { towards } else { 1.0 - towards };
        self.as_mut().set_blend(blend);
        self.as_mut().set_mix(mix);
        if !self.playing || (position - self.position).abs() >= 0.1 {
            self.as_mut().set_position(position);
        }
    }

    fn show_beat(mut self: Pin<&mut Self>, beat: BeatView) {
        let BeatView { bpm_out, bpm_in, stretch_percent, matched, error_ms } = beat;
        self.as_mut().set_has_beat(bpm_out.is_some() && bpm_in.is_some());
        self.as_mut().set_beat_matched(matched);
        self.as_mut().set_bpm_out(bpm_out.unwrap_or(0.0));
        self.as_mut().set_bpm_in(bpm_in.unwrap_or(0.0));
        self.as_mut().set_stretch_percent(stretch_percent.unwrap_or(0.0));
        // How far apart, early or late; -1 means not measured.
        self.as_mut().set_beat_error_ms(error_ms.map_or(-1.0, f64::abs));
    }

    pub fn window_seen(self: Pin<&mut Self>, seen: bool) {
        SHOWN.store(seen, Ordering::Relaxed);
        if seen {
            // Whatever was held back while it could not be seen.
            self.refresh();
        }
    }

    pub fn start(self: Pin<&mut Self>, text: &QString) -> QString {
        let text = text.to_string();
        if text.trim().is_empty() {
            return qs("Paste a YouTube link first.");
        }
        match seed_from_text(&text) {
            Some(seed) => {
                self.begin(seed);
                QString::default()
            }
            None => qs("That is not a YouTube song or playlist link."),
        }
    }

    pub fn start_video(self: Pin<&mut Self>, id: &QString) {
        self.begin(DjSeed::Video(id.to_string()));
    }

    pub fn start_playlist(self: Pin<&mut Self>, link: &QString) -> bool {
        match DjSeed::playlist(&link.to_string(), None) {
            Some(seed) => {
                self.begin(seed);
                true
            }
            None => false,
        }
    }

    pub fn start_mix(self: Pin<&mut Self>) {
        self.begin(DjSeed::MyMix);
    }

    pub fn retry(self: Pin<&mut Self>) {
        if let Some(seed) = self.last_seed.clone() {
            self.begin(seed);
        }
    }

    pub fn play(&self) {
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn toggle_play(&self) {
        self.send(Command::TogglePlay);
    }

    pub fn next(&self) {
        self.send(Command::Next);
    }

    pub fn previous(&self) {
        self.send(Command::Previous);
    }

    pub fn seek(&self, seconds: f64) {
        self.send(Command::Seek(seconds.max(0.0)));
    }

    pub fn set_volume(&self, volume: f64) {
        self.send(Command::SetMaster(volume.clamp(0.0, 1.0)));
    }

    pub fn set_crossfade_seconds(&self, seconds: f64) {
        self.send(Command::SetCrossfade(seconds.clamp(0.0, 12.0)));
    }

    /// Mixes this many bars long (0: cuts); see [`Command::SetFadeBars`].
    pub fn set_fade_bars_to(&self, bars: i32) {
        self.send(Command::SetFadeBars(u32::try_from(bars).unwrap_or(0)));
    }

    pub fn set_match(&self, on: bool) {
        self.send(Command::SetMatchBeats(on));
    }

    pub fn set_on_beat(&self, on: bool) {
        self.send(Command::SetStartOnBeat(on));
    }

    pub fn set_transition_to(&self, name: &QString) {
        if let Some(transition) = crate::engine::api::Transition::from_name(&name.to_string()) {
            self.send(Command::SetTransition(transition));
        }
    }

    pub fn set_energy_to(&self, name: &QString) {
        if let Some(energy) = crate::engine::api::Energy::from_name(&name.to_string()) {
            self.send(Command::SetEnergy(energy));
        }
    }

    pub fn set_dev_log_to(&self, name: &QString) {
        if let Some(level) = crate::devlog::Level::from_name(&name.to_string()) {
            self.send(Command::SetDevLog(level));
        }
    }

    pub fn flag(&self, note: &QString) {
        self.send(Command::Flag(note.to_string()));
    }

    pub fn play_next(&self, id: &QString) {
        self.send(Command::PlayNext(id.to_string()));
    }

    pub fn play_now(&self, id: &QString) {
        self.send(Command::PlayNext(id.to_string()));
        self.send(Command::Next);
    }

    pub fn remove(&self, id: &QString) {
        self.send(Command::Remove(id.to_string()));
    }

    pub fn move_to(&self, id: &QString, index: i32) {
        self.send(Command::MoveTo(id.to_string(), index.max(0) as usize));
    }

    pub fn env(&self, name: &QString) -> QString {
        qs(&std::env::var(name.to_string()).unwrap_or_default())
    }

    pub fn start_list(self: Pin<&mut Self>, id: &QString, title: &QString, shuffle: bool) -> bool {
        let title = Some(title.to_string()).filter(|t| !t.trim().is_empty());
        match DjSeed::playlist(&id.to_string(), title) {
            Some(seed) => {
                self.begin(seed.shuffled(shuffle));
                true
            }
            None => false,
        }
    }

    /// Sends what a session does with an outside track, or starts one from it.
    fn outside(mut self: Pin<&mut Self>, track: Track, commands: impl FnOnce(Track) -> Vec<Command>) {
        if self.has_track && !track.id.is_empty() {
            for command in commands(track) {
                self.send(command);
            }
        } else if !track.id.is_empty() {
            // (Downloaded, it starts even when its radio cannot be had.)
            crate::mylib_sync::remember(&track);
            let label = if track.title.is_empty() { "Radio of a song".to_owned() } else { format!("Radio of {}", track.title) };
            self.as_mut().begin(DjSeed::Video(track.id));
            self.as_mut().set_seed_label(qs(&label));
        }
    }

    pub fn play_track_now(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64) {
        let current = self.sides[self.front].id.clone();
        self.outside(outside_track(id, title, artist, cover, seconds), |track| {
            if track.id == current { Vec::new() } else { vec![Command::PlayNextTrack(track), Command::Next] }
        });
    }

    pub fn play_track_next(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64) {
        self.outside(outside_track(id, title, artist, cover, seconds), |track| vec![Command::PlayNextTrack(track)]);
    }

    pub fn enqueue_track(self: Pin<&mut Self>, id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64) {
        self.outside(outside_track(id, title, artist, cover, seconds), |track| vec![Command::Enqueue(track)]);
    }
}

/// A track as a list outside the session shows it.
fn outside_track(id: &QString, title: &QString, artist: &QString, cover: &QString, seconds: f64) -> Track {
    let artist = artist.to_string();
    Track {
        id: id.to_string(),
        title: title.to_string(),
        artists: (!artist.is_empty()).then(|| Artist { name: artist, channel_id: None }).into_iter().collect(),
        album: None,
        duration: (seconds.is_finite() && seconds > 0.0).then(|| Duration::from_secs_f64(seconds)),
        thumbnail: cover.to_string().parse().ok(),
        year: None,
        kind: TrackKind::Video,
    }
}

// ---------------------------------------------------------------------------
// The demo
// ---------------------------------------------------------------------------

struct DemoTrack {
    title: &'static str,
    artist: &'static str,
    seconds: f64,
    bpm: f64,
    /// Where its drums come in, for "Start on the Beat".
    entry: f64,
    art: Art,
}

#[derive(Clone, Copy)]
enum Style {
    Sun,
    Rings,
    Haze,
    Bands,
    Dunes,
    Moon,
}

#[derive(Clone, Copy)]
struct Art {
    style: Style,
    /// Dark, middle and bright colour, `0xRRGGBB`.
    colours: [u32; 3],
}

const fn art(style: Style, dark: u32, middle: u32, bright: u32) -> Art {
    Art { style, colours: [dark, middle, bright] }
}

const CATALOGUE: &[DemoTrack] = &[
    DemoTrack { title: "Amber Hours", artist: "Lumen & Vale", seconds: 222.0, bpm: 122.0, entry: 0.0, art: art(Style::Sun, 0x2a1033, 0xe2543e, 0xffc15a) },
    DemoTrack { title: "Night Swim", artist: "Coastal Static", seconds: 245.0, bpm: 124.0, entry: 7.4, art: art(Style::Dunes, 0x071a2e, 0x1f6f8b, 0x7fe3d4) },
    DemoTrack { title: "Paper Lanterns", artist: "Mira Solen", seconds: 198.0, bpm: 118.0, entry: 0.0, art: art(Style::Haze, 0x3b0f2b, 0xd9376e, 0xffb199) },
    DemoTrack { title: "Low Tide Radio", artist: "The Parallels", seconds: 235.0, bpm: 120.0, entry: 11.8, art: art(Style::Bands, 0x10231c, 0x2f8f6b, 0xf2e3a0) },
    DemoTrack { title: "Velvet Motorway", artist: "Kasimir", seconds: 312.0, bpm: 126.0, entry: 15.2, art: art(Style::Rings, 0x160b38, 0x6b3fd4, 0xf08fd0) },
    DemoTrack { title: "Soft Machines", artist: "Ode to Juno", seconds: 227.0, bpm: 110.0, entry: 0.0, art: art(Style::Moon, 0x0d1420, 0x39507a, 0xf3d9b1) },
    DemoTrack { title: "Halcyon Drive", artist: "Nova Arcade", seconds: 261.0, bpm: 128.0, entry: 8.1, art: art(Style::Sun, 0x08142e, 0x2a6fdb, 0x9ff0ff) },
    DemoTrack { title: "Slow Burn, Fast Car", artist: "Rue Delacroix", seconds: 189.0, bpm: 96.0, entry: 0.0, art: art(Style::Bands, 0x2b0d0d, 0xc8402a, 0xffd27a) },
    DemoTrack { title: "Glasshouse", artist: "Tessel", seconds: 288.0, bpm: 123.0, entry: 16.0, art: art(Style::Haze, 0x06222a, 0x16a394, 0xd6ff9c) },
    DemoTrack { title: "Copper Sun", artist: "Idris Kaan feat. Lune", seconds: 213.0, bpm: 104.0, entry: 0.0, art: art(Style::Dunes, 0x2d1408, 0xc96a2b, 0xffd9a0) },
    DemoTrack { title: "Afterimage", artist: "Hollow Coves Club", seconds: 242.0, bpm: 125.0, entry: 6.3, art: art(Style::Rings, 0x1c0a1a, 0xb8336a, 0xffa26b) },
    DemoTrack { title: "Marigold", artist: "Sundial Youth", seconds: 178.0, bpm: 92.0, entry: 0.0, art: art(Style::Moon, 0x241a05, 0xb98a1e, 0xfff1c2) },
    DemoTrack { title: "Tangerine Static", artist: "Polar Atlas", seconds: 206.0, bpm: 121.0, entry: 9.7, art: art(Style::Haze, 0x2a0e05, 0xf0692a, 0xffe08a) },
    DemoTrack {
        title: "Blue Hour Ballad (Live at the Conservatory, Extended Version)",
        artist: "Sofia Marchetti & The Night Orchestra",
        seconds: 374.0,
        bpm: 84.0,
        entry: 0.0,
        art: art(Style::Moon, 0x0a1030, 0x3d4fc4, 0xc9d4ff),
    },
    DemoTrack { title: "Kintsugi", artist: "Aoki Rei", seconds: 231.0, bpm: 127.0, entry: 12.4, art: art(Style::Bands, 0x141414, 0x8a6a2f, 0xf6d98b) },
    DemoTrack { title: "Neon Orchard", artist: "Ferris Wheelhouse", seconds: 251.0, bpm: 119.0, entry: 5.5, art: art(Style::Sun, 0x1a0b2e, 0xa23bd1, 0x7df2c4) },
    DemoTrack { title: "Salt & Signal", artist: "Harbour Lights", seconds: 219.0, bpm: 116.0, entry: 0.0, art: art(Style::Dunes, 0x1b1024, 0x8d4a9c, 0xffc2a8) },
    DemoTrack { title: "Quiet Engines", artist: "Mono Lake", seconds: 276.0, bpm: 122.0, entry: 14.0, art: art(Style::Rings, 0x0b1f1a, 0x1f9d76, 0xeaf7c1) },
];

/// The gap before a demo session's first track "is ready".
const DEMO_START: f64 = 1.1;
const DEMO_QUEUE: usize = 12;

/// Which picture of the DJ the demo opens on (`KQ_DJ_DEMO=<scene>`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Scene {
    /// The start view; everything then works as it would.
    Idle,
    Play,
    Paused,
    /// A track about to end: the crossfade starts two seconds in.
    Mix,
    /// The same, and the crossfade stays two thirds in.
    MixHold,
    /// Never gets its first track.
    Loading,
    Error,
    /// Plays with nothing queued.
    Empty,
}

/// Where the demo's covers are, drawn on first use.
fn demo_art_dir() -> std::path::PathBuf {
    let art_dir = std::env::temp_dir().join("kinora-qml-demo-art");
    let _ = std::fs::create_dir_all(&art_dir);
    for (index, track) in CATALOGUE.iter().enumerate() {
        let path = art_dir.join(format!("{index:02}.bmp"));
        if !path.exists() {
            let _ = std::fs::write(&path, bmp(&paint(track.art, index as u32), ART_SIDE));
        }
    }
    art_dir
}

/// The demo's songs, for whoever else shows made-up music (the library).
pub fn demo_catalogue() -> Vec<TrackView> {
    let art_dir = demo_art_dir();
    CATALOGUE
        .iter()
        .enumerate()
        .map(|(index, track)| TrackView {
            id: format!("demo{index:07}"),
            title: track.title.to_owned(),
            artist: track.artist.to_owned(),
            cover: Some(format!("file://{}", art_dir.join(format!("{index:02}.bmp")).display())),
            duration: Some(track.seconds),
        })
        .collect()
}

/// A made-up DJ: no sound, no network.
pub struct DemoDriver {
    scene: Scene,
    art_dir: std::path::PathBuf,
    snapshot: Snapshot,
    /// Catalogue indices: what plays, what fades in, what waits, what played.
    current: Option<usize>,
    incoming: Option<usize>,
    queue: Vec<usize>,
    history: Vec<usize>,
    /// Hands out the catalogue in order, for refills.
    cursor: usize,
    /// Seconds until the session that was asked for "is ready".
    starting: Option<f64>,
    fail: bool,
    /// The fade under way: seconds done and its length.
    fade: Option<(f64, f64)>,
    incoming_position: f64,
    paused: bool,
    last_tick: Option<Instant>,
    clock: f64,
}

impl DemoDriver {
    /// The demo for `KQ_DJ_DEMO`'s value: `play`, `paused`, `mix`, `mixhold`,
    /// `loading`, `error`, `empty`; anything else opens on the start view.
    pub fn from_env(value: &str) -> Self {
        let scene = match value {
            "play" => Scene::Play,
            "paused" => Scene::Paused,
            "mix" => Scene::Mix,
            "mixhold" => Scene::MixHold,
            "loading" => Scene::Loading,
            "error" => Scene::Error,
            "empty" => Scene::Empty,
            _ => Scene::Idle,
        };
        let art_dir = demo_art_dir();
        let mut demo = Self {
            scene,
            art_dir,
            snapshot: Snapshot { master: 0.8, crossfade: 6.0, fade_bars: 4, match_beats: true, ..Snapshot::default() },
            current: None,
            incoming: None,
            queue: Vec::new(),
            history: Vec::new(),
            cursor: 0,
            starting: None,
            fail: false,
            fade: None,
            incoming_position: 0.0,
            paused: false,
            last_tick: None,
            clock: 0.0,
        };
        if scene != Scene::Idle {
            demo.start(DjSeed::MyMix);
            // Scenes are for pictures: no waiting for the first track.
            if !matches!(scene, Scene::Loading | Scene::Error) {
                demo.starting = Some(0.0);
            }
        }
        demo
    }

    fn view(&self, index: usize) -> TrackView {
        let track = &CATALOGUE[index];
        TrackView {
            id: format!("demo{index:07}"),
            title: track.title.to_owned(),
            artist: track.artist.to_owned(),
            cover: Some(format!("file://{}", self.art_dir.join(format!("{index:02}.bmp")).display())),
            duration: Some(track.seconds),
        }
    }

    fn index_of(id: &str) -> Option<usize> {
        id.strip_prefix("demo")?.parse().ok().filter(|i| *i < CATALOGUE.len())
    }

    fn start(&mut self, seed: DjSeed) {
        let first = match &seed {
            DjSeed::MyMix => 0,
            DjSeed::Video(id) => {
                Self::index_of(id).unwrap_or_else(|| id.bytes().map(usize::from).sum::<usize>() % CATALOGUE.len())
            }
            DjSeed::Playlist { id, .. } => (id.len() * 7) % CATALOGUE.len(),
        };
        self.fail = self.scene == Scene::Error || matches!(&seed, DjSeed::Video(id) if id.starts_with("fail"));
        self.current = None;
        self.incoming = None;
        self.fade = None;
        self.queue.clear();
        self.history.clear();
        self.cursor = first;
        self.paused = false;
        self.starting = Some(DEMO_START);
        self.snapshot.position = 0.0;
        self.snapshot.beat = BeatView::default();
    }

    fn refill(&mut self) {
        if self.scene == Scene::Empty {
            return;
        }
        let mut tries = 0;
        while self.queue.len() < DEMO_QUEUE && tries < CATALOGUE.len() * 2 {
            let index = self.cursor % CATALOGUE.len();
            self.cursor += 1;
            tries += 1;
            if Some(index) != self.current && Some(index) != self.incoming && !self.queue.contains(&index) {
                self.queue.push(index);
            }
        }
    }

    fn ready(&mut self) {
        self.starting = None;
        if self.fail {
            return;
        }
        let first = self.cursor % CATALOGUE.len();
        self.cursor += 1;
        self.current = Some(first);
        self.refill();
        let length = CATALOGUE[first].seconds;
        self.snapshot.position = match self.scene {
            Scene::Play | Scene::Paused | Scene::Empty => 47.0,
            Scene::Mix | Scene::MixHold => length - self.snapshot.crossfade.max(2.0) - 2.0,
            _ => 0.0,
        };
        self.paused = self.scene == Scene::Paused;
    }

    /// Starts fading into `next` over the crossfade setting.
    fn mix_into(&mut self, next: usize) {
        let Some(current) = self.current else { return };
        if let Some(interrupted) = self.incoming.take() {
            // A change asked for during a fade ends that fade.
            self.history.push(current);
            self.current = Some(interrupted);
            self.snapshot.position = self.incoming_position;
        }
        let current = self.current.unwrap_or(current);
        self.incoming = Some(next);
        self.incoming_position = if self.snapshot.start_on_beat { CATALOGUE[next].entry } else { 0.0 };
        let length = self.snapshot.crossfade.min(CATALOGUE[next].seconds / 4.0);
        self.fade = Some((0.0, length));
        self.paused = false;

        let (out, into) = (CATALOGUE[current].bpm, CATALOGUE[next].bpm);
        // Half and double time count as the same tempo.
        let target = [into, into * 2.0, into / 2.0]
            .into_iter()
            .min_by(|a, b| (a / out - 1.0).abs().total_cmp(&(b / out - 1.0).abs()))
            .unwrap_or(into);
        let stretch = (out / target - 1.0) * 100.0;
        let matched = self.snapshot.match_beats && stretch.abs() <= 8.0;
        self.snapshot.beat = BeatView {
            bpm_out: Some(out),
            bpm_in: Some(into),
            stretch_percent: matched.then_some(stretch),
            matched,
            error_ms: matched.then_some(24.0),
        };
        if length <= 0.0 {
            self.finish_mix();
        }
    }

    fn finish_mix(&mut self) {
        let Some(next) = self.incoming.take() else { return };
        if let Some(current) = self.current.replace(next) {
            self.history.push(current);
        }
        self.snapshot.position = self.incoming_position;
        self.fade = None;
        self.refill();
    }

    fn advance(&mut self) {
        if self.queue.is_empty() {
            self.refill();
        }
        if self.queue.is_empty() {
            return;
        }
        let next = self.queue.remove(0);
        self.mix_into(next);
    }
}

impl DjDriver for DemoDriver {
    fn command(&mut self, command: Command) {
        match command {
            Command::Start(seed) => self.start(seed),
            Command::Play => self.paused = false,
            Command::Pause => self.paused = true,
            Command::TogglePlay => self.paused = !self.paused,
            Command::Next => self.advance(),
            Command::Previous => {
                if self.snapshot.position > 3.0 || self.history.is_empty() {
                    self.snapshot.position = 0.0;
                } else if let (Some(previous), Some(current)) = (self.history.pop(), self.current) {
                    self.mix_into(previous);
                    // Next returns to the track that was left; the fade's end
                    // must not list it as played.
                    self.queue.insert(0, current);
                    self.queue.truncate(DEMO_QUEUE + 4);
                }
            }
            Command::Seek(seconds) => {
                if let (Some(current), None) = (self.current, self.incoming) {
                    self.snapshot.position = seconds.clamp(0.0, CATALOGUE[current].seconds - 0.5);
                }
            }
            Command::SetMaster(volume) => self.snapshot.master = volume.clamp(0.0, 1.0),
            Command::SetCrossfade(seconds) => {
                self.snapshot.crossfade = seconds.clamp(0.0, 12.0);
                self.snapshot.fade_bars = crate::engine::api::bars_for_plain(self.snapshot.crossfade);
            }
            Command::SetFadeBars(bars) => {
                self.snapshot.fade_bars = bars;
                self.snapshot.crossfade = crate::engine::api::plain_fade_for(bars);
            }
            Command::SetMatchBeats(on) => self.snapshot.match_beats = on,
            Command::SetStartOnBeat(on) => self.snapshot.start_on_beat = on,
            Command::SetTransition(transition) => self.snapshot.transition = transition,
            Command::SetEnergy(energy) => self.snapshot.energy = energy,
            Command::SetDevLog(level) => self.snapshot.dev_log = level,
            Command::Flag(_) => {}
            Command::PlayNext(id) => {
                if let Some(index) = Self::index_of(&id) {
                    if let Some(at) = self.queue.iter().position(|i| *i == index) {
                        let track = self.queue.remove(at);
                        self.queue.insert(0, track);
                    }
                }
            }
            Command::Remove(id) => {
                if let Some(index) = Self::index_of(&id) {
                    self.queue.retain(|i| *i != index);
                }
            }
            // (The demo mixes by no analysis.)
            Command::Reshape(_) => {}
            Command::MoveTo(id, to) => {
                if let Some(index) = Self::index_of(&id) {
                    if let Some(at) = self.queue.iter().position(|i| *i == index) {
                        let track = self.queue.remove(at);
                        self.queue.insert(to.min(self.queue.len()), track);
                    }
                }
            }
            Command::Enqueue(track) => {
                if let Some(index) = Self::index_of(&track.id)
                    && self.current.is_some()
                    && Some(index) != self.current
                    && !self.queue.contains(&index)
                {
                    self.queue.push(index);
                }
            }
            Command::PlayNextTrack(track) => {
                if let Some(index) = Self::index_of(&track.id)
                    && self.current.is_some()
                    && Some(index) != self.current
                {
                    self.queue.retain(|i| *i != index);
                    self.queue.insert(0, index);
                }
            }
            Command::Wake => {}
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let elapsed = self.last_tick.replace(now).map_or(0.0, |last| (now - last).as_secs_f64()).min(0.25);
        self.clock += elapsed;

        if let Some(left) = self.starting {
            if self.scene != Scene::Loading || self.fail {
                let left = left - elapsed;
                if left <= 0.0 {
                    self.ready();
                } else {
                    self.starting = Some(left);
                }
            }
        }

        let Some(current) = self.current else { return };
        if self.paused {
            return;
        }
        self.snapshot.position += elapsed;
        let length = CATALOGUE[current].seconds;

        if let Some((done, total)) = self.fade {
            let hold = self.scene == Scene::MixHold && done >= total * 0.66;
            if hold {
                // The picture stays; so does the clock.
                self.snapshot.position -= elapsed;
            } else {
                self.incoming_position += elapsed;
                let done = done + elapsed;
                self.fade = Some((done, total));
                if self.snapshot.beat.matched {
                    // The beats start a few hundredths apart and are pulled together.
                    let settle = 3.0 + 21.0 * (-done / 1.6).exp();
                    let wobble = 1.2 * (self.clock * 5.3).sin();
                    self.snapshot.beat.error_ms = Some((settle + wobble).max(0.4));
                }
                if done >= total {
                    self.finish_mix();
                }
            }
        } else if self.snapshot.position >= length - self.snapshot.crossfade {
            if self.queue.is_empty() {
                self.refill();
            }
            if !self.queue.is_empty() {
                self.advance();
            } else if self.snapshot.position >= length {
                self.snapshot.position = length;
                self.paused = true;
            }
        }
    }

    fn snapshot(&self) -> Snapshot {
        let mut snapshot = self.snapshot.clone();
        snapshot.current = self.current.map(|i| self.view(i));
        snapshot.incoming = self.incoming.map(|i| self.view(i));
        snapshot.queue = self.queue.iter().map(|i| self.view(*i)).collect();
        snapshot.duration = self.current.map(|i| CATALOGUE[i].seconds);
        snapshot.mix = self.fade.map_or(0.0, |(done, total)| if total > 0.0 { (done / total).clamp(0.0, 1.0) } else { 1.0 });
        snapshot.can_go_back = self.current.is_some();
        snapshot.error = None;
        snapshot.phase = if self.starting.is_some() {
            Phase::Starting
        } else if self.fail {
            snapshot.error = Some("YouTube did not answer in time. Check the connection and try again.".to_owned());
            Phase::Error
        } else if self.current.is_none() {
            Phase::Idle
        } else if self.paused {
            Phase::Paused
        } else if self.incoming.is_some() {
            Phase::Mixing
        } else {
            Phase::Playing
        };
        snapshot
    }
}

// Artwork for the demo, drawn here so nothing is fetched.

const ART_SIDE: usize = 360;

fn channels(colour: u32) -> [f32; 3] {
    [(colour >> 16 & 255) as f32 / 255.0, (colour >> 8 & 255) as f32 / 255.0, (colour & 255) as f32 / 255.0]
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn noise(x: u32, y: u32, seed: u32) -> f32 {
    let mut n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263) ^ seed.wrapping_mul(2_246_822_519);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xffff) as f32 / 65535.0
}

/// One cover, as `ART_SIDE`² RGB pixels from the top row down.
fn paint(art: Art, seed: u32) -> Vec<u8> {
    let [dark, middle, bright] = art.colours.map(channels);
    let pixel = 1.5 / ART_SIDE as f32;
    let wobble = seed as f32 * 0.37;
    let mut out = Vec::with_capacity(ART_SIDE * ART_SIDE * 3);
    for row in 0..ART_SIDE {
        for column in 0..ART_SIDE {
            let (x, y) = (column as f32 / ART_SIDE as f32, row as f32 / ART_SIDE as f32);
            let mut colour = match art.style {
                Style::Sun => {
                    let sky = lerp(dark, middle, smooth(0.0, 0.85, y));
                    let (dx, dy) = (x - 0.5, y - 0.56);
                    let distance = (dx * dx + dy * dy).sqrt();
                    let disc = 1.0 - smooth(0.27 - pixel, 0.27 + pixel, distance);
                    // The sun is cut into slats that thicken towards the horizon.
                    let below = ((y - 0.5) / 0.33).clamp(0.0, 1.0);
                    let slat = ((y * 26.0).fract() - 0.5).abs() * 2.0;
                    let cut = smooth(0.02, 0.08, below) * (1.0 - smooth(below * 0.8 - 0.05, below * 0.8 + 0.05, slat));
                    let sun = lerp(bright, middle, smooth(0.3, 0.84, y));
                    let glow = (1.0 - smooth(0.2, 0.6, distance)) * 0.35;
                    let lit = lerp(sky, bright, glow);
                    let ground = smooth(0.84 - pixel, 0.84 + pixel, y);
                    lerp(lerp(lit, sun, disc * (1.0 - cut)), lerp(dark, middle, 0.18), ground)
                }
                Style::Rings => {
                    let (dx, dy) = (x - 0.68, y - 0.34);
                    let distance = (dx * dx + dy * dy).sqrt();
                    let ring = (distance * 9.0 - wobble).fract();
                    let edge = smooth(0.0, 0.06, ring) * (1.0 - smooth(0.5, 0.56, ring));
                    let base = lerp(dark, middle, smooth(0.0, 1.1, distance));
                    lerp(base, lerp(bright, middle, smooth(0.1, 0.9, distance)), edge * 0.9)
                }
                Style::Haze => {
                    let blob = |cx: f32, cy: f32, radius: f32| {
                        let (dx, dy) = (x - cx, y - cy);
                        (-(dx * dx + dy * dy) / (radius * radius)).exp()
                    };
                    let a = blob(0.28 + 0.1 * wobble.sin(), 0.3, 0.42);
                    let b = blob(0.76, 0.7 + 0.08 * wobble.cos(), 0.36);
                    let c = blob(0.2, 0.92, 0.3);
                    lerp(lerp(lerp(dark, middle, a), bright, b * 0.9), middle, c * 0.6)
                }
                Style::Bands => {
                    let along = x * 0.72 + y * 0.69;
                    let band = (along * 5.0 + wobble).fract();
                    let index = (along * 5.0 + wobble).floor() as i32;
                    let tone = match index.rem_euclid(4) {
                        0 => dark,
                        1 => middle,
                        2 => lerp(middle, bright, 0.55),
                        _ => bright,
                    };
                    let previous = match (index - 1).rem_euclid(4) {
                        0 => dark,
                        1 => middle,
                        2 => lerp(middle, bright, 0.55),
                        _ => bright,
                    };
                    lerp(previous, tone, smooth(0.0, 0.03, band))
                }
                Style::Dunes => {
                    let mut colour = lerp(bright, middle, smooth(0.0, 0.75, y));
                    for layer in 0..5 {
                        let depth = layer as f32 / 4.0;
                        let height = 0.4 + depth * 0.13
                            + 0.055 * ((x * (2.4 + depth * 1.7) + wobble + depth * 5.0) * std::f32::consts::TAU / 2.0).sin()
                            + 0.02 * ((x * 9.0 + depth * 3.0) * 2.0).sin();
                        let shade = lerp(middle, dark, 0.25 + depth * 0.75);
                        colour = lerp(colour, shade, smooth(height - pixel, height + pixel, y));
                    }
                    colour
                }
                Style::Moon => {
                    let (dx, dy) = (x - 0.5, y - 0.44);
                    let distance = (dx * dx + dy * dy).sqrt();
                    let sky = lerp(dark, middle, smooth(0.2, 1.1, y) * 0.8);
                    let halo = (1.0 - smooth(0.24, 0.62, distance)) * 0.4;
                    let disc = 1.0 - smooth(0.25 - pixel, 0.25 + pixel, distance);
                    // Lit from the upper left, in shade towards the lower right.
                    let (sx, sy) = (dx - 0.09, dy - 0.07);
                    let shade = smooth(0.16, 0.34, (sx * sx + sy * sy).sqrt() + 0.12);
                    let star = if noise(column as u32 / 2, row as u32 / 2, seed) > 0.994 { 0.6 } else { 0.0 };
                    let back = lerp(lerp(sky, bright, halo), bright, star * (1.0 - disc));
                    lerp(back, lerp(bright, middle, 1.0 - shade * 0.9), disc)
                }
            };
            // A little grain and a soft vignette, as on print.
            let grain = (noise(column as u32, row as u32, seed + 17) - 0.5) * 0.045;
            let (vx, vy) = (x - 0.5, y - 0.5);
            let vignette = 1.0 - 0.32 * smooth(0.35, 0.8, (vx * vx + vy * vy).sqrt());
            for channel in &mut colour {
                *channel = ((*channel + grain) * vignette).clamp(0.0, 1.0);
            }
            out.extend(colour.map(|c| (c * 255.0).round() as u8));
        }
    }
    out
}

/// A 24-bit BMP of square RGB pixels.
fn bmp(rgb: &[u8], side: usize) -> Vec<u8> {
    let row = (side * 3).div_ceil(4) * 4;
    let size = 54 + row * side;
    let mut out = Vec::with_capacity(size);
    out.extend(b"BM");
    out.extend((size as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((side as i32).to_le_bytes());
    out.extend((side as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend([0; 24]);
    for y in (0..side).rev() {
        for pixel in rgb[y * side * 3..(y + 1) * side * 3].chunks_exact(3) {
            out.extend([pixel[2], pixel[1], pixel[0]]);
        }
        out.extend(std::iter::repeat_n(0, row - side * 3));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(demo: &mut DemoDriver, seconds: f64) {
        // Ticks are timed by the clock; stand in for it.
        let ticks = (seconds / 0.02) as usize;
        for _ in 0..ticks {
            demo.last_tick = Some(Instant::now() - Duration::from_millis(20));
            demo.tick();
        }
    }

    #[test]
    fn reads_links_and_ids() {
        assert_eq!(seed_from_text(" dQw4w9WgXcQ "), Some(DjSeed::Video("dQw4w9WgXcQ".into())));
        assert_eq!(
            seed_from_text("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=3"),
            Some(DjSeed::Video("dQw4w9WgXcQ".into()))
        );
        assert_eq!(seed_from_text("https://youtu.be/dQw4w9WgXcQ?si=x"), Some(DjSeed::Video("dQw4w9WgXcQ".into())));
        // A song inside one of YouTube's mixes is the song.
        assert_eq!(
            seed_from_text("https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVMdQw4w9WgXcQ"),
            Some(DjSeed::Video("dQw4w9WgXcQ".into()))
        );
        let playlist = seed_from_text("https://www.youtube.com/playlist?list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf");
        assert!(matches!(playlist, Some(DjSeed::Playlist { .. })), "{playlist:?}");
        let in_playlist = seed_from_text("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf");
        assert!(matches!(in_playlist, Some(DjSeed::Playlist { .. })), "{in_playlist:?}");
        assert_eq!(seed_from_text("hello there"), None);
        assert_eq!(seed_from_text(""), None);
    }

    #[test]
    fn demo_plays_mixes_and_moves_on() {
        let mut demo = DemoDriver::from_env("mix");
        run(&mut demo, 0.1);
        let before = demo.snapshot();
        assert_eq!(before.phase, Phase::Playing);
        let first = before.current.clone().unwrap();
        run(&mut demo, 4.0);
        let during = demo.snapshot();
        assert_eq!(during.phase, Phase::Mixing);
        assert!(during.mix > 0.1 && during.mix < 0.9, "{}", during.mix);
        assert!(during.beat.bpm_in.is_some());
        let incoming = during.incoming.clone().unwrap();
        assert!(!during.queue.contains(&incoming));
        run(&mut demo, 6.0);
        let after = demo.snapshot();
        assert_eq!(after.phase, Phase::Playing);
        assert_eq!(after.current, Some(incoming));
        assert_eq!(after.mix, 0.0);
        assert_ne!(after.current, Some(first));
    }

    #[test]
    fn demo_queue_commands() {
        let mut demo = DemoDriver::from_env("play");
        run(&mut demo, 0.1);
        let queue = demo.snapshot().queue;
        let (second, last) = (queue[1].id.clone(), queue[queue.len() - 1].id.clone());
        demo.command(Command::PlayNext(last.clone()));
        assert_eq!(demo.snapshot().queue[0].id, last);
        demo.command(Command::MoveTo(last.clone(), 3));
        assert_eq!(demo.snapshot().queue[3].id, last);
        demo.command(Command::Remove(second.clone()));
        assert!(demo.snapshot().queue.iter().all(|t| t.id != second));
        demo.command(Command::Pause);
        assert_eq!(demo.snapshot().phase, Phase::Paused);
    }

    #[test]
    fn demo_takes_tracks_from_outside() {
        let mut demo = DemoDriver::from_env("play");
        run(&mut demo, 0.1);
        let outside = |index: usize| Track {
            id: format!("demo{index:07}"),
            title: String::new(),
            artists: Vec::new(),
            album: None,
            duration: None,
            thumbnail: None,
            year: None,
            kind: TrackKind::Video,
        };
        let playing = demo.snapshot().current.unwrap().id;
        demo.command(Command::PlayNextTrack(outside(16)));
        assert_eq!(demo.snapshot().queue[0].id, "demo0000016");
        demo.command(Command::Enqueue(outside(17)));
        assert_eq!(demo.snapshot().queue.last().unwrap().id, "demo0000017");
        let length = demo.snapshot().queue.len();
        demo.command(Command::Enqueue(outside(17)));
        demo.command(Command::Enqueue(outside(0)));
        assert_eq!(demo.snapshot().queue.len(), length);
        assert_eq!(demo.snapshot().current.unwrap().id, playing);
        assert_eq!(demo_catalogue().len(), CATALOGUE.len());
    }

    #[test]
    fn host_applies_commands_and_publishes() {
        let host = DjHost::spawn(Box::new(DemoDriver::from_env("play")));
        std::thread::sleep(Duration::from_millis(120));
        assert_eq!(host.latest.lock().unwrap().phase, Phase::Playing);
        host.commands.send(Command::Pause).unwrap();
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(host.latest.lock().unwrap().phase, Phase::Paused);
    }

    #[test]
    fn bmp_has_its_size() {
        let picture = bmp(&[255; 5 * 5 * 3], 5);
        assert_eq!(picture.len(), 54 + 16 * 5);
        assert_eq!(&picture[..2], b"BM");
    }
}
