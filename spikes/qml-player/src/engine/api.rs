//! The contract between the audio backend, the DJ engine and the UI.
//!
//! Nothing here knows about Qt or mpv, so the engine runs and is tested without
//! a window, and another platform only has to provide its own [`Deck`] and
//! [`Decoder`] (AVFoundation on macOS).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use kinora_core::beats::{BeatGrid, Entry, TrackBeats};
use kinora_core::dj::{DjSeed, DjSession, RadioPage, RadioRequest, Track};
use serde::{Deserialize, Serialize};

/// What a deck is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeckState {
    /// Nothing loaded.
    #[default]
    Idle,
    /// Opening a stream or seeking.
    Loading,
    /// Loaded and held at its position, ready to start immediately.
    Paused,
    Playing,
    /// Reached the end of the track.
    Ended,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeckEvent {
    /// The track is open and held paused at the asked start.
    Loaded,
    Ended,
    Failed(String),
}

/// One audio player. Every call returns immediately.
pub trait Deck: Send {
    /// Opens `uri` and holds it paused at `start` seconds.
    fn load(&mut self, uri: &str, start: f64);
    fn play(&mut self);
    fn pause(&mut self);
    /// Unloads the track and returns to [`DeckState::Idle`].
    fn stop(&mut self);
    fn seek(&mut self, seconds: f64);
    /// Linear amplitude, `0.0..=1.0`: what [`kinora_core::dj::equal_power`] gives.
    fn set_gain(&mut self, gain: f64);
    /// Playback rate at unchanged pitch and without a gap, about `0.9..=1.1`.
    fn set_rate(&mut self, rate: f64);
    /// Cuts (negative) or restores (0) the bass, in dB: a mix swaps the
    /// two tracks' bass lines instead of playing both. Back to 0 on `load`.
    fn set_bass(&mut self, _db: f64) {}
    /// Plays `seconds` (from where it is next sought to) twice, seamlessly,
    /// to lengthen a short intro; `None`: no loop. Kept for the next seek,
    /// and dropped by a seek after it has played, or a load.
    /// [`Self::position`] stays a place in the track: past the loop it is
    /// that much less than the time played.
    fn set_loop(&mut self, _seconds: Option<f64>) {}
    /// Filters out what is below `hz` (a sweep up takes a track out); `None`:
    /// nothing filtered. Back to `None` on `load`.
    fn set_filter(&mut self, _hz: Option<f64>) {}
    /// The beat (seconds) its echo repeats on, for the chain set on its next
    /// seek: the track's own.
    fn set_echo_beat(&mut self, _seconds: f64) {}
    /// How much of it goes into its echo, and how much of itself is kept
    /// (`0.0..=1.0`): an echo out sends a beat in, then keeps nothing but the
    /// echo. Back to (0, 1) on `load`.
    fn set_echo(&mut self, _send: f64, _dry: f64) {}
    /// The mids (250 Hz to 2.5 kHz) and highs, in dB (0: as they are): a
    /// blend brings one track's in as the other's go. Back to 0 on `load`.
    fn set_eq(&mut self, _mid_db: f64, _high_db: f64) {}
    fn state(&self) -> DeckState;
    /// The position being heard now, in seconds of the track.
    fn position(&self) -> f64;
    fn duration(&self) -> Option<f64>;
    /// The events since the last call, in order.
    fn poll_events(&mut self) -> Vec<DeckEvent>;
}

/// Decoded audio. `samples` are interleaved.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pcm {
    pub samples: Vec<f32>,
    pub rate: u32,
    pub channels: usize,
    /// Where the first sample is in its track, in seconds.
    pub start: f64,
}

/// Decodes a stretch of a track for beat analysis, faster than real time and
/// silently. Blocking: called on a background thread.
pub trait Decoder: Send + Sync {
    fn decode(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        rate: u32,
        channels: usize,
        timeout: Duration,
    ) -> Result<Pcm, String>;

    /// The whole track at `rate` in one pass. `sink` gets the audio as it is
    /// decoded (interleaved samples, and where the first one is in the track
    /// in seconds) and says whether to go on. Returns the seconds decoded.
    /// The default asks [`Self::decode`] for pieces; a decoder that can read
    /// a file once should do that instead.
    fn decode_all(
        &self,
        uri: &str,
        rate: u32,
        channels: usize,
        timeout: Duration,
        sink: &mut dyn FnMut(&[f32], f64) -> bool,
    ) -> Result<f64, String> {
        const PIECE: f64 = 30.0;
        let mut start = 0.0;
        loop {
            let pcm = match self.decode(uri, start, PIECE, rate, channels, timeout) {
                Ok(pcm) => pcm,
                Err(e) if start == 0.0 => return Err(e),
                Err(_) => return Ok(start),
            };
            let seconds = (pcm.samples.len() / channels.max(1)) as f64 / f64::from(rate.max(1));
            if !sink(&pcm.samples, start) {
                return Ok(start + seconds);
            }
            start += seconds;
            if seconds < PIECE - 0.01 {
                return Ok(start);
            }
        }
    }
}

/// The slow work the engine asks for. Each call returns at once and answers
/// once on its channel, so the engine's tick never blocks.
pub trait Services: Send + Sync + 'static {
    /// A session from a seed; nothing plays yet (call `advance` for the first track).
    fn start(&self, seed: DjSeed) -> Receiver<Result<DjSession, String>>;
    /// More tracks, for [`DjSession::refill_request`].
    fn refill(&self, request: RadioRequest) -> Receiver<Result<RadioPage, String>>;
    /// A playable audio URI for a video id.
    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>>;
    /// The tracks heard or about to be (`now`) and the ones that come after
    /// them (`next`, the soonest first) changed. A chance to get the next
    /// ones ready ahead of time and to drop work for tracks that are gone.
    fn coming(&self, _now: &[String], _next: &[String]) {}
    /// The deck could not open the stream [`Self::prepare`] gave for this
    /// track (a direct link that was refused): the next `prepare` of it
    /// gives something else, if there is something else.
    fn refused(&self, _video_id: &str) {}
    /// The beats of a track's start (kept on disk); `entry`: also where its
    /// drums come in, for "Start on the Beat".
    fn track_beats(
        &self,
        video_id: &str,
        uri: &str,
        entry: bool,
        length: Option<f64>,
    ) -> Receiver<Option<TrackBeats>>;
    /// The beats of `seconds` of a track from `start`, around `near` BPM when
    /// given. Replaces reading what the player just played: it is known
    /// before the fade starts.
    fn grid_of(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        near: Option<f64>,
    ) -> Receiver<Option<BeatGrid>>;
    /// What the analysis of the whole track found, once it is done (read
    /// from disk: cheap, but not for every tick).
    fn shape_of(&self, _video_id: &str) -> Option<Shape> {
        None
    }
}

/// Below this, a track's onsets are too loosely on its beats for a matched
/// mix (see `structure::Structure::steady`; evenly spread onsets give 0.08).
pub const STEADY: f64 = 0.15;

/// A whole track's tempo, bars and phrases, as a mix goes by them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub bpm: f64,
    /// The time of one bar's first beat.
    pub downbeat: f64,
    pub bars_sure: bool,
    pub phrase_bars: u32,
    /// Where one phrase starts (a bar start): its phrases, and the four-bar
    /// lines between them, are counted from there.
    pub phrase_from: f64,
    pub steady: f64,
    /// Where its outro starts, when it has one.
    pub outro: Option<f64>,
    /// Where it first gets going in full (its first drop), on a four-bar line.
    pub drop: Option<f64>,
    /// Where it last falls from full (its outro), on a four-bar line.
    pub exit: Option<f64>,
    /// The bar start where its last build or breakdown ends and it goes on:
    /// where a drop swap cuts to the next track's drop instead.
    pub build_end: Option<f64>,
    /// How loud it is (LUFS).
    pub loudness: Option<f64>,
    /// Its key, and how sure (see [`crate::key::of`]).
    pub key: Option<(crate::key::Key, f64)>,
    /// The bars in which someone sings.
    pub sung: Sung,
    /// How loud each bar is.
    pub levels: Levels,
}

/// How loud each bar of a track is, in whole dB from its loud bars (see
/// `structure::Structure::levels`), for as many bars as [`Sung`] has, from
/// the track's first bar start. (A fixed array, so that a [`Shape`] is still
/// copied about freely.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Levels([i8; SUNG_BARS]);

impl Default for Levels {
    /// Nothing known.
    fn default() -> Self {
        Self([i8::MIN; SUNG_BARS])
    }
}

impl Levels {
    pub fn of(levels: &[f32]) -> Self {
        let mut out = Self::default();
        for (slot, level) in out.0.iter_mut().zip(levels) {
            if level.is_finite() {
                *slot = level.round().clamp(-60.0, 12.0) as i8;
            }
        }
        out
    }

    /// Bar `index`'s level, if known.
    pub fn bar(&self, index: usize) -> Option<f64> {
        self.0.get(index).filter(|level| **level != i8::MIN).map(|level| f64::from(*level))
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(|level| *level != i8::MIN)
    }
}

/// As many bars as [`Sung`] has room for: a quarter of an hour of house.
const SUNG_BARS: usize = 512;

/// The bars of a track in which someone sings: one bit a bar, from the
/// track's first bar start. (Bits, so that a [`Shape`] is still copied
/// about freely.) Nothing is said of bars past [`SUNG_BARS`], or of a track
/// that was not listened to: no one sings there, as far as a mix knows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sung([u64; SUNG_BARS / 64]);

impl Sung {
    /// From the stretches that are sung (start and end, seconds), on bars of
    /// `bar` seconds, the first one starting at `first`: a bar is sung when
    /// its middle is.
    pub fn of(parts: &[(f64, f64)], first: f64, bar: f64) -> Self {
        let mut sung = Self::default();
        if !(bar.is_finite() && bar > 0.0) {
            return sung;
        }
        for index in 0..SUNG_BARS {
            let middle = first + (index as f64 + 0.5) * bar;
            if parts.iter().any(|(start, end)| (*start..*end).contains(&middle)) {
                sung.0[index / 64] |= 1 << (index % 64);
            }
        }
        sung
    }

    /// Whether bar `index` is sung.
    pub fn bar(&self, index: usize) -> bool {
        index < SUNG_BARS && self.0[index / 64] >> (index % 64) & 1 == 1
    }

    pub fn any(&self) -> bool {
        self.0.iter().any(|bits| *bits != 0)
    }
}

/// A mix brings a track in at least this many bars before its first drop
/// (looping half of them when its intro is shorter).
pub const MIX_IN_BARS: f64 = 8.0;

impl Shape {
    /// Good enough to mix by: a steady beat. (Its bar start is a best guess
    /// when not [`Self::bars_sure`]: still better than a beat picked blind.)
    pub fn is_steady(&self) -> bool {
        self.bpm.is_finite() && (60.0..=200.0).contains(&self.bpm) && self.steady >= STEADY
    }

    pub fn beat(&self) -> f64 {
        60.0 / self.bpm
    }

    pub fn bar(&self) -> f64 {
        4.0 * self.beat()
    }

    /// Its beats over the whole track.
    pub fn beats(&self) -> BeatGrid {
        BeatGrid { bpm: self.bpm, anchor: self.downbeat, confidence: 1.0 }
    }

    /// Its bars, as a grid of one "beat" per bar.
    pub fn bars(&self) -> BeatGrid {
        BeatGrid { bpm: self.bpm / 4.0, anchor: self.downbeat, confidence: 1.0 }
    }

    /// Whether someone sings in the bar that `at` is in.
    pub fn sung_at(&self, at: f64) -> bool {
        let bar = self.bar();
        let into = (at - self.downbeat.rem_euclid(bar)) / bar;
        bar.is_finite() && bar > 0.0 && into >= 0.0 && self.sung.bar(into as usize)
    }

    /// How loud the bar that `at` is in is (dB from the track's loud bars).
    pub fn level_at(&self, at: f64) -> Option<f64> {
        let bar = self.bar();
        let into = (at - self.downbeat.rem_euclid(bar)) / bar;
        (bar.is_finite() && bar > 0.0 && into >= 0.0).then_some(()).and_then(|()| self.levels.bar(into as usize))
    }

    /// [`Self::level_at`], between the middles of bars: no steps.
    pub fn level_near(&self, at: f64) -> Option<f64> {
        let bar = self.bar();
        if !(bar.is_finite() && bar > 0.0) {
            return None;
        }
        let into = (at - self.downbeat.rem_euclid(bar)) / bar - 0.5;
        let index = into.floor();
        let (before, after) = (
            (index >= 0.0).then(|| self.levels.bar(index as usize)).flatten(),
            (index + 1.0 >= 0.0).then(|| self.levels.bar((index + 1.0) as usize)).flatten(),
        );
        match (before, after) {
            (Some(before), Some(after)) => Some(before + (after - before) * (into - index)),
            (one, other) => one.or(other),
        }
    }

    /// How loud `from` to `to` is on average (by power), if any of it is known.
    pub fn level_over(&self, from: f64, to: f64) -> Option<f64> {
        let bar = self.bar();
        if !(bar.is_finite() && bar > 0.0) {
            return None;
        }
        let known: Vec<f64> = (0..)
            .map(|step| from + (f64::from(step) + 0.5) * bar / 2.0)
            .take_while(|at| *at < to)
            .filter_map(|at| self.level_at(at))
            .collect();
        (!known.is_empty()).then(|| 10.0 * (known.iter().map(|db| 10f64.powf(db / 10.0)).sum::<f64>() / known.len() as f64).log10())
    }

    /// The first bar start at or after `at` (a hair before counts).
    pub fn bar_from(&self, at: f64) -> f64 {
        let bar = self.bar();
        let first = self.downbeat.rem_euclid(bar);
        first + ((at.max(0.0) - 0.02 - first) / bar).ceil().max(0.0) * bar
    }

    /// Where a mix brings the track in, for an entry at `entry` (where its
    /// drums come in), wanting `want` bars before its drop: that place, the
    /// bars from it played twice (seconds), if any, and how many bars it
    /// takes to reach its drop from there (`None`: no drop to reach).
    /// Never on or after the drop: `want` bars before it; with less intro
    /// than that, half as many played twice; a track that starts in full
    /// plays its first four bars (or half of `want`) twice.
    pub fn mix_in(&self, entry: f64, want: f64) -> (f64, Option<f64>, Option<f64>) {
        let bar = self.bar();
        let start = self.bar_from(entry);
        let first = self.bar_from(0.0);
        // No drop found: where its drums come in, when that is later than
        // its start, may well be one; it is kept clear of all the same.
        let Some(drop) = self.drop.filter(|drop| drop.is_finite()).or((start > first + bar).then_some(start)) else {
            return (start, None, None);
        };
        let want = want.max(4.0);
        let half = (want / 2.0).max(4.0);
        let room = ((drop - first) / bar + 0.05).floor();
        if room >= want {
            (drop - want * bar, None, Some(want))
        } else if room >= half {
            (drop - half * bar, Some(half * bar), Some(2.0 * half))
        } else {
            (first, Some(half * bar), Some(2.0 * half))
        }
    }

    /// The last start, at or before `latest`, of a stretch of `every` bars
    /// counted from where a phrase starts.
    pub fn bars_before(&self, latest: f64, every: u32) -> f64 {
        let span = self.bar() * f64::from(every.max(1));
        let first = self.phrase_from.rem_euclid(span);
        first + ((latest - first) / span).floor() * span
    }
}

/// The mix lengths that can be set, in bars; 0 means cuts.
pub const FADE_BAR_CHOICES: [u32; 4] = [0, 4, 8, 16];

/// A plain crossfade's seconds for a mix of `bars` bars: as long at 120 BPM.
pub fn plain_fade_for(bars: u32) -> f64 {
    (f64::from(bars) * 2.0).min(12.0)
}

/// The bars nearest a plain crossfade of `seconds` (at 120 BPM).
pub fn bars_for_plain(seconds: f64) -> u32 {
    if seconds <= 0.0 {
        return 0;
    }
    FADE_BAR_CHOICES[1..]
        .iter()
        .copied()
        .min_by(|a, b| (f64::from(*a) * 2.0 / seconds).ln().abs().total_cmp(&(f64::from(*b) * 2.0 / seconds).ln().abs()))
        .unwrap_or(4)
}

/// What the UI can ask for.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Start(DjSeed),
    Play,
    Pause,
    TogglePlay,
    Next,
    Previous,
    Seek(f64),
    /// The overall volume, linear, `0.0..=1.0`.
    SetMaster(f64),
    /// Seconds, `0.0..=12.0`; 0 means cuts.
    SetCrossfade(f64),
    /// Mixes this many bars long, one of [`FADE_BAR_CHOICES`] (0: cuts);
    /// a plain crossfade lasts as long as that many bars at 120 BPM, 12 s at most.
    SetFadeBars(u32),
    SetMatchBeats(bool),
    SetStartOnBeat(bool),
    /// How the outgoing track leaves in a mix.
    SetTransition(Transition),
    SetEnergy(Energy),
    /// How much goes into the developer log (see `crate::devlog`).
    SetDevLog(crate::devlog::Level),
    /// The user heard something wrong just now: the moment, both tracks
    /// and where they are go into the developer log.
    Flag(String),
    /// Moves a queued track (by id) to right after the current one.
    PlayNext(String),
    /// Removes a queued track (by id).
    Remove(String),
    /// What is known of a track (by id) changed, as when the user marks its
    /// bar 1, drop or outro: its [`Shape`] is read again where it is in use.
    Reshape(String),
    /// Moves a queued track (by id) to this index of the queue.
    MoveTo(String, usize),
    /// Adds a track from outside the session (a search result, a card) at
    /// the end of the queue; one that waits there already keeps its place.
    /// Nothing happens without a session.
    Enqueue(Track),
    /// Puts a track from outside the session right after the current one;
    /// one that is queued already moves up. Followed by [`Command::Next`] it
    /// is "play this now", crossfading into it.
    PlayNextTrack(Track),
    /// Nothing to do but tick now: something outside the engine has news
    /// for the driver (Kinora Connect, see `crate::connect`).
    Wake,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TrackView {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
    pub duration: Option<f64>,
}

impl From<&Track> for TrackView {
    fn from(track: &Track) -> Self {
        Self {
            id: track.id.clone(),
            title: track.title.clone(),
            artist: track.artists_line(),
            cover: track.thumbnail.as_ref().map(ToString::to_string),
            duration: track.duration.map(|d| d.as_secs_f64()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    /// No session.
    #[default]
    Idle,
    /// Getting the session or the first track ready.
    Starting,
    Playing,
    Paused,
    /// Both decks are heard.
    Mixing,
    /// Stopped by an error; `Snapshot::error` says why.
    Error,
}

/// How the current or last transition is beat-matched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct BeatView {
    pub bpm_out: Option<f64>,
    pub bpm_in: Option<f64>,
    /// How much the incoming track is stretched, in percent.
    pub stretch_percent: Option<f64>,
    pub matched: bool,
    /// How far apart the beats are now, in milliseconds.
    pub error_ms: Option<f64>,
}

/// What a deck is there for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DeckRole {
    /// Nothing the DJ still needs is on it.
    #[default]
    Idle,
    /// The track that is heard.
    Live,
    /// The track that is heard, while the other one fades in over it.
    Outgoing,
    /// The track of a transition that has begun: held for its beat, or
    /// fading in.
    Incoming,
    /// The session's next track, being got ready or resting ready.
    Next,
}

/// Which analysis a deck's grid is from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum GridFrom {
    #[default]
    None,
    /// The track's first seconds.
    Intro,
    /// From where its drums come in ("Start on the Beat").
    Entry,
    /// The stretch right before its fade out.
    Tail,
}

/// How the track on a deck is, or will be, matched to the one it follows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum SyncView {
    /// This deck is not the one that comes in.
    #[default]
    None,
    /// "Match Beats" is off.
    Off,
    /// The transition is a cut: nothing overlaps.
    Cut,
    /// The beats of a track are still being read.
    Pending,
    /// The beats did not arrive in time for the fade.
    Late,
    /// The track that plays has no clear beat (where it was read).
    NoBeatOut,
    /// The track that comes in has no clear beat.
    NoBeatIn,
    /// The outgoing track ended before the beats could be lined up.
    OutGone,
    /// A tempo outside what is matched, in BPM.
    OutOfRange { bpm: f64 },
    /// The tempos are this far apart (0.12: twelve percent), more than is stretched.
    TooFar { stretch: f64 },
    /// Matched: the incoming track plays at `rate`, counted at `multiple`
    /// times its own tempo. `forecast`: the fade has not begun, and this
    /// is what the grids known now come to.
    Matched { rate: f64, multiple: f64, forecast: bool },
}

/// One deck as the engine has it: what it plays or holds, and everything
/// about it that a transition goes by.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeckView {
    pub track: Option<TrackView>,
    pub role: DeckRole,
    pub state: DeckState,
    /// For [`DeckRole::Next`] and [`DeckRole::Incoming`]: loaded and resting
    /// where it will start.
    pub ready: bool,
    /// Seconds of the track, as heard now.
    pub position: f64,
    pub duration: Option<f64>,
    /// The rate the deck was last set to (1.03: three percent faster).
    pub rate: f64,
    /// The linear gain the deck was last set to, the master included.
    pub gain: f64,
    /// The beats the engine goes by on this deck now.
    pub grid: Option<BeatGrid>,
    pub grid_from: GridFrom,
    /// An analysis of this track is under way.
    pub beats_pending: bool,
    /// What "Start on the Beat" found; `None`: not looked for.
    pub entry: Option<Entry>,
    /// Where the track came in, or will.
    pub start: f64,
    /// The planned or running fade on this deck, from and to, in seconds of
    /// its track.
    pub fade: Option<(f64, f64)>,
    pub sync: SyncView,
}

/// Whether anyone looks at [`Snapshot::decks`]: while not, the engine leaves
/// it empty.
static DECKS_WATCHED: AtomicBool = AtomicBool::new(false);

pub fn watch_decks(on: bool) {
    DECKS_WATCHED.store(on, Ordering::Relaxed);
}

pub fn decks_watched() -> bool {
    DECKS_WATCHED.load(Ordering::Relaxed)
}

/// How the outgoing track leaves in a mix.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Transition {
    /// The engine picks per mix: an EQ blend when the beats match, a filter
    /// sweep on its exit, an echo when they cannot match, a drop swap when
    /// the tempos are far apart and there is a build for it.
    #[default]
    Auto,
    /// Always a plain EQ blend (bass swapped halfway): no filter, no echo, no swap.
    Blend,
    /// The outgoing track always leaves through a rising high-pass sweep.
    Filter,
    /// The outgoing track always echoes out on its own beat.
    Echo,
}

impl Transition {
    pub const ALL: [Transition; 4] = [Transition::Auto, Transition::Blend, Transition::Filter, Transition::Echo];

    pub fn name(self) -> &'static str {
        match self {
            Transition::Auto => "auto",
            Transition::Blend => "blend",
            Transition::Filter => "filter",
            Transition::Echo => "echo",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// Where in the two tracks a matched mix goes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Energy {
    /// Through the quiet parts, as club DJs mix: the outgoing track's outro
    /// under the incoming one's intro; the outgoing track is gone before the
    /// incoming drop, which lands alone. No drop swaps.
    #[default]
    Smooth,
    /// Drop on drop: the incoming drop lands where the outgoing track falls
    /// into its outro (the outro is skipped), drop swaps when the tempos are
    /// far apart.
    Punchy,
}

impl Energy {
    pub const ALL: [Energy; 2] = [Energy::Smooth, Energy::Punchy];

    pub fn name(self) -> &'static str {
        match self {
            Energy::Smooth => "smooth",
            Energy::Punchy => "punchy",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.name() == name)
    }
}

/// Everything the UI shows; the engine makes one per tick.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Snapshot {
    pub phase: Phase,
    pub current: Option<TrackView>,
    /// The track fading in during a mix.
    pub incoming: Option<TrackView>,
    pub queue: Vec<TrackView>,
    /// Of the current track, in seconds.
    pub position: f64,
    pub duration: Option<f64>,
    /// Progress of the running crossfade, `0.0..=1.0`.
    pub mix: f64,
    pub master: f64,
    pub crossfade: f64,
    /// How many bars a mix lasts (0: cuts), as set or as near the crossfade.
    pub fade_bars: u32,
    pub match_beats: bool,
    pub start_on_beat: bool,
    pub transition: Transition,
    pub energy: Energy,
    pub dev_log: crate::devlog::Level,
    pub beat: BeatView,
    pub can_go_back: bool,
    pub error: Option<String>,
    /// Both decks, in their fixed order (A, B), while [`watch_decks`] is on;
    /// empty otherwise.
    pub decks: Vec<DeckView>,
    /// This is not this device's music but another one's, by its name
    /// (Kinora Connect: this device is its remote); the engine's own
    /// snapshot never says so.
    pub remote: Option<String>,
}

/// What the UI bridge drives: the real engine, or a simulated one for UI work.
pub trait DjDriver: Send {
    fn command(&mut self, command: Command);
    /// Called about every 20 ms on one background thread; never blocks.
    fn tick(&mut self);
    fn snapshot(&self) -> Snapshot;
}
