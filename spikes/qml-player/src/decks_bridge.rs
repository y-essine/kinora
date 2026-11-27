//! What QML sees of the two decks, for the Decks view.
//!
//! `DecksController` reads the DJ host's latest snapshot when the view asks
//! for a frame, and never otherwise: closed, it runs nothing, the engine
//! leaves [`Snapshot::decks`](crate::engine::api::Snapshot) empty, and no
//! waveform is decoded. Open, each frame moves the two playheads
//! ([`Glide`]) and lays the lanes out ([`Lane`]); the words and numbers
//! that change rarely go to QML as JSON a few times a second.
//!
//! It is also where the user marks a track's bar 1, drop and outro by ear
//! ([`crate::marks`]): the marks go over the analysis here as they do for
//! the engine, which is told to read the track's shape again.

use std::pin::Pin;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use cxx_qt::CxxQtType;
use cxx_qt_lib::{QString, QVector4D};
use kinora_core::beats::{self, BeatGrid};
use serde::Serialize;

use crate::dj_bridge;
use crate::engine::api::{self, BeatView, Command, DeckRole, DeckState, DeckView, GridFrom, Phase, SyncView};
use crate::engine::decode::MpvDecoder;
use crate::marks::{self, Field, Marks};
use crate::structure::{self, Section, Structure};
use crate::waveform::{self, Glide, Lane, Look, Progress, Resolver, Scale, Want, Waveforms};

/// How often the words are brought up to date while the view is open.
const WORDS_EVERY: Duration = Duration::from_millis(100);
/// "Not on this lane", as a pixel.
const NOWHERE: f32 = -1.0e6;

static STREAMS: OnceLock<Resolver> = OnceLock::new();
/// One for the whole run: what was decoded stays when the view closes.
static WAVEFORMS: OnceLock<Waveforms> = OnceLock::new();

/// Where the waveforms find a track's stream, instead of `kinora-core`'s
/// prepared ones. Call it before the view opens; a second call is ignored.
pub fn set_streams(resolve: Resolver) {
    let _ = STREAMS.set(resolve);
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvector4d.h");
        type QVector4D = cxx_qt_lib::QVector4D;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        /// The two decks. `…A` and `…B` are the decks in their fixed order.
        ///
        /// Per frame: `lane` is (first bin, its rest, bins per pixel, how
        /// much the grid counts), `beat` is (beat at the left edge, beats
        /// per pixel, where the track starts and ends in pixels), `marks`
        /// is (entry, fade from, fade to) in pixels, `span` the same in
        /// seconds with the track's length last.
        #[qobject]
        #[qml_element]
        #[qproperty(bool, available)]
        #[qproperty(bool, metered)]
        #[qproperty(QString, info_a)]
        #[qproperty(QString, info_b)]
        #[qproperty(QString, picture_a)]
        #[qproperty(QString, picture_b)]
        #[qproperty(QVector4D, lane_a)]
        #[qproperty(QVector4D, lane_b)]
        #[qproperty(QVector4D, beat_a)]
        #[qproperty(QVector4D, beat_b)]
        #[qproperty(QVector4D, marks_a)]
        #[qproperty(QVector4D, marks_b)]
        #[qproperty(QVector4D, span_a)]
        #[qproperty(QVector4D, span_b)]
        #[qproperty(f64, position_a)]
        #[qproperty(f64, position_b)]
        #[qproperty(f64, rate_a)]
        #[qproperty(f64, rate_b)]
        #[qproperty(f64, gain_a)]
        #[qproperty(f64, gain_b)]
        #[qproperty(QString, status)]
        #[qproperty(bool, has_error)]
        #[qproperty(f64, error_ms)]
        #[qproperty(f64, fader)]
        #[qproperty(f64, mix)]
        #[qproperty(f64, until_mix)]
        type DecksController = super::DecksControllerRust;

        /// The view is shown (and its window seen), or not.
        #[qinvokable]
        fn set_active(self: Pin<&mut Self>, active: bool);
        /// Brings everything up to now, for lanes `width` pixels wide with
        /// the playhead at `playhead` and `per_second` pixels to a second.
        #[qinvokable]
        fn frame(self: Pin<&mut Self>, width: f64, playhead: f64, per_second: f64);
        /// Marks `what` ("bar1", "drop" or "outro") of the track on `deck`
        /// (0 or 1) where its playhead is, on its beat grid; marking the
        /// same place again takes the mark away. Returns what to tell the user.
        #[qinvokable]
        fn mark(self: Pin<&mut Self>, deck: i32, what: &QString) -> QString;
        /// Takes every mark of the track on `deck` away.
        #[qinvokable]
        fn clear_marks(self: Pin<&mut Self>, deck: i32) -> QString;
    }
}

/// What a deck's header says: everything that changes a few times a second
/// at most.
#[derive(Debug, Default, PartialEq, Serialize)]
struct Info {
    id: String,
    title: String,
    artist: String,
    cover: String,
    role: DeckRole,
    state: DeckState,
    ready: bool,
    duration: Option<f64>,
    /// The tempo of the grid, of the track at its own speed.
    bpm: Option<f64>,
    confidence: Option<f64>,
    /// Clear enough for the engine to match by.
    usable: bool,
    /// "intro", "entry", "tail": the engine's; "waveform": read by this
    /// view from the waveform's audio, the engine has none; "none".
    grid_from: &'static str,
    beats_pending: bool,
    /// Where "Start on the Beat" brings it in, and what it found.
    entry: Option<f64>,
    entry_found: Option<String>,
    start: f64,
    wave: Progress,
    wave_seconds: f64,
    wave_kept: bool,
    wave_bins: usize,
    /// Named parts of the track, and how its bars group.
    sections: Vec<Section>,
    bars_sure: bool,
    phrase_bars: u32,
    /// Where it first gets going in full and where its outro starts, as
    /// marked, else as the analysis guessed.
    drop: Option<f64>,
    outro: Option<f64>,
    /// The bar start the user marked.
    bar1: Option<f64>,
    /// Which of "bar1", "drop" and "outro" the user marked: the rest is a guess.
    marked: Vec<&'static str>,
}

/// What stands between the lanes.
#[derive(Debug, Default, PartialEq, Serialize)]
struct Status {
    phase: Phase,
    /// The deck (0 or 1) that is heard, and the one that comes in or is next.
    from: Option<usize>,
    into: Option<usize>,
    sync: SyncView,
    /// The fade has begun and the incoming track waits for its beat.
    held: bool,
    /// Both tempos as the engine compares them: the outgoing one as heard.
    bpm_out: Option<f64>,
    bpm_in: Option<f64>,
    /// The most the engine stretches (0.08: eight percent).
    max_stretch: f64,
    /// How long the fade is, running or planned, in seconds.
    fade: Option<f64>,
    /// How the last fade was matched, once it is over.
    last: BeatView,
}

#[derive(Default)]
pub struct DecksControllerRust {
    available: bool,
    metered: bool,
    info_a: QString,
    info_b: QString,
    picture_a: QString,
    picture_b: QString,
    lane_a: QVector4D,
    lane_b: QVector4D,
    beat_a: QVector4D,
    beat_b: QVector4D,
    marks_a: QVector4D,
    marks_b: QVector4D,
    span_a: QVector4D,
    span_b: QVector4D,
    position_a: f64,
    position_b: f64,
    rate_a: f64,
    rate_b: f64,
    gain_a: f64,
    gain_b: f64,
    status: QString,
    has_error: bool,
    error_ms: f64,
    fader: f64,
    mix: f64,
    until_mix: f64,

    active: bool,
    waveforms: Option<Waveforms>,
    glides: [Glide; 2],
    ids: [String; 2],
    /// The beats this view read for a deck the engine has none for.
    read_here: [Option<BeatGrid>; 2],
    /// The grid each lane was last drawn with: what a mark snaps to when
    /// the track has no analysis yet.
    grids: [Option<BeatGrid>; 2],
    /// What the user marked on each deck's track.
    marks: [Marks; 2],
    /// Bars and sections of each deck's track, once its waveform is whole,
    /// as the analysis found them...
    structures: [Option<Structure>; 2],
    /// ...and with the marks on top: what is drawn.
    shaped: [Option<Structure>; 2],
    structure_asked: [bool; 2],
    structure_coming: [Option<Receiver<Option<Structure>>>; 2],
    last_frame: Option<Instant>,
    last_words: Option<Instant>,
    infos: [Info; 2],
    said: Status,
}

impl Drop for DecksControllerRust {
    /// The view went away while it was open.
    fn drop(&mut self) {
        if self.active {
            api::watch_decks(false);
            if let Some(waveforms) = &self.waveforms {
                waveforms.set_open(false);
            }
        }
    }
}

fn qs(text: &str) -> QString {
    QString::from(text)
}

fn vec4(a: f64, b: f64, c: f64, d: f64) -> QVector4D {
    QVector4D::new(a as f32, b as f32, c as f32, d as f32)
}

fn open_waveforms() -> Waveforms {
    let resolve: Resolver = Box::new(|id| match STREAMS.get() {
        Some(resolve) => resolve(id),
        None => kinora_core::streams::prepared_audio(id),
    });
    Waveforms::new(waveform::cache_dir().join("waveforms"), Arc::new(MpvDecoder), resolve, waveform::connection_is_metered)
}

/// Where the crossfader stands between deck A (0) and deck B (1), from the
/// gains the decks are at: on the equal-power curve, the angle between them.
fn fader_of(gain_a: f64, gain_b: f64) -> Option<f64> {
    (gain_a + gain_b > 1e-6).then(|| gain_b.atan2(gain_a) / std::f64::consts::FRAC_PI_2)
}

/// Reads a track's structure in the background, or takes the kept one.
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

/// Where the marks are kept: beside the analyses, in the cache.
fn marks_dir() -> std::path::PathBuf {
    waveform::cache_dir().join("marks")
}

/// "1:01.5", for a place in a track.
fn place(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// `structure` is the analysis with `marks` already on top.
fn info_of(view: &DeckView, grid: Option<(BeatGrid, &'static str)>, look: &Look, structure: Option<&Structure>, marks: &Marks) -> Info {
    let track = view.track.as_ref();
    Info {
        id: track.map(|track| track.id.clone()).unwrap_or_default(),
        title: track.map(|track| track.title.clone()).unwrap_or_default(),
        artist: track.map(|track| track.artist.clone()).unwrap_or_default(),
        cover: track.and_then(|track| track.cover.clone()).unwrap_or_default(),
        role: view.role,
        state: view.state,
        ready: view.ready,
        duration: view.duration,
        bpm: grid.map(|(grid, _)| grid.bpm),
        confidence: grid.map(|(grid, _)| grid.confidence),
        usable: grid.is_some_and(|(grid, _)| grid.is_usable()),
        grid_from: grid.map_or("none", |(_, from)| from),
        beats_pending: view.beats_pending,
        entry: view.entry.map(|entry| entry.start).filter(|start| *start > 0.0),
        entry_found: view.entry.map(|entry| entry.found.to_string()),
        start: view.start,
        wave: look.progress,
        wave_seconds: look.known_seconds,
        wave_kept: look.kept,
        wave_bins: look.total,
        sections: structure.map(|found| found.sections.clone()).unwrap_or_default(),
        bars_sure: structure.is_some_and(|found| found.bars_sure),
        phrase_bars: structure.map_or(0, |found| found.phrase_bars),
        // (Before its analysis is there, a mark is drawn where it was made.)
        drop: structure.map_or(marks.drop, |found| found.drop),
        outro: structure.map_or(marks.outro, |found| found.exit),
        bar1: marks.bar1.map(|bar1| structure.filter(|found| found.bpm > 1.0).map_or(bar1, |found| marks::nearest(bar1, found.beat(), found.downbeat))),
        marked: Field::ALL.into_iter().filter(|field| marks.get(*field).is_some()).map(Field::name).collect(),
    }
}

fn status_of(decks: &[DeckView], phase: Phase, last: BeatView) -> Status {
    let find = |roles: &[DeckRole]| decks.iter().position(|deck| roles.contains(&deck.role));
    let from = find(&[DeckRole::Live, DeckRole::Outgoing]);
    let into = find(&[DeckRole::Incoming, DeckRole::Next]);
    let (out, inc) = (from.map(|index| &decks[index]), into.map(|index| &decks[index]));
    let usable = |deck: &DeckView| deck.grid.filter(BeatGrid::is_usable);
    Status {
        phase,
        from,
        into,
        sync: inc.map_or(SyncView::None, |deck| deck.sync),
        held: inc.is_some_and(|deck| deck.role == DeckRole::Incoming && deck.state != DeckState::Playing),
        bpm_out: out.and_then(|deck| usable(deck).map(|grid| grid.bpm * deck.rate)),
        bpm_in: inc.and_then(|deck| usable(deck).map(|grid| grid.bpm)),
        max_stretch: beats::MAX_STRETCH,
        fade: out
            .and_then(|deck| deck.fade.map(|(from, to)| (to - from) / deck.rate.max(0.05)))
            .map(|seconds| (seconds * 10.0).round() / 10.0),
        last,
    }
}

impl qobject::DecksController {
    pub fn set_active(mut self: Pin<&mut Self>, active: bool) {
        if self.active == active {
            return;
        }
        api::watch_decks(active);
        let mut rust = self.as_mut().rust_mut();
        rust.active = active;
        rust.last_frame = None;
        rust.last_words = None;
        if active && rust.waveforms.is_none() {
            rust.waveforms = Some(WAVEFORMS.get_or_init(open_waveforms).clone());
        }
        if let Some(waveforms) = &rust.waveforms {
            waveforms.set_open(active);
        }
    }

    pub fn frame(mut self: Pin<&mut Self>, width: f64, playhead: f64, per_second: f64) {
        if !self.active {
            return;
        }
        let Some(host) = dj_bridge::host() else {
            return;
        };
        let (decks, beat, mix, phase) = {
            let snapshot = host.latest.lock().unwrap_or_else(|e| e.into_inner());
            (snapshot.decks.clone(), snapshot.beat, snapshot.mix, snapshot.phase)
        };
        if decks.len() != 2 {
            // (The engine has not ticked since the view opened, or this
            // driver knows nothing of decks.)
            return;
        }
        self.as_mut().set_available(true);

        let now = Instant::now();
        let elapsed = self.last_frame.map_or(0.0, |last| (now - last).as_secs_f64());
        let words = self.last_words.is_none_or(|last| now - last >= WORDS_EVERY);
        let scale = Scale { width, playhead, per_second: per_second.max(1.0) };

        let mut shown = [0.0; 2];
        let mut grids = [None; 2];
        {
            let mut rust = self.as_mut().rust_mut();
            rust.last_frame = Some(now);
            for (index, view) in decks.iter().enumerate() {
                let id = view.track.as_ref().map_or("", |track| track.id.as_str());
                if rust.ids[index] != id {
                    rust.ids[index] = id.to_owned();
                    rust.glides[index] = Glide::default();
                    rust.read_here[index] = None;
                    rust.marks[index] = if id.is_empty() { Marks::default() } else { marks::load(&marks_dir(), id) };
                    rust.structures[index] = None;
                    rust.shaped[index] = None;
                    rust.structure_asked[index] = false;
                    rust.structure_coming[index] = None;
                }
                let playing = view.state == DeckState::Playing;
                shown[index] = rust.glides[index].step(view.position, playing, view.rate, elapsed);
                grids[index] = match (view.grid, view.grid_from) {
                    (Some(grid), GridFrom::Entry) => Some((grid, "entry")),
                    (Some(grid), GridFrom::Tail) => Some((grid, "tail")),
                    (Some(grid), _) => Some((grid, "intro")),
                    (None, _) => rust.read_here[index].map(|grid| (grid, "waveform")),
                };
                rust.grids[index] = grids[index].map(|(grid, _)| grid);
            }
        }

        for (index, view) in decks.iter().enumerate() {
            let lane = Lane { position: shown[index], rate: view.rate };
            let grid = grids[index];
            let downbeat = self.shaped[index].as_ref().filter(|found| found.bars_sure).map(|found| found.downbeat).or(self.marks[index].bar1);
            let uniforms = lane.uniforms_on_bars(&scale, grid.as_ref().map(|(grid, _)| grid), downbeat);
            // The engine's own, clear grid counts in full; one it would not
            // match by, or one only this view read, is drawn fainter.
            let weight = match grid {
                None => 0.0,
                Some((grid, "waveform")) if grid.is_usable() => 0.55,
                Some((grid, _)) if grid.is_usable() => 1.0,
                Some(_) => 0.3,
            };
            let on_track = view.track.is_some();
            let x = |seconds: Option<f64>| seconds.map_or(NOWHERE, |seconds| lane.x_of(&scale, seconds).clamp(-9.0e5, 9.0e5) as f32);
            let entry = view.entry.map(|entry| entry.start).filter(|start| *start > 0.0);
            let (from, to) = (view.fade.map(|fade| fade.0), view.fade.map(|fade| fade.1));
            let lane_uniforms = vec4(uniforms.bin, uniforms.bin_rest, uniforms.bins_per_pixel, weight);
            let beat_uniforms = QVector4D::new(
                uniforms.beat as f32,
                uniforms.beats_per_pixel as f32,
                x(on_track.then_some(0.0)),
                x(view.duration.filter(|_| on_track)),
            );
            let marks = QVector4D::new(x(entry), x(from), x(to), 0.0);
            let span = vec4(from.unwrap_or(-1.0), to.unwrap_or(-1.0), entry.unwrap_or(-1.0), view.duration.unwrap_or(0.0));
            if index == 0 {
                self.as_mut().set_lane_a(lane_uniforms);
                self.as_mut().set_beat_a(beat_uniforms);
                self.as_mut().set_marks_a(marks);
                self.as_mut().set_span_a(span);
                self.as_mut().set_position_a(shown[index]);
                self.as_mut().set_rate_a(view.rate);
                self.as_mut().set_gain_a(view.gain);
            } else {
                self.as_mut().set_lane_b(lane_uniforms);
                self.as_mut().set_beat_b(beat_uniforms);
                self.as_mut().set_marks_b(marks);
                self.as_mut().set_span_b(span);
                self.as_mut().set_position_b(shown[index]);
                self.as_mut().set_rate_b(view.rate);
                self.as_mut().set_gain_b(view.gain);
            }
        }

        // The distance between the beats is the engine's own reading, and
        // only while a matched fade runs.
        let fading_matched = phase == Phase::Mixing && beat.matched;
        let error = beat.error_ms.filter(|_| fading_matched);
        self.as_mut().set_has_error(error.is_some());
        if let Some(error) = error {
            self.as_mut().set_error_ms(error);
        }
        if let Some(fader) = fader_of(decks[0].gain, decks[1].gain) {
            self.as_mut().set_fader(fader);
        }
        self.as_mut().set_mix(mix);

        if words {
            self.words(&decks, grids, phase, beat, now);
        }
    }

    pub fn mark(mut self: Pin<&mut Self>, deck: i32, what: &QString) -> QString {
        let (Some(field), Some(index)) = (Field::named(&what.to_string()), usize::try_from(deck).ok().filter(|index| *index < 2)) else {
            return QString::default();
        };
        let letter = if index == 0 { "A" } else { "B" };
        let id = self.ids[index].clone();
        if id.is_empty() {
            return qs(&format!("Nothing on deck {letter} to mark"));
        }
        // The analysis's own beats when it has them (the whole track's),
        // else the grid the lane is drawn with.
        let grid = self.structures[index]
            .as_ref()
            .filter(|found| found.bpm.is_finite() && found.bpm > 1.0)
            .map(|found| (found.bpm, found.downbeat))
            .or(self.grids[index].filter(|grid| grid.bpm.is_finite() && grid.bpm > 1.0).map(|grid| (grid.bpm, grid.anchor)));
        let Some((bpm, downbeat)) = grid else {
            return qs(&format!("Deck {letter} has no beat grid yet: nothing to mark by"));
        };
        let position = if index == 0 { self.position_a } else { self.position_b };
        let mut marked = self.marks[index];
        let now = marked.mark(field, position, bpm, downbeat);
        let said = match now {
            Some(at) => format!("Deck {letter} · {} marked at {} · again to undo", field.label(), place(at)),
            None => format!("Deck {letter} · {} mark removed", field.label()),
        };
        self.as_mut().keep_marks(index, &id, marked).map_or_else(|e| qs(&format!("The mark could not be kept: {e}")), |()| qs(&said))
    }

    pub fn clear_marks(mut self: Pin<&mut Self>, deck: i32) -> QString {
        let Some(index) = usize::try_from(deck).ok().filter(|index| *index < 2) else {
            return QString::default();
        };
        let id = self.ids[index].clone();
        if id.is_empty() || self.marks[index].is_empty() {
            return QString::default();
        }
        let said = format!("Deck {} · marks removed: the analysis's guesses again", if index == 0 { "A" } else { "B" });
        self.as_mut().keep_marks(index, &id, Marks::default()).map_or_else(|e| qs(&format!("The marks could not be removed: {e}")), |()| qs(&said))
    }

    /// Keeps `marks` for the track on deck `index`, draws by them from the
    /// next frame and has the engine mix by them.
    fn keep_marks(mut self: Pin<&mut Self>, index: usize, id: &str, marks: Marks) -> std::io::Result<()> {
        marks::store(&marks_dir(), id, &marks)?;
        let mut rust = self.as_mut().rust_mut();
        // (The same track may be on the other deck too.)
        for deck in [index, 1 - index] {
            if rust.ids[deck] == id {
                rust.marks[deck] = marks;
                rust.shaped[deck] = rust.structures[deck].clone().map(|found| marks.over(found));
            }
        }
        rust.last_words = None;
        if let Some(host) = dj_bridge::host() {
            let _ = host.commands.send(Command::Reshape(id.to_owned()));
        }
        Ok(())
    }

    /// The headers, the status and the waveforms: what does not need a frame.
    fn words(mut self: Pin<&mut Self>, decks: &[DeckView], grids: [Option<(BeatGrid, &'static str)>; 2], phase: Phase, beat: BeatView, now: Instant) {
        let Some(waveforms) = self.waveforms.clone() else {
            return;
        };
        // The deck that is heard first: its waveform matters most.
        let heard = decks.iter().position(|deck| matches!(deck.role, DeckRole::Live | DeckRole::Outgoing)).unwrap_or(0);
        let wants: Vec<Want> = [heard, 1 - heard]
            .into_iter()
            .filter_map(|index| {
                let view = &decks[index];
                let track = view.track.as_ref()?;
                Some(Want { id: track.id.clone(), length: view.duration, position: view.position })
            })
            .collect();
        waveforms.want(&wants);
        self.as_mut().set_metered(waveforms.metered());

        let mut infos = Vec::with_capacity(2);
        let mut read_here = [None; 2];
        for (index, view) in decks.iter().enumerate() {
            let id = view.track.as_ref().map_or("", |track| track.id.as_str());
            let look = if id.is_empty() { Look::default() } else { waveforms.look(id) };
            if view.grid.is_none() && !id.is_empty() {
                read_here[index] = waveforms.beats_near(id, view.position);
            }
            let picture = look.picture.as_ref().map(|path| format!("file://{}", path.display())).unwrap_or_default();
            if index == 0 {
                if self.picture_a.to_string() != picture {
                    self.as_mut().set_picture_a(qs(&picture));
                }
            } else if self.picture_b.to_string() != picture {
                self.as_mut().set_picture_b(qs(&picture));
            }
            {
                let mut rust = self.as_mut().rust_mut();
                if !rust.structure_asked[index]
                    && look.progress == Progress::Whole
                    && let Some((grid, _)) = grids[index].filter(|(grid, _)| grid.is_usable())
                {
                    rust.structure_asked[index] = true;
                    rust.structure_coming[index] = read_structure(&waveforms, id, grid);
                }
                let answer = rust.structure_coming[index].as_ref().and_then(|coming| coming.try_recv().ok());
                if let Some(answer) = answer {
                    rust.shaped[index] = answer.clone().map(|found| rust.marks[index].over(found));
                    rust.structures[index] = answer;
                    rust.structure_coming[index] = None;
                }
            }
            infos.push(info_of(view, grids[index], &look, self.shaped[index].as_ref(), &self.marks[index]));
        }
        let status = status_of(decks, phase, beat);
        let until = status
            .from
            .map(|index| &decks[index])
            .filter(|deck| deck.role == DeckRole::Live && status.into.is_some_and(|into| decks[into].role == DeckRole::Next))
            .and_then(|deck| deck.fade.map(|(from, _)| ((from - deck.position) / deck.rate.max(0.05)).max(0.0)))
            .map_or(-1.0, |seconds| (seconds * 10.0).round() / 10.0);
        self.as_mut().set_until_mix(until);

        if infos[0] != self.infos[0] || self.info_a.is_empty() {
            self.as_mut().set_info_a(qs(&json(&infos[0])));
        }
        if infos[1] != self.infos[1] || self.info_b.is_empty() {
            self.as_mut().set_info_b(qs(&json(&infos[1])));
        }
        if status != self.said || self.status.is_empty() {
            self.as_mut().set_status(qs(&json(&status)));
        }
        let mut rust = self.as_mut().rust_mut();
        rust.last_words = Some(now);
        rust.read_here = read_here;
        let mut infos = infos.into_iter();
        if let (Some(a), Some(b)) = (infos.next(), infos.next()) {
            rust.infos = [a, b];
        }
        rust.said = status;
    }
}

fn json(value: &impl Serialize) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

#[cfg(test)]
mod tests {
    use kinora_core::beats::{Entry, EntryFound};

    use super::*;
    use crate::engine::api::TrackView;

    fn deck(id: &str, role: DeckRole, bpm: Option<f64>) -> DeckView {
        DeckView {
            track: Some(TrackView { id: id.to_owned(), title: format!("Song {id}"), ..TrackView::default() }),
            role,
            state: DeckState::Playing,
            rate: 1.0,
            duration: Some(200.0),
            grid: bpm.map(|bpm| BeatGrid { bpm, anchor: 0.0, confidence: 0.8 }),
            ..DeckView::default()
        }
    }

    #[test]
    fn the_fader_follows_the_gains_on_the_decks() {
        assert_eq!(fader_of(0.0, 0.0), None, "silence leaves it where it was");
        assert_eq!(fader_of(0.8, 0.0), Some(0.0));
        assert!((fader_of(0.0, 0.3).unwrap() - 1.0).abs() < 1e-12);
        // Any point of the equal-power curve, at any master volume.
        for step in 0..=20 {
            let p = f64::from(step) / 20.0;
            let gains = kinora_core::dj::equal_power(p);
            let fader = fader_of(gains.outgoing * 0.37, gains.incoming * 0.37).unwrap();
            assert!((fader - p).abs() < 1e-9, "{p}: {fader}");
            let back = fader_of(gains.incoming, gains.outgoing).unwrap();
            assert!((back - (1.0 - p)).abs() < 1e-9, "B to A");
        }
    }

    #[test]
    fn the_status_names_the_decks_and_compares_the_tempos_as_heard() {
        let mut a = deck("a", DeckRole::Outgoing, Some(124.0));
        a.rate = 120.0 / 124.0;
        a.fade = Some((180.0, 180.0 + 6.0 * a.rate));
        let mut b = deck("b", DeckRole::Incoming, Some(118.0));
        b.sync = SyncView::Matched { rate: 120.0 / 118.0, multiple: 1.0, forecast: false };
        let status = status_of(&[b.clone(), a.clone()], Phase::Mixing, BeatView::default());
        assert_eq!((status.from, status.into), (Some(1), Some(0)));
        assert!((status.bpm_out.unwrap() - 120.0).abs() < 1e-9);
        assert_eq!(status.bpm_in, Some(118.0));
        assert_eq!(status.fade, Some(6.0));
        assert!(!status.held);
        assert_eq!(status.sync, b.sync);
        b.state = DeckState::Paused;
        assert!(status_of(&[b, a], Phase::Playing, BeatView::default()).held);
        // A grid too vague to match by is no tempo to show as one.
        let mut vague = deck("c", DeckRole::Live, Some(90.0));
        vague.grid.as_mut().unwrap().confidence = 0.02;
        let status = status_of(&[vague, DeckView::default()], Phase::Playing, BeatView::default());
        assert_eq!((status.bpm_out, status.into, status.sync), (None, None, SyncView::None));
    }

    #[test]
    fn a_header_says_where_its_grid_is_from() {
        let mut view = deck("a", DeckRole::Next, Some(124.0));
        view.entry = Some(Entry { start: 8.0, grid: view.grid, found: EntryFound::Later { beats_in: Some(16) } });
        let look = Look { progress: Progress::Whole, known_seconds: 200.0, total: 10_000, ..Look::default() };
        let info = info_of(&view, view.grid.map(|grid| (grid, "entry")), &look, None, &Marks::default());
        assert_eq!((info.bpm, info.usable, info.grid_from), (Some(124.0), true, "entry"));
        assert_eq!(info.entry, Some(8.0));
        assert_eq!(info.entry_found.as_deref(), Some("the beat comes in 16 beats in"));
        assert_eq!((info.wave, info.wave_bins), (Progress::Whole, 10_000));
        // No grid anywhere: none is shown.
        let info = info_of(&deck("b", DeckRole::Live, None), None, &Look::default(), None, &Marks::default());
        assert_eq!((info.bpm, info.usable, info.grid_from), (None, false, "none"));
        let json = json(&info);
        assert!(json.contains("\"role\":\"live\"") && json.contains("\"wave\":\"waiting\""), "{json}");
    }

    #[test]
    fn a_header_says_what_is_marked_and_what_is_guessed() {
        let view = deck("a", DeckRole::Live, Some(120.0));
        let look = Look::default();
        let mut guessed = Structure::none();
        (guessed.bpm, guessed.downbeat, guessed.drop, guessed.exit) = (120.0, 0.5, Some(32.5), Some(160.5));
        // Nothing marked: the guesses, named as such.
        let info = info_of(&view, None, &look, Some(&guessed), &Marks::default());
        assert_eq!((info.drop, info.outro, info.bar1, info.marked.len()), (Some(32.5), Some(160.5), None, 0));
        // Bar 1 and the drop marked: those two are the user's, the outro still a guess on the new bars.
        let mut marks = Marks::default();
        marks.mark(Field::Bar1, 61.1, 120.0, 0.5);
        marks.mark(Field::Drop, 49.2, 120.0, 0.5);
        let info = info_of(&view, None, &look, Some(&marks.over(guessed)), &marks);
        assert_eq!((info.drop, info.outro, info.bar1), (Some(49.0), Some(161.0), Some(61.0)));
        assert_eq!((info.marked.clone(), info.bars_sure), (vec!["bar1", "drop"], true));
        assert!(json(&info).contains("\"marked\":[\"bar1\",\"drop\"]"));
        // A track with no analysis yet shows its marks where they were made.
        let info = info_of(&view, None, &look, None, &marks);
        assert_eq!((info.drop, info.outro, info.bar1), (Some(49.0), None, Some(61.0)));
        assert_eq!(place(61.04), "1:01.0");
        assert_eq!(place(179.96), "3:00.0");
    }

    #[test]
    fn a_picture_row_is_what_the_shader_expects() {
        // `qml/shaders/waveform.frag` has these as constants.
        assert_eq!((waveform::ROW, waveform::OVERVIEW_ROWS, waveform::PER_SECOND), (1024, 2, 50.0));
    }
}
