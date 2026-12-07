//! The Decks view's data, for the app: what `decks_bridge` gives QML, without
//! Qt and without drawing (the app draws with Skia).
//!
//! - `kinora_decks_watch(on)`: the view opened or closed. Open, the engine
//!   fills in both decks and their waveforms are decoded; closed, nothing runs.
//! - `kinora_decks()`: both decks now (JSON), with each track's analysis.
//! - `kinora_waveform(id)`: a track's waveform so far, as base64 bytes, four
//!   per bin (peak, low, mid, high; 0 = unknown), 50 bins a second.

use std::ffi::c_char;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, OnceLock};

use kinora_core::beats::BeatGrid;
use serde::Serialize;

use crate::engine::api::{self, BeatView, DeckView, Phase};
use crate::structure::{self, Section, Structure};
use crate::waveform::{self, Look, PER_SECOND, Progress, Want, Waveforms};

static WAVEFORMS: OnceLock<Waveforms> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State::new());

struct State {
    open: bool,
    ids: [String; 2],
    structures: [Option<Structure>; 2],
    asked: [bool; 2],
    coming: [Option<Receiver<Option<Structure>>>; 2],
}

impl State {
    const fn new() -> Self {
        Self { open: false, ids: [String::new(), String::new()], structures: [None, None], asked: [false; 2], coming: [None, None] }
    }
}

/// Where the waveforms find a track's stream; set once at start.
pub fn install(resolve: waveform::Resolver) {
    let _ = WAVEFORMS.set(Waveforms::new(
        waveform::cache_dir().join("waveforms"),
        std::sync::Arc::new(crate::engine::decode::MpvDecoder),
        resolve,
        waveform::connection_is_metered,
    ));
}

#[derive(Serialize)]
struct Analysis {
    bpm: f64,
    downbeat: f64,
    bars_sure: bool,
    phrase_bars: u32,
    sections: Vec<Section>,
    drop: Option<f64>,
    outro: Option<f64>,
}

#[derive(Serialize)]
struct Deck {
    #[serde(flatten)]
    view: DeckView,
    wave: Progress,
    /// Seconds of the waveform known so far.
    wave_seconds: f64,
    analysis: Option<Analysis>,
}

#[derive(Serialize)]
struct Decks {
    phase: Phase,
    mix: f64,
    beat: BeatView,
    /// Where the crossfader stands between A (0) and B (1), from the gains.
    fader: Option<f64>,
    decks: Vec<Deck>,
}

fn read_structure(waveforms: &Waveforms, id: &str, grid: BeatGrid) -> Option<Receiver<Option<Structure>>> {
    let (send, receive) = channel();
    let (waveforms, id) = (waveforms.clone(), id.to_owned());
    std::thread::Builder::new()
        .name("kq-structure".into())
        .spawn(move || {
            let dir = waveform::cache_dir().join("structure");
            let found = structure::load(&dir, &id).or_else(|| {
                let found = structure::analyse(&waveforms.whole_bins(&id)?, &grid)?;
                let _ = structure::store(&dir, &id, &found);
                Some(found)
            });
            let _ = send.send(found);
        })
        .ok()?;
    Some(receive)
}

pub fn watch(on: bool) {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if state.open == on {
        return;
    }
    state.open = on;
    api::watch_decks(on);
    if let Some(waveforms) = WAVEFORMS.get() {
        waveforms.set_open(on);
    }
}

pub fn now(snapshot: &api::Snapshot) -> String {
    let Some(waveforms) = WAVEFORMS.get() else { return r#"{"error":"no waveforms"}"#.into() };
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if snapshot.decks.len() != 2 {
        return serde_json::json!({ "phase": snapshot.phase, "decks": [] }).to_string();
    }
    // The heard deck's waveform first.
    let heard = snapshot.decks.iter().position(|deck| deck.gain > 0.0 && deck.track.is_some()).unwrap_or(0);
    let wants: Vec<Want> = [heard, 1 - heard]
        .into_iter()
        .filter_map(|index| {
            let deck = &snapshot.decks[index];
            deck.track.as_ref().map(|track| Want { id: track.id.clone(), length: deck.duration, position: deck.position })
        })
        .collect();
    waveforms.want(&wants);

    let mut decks = Vec::with_capacity(2);
    for (index, view) in snapshot.decks.iter().enumerate() {
        let id = view.track.as_ref().map_or("", |track| track.id.as_str()).to_owned();
        if state.ids[index] != id {
            state.ids[index] = id.clone();
            state.structures[index] = None;
            state.asked[index] = false;
            state.coming[index] = None;
        }
        let look = if id.is_empty() { Look::default() } else { waveforms.look(&id) };
        if !state.asked[index]
            && look.progress == Progress::Whole
            && let Some(grid) = view.grid.filter(BeatGrid::is_usable)
        {
            state.asked[index] = true;
            state.coming[index] = read_structure(waveforms, &id, grid);
        }
        if let Some(answer) = state.coming[index].as_ref().and_then(|coming| coming.try_recv().ok()) {
            state.structures[index] = answer;
            state.coming[index] = None;
        }
        let analysis = state.structures[index].as_ref().map(|found| Analysis {
            bpm: found.bpm,
            downbeat: found.downbeat,
            bars_sure: found.bars_sure,
            phrase_bars: found.phrase_bars,
            sections: found.sections.clone(),
            drop: found.drop,
            outro: found.exit,
        });
        decks.push(Deck { view: view.clone(), wave: look.progress, wave_seconds: look.known_seconds, analysis });
    }
    let (a, b) = (snapshot.decks[0].gain, snapshot.decks[1].gain);
    let fader = (a + b > 1e-6).then(|| b.atan2(a) / std::f64::consts::FRAC_PI_2);
    let out = Decks { phase: snapshot.phase, mix: snapshot.mix, beat: snapshot.beat, fader, decks };
    serde_json::to_string(&out).unwrap_or_else(|e| serde_json::json!({ "error": e.to_string() }).to_string())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8) | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(B64[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

pub fn waveform_of(id: &str) -> String {
    let Some((bins, whole)) = WAVEFORMS.get().and_then(|waveforms| waveforms.bins(id)) else {
        return serde_json::json!({ "id": id, "bins": "", "count": 0, "whole": false, "per_second": PER_SECOND }).to_string();
    };
    let mut bytes = Vec::with_capacity(bins.len() * 4);
    for bin in &bins {
        if bin.known {
            // (0 means unknown: a known silent bin is drawn as 1.)
            bytes.extend([bin.amp.max(1), bin.low, bin.mid, bin.high]);
        } else {
            bytes.extend([0, 0, 0, 0]);
        }
    }
    serde_json::json!({ "id": id, "bins": base64(&bytes), "count": bins.len(), "whole": whole, "per_second": PER_SECOND }).to_string()
}

pub fn text_ptr(text: String) -> *mut c_char {
    std::ffi::CString::new(text.replace('\0', "")).map(std::ffi::CString::into_raw).unwrap_or(std::ptr::null_mut())
}
