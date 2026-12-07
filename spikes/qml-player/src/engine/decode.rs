//! [`super::api::Decoder`] on libmpv: a short-lived player of its own for each
//! stretch, writing to memory as fast as it can decode.

use std::ffi::{CStr, CString};
#[cfg(target_os = "linux")]
use std::ffi::{c_char, c_int, c_uint};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
#[cfg(target_os = "linux")]
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::FileExt;
use std::time::{Duration, Instant};

use super::api::{Decoder, Pcm};
use super::mpv_deck::{LAVF_OPTIONS, Mpv, error_text, ffi, log_text, volume_for};

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
}

#[cfg(target_os = "linux")]
const MFD_CLOEXEC: c_uint = 1;

/// See the module's documentation. Any number may run at once.
#[derive(Debug, Clone, Copy, Default)]
pub struct MpvDecoder;

impl Decoder for MpvDecoder {
    /// What was decoded before an error or `timeout` is returned, if there is
    /// any: `Pcm::samples` is then shorter than asked.
    fn decode(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        rate: u32,
        channels: usize,
        timeout: Duration,
    ) -> Result<Pcm, String> {
        render(uri, start, seconds, rate, channels, timeout, None)
    }

    fn decode_all(
        &self,
        uri: &str,
        rate: u32,
        channels: usize,
        timeout: Duration,
        sink: &mut dyn FnMut(&[f32], f64) -> bool,
    ) -> Result<f64, String> {
        stream(uri, rate, channels, timeout, sink)
    }
}

/// The file the audio goes to, and the path libmpv writes it by.
struct Scratch {
    file: File,
    target: String,
    /// A file on disk to remove afterwards (where there are no memory files).
    #[cfg(not(target_os = "linux"))]
    path: std::path::PathBuf,
}

#[cfg(not(target_os = "linux"))]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// On Linux in memory, so there is nothing to clean up on disk whatever
/// happens, and it is gone with its last descriptor.
#[cfg(target_os = "linux")]
fn memory_file() -> Result<Scratch, String> {
    // SAFETY: a valid name and flags; the result is checked.
    let fd = unsafe { memfd_create(c"kinora-decode".as_ptr(), MFD_CLOEXEC) };
    if fd < 0 {
        return Err(format!(
            "no memory file: {}",
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: a new descriptor that nothing else owns.
    let file = unsafe { File::from_raw_fd(fd) };
    let target = format!("/proc/self/fd/{}", file.as_raw_fd());
    Ok(Scratch { file, target })
}

/// Elsewhere (iOS) a file in the temporary folder, removed when done.
#[cfg(not(target_os = "linux"))]
fn memory_file() -> Result<Scratch, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("kinora-decode-{}-{n}.raw", std::process::id()));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .map_err(|e| format!("no scratch file: {e}"))?;
    let target = path.to_string_lossy().into_owned();
    Ok(Scratch { file, target, path })
}

fn layout(channels: usize) -> String {
    match channels {
        1 => "mono".into(),
        2 => "stereo".into(),
        n => n.to_string(),
    }
}

/// How a decoding run stopped.
enum Outcome {
    Finished,
    Failed(String),
    TimedOut,
}

/// A libmpv that decodes `uri` as fast as it can into the file at `target`:
/// `rate` Hz, `channels`, from `start` to `end` seconds (the whole of the
/// rest without one), at `gain` when given.
fn player(
    uri: &CStr,
    target: &str,
    rate: u32,
    channels: usize,
    start: f64,
    end: Option<f64>,
    gain: Option<f64>,
) -> Result<Mpv, String> {
    let mpv = Mpv::create()?;
    let (rate_text, layout_text) = (rate.to_string(), layout(channels));
    for (name, value) in [
        ("ao", "pcm"),
        ("ao-pcm-file", target),
        ("ao-pcm-waveheader", "no"),
        ("audio-format", "float"),
        ("audio-samplerate", rate_text.as_str()),
        ("audio-channels", layout_text.as_str()),
        ("untimed", "yes"),
        ("vid", "no"),
        ("vo", "null"),
        ("sid", "no"),
        ("audio-display", "no"),
        ("terminal", "no"),
        ("idle", "yes"),
        ("hr-seek", "yes"),
        ("demuxer-lavf-o", LAVF_OPTIONS),
    ] {
        mpv.option(name, value)?;
    }
    if let Some(end) = end {
        mpv.option("end", &format!("{end:.6}"))?;
    }
    if start > 0.0 {
        mpv.option("start", &format!("{start:.6}"))?;
    }
    if let Some(gain) = gain {
        mpv.option("volume", &format!("{:.6}", volume_for(gain)))?;
    }
    if let Some(agent) = uri.to_str().ok().and_then(crate::sources::user_agent_for) {
        mpv.option("user-agent", &agent)?;
    }
    mpv.initialize()?;
    Ok(mpv)
}

/// [`Decoder::decode_all`]: one libmpv for the whole file. The audio is read
/// from its memory file while mpv still writes it, so `sink` gets it as it
/// is decoded. Returns the seconds decoded.
fn stream(
    uri: &str,
    rate: u32,
    channels: usize,
    timeout: Duration,
    sink: &mut dyn FnMut(&[f32], f64) -> bool,
) -> Result<f64, String> {
    if rate == 0 || channels == 0 {
        return Err("no audio format asked for".into());
    }
    let deadline = Instant::now() + timeout;
    let uri = CString::new(uri).map_err(|_| "invalid uri".to_string())?;
    let scratch = memory_file()?;
    let (memory, target) = (&scratch.file, scratch.target.clone());
    let mpv = player(&uri, &target, rate, channels, 0.0, None, None)?;
    let status = mpv.command(&[c"loadfile", &uri]);
    if status < 0 {
        return Err(error_text(status));
    }

    let frame = 4 * channels;
    let (mut read, mut frames) = (0u64, 0usize);
    let mut pending: Vec<u8> = Vec::new();
    let mut last_error = String::new();
    // Hands over what has been written since the last call; false: stop.
    let mut drain = |pending: &mut Vec<u8>, read: &mut u64, frames: &mut usize| -> bool {
        let mut chunk = vec![0u8; 256 * 1024];
        loop {
            match memory.read_at(&mut chunk, *read) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    *read += count as u64;
                    pending.extend_from_slice(&chunk[..count]);
                }
            }
        }
        let whole = pending.len() / frame * frame;
        if whole == 0 {
            return true;
        }
        let samples: Vec<f32> = pending[..whole]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        pending.drain(..whole);
        let start = *frames as f64 / f64::from(rate);
        *frames += samples.len() / channels;
        sink(&samples, start)
    };
    let outcome = loop {
        let left = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        if left <= 0.0 {
            break Outcome::TimedOut;
        }
        let event = mpv.wait(left.min(0.05));
        match event.id {
            ffi::EVENT_SHUTDOWN => break Outcome::Failed("the player went away".into()),
            ffi::EVENT_LOG_MESSAGE => {
                if let Some(text) = log_text(event) {
                    last_error = text;
                }
            }
            ffi::EVENT_END_FILE => {
                // SAFETY: this event's data is this struct.
                let end = unsafe { &*event.data.cast::<ffi::EndFile>() };
                break if end.reason == ffi::END_ERROR {
                    Outcome::Failed(error_text(end.error))
                } else {
                    Outcome::Finished
                };
            }
            _ => {}
        }
        if !drain(&mut pending, &mut read, &mut frames) {
            drop(mpv);
            return Ok(frames as f64 / f64::from(rate));
        }
    };
    // The audio output writes the last of it when it closes.
    drop(mpv);
    drain(&mut pending, &mut read, &mut frames);
    if frames == 0 {
        return Err(match outcome {
            Outcome::TimedOut => "timed out".into(),
            Outcome::Failed(error) if last_error.is_empty() => error,
            Outcome::Failed(error) => format!("{error}: {last_error}"),
            Outcome::Finished => "nothing decoded".into(),
        });
    }
    Ok(frames as f64 / f64::from(rate))
}

/// [`Decoder::decode`], and with `gain` at a deck's volume.
fn render(
    uri: &str,
    start: f64,
    seconds: f64,
    rate: u32,
    channels: usize,
    timeout: Duration,
    gain: Option<f64>,
) -> Result<Pcm, String> {
    if rate == 0 || channels == 0 {
        return Err("no audio format asked for".into());
    }
    if !start.is_finite() || !seconds.is_finite() || start < 0.0 || seconds <= 0.0 {
        return Err(format!("nothing to decode: {seconds} s from {start} s"));
    }
    let deadline = Instant::now() + timeout;
    let uri = CString::new(uri).map_err(|_| "invalid uri".to_string())?;
    let mut scratch = memory_file()?;
    let target = scratch.target.clone();
    let memory = &mut scratch.file;
    let mpv = player(&uri, &target, rate, channels, start, Some(start + seconds), gain)?;
    let status = mpv.command(&[c"loadfile", &uri]);
    if status < 0 {
        return Err(error_text(status));
    }

    let mut last_error = String::new();
    let outcome = loop {
        let left = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        if left <= 0.0 {
            break Outcome::TimedOut;
        }
        let event = mpv.wait(left.min(0.1));
        match event.id {
            ffi::EVENT_SHUTDOWN => break Outcome::Failed("the player went away".into()),
            ffi::EVENT_LOG_MESSAGE => {
                if let Some(text) = log_text(event) {
                    last_error = text;
                }
            }
            ffi::EVENT_END_FILE => {
                // SAFETY: this event's data is this struct.
                let end = unsafe { &*event.data.cast::<ffi::EndFile>() };
                break if end.reason == ffi::END_ERROR {
                    Outcome::Failed(error_text(end.error))
                } else {
                    Outcome::Finished
                };
            }
            _ => {}
        }
    };
    // The audio output writes the last of it when it closes.
    drop(mpv);

    memory.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    memory.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let wanted = (seconds * f64::from(rate)).round() as usize * channels;
    let frames = (bytes.len() / 4 / channels).min(wanted / channels);
    let samples: Vec<f32> = bytes[..frames * channels * 4]
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    if samples.is_empty() {
        return Err(match outcome {
            Outcome::TimedOut => "timed out".into(),
            Outcome::Failed(error) if last_error.is_empty() => error,
            Outcome::Failed(error) => format!("{error}: {last_error}"),
            Outcome::Finished => "nothing decoded".into(),
        });
    }
    Ok(Pcm {
        samples,
        rate,
        channels,
        start,
    })
}

#[cfg(test)]
mod tests {
    use super::super::mpv_deck::tests::fixture;
    use super::*;
    use kinora_core::beats::{self, ANALYSIS_RATE};

    const LONG: Duration = Duration::from_secs(30);

    fn rms(samples: &[f32]) -> f64 {
        (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64).sqrt()
    }

    #[test]
    fn it_decodes_the_asked_stretch_and_format() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let started = Instant::now();
        for (rate, channels) in [(ANALYSIS_RATE, 1), (44_100, 2), (48_000, 2), (8_000, 6)] {
            let pcm = MpvDecoder.decode(&a, 10.0, 6.0, rate, channels, LONG).unwrap();
            assert_eq!((pcm.rate, pcm.channels, pcm.start), (rate, channels, 10.0));
            let frames = pcm.samples.len() / channels;
            let expected = 6 * rate as usize;
            assert!(frames.abs_diff(expected) <= rate as usize / 100, "{frames} frames of {expected}");
            assert!(rms(&pcm.samples) > 0.01, "silent");
        }
        assert!(started.elapsed() < Duration::from_secs(6), "not faster than real time");
    }

    #[test]
    fn the_start_offset_is_exact() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        for rate in [ANALYSIS_RATE, 48_000] {
            let whole = MpvDecoder.decode(&a, 0.0, 16.0, rate, 1, LONG).unwrap();
            let part = MpvDecoder.decode(&a, 10.25, 4.0, rate, 1, LONG).unwrap();
            // Where the part fits best in the whole, around where it should be.
            let expected = (10.25 * f64::from(rate)).round() as i64;
            let reach = i64::from(rate) / 20;
            let length = part.samples.len().min(rate as usize * 2);
            let step = (rate as usize / 11_025).max(1);
            let mut best = (f64::MIN, 0i64);
            for shift in -reach..=reach {
                let at = (expected + shift) as usize;
                let score: f64 = (0..length)
                    .step_by(step)
                    .map(|i| f64::from(part.samples[i]) * f64::from(whole.samples[at + i]))
                    .sum();
                if score > best.0 {
                    best = (score, shift);
                }
            }
            let off_ms = best.1 as f64 / f64::from(rate) * 1e3;
            eprintln!("start offset at {rate} Hz: {off_ms:.2} ms");
            assert!(off_ms.abs() <= 1.0, "off by {off_ms} ms at {rate} Hz");
        }
    }

    #[test]
    fn the_end_of_the_track_shortens_the_stretch() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let pcm = MpvDecoder.decode(&a, 98.0, 10.0, 8_000, 1, LONG).unwrap();
        assert!((pcm.samples.len() as f64 / 8_000.0 - 2.0).abs() < 0.05);
    }

    #[test]
    fn beats_are_found_in_what_it_decodes() {
        for (name, start, seconds, bpm) in [
            ("a-120bpm.opus", 0.0, 30.0, 120.0),
            ("b-124bpm-8s-intro.opus", 8.0, 30.0, 124.0),
            ("c-96bpm.opus", 0.0, 30.0, 96.0),
        ] {
            let Some(path) = fixture(name) else {
                continue;
            };
            let pcm = MpvDecoder
                .decode(&path, start, seconds, ANALYSIS_RATE, 1, LONG)
                .unwrap();
            let grid = beats::analyse(&pcm.samples, pcm.rate, pcm.start, None).expect(name);
            eprintln!("{name}: {:.2} BPM, confidence {:.2}", grid.bpm, grid.confidence);
            assert!((grid.bpm - bpm).abs() < 1.0, "{name}: {} BPM", grid.bpm);
            assert!(grid.is_usable(), "{name}: {grid:?}");
        }
    }

    #[test]
    fn several_can_run_at_once() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let threads: Vec<_> = (0..6)
            .map(|i| {
                let a = a.clone();
                std::thread::spawn(move || {
                    let start = 5.0 + f64::from(i) * 7.0;
                    (start, MpvDecoder.decode(&a, start, 3.0, 11_025, 1, LONG))
                })
            })
            .collect();
        for thread in threads {
            let (start, pcm) = thread.join().unwrap();
            let pcm = pcm.unwrap();
            assert_eq!(pcm.start, start);
            assert!(pcm.samples.len().abs_diff(3 * 11_025) <= 110);
        }
    }

    #[test]
    fn a_timeout_is_honoured() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let started = Instant::now();
        let result = MpvDecoder.decode(&a, 0.0, 90.0, 48_000, 2, Duration::from_millis(1));
        assert!(started.elapsed() < Duration::from_secs(2));
        if let Ok(pcm) = result {
            assert!(pcm.samples.len() < 90 * 48_000 * 2, "a timeout cuts it short");
        }
    }

    #[test]
    fn errors_are_reported() {
        let missing = MpvDecoder.decode("/nonexistent/kinora.opus", 0.0, 5.0, 11_025, 1, LONG);
        assert!(missing.is_err());
        assert!(MpvDecoder.decode("x", 0.0, 0.0, 11_025, 1, LONG).is_err());
        assert!(MpvDecoder.decode("x", 0.0, 1.0, 0, 1, LONG).is_err());
        if let Some(a) = fixture("a-120bpm.opus") {
            assert!(MpvDecoder.decode(&a, 500.0, 5.0, 11_025, 1, LONG).is_err());
        }
    }

    #[test]
    fn a_gain_is_the_amplitude_that_comes_out() {
        let Some(a) = fixture("a-120bpm.opus") else {
            return;
        };
        let reference = render(&a, 20.0, 4.0, 48_000, 2, LONG, Some(1.0)).unwrap();
        let level = rms(&reference.samples);
        assert!(level > 0.01);
        for gain in [0.125, 0.25, 0.5, 0.8] {
            let out = render(&a, 20.0, 4.0, 48_000, 2, LONG, Some(gain)).unwrap();
            let measured = rms(&out.samples) / level;
            eprintln!("gain {gain}: measured {measured:.4}");
            assert!((measured - gain).abs() < gain * 0.02, "{gain}: {measured}");
        }
        let silent = render(&a, 20.0, 1.0, 48_000, 2, LONG, Some(0.0)).unwrap();
        assert!(rms(&silent.samples) < 1e-6);
    }
}
