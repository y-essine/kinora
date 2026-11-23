//! The real engine (real decks, real decoding, real beat analysis) on audio
//! files of a folder instead of YouTube, for looking at the DJ without the
//! network: `KQ_DJ_FIXTURES=<folder>` (see `dev/fixtures.sh`).
//!
//! `KQ_DJ_FIXTURE_ORDER=b.opus,a.opus` picks and orders the files;
//! `KQ_DJ_FIXTURE_SET=match,entry,fade=12` sets "Match Beats", "Start on
//! the Beat" and the crossfade. The session starts by itself.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use kinora_core::AccountConfig;
use kinora_core::beats::{BeatGrid, TrackBeats};
use kinora_core::dj::{DjOptions, DjSeed, DjSession, RadioPage, RadioRequest, RadioSource, Track};

use crate::engine::api::{Command, DjDriver, Services};
use crate::engine::decode::MpvDecoder;
use crate::engine::dj::DjEngine;
use crate::engine::mpv_deck::MpvDeck;
use crate::services::CoreServices;
use crate::{decks_bridge, waveform};

/// How many times the files are queued, one after the other.
const ROUNDS: usize = 4;

struct LocalServices {
    tracks: Vec<(Track, PathBuf)>,
    real: CoreServices,
}

fn answer<T>(value: T) -> Receiver<T> {
    let (send, receive) = channel();
    let _ = send.send(value);
    receive
}

fn file_of(tracks: &[(Track, PathBuf)], id: &str) -> Option<String> {
    tracks.iter().find(|(track, _)| track.id == id).map(|(_, file)| file.display().to_string())
}

impl Services for LocalServices {
    fn start(&self, seed: DjSeed) -> Receiver<Result<DjSession, String>> {
        let page = RadioPage {
            tracks: self.tracks.iter().map(|(track, _)| track.clone()).collect(),
            continuation: None,
            source: RadioSource::Music,
            personal: false,
        };
        let options = DjOptions { avoid_repeats: false, ..DjOptions::default() };
        answer(Ok(DjSession::start(seed, options, page)))
    }

    fn refill(&self, _request: RadioRequest) -> Receiver<Result<RadioPage, String>> {
        answer(Err("these files are all there is".to_owned()))
    }

    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
        answer(file_of(&self.tracks, video_id).ok_or_else(|| "no such file".to_owned()))
    }

    fn track_beats(&self, video_id: &str, uri: &str, entry: bool, length: Option<f64>) -> Receiver<Option<TrackBeats>> {
        self.real.track_beats(video_id, uri, entry, length)
    }

    fn grid_of(&self, uri: &str, start: f64, seconds: f64, near: Option<f64>) -> Receiver<Option<BeatGrid>> {
        self.real.grid_of(uri, start, seconds, near)
    }
}

/// A cover for file number `index`: two colours and a ring, as a BMP.
fn cover(index: usize) -> Vec<u8> {
    const SIDE: usize = 240;
    const COLOURS: [([f32; 3], [f32; 3]); 4] = [
        ([0.16, 0.07, 0.20], [1.00, 0.62, 0.26]),
        ([0.03, 0.12, 0.20], [0.36, 0.80, 1.00]),
        ([0.20, 0.05, 0.12], [0.95, 0.38, 0.52]),
        ([0.05, 0.15, 0.12], [0.50, 0.92, 0.66]),
    ];
    let (dark, bright) = COLOURS[index % COLOURS.len()];
    let size = 54 + SIDE * SIDE * 3;
    let mut out = Vec::with_capacity(size);
    out.extend(b"BM");
    out.extend((size as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((SIDE as i32).to_le_bytes());
    out.extend((SIDE as i32).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(24u16.to_le_bytes());
    out.extend([0; 24]);
    for row in 0..SIDE {
        for column in 0..SIDE {
            let (x, y) = (column as f32 / SIDE as f32 - 0.5, row as f32 / SIDE as f32 - 0.5);
            let distance = (x * x + y * y).sqrt();
            let ring = (1.0 - ((distance - 0.27 - 0.03 * (index % 3) as f32).abs() / 0.045).min(1.0)).powi(2);
            let glow = (0.5 - y + x * 0.4).clamp(0.0, 1.0) * 0.55;
            let mix = (glow + ring).clamp(0.0, 1.0);
            for channel in (0..3).rev() {
                out.push(((dark[channel] + (bright[channel] - dark[channel]) * mix) * 255.0) as u8);
            }
        }
    }
    out
}

fn tracks_of(folder: &Path, covers: &Path) -> Vec<(Track, PathBuf)> {
    let mut files: Vec<PathBuf> = match std::env::var("KQ_DJ_FIXTURE_ORDER") {
        Ok(order) if !order.is_empty() => order.split(',').map(|name| folder.join(name.trim())).collect(),
        _ => {
            let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
                .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
                .unwrap_or_default();
            files.sort();
            files
        }
    };
    files.retain(|file| {
        let extension = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        file.is_file() && ["opus", "ogg", "mp3", "flac", "m4a", "wav", "webm"].contains(&extension.as_str())
    });
    let _ = std::fs::create_dir_all(covers);
    let mut tracks = Vec::new();
    for round in 0..ROUNDS {
        for (index, file) in files.iter().enumerate() {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("track");
            let safe: String = stem.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(40).collect();
            let picture = covers.join(format!("{index}.bmp"));
            if !picture.exists() {
                let _ = std::fs::write(&picture, cover(index));
            }
            // (Through JSON: the cover's type is not this crate's to name.)
            let track = serde_json::from_value::<Track>(serde_json::json!({
                "id": if round == 0 { format!("fixture-{safe}") } else { format!("fixture-{safe}-{round}") },
                "title": stem.replace('-', " "),
                "artists": [{ "name": "Kinora test tones", "channel_id": null }],
                "album": null,
                "duration": null,
                "thumbnail": format!("file://{}", picture.display()),
                "year": null,
                "kind": "song",
            }));
            match track {
                Ok(track) => tracks.push((track, file.clone())),
                Err(e) => eprintln!("DJ: fixture {}: {e}", file.display()),
            }
        }
    }
    tracks
}

/// The engine `KQ_DJ_FIXTURES` asks for, if it does.
pub fn from_env() -> Option<Result<Box<dyn DjDriver>, String>> {
    let folder = PathBuf::from(std::env::var_os("KQ_DJ_FIXTURES").filter(|folder| !folder.is_empty())?);
    Some(engine(&folder))
}

fn engine(folder: &Path) -> Result<Box<dyn DjDriver>, String> {
    let cache = waveform::cache_dir();
    let tracks = tracks_of(folder, &cache.join("fixture-covers"));
    if tracks.is_empty() {
        return Err(format!("no audio files in {}", folder.display()));
    }
    let streams = tracks.clone();
    decks_bridge::set_streams(Box::new(move |id| file_of(&streams, id)));
    let real = CoreServices::new(cache, AccountConfig::anonymous(), Arc::new(MpvDecoder))?;
    let mut engine = DjEngine::new(MpvDeck::new()?, MpvDeck::new()?, Arc::new(LocalServices { tracks, real }));
    engine.command(Command::SetMaster(0.064));
    for word in std::env::var("KQ_DJ_FIXTURE_SET").unwrap_or_default().split(',') {
        match word.trim() {
            "match" => engine.command(Command::SetMatchBeats(true)),
            "entry" => engine.command(Command::SetStartOnBeat(true)),
            word => {
                if let Some(seconds) = word.strip_prefix("fade=").and_then(|s| s.parse().ok()) {
                    engine.command(Command::SetCrossfade(seconds));
                }
            }
        }
    }
    engine.command(Command::Start(DjSeed::MyMix));
    Ok(Box::new(engine))
}
