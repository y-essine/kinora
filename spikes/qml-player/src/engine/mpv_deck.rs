//! [`super::api::Deck`] on libmpv: one audio-only player.
//!
//! A thread of its own is the only one that talks to mpv and reads its events,
//! so no call on [`MpvDeck`] can wait for the player, and dropping a deck in
//! the middle of anything just tells that thread to clean up. No callback is
//! registered with mpv, so nothing of ours can be called after it is freed.

use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::NonNull;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use super::api::{Deck, DeckEvent, DeckState};

/// What libmpv needs to open prepared manifests: local files that point at
/// https streams.
pub(super) const LAVF_OPTIONS: &str = "protocol_whitelist=[file,http,https,tcp,tls,crypto,data],\
                                       allowed_extensions=[ALL],extension_picky=0";

/// How often the position is read while playing, in seconds.
const PLAYING_TICK: f64 = 0.008;
const QUIET_TICK: f64 = 0.1;
/// A reading of the position that took longer than this says little about when it was true.
const SLOW_READ: f64 = 0.003;
/// How much of its error the clock takes in per reading.
const CLOCK_PULL: f64 = 0.05;
/// A larger error is a real jump in the audio, not noise.
const CLOCK_SNAP: f64 = 0.1;
/// The audio buffer until one is measured, in seconds.
const USUAL_DELAY: f64 = 0.3;
/// A rate change at least this big is enough to measure the audio buffer by.
const MEASURABLE_STEP: f64 = 0.005;

/// The parts of libmpv's client API used here (`mpv/client.h`, API 2.x).
pub(super) mod ffi {
    use std::ffi::{c_char, c_int, c_void};

    #[repr(C)]
    pub struct Handle {
        _private: [u8; 0],
    }

    #[repr(C)]
    pub struct Event {
        pub id: c_int,
        pub error: c_int,
        pub reply_userdata: u64,
        pub data: *mut c_void,
    }

    #[repr(C)]
    pub struct EndFile {
        pub reason: c_int,
        pub error: c_int,
        pub playlist_entry_id: i64,
        pub playlist_insert_id: i64,
        pub playlist_insert_num_entries: c_int,
    }

    #[repr(C)]
    pub struct StartFile {
        pub playlist_entry_id: i64,
    }

    #[repr(C)]
    pub struct LogMessage {
        pub prefix: *const c_char,
        pub level: *const c_char,
        pub text: *const c_char,
        pub log_level: c_int,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union NodeValue {
        pub string: *mut c_char,
        pub flag: c_int,
        pub int64: i64,
        pub double: f64,
        pub list: *mut NodeList,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Node {
        pub value: NodeValue,
        pub format: c_int,
    }

    #[repr(C)]
    pub struct NodeList {
        pub num: c_int,
        pub values: *mut Node,
        pub keys: *mut *mut c_char,
    }

    pub const FORMAT_FLAG: c_int = 3;
    pub const FORMAT_INT64: c_int = 4;
    pub const FORMAT_DOUBLE: c_int = 5;
    pub const FORMAT_NODE_MAP: c_int = 8;

    pub const EVENT_NONE: c_int = 0;
    pub const EVENT_SHUTDOWN: c_int = 1;
    pub const EVENT_LOG_MESSAGE: c_int = 2;
    pub const EVENT_START_FILE: c_int = 6;
    pub const EVENT_END_FILE: c_int = 7;
    pub const EVENT_PLAYBACK_RESTART: c_int = 21;

    pub const END_EOF: c_int = 0;
    pub const END_ERROR: c_int = 4;
    pub const END_REDIRECT: c_int = 5;

    #[link(name = "mpv")]
    unsafe extern "C" {
        pub fn mpv_create() -> *mut Handle;
        pub fn mpv_initialize(ctx: *mut Handle) -> c_int;
        pub fn mpv_terminate_destroy(ctx: *mut Handle);
        pub fn mpv_set_option_string(
            ctx: *mut Handle,
            name: *const c_char,
            value: *const c_char,
        ) -> c_int;
        pub fn mpv_command(ctx: *mut Handle, args: *mut *const c_char) -> c_int;
        pub fn mpv_command_ret(
            ctx: *mut Handle,
            args: *mut *const c_char,
            result: *mut Node,
        ) -> c_int;
        pub fn mpv_free_node_contents(node: *mut Node);
        pub fn mpv_set_property(
            ctx: *mut Handle,
            name: *const c_char,
            format: c_int,
            data: *mut c_void,
        ) -> c_int;
        pub fn mpv_get_property(
            ctx: *mut Handle,
            name: *const c_char,
            format: c_int,
            data: *mut c_void,
        ) -> c_int;
        pub fn mpv_wait_event(ctx: *mut Handle, timeout: f64) -> *mut Event;
        pub fn mpv_wakeup(ctx: *mut Handle);
        pub fn mpv_request_log_messages(ctx: *mut Handle, min_level: *const c_char) -> c_int;
        pub fn mpv_error_string(error: c_int) -> *const c_char;
        pub fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    }

    #[cfg(target_os = "linux")]
    pub const LC_NUMERIC: c_int = 1;
    #[cfg(not(target_os = "linux"))]
    pub const LC_NUMERIC: c_int = 4;
}

/// An owned mpv player, destroyed with this value.
pub(super) struct Mpv(NonNull<ffi::Handle>);

// SAFETY: libmpv's client API may be called from any thread on one handle.
unsafe impl Send for Mpv {}

impl Mpv {
    pub(super) fn create() -> Result<Self, String> {
        // Decoders start on any thread, and what `setlocale` returns is only
        // good until the next call.
        static LOCALE: Mutex<()> = Mutex::new(());
        let _locale = LOCALE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: both strings are valid. libmpv refuses any other numeric
        // locale; it is only written when it is not "C" already.
        unsafe {
            let current = ffi::setlocale(ffi::LC_NUMERIC, std::ptr::null());
            if current.is_null() || CStr::from_ptr(current) != c"C" {
                ffi::setlocale(ffi::LC_NUMERIC, c"C".as_ptr());
            }
        }
        // SAFETY: takes no arguments; a null result is handled.
        let mpv = NonNull::new(unsafe { ffi::mpv_create() })
            .map(Self)
            .ok_or_else(|| "mpv: could not create a player".to_string())?;
        // Each built-in script would be a thread in every player. Not all
        // versions have all of these, so a refused one is fine.
        for name in [
            "ytdl",
            "load-scripts",
            "osc",
            "load-stats-overlay",
            "load-console",
            "load-auto-profiles",
            "load-select",
            "load-commands",
            "load-positioning",
            "load-context-menu",
        ] {
            let _ = mpv.option(name, "no");
        }
        Ok(mpv)
    }

    pub(super) fn raw(&self) -> *mut ffi::Handle {
        self.0.as_ptr()
    }

    pub(super) fn option(&self, name: &str, value: &str) -> Result<(), String> {
        let (c_name, c_value) = (
            CString::new(name).map_err(|e| e.to_string())?,
            CString::new(value).map_err(|e| e.to_string())?,
        );
        // SAFETY: the handle is alive and both strings outlive the call.
        let status =
            unsafe { ffi::mpv_set_option_string(self.raw(), c_name.as_ptr(), c_value.as_ptr()) };
        if status < 0 {
            return Err(format!("mpv option {name}={value}: {}", error_text(status)));
        }
        Ok(())
    }

    pub(super) fn initialize(&self) -> Result<(), String> {
        // SAFETY: the handle is alive; only warnings and errors are asked for.
        // (On iOS, info too, into the dev log: decks that hang there are read from it.)
        let level = if cfg!(target_os = "ios") { c"info" } else { c"error" };
        unsafe { ffi::mpv_request_log_messages(self.raw(), level.as_ptr()) };
        // SAFETY: the handle is alive and not initialized yet.
        let status = unsafe { ffi::mpv_initialize(self.raw()) };
        if status < 0 {
            return Err(format!("mpv: could not initialize: {}", error_text(status)));
        }
        Ok(())
    }

    pub(super) fn command(&self, args: &[&CStr]) -> c_int {
        let mut pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        pointers.push(std::ptr::null());
        // SAFETY: a null-terminated array of valid strings that outlive the call.
        unsafe { ffi::mpv_command(self.raw(), pointers.as_mut_ptr()) }
    }

    /// Runs a `loadfile` and returns the id mpv gave the new playlist entry.
    fn load_entry(&self, args: &[&CStr]) -> Result<i64, c_int> {
        let mut pointers: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
        pointers.push(std::ptr::null());
        let mut result = std::mem::MaybeUninit::<ffi::Node>::zeroed();
        // SAFETY: valid arguments; on success `result` is filled in and freed below.
        unsafe {
            let status =
                ffi::mpv_command_ret(self.raw(), pointers.as_mut_ptr(), result.as_mut_ptr());
            if status < 0 {
                return Err(status);
            }
            let entry = entry_id(&*result.as_ptr());
            ffi::mpv_free_node_contents(result.as_mut_ptr());
            entry.ok_or(-1)
        }
    }

    fn set_flag(&self, name: &CStr, value: bool) {
        let mut flag = c_int::from(value);
        // SAFETY: `flag` is the format's type and outlives the call.
        unsafe {
            ffi::mpv_set_property(
                self.raw(),
                name.as_ptr(),
                ffi::FORMAT_FLAG,
                (&raw mut flag).cast::<c_void>(),
            );
        }
    }

    fn set_double(&self, name: &CStr, mut value: f64) {
        // SAFETY: `value` is the format's type and outlives the call.
        unsafe {
            ffi::mpv_set_property(
                self.raw(),
                name.as_ptr(),
                ffi::FORMAT_DOUBLE,
                (&raw mut value).cast::<c_void>(),
            );
        }
    }

    fn double(&self, name: &CStr) -> Option<f64> {
        let mut value = 0.0f64;
        // SAFETY: `value` is the format's type and outlives the call.
        let status = unsafe {
            ffi::mpv_get_property(
                self.raw(),
                name.as_ptr(),
                ffi::FORMAT_DOUBLE,
                (&raw mut value).cast::<c_void>(),
            )
        };
        (status >= 0 && value.is_finite()).then_some(value)
    }

    fn flag(&self, name: &CStr) -> Option<bool> {
        let mut value: c_int = 0;
        // SAFETY: `value` is the format's type and outlives the call.
        let status = unsafe {
            ffi::mpv_get_property(
                self.raw(),
                name.as_ptr(),
                ffi::FORMAT_FLAG,
                (&raw mut value).cast::<c_void>(),
            )
        };
        (status >= 0).then_some(value != 0)
    }

    /// The next event; it stays valid until the next call on this handle.
    pub(super) fn wait(&self, timeout: f64) -> &ffi::Event {
        // SAFETY: mpv never returns null here, and the event lives until the
        // next wait, which takes this borrow's place.
        unsafe { &*ffi::mpv_wait_event(self.raw(), timeout) }
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: this value is the only owner, and it is not used again.
        unsafe { ffi::mpv_terminate_destroy(self.raw()) };
    }
}

pub(super) fn error_text(status: c_int) -> String {
    // SAFETY: mpv returns a static string for any value.
    unsafe { CStr::from_ptr(ffi::mpv_error_string(status)) }
        .to_string_lossy()
        .into_owned()
}

/// The text of a log message event.
pub(super) fn log_text(event: &ffi::Event) -> Option<String> {
    if event.id != ffi::EVENT_LOG_MESSAGE || event.data.is_null() {
        return None;
    }
    // SAFETY: a log message event's data is this struct, with valid strings.
    let message = unsafe { &*event.data.cast::<ffi::LogMessage>() };
    let text = unsafe { CStr::from_ptr(message.text) }.to_string_lossy().trim().to_string();
    #[cfg(target_os = "ios")]
    {
        // SAFETY: as above.
        let prefix = unsafe { CStr::from_ptr(message.prefix) }.to_string_lossy();
        crate::devlog::line("mpv", &format!("{:p} {prefix}: {text}", event.data));
        // Only errors are a track's last error, as elsewhere. (MPV_LOG_LEVEL_ERROR is 20.)
        if message.log_level > 20 {
            return None;
        }
    }
    Some(text)
}

/// mpv's `volume` for a linear amplitude: mpv cubes `volume / 100`.
pub(super) fn volume_for(gain: f64) -> f64 {
    100.0 * gain.clamp(0.0, 1.0).cbrt()
}

/// The position that is heard, from mpv's readings.
///
/// `audio-pts` is the source: it is worked out when read, as what was written
/// minus what the sound device still holds (0.03 ms from a straight line when
/// measured), where `time-pos` only moves with the playback loop (14 ms). One
/// fault is put right here: mpv scales everything still in the buffer by the
/// *new* speed, so a rate change makes it jump by `change * buffer` (15 ms for
/// 4 %) and creep back as the buffer drains, while what is heard does neither.
/// So the clock knows the rates of the last moments, and that a rate is heard
/// one buffer after it was set. And after a seek while paused it reads up to a
/// buffer short until playback resumes, so the target holds until audio moves.
#[derive(Debug)]
struct Clock {
    running: bool,
    /// At a seek's or a load's target: mpv's readings mean nothing until the
    /// audio moves.
    pinned: bool,
    /// Where the track was at `at`, in seconds on the deck's timeline.
    position: f64,
    at: f64,
    /// Seconds spent playing: the rates' timeline, which stops during a pause
    /// as the sound device's buffer does.
    run: f64,
    /// The last position handed out: it never goes back while playing.
    floor: f64,
    /// How long audio takes from being written to being heard.
    delay: f64,
    delay_measured: bool,
    rate: f64,
    /// `(run, rate)`, oldest first; the first one holds from the beginning.
    rates: VecDeque<(f64, f64)>,
}

impl Clock {
    fn new() -> Self {
        Self {
            running: false,
            pinned: true,
            position: 0.0,
            at: 0.0,
            run: 0.0,
            floor: 0.0,
            delay: USUAL_DELAY,
            delay_measured: false,
            rate: 1.0,
            rates: VecDeque::from([(0.0, 1.0)]),
        }
    }

    /// A new place in a track: the buffer was flushed.
    fn reset(&mut self, now: f64, position: f64) {
        self.running = false;
        self.pinned = true;
        (self.position, self.floor, self.at) = (position, position, now);
        self.rates.clear();
        self.rates.push_back((self.run, self.rate));
    }

    /// The integral of the rates set between two moments of `run`.
    fn rates_between(&self, from: f64, to: f64) -> f64 {
        let (mut sum, mut cursor) = (0.0, from);
        let mut rate = self.rates.front().map_or(self.rate, |r| r.1);
        for &(time, next) in self.rates.iter().skip(1) {
            if time >= to {
                break;
            }
            if time > cursor {
                sum += (time - cursor) * rate;
                cursor = time;
            }
            rate = next;
        }
        sum + (to - cursor).max(0.0) * rate
    }

    /// How far the track moves in `elapsed` from now on, as it is heard.
    fn heard_over(&self, elapsed: f64) -> f64 {
        self.rates_between(self.run - self.delay, self.run + elapsed - self.delay)
    }

    fn advance(&mut self, now: f64) {
        let elapsed = (now - self.at).max(0.0);
        if self.running {
            self.position += self.heard_over(elapsed);
            self.run += elapsed;
        }
        self.at = now;
        while self.rates.len() >= 2 && self.rates[1].0 <= self.run - self.delay - 0.5 {
            self.rates.pop_front();
        }
    }

    /// How far `audio-pts` is off now, because of the rates still in the buffer.
    fn bias(&self) -> f64 {
        self.rates_between(self.run - self.delay, self.run) - self.rate * self.delay
    }

    /// A reading of `audio-pts` while the audio is moving.
    fn observe(&mut self, now: f64, pts: f64) {
        self.advance(now);
        let heard = pts - self.bias();
        let error = heard - self.position;
        if error.abs() > CLOCK_SNAP {
            self.position = heard;
            self.floor = heard;
        } else {
            self.position += CLOCK_PULL * error;
        }
    }

    /// A reading while the audio stands still.
    fn hold(&mut self, now: f64, pts: f64) {
        self.advance(now);
        self.running = false;
        if !self.pinned {
            self.position = pts - self.bias();
        }
        self.floor = self.position;
    }

    fn start(&mut self, now: f64, pts: f64) {
        self.pinned = false;
        self.hold(now, pts);
        self.running = true;
    }

    fn stop(&mut self, now: f64) {
        self.advance(now);
        self.running = false;
        self.position = self.position.max(self.floor);
        self.floor = self.position;
    }

    fn set_rate(&mut self, now: f64, rate: f64) {
        self.advance(now);
        self.rate = rate;
        match self.rates.back_mut() {
            Some(last) if last.0 >= self.run => last.1 = rate,
            _ => self.rates.push_back((self.run, rate)),
        }
    }

    fn learn_delay(&mut self, delay: f64) {
        if !(0.0..=3.0).contains(&delay) {
            return;
        }
        self.delay = if self.delay_measured {
            0.5 * (self.delay + delay)
        } else {
            delay
        };
        self.delay_measured = true;
    }

    fn read(&mut self, now: f64) -> f64 {
        if self.running {
            let position = self.position + self.heard_over((now - self.at).max(0.0));
            self.floor = self.floor.max(position);
        } else {
            self.floor = self.position;
        }
        self.floor
    }
}

/// What the deck's calls and its thread share.
struct State {
    /// Bumped by every load and stop: whatever the thread learns about an
    /// older one is dropped.
    generation: u64,
    state: DeckState,
    want_play: bool,
    events: Vec<DeckEvent>,
    clock: Clock,
    duration: Option<f64>,
    /// The newest seek asked for since the load. Until the thread has taken
    /// it in, a landing it reports is that of an earlier one.
    seek_asked: u64,
    /// An unread `Loaded` was taken back by a seek: it comes again on landing.
    owe_loaded: bool,
}

/// mpv's handle as far as waking its event loop goes: null once it is gone.
struct WakeHandle(*mut ffi::Handle);

// SAFETY: only used for `mpv_wakeup`, which may be called from any thread, and
// behind the lock that the owner takes to null it before destroying the player.
unsafe impl Send for WakeHandle {}

struct Inner {
    state: Mutex<State>,
    wake: Mutex<WakeHandle>,
    epoch: Instant,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    fn wake(&self) {
        let handle = self.wake.lock().unwrap_or_else(|e| e.into_inner());
        if !handle.0.is_null() {
            // SAFETY: not null means alive: it is nulled under this lock first.
            unsafe { ffi::mpv_wakeup(handle.0) };
        }
    }
}

enum Command {
    Load {
        generation: u64,
        uri: CString,
        start: f64,
    },
    Play,
    Pause,
    Stop,
    Seek {
        target: f64,
        id: u64,
    },
    Gain(f64),
    Rate(f64),
    Bass(f64),
    /// The filter chain, with this loop (seconds) or none, and this echo beat.
    Chain(Option<f64>, f64),
    /// What goes into the echo and what is kept of the track itself.
    Echo(f64, f64),
    /// The echo's beat (seconds), now (see [`echo_branch`]).
    EchoBeat(f64),
    /// The mids and highs, in dB.
    Eq(f64, f64),
    /// The high-pass sweep: its frequency, or none (and whether that changes).
    Filter(Option<f64>, bool),
}

/// See the module's documentation.
pub struct MpvDeck {
    inner: Arc<Inner>,
    commands: Sender<Command>,
    gain: f64,
    rate: f64,
    bass: f64,
    /// A loop asked for ([`Deck::set_loop`]): its length, where it starts
    /// once sought to, and whether the deck has played since.
    looped: Option<f64>,
    loop_from: Option<f64>,
    loop_played: bool,
    filter: Option<f64>,
    /// The echo's beat asked for, the one in the chain, and its levels.
    echo_beat: f64,
    chain_beat: f64,
    echo: (f64, f64),
    /// Mids and highs (dB) as last sent.
    eq: (f64, f64),
}

/// Each deck's filter chain. First scaletempo2, which keeps a stretched
/// track's pitch, at its own defaults (see [`STRETCH_SETTINGS`]). Then the
/// bass control, an isolator: a 4th-order Linkwitz-Riley split at 250 Hz
/// whose low band's volume a mix moves (`af-command`). The bands add back to
/// exactly the input (measured flat to 0.01 dB on noise); muted, it takes 47 dB
/// off below 80 Hz and 25 dB at 80 to 150 Hz, and almost nothing above
/// 400 Hz (a -24 dB shelf took 22 dB off the sub-bass and 2 to 7 dB of the mids).
/// Last, an echo for taking a track out: what is sent into it (`kqsend`, at
/// first nothing), its bass taken out (`ECHO_LOW_CUT`: it would fight the
/// next kick), comes back a beat later (`echo`, seconds), and again on each
/// of the [`ECHO_TAPS`] beats after, fading by [`ECHO_DECAY`] a beat, next to
/// the track itself (`kqdry`). Only the repeats: the old `aecho` also passed
/// what was sent straight through, so the beat sent was heard twice as loud.
/// The beat can change while the track plays (`adelay` takes it as a
/// command, see [`Command::EchoBeat`]): an echo out repeats on the next
/// track's beat.
/// The chain ends with the track (`duration=first`): an echo's tail
/// held its end back by up to 1.5 s.
fn chain(echo: f64) -> String {
    format!(
        "scaletempo2={},@kqbass:lavfi=[acrossover=split=250 2500:order=4th[lo][mid][hi];[lo]volume@kqlow=1[low];[mid]volume@kqmid=1[mids];[hi]volume@kqhigh=1[highs];[low][mids][highs]amix=inputs=3:normalize=0,highpass@kqhp=f=20:mix=0,asplit[dry][send];{};[dry]volume@kqdry=1[kept];[kept][echo]amix=inputs=2:normalize=0:duration=first]",
        stretch(),
        echo_branch(echo)
    )
}

/// How many times an echo repeats (one a beat).
const ECHO_TAPS: u32 = 8;
/// How much quieter each repeat is than the one before: the eighth is
/// about 20 dB down.
const ECHO_DECAY: f64 = 0.74;
/// Below this (Hz), the echo is taken out.
const ECHO_LOW_CUT: f64 = 300.0;

/// The echo's milliseconds a beat, within what makes sense.
fn echo_ms(beat: f64) -> f64 {
    (beat.clamp(0.2, 1.5) * 1000.0).round()
}

/// The echo part of [`chain`]: from `[send]` to `[echo]`.
fn echo_branch(beat: f64) -> String {
    let ms = echo_ms(beat);
    let splits: String = (1..=ECHO_TAPS).map(|tap| format!("[e{tap}]")).collect();
    let taps: String = (1..=ECHO_TAPS)
        .map(|tap| format!("[e{tap}]adelay@kqtap{tap}=delays={}:all=1,volume={:.4}[t{tap}];", ms * f64::from(tap), ECHO_DECAY.powi(tap as i32)))
        .collect();
    let outs: String = (1..=ECHO_TAPS).map(|tap| format!("[t{tap}]")).collect();
    format!("[send]volume@kqsend=0,highpass@kqecho=f={ECHO_LOW_CUT},asplit={ECHO_TAPS}{splits};{taps}{outs}amix=inputs={ECHO_TAPS}:normalize=0[echo]")
}

/// scaletempo2's settings (`KQ_STRETCH` overrides them, to measure others).
fn stretch() -> &'static str {
    static STRETCH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    STRETCH.get_or_init(|| std::env::var("KQ_STRETCH").unwrap_or_else(|_| STRETCH_SETTINGS.to_owned()))
}

/// scaletempo2's window and search interval (ms): its defaults. A search
/// interval under 30 ms stretches nothing (mpv then changes the speed by
/// resampling, pitch and all: a 440 Hz tone 4 % faster sounds at 457.7 Hz,
/// as a 10 ms window searching 15 did here for a while, and why its beats
/// looked so tight). A shorter window keeps the pitch but scatters the
/// beats: 5 ms put a mix's beats -7 to +12 ms apart, 20 ms holds them a
/// steady 5 ms off, which [`STRETCH_LAG`] takes out (`dev/phase.sh`, 120
/// against 124 BPM).
const STRETCH_SETTINGS: &str = "window-size=20:search-interval=30";

/// The echo's beat until a track's own is known.
const ECHO_BEAT: f64 = 0.5;

/// The filter chain with a loop of `seconds` in front: the audio from where
/// it was last sought to is played twice (aloop counts from the graph's first
/// sample, and mpv starts the graph again on a seek), at a fixed rate so that
/// the loop is whole samples.
fn loop_filter(seconds: f64, echo: f64) -> String {
    format!("lavfi=[aresample={LOOP_RATE},aloop=loop=1:size={}:start=0],{}", (seconds * f64::from(LOOP_RATE)).round() as u64, chain(echo))
}
const LOOP_RATE: u32 = 48_000;

/// The bass at or below this is gone (the isolator's low band muted).
const BASS_KILL: f64 = -48.0;

/// With that window, `audio-pts` runs this far ahead of what is heard while
/// the speed is not 1 (behind, as it is: the stretched deck is heard early).
/// Measured through the null-sink harness (`dev/phase.sh`, 120 against 124
/// BPM): with the 4 ms that the resampling chain had needed, the stretched
/// deck's beats came 5.3 ms before the other's, steadily. (An earlier 43 ms
/// came from reading a held deck as if it were stretched.)
const STRETCH_LAG: f64 = -0.0013;

impl MpvDeck {
    pub fn new() -> Result<Self, String> {
        // The tests of anything built on a deck must stay silent too.
        let silent = cfg!(test) || std::env::var_os("KQ_NO_AUDIO").is_some();
        let mpv = Mpv::create()?;
        for (name, value) in [
            ("vid", "no"),
            ("vo", "null"),
            ("sid", "no"),
            ("audio-display", "no"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("keep-open", "yes"),
            ("pause", "yes"),
            ("cache", "yes"),
            ("cache-secs", "45"),
            ("demuxer-max-bytes", "48MiB"),
            ("hls-bitrate", "max"),
            ("demuxer-lavf-o", LAVF_OPTIONS),
            ("hr-seek", "yes"),
            // Always in the chain: mpv would otherwise add it for a speed
            // other than 1 and take it out again, and that is a click
            // (measured on a pure tone). In place, no rate change is audible.
            // (The bass control follows it: see `chain`.)
            ("af", &chain(ECHO_BEAT)),
            ("audio-client-name", "kinora"),
        ] {
            mpv.option(name, value)?;
        }
        if silent {
            mpv.option("ao", "null")?;
        } else if let Ok(device) = std::env::var("KQ_AUDIO_DEVICE") {
            // (Measuring: the decks into a sink of their own, never heard.)
            mpv.option("audio-device", &device)?;
        }
        // On iOS mpv's audio unit asks for a session mixed with other apps' sound unless it is
        // exclusive, and a mixed session is never the "now playing" app: no lock screen, no
        // Control Center, no headphone buttons.
        #[cfg(target_os = "ios")]
        mpv.option("audio-exclusive", "yes")?;
        mpv.initialize()?;

        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                generation: 0,
                state: DeckState::Idle,
                want_play: false,
                events: Vec::new(),
                clock: Clock::new(),
                duration: None,
                seek_asked: 0,
                owe_loaded: false,
            }),
            wake: Mutex::new(WakeHandle(mpv.raw())),
            epoch: Instant::now(),
        });
        let (commands, inbox) = mpsc::channel();
        let shared = inner.clone();
        std::thread::Builder::new()
            .name("kq-mpv-deck".into())
            .spawn(move || Worker::new(mpv, inbox, shared).run())
            .map_err(|e| format!("mpv: no thread for the deck: {e}"))?;
        Ok(Self {
            inner,
            commands,
            gain: f64::NAN,
            rate: 1.0,
            bass: 0.0,
            looped: None,
            loop_from: None,
            loop_played: false,
            filter: None,
            echo_beat: ECHO_BEAT,
            chain_beat: ECHO_BEAT,
            echo: (0.0, 1.0),
            eq: (0.0, 0.0),
        })
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
        self.inner.wake();
    }
}

impl Drop for MpvDeck {
    fn drop(&mut self) {
        // The closed channel tells the thread to destroy the player; waking it
        // is safe whenever that happens (see `WakeHandle`).
        let (dead, _) = mpsc::channel();
        self.commands = dead;
        self.inner.wake();
    }
}

impl Deck for MpvDeck {
    fn load(&mut self, uri: &str, start: f64) {
        let start = if start.is_finite() { start.max(0.0) } else { 0.0 };
        if self.loop_from.is_some() || self.looped.is_some() {
            self.send(Command::Chain(None, self.chain_beat));
        }
        (self.looped, self.loop_from, self.loop_played) = (None, None, false);
        if self.echo != (0.0, 1.0) {
            self.echo = (0.0, 1.0);
            self.send(Command::Echo(0.0, 1.0));
        }
        if self.eq != (0.0, 0.0) {
            self.eq = (0.0, 0.0);
            self.send(Command::Eq(0.0, 0.0));
        }
        // (A new file plays through the chain as it is: unfiltered.)
        if self.filter.take().is_some() {
            self.send(Command::Filter(None, true));
        }
        if self.bass != 0.0 {
            self.bass = 0.0;
            self.send(Command::Bass(0.0));
        }
        let now = self.inner.now();
        let uri = CString::new(uri);
        let generation = {
            let mut state = self.inner.lock();
            state.generation += 1;
            state.events.clear();
            state.want_play = false;
            state.duration = None;
            state.seek_asked = 0;
            state.owe_loaded = false;
            state.clock.reset(now, start);
            state.state = if uri.is_ok() {
                DeckState::Loading
            } else {
                state.events.push(DeckEvent::Failed("invalid uri".into()));
                DeckState::Failed
            };
            state.generation
        };
        match uri {
            Ok(uri) => self.send(Command::Load {
                generation,
                uri,
                start,
            }),
            Err(_) => self.send(Command::Stop),
        }
    }

    fn play(&mut self) {
        self.loop_played = true;
        {
            let mut state = self.inner.lock();
            match state.state {
                DeckState::Paused => state.state = DeckState::Playing,
                DeckState::Loading => {}
                DeckState::Playing | DeckState::Idle | DeckState::Ended | DeckState::Failed => {
                    return;
                }
            }
            state.want_play = true;
        }
        self.send(Command::Play);
    }

    fn pause(&mut self) {
        let now = self.inner.now();
        {
            let mut state = self.inner.lock();
            match state.state {
                DeckState::Playing => {
                    state.state = DeckState::Paused;
                    state.clock.stop(now);
                }
                DeckState::Loading => {}
                DeckState::Paused | DeckState::Idle | DeckState::Ended | DeckState::Failed => {
                    return;
                }
            }
            state.want_play = false;
        }
        self.send(Command::Pause);
    }

    fn stop(&mut self) {
        let now = self.inner.now();
        {
            let mut state = self.inner.lock();
            state.generation += 1;
            state.events.clear();
            state.want_play = false;
            state.duration = None;
            state.seek_asked = 0;
            state.owe_loaded = false;
            state.state = DeckState::Idle;
            state.clock.reset(now, 0.0);
        }
        self.send(Command::Stop);
    }

    fn seek(&mut self, seconds: f64) {
        if !seconds.is_finite() {
            return;
        }
        let seconds = seconds.max(0.0);
        // A loop is for the first time through: a later seek drops it.
        if self.loop_played && self.looped.is_some() {
            self.looped = None;
        }
        if self.looped.is_some() || self.loop_from.is_some() || self.echo_beat != self.chain_beat {
            self.loop_from = self.looped.map(|_| seconds);
            self.chain_beat = self.echo_beat;
            self.send(Command::Chain(self.looped, self.chain_beat));
            // (A new chain starts with its bass in, unfiltered, no echo.)
            if self.bass != 0.0 {
                self.send(Command::Bass(self.bass));
            }
            if self.filter.is_some() {
                self.send(Command::Filter(self.filter, true));
            }
            if self.echo != (0.0, 1.0) {
                self.send(Command::Echo(self.echo.0, self.echo.1));
            }
            if self.eq != (0.0, 0.0) {
                self.send(Command::Eq(self.eq.0, self.eq.1));
            }
        }
        let now = self.inner.now();
        let id = {
            let mut state = self.inner.lock();
            match state.state {
                DeckState::Idle | DeckState::Failed => return,
                DeckState::Playing => state.want_play = true,
                DeckState::Paused | DeckState::Ended => state.want_play = false,
                DeckState::Loading => {}
            }
            state.state = DeckState::Loading;
            state.clock.reset(now, seconds);
            // An event must be true of the state when it is read: what is
            // unread is about the place being left.
            let unread = state.events.len();
            state.events.retain(|e| *e != DeckEvent::Loaded);
            state.owe_loaded |= state.events.len() != unread;
            state.events.retain(|e| *e != DeckEvent::Ended);
            state.seek_asked += 1;
            state.seek_asked
        };
        self.send(Command::Seek { target: seconds, id });
    }

    fn set_gain(&mut self, gain: f64) {
        if gain.is_nan() {
            return;
        }
        let gain = gain.clamp(0.0, 1.0);
        if gain != self.gain {
            self.gain = gain;
            self.send(Command::Gain(gain));
        }
    }

    fn set_rate(&mut self, rate: f64) {
        if !rate.is_finite() {
            return;
        }
        let rate = rate.clamp(0.5, 2.0);
        if rate != self.rate {
            self.rate = rate;
            self.send(Command::Rate(rate));
        }
    }

    fn set_echo_beat(&mut self, seconds: f64) {
        if seconds.is_finite() && seconds > 0.0 && (seconds - self.echo_beat).abs() > 1e-4 {
            self.echo_beat = seconds;
            // (At once, in the chain there is; a new chain is built with it.
            // Without a file the command fails harmlessly.)
            self.chain_beat = seconds;
            self.send(Command::EchoBeat(seconds));
        }
    }

    fn set_eq(&mut self, mid_db: f64, high_db: f64) {
        // (Half-dB steps, at most 60 dB down.)
        let step = |db: f64| if db.is_finite() { (db.clamp(-60.0, 0.0) * 2.0).round() / 2.0 } else { 0.0 };
        let eq = (step(mid_db), step(high_db));
        if eq != self.eq {
            self.eq = eq;
            self.send(Command::Eq(eq.0, eq.1));
        }
    }

    fn set_echo(&mut self, send: f64, dry: f64) {
        let levels = (send.clamp(0.0, 1.0), dry.clamp(0.0, 1.0));
        if levels != self.echo {
            self.echo = levels;
            self.send(Command::Echo(levels.0, levels.1));
        }
    }

    fn set_filter(&mut self, hz: Option<f64>) {
        let hz = hz.filter(|hz| hz.is_finite() && *hz > 0.0);
        // (Steps of 2 % are enough for a sweep.)
        let moved = match (self.filter, hz) {
            (Some(was), Some(now)) => (now / was - 1.0).abs() >= 0.02,
            (None, None) => false,
            _ => true,
        };
        if moved {
            let toggled = self.filter.is_some() != hz.is_some();
            self.filter = hz;
            self.send(Command::Filter(hz, toggled));
        }
    }

    fn set_loop(&mut self, seconds: Option<f64>) {
        self.looped = seconds.filter(|seconds| seconds.is_finite() && *seconds > 0.0);
        self.loop_played = false;
    }

    fn set_bass(&mut self, db: f64) {
        if !db.is_finite() {
            return;
        }
        let db = db.clamp(BASS_KILL, 0.0);
        if db != self.bass {
            self.bass = db;
            self.send(Command::Bass(db));
        }
    }

    fn state(&self) -> DeckState {
        self.inner.lock().state
    }

    fn position(&self) -> f64 {
        let now = self.inner.now();
        let mut state = self.inner.lock();
        let mut position = state.clock.read(now);
        if let (Some(from), Some(length)) = (self.loop_from, self.looped)
            && position >= from + length
        {
            position -= length;
        }
        // (Only what is playing is misreported: a held track is where it was
        // put, and a mix reckons its start from that.)
        if self.rate != 1.0 && state.state == DeckState::Playing {
            position = (position - STRETCH_LAG).max(0.0);
        }
        state.duration.map_or(position, |d| position.min(d))
    }

    fn duration(&self) -> Option<f64> {
        self.inner.lock().duration
    }

    fn poll_events(&mut self) -> Vec<DeckEvent> {
        std::mem::take(&mut self.inner.lock().events)
    }
}

/// What the thread knows about the track it was last asked to load.
struct Track {
    generation: u64,
    /// mpv's id for it.
    entry: i64,
    /// Its `START_FILE` came by: what follows is about this track.
    started: bool,
    /// It reached its first position.
    ready: bool,
    announced: bool,
    seeking: bool,
    /// Where to go once the seek under way is done: the newest wins.
    next_seek: Option<f64>,
    /// The newest seek this thread has taken in.
    seek_id: u64,
    ended: bool,
    /// When decoding reached the end; the audio is heard a buffer later.
    drained_from: Option<f64>,
    /// The last `audio-pts` read: audio moves when it changes.
    last_pts: Option<f64>,
    last_error: String,
}

impl Track {
    fn new(generation: u64, entry: i64) -> Self {
        Self {
            generation,
            entry,
            started: false,
            ready: false,
            announced: false,
            seeking: false,
            next_seek: None,
            seek_id: 0,
            ended: false,
            drained_from: None,
            last_pts: None,
            last_error: String::new(),
        }
    }
}

/// If keep-open never pauses after the end, the end counts after this long.
const END_FALLBACK: f64 = 5.0;

struct Worker {
    mpv: Mpv,
    inbox: Receiver<Command>,
    inner: Arc<Inner>,
    track: Option<Track>,
    /// Whether mpv was last told to play: the shared state can be ahead of it.
    playing: bool,
    last_duration_read: f64,
}

impl Worker {
    fn new(mpv: Mpv, inbox: Receiver<Command>, inner: Arc<Inner>) -> Self {
        Self {
            mpv,
            inbox,
            inner,
            track: None,
            playing: false,
            last_duration_read: 0.0,
        }
    }

    fn run(mut self) {
        'alive: loop {
            loop {
                match self.inbox.try_recv() {
                    Ok(command) => self.command(command),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => break 'alive,
                }
            }
            let mut timeout = self.tick_length();
            loop {
                let event = self.mpv.wait(timeout);
                timeout = 0.0;
                match event.id {
                    ffi::EVENT_NONE => break,
                    ffi::EVENT_SHUTDOWN => break 'alive,
                    _ => {}
                }
                let parsed = Parsed::of(event);
                self.event(parsed);
            }
            self.tick();
        }
        // Nobody may wake a player that is being destroyed.
        self.inner
            .wake
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .0 = std::ptr::null_mut();
    }

    fn tick_length(&self) -> f64 {
        match self.inner.lock().state {
            DeckState::Playing => PLAYING_TICK,
            _ => QUIET_TICK,
        }
    }

    fn current(&self) -> Option<u64> {
        self.track.as_ref().map(|t| t.generation)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Load {
                generation,
                uri,
                start,
            } => self.load(generation, &uri, start),
            Command::Play => {
                self.playing = true;
                self.mpv.set_flag(c"pause", false);
            }
            Command::Pause => {
                self.playing = false;
                self.mpv.set_flag(c"pause", true);
            }
            Command::Stop => {
                self.track = None;
                self.playing = false;
                self.mpv.set_flag(c"pause", true);
                self.mpv.command(&[c"stop"]);
            }
            Command::Seek { target, id } => {
                let Some(track) = self.track.as_mut() else {
                    return;
                };
                track.last_pts = None;
                track.seek_id = id;
                if track.ready && !track.seeking {
                    self.start_seek(target);
                } else {
                    track.next_seek = Some(target);
                }
            }
            Command::Gain(gain) => self.mpv.set_double(c"volume", volume_for(gain)),
            Command::Rate(rate) => self.set_rate(rate),
            Command::Filter(hz, toggled) => {
                if let Some(hz) = hz
                    && let Ok(hz) = CString::new(format!("{hz:.1}"))
                {
                    self.mpv.command(&[c"af-command", c"kqbass", c"f", &hz, c"highpass@kqhp"]);
                }
                if toggled {
                    let mix = if hz.is_some() { c"1" } else { c"0" };
                    self.mpv.command(&[c"af-command", c"kqbass", c"mix", mix, c"highpass@kqhp"]);
                }
            }
            Command::Eq(mid, high) => {
                for (db, target) in [(mid, c"volume@kqmid"), (high, c"volume@kqhigh")] {
                    if let Ok(db) = CString::new(format!("{db:.1}dB")) {
                        self.mpv.command(&[c"af-command", c"kqbass", c"volume", &db, target]);
                    }
                }
            }
            Command::Echo(send, dry) => {
                for (level, target) in [(send, c"volume@kqsend"), (dry, c"volume@kqdry")] {
                    if let Ok(level) = CString::new(format!("{level:.3}")) {
                        self.mpv.command(&[c"af-command", c"kqbass", c"volume", &level, target]);
                    }
                }
            }
            Command::EchoBeat(beat) => {
                let ms = echo_ms(beat);
                for tap in 1..=ECHO_TAPS {
                    // (One delay a channel: a command does not apply `all`.)
                    let delay = vec![format!("{}", ms * f64::from(tap)); 8].join("|");
                    if let (Ok(delay), Ok(target)) = (CString::new(delay), CString::new(format!("adelay@kqtap{tap}"))) {
                        self.mpv.command(&[c"af-command", c"kqbass", c"delays", &delay, &target]);
                    }
                }
            }
            Command::Chain(seconds, echo) => {
                let chain = seconds.map_or_else(|| chain(echo), |seconds| loop_filter(seconds, echo));
                if let Ok(chain) = CString::new(chain) {
                    self.mpv.command(&[c"set", c"af", &chain]);
                }
            }
            Command::Bass(db) => {
                let gain = if db <= BASS_KILL { "0".to_owned() } else { format!("{db:.1}dB") };
                if let Ok(gain) = CString::new(gain) {
                    // (Fails harmlessly while no file plays: a new file starts flat.)
                    self.mpv.command(&[c"af-command", c"kqbass", c"volume", &gain, c"volume@kqlow"]);
                }
            }
        }
    }

    fn load(&mut self, generation: u64, uri: &CStr, start: f64) {
        self.track = None;
        self.playing = false;
        self.mpv.set_flag(c"pause", true);
        // Per-file options: where to start, and who a stream link was
        // resolved as (its server may only answer that user agent).
        let mut options = Vec::new();
        if start > 0.0 {
            options.push(format!("start={start:.6}"));
        }
        if let Some(agent) = uri.to_str().ok().and_then(crate::sources::user_agent_for) {
            options.push(crate::sources::mpv_option("user-agent", &agent));
        }
        let options = CString::new(options.join(",")).unwrap_or_default();
        match self
            .mpv
            .load_entry(&[c"loadfile", uri, c"replace", c"-1", &options])
        {
            Ok(entry) => self.track = Some(Track::new(generation, entry)),
            Err(status) => {
                self.track = Some(Track::new(generation, -1));
                self.fail(error_text(status));
            }
        }
    }

    fn start_seek(&mut self, target: f64) {
        let Some(track) = self.track.as_mut() else {
            return;
        };
        track.seeking = true;
        track.ended = false;
        track.drained_from = None;
        let Ok(place) = CString::new(format!("{target:.6}")) else {
            return;
        };
        if self.mpv.command(&[c"seek", &place, c"absolute+exact"]) < 0 {
            // No seek happened: nothing else will say so.
            self.restarted();
        }
    }

    /// Sets the speed, and measures the audio buffer by how far `audio-pts`
    /// jumps because of it (see [`Clock`]).
    fn set_rate(&mut self, rate: f64) {
        let (old, running) = {
            let state = self.inner.lock();
            (state.clock.rate, state.clock.running)
        };
        let measure = running && (rate - old).abs() >= MEASURABLE_STEP;
        let before = if measure { self.read_pts() } else { None };
        self.mpv.set_double(c"speed", rate);
        let after = if before.is_some() {
            self.read_pts()
        } else {
            None
        };
        let now = self.inner.now();
        let mut state = self.inner.lock();
        if let (Some((t0, p0)), Some((t1, p1))) = (before, after) {
            state
                .clock
                .learn_delay((p0 + old * (t1 - t0) - p1) / (rate - old));
        }
        state.clock.set_rate(now, rate);
    }

    /// `audio-pts` and when it was true, unless the reading took too long to say.
    fn read_pts(&self) -> Option<(f64, f64)> {
        let before = self.inner.now();
        let pts = self.mpv.double(c"audio-pts")?;
        let after = self.inner.now();
        (after - before <= SLOW_READ).then_some((0.5 * (before + after), pts))
    }

    fn event(&mut self, event: Parsed) {
        match event {
            Parsed::Other => {}
            Parsed::Log(text) => {
                if let Some(track) = self.track.as_mut() {
                    track.last_error = text;
                }
            }
            Parsed::Start(id) => {
                if let Some(track) = self.track.as_mut().filter(|t| t.entry == id) {
                    track.started = true;
                    track.last_error.clear();
                }
            }
            Parsed::Restart => self.restarted(),
            Parsed::End {
                entry,
                reason,
                error,
                inserted,
            } => self.ended(entry, reason, error, inserted),
        }
    }

    /// A load or a seek arrived where it was going.
    fn restarted(&mut self) {
        let Some(track) = self.track.as_mut().filter(|t| t.started) else {
            return;
        };
        track.seeking = false;
        if let Some(target) = track.next_seek.take() {
            self.start_seek(target);
            return;
        }
        track.ready = true;
        let duration = self.mpv.double(c"duration");
        let mut state = self.inner.lock();
        if state.generation != track.generation {
            return;
        }
        state.duration = duration.or(state.duration);
        if state.seek_asked != track.seek_id {
            // Another seek is on its way here: this is not where the deck ends up.
            return;
        }
        let first = !std::mem::replace(&mut track.announced, true);
        if first || std::mem::take(&mut state.owe_loaded) {
            state.events.push(DeckEvent::Loaded);
        }
        if state.state == DeckState::Loading {
            state.state = if state.want_play {
                DeckState::Playing
            } else {
                DeckState::Paused
            };
        }
    }

    fn ended(&mut self, entry: i64, reason: c_int, error: c_int, inserted: i64) {
        let Some(track) = self.track.as_mut().filter(|t| t.entry == entry) else {
            return;
        };
        match reason {
            ffi::END_REDIRECT => {
                track.entry = inserted;
                track.started = false;
            }
            ffi::END_ERROR => {
                let detail = std::mem::take(&mut track.last_error);
                let text = error_text(error);
                self.fail(if detail.is_empty() {
                    text
                } else {
                    format!("{text}: {detail}")
                });
            }
            ffi::END_EOF if !track.ready => self.fail("nothing to play".into()),
            ffi::END_EOF => self.finish(),
            _ => {}
        }
    }

    fn fail(&mut self, message: String) {
        let Some(track) = self.track.take() else {
            return;
        };
        let mut state = self.inner.lock();
        if state.generation == track.generation {
            state.state = DeckState::Failed;
            state.want_play = false;
            state.events.push(DeckEvent::Failed(message));
        }
    }

    /// The end of the track was heard.
    fn finish(&mut self) {
        let Some(track) = self.track.as_mut().filter(|t| !t.ended) else {
            return;
        };
        let now = self.inner.now();
        {
            let mut state = self.inner.lock();
            // Loading: a seek not taken in yet leaves this end behind.
            if state.generation != track.generation
                || !matches!(state.state, DeckState::Playing | DeckState::Paused)
            {
                return;
            }
            track.ended = true;
            state.state = DeckState::Ended;
            state.want_play = false;
            state.clock.stop(now);
            state.events.push(DeckEvent::Ended);
        }
        self.playing = false;
        // keep-open holds the file; nothing should start again by itself.
        self.mpv.set_flag(c"pause", true);
    }

    fn tick(&mut self) {
        let Some(track) = self.track.as_ref() else {
            return;
        };
        if !track.ready || track.seeking || track.next_seek.is_some() || track.ended {
            return;
        }
        let generation = track.generation;
        let last_pts = track.last_pts;
        let drained_from = track.drained_from;
        let now = self.inner.now();
        // keep-open sends no END_FILE. `eof-reached` is when decoding is done,
        // a buffer before it is heard; keep-open pauses once it has been.
        let at_end = self.mpv.flag(c"eof-reached") == Some(true);
        if at_end && self.playing {
            let since = drained_from.unwrap_or(now);
            if self.mpv.flag(c"pause") == Some(true) || now - since > END_FALLBACK {
                self.finish();
                return;
            }
        }
        let idle = self.mpv.flag(c"core-idle").unwrap_or(true);
        let reading = self.read_pts();
        let duration = if now - self.last_duration_read > 0.5 {
            self.last_duration_read = now;
            self.mpv.double(c"duration")
        } else {
            None
        };
        if let Some(track) = self.track.as_mut() {
            track.drained_from = (at_end && self.playing).then_some(drained_from.unwrap_or(now));
            if let Some((_, pts)) = reading {
                track.last_pts = Some(pts);
            }
        }
        let mut state = self.inner.lock();
        if state.generation != generation {
            return;
        }
        if duration.is_some() {
            state.duration = duration;
        }
        // While the last of the audio plays out mpv has no `audio-pts`: the
        // clock carries on by itself.
        let Some((at, pts)) = reading else {
            return;
        };
        match state.state {
            DeckState::Playing if !idle => {
                if state.clock.running {
                    state.clock.observe(at, pts);
                } else if last_pts.is_some_and(|last| last != pts) {
                    state.clock.start(at, pts);
                }
            }
            DeckState::Playing | DeckState::Paused => state.clock.hold(at, pts),
            _ => {}
        }
    }
}

/// An event, copied out of mpv's memory.
enum Parsed {
    Other,
    Log(String),
    Start(i64),
    Restart,
    End {
        entry: i64,
        reason: c_int,
        error: c_int,
        inserted: i64,
    },
}

impl Parsed {
    fn of(event: &ffi::Event) -> Self {
        match event.id {
            ffi::EVENT_LOG_MESSAGE => log_text(event).map_or(Self::Other, Self::Log),
            ffi::EVENT_START_FILE => {
                // SAFETY: this event's data is this struct.
                Self::Start(unsafe { (*event.data.cast::<ffi::StartFile>()).playlist_entry_id })
            }
            ffi::EVENT_PLAYBACK_RESTART => Self::Restart,
            ffi::EVENT_END_FILE => {
                // SAFETY: this event's data is this struct.
                let end = unsafe { &*event.data.cast::<ffi::EndFile>() };
                Self::End {
                    entry: end.playlist_entry_id,
                    reason: end.reason,
                    error: end.error,
                    inserted: end.playlist_insert_id,
                }
            }
            _ => Self::Other,
        }
    }
}

/// `playlist_entry_id` out of what `loadfile` returns.
fn entry_id(node: &ffi::Node) -> Option<i64> {
    // SAFETY: a map node's list holds `num` keys and values, and the union
    // member read is the one `format` says.
    unsafe {
        if node.format != ffi::FORMAT_NODE_MAP || node.value.list.is_null() {
            return None;
        }
        let list = &*node.value.list;
        for index in 0..usize::try_from(list.num).unwrap_or(0) {
            if CStr::from_ptr(*list.keys.add(index)) == c"playlist_entry_id" {
                let value = &*list.values.add(index);
                return (value.format == ffi::FORMAT_INT64).then_some(value.value.int64);
            }
        }
    }
    None
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Weak;
    use std::time::Duration;

    /// The path of a synthetic track in the folder `KQ_TEST_FIXTURES` names, or
    /// `None` (the test then skips) when it is not there.
    pub(in crate::engine) fn fixture(name: &str) -> Option<String> {
        let Some(dir) = std::env::var_os("KQ_TEST_FIXTURES") else {
            eprintln!("SKIPPED: KQ_TEST_FIXTURES is not set");
            return None;
        };
        let path = Path::new(&dir).join(name);
        if path.is_file() {
            Some(path.to_string_lossy().into_owned())
        } else {
            eprintln!("SKIPPED: no fixture {}", path.display());
            None
        }
    }

    /// Tests that measure real time don't run beside each other.
    static TIMED: Mutex<()> = Mutex::new(());

    fn timed() -> MutexGuard<'static, ()> {
        TIMED.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_for(
        deck: &mut MpvDeck,
        seconds: f64,
        mut done: impl FnMut(&MpvDeck, &[DeckEvent]) -> bool,
    ) -> Vec<DeckEvent> {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        let mut events = Vec::new();
        loop {
            events.extend(deck.poll_events());
            if done(deck, &events) {
                return events;
            }
            assert!(
                Instant::now() < deadline,
                "timed out: {:?}, events {events:?}",
                deck.state()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_link_is_opened_with_the_user_agent_it_was_resolved_with() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let server = crate::audio_cache::test_server::serve(std::fs::read(a).unwrap());
        let agent = "Kinora/1 (X11; test, with commas)";
        crate::sources::register(&server.url, "agentagent1", Some(agent));
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &server.url, 0.0);
        let agents = server.stats.agents.lock().unwrap().clone();
        assert!(!agents.is_empty() && agents.iter().all(|seen| seen == agent), "{agents:?}");
        // A seek in it is a range request of the same link: also as that agent.
        loaded(&mut deck, &server.url, 20.0);
        assert!(server.stats.agents.lock().unwrap().iter().all(|seen| seen == agent));
    }

    fn loaded(deck: &mut MpvDeck, uri: &str, start: f64) {
        deck.load(uri, start);
        let events = wait_for(deck, 10.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Loaded]);
        assert_eq!(deck.state(), DeckState::Paused);
    }

    fn sleep(seconds: f64) {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }

    /// Intercept, slope and residual (RMS) of a straight line through the points.
    fn fit(points: &[(f64, f64)]) -> (f64, f64, f64) {
        let n = points.len() as f64;
        let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
        let my = points.iter().map(|p| p.1).sum::<f64>() / n;
        let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
        let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
        let slope = sxy / sxx;
        let rms = (points
            .iter()
            .map(|p| (p.1 - my - slope * (p.0 - mx)).powi(2))
            .sum::<f64>()
            / n)
            .sqrt();
        (my - slope * mx, slope, rms)
    }

    fn line(points: &[(f64, f64)]) -> (f64, f64) {
        let (_, slope, rms) = fit(points);
        (slope, rms)
    }

    /// Reads events the way the engine does: each must be true of the state.
    fn read_checked(deck: &mut MpvDeck) -> Vec<DeckEvent> {
        let events = deck.poll_events();
        let state = deck.state();
        for event in &events {
            match event {
                DeckEvent::Loaded => assert!(
                    matches!(state, DeckState::Paused | DeckState::Playing),
                    "Loaded read in {state:?}"
                ),
                DeckEvent::Ended => assert_eq!(state, DeckState::Ended),
                DeckEvent::Failed(_) => assert_eq!(state, DeckState::Failed),
            }
        }
        events
    }

    /// Waits for a state and leaves the events unread.
    fn until_state(deck: &MpvDeck, seconds: f64, wanted: DeckState) {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        while deck.state() != wanted {
            assert!(Instant::now() < deadline, "{:?}, not {wanted:?}", deck.state());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn checked_until(deck: &mut MpvDeck, seconds: f64, wanted: &DeckEvent) -> Vec<DeckEvent> {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        let mut seen = Vec::new();
        while !seen.contains(wanted) {
            seen.extend(read_checked(deck));
            assert!(Instant::now() < deadline, "no {wanted:?}: {seen:?}, {:?}", deck.state());
            std::thread::sleep(Duration::from_millis(1));
        }
        seen
    }

    /// Reads the position for `seconds`, as an engine's tick would but faster.
    fn record(deck: &MpvDeck, seconds: f64) -> Vec<(f64, f64)> {
        let start = Instant::now();
        let mut points = Vec::new();
        while start.elapsed().as_secs_f64() < seconds {
            let position = deck.position();
            points.push((start.elapsed().as_secs_f64(), position));
            std::thread::sleep(Duration::from_millis(1));
        }
        points
    }

    #[test]
    fn the_clock_ignores_the_jump_of_a_rate_change() {
        // What mpv reports for a device with a 0.3 s buffer: audio written at
        // the rate of then, read back at the rate of now.
        let delay = 0.3;
        let rate_at = |t: f64| if t < 2.0 { 1.0 } else { 1.04 };
        // The true heard position: each rate is heard one buffer late.
        let heard = |t: f64| {
            if t < 2.0 + delay {
                t
            } else {
                2.0 + delay + (t - 2.0 - delay) * 1.04
            }
        };
        let written = |t: f64| {
            let later = t + delay;
            if later < 2.0 + delay {
                later
            } else {
                heard(later)
            }
        };
        let reported = |t: f64| written(t) - rate_at(t) * delay;
        let mut clock = Clock::new();
        clock.delay = delay;
        clock.delay_measured = true;
        clock.start(0.0, reported(0.0));
        let (mut worst_raw, mut worst, mut t) = (0.0f64, 0.0f64, 0.0);
        let mut changed = false;
        while t < 4.0 {
            t += 0.008;
            if !changed && t >= 2.0 {
                clock.set_rate(t, 1.04);
                changed = true;
            }
            clock.observe(t, reported(t));
            worst_raw = worst_raw.max((reported(t) - heard(t)).abs());
            worst = worst.max((clock.read(t) - heard(t)).abs());
        }
        assert!(worst_raw > 0.010, "mpv's jump is modelled: {worst_raw}");
        assert!(worst < 0.0005, "off by {:.3} ms", worst * 1e3);
    }

    #[test]
    fn every_event_is_true_of_the_state_when_read() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();

        deck.load(&a, 10.0);
        assert_eq!(checked_until(&mut deck, 10.0, &DeckEvent::Loaded), [DeckEvent::Loaded]);

        // An unread Loaded, then a seek: it comes again, once landed.
        deck.load(&a, 10.0);
        until_state(&deck, 10.0, DeckState::Paused);
        deck.seek(30.0);
        assert_eq!(checked_until(&mut deck, 5.0, &DeckEvent::Loaded), [DeckEvent::Loaded]);
        assert_eq!(deck.state(), DeckState::Paused);
        assert!((deck.position() - 30.0).abs() < 0.02, "{}", deck.position());

        // An unread Ended, then a seek: it is gone.
        deck.seek(99.6);
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Paused);
        deck.play();
        until_state(&deck, 6.0, DeckState::Ended);
        deck.seek(50.0);
        assert!(read_checked(&mut deck).is_empty());
        let deadline = Instant::now() + Duration::from_secs(5);
        while deck.state() != DeckState::Paused {
            assert!(read_checked(&mut deck).is_empty());
            assert!(Instant::now() < deadline, "{:?}", deck.state());
            sleep(0.001);
        }
        assert!(read_checked(&mut deck).is_empty());

        // Ended and Failed, read normally.
        deck.seek(99.6);
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Paused);
        deck.play();
        checked_until(&mut deck, 6.0, &DeckEvent::Ended);
        deck.load("/nonexistent/kinora-test.opus", 0.0);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let events = read_checked(&mut deck);
            if matches!(&events[..], [DeckEvent::Failed(_)]) {
                break;
            }
            assert!(events.is_empty(), "{events:?}");
            assert!(Instant::now() < deadline);
            sleep(0.001);
        }

        // Seeks at every moment of a load.
        for round in 0..30u32 {
            deck.load(&a, 5.0);
            sleep(f64::from(round) * 0.0007);
            deck.seek(20.0 + f64::from(round));
            if round % 3 == 0 {
                deck.seek(40.0 + f64::from(round));
            }
            checked_until(&mut deck, 8.0, &DeckEvent::Loaded);
            assert_eq!(deck.state(), DeckState::Paused, "round {round}");
        }
    }

    #[test]
    fn a_seek_while_paused_lands_paused_at_its_target() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 5.0);
        let mut slowest = 0.0f64;
        for target in [37.25, 12.5, 80.0, 0.0, 64.125] {
            let started = Instant::now();
            deck.seek(target);
            wait_for(&mut deck, 2.5, |d, _| d.state() == DeckState::Paused);
            slowest = slowest.max(started.elapsed().as_secs_f64());
            assert!((deck.position() - target).abs() < 0.002, "{}", deck.position());
            sleep(0.15);
            assert_eq!(deck.state(), DeckState::Paused);
            assert!((deck.position() - target).abs() < 0.002, "{}", deck.position());
        }
        eprintln!("paused seek lands within {:.0} ms", slowest * 1e3);

        // It really is there: playing goes on from the target.
        deck.seek(44.0);
        wait_for(&mut deck, 2.5, |d, _| d.state() == DeckState::Paused);
        deck.play();
        sleep(0.5);
        let position = deck.position();
        assert!((44.3..44.7).contains(&position), "{position}");
        assert!(deck.poll_events().is_empty());
    }

    /// The decks' own chain keeps a stretched track's pitch: a 440 Hz tone
    /// played 4 % faster is still 440 Hz, not 457.6. (scaletempo2 with a
    /// search interval under 30 ms stretches nothing, and mpv then changes
    /// the speed by resampling, pitch and all: so it did for a while.)
    #[test]
    fn a_stretched_track_keeps_its_pitch() {
        let Some(tone) = fixture("tone-440.opus") else {
            return;
        };
        let out = std::env::current_dir().unwrap().join("target").join("dev").join(format!("pitch-{}.wav", std::process::id()));
        std::fs::create_dir_all(out.parent().unwrap()).unwrap();
        let mpv = Mpv::create().unwrap();
        let chain = chain(ECHO_BEAT);
        let out_path = out.to_string_lossy().into_owned();
        for (name, value) in [("vid", "no"), ("terminal", "no"), ("o", out_path.as_str()), ("of", "wav"), ("oac", "pcm_s16le"), ("af", &chain), ("speed", "1.04")] {
            mpv.option(name, value).unwrap();
        }
        mpv.initialize().unwrap();
        let uri = CString::new(tone).unwrap();
        mpv.load_entry(&[c"loadfile", &uri]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while mpv.wait(0.2).id != ffi::EVENT_END_FILE {
            assert!(Instant::now() < deadline, "the tone never ended");
        }
        drop(mpv);
        let wav = std::fs::read(&out).unwrap();
        let _ = std::fs::remove_file(&out);
        // The first channel (16-bit or float samples).
        let find = |tag: &[u8]| wav.windows(4).position(|w| w == tag).unwrap();
        let fmt = find(b"fmt ");
        let word = |at: usize| u16::from_le_bytes([wav[fmt + at], wav[fmt + at + 1]]);
        let (channels, bits) = (usize::from(word(10)), usize::from(word(22)));
        let rate = f64::from(u32::from_le_bytes(wav[fmt + 12..fmt + 16].try_into().unwrap()));
        let frame = channels * bits / 8;
        let left: Vec<f64> = wav[find(b"data") + 8..]
            .chunks_exact(frame)
            .map(|f| if bits == 32 { f64::from(f32::from_le_bytes([f[0], f[1], f[2], f[3]])) } else { f64::from(i16::from_le_bytes([f[0], f[1]])) })
            .collect();
        // (Seconds 1 to 6 of the 7.7 the tone lasts: the echo's silence follows it.)
        let part = &left[rate as usize..6 * rate as usize];
        let crossings = part.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        let hz = crossings as f64 / (part.len() as f64 / rate);
        assert!((hz - 440.0).abs() < 2.0, "a 440 Hz tone 4 % faster sounds at {hz:.1} Hz");
    }

    /// How long a rate takes to be heard, from mpv's own settled readings (the
    /// lines before and after the change cross when the new rate is heard),
    /// next to what the deck's clock measured from the jump. A step back to
    /// about 1 is left out: scaletempo2 really moves the audio by some
    /// milliseconds there, so the lines don't cross at the buffer.
    #[test]
    fn a_rate_is_heard_one_buffer_later() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mpv = Mpv::create().unwrap();
        for (name, value) in [
            ("ao", "null"),
            ("vid", "no"),
            ("vo", "null"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("keep-open", "yes"),
            ("pause", "yes"),
            ("hr-seek", "yes"),
            ("af", "scaletempo2"),
        ] {
            mpv.option(name, value).unwrap();
        }
        mpv.initialize().unwrap();
        let uri = CString::new(a.clone()).unwrap();
        mpv.load_entry(&[c"loadfile", &uri, c"replace", c"-1", c"start=2"]).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while mpv.wait(0.1).id != ffi::EVENT_PLAYBACK_RESTART {
            assert!(Instant::now() < deadline);
        }
        mpv.set_flag(c"pause", false);
        let clock = Instant::now();
        let record = |until: f64, into: &mut Vec<(f64, f64)>| {
            while clock.elapsed().as_secs_f64() < until {
                let before = clock.elapsed().as_secs_f64();
                if let Some(pts) = mpv.double(c"audio-pts") {
                    into.push((0.5 * (before + clock.elapsed().as_secs_f64()), pts));
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        let mut latencies = Vec::new();
        let mut until = 0.0;
        for (old, new) in [(1.0, 1.04), (1.04, 0.97), (0.97, 1.03)] {
            let (mut before, mut after) = (Vec::new(), Vec::new());
            record(until + 1.5, &mut before);
            let at = clock.elapsed().as_secs_f64();
            mpv.set_double(c"speed", new);
            record(at + 0.9, &mut Vec::new());
            record(at + 2.4, &mut after);
            until = at + 2.4;
            let settled: Vec<_> = before.into_iter().filter(|p| p.0 > at - 1.0).collect();
            let (a0, b0, _) = fit(&settled);
            let (a1, b1, _) = fit(&after);
            assert!((b0 - old).abs() < 0.003 && (b1 - new).abs() < 0.003, "{b0} {b1}");
            latencies.push((a0 - a1) / (b1 - b0) - at);
        }
        eprintln!(
            "rate heard after (ao=null, default buffer): {:?} ms",
            latencies.iter().map(|l| (l * 1e3).round()).collect::<Vec<_>>()
        );
        assert!(latencies.iter().all(|l| (0.1..0.8).contains(l)), "{latencies:?}");

        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 2.0);
        deck.play();
        sleep(0.6);
        deck.set_rate(1.04);
        sleep(0.2);
        let learned = deck.inner.lock().clock.delay;
        let mean = latencies.iter().sum::<f64>() / latencies.len() as f64;
        eprintln!("the deck's clock measured {:.0} ms", learned * 1e3);
        assert!((learned - mean).abs() < 0.15, "{learned} against {mean}");
    }

    #[test]
    fn the_clock_follows_a_real_move_of_the_audio_without_going_back() {
        let mut clock = Clock::new();
        clock.delay = 0.3;
        clock.delay_measured = true;
        clock.start(0.0, 0.0);
        let (mut t, mut last) = (0.0, 0.0);
        while t < 3.0 {
            t += 0.008;
            // At 2 s the audio itself lands 12 ms earlier.
            let pts = if t < 2.0 { t } else { t - 0.012 };
            clock.observe(t, pts);
            let position = clock.read(t);
            assert!(position >= last, "went back at {t}");
            last = position;
            if t > 2.6 {
                assert!((position - pts).abs() < 0.0005, "off by {}", position - pts);
            }
        }
    }

    #[test]
    fn rates_set_while_paused_do_not_pile_up() {
        let mut clock = Clock::new();
        clock.start(0.0, 0.0);
        clock.stop(1.0);
        for step in 0..1000 {
            clock.set_rate(1.0 + f64::from(step) * 1e-9, 1.0 + f64::from(step) * 1e-4);
        }
        assert!(clock.rates.len() <= 2, "{} rates kept", clock.rates.len());
    }

    #[test]
    fn a_pause_in_the_last_of_the_audio_does_not_end_it() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 99.3);
        deck.play();
        // Decoding is through by now, and part of the buffer is still unheard.
        sleep(0.45);
        deck.pause();
        sleep(0.6);
        assert_eq!(deck.state(), DeckState::Paused);
        assert!(deck.poll_events().is_empty());
        deck.play();
        let events = wait_for(&mut deck, 6.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Ended]);
    }

    #[test]
    fn a_load_holds_paused_at_its_start() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let mut deck = MpvDeck::new().unwrap();
        assert_eq!(deck.state(), DeckState::Idle);
        deck.load(&a, 12.5);
        assert_eq!(deck.state(), DeckState::Loading);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Loaded]);
        assert_eq!(deck.state(), DeckState::Paused);
        assert!((deck.position() - 12.5).abs() < 0.02, "{}", deck.position());
        assert!((deck.duration().unwrap() - 100.0).abs() < 0.1);
        sleep(0.3);
        assert!((deck.position() - 12.5).abs() < 0.02, "{}", deck.position());
        assert!(deck.poll_events().is_empty());
    }

    #[test]
    fn play_pause_seek_and_stop() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 5.0);

        deck.play();
        assert_eq!(deck.state(), DeckState::Playing);
        sleep(0.8);
        let playing = deck.position();
        assert!((5.5..6.0).contains(&playing), "played to {playing}");

        deck.pause();
        assert_eq!(deck.state(), DeckState::Paused);
        sleep(0.1);
        let held = deck.position();
        sleep(0.3);
        assert!((deck.position() - held).abs() < 0.002);

        deck.seek(40.0);
        assert_eq!(deck.state(), DeckState::Loading);
        assert_eq!(deck.position(), 40.0);
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Paused);
        assert!((deck.position() - 40.0).abs() < 0.02, "{}", deck.position());

        deck.play();
        sleep(0.4);
        deck.seek(60.0);
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Playing);
        sleep(0.4);
        let after = deck.position();
        assert!((60.1..60.6).contains(&after), "{after}");

        // A burst of seeks ends at the last one.
        for target in [10.0, 20.0, 30.0, 70.0] {
            deck.seek(target);
        }
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Playing);
        assert!((deck.position() - 70.0).abs() < 0.2, "{}", deck.position());

        deck.stop();
        assert_eq!(deck.state(), DeckState::Idle);
        assert_eq!(deck.duration(), None);
        sleep(0.2);
        assert_eq!(deck.state(), DeckState::Idle);
        assert!(deck.poll_events().is_empty());
    }

    #[test]
    fn the_end_is_reported_once_and_can_be_left() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 98.8);
        let started = Instant::now();
        deck.play();
        let events = wait_for(&mut deck, 6.0, |_, e| !e.is_empty());
        let took = started.elapsed().as_secs_f64();
        assert_eq!(events, [DeckEvent::Ended]);
        assert_eq!(deck.state(), DeckState::Ended);
        assert!((0.9..1.9).contains(&took), "ended after {took} s");
        assert!(deck.position() > 99.5, "{}", deck.position());
        sleep(0.2);
        assert!(deck.poll_events().is_empty(), "one event only");

        // Back into the track: paused, and it plays and ends again.
        deck.seek(99.0);
        wait_for(&mut deck, 5.0, |d, _| d.state() == DeckState::Paused);
        assert!((deck.position() - 99.0).abs() < 0.05, "{}", deck.position());
        deck.play();
        let events = wait_for(&mut deck, 6.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Ended]);
    }

    #[test]
    fn a_seek_past_the_end_ends() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 10.0);
        deck.play();
        deck.seek(500.0);
        let events = wait_for(&mut deck, 6.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Ended]);
        assert_eq!(deck.state(), DeckState::Ended);
    }

    #[test]
    fn what_cannot_be_played_fails() {
        let mut deck = MpvDeck::new().unwrap();
        deck.load("/nonexistent/kinora-test.opus", 0.0);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert!(matches!(&events[..], [DeckEvent::Failed(_)]), "{events:?}");
        assert_eq!(deck.state(), DeckState::Failed);

        // This source file is no audio. It fails too, and the deck is still good.
        deck.load(file!(), 0.0);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert!(matches!(&events[..], [DeckEvent::Failed(_)]), "{events:?}");
        if let Some(a) = fixture("a-120bpm.opus") {
            loaded(&mut deck, &a, 1.0);
        }
    }

    #[test]
    fn a_new_load_hears_nothing_of_the_old_one() {
        let (Some(a), Some(b)) = (fixture("a-120bpm.opus"), fixture("b-124bpm-8s-intro.opus"))
        else {
            return;
        };
        let mut deck = MpvDeck::new().unwrap();

        // Over a load under way: one Loaded, for the new track.
        deck.load(&a, 10.0);
        deck.load(&b, 20.0);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Loaded]);
        assert!((deck.position() - 20.0).abs() < 0.02, "{}", deck.position());

        // Over one that fails: its failure is not heard.
        deck.load("/nonexistent/kinora-test.opus", 0.0);
        deck.load(&a, 30.0);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Loaded]);
        sleep(0.2);
        assert!(deck.poll_events().is_empty());

        // Over a track about to end: no Ended.
        loaded(&mut deck, &a, 99.7);
        deck.play();
        sleep(0.15);
        deck.load(&b, 5.0);
        let events = wait_for(&mut deck, 10.0, |_, e| !e.is_empty());
        assert_eq!(events, [DeckEvent::Loaded]);
        assert_eq!(deck.state(), DeckState::Paused);
        sleep(0.6);
        assert!(deck.poll_events().is_empty());
        assert!((deck.position() - 5.0).abs() < 0.02, "{}", deck.position());

        // An event not yet read when the track is replaced is gone too.
        loaded(&mut deck, &a, 2.0);
        deck.load(&b, 3.0);
        deck.stop();
        sleep(0.2);
        assert!(deck.poll_events().is_empty());
        assert_eq!(deck.state(), DeckState::Idle);
    }

    #[test]
    fn play_during_a_load_starts_once_ready() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let mut deck = MpvDeck::new().unwrap();
        deck.load(&a, 3.0);
        deck.play();
        let events = wait_for(&mut deck, 10.0, |d, e| {
            !e.is_empty() && d.state() == DeckState::Playing
        });
        assert_eq!(events, [DeckEvent::Loaded]);
        sleep(0.3);
        assert!(deck.position() > 3.1, "{}", deck.position());
    }

    #[test]
    fn the_position_is_smooth_and_true() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        loaded(&mut deck, &a, 2.0);
        deck.play();
        sleep(0.5);
        let points = record(&deck, 3.0);
        let (slope, rms) = line(&points);
        eprintln!(
            "position at 1x: slope {slope:.5}, residual {:.3} ms, {} readings",
            rms * 1e3,
            points.len()
        );
        assert!((slope - 1.0).abs() < 0.002, "slope {slope}");
        assert!(rms < 0.002, "residual {:.3} ms", rms * 1e3);
        assert!(points.windows(2).all(|w| w[1].1 >= w[0].1), "went back");
    }

    #[test]
    fn a_rate_change_is_smooth_in_the_position() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let _timed = timed();
        let mut deck = MpvDeck::new().unwrap();
        deck.set_gain(0.5);
        loaded(&mut deck, &a, 2.0);
        deck.play();
        sleep(0.6);
        let before = record(&deck, 1.0);
        let (old_slope, _) = line(&before);
        deck.set_rate(1.04);
        let during = record(&deck, 2.5);
        let settled: Vec<_> = during.iter().copied().filter(|p| p.0 > 0.8).collect();
        let (new_slope, rms) = line(&settled);
        eprintln!(
            "rate 1.04: slope {old_slope:.5} -> {new_slope:.5}, residual {:.3} ms",
            rms * 1e3
        );
        assert!((old_slope - 1.0).abs() < 0.003, "{old_slope}");
        assert!((new_slope - 1.04).abs() < 0.003, "{new_slope}");
        assert!(rms < 0.002, "residual {:.3} ms", rms * 1e3);
        assert!(during.windows(2).all(|w| w[1].1 >= w[0].1), "went back");
        // No step at the change: mpv's own reading jumps 15 ms here.
        let largest = during
            .windows(2)
            .map(|w| (w[1].1 - w[0].1) - (w[1].0 - w[0].0) * 1.02)
            .fold(0.0f64, |m, v| m.max(v.abs()));
        assert!(largest < 0.006, "step of {:.1} ms", largest * 1e3);

        // And back to exactly 1.
        deck.set_rate(1.0);
        sleep(0.8);
        let (slope, _) = line(&record(&deck, 1.0));
        assert!((slope - 1.0).abs() < 0.003, "{slope}");
    }

    #[test]
    fn a_deck_can_be_dropped_at_any_moment() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let mut workers: Vec<Weak<Inner>> = Vec::new();
        for round in 0..24u32 {
            let mut deck = MpvDeck::new().unwrap();
            workers.push(Arc::downgrade(&deck.inner));
            match round % 4 {
                // Just made.
                0 => {}
                // Mid-load.
                1 => deck.load(&a, 30.0),
                2 => {
                    deck.load(&a, 30.0);
                    deck.play();
                    deck.set_rate(1.03);
                    sleep(f64::from(round) * 0.001);
                }
                // Mid-play.
                _ => {
                    loaded(&mut deck, &a, 30.0);
                    deck.play();
                    sleep(0.05);
                }
            }
            let before = Instant::now();
            drop(deck);
            assert!(before.elapsed() < Duration::from_millis(50), "drop blocked");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while workers.iter().any(|w| w.strong_count() > 0) {
            assert!(Instant::now() < deadline, "a deck's thread is still there");
            sleep(0.01);
        }
    }

    #[test]
    fn calls_do_not_wait_for_the_player() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let mut deck = MpvDeck::new().unwrap();
        let started = Instant::now();
        deck.load(&a, 50.0);
        deck.set_gain(0.3);
        deck.set_rate(1.02);
        deck.play();
        deck.seek(60.0);
        deck.pause();
        let _ = (deck.position(), deck.state(), deck.duration());
        assert!(started.elapsed() < Duration::from_millis(20));
        fn is_send<T: Send>(_: &T) {}
        is_send(&deck);
    }

    #[test]
    fn a_gain_is_a_cube_root_of_mpv_volume() {
        for gain in [0.0f64, 0.125, 0.5, 1.0] {
            let volume = volume_for(gain);
            assert!(((volume / 100.0).powi(3) - gain).abs() < 1e-12);
        }
        assert_eq!(volume_for(2.0), 100.0);
        assert_eq!(volume_for(-1.0), 0.0);
    }
}
