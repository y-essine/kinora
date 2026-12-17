//! The Decks view's waveforms, and how a lane is laid out. No Qt in here.
//!
//! - [`Reader`] reduces audio to [`PER_SECOND`] bins, each with its peak and
//!   the level of three bands (kick, body, air): what the lanes colour by.
//! - [`Waveforms`] decodes the tracks the view shows, in the background,
//!   through the engine's [`Decoder`] at the analysis rate: one piece at a
//!   time, first around each playhead, then the rest, and only while the view
//!   is open. A finished track is kept on disk by its video id, so it costs
//!   no data the next time. On a metered connection nothing is decoded.
//!   What the lanes draw from is a picture ([`picture`]) that Qt Quick loads
//!   as a texture.
//! - [`Lane`] is where a track's seconds fall on the screen. Both lanes share
//!   one scale of *heard* time, each at its deck's rate, so two beats that
//!   are heard together are drawn at the same place ([`drawn_offset`] is
//!   [`BeatMatch::error`]).
//! - [`Glide`] moves a playhead at the display's rate between the engine's
//!   readings.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kinora_core::beats::{self, BeatGrid};
use serde::{Deserialize, Serialize};

use crate::engine::api::Decoder;

/// Bins per second of a track.
pub const PER_SECOND: f64 = 50.0;
/// The bands' edges, in Hz.
const LOW_BELOW: f64 = 180.0;
const HIGH_ABOVE: f64 = 2200.0;
/// Bins in one row of a waveform's picture.
pub const ROW: usize = 1024;
/// Rows of the picture before the bins: the whole track in [`ROW`] columns.
pub const OVERVIEW_ROWS: usize = 2;
/// A track is decoded in pieces of this many seconds.
const PIECE: f64 = 30.0;
/// The longest track that is decoded, in seconds.
const LONGEST: f64 = 1500.0;
const DECODE_TIMEOUT: Duration = Duration::from_secs(30);
/// A piece that fails is tried this many times.
const TRIES: u8 = 2;
/// Tracks kept in memory besides the ones on the decks.
const KEPT: usize = 4;
/// How long an answer about the connection is good for.
const METERED_FRESH: Duration = Duration::from_secs(20);
const CACHE_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// Bins
// ---------------------------------------------------------------------------

/// One bin: 0 to 255 each. `amp` is the peak, the others band levels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Bin {
    pub amp: u8,
    pub low: u8,
    pub mid: u8,
    pub high: u8,
    pub known: bool,
}

/// Turns a run of samples into bins.
#[derive(Default)]
pub struct Reader {
    /// The time after the last frame, to notice a gap.
    end: f64,
    low: f64,
    body: f64,
    bin: usize,
    frames: u32,
    peak: f32,
    sums: [f64; 3],
}

impl Reader {
    /// `samples`: interleaved, `channels` of them, at `rate`, from `start`
    /// seconds into the track. Every finished bin goes to `put`.
    pub fn feed(
        &mut self,
        samples: &[f32],
        channels: usize,
        rate: u32,
        start: f64,
        put: &mut impl FnMut(usize, Bin),
    ) {
        if channels == 0 || rate == 0 {
            return;
        }
        if (start - self.end).abs() > 0.01 {
            *self = Self::default();
            self.bin = (start * PER_SECOND) as usize;
        }
        let rate = f64::from(rate);
        let k_low = 1.0 - (-std::f64::consts::TAU * LOW_BELOW / rate).exp();
        let k_body = 1.0 - (-std::f64::consts::TAU * HIGH_ABOVE / rate).exp();
        for (index, frame) in samples.chunks_exact(channels).enumerate() {
            let bin = ((start + index as f64 / rate) * PER_SECOND) as usize;
            if bin != self.bin {
                self.flush(put);
                self.bin = bin;
            }
            let x = frame.iter().sum::<f32>() / channels as f32;
            let wide = f64::from(x);
            self.low += k_low * (wide - self.low);
            self.body += k_body * (wide - self.body);
            let (low, mid, high) = (self.low, self.body - self.low, wide - self.body);
            self.sums[0] += low * low;
            self.sums[1] += mid * mid;
            self.sums[2] += high * high;
            self.peak = self.peak.max(x.abs());
            self.frames += 1;
        }
        self.end = start + (samples.len() / channels) as f64 / rate;
    }

    /// The bin that was being filled when the audio ended.
    pub fn finish(&mut self, put: &mut impl FnMut(usize, Bin)) {
        self.flush(put);
    }

    fn flush(&mut self, put: &mut impl FnMut(usize, Bin)) {
        if self.frames == 0 {
            return;
        }
        // RMS of a band to a height: louder music does not just clip, and
        // the quiet highs still show.
        let frames = f64::from(self.frames);
        let level = |sum: f64, gain: f64| {
            let rms = (sum / frames).sqrt();
            ((rms * gain).powf(0.6) * 255.0).min(255.0) as u8
        };
        put(
            self.bin,
            Bin {
                amp: (self.peak.min(1.0) * 255.0) as u8,
                low: level(self.sums[0], 2.2),
                mid: level(self.sums[1], 2.0),
                high: level(self.sums[2], 2.6),
                known: true,
            },
        );
        (self.frames, self.peak, self.sums) = (0, 0.0, [0.0; 3]);
    }
}

/// How many rows of bins a track of `total` bins takes.
pub fn bin_rows(total: usize) -> usize {
    total.div_ceil(ROW).max(1)
}

/// The height of the picture of a track of `total` bins.
pub fn picture_height(total: usize) -> usize {
    OVERVIEW_ROWS + 2 * bin_rows(total)
}

/// Where bin `index` is in the picture: its column, and the row of its
/// bands (red, green, blue: kick, body, air). The row below holds its peak
/// (red) and whether it is known (green).
pub fn pixel_of(index: usize) -> (usize, usize) {
    (index % ROW, OVERVIEW_ROWS + 2 * (index / ROW))
}

/// The pixels of a waveform, [`ROW`] wide and [`picture_height`] high, three
/// bytes each (red, green, blue), from the top row down. The first two rows
/// are the whole track squeezed into one row: the loudest of every column.
pub fn pixels(bins: &[Bin], total: usize) -> Vec<u8> {
    let total = total.max(bins.len()).max(1);
    let height = picture_height(total);
    let mut out = vec![0u8; ROW * height * 3];
    for (index, bin) in bins.iter().enumerate().filter(|(_, bin)| bin.known) {
        let (column, row) = pixel_of(index);
        let at = (row * ROW + column) * 3;
        out[at..at + 3].copy_from_slice(&[bin.low, bin.mid, bin.high]);
        let at = ((row + 1) * ROW + column) * 3;
        out[at..at + 2].copy_from_slice(&[bin.amp, 255]);
        // The overview: each column is the loudest of its bins.
        let column = (index * ROW / total).min(ROW - 1);
        let (bands, peak) = (column * 3, (ROW + column) * 3);
        out[bands] = out[bands].max(bin.low);
        out[bands + 1] = out[bands + 1].max(bin.mid);
        out[bands + 2] = out[bands + 2].max(bin.high);
        out[peak] = out[peak].max(bin.amp);
        out[peak + 1] = 255;
    }
    out
}

/// [`pixels`] as a 24-bit BMP file.
pub fn picture(bins: &[Bin], total: usize) -> Vec<u8> {
    let rgb = pixels(bins, total);
    let height = rgb.len() / (ROW * 3);
    let size = 54 + rgb.len();
    let mut out = Vec::with_capacity(size);
    out.extend(b"BM");
    out.extend((size as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((ROW as i32).to_le_bytes());
    out.extend((height as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend([0; 24]);
    // (Rows of 1024 pixels need no padding; a BMP's rows go bottom up.)
    for row in rgb.chunks_exact(ROW * 3).rev() {
        for pixel in row.chunks_exact(3) {
            out.extend([pixel[2], pixel[1], pixel[0]]);
        }
    }
    out
}

/// The first `count` bins of a [`picture`] laid out for `total`.
fn bins_of_picture(file: &[u8], count: usize, total: usize) -> Option<Vec<Bin>> {
    let height = picture_height(total);
    if count > total || file.len() != 54 + ROW * height * 3 || &file[..2] != b"BM" {
        return None;
    }
    let pixel = |column: usize, row: usize| {
        let at = 54 + ((height - 1 - row) * ROW + column) * 3;
        [file[at + 2], file[at + 1], file[at]]
    };
    Some(
        (0..count)
            .map(|index| {
                let (column, row) = pixel_of(index);
                let ([low, mid, high], [amp, known, _]) = (pixel(column, row), pixel(column, row + 1));
                Bin { amp, low, mid, high, known: known > 0 }
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Lanes
// ---------------------------------------------------------------------------

/// How the lanes map heard time onto the screen: both lanes share it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// The lane's width, in pixels.
    pub width: f64,
    /// Where "now" is, in pixels from the lane's left edge.
    pub playhead: f64,
    /// Pixels per second, as heard.
    pub per_second: f64,
}

/// A deck's track on its lane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lane {
    /// Seconds of the track under the playhead.
    pub position: f64,
    /// The deck's rate: a second of the track takes `1 / rate` to hear.
    pub rate: f64,
}

/// What the lane's shader goes by. Everything is small enough for a `float`:
/// the large part of the position is the whole number in `bin`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct LaneUniforms {
    /// The bin at the lane's left edge: its whole part, and the rest.
    pub bin: f64,
    pub bin_rest: f64,
    pub bins_per_pixel: f64,
    /// The beat (counted from the grid's anchor, modulo four) at the lane's
    /// left edge. Meaningless without a grid.
    pub beat: f64,
    pub beats_per_pixel: f64,
}

impl Lane {
    fn rate(&self) -> f64 {
        if self.rate.is_finite() && self.rate > 0.05 {
            self.rate
        } else {
            1.0
        }
    }

    /// Where second `seconds` of the track is drawn, in pixels from the left.
    pub fn x_of(&self, scale: &Scale, seconds: f64) -> f64 {
        scale.playhead + (seconds - self.position) / self.rate() * scale.per_second
    }

    /// The second of the track drawn at `x`.
    pub fn at(&self, scale: &Scale, x: f64) -> f64 {
        self.position + (x - scale.playhead) / scale.per_second * self.rate()
    }

    pub fn uniforms(&self, scale: &Scale, grid: Option<&BeatGrid>) -> LaneUniforms {
        self.uniforms_on_bars(scale, grid, None)
    }

    /// The same with the strong lines on the bars that start at `downbeat`
    /// (moved to the nearest of the grid's own beats).
    pub fn uniforms_on_bars(&self, scale: &Scale, grid: Option<&BeatGrid>, downbeat: Option<f64>) -> LaneUniforms {
        let left = self.at(scale, 0.0);
        let seconds_per_pixel = self.rate() / scale.per_second;
        let bin = left * PER_SECOND;
        let (beat, beats_per_pixel) = match grid.filter(|grid| grid.bpm > 1.0) {
            Some(grid) => (
                ((left - bar_origin(grid, downbeat)) / grid.period()).rem_euclid(4.0),
                seconds_per_pixel / grid.period(),
            ),
            None => (0.0, 0.0),
        };
        LaneUniforms {
            bin: bin.floor(),
            bin_rest: bin - bin.floor(),
            bins_per_pixel: seconds_per_pixel * PER_SECOND,
            beat,
            beats_per_pixel,
        }
    }
}

/// The beat of `grid` that the bars are counted from.
fn bar_origin(grid: &BeatGrid, downbeat: Option<f64>) -> f64 {
    match downbeat {
        Some(at) => grid.anchor + ((at - grid.anchor) / grid.period()).round() * grid.period(),
        None => grid.anchor,
    }
}

impl LaneUniforms {
    /// Where the shader draws the beat line nearest to `x`: the pixel at
    /// which `beat + x * beats_per_pixel` is a whole number.
    pub fn beat_line_near(&self, x: f64) -> Option<f64> {
        (self.beats_per_pixel > 0.0).then(|| {
            let beat = (self.beat + x * self.beats_per_pixel).round();
            (beat - self.beat) / self.beats_per_pixel
        })
    }
}

/// How far apart the two lanes draw their beats, in seconds as heard:
/// positive when the incoming lane's beat is left of (before) the outgoing
/// lane's. Measured where the eye does, from the beat line nearest the
/// playhead of the lane whose beats are further apart to the other lane's
/// nearest line.
pub fn drawn_offset(scale: &Scale, outgoing: &LaneUniforms, incoming: &LaneUniforms) -> Option<f64> {
    let (out_x, in_x) = if incoming.beats_per_pixel <= outgoing.beats_per_pixel {
        let in_x = incoming.beat_line_near(scale.playhead)?;
        (outgoing.beat_line_near(in_x)?, in_x)
    } else {
        let out_x = outgoing.beat_line_near(scale.playhead)?;
        (out_x, incoming.beat_line_near(out_x)?)
    };
    Some((out_x - in_x) / scale.per_second)
}

/// A playhead between the engine's readings.
///
/// The engine reads a deck's position every 20 ms, the display draws every
/// 16.7 or 6.9 ms, and neither knows the other's clock. So the playhead
/// runs by itself at the deck's rate, and each new reading only pulls it a
/// little: no step is ever seen, and what is left of the readings' jitter is
/// well under a pixel. Only a real jump (a seek, another track) is taken at
/// once.
#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    shown: f64,
    read: f64,
    going: bool,
}

/// How much of the distance to a new reading is taken.
const PULL: f64 = 0.06;
/// Further from the reading than this, in seconds, is a seek.
const JUMP: f64 = 0.25;

impl Glide {
    /// The position to draw `elapsed` seconds after the last call, with the
    /// engine's latest reading `read`.
    pub fn step(&mut self, read: f64, playing: bool, rate: f64, elapsed: f64) -> f64 {
        if !playing || !self.going || (read - self.shown).abs() > JUMP {
            (self.shown, self.read, self.going) = (read, read, playing);
            return self.shown;
        }
        self.shown += rate * elapsed.clamp(0.0, 0.1);
        if read != self.read {
            self.read = read;
            self.shown += (read - self.shown) * PULL;
        }
        self.shown
    }
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

/// A track the view shows, in the order they matter.
#[derive(Debug, Clone, PartialEq)]
pub struct Want {
    pub id: String,
    pub length: Option<f64>,
    /// Where its deck is, in seconds.
    pub position: f64,
}

/// Where a track's waveform is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Progress {
    /// Not looked at yet.
    #[default]
    Waiting,
    Decoding,
    /// All of it is there.
    Whole,
    /// The connection is metered: nothing is decoded.
    Metered,
    /// No stream to decode from, or no length to go by.
    NoStream,
    /// Longer than is decoded.
    TooLong,
    Failed,
}

/// What the view needs of a track's waveform.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Look {
    pub progress: Progress,
    /// The picture, as a file.
    pub picture: Option<PathBuf>,
    /// Bins the picture is laid out for.
    pub total: usize,
    pub known_seconds: f64,
    /// It came from disk: nothing was decoded for it.
    pub kept: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum PieceState {
    Todo,
    Done,
    Failed(u8),
}

#[derive(Clone, Copy)]
struct Piece {
    state: PieceState,
    /// The beats read from this piece, for a deck the engine has none for.
    grid: Option<BeatGrid>,
}

struct Peaks {
    bins: Vec<Bin>,
    total: usize,
    pieces: Vec<Piece>,
    known: usize,
    /// The cache was looked for.
    probed: bool,
    picture: Option<PathBuf>,
    version: u32,
    whole: bool,
    kept: bool,
    no_stream: bool,
    too_long: bool,
    touched: u64,
    /// The last version of the analysis's live bins taken in.
    ingested: u64,
    /// What the analysis kept was looked for.
    reprobed: bool,
}

impl Peaks {
    fn new(length: f64) -> Self {
        let total = (length * PER_SECOND).ceil() as usize;
        Self {
            bins: Vec::new(),
            total,
            pieces: vec![Piece { state: PieceState::Todo, grid: None }; (length / PIECE).ceil().max(1.0) as usize],
            known: 0,
            probed: false,
            picture: None,
            version: 0,
            whole: false,
            kept: false,
            no_stream: false,
            too_long: length > LONGEST,
            touched: 0,
            ingested: 0,
            reprobed: false,
        }
    }

    fn put(&mut self, index: usize, bin: Bin) {
        if index >= self.bins.len() {
            self.bins.resize(index + 1, Bin::default());
        }
        if !self.bins[index].known {
            self.known += 1;
        }
        self.bins[index] = bin;
    }

    fn todo(&self, piece: usize) -> bool {
        match self.pieces.get(piece).map(|piece| piece.state) {
            Some(PieceState::Todo) => true,
            Some(PieceState::Failed(tries)) => tries < TRIES,
            _ => false,
        }
    }

    fn open(&self) -> bool {
        !self.whole && !self.no_stream && !self.too_long
    }

    /// The piece to decode next for a deck at `position`: `near` only the
    /// one under it, else the first one after it that is missing, then
    /// from the start.
    fn next(&self, position: f64, near: bool) -> Option<usize> {
        let count = self.pieces.len();
        let here = ((position.max(0.0) / PIECE) as usize).min(count.saturating_sub(1));
        if near {
            return self.todo(here).then_some(here);
        }
        (0..count).map(|step| (here + step) % count).find(|piece| self.todo(*piece))
    }
}

#[derive(Serialize, Deserialize)]
struct Kept {
    version: u32,
    per_second: f64,
    bins: usize,
    total: usize,
    piece_seconds: f64,
    grids: Vec<Option<BeatGrid>>,
}

#[derive(Default)]
struct State {
    open: bool,
    working: bool,
    wants: Vec<Want>,
    tracks: HashMap<String, Peaks>,
    metered: Option<(bool, Instant)>,
    clock: u64,
    /// Decodes run, for tests and the log.
    decoded: usize,
}

enum Job {
    Probe(String),
    /// The bins the one-pass analysis has so far.
    Ingest(String),
    Decode { id: String, piece: usize },
    AskMetered,
}

/// Finds the stream of a video id; `None`: none is prepared.
pub type Resolver = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    dir: PathBuf,
    decoder: Arc<dyn Decoder>,
    resolve: Resolver,
    metered: Box<dyn Fn() -> bool + Send + Sync>,
    /// The one-pass analysis, which reads songs whose file is on disk.
    analyser: Option<crate::analysis::Analyser>,
}

/// See the module's documentation.
#[derive(Clone)]
pub struct Waveforms(Arc<Shared>);

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Waveforms {
    /// Waveforms kept under `dir`.
    pub fn new(
        dir: PathBuf,
        decoder: Arc<dyn Decoder>,
        resolve: Resolver,
        metered: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self::with_analyser(dir, decoder, resolve, metered, crate::analysis::global().cloned())
    }

    /// [`Self::new`], with the analysis whose results it takes.
    pub fn with_analyser(
        dir: PathBuf,
        decoder: Arc<dyn Decoder>,
        resolve: Resolver,
        metered: impl Fn() -> bool + Send + Sync + 'static,
        analyser: Option<crate::analysis::Analyser>,
    ) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            dir,
            decoder,
            resolve,
            metered: Box::new(metered),
            analyser: analyser.clone(),
        });
        // The one-pass analysis says when it has bins or a whole waveform.
        if let Some(analysis) = &analyser {
            let weak = Arc::downgrade(&shared);
            analysis.on_change(move || {
                if let Some(shared) = weak.upgrade() {
                    shared.wake.notify_all();
                }
            });
        }
        Self(shared)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The view is open (`true`: work goes on) or closed (it stops after
    /// the piece it is on, and nothing runs until it opens again).
    pub fn set_open(&self, open: bool) {
        let mut state = self.state();
        if state.open == open {
            return;
        }
        state.open = open;
        // The connection may have changed while nobody looked.
        state.metered = None;
        if open && !state.working {
            state.working = true;
            let shared = self.clone();
            let spawned = std::thread::Builder::new().name("kq-waveform".into()).spawn(move || shared.work());
            if spawned.is_err() {
                state.working = false;
            }
        }
        drop(state);
        self.0.wake.notify_all();
    }

    /// The tracks to have waveforms of, the most important first.
    pub fn want(&self, wants: &[Want]) {
        let mut state = self.state();
        if state.wants != wants {
            state.wants = wants.to_vec();
            drop(state);
            self.0.wake.notify_all();
        }
    }

    pub fn look(&self, id: &str) -> Look {
        let state = self.state();
        let metered = state.metered.is_some_and(|(metered, _)| metered);
        let Some(peaks) = state.tracks.get(id) else {
            return Look::default();
        };
        Look {
            progress: if peaks.whole {
                Progress::Whole
            } else if peaks.too_long {
                Progress::TooLong
            } else if !peaks.probed {
                Progress::Waiting
            } else if metered {
                Progress::Metered
            } else if peaks.no_stream {
                Progress::NoStream
            } else if (0..peaks.pieces.len()).any(|piece| peaks.todo(piece)) {
                Progress::Decoding
            } else {
                Progress::Failed
            },
            picture: peaks.picture.clone(),
            total: peaks.total,
            known_seconds: peaks.known as f64 / PER_SECOND,
            kept: peaks.kept,
        }
    }

    /// Whether the connection was found to be metered.
    pub fn metered(&self) -> bool {
        self.state().metered.is_some_and(|(metered, _)| metered)
    }

    /// The beats read from the waveform's audio around `position`: for a
    /// deck the engine has no grid for.
    pub fn beats_near(&self, id: &str, position: f64) -> Option<BeatGrid> {
        let state = self.state();
        let peaks = state.tracks.get(id)?;
        let piece = (position.max(0.0) / PIECE) as usize;
        peaks.pieces.get(piece)?.grid.filter(BeatGrid::is_usable)
    }

    /// All the bins of a track whose waveform is whole.
    pub fn whole_bins(&self, id: &str) -> Option<Vec<Bin>> {
        let state = self.state();
        state.tracks.get(id).filter(|peaks| peaks.whole).map(|peaks| peaks.bins.clone())
    }

    #[cfg(test)]
    fn decoded(&self) -> usize {
        self.state().decoded
    }

    fn kept_files(&self, id: &str) -> (PathBuf, PathBuf) {
        (self.0.dir.join(format!("{id}.bmp")), self.0.dir.join(format!("{id}.json")))
    }

    /// The pictures of tracks that are not whole yet: this run's own.
    fn part_dir(&self) -> PathBuf {
        self.0.dir.join(format!("part-{}", std::process::id()))
    }

    /// What to do next, or `None` to sleep.
    fn job(&self, state: &mut State) -> Option<Job> {
        // What the view shows stays; a few more are kept for coming back to.
        state.clock += 1;
        let clock = state.clock;
        for want in &state.wants {
            if !safe_id(&want.id) {
                continue;
            }
            match (state.tracks.get_mut(&want.id), want.length.filter(|length| *length > 0.5)) {
                (Some(peaks), _) => peaks.touched = clock,
                (None, Some(length)) => {
                    let mut peaks = Peaks::new(length);
                    peaks.touched = clock;
                    state.tracks.insert(want.id.clone(), peaks);
                }
                (None, None) => {}
            }
        }
        while state.tracks.len() > state.wants.len() + KEPT {
            let Some(oldest) = state.tracks.iter().min_by_key(|(_, peaks)| peaks.touched).map(|(id, _)| id.clone())
            else {
                break;
            };
            state.tracks.remove(&oldest);
        }
        if let Some(want) = state.wants.iter().find(|want| state.tracks.get(&want.id).is_some_and(|peaks| !peaks.probed)) {
            return Some(Job::Probe(want.id.clone()));
        }
        // A song whose file is there is read once, by the analysis: what it
        // has is taken, and it is not decoded a second time here.
        let analysis = self.0.analyser.as_ref();
        if let Some(analysis) = analysis {
            let mut reprobe = None;
            for want in &state.wants {
                let Some(peaks) = state.tracks.get(&want.id).filter(|peaks| !peaks.whole && peaks.open()) else {
                    continue;
                };
                match analysis.phase(&want.id) {
                    crate::analysis::Phase::Decoding => {
                        if analysis.live(&want.id).is_some_and(|live| live.version > peaks.ingested) {
                            return Some(Job::Ingest(want.id.clone()));
                        }
                    }
                    crate::analysis::Phase::Wave | crate::analysis::Phase::Done if !peaks.reprobed => {
                        reprobe = Some(want.id.clone());
                        break;
                    }
                    _ => {}
                }
            }
            if let Some(id) = reprobe {
                // (Once: if what it kept cannot be read, the view decodes it itself.)
                if let Some(peaks) = state.tracks.get_mut(&id) {
                    peaks.reprobed = true;
                }
                return Some(Job::Probe(id));
            }
        }
        let owned = |want: &Want| {
            analysis.is_some_and(|analysis| matches!(analysis.phase(&want.id), crate::analysis::Phase::Pending | crate::analysis::Phase::Decoding))
        };
        let open = |want: &&Want| state.tracks.get(&want.id).is_some_and(Peaks::open) && !owned(want);
        if !state.wants.iter().any(|want| open(&want)) {
            return None;
        }
        match state.metered {
            Some((true, at)) if at.elapsed() < METERED_FRESH => return None,
            Some((false, at)) if at.elapsed() < METERED_FRESH => {}
            _ => return Some(Job::AskMetered),
        }
        // Around each playhead first, then the rest, deck by deck.
        for near in [true, false] {
            for want in state.wants.iter().filter(open) {
                if let Some(piece) = state.tracks.get(&want.id).and_then(|peaks| peaks.next(want.position, near)) {
                    return Some(Job::Decode { id: want.id.clone(), piece });
                }
            }
        }
        None
    }

    fn work(&self) {
        // Pictures of a run that is gone.
        if let Ok(entries) = std::fs::read_dir(&self.0.dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(pid) = name.strip_prefix("part-")
                    && !Path::new("/proc").join(pid).exists()
                {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        loop {
            let job = {
                let mut state = self.state();
                loop {
                    if !state.open {
                        state.working = false;
                        return;
                    }
                    if let Some(job) = self.job(&mut state) {
                        break job;
                    }
                    // (Woken by a change; a metered connection is asked
                    // about again after a while.)
                    let wait = if state.metered.is_some_and(|(metered, _)| metered) { METERED_FRESH } else { Duration::from_secs(3600) };
                    state = self.0.wake.wait_timeout(state, wait).unwrap_or_else(|e| e.into_inner()).0;
                }
            };
            match job {
                Job::AskMetered => {
                    let metered = (self.0.metered)();
                    self.state().metered = Some((metered, Instant::now()));
                }
                Job::Probe(id) => self.probe(&id),
                Job::Ingest(id) => self.ingest(&id),
                Job::Decode { id, piece } => self.decode(&id, piece),
            }
        }
    }

    /// Takes a finished waveform from disk, if one is kept.
    fn probe(&self, id: &str) {
        let (picture, about) = self.kept_files(id);
        let kept = std::fs::read_to_string(&about)
            .ok()
            .and_then(|text| serde_json::from_str::<Kept>(&text).ok())
            .filter(|kept| kept.version == CACHE_VERSION && kept.per_second == PER_SECOND && kept.piece_seconds == PIECE)
            .and_then(|kept| Some((bins_of_picture(&std::fs::read(&picture).ok()?, kept.bins, kept.total)?, kept)));
        let mut state = self.state();
        let Some(peaks) = state.tracks.get_mut(id) else {
            return;
        };
        peaks.probed = true;
        if let Some((bins, kept)) = kept {
            peaks.known = bins.iter().filter(|bin| bin.known).count();
            peaks.bins = bins;
            peaks.total = kept.total;
            peaks.pieces = kept.grids.iter().map(|grid| Piece { state: PieceState::Done, grid: *grid }).collect();
            peaks.picture = Some(picture);
            (peaks.whole, peaks.kept) = (true, true);
        }
    }

    /// Takes in the bins the analysis has read so far, and draws them.
    fn ingest(&self, id: &str) {
        let Some(live) = self.0.analyser.as_ref().and_then(|analysis| analysis.live(id)) else {
            return;
        };
        let mut state = self.state();
        let Some(peaks) = state.tracks.get_mut(id) else {
            return;
        };
        peaks.known = live.bins.iter().filter(|bin| bin.known).count();
        peaks.bins = live.bins.to_vec();
        peaks.total = peaks.total.max(live.total).max(peaks.bins.len());
        peaks.ingested = live.version;
        peaks.version += 1;
        let (bins, total, version) = (peaks.bins.clone(), peaks.total, peaks.version);
        drop(state);

        let path = self.part_dir().join(format!("{id}-{version}.bmp"));
        let written = write_whole(&path, &picture(&bins, total)).map(|()| path);
        if version >= 2 {
            let _ = std::fs::remove_file(self.part_dir().join(format!("{id}-{}.bmp", version - 2)));
        }
        if let Ok(path) = written
            && let Some(peaks) = self.state().tracks.get_mut(id)
        {
            peaks.picture = Some(path);
        }
    }

    fn decode(&self, id: &str, piece: usize) {
        let Some(uri) = (self.0.resolve)(id) else {
            if let Some(peaks) = self.state().tracks.get_mut(id) {
                peaks.no_stream = true;
            }
            return;
        };
        let start = piece as f64 * PIECE;
        let result = self.0.decoder.decode(&uri, start, PIECE, beats::ANALYSIS_RATE, 1, DECODE_TIMEOUT);
        let read = result.ok().filter(|pcm| !pcm.samples.is_empty()).map(|pcm| {
            let (mut reader, mut bins) = (Reader::default(), Vec::new());
            reader.feed(&pcm.samples, pcm.channels, pcm.rate, pcm.start, &mut |index, bin| bins.push((index, bin)));
            reader.finish(&mut |index, bin| bins.push((index, bin)));
            let (mono, rate) = beats::downmix(&pcm.samples, pcm.channels, pcm.rate, beats::ANALYSIS_RATE);
            (bins, beats::analyse(&mono, rate, pcm.start, None))
        });

        let mut state = self.state();
        state.decoded += 1;
        let Some(peaks) = state.tracks.get_mut(id) else {
            return;
        };
        let Some(slot) = peaks.pieces.get(piece).copied() else {
            return;
        };
        match read {
            Some((bins, grid)) => {
                for (index, bin) in bins {
                    // (A decode never writes past its own piece.)
                    if index < ((start + PIECE) * PER_SECOND) as usize {
                        peaks.put(index, bin);
                    }
                }
                peaks.pieces[piece] = Piece { state: PieceState::Done, grid };
            }
            // Past the real end of a track that is shorter than it said.
            None if piece > 0 && peaks.pieces[..piece].iter().all(|piece| piece.state == PieceState::Done) && peaks.known < (start * PER_SECOND) as usize => {
                peaks.pieces[piece].state = PieceState::Done;
            }
            None => {
                let tries = match slot.state {
                    PieceState::Failed(tries) => tries + 1,
                    _ => 1,
                };
                peaks.pieces[piece].state = PieceState::Failed(tries);
            }
        }
        let whole = peaks.pieces.iter().all(|piece| piece.state == PieceState::Done);
        peaks.version += 1;
        peaks.total = peaks.total.max(peaks.bins.len());
        let (bins, total, version) = (peaks.bins.clone(), peaks.total, peaks.version);
        let kept = whole.then(|| Kept {
            version: CACHE_VERSION,
            per_second: PER_SECOND,
            bins: bins.len(),
            total,
            piece_seconds: PIECE,
            grids: peaks.pieces.iter().map(|piece| piece.grid).collect(),
        });
        drop(state);

        // The picture is written without the lock: the view goes on drawing.
        let file = picture(&bins, total);
        let written = match &kept {
            Some(kept) => {
                let (picture, about) = self.kept_files(id);
                write_whole(&picture, &file)
                    .and_then(|()| write_whole(&about, serde_json::to_string(kept).unwrap_or_default().as_bytes()))
                    .map(|()| picture)
            }
            None => {
                let path = self.part_dir().join(format!("{id}-{version}.bmp"));
                write_whole(&path, &file).map(|()| path)
            }
        };
        // (The view may be loading the one before; the one before that is done with.)
        if version >= 2 {
            let _ = std::fs::remove_file(self.part_dir().join(format!("{id}-{}.bmp", version - 2)));
        }
        if kept.is_some() {
            let _ = std::fs::remove_file(self.part_dir().join(format!("{id}-{}.bmp", version - 1)));
        }
        let mut state = self.state();
        if let Some(peaks) = state.tracks.get_mut(id)
            && let Ok(path) = written
        {
            peaks.picture = Some(path);
            peaks.whole = kept.is_some();
        }
    }
}

/// Keeps a whole waveform the way the view does, so it finds it next time
/// (and now): the picture, and what says how to read it. `grids`: the beats
/// of each piece of [`PIECE`] seconds.
pub fn keep(dir: &Path, id: &str, bins: &[Bin], total: usize, grids: Vec<Option<BeatGrid>>) -> std::io::Result<PathBuf> {
    if !safe_id(id) {
        return Err(std::io::Error::other("not a video id"));
    }
    let picture_path = dir.join(format!("{id}.bmp"));
    let about = Kept { version: CACHE_VERSION, per_second: PER_SECOND, bins: bins.len(), total, piece_seconds: PIECE, grids };
    write_whole(&picture_path, &picture(bins, total))?;
    write_whole(&dir.join(format!("{id}.json")), serde_json::to_string(&about).unwrap_or_default().as_bytes())?;
    Ok(picture_path)
}

/// The bins of a finished waveform on disk.
#[cfg(test)]
pub fn kept_bins(dir: &Path, id: &str) -> Option<Vec<Bin>> {
    let kept: Kept = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{id}.json"))).ok()?).ok()?;
    bins_of_picture(&std::fs::read(dir.join(format!("{id}.bmp"))).ok()?, kept.bins, kept.total)
}

/// The clearest grid read while a kept waveform was decoded.
#[cfg(test)]
pub fn kept_grid(dir: &Path, id: &str) -> Option<BeatGrid> {
    let kept: Kept = serde_json::from_str(&std::fs::read_to_string(dir.join(format!("{id}.json"))).ok()?).ok()?;
    kept.grids.into_iter().flatten().filter(BeatGrid::is_usable).max_by(|a, b| a.confidence.total_cmp(&b.confidence))
}

fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// The application's cache folder (as `main` has it).
pub fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KQ_CACHE") {
        return dir.into();
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("kinora-qml")
}

/// Whether a connection counts its data, from what NetworkManager says of
/// it: its `Metered` property (1 yes, 3 guessed yes; 0 unknown, 2 and 4 no),
/// and the primary connection's name and kind. A phone's hotspot counts even
/// when nothing marks it (an iPhone's is "iPhone de ..." / "...'s iPhone",
/// tethering over Bluetooth or a modem always is one).
pub fn metered_of(metered: u32, name: &str, kind: &str) -> bool {
    matches!(metered, 1 | 3) || name.to_lowercase().contains("iphone") || matches!(kind, "bluetooth" | "gsm" | "cdma")
}

/// What NetworkManager says over D-Bus: (`Metered`, the primary connection's name, its kind).
#[cfg(target_os = "linux")]
fn network_manager() -> Option<(u32, String, String)> {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::OwnedObjectPath;
    const NAME: &str = "org.freedesktop.NetworkManager";
    let bus = Connection::system().ok()?;
    let manager = Proxy::new(&bus, NAME, "/org/freedesktop/NetworkManager", NAME).ok()?;
    let metered: u32 = manager.get_property("Metered").ok()?;
    let primary: Option<OwnedObjectPath> = manager.get_property("PrimaryConnection").ok();
    let (name, kind) = primary
        .filter(|path| path.as_str() != "/")
        .and_then(|path| {
            let active = Proxy::new(&bus, NAME, path, "org.freedesktop.NetworkManager.Connection.Active").ok()?;
            Some((active.get_property::<String>("Id").unwrap_or_default(), active.get_property::<String>("Type").unwrap_or_default()))
        })
        .unwrap_or_default();
    Some((metered, name, kind))
}

#[cfg(not(target_os = "linux"))]
fn network_manager() -> Option<(u32, String, String)> {
    None
}

/// Whether the connection counts its data, as NetworkManager has it over
/// D-Bus (a phone's hotspot does, see [`metered_of`]). `KQ_METERED=yes|no`
/// says so instead. Not known (no NetworkManager): not metered.
pub fn connection_is_metered() -> bool {
    if let Ok(said) = std::env::var("KQ_METERED") {
        return matches!(said.as_str(), "yes" | "1" | "true");
    }
    network_manager().is_some_and(|(metered, name, kind)| metered_of(metered, &name, &kind))
}

/// Whether there is a connection at all, as NetworkManager has it (its
/// `State`: 50 and up is connected, here or further). `KQ_ONLINE=yes|no` says
/// so instead. Not known (no NetworkManager): there is one.
pub fn connection_is_up() -> bool {
    if let Ok(said) = std::env::var("KQ_ONLINE") {
        return !matches!(said.as_str(), "no" | "0" | "false");
    }
    network_state().is_none_or(up_of)
}

/// NetworkManager's states: 10 asleep, 20 disconnected, 30 disconnecting,
/// 40 connecting, 50 to 70 connected. 0 is "unknown": taken as connected.
pub fn up_of(state: u32) -> bool {
    !(10..50).contains(&state)
}

#[cfg(target_os = "linux")]
fn network_state() -> Option<u32> {
    use zbus::blocking::{Connection, Proxy};
    const NAME: &str = "org.freedesktop.NetworkManager";
    let bus = Connection::system().ok()?;
    let manager = Proxy::new(&bus, NAME, "/org/freedesktop/NetworkManager", NAME).ok()?;
    manager.get_property("State").ok()
}

#[cfg(not(target_os = "linux"))]
fn network_state() -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use kinora_core::beats::{MAX_STRETCH, match_tempo};

    use super::*;
    use crate::engine::api::Pcm;

    #[test]
    fn a_connection_is_up_unless_network_manager_says_it_is_not() {
        for down in [10, 20, 30, 40] {
            assert!(!up_of(down));
        }
        for up in [0, 50, 60, 70] {
            assert!(up_of(up));
        }
    }

    #[test]
    fn a_hotspot_counts_its_data_even_unmarked() {
        assert!(metered_of(1, "Home", "802-11-wireless") && metered_of(3, "Home", "802-11-wireless"));
        for free in [0, 2, 4] {
            assert!(!metered_of(free, "Home", "802-11-wireless"));
            assert!(!metered_of(free, "Wired connection 1", "802-3-ethernet"));
            assert!(metered_of(free, "iPhone de yessine", "802-11-wireless"));
            assert!(metered_of(free, "Sam's iPhone", "802-11-wireless"));
            assert!(metered_of(free, "Phone", "bluetooth") && metered_of(free, "Modem", "gsm"));
        }
        assert!(!metered_of(0, "", ""));
    }

    #[test]
    fn a_tone_lands_in_its_band() {
        let rate = 11025u32;
        let tone = |hz: f64| -> Vec<f32> {
            (0..rate).map(|n| (0.5 * (std::f64::consts::TAU * hz * f64::from(n) / f64::from(rate)).sin()) as f32).collect()
        };
        let read = |samples: &[f32]| {
            let (mut reader, mut bins) = (Reader::default(), Vec::new());
            reader.feed(samples, 1, rate, 0.0, &mut |index, bin| bins.push((index, bin)));
            bins
        };
        let kick = read(&tone(60.0));
        assert_eq!(kick.len(), 49, "a second is 50 bins, the last still open");
        assert_eq!(kick[10].0, 10);
        let bin = kick[30].1;
        assert!(bin.low > bin.mid && bin.mid > bin.high, "60 Hz is low");
        assert!((120..=130).contains(&bin.amp), "half scale: {}", bin.amp);
        let hat = read(&tone(4500.0))[30].1;
        assert!(hat.high > hat.mid && hat.high > hat.low, "4.5 kHz is high");
    }

    #[test]
    fn a_picture_holds_every_bin_where_the_shader_looks() {
        let total = 3000;
        let bins: Vec<Bin> = (0..2500)
            .map(|i| Bin { amp: (i % 251) as u8, low: (i % 7) as u8 * 30, mid: (i % 5) as u8 * 40, high: (i % 3) as u8 * 80, known: i % 100 != 99 })
            .collect();
        let rgb = pixels(&bins, total);
        assert_eq!(rgb.len(), ROW * (2 + 2 * 3) * 3);
        for index in [0, 1, 1023, 1024, 2047, 2048, 2498] {
            let (column, row) = pixel_of(index);
            let bands = &rgb[(row * ROW + column) * 3..][..3];
            let peak = &rgb[((row + 1) * ROW + column) * 3..][..3];
            assert_eq!(bands, [bins[index].low, bins[index].mid, bins[index].high]);
            assert_eq!(peak, [bins[index].amp, 255, 0]);
        }
        // Unknown bins, and what is not decoded yet, say so.
        let (column, row) = pixel_of(99);
        assert_eq!(rgb[((row + 1) * ROW + column) * 3 + 1], 0);
        let (column, row) = pixel_of(2700);
        assert_eq!(rgb[((row + 1) * ROW + column) * 3 + 1], 0);
        // The overview: column 512 is the loudest of bins 1500..1502.
        let loudest = bins[1500..1503].iter().map(|bin| bin.amp).max().unwrap();
        assert_eq!(rgb[(ROW + 512) * 3], loudest);
        assert_eq!(rgb[(ROW + 1000) * 3 + 1], 0, "nothing known at the end");
        // And the file gives the same bins back.
        let file = picture(&bins, total);
        let back = bins_of_picture(&file, bins.len(), total).unwrap();
        for (index, (a, b)) in bins.iter().zip(&back).enumerate() {
            if a.known {
                assert_eq!(a, b, "bin {index}");
            } else {
                assert!(!b.known);
            }
        }
    }

    const SCALE: Scale = Scale { width: 1200.0, playhead: 600.0, per_second: 96.0 };

    #[test]
    fn a_lane_puts_its_position_under_the_playhead_in_heard_time() {
        let lane = Lane { position: 83.25, rate: 0.96 };
        assert_eq!(lane.x_of(&SCALE, 83.25), 600.0);
        // A second of a track played 4 % slower takes longer, so more pixels.
        assert!((lane.x_of(&SCALE, 84.25) - (600.0 + 96.0 / 0.96)).abs() < 1e-9);
        assert!((lane.at(&SCALE, lane.x_of(&SCALE, 91.5)) - 91.5).abs() < 1e-9);
        let uniforms = lane.uniforms(&SCALE, Some(&BeatGrid { bpm: 124.0, anchor: 0.1, confidence: 0.9 }));
        // The bin under the playhead is the position's.
        let under = uniforms.bin + uniforms.bin_rest + 600.0 * uniforms.bins_per_pixel;
        assert!((under - 83.25 * PER_SECOND).abs() < 1e-6);
        assert!((0.0..1.0).contains(&uniforms.bin_rest) && uniforms.bin.fract() == 0.0);
        // Every beat line is on a beat of the grid.
        for near in [0.0, 300.0, 600.0, 1199.0] {
            let x = uniforms.beat_line_near(near).unwrap();
            let beats = (lane.at(&SCALE, x) - 0.1) / (60.0 / 124.0);
            assert!((beats - beats.round()).abs() < 1e-6, "{beats}");
            assert!((x - near).abs() <= 0.5 / uniforms.beats_per_pixel + 1e-9);
        }
        assert_eq!(lane.uniforms(&SCALE, None).beats_per_pixel, 0.0);
    }

    /// The whole point of the view: what the two lanes show between their
    /// beats is the distance the engine measures and acts on.
    #[test]
    fn the_drawn_beat_offset_is_the_engines_beat_error() {
        let mut checked = 0;
        // Outgoing BPM and rate (a track still stretched from its own fade
        // in), incoming BPM: matched 1:1, at the double, at the half.
        for (bpm_out, rate_out, bpm_in) in [
            (120.0, 1.0, 124.0),
            (120.0, 1.0, 116.3),
            (128.0, 0.97, 126.0),
            (124.0, 1.02, 62.5),
            (87.0, 1.0, 172.0),
            (140.0, 1.0, 139.2),
        ] {
            let matched = match_tempo(bpm_out, rate_out, bpm_in, MAX_STRETCH).unwrap();
            for step in 0..400 {
                let step = f64::from(step);
                let outgoing = BeatGrid { bpm: bpm_out, anchor: 170.31 + step * 0.0137, confidence: 0.8 };
                let incoming = BeatGrid { bpm: bpm_in, anchor: 0.12 + step * 0.0071, confidence: 0.8 };
                let (position_out, position_in) = (181.0 + step * 0.211, 3.0 + step * 0.173);
                let error = matched.error(&outgoing, position_out, &incoming, position_in);
                // Away from the half beat, where "early" turns into "late".
                if error.abs() > matched.beat() * 0.45 {
                    continue;
                }
                for scale in [SCALE, Scale { width: 620.0, playhead: 310.0, per_second: 61.0 }] {
                    let out = Lane { position: position_out, rate: rate_out }.uniforms(&scale, Some(&outgoing));
                    let inc = Lane { position: position_in, rate: matched.rate }.uniforms(&scale, Some(&incoming));
                    let drawn = drawn_offset(&scale, &out, &inc).unwrap();
                    // Matched at half or double time, the denser lane has a
                    // line between the matched ones: within a quarter of a
                    // beat the nearest line is the matched one.
                    let finer = matched.beat() / if matched.multiple == 1.0 { 1.0 } else { 2.0 };
                    if error.abs() < finer * 0.45 {
                        assert!(
                            (drawn - error).abs() < 1e-7,
                            "{bpm_out} x{rate_out} to {bpm_in}: drawn {drawn}, the engine says {error}"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 3000, "{checked}");
    }

    #[test]
    fn matched_decks_draw_their_beats_at_the_same_pixels() {
        // 124 BPM slowed to a 120 BPM track, let go on the beat.
        let (outgoing, incoming) = (
            BeatGrid { bpm: 120.0, anchor: 0.0, confidence: 0.9 },
            BeatGrid { bpm: 124.0, anchor: 8.02, confidence: 0.9 },
        );
        let matched = match_tempo(120.0, 1.0, 124.0, MAX_STRETCH).unwrap();
        for tick in 0..300 {
            let heard = f64::from(tick) * 0.02;
            let out = Lane { position: 90.0 + heard, rate: 1.0 };
            let inc = Lane { position: 8.02 + heard * matched.rate, rate: matched.rate };
            assert!(matched.error(&outgoing, out.position, &incoming, inc.position).abs() < 1e-9);
            let (a, b) = (out.uniforms(&SCALE, Some(&outgoing)), inc.uniforms(&SCALE, Some(&incoming)));
            for near in [40.0, 600.0, 1100.0] {
                let x = a.beat_line_near(near).unwrap();
                assert!((b.beat_line_near(x).unwrap() - x).abs() < 1e-6, "lines apart at {near}");
            }
        }
        // Unmatched (120 against 96 BPM at their own tempos) they drift apart.
        let slow = BeatGrid { bpm: 96.0, anchor: 0.0, confidence: 0.9 };
        let apart = (0..40)
            .map(|tick| {
                let heard = f64::from(tick) * 0.1;
                let a = Lane { position: 90.0 + heard, rate: 1.0 }.uniforms(&SCALE, Some(&outgoing));
                let b = Lane { position: heard, rate: 1.0 }.uniforms(&SCALE, Some(&slow));
                drawn_offset(&SCALE, &a, &b).unwrap().abs()
            })
            .fold(0.0, f64::max);
        assert!(apart > 0.2, "{apart}");
    }

    #[test]
    fn a_playhead_glides_between_readings_and_jumps_on_a_seek() {
        // Readings every 20 ms (late by up to 4 ms), frames every 16.7 ms.
        let rate = 0.9677;
        let truth = |t: f64| 50.0 + t * rate;
        let (mut glide, mut last, mut worst_step, mut worst_off) = (Glide::default(), 0.0, 0.0f64, 0.0f64);
        let frame = 1.0 / 60.0;
        for n in 0..600 {
            let t = f64::from(n) * frame;
            let tick = (t / 0.02).floor() * 0.02;
            let read = truth(tick - 0.004 * ((n * 7 % 5) as f64 / 4.0));
            let shown = glide.step(read, true, rate, frame);
            if n > 0 {
                worst_step = worst_step.max((shown - last - rate * frame).abs());
            }
            if n > 120 {
                worst_off = worst_off.max((shown - truth(t)).abs());
            }
            last = shown;
        }
        // Never more than a tenth of a frame's travel off an even pace...
        assert!(worst_step < rate * frame * 0.1, "{worst_step}");
        // ...and within a reading's age of the truth.
        assert!(worst_off < 0.03, "{worst_off}");
        // A seek is taken at once, and so is a pause.
        assert_eq!(glide.step(120.0, true, rate, frame), 120.0);
        assert_eq!(glide.step(120.4, false, rate, frame), 120.4);
        assert_eq!(glide.step(120.4, false, rate, frame), 120.4);
    }

    // ---- The background decode ----

    /// A kick at 120 BPM under a tone, of any length.
    struct Clicks {
        calls: Mutex<Vec<(String, f64)>>,
        at_once: AtomicUsize,
        most_at_once: AtomicUsize,
        length: f64,
    }

    impl Clicks {
        fn new(length: f64) -> Arc<Self> {
            Arc::new(Self { calls: Mutex::default(), at_once: AtomicUsize::new(0), most_at_once: AtomicUsize::new(0), length })
        }
    }

    impl Decoder for Clicks {
        fn decode(&self, uri: &str, start: f64, seconds: f64, rate: u32, channels: usize, _timeout: Duration) -> Result<Pcm, String> {
            let now = self.at_once.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_at_once.fetch_max(now, Ordering::SeqCst);
            self.calls.lock().unwrap().push((uri.to_owned(), start));
            std::thread::sleep(Duration::from_millis(15));
            self.at_once.fetch_sub(1, Ordering::SeqCst);
            let seconds = seconds.min(self.length - start);
            if seconds <= 0.0 {
                return Err("nothing decoded".into());
            }
            let samples = (0..(seconds * f64::from(rate)) as usize)
                .map(|i| {
                    let t = start + i as f64 / f64::from(rate);
                    let since = t.rem_euclid(0.5);
                    ((-since * 40.0).exp() * (std::f64::consts::TAU * 70.0 * since).sin() * 0.8) as f32
                })
                .collect();
            Ok(Pcm { samples, rate, channels, start })
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-waveform-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn waveforms(dir: &Path, decoder: Arc<Clicks>, metered: Arc<AtomicBool>) -> Waveforms {
        Waveforms::new(
            dir.to_owned(),
            decoder,
            Box::new(|id| (id != "nostream").then(|| format!("uri:{id}"))),
            move || metered.load(Ordering::SeqCst),
        )
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < until, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn want(id: &str, length: f64, position: f64) -> Want {
        Want { id: id.to_owned(), length: Some(length), position }
    }

    #[test]
    fn tracks_are_decoded_around_the_playheads_first_and_kept() {
        let dir = scratch("order");
        let decoder = Clicks::new(200.0);
        let waves = waveforms(&dir, decoder.clone(), Arc::default());
        waves.want(&[want("live", 200.0, 95.0), want("next", 200.0, 0.0)]);
        std::thread::sleep(Duration::from_millis(60));
        assert!(decoder.calls.lock().unwrap().is_empty(), "nothing happens while the view is closed");
        assert_eq!(waves.look("live"), Look::default());

        waves.set_open(true);
        wait("both whole", || waves.look("live").progress == Progress::Whole && waves.look("next").progress == Progress::Whole);
        let calls = decoder.calls.lock().unwrap().clone();
        let order: Vec<(&str, f64)> = calls.iter().map(|(uri, start)| (uri.as_str(), *start)).collect();
        // Under the playing deck's playhead, under the next deck's, then
        // onwards from the playhead, around to the start, then the other.
        assert_eq!(
            order,
            [
                ("uri:live", 90.0), ("uri:next", 0.0),
                ("uri:live", 120.0), ("uri:live", 150.0), ("uri:live", 180.0), ("uri:live", 0.0), ("uri:live", 30.0), ("uri:live", 60.0),
                ("uri:next", 30.0), ("uri:next", 60.0), ("uri:next", 90.0), ("uri:next", 120.0), ("uri:next", 150.0), ("uri:next", 180.0),
            ]
        );
        assert_eq!(decoder.most_at_once.load(Ordering::SeqCst), 1, "one decode at a time");
        let look = waves.look("live");
        assert!((look.known_seconds - 200.0).abs() < 0.1, "{}", look.known_seconds);
        assert_eq!(look.total, 10_000);
        assert!(!look.kept);
        assert_eq!(look.picture, Some(dir.join("live.bmp")));
        let grid = waves.beats_near("live", 95.0).expect("the beats of the waveform's audio");
        assert!((grid.bpm - 120.0).abs() < 1.0, "{}", grid.bpm);
        assert!(!dir.join(format!("part-{}", std::process::id())).join("live-1.bmp").exists(), "no leftovers");

        // Another run: from disk, with nothing decoded.
        let again = Clicks::new(200.0);
        let waves = waveforms(&dir, again.clone(), Arc::default());
        waves.set_open(true);
        waves.want(&[want("live", 200.0, 10.0)]);
        wait("kept", || waves.look("live").progress == Progress::Whole);
        assert!(waves.look("live").kept);
        assert!((waves.look("live").known_seconds - 200.0).abs() < 0.1);
        assert!(waves.beats_near("live", 95.0).is_some());
        assert!(again.calls.lock().unwrap().is_empty(), "a replay costs no data");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// [`Clicks`] that stops at 90 s until it is let go.
    struct Gated {
        inner: Arc<Clicks>,
        open: Arc<AtomicBool>,
    }

    impl Decoder for Gated {
        fn decode(&self, uri: &str, start: f64, seconds: f64, rate: u32, channels: usize, timeout: Duration) -> Result<Pcm, String> {
            while start >= 90.0 && !self.open.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.inner.decode(uri, start, seconds, rate, channels, timeout)
        }
    }

    #[test]
    fn a_song_the_analysis_reads_is_drawn_as_it_comes_and_decoded_only_once() {
        use crate::analysis::{Analyser, Dirs};
        let dir = scratch("analysis");
        let clicks = Clicks::new(200.0);
        let gate = Arc::new(AtomicBool::new(false));
        let decoder = Arc::new(Gated { inner: clicks.clone(), open: gate.clone() });
        let analyser = Analyser::new(Dirs::under(&dir), decoder.clone());
        let waves = Waveforms::with_analyser(
            dir.join("waveforms"),
            decoder,
            Box::new(|id| Some(format!("stream:{id}"))),
            || false,
            Some(analyser.clone()),
        );
        waves.set_open(true);
        waves.want(&[want("song", 200.0, 0.0)]);
        // The file is on its way: the view waits for it, and reads nothing itself.
        analyser.expect("song");
        wait("it looked", || waves.look("song").progress == Progress::Decoding);
        std::thread::sleep(Duration::from_millis(120));
        assert!(clicks.calls.lock().unwrap().is_empty(), "the view does not decode a song that is being fetched");

        analyser.submit("song", Path::new("/file/song.opus"), Some(200.0), true);
        wait("the first bins are drawn", || waves.look("song").known_seconds > 20.0 && waves.look("song").picture.is_some());
        let partial = waves.look("song");
        assert_eq!(partial.progress, Progress::Decoding);
        assert!(partial.picture.is_some() && partial.known_seconds < 150.0, "{partial:?}");

        gate.store(true, Ordering::SeqCst);
        wait("whole", || waves.look("song").progress == Progress::Whole);
        let look = waves.look("song");
        assert!(look.kept && (look.known_seconds - 200.0).abs() < 0.1, "{look:?}");
        assert!(waves.beats_near("song", 95.0).is_some());
        let calls = clicks.calls.lock().unwrap().clone();
        assert!(calls.iter().all(|(uri, _)| uri == "/file/song.opus"), "only the analysis read it: {calls:?}");
        let starts: Vec<f64> = calls.iter().map(|(_, start)| *start).collect();
        assert_eq!(starts, [0.0, 30.0, 60.0, 90.0, 120.0, 150.0, 180.0], "once through");
        // A song the analysis could not read is decoded by the view after all.
        analyser.expect("other");
        waves.want(&[want("other", 100.0, 0.0)]);
        std::thread::sleep(Duration::from_millis(60));
        assert!(clicks.calls.lock().unwrap().iter().all(|(uri, _)| uri != "stream:other"));
        analyser.abandon("other");
        wait("the old way", || waves.look("other").progress == Progress::Whole);
        assert!(clicks.calls.lock().unwrap().iter().any(|(uri, _)| uri == "stream:other"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_view_stops_the_decoding() {
        let dir = scratch("close");
        let decoder = Clicks::new(600.0);
        let waves = waveforms(&dir, decoder.clone(), Arc::default());
        waves.set_open(true);
        waves.want(&[want("long", 600.0, 0.0)]);
        wait("a start", || waves.decoded() >= 2);
        assert_eq!(waves.look("long").progress, Progress::Decoding);
        assert!(waves.look("long").picture.is_some(), "what is there is shown");
        waves.set_open(false);
        wait("the worker ends", || !waves.state().working);
        let done = decoder.calls.lock().unwrap().len();
        assert!(done < 20, "{done}");
        std::thread::sleep(Duration::from_millis(80));
        assert_eq!(decoder.calls.lock().unwrap().len(), done);
        assert!(!dir.join("long.bmp").exists(), "only finished tracks are kept");
        // Open again: it goes on where it was.
        waves.set_open(true);
        wait("whole", || waves.look("long").progress == Progress::Whole);
        assert_eq!(decoder.calls.lock().unwrap().len(), 20, "no piece twice");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_decoded_on_a_metered_connection() {
        let dir = scratch("metered");
        let decoder = Clicks::new(100.0);
        let metered = Arc::new(AtomicBool::new(true));
        let waves = waveforms(&dir, decoder.clone(), metered.clone());
        waves.set_open(true);
        waves.want(&[want("track", 100.0, 0.0)]);
        wait("it knows", || waves.look("track").progress == Progress::Metered);
        std::thread::sleep(Duration::from_millis(80));
        assert!(waves.metered());
        assert!(decoder.calls.lock().unwrap().is_empty());
        assert_eq!(waves.look("track").picture, None);
        // Back on a connection that does not count: asked again on opening.
        metered.store(false, Ordering::SeqCst);
        waves.set_open(false);
        wait("the worker ends", || !waves.state().working);
        waves.set_open(true);
        wait("whole", || waves.look("track").progress == Progress::Whole);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_track_without_a_stream_or_shorter_than_it_says_is_handled() {
        let dir = scratch("odd");
        let decoder = Clicks::new(70.0);
        let waves = waveforms(&dir, decoder.clone(), Arc::default());
        waves.set_open(true);
        waves.want(&[want("nostream", 100.0, 0.0), want("short", 130.0, 0.0), want("../evil", 50.0, 0.0), want("endless", 9000.0, 0.0)]);
        wait("the short one", || waves.look("short").progress == Progress::Whole);
        assert_eq!(waves.look("nostream").progress, Progress::NoStream);
        assert_eq!(waves.look("endless").progress, Progress::TooLong);
        assert_eq!(waves.look("../evil"), Look::default());
        assert!((waves.look("short").known_seconds - 70.0).abs() < 0.1);
        assert!(decoder.calls.lock().unwrap().iter().all(|(uri, _)| uri == "uri:short"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
