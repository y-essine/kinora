//! Where a track is sung, from its decoded audio.
//!
//! The singing voice detector of Schlüter and Grill (ISMIR 2015; the weights
//! trained on Jamendo, MIT, see `models/README.md`): a small convolutional
//! network that looks at 1.6 s of a mel spectrogram and says how likely it
//! is that someone sings in the middle of it. It tells a voice from a synth
//! lead or a saxophone by the wobble of its harmonics, which no measure of
//! level in a band can.
//!
//! The network was trained on audio at 22.05 kHz; the analysis decodes at
//! half that, so the spectrogram is made with half the window and half the
//! hop (the same frequencies and the same frames) and the bands above
//! 5.5 kHz are left empty. On the house tracks it was tried on, that moves
//! a bar's answer by a few hundredths.
//!
//! A mix goes by bars: [`per_bar`] averages the answers over each one, and
//! [`sung`] says in which bars someone sings.

use std::sync::{Arc, OnceLock};

use realfft::RealFftPlanner;
use rten::{Model, RunOptions, ThreadPool};
use rten_tensor::NdTensor;
use rten_tensor::prelude::*;

/// The only rate the spectrogram is made for (the analysis's own).
pub const RATE: u32 = 11_025;
/// Samples in a frame: 46 ms, the 1024 the network was trained with at twice the rate.
const WINDOW: usize = 512;
/// Half-samples from one frame to the next (157.5 samples: 70 frames a second).
const HOP_HALVES: usize = 315;
const FRAMES_PER_SECOND: f64 = 70.0;
/// Mel bands, from this frequency to this one.
const BANDS: usize = 80;
const LOWEST: f64 = 27.5;
const HIGHEST: f64 = 8000.0;
/// The window the bands were laid out on in training (its bins are as wide as ours).
const TRAINED_WINDOW: usize = 1024;
/// A band with nothing in it is this loud, before the logarithm.
const FLOOR: f32 = 1e-7;
/// The network reads this many frames for one answer...
const EXCERPT: usize = 115;
/// ...this many of them before the frame the answer is about...
const BEFORE: usize = 57;
/// ...and answers every this many frames.
const STEP: usize = 9;
/// Answers a second.
pub const PER_SECOND: f64 = FRAMES_PER_SECOND / STEP as f64;
/// Answers asked for in one run of the network: the whole track at once
/// would take a third of a gigabyte for its first layer.
const AT_ONCE: usize = 64;

/// A bar is sung from this much (the mean answer over it)...
const SUNG_FROM: f32 = 0.6;
/// ...until one falls under this: a voice that fades or pauses for a word
/// does not end the part.
const SUNG_UNTIL: f32 = 0.4;
/// Fewer bars than this between two sung parts are sung too (a breath).
const SUNG_GAP: usize = 2;

static MODEL: &[u8] = include_bytes!("../models/singing-voice.onnx");
static NORM: &[u8] = include_bytes!("../models/singing-voice.norm");

/// What is made once: the network, the thread it runs on, the mel bands and
/// what each band was on average in training.
struct Detector {
    model: Model,
    /// One thread: a song takes a few seconds of it, and playback has the rest.
    /// (It is started by the first analysis, at that thread's low priority.)
    pool: Arc<ThreadPool>,
    /// For each band: its first bin, and the weight of each bin from there.
    bands: Vec<(usize, Vec<f32>)>,
    mean: Vec<f32>,
    spread: Vec<f32>,
}

fn detector() -> Option<&'static Detector> {
    static DETECTOR: OnceLock<Option<Detector>> = OnceLock::new();
    DETECTOR
        .get_or_init(|| {
            let model = Model::load_static_slice(MODEL).map_err(|e| eprintln!("DJ: the singing voice model could not be read: {e}")).ok()?;
            let numbers: Vec<f32> = NORM.chunks_exact(4).map(|four| f32::from_le_bytes([four[0], four[1], four[2], four[3]])).collect();
            (numbers.len() == 2 * BANDS).then(|| Detector {
                model,
                pool: Arc::new(ThreadPool::with_num_threads(1)),
                bands: mel_bands(),
                mean: numbers[..BANDS].to_vec(),
                spread: numbers[BANDS..].to_vec(),
            })
        })
        .as_ref()
}

/// Triangular mel bands with the same area each, as the network was trained
/// with: on the bins of [`TRAINED_WINDOW`] at twice [`RATE`], of which the
/// lower half is there at this rate.
fn mel_bands() -> Vec<(usize, Vec<f32>)> {
    let mel = |hz: f64| 1127.0 * (1.0 + hz / 700.0).ln();
    let (low, high) = (mel(LOWEST), mel(HIGHEST));
    let peaks: Vec<f64> = (0..BANDS + 2).map(|index| 700.0 * (((low + index as f64 * (high - low) / (BANDS + 1) as f64) / 1127.0).exp() - 1.0)).collect();
    let width = f64::from(RATE) * 2.0 / TRAINED_WINDOW as f64;
    // (The first bin at or above each peak.)
    let bins: Vec<usize> = peaks.iter().map(|peak| (peak / width).ceil() as usize).collect();
    let known = WINDOW / 2 + 1;
    (0..BANDS)
        .map(|band| {
            let (left, top, right) = (peaks[band], peaks[band + 1], peaks[band + 2]);
            let (from, middle, to) = (bins[band], bins[band + 1], bins[band + 2]);
            let weights = (from..to.min(known))
                .map(|bin| {
                    let hz = bin as f64 * width;
                    let rise = if bin < middle { (hz - left) / (top - left) } else { (right - hz) / (right - top) };
                    (rise * 2.0 / (right - left)) as f32
                })
                .collect();
            (from, weights)
        })
        .collect()
}

/// How likely it is that someone sings, [`PER_SECOND`] times a second from
/// the start of mono `pcm` (0 to 1). `None`: not at [`RATE`], too short, or
/// the network could not be run.
pub fn curve(pcm: &[f32], rate: u32) -> Option<Vec<f32>> {
    if rate != RATE || pcm.len() < WINDOW {
        return None;
    }
    let detector = detector()?;
    let frames = (2 * pcm.len() - 2 * WINDOW) / HOP_HALVES + 1;
    // The spectrogram as the network wants it: each band less its mean, over
    // its spread; before and after the track, frames of zeros (as its
    // author has them), so that the first answer is about the first frame.
    let nothing: Vec<f32> = (0..BANDS).map(|band| -detector.mean[band] / detector.spread[band]).collect();
    let rows = frames + EXCERPT;
    let mut spectrum: Vec<f32> = (0..rows).flat_map(|_| nothing.iter().copied()).collect();
    let transform = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let hann: Vec<f32> = (0..WINDOW).map(|index| 0.5 - 0.5 * (std::f32::consts::TAU * index as f32 / (WINDOW - 1) as f32).cos()).collect();
    let (mut input, mut output, mut scratch) = (transform.make_input_vec(), transform.make_output_vec(), transform.make_scratch_vec());
    let mut level = vec![0.0f32; WINDOW / 2 + 1];
    for frame in 0..frames {
        let from = frame * HOP_HALVES / 2;
        for (index, value) in input.iter_mut().enumerate() {
            *value = pcm[from + index] * hann[index];
        }
        if transform.process_with_scratch(&mut input, &mut output, &mut scratch).is_err() {
            return None;
        }
        // (Half the samples of a trained window: twice their sum.)
        for (level, bin) in level.iter_mut().zip(&output) {
            *level = 2.0 * bin.norm();
        }
        let row = &mut spectrum[(BEFORE + frame) * BANDS..(BEFORE + frame + 1) * BANDS];
        for (band, (from, weights)) in detector.bands.iter().enumerate() {
            let sum: f32 = weights.iter().zip(level.iter().skip(*from)).map(|(weight, level)| weight * level).sum();
            row[band] = (sum.max(FLOOR).ln() - detector.mean[band]) / detector.spread[band];
        }
    }
    // The network, a stretch at a time: each answer reads its own frames
    // only, so the pieces are the same as the whole.
    let answers = frames / STEP + 1;
    let mut curve = Vec::with_capacity(answers);
    while curve.len() < answers {
        let count = (answers - curve.len()).min(AT_ONCE);
        let (first, rows) = (curve.len() * STEP, EXCERPT + (count - 1) * STEP);
        let piece = spectrum[first * BANDS..(first + rows) * BANDS].to_vec();
        let input = NdTensor::from_data([1, 1, rows, BANDS], piece);
        let options = RunOptions::default().with_thread_pool(Some(detector.pool.clone()));
        let said = detector.model.run_one(input.into(), Some(options)).map_err(|e| eprintln!("DJ: the singing voice model could not be run: {e}")).ok()?;
        let said: NdTensor<f32, 1> = said.try_into().ok()?;
        if said.len() != count {
            return None;
        }
        curve.extend(said.iter().copied());
    }
    Some(curve)
}

/// The mean of `curve` (see [`curve`]) over each of `count` bars of `bar`
/// seconds from `first`, to the hundredth.
pub fn per_bar(curve: &[f32], first: f64, bar: f64, count: usize) -> Vec<f32> {
    if curve.is_empty() || !(bar > 0.0) {
        return Vec::new();
    }
    (0..count)
        .map(|index| {
            let at = |seconds: f64| ((seconds.max(0.0) * PER_SECOND) as usize).min(curve.len() - 1);
            let from = at(first + index as f64 * bar);
            let to = at(first + (index + 1) as f64 * bar).max(from + 1);
            let mean = curve[from..to].iter().sum::<f32>() / (to - from) as f32;
            (mean * 100.0).round() / 100.0
        })
        .collect()
}

/// In which bars someone sings, from [`per_bar`]: from a bar at
/// [`SUNG_FROM`] until one under [`SUNG_UNTIL`], and the short gaps between
/// such parts.
pub fn sung(bars: &[f32]) -> Vec<bool> {
    let mut singing = false;
    let mut sung: Vec<bool> = bars
        .iter()
        .map(|&bar| {
            singing = if singing { bar >= SUNG_UNTIL } else { bar >= SUNG_FROM };
            singing
        })
        .collect();
    let mut last: Option<usize> = None;
    for bar in 0..sung.len() {
        if !sung[bar] {
            continue;
        }
        if let Some(last) = last.filter(|last| bar - last - 1 < SUNG_GAP) {
            sung[last + 1..bar].fill(true);
        }
        last = Some(bar);
    }
    sung
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_are_the_ones_the_network_was_trained_with() {
        let bands = mel_bands();
        assert_eq!(bands.len(), BANDS);
        // Each band has the same area where it is whole (its bins are 21.5 Hz
        // wide): about one, for bands wide enough to be sampled evenly.
        let width = f64::from(RATE) * 2.0 / TRAINED_WINDOW as f64;
        let (_, wide) = &bands[40];
        let area: f64 = wide.iter().map(|weight| f64::from(*weight) * width).sum();
        assert!((area - 1.0).abs() < 0.1, "{area}");
        // Nothing is read above half the rate; the top bands are empty.
        assert!(bands.iter().all(|(from, weights)| weights.is_empty() || from + weights.len() <= WINDOW / 2 + 1));
        assert!(bands[BANDS - 1].1.is_empty());
        assert!(!bands[60].1.is_empty());
    }

    #[test]
    fn noise_and_silence_are_not_sung_and_the_answers_come_at_their_rate() {
        let mut noise = 12345u32;
        let pcm: Vec<f32> = (0..20 * RATE as usize)
            .map(|index| {
                noise = noise.wrapping_mul(1_103_515_245).wrapping_add(12345);
                if index < 10 * RATE as usize { 0.0 } else { (f64::from(noise >> 16) / 32768.0 - 1.0) as f32 * 0.3 }
            })
            .collect();
        let curve = curve(&pcm, RATE).expect("a curve");
        assert!((curve.len() as f64 - 20.0 * PER_SECOND).abs() <= 1.0, "{} answers", curve.len());
        assert!(curve.iter().all(|value| (0.0..=1.0).contains(value)));
        let bars = per_bar(&curve, 0.0, 2.0, 10);
        assert!(bars.iter().all(|bar| *bar < SUNG_FROM), "{bars:?}");
        assert_eq!(super::curve(&pcm, 44_100), None, "only at the analysis rate");
        assert_eq!(super::curve(&pcm[..100], RATE), None);
    }

    #[test]
    fn a_long_track_is_read_in_pieces_that_give_what_the_whole_gives() {
        // A voice-like tone that wobbles, on and off: 30 s is three pieces.
        let pcm: Vec<f32> = (0..30 * RATE as usize)
            .map(|index| {
                let t = index as f64 / f64::from(RATE);
                let pitch = 220.0 * (1.0 + 0.02 * (std::f64::consts::TAU * 5.5 * t).sin());
                let on = if (t / 4.0) as usize % 2 == 0 { 1.0 } else { 0.0 };
                (1..8).map(|k| (std::f64::consts::TAU * pitch * f64::from(k) * t).sin() / f64::from(k)).sum::<f64>() as f32 * 0.2 * on
            })
            .collect();
        let whole = curve(&pcm, RATE).expect("a curve");
        assert!(whole.len() > 3 * AT_ONCE);
        // The audio from where the second piece starts, read alone: its
        // answers (past the ones that read before its start) are the whole's.
        let from = AT_ONCE * STEP * HOP_HALVES / 2;
        let alone = curve(&pcm[from..], RATE).expect("a curve");
        for index in BEFORE / STEP + 1..AT_ONCE {
            let (a, b) = (whole[AT_ONCE + index], alone[index]);
            assert!((a - b).abs() < 1e-4, "answer {index}: {a} in the whole, {b} alone");
        }
    }

    #[test]
    fn sung_bars_start_high_end_low_and_short_gaps_are_sung() {
        let bars = [0.1, 0.5, 0.7, 0.5, 0.45, 0.3, 0.9, 0.2, 0.2, 0.95, 0.5, 0.39];
        let expected = [false, false, true, true, true, true, true, false, false, true, true, false];
        assert_eq!(sung(&bars), expected);
        assert_eq!(sung(&[]), Vec::<bool>::new());
        assert_eq!(sung(&[0.5, 0.5, 0.5]), [false; 3], "never clearly sung");
    }

    #[test]
    fn a_bar_is_the_mean_of_its_answers() {
        let curve: Vec<f32> = (0..80).map(|index| if index < 40 { 0.2 } else { 0.8 }).collect();
        let bar = 20.0 / PER_SECOND;
        assert_eq!(per_bar(&curve, 0.0, bar, 5), [0.2, 0.2, 0.8, 0.8, 0.8], "past the end: the last answer");
        assert_eq!(per_bar(&curve, bar / 2.0, bar, 2), [0.2, 0.5]);
        assert_eq!(per_bar(&[], 0.0, bar, 2), Vec::<f32>::new());
    }
}
