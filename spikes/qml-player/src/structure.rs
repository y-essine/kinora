//! Bars, phrases and sections of a track, read from its waveform's bins.
//!
//! No audio is decoded here and nothing is transformed: a track is already a
//! few thousand bins with the level of three bands, so each step is one pass:
//!
//! 1. the tempo is refined over the whole track (the grid comes from its start);
//! 2. the levels are averaged per beat, and the bar start is the one of the
//!    four beats where the music changes most often;
//! 3. the bars are cut into sections that start on phrases where they can
//!    (see [`phrases`]), which also says where phrases start and how long
//!    they are;
//! 4. the sections are named by their energy against the rest of the track.
//!    What is unclear gets no name.

use std::path::{Path, PathBuf};

use kinora_core::beats::BeatGrid;
use serde::{Deserialize, Serialize};

use crate::waveform::{Bin, PER_SECOND};

const VERSION: u32 = 10;
const BEATS_PER_BAR: usize = 4;
/// Less than this share of the track known: it is not analysed.
const KNOWN_SHARE: f64 = 0.9;
/// How far the whole track may correct the grid's tempo, in steps of `TEMPO_STEP`.
const TEMPO_STEPS: i32 = 20;
const TEMPO_STEP: f64 = 0.0002;
/// A corrected tempo has to line the onsets up this much better.
const TEMPO_GAIN: f64 = 1.03;
/// The grid's tempo may be a third off (a 2:3 mistake): those tempos win
/// when they line the onsets up this much better.
const THIRDS_GAIN: f64 = 1.2;
const LOWEST_BPM: f64 = 60.0;
const HIGHEST_BPM: f64 = 200.0;
const PHASE_BUCKETS: usize = 24;
/// The best bar start has to beat the second by this share to count as known.
const BAR_MARGIN: f64 = 0.15;
/// The kick-and-backbeat reading of the bar start counts when its best beat
/// beats the second by this much (in units of the average hit).
const ACCENT_MARGIN: f64 = 0.1;
/// Onset envelopes are kept at this rate.
const ACCENT_RATE: f64 = 200.0;
/// How far the fine tempo search reaches each side, as a share of the beat.
const LOCK_REACH: f64 = 0.0015;
/// Its steps.
const LOCK_STEPS: i32 = 30;
/// Phase bins of a beat when the hits are folded onto it.
const FOLD_BINS: usize = 96;
/// A whole (or half) tempo is kept when it lines the hits up at least this
/// well against the best tempo found (most dance music is made at one).
const ROUND_KEEPS: f64 = 0.985;
/// The folded hits must stand out this much (peak over mean) to be trusted.
const LOCK_SHARP: f64 = 1.6;
/// How far from a beat its hits count, as a share of the beat.
const ACCENT_REACH: f64 = 0.08;
/// Bars compared on each side of a possible section change.
const CHANGE_REACH: usize = 4;
/// The smallest change of level that can start a section.
const LEAST_CHANGE: f64 = 0.05;
const SHORTEST_SECTION: usize = 4;
/// What one more section costs, in squared units of the bars' levels (each
/// about 0 to 1, weighted as in [`Level::weighed`]): a section has to explain
/// that much more of the track than leaving its bars with their neighbours.
const SECTION_COST: f64 = 0.4;
/// What it costs more, in [`SECTION_COST`]s, to start a section off a phrase:
/// on the four-bar line in the middle of one (half a phrase is common), on
/// another even bar, on an odd one (a fill, almost never a new part).
const HALF_PHRASE: f64 = 0.3;
const OFF_FOUR: f64 = 3.0;
const ODD_BAR: f64 = 4.0;
/// Phrases are counted from the first bar with music when that cuts the
/// track about as well as the best count (its cost within this of it).
const FIRST_BAR_KEEPS: f64 = 1.01;
/// A bar has music from this share of the loudest bar's energy.
const MUSIC_FROM: f64 = 0.2;
/// Phrases are sixteen bars when this share of the sections that start on
/// an eight-bar line start on every other one, and at least this many do.
const LONG_PHRASE_SHARE: f64 = 0.75;
const LONG_PHRASE_LEAST: usize = 4;
/// Where a part stands between the track's quiet (0) and loud (1) bars.
const DROP_ENERGY: f64 = 0.6;
const DROP_BASS: f64 = 0.7;
const BREAK_ENERGY: f64 = 0.35;
const BREAK_BASS: f64 = 0.45;
/// Below this spread between quiet and loud bars, nothing is called a drop or a break.
const LEAST_CONTRAST: f64 = 0.1;
/// An intro or an outro is at most this many bars and this share of the track.
const LONGEST_EDGE_BARS: usize = 32;
const LONGEST_EDGE_SHARE: f64 = 0.3;
/// A part longer than this share of the track is the song itself, not a drop.
const LONGEST_DROP_SHARE: f64 = 0.6;
const BUILD_RISE: f64 = 1.08;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Intro,
    Build,
    Drop,
    Break,
    Outro,
    /// A part with no clear role: it is not labelled.
    Groove,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Structure {
    version: u32,
    /// The tempo over the whole track.
    pub bpm: f64,
    /// The time of one bar's first beat.
    pub downbeat: f64,
    /// The bar start stood out from the other three beats.
    pub bars_sure: bool,
    pub phrase_bars: u32,
    /// Where one phrase starts (a bar start; the track's phrases are counted
    /// from it both ways). Phrases need not start with the track's first bar.
    #[serde(default)]
    pub phrase_from: f64,
    pub sections: Vec<Section>,
    /// How much of the track's onsets fall on its beats over the whole
    /// track (0 to 1; evenly spread onsets give about 0.08): how far its
    /// grid can be trusted for a beat-matched mix.
    #[serde(default)]
    pub steady: f64,
    /// Where the track first gets going in full (its first drop or main
    /// groove), on a four-bar line; the track's first bar when it starts so.
    /// `None`: too even to tell.
    #[serde(default)]
    pub drop: Option<f64>,
    /// Where the track last falls from full to less (its outro or its last
    /// breakdown), on a four-bar line: where a mix wants the next track's drop.
    /// `None`: full to its end, or too even to tell.
    #[serde(default)]
    pub exit: Option<f64>,
    /// How loud the whole track is, in LUFS (EBU R128 integrated loudness).
    #[serde(default)]
    pub loudness: Option<f64>,
    /// Its key, and how far it stood above the runner-up (see [`crate::key::of`]).
    #[serde(default)]
    pub key: Option<(crate::key::Key, f64)>,
    /// How likely it is that someone sings in each bar (0 to 1; see
    /// [`crate::vocal`]), the first of them starting at [`Self::vocal_from`].
    /// Empty: not known.
    #[serde(default)]
    pub vocal: Vec<f32>,
    /// Where the first bar of [`Self::vocal`] starts: the bars as the
    /// analysis found them (marking bar 1 by ear moves `downbeat`, not this).
    #[serde(default)]
    pub vocal_from: f64,
    /// How loud each bar is, in dB from the track's loud bars (its 90th
    /// percentile is 0), the first bar starting at `downbeat` modulo a bar:
    /// what a mix keeps level by (see `engine::api::Levels`). Empty: not known.
    #[serde(default)]
    pub levels: Vec<f32>,
}

impl Structure {
    /// Kept for a track that has no structure to find, so that it is not
    /// read again: no tempo, nothing steady.
    pub fn none() -> Self {
        Self { version: VERSION, bpm: 0.0, downbeat: 0.0, bars_sure: false, phrase_bars: 0, phrase_from: 0.0, sections: Vec::new(), steady: 0.0, drop: None, exit: None, loudness: None, key: None, vocal: Vec::new(), vocal_from: 0.0, levels: Vec::new() }
    }

    /// Seconds from one beat to the next.
    pub fn beat(&self) -> f64 {
        60.0 / self.bpm
    }

    /// Seconds from one bar to the next.
    pub fn bar(&self) -> f64 {
        self.beat() * BEATS_PER_BAR as f64
    }

    /// Where the outro starts, when one was found.
    pub fn outro(&self) -> Option<f64> {
        self.sections.iter().rev().find(|section| section.kind == Kind::Outro).map(|section| section.start)
    }

    /// Where the last build or breakdown ends and the track goes on (a bar
    /// start): the tension a drop swap resolves with another track's drop.
    pub fn build_end(&self) -> Option<f64> {
        let (_, before) = self.sections.split_last()?;
        before.iter().rev().find(|section| matches!(section.kind, Kind::Build | Kind::Break)).map(|section| section.end)
    }

    /// Listens for singing in the track's audio (mono `pcm` at `rate`), bar
    /// by bar on its own bars. Nothing is kept for a track without a tempo.
    pub fn hear_vocals(&mut self, pcm: &[f32], rate: u32) {
        if !(self.bpm.is_finite() && self.bpm > 1.0) {
            return;
        }
        let Some(curve) = crate::vocal::curve(pcm, rate) else {
            return;
        };
        let (bar, seconds) = (self.bar(), pcm.len() as f64 / f64::from(rate.max(1)));
        self.vocal_from = self.downbeat.rem_euclid(bar);
        let bars = ((seconds - self.vocal_from) / bar).floor().max(0.0) as usize;
        self.vocal = crate::vocal::per_bar(&curve, self.vocal_from, bar, bars);
    }

    /// The stretches of the track in which someone sings (start and end, in
    /// seconds), whole bars each.
    pub fn sung(&self) -> Vec<(f64, f64)> {
        let bar = self.bar();
        let mut parts: Vec<(f64, f64)> = Vec::new();
        for (index, _) in crate::vocal::sung(&self.vocal).into_iter().enumerate().filter(|(_, sung)| *sung) {
            let (start, end) = (self.vocal_from + index as f64 * bar, self.vocal_from + (index + 1) as f64 * bar);
            match parts.last_mut() {
                Some(last) if (last.1 - start).abs() < bar / 2.0 => last.1 = end,
                _ => parts.push((start, end)),
            }
        }
        parts
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Level {
    low: f64,
    mid: f64,
    high: f64,
    /// How much the bass hits rather than holds: drums in, drums out.
    punch: f64,
}

impl Level {
    fn energy(self) -> f64 {
        0.35 * self.low + 0.2 * self.mid + 0.15 * self.high + 0.3 * self.punch
    }

    fn change(self, other: Level) -> f64 {
        1.5 * (self.low - other.low).abs()
            + (self.mid - other.mid).abs()
            + (self.high - other.high).abs()
            + 1.5 * (self.punch - other.punch).abs()
    }

    /// The four levels as [`Self::change`] weighs them.
    fn weighed(self) -> [f64; 4] {
        [1.5 * self.low, self.mid, self.high, 1.5 * self.punch]
    }

    fn plus(self, other: Level) -> Level {
        Level { low: self.low + other.low, mid: self.mid + other.mid, high: self.high + other.high, punch: self.punch + other.punch }
    }

    fn minus(self, other: Level) -> Level {
        Level { low: self.low - other.low, mid: self.mid - other.mid, high: self.high - other.high, punch: self.punch - other.punch }
    }

    fn over(self, count: f64) -> Level {
        Level { low: self.low / count, mid: self.mid / count, high: self.high / count, punch: self.punch / count }
    }
}

struct Beat {
    at: f64,
    level: Level,
    hit: f64,
}

/// Where the kick and the claps or snare hit, from the decoded audio (the
/// waveform's bands are too coarse to tell a clap from a hi-hat): beat one
/// has the kick, two and four the backbeat.
pub struct Accents {
    kick: Vec<f32>,
    clap: Vec<f32>,
    /// Values per second (the hop is a whole number of samples).
    per_second: f64,
}

impl Accents {
    /// From mono samples at `rate`.
    pub fn from_pcm(pcm: &[f32], rate: u32) -> Self {
        let rate = f64::from(rate);
        let hop = (rate / ACCENT_RATE).round().max(1.0) as usize;
        Self {
            kick: onsets(pcm, rate, hop, 30.0, 120.0),
            clap: onsets(pcm, rate, hop, 1200.0, 4000.0),
            per_second: rate / hop as f64,
        }
    }

    /// `values` folded onto a beat of `period` seconds: how much falls in
    /// each of [`FOLD_BINS`] phases.
    fn fold(&self, values: &[f32], period: f64) -> [f64; FOLD_BINS] {
        let mut bins = [0.0; FOLD_BINS];
        let step = 1.0 / (self.per_second * period);
        for (index, value) in values.iter().enumerate() {
            let phase = (index as f64 * step).fract();
            bins[((phase * FOLD_BINS as f64) as usize).min(FOLD_BINS - 1)] += f64::from(*value);
        }
        bins
    }

    /// The kick and claps folded onto `period`: how sharply they line up
    /// (the best three neighbouring phases over the mean) and where (seconds
    /// into the beat, between bins).
    fn line_up(&self, period: f64) -> (f64, f64) {
        let (kick, clap) = (self.fold(&self.kick, period), self.fold(&self.clap, period));
        let both: Vec<f64> = kick.iter().zip(&clap).map(|(k, c)| k + c).collect();
        let mean = both.iter().sum::<f64>() / FOLD_BINS as f64;
        let at = |bin: isize| both[bin.rem_euclid(FOLD_BINS as isize) as usize];
        let (peak, value) = (0..FOLD_BINS as isize)
            .map(|bin| (bin, at(bin - 1) + at(bin) + at(bin + 1)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, 0.0));
        // (A parabola through the peak and its neighbours.)
        let (left, centre, right) = (at(peak - 1), at(peak), at(peak + 1));
        let bend = left - 2.0 * centre + right;
        let shift = if bend < 0.0 { (0.5 * (left - right) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        let phase = (peak as f64 + 0.5 + shift) / FOLD_BINS as f64;
        (value / (3.0 * mean).max(1e-12), phase.rem_euclid(1.0) * period)
    }

    /// The beat, finer than the waveform can tell: the tempo near `period`
    /// that lines the kick and claps up best (a whole or half BPM when that
    /// does about as well), and where they fall. `None`: they do not line up
    /// clearly enough to say.
    fn lock(&self, period: f64) -> Option<(f64, f64)> {
        let mut best = (0.0, period);
        for step in -LOCK_STEPS..=LOCK_STEPS {
            let candidate = period * (1.0 + f64::from(step) * LOCK_REACH / f64::from(LOCK_STEPS));
            let (sharp, _) = self.line_up(candidate);
            if sharp > best.0 {
                best = (sharp, candidate);
            }
        }
        if best.0 < LOCK_SHARP {
            return None;
        }
        let bpm = 60.0 / best.1;
        let reach = bpm * LOCK_REACH;
        let rounded = [bpm.round(), (bpm * 2.0).round() / 2.0]
            .into_iter()
            .filter(|round| (round - bpm).abs() <= reach)
            .map(|round| (self.line_up(60.0 / round).0, 60.0 / round))
            .find(|(sharp, _)| *sharp >= best.0 * ROUND_KEEPS);
        let period = rounded.map_or(best.1, |(_, period)| period);
        let (_, anchor) = self.line_up(period);
        Some((period, anchor.rem_euclid(period)))
    }

    /// The onsets within `reach` seconds of a beat at `at` seconds, added up
    /// (the beat grid can sit a little either side of the hits).
    fn near(&self, values: &[f32], at: f64, reach: f64) -> f64 {
        let from = ((at - reach) * self.per_second).max(0.0).round() as usize;
        let to = (((at + reach) * self.per_second).round() as usize + 1).min(values.len());
        values.get(from..to).map_or(0.0, |part| part.iter().map(|value| f64::from(*value)).sum())
    }

    /// Which of four beats looks most like beat one, and by how much (in
    /// units of the average hit) it beats the next best.
    fn bar_start(&self, beats: &[Beat]) -> (usize, f64) {
        let (mut kick, mut clap) = ([0.0; BEATS_PER_BAR], [0.0; BEATS_PER_BAR]);
        let reach = beats.get(1).zip(beats.first()).map_or(0.04, |(next, first)| (next.at - first.at) * ACCENT_REACH);
        for (index, beat) in beats.iter().enumerate() {
            kick[index % BEATS_PER_BAR] += self.near(&self.kick, beat.at, reach);
            clap[index % BEATS_PER_BAR] += self.near(&self.clap, beat.at, reach);
        }
        let unit = |values: &mut [f64; BEATS_PER_BAR]| {
            let mean = values.iter().sum::<f64>() / BEATS_PER_BAR as f64;
            values.iter_mut().for_each(|value| *value /= mean.max(1e-9));
        };
        unit(&mut kick);
        unit(&mut clap);
        let score: Vec<f64> = (0..BEATS_PER_BAR)
            .map(|k| kick[k] - 1.0 + clap[(k + 1) % 4] + clap[(k + 3) % 4] - clap[k] - clap[(k + 2) % 4])
            .collect();
        let best = (0..BEATS_PER_BAR).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
        let second = (0..BEATS_PER_BAR).filter(|k| *k != best).map(|k| score[k]).fold(f64::MIN, f64::max);
        (best, score[best] - second)
    }
}

/// How much a band of `pcm` rises every `hop` samples: band passed by two
/// high passes at `low` and two low passes at `high` (fourth order each
/// side), its energy smoothed over about ten milliseconds, in log units.
fn onsets(pcm: &[f32], rate: f64, hop: usize, low: f64, high: f64) -> Vec<f32> {
    let mut stages = [Biquad::new(rate, low, true), Biquad::new(rate, low, true), Biquad::new(rate, high, false), Biquad::new(rate, high, false)];
    let smooth = 1.0 - (-1.0 / (0.01 * rate)).exp();
    let (mut energy, mut last) = (0.0f64, 0.0f64);
    let mut out = Vec::with_capacity(pcm.len() / hop + 1);
    for (index, &x) in pcm.iter().enumerate() {
        let y = stages.iter_mut().fold(f64::from(x), |y, stage| stage.run(y));
        energy += smooth * (y * y - energy);
        if (index + 1) % hop == 0 {
            let level = (1.0 + 100.0 * energy.sqrt()).ln();
            out.push((level - last).max(0.0) as f32);
            last = level;
        }
    }
    out
}

/// A Butterworth (Q = 1/sqrt 2) second-order high or low pass.
struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Biquad {
    fn new(rate: f64, hz: f64, high: bool) -> Self {
        let w = std::f64::consts::TAU * hz / rate;
        let alpha = w.sin() / std::f64::consts::SQRT_2;
        let cos = w.cos();
        let a0 = 1.0 + alpha;
        let b = if high { [(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0] } else { [(1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0] };
        Self { b: b.map(|b| b / a0), a: [-2.0 * cos / a0, (1.0 - alpha) / a0], x: [0.0; 2], y: [0.0; 2] }
    }

    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

struct Bar {
    at: f64,
    level: Level,
}

/// How loud each bar is (see [`Structure::levels`]), from the bins: their
/// three bands back to RMS (see `waveform::Reader`), weighted roughly as the
/// ear hears them (bass less, highs more, as K-weighting does), per bar
/// from the first bar start in the track, in dB from the 90th percentile.
fn bar_levels(bins: &[Bin], downbeat: f64, bar: f64) -> Vec<f32> {
    if !(bar.is_finite() && bar > 0.1) {
        return Vec::new();
    }
    let rms = |value: u8, gain: f64| (f64::from(value) / 255.0).powf(1.0 / 0.6) / gain;
    let power = |bin: &Bin| {
        let (low, mid, high) = (rms(bin.low, 2.2), rms(bin.mid, 2.0), rms(bin.high, 2.6));
        0.5 * low * low + mid * mid + 1.4 * high * high
    };
    let first = downbeat.rem_euclid(bar);
    let mut db = Vec::new();
    let mut start = first;
    while ((start + bar) * PER_SECOND) as usize <= bins.len() {
        let span = &bins[(start * PER_SECOND) as usize..((start + bar) * PER_SECOND) as usize];
        let known: Vec<f64> = span.iter().filter(|bin| bin.known).map(power).collect();
        db.push((!known.is_empty()).then(|| 10.0 * (known.iter().sum::<f64>() / known.len() as f64 + 1e-12).log10()));
        start += bar;
    }
    let mut sorted: Vec<f64> = db.iter().flatten().copied().collect();
    if sorted.is_empty() {
        return Vec::new();
    }
    sorted.sort_by(f64::total_cmp);
    let loud = sorted[(sorted.len() as f64 * 0.9) as usize].max(sorted[0]);
    db.into_iter().map(|db| db.map_or(f32::NAN, |db| (db - loud).clamp(-60.0, 12.0) as f32)).collect()
}

/// The track's structure on `grid`; `None` when too little of it is known.
pub fn analyse(bins: &[Bin], grid: &BeatGrid) -> Option<Structure> {
    analyse_with(bins, grid, None)
}

/// [`analyse`], with the kick and backbeat of the decoded audio for the bar start.
pub fn analyse_with(bins: &[Bin], grid: &BeatGrid, accents: Option<&Accents>) -> Option<Structure> {
    let known = bins.iter().filter(|bin| bin.known).count();
    if bins.is_empty() || (known as f64) < bins.len() as f64 * KNOWN_SHARE || !grid.bpm.is_finite() || grid.bpm <= 1.0 {
        return None;
    }
    let duration = bins.len() as f64 / PER_SECOND;
    let (period, anchor, steady) = refine(bins, grid);
    let (period, anchor) = accents.and_then(|accents| accents.lock(period)).unwrap_or((period, anchor));
    let mut beats = read_beats(bins, period, anchor);
    if beats.len() < BEATS_PER_BAR * 8 {
        return None;
    }
    normalise(&mut beats);
    let (phase, bars_sure) = match accents.map(|accents| accents.bar_start(&beats)) {
        Some((phase, margin)) if margin >= ACCENT_MARGIN => (phase, true),
        _ => bar_phase(&beats),
    };
    // Neither the kick and claps nor the bar-to-bar changes say: the beat
    // most parts of the track start on (still a guess).
    let phase = if bars_sure { phase } else { section_phase(&beats).unwrap_or(phase) };
    let bars: Vec<Bar> = beats[phase..]
        .chunks_exact(BEATS_PER_BAR)
        .map(|beats| Bar {
            at: beats[0].at,
            level: beats.iter().fold(Level::default(), |sum, beat| sum.plus(beat.level)).over(BEATS_PER_BAR as f64),
        })
        .collect();
    let levels: Vec<Level> = bars.iter().map(|bar| bar.level).collect();
    let Phrases { cuts, bars: phrase_bars, start: phrase_start } = phrases(&levels);
    Some(Structure {
        version: VERSION,
        bpm: 60.0 / period,
        downbeat: beats[phase].at,
        bars_sure,
        phrase_bars: phrase_bars as u32,
        phrase_from: bars.get(phrase_start).map_or(beats[phase].at, |bar| bar.at),
        sections: sections(&bars, &cuts, duration),
        steady,
        drop: first_drop(&bars, phrase_start).map(|bar| bars[bar].at),
        exit: last_fall(&bars, phrase_start).map(|bar| bars[bar].at),
        loudness: None,
        key: None,
        vocal: Vec::new(),
        vocal_from: 0.0,
        levels: bar_levels(bins, beats[phase].at, BEATS_PER_BAR as f64 * period),
    })
}

/// The next bars count as full at this share of the track's loud level (the
/// tenth loudest), with this share of its most bass...
const DROP_FULL: f64 = 0.9;
const DROP_LOW: f64 = 0.85;
/// ...over this many bars, and the four bars before are this much quieter
/// than the four from there.
const DROP_SPAN: usize = 8;
const DROP_BEFORE: f64 = 0.85;
const DROP_BASS_BEFORE: f64 = 0.8;
/// What counts as full before the track's last fall.
const EXIT_FULL: f64 = 0.85;
const EXIT_LOW: f64 = 0.75;
/// A track whose quietest four bars are this close to its loud level is even
/// throughout: it has no drop to keep clear of.
const DROP_EVEN: f64 = 0.85;

/// A second-order filter section (direct form I).
struct Section2 {
    b: [f64; 3],
    a: [f64; 2],
    x: [f64; 2],
    y: [f64; 2],
}

impl Section2 {
    fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [y, self.y[0]];
        y
    }
}

/// How loud mono `pcm` at `rate` is, in LUFS, as EBU R128 (ITU-R BS.1770-4)
/// has it: K-weighted (a high shelf, then a high pass), in 400 ms blocks every
/// 100 ms, blocks under -70 LUFS left out, then those 10 LU under the rest.
/// Mono is the stereo track's two channels averaged: as loud as one channel
/// of the same in both, so 3 dB is added (a stereo track reads as itself).
/// `None`: silence, or less than a block.
pub fn loudness(pcm: &[f32], rate: u32) -> Option<f64> {
    let rate = f64::from(rate);
    // (The filters' design at any rate, as libebur128 does it.)
    let shelf = {
        let (f0, gain, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let vh = 10f64.powf(gain / 20.0);
        let vb = vh.powf(0.4996667741545416);
        let a0 = 1.0 + k / q + k * k;
        Section2 {
            b: [(vh + vb * k / q + k * k) / a0, 2.0 * (k * k - vh) / a0, (vh - vb * k / q + k * k) / a0],
            a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0],
            x: [0.0; 2],
            y: [0.0; 2],
        }
    };
    let high_pass = {
        let (f0, q) = (38.13547087602444, 0.5003270373238773);
        let k = (std::f64::consts::PI * f0 / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        Section2 { b: [1.0, -2.0, 1.0], a: [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0], x: [0.0; 2], y: [0.0; 2] }
    };
    let (mut shelf, mut high_pass) = (shelf, high_pass);
    // Squares summed over 100 ms steps; a block is four steps.
    let step = (rate * 0.1).round().max(1.0) as usize;
    let mut steps = Vec::with_capacity(pcm.len() / step + 1);
    let (mut sum, mut count) = (0.0f64, 0usize);
    for &x in pcm {
        let y = high_pass.run(shelf.run(f64::from(x)));
        sum += y * y;
        count += 1;
        if count == step {
            steps.push(sum);
            (sum, count) = (0.0, 0);
        }
    }
    let blocks: Vec<f64> = steps.windows(4).map(|four| four.iter().sum::<f64>() / (4 * step) as f64).collect();
    let lufs = |power: f64| -0.691 + 10.0 * power.max(1e-20).log10() + 3.0103;
    let gated = |least: f64| -> Option<(f64, f64)> {
        let kept: Vec<f64> = blocks.iter().copied().filter(|power| lufs(*power) > least).collect();
        (!kept.is_empty()).then(|| {
            let mean = kept.iter().sum::<f64>() / kept.len() as f64;
            (mean, lufs(mean))
        })
    };
    let (_, absolute) = gated(-70.0)?;
    gated(absolute - 10.0).map(|(_, loudness)| loudness)
}

/// The bar where the track last falls from full: on a four-bar line of its
/// phrases, the [`DROP_SPAN`] bars before full (as for a drop), the four from
/// there clearly less (quieter, or without their bass) and none of the rest
/// full again. Looked for in its last half.
fn last_fall(bars: &[Bar], phrase_start: usize) -> Option<usize> {
    if bars.len() < DROP_SPAN * 2 {
        return None;
    }
    let energies: Vec<f64> = bars.iter().map(|bar| bar.level.energy()).collect();
    let mean = |from: usize, to: usize| energies[from..to].iter().sum::<f64>() / (to - from).max(1) as f64;
    let loud = top_share(energies.clone(), 0.9).max(1e-9);
    let bass = top_share(bars.iter().map(|bar| bar.level.low).collect(), 0.9).max(1e-6);
    let low = |from: usize, to: usize| bars[from..to].iter().map(|bar| bar.level.low / bass).sum::<f64>() / (to - from).max(1) as f64;
    // (A last drop or chorus is often a little under the track's loudest.)
    let full = |from: usize, to: usize| mean(from, to) >= loud * EXIT_FULL && low(from, to) >= EXIT_LOW;
    let first = phrase_start % 4;
    let mut at = first + (bars.len().saturating_sub(4) - first) / 4 * 4;
    while at >= bars.len() / 2 && at >= DROP_SPAN {
        let next = (at + 4).min(bars.len());
        let falls = mean(at, next) <= mean(at - 4, at) * DROP_BEFORE || low(at, next) <= low(at - 4, at) * DROP_BASS_BEFORE;
        let stays_down = (at..bars.len().saturating_sub(DROP_SPAN - 1)).step_by(4).all(|from| !full(from, from + DROP_SPAN));
        if full(at - DROP_SPAN, at) && falls && stays_down {
            return Some(at);
        }
        at -= 4;
    }
    None
}

/// The bar where the track first gets going in full: on a four-bar line of
/// its phrases, the next [`DROP_SPAN`] bars loud and with their bass, after
/// quieter ones (or from the first bar). Looked for in the first half.
fn first_drop(bars: &[Bar], phrase_start: usize) -> Option<usize> {
    if bars.len() < DROP_SPAN * 2 {
        return None;
    }
    let energies: Vec<f64> = bars.iter().map(|bar| bar.level.energy()).collect();
    let mean = |from: usize, to: usize| energies[from..to].iter().sum::<f64>() / (to - from).max(1) as f64;
    let loud = top_share(energies.clone(), 0.9).max(1e-9);
    // (Silence at the very ends does not make a track uneven.)
    let quietest = (2..bars.len().saturating_sub(6)).map(|at| mean(at, at + 4)).fold(f64::INFINITY, f64::min);
    if quietest >= loud * DROP_EVEN {
        return None;
    }
    let bass = top_share(bars.iter().map(|bar| bar.level.low).collect(), 0.9).max(1e-6);
    let low = |from: usize, to: usize| bars[from..to].iter().map(|bar| bar.level.low / bass).sum::<f64>() / (to - from) as f64;
    let first = phrase_start % 4;
    (first..bars.len() / 2).step_by(4).find(|&at| {
        let to = (at + DROP_SPAN).min(bars.len());
        let full = mean(at, to) >= loud * DROP_FULL && low(at, to) >= DROP_LOW;
        let next = (at + 4).min(bars.len());
        // Quieter before, or the bass comes in here.
        let rises = at < 4 || mean(at - 4, at) <= mean(at, next) * DROP_BEFORE || low(at - 4, at) <= low(at, next) * DROP_BASS_BEFORE;
        full && (at == first || rises)
    })
}

/// The onsets line up best on the true tempo, across the whole track: its
/// beat, where one falls, and how well the onsets line up on it.
fn refine(bins: &[Bin], grid: &BeatGrid) -> (f64, f64, f64) {
    let rises: Vec<f64> = bins.windows(2).map(|pair| rise(pair[0], pair[1])).collect();
    let mean = rises.iter().sum::<f64>() / rises.len().max(1) as f64;
    let onsets: Vec<(f64, f64)> = rises
        .iter()
        .enumerate()
        .filter(|(_, rise)| **rise > mean)
        .map(|(index, rise)| ((index + 1) as f64 / PER_SECOND, *rise))
        .collect();
    let mut period = 60.0 / grid.bpm;
    if onsets.is_empty() {
        return (period, grid.anchor, 0.0);
    }
    let (mut start, _) = line_up(&onsets, period);
    // A 2:3 mistake (half and double are the matching's business).
    for third in [2.0 / 3.0, 1.5] {
        let candidate = period * third;
        let bpm = 60.0 / candidate;
        let (score, _) = line_up(&onsets, candidate);
        if (LOWEST_BPM..=HIGHEST_BPM).contains(&bpm) && score > start * THIRDS_GAIN {
            (period, start) = (candidate, score);
        }
    }
    let (mut best, mut best_period) = (start, period);
    for step in -TEMPO_STEPS..=TEMPO_STEPS {
        let candidate = period * (1.0 + f64::from(step) * TEMPO_STEP);
        let (score, _) = line_up(&onsets, candidate);
        if score > best {
            (best, best_period) = (score, candidate);
        }
    }
    if best < start * TEMPO_GAIN {
        let (score, anchor) = line_up(&onsets, period);
        // (The grid's own anchor, when its tempo stands.)
        let anchor = if (period - 60.0 / grid.bpm).abs() < 1e-9 { grid.anchor } else { anchor };
        return (period, anchor, score);
    }
    let (score, anchor) = line_up(&onsets, best_period);
    (best_period, anchor, score)
}

fn rise(before: Bin, now: Bin) -> f64 {
    let up = |a: u8, b: u8| f64::from(b.saturating_sub(a)) / 255.0;
    up(before.low, now.low) + 0.5 * up(before.amp, now.amp)
}

/// How much of the onsets falls on one phase of `period`, and that phase.
fn line_up(onsets: &[(f64, f64)], period: f64) -> (f64, f64) {
    let mut buckets = [0.0; PHASE_BUCKETS];
    let mut total = 0.0;
    for (at, weight) in onsets {
        let bucket = ((at.rem_euclid(period) / period) * PHASE_BUCKETS as f64) as usize;
        buckets[bucket.min(PHASE_BUCKETS - 1)] += weight;
        total += weight;
    }
    let (mut best, mut best_bucket) = (-1.0, 0);
    for bucket in 0..PHASE_BUCKETS {
        let pair = buckets[bucket] + buckets[(bucket + 1) % PHASE_BUCKETS];
        if pair > best {
            (best, best_bucket) = (pair, bucket);
        }
    }
    let (a, b) = (buckets[best_bucket], buckets[(best_bucket + 1) % PHASE_BUCKETS]);
    let centre = (a * (best_bucket as f64 + 0.5) + b * (best_bucket as f64 + 1.5)) / (a + b).max(1e-9);
    (best / f64::max(total, 1e-9), centre / PHASE_BUCKETS as f64 * period)
}

fn read_beats(bins: &[Bin], period: f64, anchor: f64) -> Vec<Beat> {
    let duration = bins.len() as f64 / PER_SECOND;
    let first = anchor.rem_euclid(period);
    let mut beats = Vec::with_capacity((duration / period) as usize + 1);
    let mut index = 0.0;
    loop {
        let at = first + index * period;
        if at + period > duration {
            return beats;
        }
        let (from, to) = ((at * PER_SECOND) as usize, (((at + period) * PER_SECOND) as usize).min(bins.len()));
        let mut level = Level::default();
        let mut peak: f64 = 0.0;
        for bin in &bins[from..to] {
            let low = f64::from(bin.low) / 255.0;
            peak = peak.max(low);
            level = level.plus(Level { low, mid: f64::from(bin.mid) / 255.0, high: f64::from(bin.high) / 255.0, punch: 0.0 });
        }
        let hit = (from.saturating_sub(1).max(1)..(from + 3).min(bins.len()))
            .map(|bin| rise(bins[bin - 1], bins[bin]))
            .fold(0.0, f64::max);
        let mut level = level.over((to - from).max(1) as f64);
        level.punch = (peak - level.low).max(0.0);
        beats.push(Beat { at, level, hit });
        index += 1.0;
    }
}

/// Each band against its own loud parts: a quiet master or a thin top end
/// must not read as "nothing changes".
fn normalise(beats: &mut [Beat]) {
    let loud = |read: fn(&Level) -> f64| top_share(beats.iter().map(|beat| read(&beat.level)).collect(), 0.95).max(1e-3);
    let (low, mid, high, punch) =
        (loud(|level| level.low), loud(|level| level.mid), loud(|level| level.high), loud(|level| level.punch));
    for beat in beats {
        beat.level = Level {
            low: (beat.level.low / low).min(1.25),
            mid: (beat.level.mid / mid).min(1.25),
            high: (beat.level.high / high).min(1.25),
            punch: (beat.level.punch / punch).min(1.25),
        };
    }
}

/// How much the level differs after each step from before it, over `reach`
/// steps on each side (at least `least` near the ends).
fn changes(levels: &[Level], reach: usize, least: usize) -> Vec<f64> {
    let mut sums = Vec::with_capacity(levels.len() + 1);
    sums.push(Level::default());
    for level in levels {
        sums.push(sums[sums.len() - 1].plus(*level));
    }
    let mean = |from: usize, to: usize| sums[to].minus(sums[from]).over((to - from) as f64);
    (0..levels.len())
        .map(|index| {
            let (before, after) = (index.min(reach), (levels.len() - index).min(reach));
            if before < least || after < least {
                0.0
            } else {
                mean(index - before, index).change(mean(index, index + after))
            }
        })
        .collect()
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    let middle = sorted.len() / 2;
    *sorted.select_nth_unstable_by(middle, f64::total_cmp).1
}

fn top_share(mut values: Vec<f64>, share: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let index = ((values.len() - 1) as f64 * share) as usize;
    *values.select_nth_unstable_by(index, f64::total_cmp).1
}

/// Which of the first four beats starts a bar: music changes on bar starts.
/// Kicks that stand out and the track's first sound count a little.
fn bar_phase(beats: &[Beat]) -> (usize, bool) {
    let levels: Vec<Level> = beats.iter().map(|beat| beat.level).collect();
    let change = changes(&levels, BEATS_PER_BAR, BEATS_PER_BAR);
    let usual = median(&change);
    let top = change.iter().copied().fold(0.0, f64::max).max(1e-6);
    let mut score = [0.0; BEATS_PER_BAR];
    for (index, value) in change.iter().enumerate() {
        score[index % BEATS_PER_BAR] += ((value - usual).max(0.0) / top).powi(2);
    }
    let top_hit = beats.iter().map(|beat| beat.hit).fold(0.0, f64::max).max(1e-6);
    for index in 1..beats.len() - 1 {
        let around = (beats[index - 1].hit + beats[index + 1].hit) / 2.0;
        score[index % BEATS_PER_BAR] += 0.05 * (beats[index].hit - around).max(0.0) / top_hit;
    }
    let loudest = levels.iter().map(|level| level.energy()).fold(0.0, f64::max);
    if let Some(first) = levels.iter().position(|level| level.energy() > 0.2 * loudest) {
        score[first % BEATS_PER_BAR] += 0.15 * score.iter().sum::<f64>() / BEATS_PER_BAR as f64;
    }
    let (best, sure) = clearest(&score);
    if sure {
        return (best, true);
    }
    // Nothing changes on a bar (a loop, a steady groove): the beat that is
    // hit hardest, when one clearly is.
    let mut accent = [0.0; BEATS_PER_BAR];
    for (index, beat) in beats.iter().enumerate() {
        accent[index % BEATS_PER_BAR] += beat.hit;
    }
    match clearest(&accent) {
        (loudest, true) => (loudest, true),
        _ => (best, false),
    }
}

/// The highest of four scores, and whether it beats the others by [`BAR_MARGIN`].
fn clearest(score: &[f64; BEATS_PER_BAR]) -> (usize, bool) {
    let best = (0..BEATS_PER_BAR).max_by(|a, b| score[*a].total_cmp(&score[*b])).unwrap_or(0);
    let second = (0..BEATS_PER_BAR).filter(|index| *index != best).map(|index| score[index]).fold(0.0, f64::max);
    (best, score[best] > 0.0 && (score[best] - second) / score[best] >= BAR_MARGIN)
}

/// The beat (of four) on which most parts of the track start, when one
/// clearly is: parts start on bar 1. The same changes as a bar start is read
/// from in [`bar_phase`], but over [`CHANGE_REACH`] bars each side, where only
/// a new part shows, and each one counted by how strong it is.
fn section_phase(beats: &[Beat]) -> Option<usize> {
    let reach = CHANGE_REACH * BEATS_PER_BAR;
    if beats.len() < 2 * reach + 1 {
        return None;
    }
    let levels: Vec<Level> = beats.iter().map(|beat| beat.level).collect();
    let change = changes(&levels, reach, reach);
    let inside = &change[reach..=change.len() - reach];
    let top = inside.iter().copied().fold(0.0, f64::max);
    let usual = median(inside);
    let spread = median(&inside.iter().map(|value| (value - usual).abs()).collect::<Vec<_>>());
    let floor = (0.35 * top).max(usual + 2.5 * spread).max(LEAST_CHANGE);
    let mut votes = [0.0; BEATS_PER_BAR];
    for beat in reach..change.len() - reach {
        if change[beat] >= floor && change[beat] >= change[beat - 1] && change[beat] > change[beat + 1] {
            votes[beat % BEATS_PER_BAR] += change[beat];
        }
    }
    match clearest(&votes) {
        (best, true) => Some(best),
        _ => None,
    }
}

// ---- Phrases and sections ----
//
// The idea is ClubCraft's (github.com/beneaze/ClubCraft, MIT OR Apache-2.0,
// `crates/analysis/src/structure.rs`): instead of looking for the strongest
// changes and then moving them onto phrases, the whole track is cut at once,
// into the sections whose bars are most alike (the squared distance of each
// bar from its section's mean), each section at a cost, and each cut off an
// eight-bar line at a cost more. Dance music is made of eight-bar phrases,
// sometimes halved; the cost says so without forbidding the exception.
//
// ClubCraft counts phrases from the first bar with music. Here every count
// (the eight bars a phrase could start on) is tried, and the one that cuts
// the track cheapest wins: a track may start with a pick-up, or with half a
// phrase. The first bar with music wins a near tie.

/// The bars at which the track's sections start, the phrase length in bars,
/// and the bar one phrase starts on.
struct Phrases {
    cuts: Vec<usize>,
    bars: usize,
    start: usize,
}

/// The cheapest cut of `levels` into sections for phrases counted from bar
/// `origin`: its cost, and where each section but the first starts.
fn cut(levels: &[Level], origin: usize) -> (f64, Vec<usize>) {
    let count = levels.len();
    // Running sums, for the squared distance of any stretch from its mean.
    let mut sums = vec![[0.0f64; 4]; count + 1];
    let mut squares = vec![0.0f64; count + 1];
    for (index, level) in levels.iter().enumerate() {
        let weighed = level.weighed();
        for band in 0..4 {
            sums[index + 1][band] = sums[index][band] + weighed[band];
        }
        squares[index + 1] = squares[index] + weighed.iter().map(|value| value * value).sum::<f64>();
    }
    let apart = |from: usize, to: usize| {
        let of_mean: f64 = (0..4).map(|band| (sums[to][band] - sums[from][band]).powi(2)).sum::<f64>() / (to - from) as f64;
        (squares[to] - squares[from] - of_mean).max(0.0)
    };
    let off = |bar: usize| {
        if bar == count {
            return 0.0;
        }
        SECTION_COST
            * match (bar + 8 - origin % 8) % 8 {
                0 => 0.0,
                4 => HALF_PHRASE,
                2 | 6 => OFF_FOUR,
                _ => ODD_BAR,
            }
    };
    // The cheapest way to cut the bars before each bar, and where its last
    // section starts.
    let mut best = vec![f64::INFINITY; count + 1];
    let mut from = vec![0usize; count + 1];
    best[0] = 0.0;
    for end in 1..=count {
        for start in 0..end {
            // (Only the track's first and last sections may be shorter:
            // what is left before the first phrase, or after the last.)
            if end - start < SHORTEST_SECTION && start != 0 && end != count {
                continue;
            }
            let cost = best[start] + apart(start, end) + SECTION_COST + off(end);
            if cost < best[end] {
                (best[end], from[end]) = (cost, start);
            }
        }
    }
    let mut cuts = Vec::new();
    let mut end = count;
    while from[end] > 0 {
        end = from[end];
        cuts.push(end);
    }
    cuts.reverse();
    (best[count], cuts)
}

/// The track's sections and phrases (see above). A track too short or too
/// even to cut has eight-bar phrases from its first bar.
fn phrases(levels: &[Level]) -> Phrases {
    if levels.len() < SHORTEST_SECTION * 2 + 1 {
        return Phrases { cuts: Vec::new(), bars: 8, start: 0 };
    }
    let found: Vec<(f64, Vec<usize>)> = (0..8).map(|origin| cut(levels, origin)).collect();
    let cheapest = (0..8).min_by(|a, b| found[*a].0.total_cmp(&found[*b].0)).unwrap_or(0);
    let loudest = levels.iter().map(|level| level.energy()).fold(0.0, f64::max);
    let first = levels.iter().position(|level| level.energy() > MUSIC_FROM * loudest).unwrap_or(0) % 8;
    let origin = if found[first].0 <= found[cheapest].0 * FIRST_BAR_KEEPS { first } else { cheapest };
    let cuts = &found[origin].1;
    // Sixteen bars, when the sections keep to every other eight-bar line.
    let on_eight: Vec<usize> = cuts.iter().copied().filter(|cut| (cut + 8 - origin) % 8 == 0).collect();
    let on = |second: usize| on_eight.iter().filter(|cut| (*cut + 16 - origin) % 16 == second).count();
    let (second, most) = if on(8) > on(0) { (8, on(8)) } else { (0, on(0)) };
    let long = on_eight.len() >= LONG_PHRASE_LEAST && most as f64 >= on_eight.len() as f64 * LONG_PHRASE_SHARE;
    let (bars, start) = if long { (16, (origin + second) % 16) } else { (8, origin) };
    // (A bar or two before the first phrase, or after the last, is no section.)
    let cuts = cuts.iter().copied().filter(|cut| *cut >= SHORTEST_SECTION && cut + SHORTEST_SECTION <= levels.len()).collect();
    Phrases { cuts, bars, start }
}

fn sections(bars: &[Bar], cuts: &[usize], duration: f64) -> Vec<Section> {
    if cuts.is_empty() {
        return Vec::new();
    }
    let energies: Vec<f64> = bars.iter().map(|bar| bar.level.energy()).collect();
    let (quiet, loud) = (top_share(energies.clone(), 0.1), top_share(energies, 0.9));
    let contrast = loud - quiet;
    let bass = top_share(bars.iter().map(|bar| bar.level.low).collect(), 0.9).max(1e-6);
    let edges: Vec<usize> = std::iter::once(0).chain(cuts.iter().copied()).chain(std::iter::once(bars.len())).collect();
    let parts: Vec<&[Bar]> = edges.windows(2).map(|edge| &bars[edge[0]..edge[1]]).collect();
    let mean = |bars: &[Bar], read: fn(&Bar) -> f64| bars.iter().map(read).sum::<f64>() / bars.len().max(1) as f64;

    let standing: Vec<f64> =
        parts.iter().map(|part| (mean(part, |bar| bar.level.energy()) - quiet) / contrast.max(1e-6)).collect();
    let mut kinds: Vec<Kind> = parts
        .iter()
        .zip(&standing)
        .map(|(part, &energy)| {
            let low = mean(part, |bar| bar.level.low) / bass;
            if contrast < LEAST_CONTRAST {
                Kind::Groove
            } else if energy >= DROP_ENERGY && low >= DROP_BASS && (part.len() as f64) <= bars.len() as f64 * LONGEST_DROP_SHARE {
                Kind::Drop
            } else if energy < BREAK_ENERGY || low < BREAK_BASS {
                Kind::Break
            } else {
                Kind::Groove
            }
        })
        .collect();
    for index in 0..kinds.len().saturating_sub(1) {
        let part = parts[index];
        let (first, second) = part.split_at(part.len() / 2);
        let rises = mean(second, |bar| bar.level.energy()) > mean(first, |bar| bar.level.energy()) * BUILD_RISE;
        if kinds[index] != Kind::Drop && kinds[index + 1] == Kind::Drop && rises {
            kinds[index] = Kind::Build;
        }
    }
    // Only a short, quieter start or end is an intro or an outro.
    let edge = |part: &[Bar]| part.len() <= LONGEST_EDGE_BARS && part.len() as f64 <= bars.len() as f64 * LONGEST_EDGE_SHARE;
    if kinds[0] != Kind::Drop && standing[0] < 0.5 && edge(parts[0]) {
        kinds[0] = Kind::Intro;
    } else if kinds[0] == Kind::Break && !edge(parts[0]) {
        kinds[0] = Kind::Groove;
    }
    let last = kinds.len() - 1;
    if last > 0 && kinds[last] != Kind::Drop && standing[last] < 0.5 && edge(parts[last]) {
        kinds[last] = Kind::Outro;
    }

    let mut out: Vec<Section> = Vec::with_capacity(parts.len());
    for (index, kind) in kinds.into_iter().enumerate() {
        let start = if index == 0 { 0.0 } else { bars[edges[index]].at };
        let end = if index == last { duration } else { bars[edges[index + 1]].at };
        match out.last_mut() {
            Some(previous) if previous.kind == kind => previous.end = end,
            _ => out.push(Section { start, end, kind }),
        }
    }
    if out.len() < 2 { Vec::new() } else { out }
}

fn file(dir: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| dir.join(format!("{id}.json")))
}

/// The kept analysis of a track, if it is of this version.
pub fn load(dir: &Path, id: &str) -> Option<Structure> {
    let text = std::fs::read_to_string(file(dir, id)?).ok()?;
    serde_json::from_str::<Structure>(&text).ok().filter(|kept| kept.version == VERSION)
}

pub fn store(dir: &Path, id: &str, structure: &Structure) -> std::io::Result<()> {
    let path = file(dir, id).ok_or_else(|| std::io::Error::other("not a video id"))?;
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension("json.part");
    std::fs::write(&part, serde_json::to_vec(structure).map_err(std::io::Error::other)?)?;
    std::fs::rename(part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A four-on-the-floor track: (bars, bass, body, air) per part, from `start`.
    fn track(bpm: f64, start: f64, parts: &[(usize, f64, f64, f64)]) -> Vec<Bin> {
        let period = 60.0 / bpm;
        let beats: usize = parts.iter().map(|part| part.0 * 4).sum();
        let total = ((start + beats as f64 * period) * PER_SECOND) as usize;
        (0..total)
            .map(|index| {
                let at = index as f64 / PER_SECOND - start;
                if at < 0.0 {
                    return Bin { known: true, ..Bin::default() };
                }
                let bar = (at / (period * 4.0)) as usize;
                let mut upto = 0;
                let part = parts
                    .iter()
                    .find(|part| {
                        upto += part.0;
                        bar < upto
                    })
                    .unwrap_or(&parts[parts.len() - 1]);
                let kick = (-at.rem_euclid(period) * 16.0).exp();
                let byte = |value: f64| (value * 255.0).clamp(0.0, 255.0) as u8;
                let low = part.1 * (0.45 + 0.55 * kick);
                Bin { amp: byte(low.max(part.2)), low: byte(low), mid: byte(part.2), high: byte(part.3), known: true }
            })
            .collect()
    }

    const SONG: [(usize, f64, f64, f64); 6] = [
        (16, 0.25, 0.25, 0.2),
        (8, 0.45, 0.45, 0.45),
        (32, 0.95, 0.75, 0.6),
        (16, 0.15, 0.45, 0.3),
        (32, 0.95, 0.75, 0.6),
        (16, 0.3, 0.25, 0.15),
    ];

    fn on_a_bar(found: f64, start: f64, bpm: f64) -> bool {
        let bar = 240.0 / bpm;
        let off = ((found - start) / bar + 0.5).rem_euclid(1.0) - 0.5;
        off.abs() * bar < 0.05
    }

    #[test]
    fn the_bar_start_is_found_whichever_beat_the_grid_is_anchored_on() {
        let (bpm, start) = (128.0, 1.0);
        let bins = track(bpm, start, &SONG);
        for beats_off in 0..4 {
            let grid = BeatGrid { bpm, anchor: start + 60.0 / bpm * beats_off as f64, confidence: 0.8 };
            let found = analyse(&bins, &grid).expect("a structure");
            assert!(found.bars_sure, "off by {beats_off}");
            assert!(on_a_bar(found.downbeat, start, bpm), "off by {beats_off}: {}", found.downbeat);
            assert_eq!(found.phrase_bars % 8, 0);
        }
    }

    #[test]
    fn sections_are_named_and_start_on_their_bars() {
        let (bpm, start) = (128.0, 1.0);
        let bins = track(bpm, start, &SONG);
        let found = analyse(&bins, &BeatGrid { bpm, anchor: start + 60.0 / bpm, confidence: 0.8 }).unwrap();
        let kinds: Vec<Kind> = found.sections.iter().map(|section| section.kind).collect();
        assert_eq!(kinds[0], Kind::Intro, "{kinds:?}");
        assert_eq!(kinds.iter().filter(|kind| **kind == Kind::Drop).count(), 2, "{kinds:?}");
        assert!(kinds.contains(&Kind::Break), "{kinds:?}");
        assert_eq!(kinds[kinds.len() - 1], Kind::Outro, "{kinds:?}");
        let first_drop = found.sections.iter().find(|section| section.kind == Kind::Drop).unwrap();
        let expected = start + 24.0 * 240.0 / bpm;
        assert!((first_drop.start - expected).abs() < 0.08, "drop at {} wanted {expected}", first_drop.start);
        let last_drop = found.sections.iter().rev().find(|section| section.kind == Kind::Drop).unwrap();
        assert_eq!(found.build_end(), Some(last_drop.start), "what leads to the last drop ends where it starts: {:?}", found.sections);
    }

    /// A loop that never changes: kicks on every beat, claps on two and
    /// four. The bins say nothing of the claps; the audio does.
    fn loop_with_claps(bpm: f64, start: f64, seconds: f64) -> (Vec<Bin>, Accents) {
        let period = 60.0 / bpm;
        let rate = 11_025u32;
        let mut noise = 12345u32;
        let pcm: Vec<f32> = (0..(seconds * f64::from(rate)) as usize)
            .map(|index| {
                let t = index as f64 / f64::from(rate);
                let since = t - start;
                if since < 0.0 {
                    return 0.0;
                }
                let beat = (since / period).floor();
                let into = since - beat * period;
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let white = f64::from(noise >> 16) / 32768.0 - 1.0;
                let kick = 0.8 * (-into * 30.0).exp() * (std::f64::consts::TAU * 60.0 * into).sin();
                let clap = if (beat as i64).rem_euclid(2) == 1 { 0.5 * (-into * 60.0).exp() * white } else { 0.0 };
                (kick + clap) as f32
            })
            .collect();
        let bins = (0..(seconds * PER_SECOND) as usize)
            .map(|index| {
                let since = index as f64 / PER_SECOND - start;
                let fresh = since >= 0.0 && since - (since / period).floor() * period < 1.0 / PER_SECOND;
                Bin { amp: 120, low: if fresh { 230 } else { 90 }, mid: 60, high: 50, known: true }
            })
            .collect();
        (bins, Accents::from_pcm(&pcm, rate))
    }

    #[test]
    fn the_kick_and_the_backbeat_find_the_bar_start() {
        let (bpm, start) = (126.0, 0.4);
        let (bins, accents) = loop_with_claps(bpm, start, 120.0);
        for beats_off in 0..4 {
            let grid = BeatGrid { bpm, anchor: start + 60.0 / bpm * beats_off as f64, confidence: 0.8 };
            let found = analyse_with(&bins, &grid, Some(&accents)).expect("a structure");
            let beats_in = ((found.downbeat - start) * bpm / 60.0).round() as i64;
            assert_eq!(beats_in.rem_euclid(2), 0, "off by {beats_off}: the bar starts on a clap ({})", found.downbeat);
            assert!(found.bars_sure, "off by {beats_off}");
        }
    }

    #[test]
    fn a_whole_tempo_is_found_exactly_and_the_beat_to_the_millisecond() {
        let (bins, accents) = loop_with_claps(124.0, 0.437, 150.0);
        // The waveform's guess, a little off as it often is.
        let grid = BeatGrid { bpm: 123.95, anchor: 0.42, confidence: 0.8 };
        let found = analyse_with(&bins, &grid, Some(&accents)).expect("a structure");
        assert_eq!(found.bpm, 124.0);
        let period = 60.0 / 124.0;
        let off = (found.downbeat - 0.437 + period / 2.0).rem_euclid(period) - period / 2.0;
        // (The onset is found a few milliseconds into the kick, the same for every track.)
        assert!((0.0..0.012).contains(&off), "the beat is {:.1} ms off", off * 1000.0);
    }

    #[test]
    fn a_tempo_between_whole_ones_is_not_rounded() {
        let (bins, accents) = loop_with_claps(123.7, 0.3, 150.0);
        let grid = BeatGrid { bpm: 123.7, anchor: 0.3, confidence: 0.8 };
        let found = analyse_with(&bins, &grid, Some(&accents)).expect("a structure");
        assert!((found.bpm - 123.7).abs() < 0.01, "{}", found.bpm);
    }

    #[test]
    fn a_tempo_a_third_off_is_put_right_and_the_track_is_steady() {
        let (bpm, start) = (126.0, 0.5);
        let bins = track(bpm, start, &SONG);
        for wrong in [bpm * 2.0 / 3.0, bpm * 1.5] {
            let found = analyse(&bins, &BeatGrid { bpm: wrong, anchor: start, confidence: 0.1 }).expect("a structure");
            assert!((found.bpm - bpm).abs() < 0.3, "from {wrong}: {}", found.bpm);
            assert!(on_a_bar(found.downbeat, start, bpm), "from {wrong}: {}", found.downbeat);
        }
        let found = analyse(&bins, &BeatGrid { bpm, anchor: start, confidence: 0.8 }).unwrap();
        assert!(found.steady > 0.2, "{}", found.steady);
        assert!((found.bar() - 4.0 * 60.0 / bpm).abs() < 0.01);
        assert!(found.outro().is_some());
    }

    #[test]
    fn a_slightly_wrong_tempo_is_corrected_over_the_track() {
        let (bpm, start) = (126.0, 0.5);
        let bins = track(bpm, start, &SONG);
        let found = analyse(&bins, &BeatGrid { bpm: bpm + 0.12, anchor: start, confidence: 0.8 }).unwrap();
        assert!((found.bpm - bpm).abs() < 0.05, "{}", found.bpm);
        assert!(on_a_bar(found.downbeat, start, bpm), "{}", found.downbeat);
    }

    #[test]
    fn a_track_that_never_changes_gets_no_sections() {
        let bins = track(120.0, 0.0, &[(64, 0.8, 0.6, 0.4)]);
        let found = analyse(&bins, &BeatGrid { bpm: 120.0, anchor: 0.0, confidence: 0.8 }).unwrap();
        assert!(found.sections.is_empty(), "{:?}", found.sections);
    }

    /// Bars at these levels, a part after the other: (bars, level).
    fn parts(parts: &[(usize, f64)]) -> Vec<Level> {
        parts.iter().flat_map(|&(bars, level)| std::iter::repeat_n(Level { low: level, mid: level, high: level * 0.8, punch: level * 0.5 }, bars)).collect()
    }

    #[test]
    fn phrases_need_not_start_with_the_first_bar() {
        // Four bars of intro, then parts of sixteen and thirty-two bars.
        let found = phrases(&parts(&[(4, 0.2), (32, 0.9), (16, 0.3), (32, 0.9), (16, 0.2)]));
        assert_eq!(found.cuts, [4, 36, 52, 84]);
        assert_eq!((found.bars, found.start), (16, 4));
        // A pick-up bar before the first phrase is no section of its own.
        let found = phrases(&parts(&[(1, 0.0), (16, 0.4), (32, 0.9), (16, 0.3)]));
        assert_eq!(found.cuts, [17, 49]);
        assert_eq!(found.start % 8, 1);
    }

    #[test]
    fn eight_and_sixteen_bar_parts_mixed_are_eight_bar_phrases() {
        let found = phrases(&parts(&[(8, 0.2), (24, 0.9), (8, 0.3), (16, 0.9), (8, 0.5), (8, 0.2)]));
        assert_eq!(found.cuts, [8, 32, 40, 56, 64]);
        assert_eq!((found.bars, found.start), (8, 0));
    }

    #[test]
    fn a_part_starts_on_its_phrase_not_on_the_fill_before_it() {
        // The bar before the drop is half way there (a fill); the bar after
        // the break's first is too (a tail). Both cuts are on the phrase.
        let found = phrases(&parts(&[(15, 0.2), (1, 0.55), (32, 0.9), (1, 0.6), (15, 0.3), (16, 0.9)]));
        assert_eq!(found.cuts, [16, 48, 64]);
        // A change that small is not worth a section; a clear one off the
        // phrases still is one, where it is.
        assert!(phrases(&parts(&[(16, 0.5), (16, 0.52), (16, 0.5)])).cuts.is_empty());
        assert_eq!(phrases(&parts(&[(16, 0.2), (21, 0.9), (27, 0.2)])).cuts, [16, 37]);
        // Nothing to cut: eight-bar phrases from the first bar.
        let even = phrases(&parts(&[(40, 0.7)]));
        assert_eq!((even.cuts.len(), even.bars, even.start), (0, 8, 0));
    }

    #[test]
    fn an_unsure_bar_start_is_the_beat_the_parts_start_on() {
        // Beats at one level per part; the parts start two beats into the
        // grid's bars (8 and 16 bars long).
        let beats = |shift: usize| -> Vec<Beat> {
            let levels = [0.2, 0.9, 0.3, 0.9, 0.2];
            let lengths = [32 + shift, 64, 32, 64, 32];
            let mut out = Vec::new();
            for (level, length) in levels.iter().zip(lengths) {
                for _ in 0..length {
                    out.push(Beat { at: out.len() as f64 * 0.5, level: Level { low: *level, mid: *level, high: *level, punch: 0.0 }, hit: 0.0 });
                }
            }
            out
        };
        for shift in 0..4 {
            assert_eq!(section_phase(&beats(shift)), Some(shift), "parts start {shift} beats in");
        }
        // A track of one part says nothing.
        let even: Vec<Beat> = (0..200).map(|index| Beat { at: index as f64 * 0.5, level: Level { low: 0.5, mid: 0.5, high: 0.5, punch: 0.0 }, hit: 0.0 }).collect();
        assert_eq!(section_phase(&even), None);
    }

    #[test]
    fn the_sung_parts_are_whole_bars_in_seconds() {
        let mut found = Structure::none();
        (found.bpm, found.downbeat, found.vocal_from, found.phrase_from) = (120.0, 0.5, 0.5, 8.5);
        found.vocal = vec![0.1, 0.9, 0.8, 0.5, 0.2, 0.1, 0.7, 0.1];
        assert_eq!(found.sung(), [(2.5, 8.5), (12.5, 14.5)]);
        // Bar 1 marked elsewhere: the voice is where it was.
        found.downbeat = 61.0;
        assert_eq!(found.sung(), [(2.5, 8.5), (12.5, 14.5)]);
        found.vocal.clear();
        assert_eq!(found.sung(), []);
        // Kept, and read again; an analysis kept before voices were listened for has none.
        let dir = std::env::temp_dir().join(format!("kq-structure-vocal-{}", std::process::id()));
        found.vocal = vec![0.25, 0.75];
        store(&dir, "abcdefghijk", &found).unwrap();
        assert_eq!(load(&dir, "abcdefghijk"), Some(found.clone()));
        let old = serde_json::to_string(&found).unwrap().replace(",\"vocal\":[0.25,0.75]", "").replace(",\"vocal_from\":0.5", "");
        let old: Structure = serde_json::from_str(&old).unwrap();
        assert!(old.vocal.is_empty() && old.vocal_from == 0.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_track_mostly_unknown_is_not_analysed() {
        let mut bins = track(120.0, 0.0, &SONG);
        for bin in bins.iter_mut().skip(100) {
            bin.known = false;
        }
        assert_eq!(analyse(&bins, &BeatGrid { bpm: 120.0, anchor: 0.0, confidence: 0.8 }), None);
    }

    /// The tracks on this machine: `cargo test --release structure::tests::real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_cached_tracks() {
        let root = crate::waveform::cache_dir();
        let mut ids: Vec<String> = std::fs::read_dir(root.join("waveforms"))
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.strip_suffix(".bmp").map(str::to_owned))
            .collect();
        ids.sort();
        for id in ids {
            let Some(bins) = crate::waveform::kept_bins(&root.join("waveforms"), &id) else { continue };
            let grid = kinora_core::beats::load(&root.join("beats"), &id)
                .and_then(|beats| beats.intro)
                .or_else(|| crate::waveform::kept_grid(&root.join("waveforms"), &id));
            let Some(grid) = grid else {
                println!("{id}: no grid");
                continue;
            };
            let started = std::time::Instant::now();
            let found = analyse(&bins, &grid);
            let took = started.elapsed().as_secs_f64() * 1000.0;
            let Some(found) = found else {
                println!("{id}: not analysed");
                continue;
            };
            let parts: Vec<String> = found
                .sections
                .iter()
                .map(|s| format!("{:?} {}:{:02}", s.kind, s.start as u32 / 60, s.start as u32 % 60))
                .collect();
            println!(
                "{id}: {:.0} s, {:.2} BPM (grid {:.2}), bars {}, {}-bar phrases, {:.2} ms: {}",
                bins.len() as f64 / PER_SECOND, found.bpm, grid.bpm, if found.bars_sure { "sure" } else { "unsure" },
                found.phrase_bars, took, parts.join(", ")
            );
        }
    }
}
