//! One pass over a song's local file: its waveform, beats, entry, bars and
//! sections all come from the same decode.
//!
//! The file (see [`crate::audio_cache`]) is decoded once, mono at the analysis
//! rate, by the engine's [`Decoder`], on one low-priority thread (nice 19, so
//! playback never stutters). While it decodes, the waveform's bins are
//! published for the Decks view to draw (`live`). When it is decoded:
//!
//! 1. the beats of the start, the entry for "Start on the Beat" and the beats
//!    of every 30-second piece are read (in parallel) and the first two kept
//!    where the engine looks for them ([`beats::store`]);
//! 2. the whole waveform is kept as the Decks view keeps its own
//!    ([`waveform::keep`]), so it opens with it, also in the next run;
//! 3. the sections are read from the bins, the bars in which someone sings
//!    from the audio, and both kept ([`structure::store`]).
//!
//! Nothing here downloads: a song whose file is not there is the old piece
//! decoder's business (a metered connection, or a failed download).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use kinora_core::beats::{self, BeatGrid, TrackBeats};

use crate::engine::api::Decoder;
use crate::structure;
use crate::timing;
use crate::waveform::{self, Bin, PER_SECOND, Reader};

/// A song is given up on after decoding this long.
const DECODE_TIMEOUT: Duration = Duration::from_secs(120);
/// The waveform is published at most this often while it decodes.
const PUBLISH_EVERY: Duration = Duration::from_millis(120);
/// The beats of every piece of this many seconds are kept with the waveform.
const PIECE: f64 = 30.0;
/// The longest song that is analysed, in seconds.
const LONGEST: f64 = 3600.0;

/// Where the results are kept.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub waves: PathBuf,
    pub beats: PathBuf,
    pub structure: PathBuf,
}

impl Dirs {
    pub fn under(cache: &Path) -> Self {
        Self {
            waves: cache.join("waveforms"),
            beats: cache.join("beats"),
            structure: cache.join("structure"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing is known (nothing is on its way).
    Unknown,
    /// The file is being fetched, or waits its turn to be read.
    Pending,
    /// Being decoded: bins can be drawn.
    Decoding,
    /// The waveform is whole and kept.
    Wave,
    /// All of it is kept.
    Done,
    /// There will be nothing (no file, or it could not be read).
    Failed,
}

/// What can be drawn of a song that is still being decoded.
#[derive(Debug, Clone)]
pub struct Live {
    /// Grows with each publication.
    pub version: u64,
    pub bins: Arc<Vec<Bin>>,
    pub total: usize,
}

#[derive(Default)]
struct Entry {
    phase: Option<Phase>,
    live: Option<Live>,
    beats: bool,
}

struct Task {
    id: String,
    file: PathBuf,
    length: Option<f64>,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, Entry>,
    queue: VecDeque<Task>,
}

type Listener = Box<dyn Fn() + Send + Sync>;

struct Shared {
    dirs: Dirs,
    decoder: Arc<dyn Decoder>,
    state: Mutex<State>,
    /// The worker waits here for tasks; waiters for [`Phase`] changes too.
    wake: Condvar,
    listeners: Mutex<Vec<Listener>>,
}

#[derive(Clone)]
pub struct Analyser(Arc<Shared>);

static GLOBAL: OnceLock<Analyser> = OnceLock::new();

/// Makes `analyser` the one the Decks view follows. The first call counts.
pub fn install(analyser: Analyser) {
    let _ = GLOBAL.set(analyser);
}

pub fn global() -> Option<&'static Analyser> {
    GLOBAL.get()
}

unsafe extern "C" {
    fn setpriority(which: i32, who: u32, prio: i32) -> i32;
}

/// This thread (and the ones it starts afterwards) at the lowest priority.
fn be_nice() {
    const PRIO_PROCESS: i32 = 0;
    // SAFETY: plain system call; `who` 0 is the calling thread on Linux.
    unsafe { setpriority(PRIO_PROCESS, 0, 19) };
}

/// Light: this thread (and the ones it starts afterwards) only gets the CPU
/// nobody else wants (`SCHED_IDLE`); Full: back to nice 19.
#[cfg(target_os = "linux")]
fn idle_only(on: bool) {
    #[repr(C)]
    struct Param {
        priority: i32,
    }
    unsafe extern "C" {
        fn sched_setscheduler(pid: i32, policy: i32, param: *const Param) -> i32;
    }
    const SCHED_OTHER: i32 = 0;
    const SCHED_IDLE: i32 = 5;
    let param = Param { priority: 0 };
    // SAFETY: plain system call on the calling thread (pid 0) with a valid parameter.
    unsafe { sched_setscheduler(0, if on { SCHED_IDLE } else { SCHED_OTHER }, &param) };
    be_nice();
}

#[cfg(not(target_os = "linux"))]
fn idle_only(_on: bool) {}

impl Analyser {
    pub fn new(dirs: Dirs, decoder: Arc<dyn Decoder>) -> Self {
        let shared = Arc::new(Shared {
            dirs,
            decoder,
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
            listeners: Mutex::new(Vec::new()),
        });
        let worker = shared.clone();
        let _ = std::thread::Builder::new().name("kq-analysis".into()).spawn(move || {
            be_nice();
            worker.run();
        });
        Self(shared)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A song's file is on its way: the waveform view waits for this rather
    /// than reading the song a second time.
    pub fn expect(&self, id: &str) {
        let mut state = self.state();
        let entry = state.entries.entry(id.to_owned()).or_default();
        if matches!(entry.phase, None | Some(Phase::Failed)) {
            entry.phase = Some(Phase::Pending);
        }
    }

    /// The file will not come: whoever waits goes the old way.
    pub fn abandon(&self, id: &str) {
        {
            let mut state = self.state();
            let entry = state.entries.entry(id.to_owned()).or_default();
            if matches!(entry.phase, Some(Phase::Pending)) {
                entry.phase = Some(Phase::Failed);
            }
            state.queue.retain(|task| task.id != id);
        }
        self.changed();
    }

    /// Whether what a song needs is kept already.
    /// The kept structure of a track, once it was analysed.
    pub fn structure(&self, id: &str) -> Option<structure::Structure> {
        structure::load(&self.0.dirs.structure, id)
    }

    pub fn is_kept(&self, id: &str) -> bool {
        beats::load(&self.0.dirs.beats, id).is_some_and(|known| known.entry.is_some())
            && self.0.dirs.waves.join(format!("{id}.json")).exists()
            && structure::load(&self.0.dirs.structure, id).is_some()
    }

    /// Reads a whole file, unless that was done. `urgent`: before the others.
    pub fn submit(&self, id: &str, file: &Path, length: Option<f64>, urgent: bool) {
        if self.is_kept(id) {
            let mut state = self.state();
            let entry = state.entries.entry(id.to_owned()).or_default();
            entry.phase = Some(Phase::Done);
            entry.beats = true;
            drop(state);
            self.changed();
            return;
        }
        {
            let mut state = self.state();
            if let Some(entry) = state.entries.get(id)
                && matches!(entry.phase, Some(Phase::Decoding | Phase::Wave | Phase::Done))
            {
                return;
            }
            state.queue.retain(|task| task.id != id);
            let task = Task { id: id.to_owned(), file: file.to_owned(), length };
            if urgent {
                state.queue.push_front(task);
            } else {
                state.queue.push_back(task);
            }
            state.entries.entry(id.to_owned()).or_default().phase = Some(Phase::Pending);
        }
        self.0.wake.notify_all();
    }

    pub fn phase(&self, id: &str) -> Phase {
        self.state().entries.get(id).and_then(|entry| entry.phase).unwrap_or(Phase::Unknown)
    }

    /// The bins so far, while the song decodes.
    pub fn live(&self, id: &str) -> Option<Live> {
        self.state().entries.get(id)?.live.clone()
    }

    /// Waits until the song's beats are kept (`true`), or there will be none
    /// (`false`), or `timeout` passes (`false`).
    pub fn wait_beats(&self, id: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.state();
        loop {
            match state.entries.get(id) {
                Some(entry) if entry.beats => return true,
                Some(Entry { phase: Some(Phase::Pending | Phase::Decoding | Phase::Wave), .. }) => {}
                _ => return false,
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.0.wake.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// `listener` is called whenever something changed (from any thread; it
    /// should only wake someone).
    pub fn on_change(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.0.listeners.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(listener));
    }

    fn changed(&self) {
        self.0.changed();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn changed(&self) {
        self.wake.notify_all();
        for listener in self.listeners.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            listener();
        }
    }

    fn set(&self, id: &str, change: impl FnOnce(&mut Entry)) {
        change(self.state().entries.entry(id.to_owned()).or_default());
        self.changed();
    }

    fn run(&self) {
        let mut light = false;
        loop {
            let task = {
                let mut state = self.state();
                loop {
                    if let Some(task) = state.queue.pop_front() {
                        break task;
                    }
                    state = self.wake.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            };
            if crate::perf::light() != light {
                light = !light;
                idle_only(light);
            }
            let id = task.id.clone();
            if self.analyse(task).is_none() {
                self.set(&id, |entry| entry.phase = Some(Phase::Failed));
            }
        }
    }

    fn analyse(&self, task: Task) -> Option<()> {
        let Task { id, file, length } = task;
        let rate = beats::ANALYSIS_RATE;
        let uri = file.to_str()?.to_owned();
        self.set(&id, |entry| entry.phase = Some(Phase::Decoding));
        let began = Instant::now();

        // One pass: the bins grow while it decodes.
        let hint = length.map_or(0, |seconds| (seconds * PER_SECOND).ceil() as usize);
        let mut reader = Reader::default();
        let mut bins: Vec<Bin> = Vec::new();
        let mut mono: Vec<f32> = Vec::new();
        // (The first audio is shown at once.)
        let mut published = Instant::now() - PUBLISH_EVERY;
        let decoded = self.decoder.decode_all(&uri, rate, 1, DECODE_TIMEOUT, &mut |samples, start| {
            mono.extend_from_slice(samples);
            reader.feed(samples, 1, rate, start, &mut |index, bin| put(&mut bins, index, bin));
            if published.elapsed() >= PUBLISH_EVERY {
                published = Instant::now();
                self.publish(&id, &bins, hint);
            }
            (mono.len() as f64) < LONGEST * f64::from(rate)
        });
        let decoded = match decoded {
            Ok(seconds) if seconds > 0.5 => seconds,
            Ok(_) => return None,
            Err(e) => {
                eprintln!("DJ: could not read {id} for its waveform: {e}");
                return None;
            }
        };
        reader.finish(&mut |index, bin| put(&mut bins, index, bin));
        let total = ((decoded * PER_SECOND).ceil() as usize).max(bins.len());
        self.publish(&id, &bins, total);
        timing::note(&id, "decode", &format!("{:.0}ms for {decoded:.0}s of audio", began.elapsed().as_secs_f64() * 1e3));

        // The beats: the start, the entry, and every piece.
        let analysed_at = Instant::now();
        let track_length = length.unwrap_or(decoded);
        let pieces = (decoded / PIECE).ceil().max(1.0) as usize;
        let at = |seconds: f64| ((seconds * f64::from(rate)) as usize).min(mono.len());
        let (intro_entry, grids) = std::thread::scope(|scope| {
            let mono = &mono;
            // (Each piece is read apart: the cost is the same as one stretch, in parallel.)
            // (Light: one, beside the entry's.)
            let workers = if crate::perf::light() { 1 } else { std::thread::available_parallelism().map_or(2, usize::from).clamp(1, 4) };
            let handles: Vec<_> = (0..workers)
                .map(|worker| {
                    scope.spawn(move || {
                        (worker..pieces)
                            .step_by(workers)
                            .map(|piece| {
                                let start = piece as f64 * PIECE;
                                let from = at(start);
                                let to = at(start + PIECE);
                                (piece, beats::analyse(&mono[from..to], rate, start, None))
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            let entry = scope.spawn(move || {
                let intro = &mono[..at(beats::INTRO)];
                let window = &mono[..at(beats::ENTRY_WINDOW)];
                let seen = window.len() as f64 / f64::from(rate);
                let known = TrackBeats::new(beats::analyse(intro, rate, 0.0, None), seen)
                    .with_entry(beats::find_entry(window, rate, Some(track_length)));
                known
            });
            let mut grids: Vec<Option<BeatGrid>> = vec![None; pieces];
            for handle in handles {
                for (piece, grid) in handle.join().unwrap_or_default() {
                    grids[piece] = grid;
                }
            }
            (entry.join().ok(), grids)
        });
        let known = intro_entry?;
        if let Err(e) = beats::store(&self.dirs.beats, &id, &known) {
            eprintln!("DJ: could not keep the beats of {id}: {e}");
        }
        self.set(&id, |entry| entry.beats = true);
        timing::note(&id, "beats", &format!("{:.0}ms", analysed_at.elapsed().as_secs_f64() * 1e3));

        // The waveform, as the Decks view keeps it.
        if let Err(e) = waveform::keep(&self.dirs.waves, &id, &bins, total, grids) {
            eprintln!("DJ: could not keep the waveform of {id}: {e}");
            return None;
        }
        self.set(&id, |entry| {
            entry.phase = Some(Phase::Wave);
            // (The kept files have it now.)
            entry.live = None;
        });
        timing::note(&id, "waveform", &format!("{:.0}ms after the decode began", began.elapsed().as_secs_f64() * 1e3));

        // Sections, from the same bins.
        let sections_at = Instant::now();
        // (Also from an intro grid too unsure for a mix: the whole track
        // says better, and how steady it is.)
        let found = known
            .intro
            .filter(|grid| grid.bpm.is_finite() && grid.bpm > 1.0)
            .and_then(|grid| structure::analyse_with(&bins, &grid, Some(&structure::Accents::from_pcm(&mono, rate))))
            .unwrap_or_else(structure::Structure::none);
        // (How loud it is, for mixes at one level.)
        let mut found = found;
        found.loudness = structure::loudness(&mono, rate);
        found.key = crate::key::of(&mono, rate);
        timing::note(&id, "sections", &format!("{:.0}ms", sections_at.elapsed().as_secs_f64() * 1e3));
        // Where it is sung: two voices are never mixed over each other.
        let vocals_at = Instant::now();
        found.hear_vocals(&mono, rate);
        timing::note(&id, "vocals", &format!("{:.0}ms", vocals_at.elapsed().as_secs_f64() * 1e3));
        let _ = structure::store(&self.dirs.structure, &id, &found);
        self.set(&id, |entry| entry.phase = Some(Phase::Done));
        timing::note(&id, "analysis", &format!("{:.0}ms in all", began.elapsed().as_secs_f64() * 1e3));
        Some(())
    }

    fn publish(&self, id: &str, bins: &[Bin], total: usize) {
        let bins = Arc::new(bins.to_vec());
        self.set(id, |entry| {
            let version = entry.live.as_ref().map_or(1, |live| live.version + 1);
            entry.live = Some(Live { version, bins, total: total.max(1) });
        });
    }
}

fn put(bins: &mut Vec<Bin>, index: usize, bin: Bin) {
    if index >= bins.len() {
        bins.resize(index + 1, Bin::default());
    }
    bins[index] = bin;
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::engine::decode::MpvDecoder;
    use crate::engine::api::Pcm;

    fn fixture(name: &str) -> Option<PathBuf> {
        let dir = std::env::var_os("KQ_TEST_FIXTURES")?;
        let path = Path::new(&dir).join(name);
        path.is_file().then_some(path).or_else(|| {
            eprintln!("SKIPPED: no fixture {name}");
            None
        })
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-analysis-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn wait_for(analyser: &Analyser, id: &str, wanted: Phase, seconds: u64) -> bool {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            let phase = analyser.phase(id);
            if phase == wanted || phase == Phase::Failed {
                return phase == wanted;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// `KQ_SONGS=<folder of audio files> cargo test --release -- analyse_real_songs --nocapture`:
    /// what the analysis finds in real songs, one line each (a dev check).
    #[test]
    fn analyse_real_songs() {
        let Some(folder) = std::env::var_os("KQ_SONGS") else {
            return;
        };
        let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)
            .unwrap()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "webm" || ext == "opus" || ext == "m4a"))
            .collect();
        files.sort();
        let cache = scratch("real");
        let dirs = Dirs::under(&cache);
        let analyser = Analyser::new(dirs.clone(), Arc::new(MpvDecoder));
        for file in files {
            let name = file.file_stem().unwrap().to_string_lossy().chars().take(11).collect::<String>();
            let id = format!("{name:_<11}");
            analyser.submit(&id, &file, None, true);
            if !wait_for(&analyser, &id, Phase::Done, 120) {
                println!("{id} not analysed");
                continue;
            }
            let known = beats::load(&dirs.beats, &id);
            let intro = known.as_ref().and_then(|known| known.intro);
            let found = structure::load(&dirs.structure, &id);
            let sections = found.as_ref().map_or(String::new(), |found| {
                found.sections.iter().map(|s| format!("{:.0}:{:?}", s.start, s.kind)).collect::<Vec<_>>().join(" ")
            });
            println!(
                "{id} intro {:.2} conf {:.2} | whole {:.2} down {:.3} sure {} steady {:.3} phrase {} | {sections}",
                intro.map_or(0.0, |g| g.bpm),
                intro.map_or(0.0, |g| g.confidence),
                found.as_ref().map_or(0.0, |f| f.bpm),
                found.as_ref().map_or(0.0, |f| f.downbeat),
                found.as_ref().is_some_and(|f| f.bars_sure),
                found.as_ref().map_or(0.0, |f| f.steady),
                found.as_ref().map_or(0, |f| f.phrase_bars),
            );
            let bar = found.as_ref().map_or(f64::NAN, |f| f.bar());
            let drop = found.as_ref().and_then(|f| f.drop);
            println!(
                "{id}   entry {:.1} | drop {} ({} bars in) | exit {} | {:.1} LUFS | key {}",
                known.as_ref().map_or(0.0, |k| k.entry_start()),
                drop.map_or("none".to_owned(), |d| format!("{d:.1}")),
                drop.zip(found.as_ref()).map_or("-".to_owned(), |(d, f)| format!("{:.0}", (d - f.downbeat.rem_euclid(bar)) / bar)),
                found.as_ref().and_then(|f| f.exit).map_or("none".to_owned(), |e| format!("{e:.1}")),
                found.as_ref().and_then(|f| f.loudness).unwrap_or(f64::NAN),
                found.as_ref().and_then(|f| f.key).map_or("none".to_owned(), |(k, margin)| {
                    let (n, l) = k.camelot();
                    format!("{n}{l} ({} {}) margin {margin:.3}", ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"][k.tonic as usize], if k.minor { "minor" } else { "major" })
                }),
            );
            // Where its phrases are counted from, and the bars its parts start on.
            if let Some(found) = found.as_ref().filter(|found| found.bpm > 1.0) {
                let in_bars = |at: f64| ((at - found.downbeat.rem_euclid(bar)) / bar).round();
                let starts: Vec<String> = found.sections.iter().skip(1).map(|section| format!("{:.0}", in_bars(section.start))).collect();
                println!("{id}   phrases of {} from bar {:.0} | parts from bars {}", found.phrase_bars, in_bars(found.phrase_from), starts.join(" "));
            }
            // How sung each bar is (in hundredths), then the sung parts in bars.
            if let Some(found) = found.as_ref().filter(|found| !found.vocal.is_empty()) {
                let bars: Vec<String> = found.vocal.iter().map(|bar| format!("{:.0}", bar * 100.0)).collect();
                let parts: Vec<String> = found
                    .sung()
                    .iter()
                    .map(|(start, end)| format!("{:.0}-{:.0}", (start - found.vocal_from) / bar, (end - found.vocal_from) / bar))
                    .collect();
                println!("{id}   vocal from {:.3}: {}", found.vocal_from, bars.join(" "));
                println!("{id}   sung bars {}", if parts.is_empty() { "none".to_owned() } else { parts.join(" ") });
            }
        }
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn one_pass_gives_the_waveform_beats_entry_and_sections() {
        let Some(song) = fixture("song-128bpm.opus") else {
            return;
        };
        let cache = scratch("song");
        let dirs = Dirs::under(&cache);
        let analyser = Analyser::new(dirs.clone(), Arc::new(MpvDecoder));
        let changes = Arc::new(AtomicUsize::new(0));
        let counted = changes.clone();
        analyser.on_change(move || {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        let mut seen = std::collections::HashSet::new();
        analyser.expect("songsongsong");
        assert_eq!(analyser.phase("songsongsong"), Phase::Pending);
        let started = Instant::now();
        analyser.submit("songsongsong", &song, None, true);
        let end = Instant::now() + Duration::from_secs(30);
        while analyser.phase("songsongsong") != Phase::Done && Instant::now() < end {
            if let Some(live) = analyser.live("songsongsong") {
                seen.insert(live.version);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let took = started.elapsed();
        eprintln!("one pass over 100 s of audio: {took:?}, {} publications", seen.len());
        assert_eq!(analyser.phase("songsongsong"), Phase::Done);
        assert!(took < Duration::from_secs(4), "{took:?}");
        assert!(changes.load(Ordering::SeqCst) >= 4, "listeners hear every step");
        assert!(analyser.wait_beats("songsongsong", Duration::from_millis(10)));

        // The beats where the engine looks for them: 128 BPM, an entry after the intro.
        let known = beats::load(&dirs.beats, "songsongsong").expect("beats kept");
        let intro = known.intro.expect("a grid");
        assert!((intro.bpm - 128.0).abs() < 1.0, "{}", intro.bpm);
        let entry = known.entry.expect("an entry was looked for");
        assert!(entry.start > 5.0 && entry.start < 30.0, "drums come in at 15 s: {}", entry.start);

        // The waveform as the Decks view keeps it: all bins known, loud in the drops.
        let bins = waveform::kept_bins(&dirs.waves, "songsongsong").expect("waveform kept");
        assert!(bins.len() >= 4990 && bins.len() <= 5010, "{} bins", bins.len());
        let known_share = bins.iter().filter(|bin| bin.known).count() as f64 / bins.len() as f64;
        assert!(known_share > 0.99, "{known_share}");
        let level = |from: usize, to: usize| bins[from..to].iter().map(|bin| f64::from(bin.low)).sum::<f64>() / (to - from) as f64;
        assert!(level(30 * 50, 40 * 50) > level(2 * 50, 10 * 50) + 20.0, "the drop is louder than the intro");
        assert!(waveform::kept_grid(&dirs.waves, "songsongsong").is_some_and(|grid| (grid.bpm - 128.0).abs() < 1.0));

        // Sections from the same bins.
        let found = structure::load(&dirs.structure, "songsongsong").expect("sections kept");
        assert!(found.sections.len() >= 3, "{:?}", found.sections);

        // Asked again, nothing is read: it is kept.
        assert!(analyser.is_kept("songsongsong"));
        let again = Analyser::new(dirs, Arc::new(MpvDecoder));
        again.submit("songsongsong", &song, None, false);
        assert_eq!(again.phase("songsongsong"), Phase::Done);
        let _ = std::fs::remove_dir_all(&cache);
    }

    #[test]
    fn the_bins_of_one_pass_are_the_bins_of_one_decode() {
        let Some(track) = fixture("a-120bpm.opus") else {
            return;
        };
        let uri = track.to_str().unwrap();
        let rate = beats::ANALYSIS_RATE;
        let whole = MpvDecoder.decode(uri, 0.0, 200.0, rate, 1, Duration::from_secs(30)).unwrap();
        let (mut reference, mut reader) = (Vec::new(), Reader::default());
        reader.feed(&whole.samples, 1, rate, 0.0, &mut |index, bin| put(&mut reference, index, bin));
        reader.finish(&mut |index, bin| put(&mut reference, index, bin));

        let (mut streamed, mut reader, mut chunks) = (Vec::new(), Reader::default(), 0);
        let seconds = MpvDecoder
            .decode_all(uri, rate, 1, Duration::from_secs(30), &mut |samples, start| {
                chunks += 1;
                reader.feed(samples, 1, rate, start, &mut |index, bin| put(&mut streamed, index, bin));
                true
            })
            .unwrap();
        reader.finish(&mut |index, bin| put(&mut streamed, index, bin));
        assert!((seconds - 100.0).abs() < 0.1, "{seconds}");
        assert!(chunks > 1, "the audio comes in pieces while it is decoded: {chunks}");
        assert_eq!(streamed.len(), reference.len());
        let differing = streamed.iter().zip(&reference).filter(|(a, b)| a != b).count();
        let most = streamed.iter().zip(&reference).map(|(a, b)| a.amp.abs_diff(b.amp).max(a.low.abs_diff(b.low))).max();
        eprintln!("{differing} of {} bins differ, by {most:?} at most", reference.len());
        // (A decode that stops at an `end` and one that goes on differ in the last bit of resampling.)
        assert!(differing * 20 <= reference.len() && most.unwrap_or(0) <= 8, "{differing} bins differ by {most:?}");
    }

    /// Decodes pieces of a made-up track that ends at 70 s.
    struct Short;

    impl Decoder for Short {
        fn decode(&self, _uri: &str, start: f64, seconds: f64, rate: u32, _channels: usize, _timeout: Duration) -> Result<Pcm, String> {
            if start >= 70.0 {
                return Err("past the end".into());
            }
            let length = seconds.min(70.0 - start);
            let samples = (0..(length * f64::from(rate)) as usize).map(|i| ((start + i as f64 / f64::from(rate)) * 6.0).sin() as f32 * 0.3).collect();
            Ok(Pcm { samples, rate, channels: 1, start })
        }
    }

    #[test]
    fn a_decoder_that_only_does_pieces_still_gives_a_whole_track() {
        let mut total = 0usize;
        let mut starts = Vec::new();
        let seconds = Short
            .decode_all("x", 11_025, 1, Duration::from_secs(5), &mut |samples, start| {
                total += samples.len();
                starts.push(start);
                true
            })
            .unwrap();
        assert!((seconds - 70.0).abs() < 0.01 && total == 70 * 11_025, "{seconds} {total}");
        assert_eq!(starts, [0.0, 30.0, 60.0]);
        assert!(Short.decode_all("x", 11_025, 1, Duration::from_secs(5), &mut |_, _| false).is_ok());
    }

    #[test]
    fn a_file_that_cannot_be_read_fails_and_the_view_goes_the_old_way() {
        let cache = scratch("missing");
        let analyser = Analyser::new(Dirs::under(&cache), Arc::new(MpvDecoder));
        analyser.expect("missingmiss");
        analyser.submit("missingmiss", Path::new("/nonexistent/kinora.opus"), None, false);
        assert!(!wait_for(&analyser, "missingmiss", Phase::Done, 10));
        assert_eq!(analyser.phase("missingmiss"), Phase::Failed);
        assert!(!analyser.wait_beats("missingmiss", Duration::from_secs(1)));
        assert_eq!(analyser.phase("neverheardof"), Phase::Unknown);
        assert!(!analyser.wait_beats("neverheardof", Duration::from_secs(1)));

        // A download that fails frees the waveform view too.
        analyser.expect("downloadfail");
        assert_eq!(analyser.phase("downloadfail"), Phase::Pending);
        analyser.abandon("downloadfail");
        assert_eq!(analyser.phase("downloadfail"), Phase::Failed);
        let _ = std::fs::remove_dir_all(&cache);
    }
}
