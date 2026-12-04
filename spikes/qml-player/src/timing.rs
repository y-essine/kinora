//! `KQ_TIMING=1`: one stderr line per stage of a track, from the moment it was
//! asked for, so the slow stage shows. Costs one atomic read when off.
//!
//! `KQ_TIMING <video id> <stage> +<ms since the track's first stage> (<ms since its last>) <note>`
//!
//! Stages, in the order a track meets them: `asked`, `cached` or `resolved`,
//! `load` (the deck was told), `loaded`, `audible` (the track is heard),
//! `download`, `decode`, `waveform` (whole), `beats`, `sections`, `vocals`, `analysis`
//! (all of it). Stream links never go in a note.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::time::Instant;

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KQ_TIMING").is_some_and(|v| !v.is_empty() && v != "0"))
}

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

/// Call first thing in `main`: app stages count from here.
pub fn begin() {
    let _ = start();
}

static TRACKS: Mutex<Option<HashMap<String, (Instant, Instant)>>> = Mutex::new(None);

/// A stage of a track. The first call for an id starts its clock.
pub fn mark(id: &str, stage: &str) {
    note(id, stage, "");
}

/// [`mark`], with a short note (never a link). Also into the dev log
/// ([`crate::devlog`]): a mix's notes as `mix`, the rest as `track`.
pub fn note(id: &str, stage: &str, note: &str) {
    let kind = if matches!(stage, "mix" | "audible" | "order") { "mix" } else { "track" };
    crate::devlog::line(kind, &format!("{id} {stage} {note}"));
    if !on() {
        return;
    }
    let now = Instant::now();
    let (since_first, since_last) = {
        let mut tracks = TRACKS.lock().unwrap_or_else(|e| e.into_inner());
        let entry = tracks
            .get_or_insert_with(HashMap::new)
            .entry(id.to_owned())
            .or_insert((now, now));
        let times = (now - entry.0, now - entry.1);
        entry.1 = now;
        times
    };
    eprintln!(
        "KQ_TIMING {id} {stage} +{:.0}ms ({:.0}ms) {note}",
        since_first.as_secs_f64() * 1e3,
        since_last.as_secs_f64() * 1e3
    );
}

/// A stage of the application itself, in ms since `main` began.
pub fn app(stage: &str) {
    if !on() {
        return;
    }
    eprintln!("KQ_TIMING app {stage} +{:.0}ms", start().elapsed().as_secs_f64() * 1e3);
}
