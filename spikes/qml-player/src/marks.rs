//! What the user marked on a track by ear: its bar 1, its first drop and
//! where its outro starts.
//!
//! The analysis ([`crate::structure`]) guesses these; a mark is the truth.
//! Marks are kept in a file of their own (`marks/<id>.json` in the cache),
//! never inside the kept analysis: a new version of the analysis reads every
//! track again and the marks go on top of whatever it finds
//! ([`Marks::over`]). They are also what the detectors are measured against
//! ([`compare`], `dev/marks-eval.sh`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::structure::{Kind, Section, Structure};

/// Of the file, not of the analysis: marks outlive every analysis.
const VERSION: u32 = 1;
const BEATS_PER_BAR: f64 = 4.0;
/// A mark made this close (in beats) to the one that is there takes it away
/// again: marking twice is the undo.
const SAME_PLACE: f64 = 0.25;
/// The detector's bar 1 agrees with a mark when it is the same beat of the
/// bar: less than half a beat away.
pub const BAR1_WITHIN: f64 = 0.5;
/// Its drop or outro agrees when it is at most this many bars from the mark
/// (a hair more: both sit on bar lines).
pub const PLACE_WITHIN: f64 = 1.01;

/// What can be marked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Bar1,
    Drop,
    Outro,
}

impl Field {
    pub const ALL: [Field; 3] = [Field::Bar1, Field::Drop, Field::Outro];

    /// From the name QML uses.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|field| field.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Field::Bar1 => "bar1",
            Field::Drop => "drop",
            Field::Outro => "outro",
        }
    }

    /// As the view says it.
    pub fn label(self) -> &'static str {
        match self {
            Field::Bar1 => "Bar 1",
            Field::Drop => "Drop",
            Field::Outro => "Outro",
        }
    }
}

/// The marks of one track, in seconds of it. `None`: not marked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default)]
    version: u32,
    /// The first beat of one of its bars (any bar).
    #[serde(default)]
    pub bar1: Option<f64>,
    /// Where it first gets going in full.
    #[serde(default)]
    pub drop: Option<f64>,
    /// Where its outro starts: where a mix out of it wants to be.
    #[serde(default)]
    pub outro: Option<f64>,
}

impl Marks {
    pub fn is_empty(&self) -> bool {
        self.bar1.is_none() && self.drop.is_none() && self.outro.is_none()
    }

    pub fn get(&self, field: Field) -> Option<f64> {
        match field {
            Field::Bar1 => self.bar1,
            Field::Drop => self.drop,
            Field::Outro => self.outro,
        }
    }

    pub fn set(&mut self, field: Field, at: Option<f64>) {
        match field {
            Field::Bar1 => self.bar1 = at,
            Field::Drop => self.drop = at,
            Field::Outro => self.outro = at,
        }
    }

    /// Marks `field` at `at` seconds, heard on a grid of `bpm` whose bars
    /// start at `downbeat` (as the analysis has it): bar 1 goes to the
    /// nearest beat, a drop or an outro to the nearest bar line of the bars
    /// as marked. Marking where the mark already is takes it away. Returns
    /// where the mark is now.
    pub fn mark(&mut self, field: Field, at: f64, bpm: f64, downbeat: f64) -> Option<f64> {
        let beat = 60.0 / bpm;
        let placed = match field {
            Field::Bar1 => nearest(at, beat, downbeat),
            Field::Drop | Field::Outro => {
                let first = self.bar1.map_or(downbeat, |bar1| nearest(bar1, beat, downbeat));
                nearest(at, beat * BEATS_PER_BAR, first)
            }
        };
        let same = self.get(field).is_some_and(|there| (there - placed).abs() < beat * SAME_PLACE);
        self.set(field, (!same).then_some(placed));
        self.get(field)
    }

    /// The analysis with these marks on top: what everything that mixes or
    /// draws goes by. Bar 1 moves the bars (to the analysis's own beat
    /// nearest the mark: its beats are finer than a key press) and makes
    /// them sure; the drop and the outro replace the guessed ones, on the
    /// bar lines as they are then. Guesses that stay move onto those too.
    /// A marked drop is also where the phrases are counted from.
    pub fn over(&self, mut found: Structure) -> Structure {
        let has_grid = found.bpm.is_finite() && found.bpm > 1.0;
        if !has_grid {
            // (No bars to go by: the places are still the user's.)
            found.drop = self.drop.or(found.drop);
            found.exit = self.outro.or(found.exit);
            return found;
        }
        let (beat, bar) = (found.beat(), found.bar());
        if let Some(bar1) = self.bar1 {
            found.downbeat = nearest(bar1, beat, found.downbeat);
            found.bars_sure = true;
            let downbeat = found.downbeat;
            found.drop = found.drop.map(|at| nearest(at, bar, downbeat));
            found.exit = found.exit.map(|at| nearest(at, bar, downbeat));
            found.phrase_from = nearest(found.phrase_from, bar, downbeat);
        }
        let downbeat = found.downbeat;
        if let Some(drop) = self.drop {
            let drop = nearest(drop, bar, downbeat);
            found.drop = Some(drop);
            // (A drop starts a phrase: the phrases are counted from it.)
            found.phrase_from = drop;
        }
        if let Some(outro) = self.outro {
            let outro = nearest(outro, bar, downbeat);
            found.exit = Some(outro);
            found.sections = with_outro(std::mem::take(&mut found.sections), outro);
        }
        found
    }
}

/// The point of a grid (one every `period` seconds, one of them at `anchor`)
/// nearest to `at`, never before the track starts.
pub fn nearest(at: f64, period: f64, anchor: f64) -> f64 {
    if !period.is_finite() || period <= 0.0 {
        return at.max(0.0);
    }
    let placed = anchor + ((at - anchor) / period).round() * period;
    // (A hair before zero is the track's first beat, not the one after.)
    if placed < -0.02 { anchor.rem_euclid(period) } else { placed.max(0.0) }
}

/// The named parts with the outro starting at `at`: what was after it is
/// the outro now, and an outro guessed elsewhere is no longer one.
fn with_outro(mut sections: Vec<Section>, at: f64) -> Vec<Section> {
    let Some(end) = sections.last().map(|last| last.end) else {
        return sections;
    };
    sections.retain(|section| section.start < at - 1e-6);
    for section in &mut sections {
        section.end = section.end.min(at);
        if section.kind == Kind::Outro {
            section.kind = Kind::Groove;
        }
    }
    if at < end {
        sections.push(Section { start: at, end, kind: Kind::Outro });
    }
    sections
}

/// How a detector did against one mark.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// The user did not mark this.
    Unmarked,
    /// Marked, and the analysis found nothing there to compare.
    Missing,
    /// How far the analysis is from the mark: in beats within the bar for
    /// bar 1 (-2 to 2), in bars for the drop and the outro.
    Off(f64),
}

impl Verdict {
    /// Whether the detector agrees with the mark; `None`: there is no mark.
    pub fn agrees(self, field: Field) -> Option<bool> {
        let within = if field == Field::Bar1 { BAR1_WITHIN } else { PLACE_WITHIN };
        match self {
            Verdict::Unmarked => None,
            Verdict::Missing => Some(false),
            Verdict::Off(by) => Some(by.abs() < within),
        }
    }
}

/// The analysis as it was found (no marks on it) against the marks, one
/// verdict per [`Field::ALL`].
pub fn compare(marks: &Marks, found: &Structure) -> [Verdict; 3] {
    let has_grid = found.bpm.is_finite() && found.bpm > 1.0;
    Field::ALL.map(|field| {
        let Some(mark) = marks.get(field) else {
            return Verdict::Unmarked;
        };
        if !has_grid {
            return Verdict::Missing;
        }
        match field {
            Field::Bar1 => {
                let beats = (found.downbeat - mark) / found.beat();
                Verdict::Off((beats + BEATS_PER_BAR / 2.0).rem_euclid(BEATS_PER_BAR) - BEATS_PER_BAR / 2.0)
            }
            Field::Drop => found.drop.map_or(Verdict::Missing, |at| Verdict::Off((at - mark) / found.bar())),
            Field::Outro => found.exit.map_or(Verdict::Missing, |at| Verdict::Off((at - mark) / found.bar())),
        }
    })
}

fn file(dir: &Path, id: &str) -> Option<PathBuf> {
    let safe = !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    safe.then(|| dir.join(format!("{id}.json")))
}

/// The marks of a track; none when it was never marked.
pub fn load(dir: &Path, id: &str) -> Marks {
    file(dir, id)
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str::<Marks>(&text).ok())
        .unwrap_or_default()
}

/// Keeps the marks of a track; a track with no mark left has no file.
pub fn store(dir: &Path, id: &str, marks: &Marks) -> std::io::Result<()> {
    let path = file(dir, id).ok_or_else(|| std::io::Error::other("not a video id"))?;
    if marks.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    std::fs::create_dir_all(dir)?;
    let part = path.with_extension("json.part");
    let kept = Marks { version: VERSION, ..*marks };
    std::fs::write(&part, serde_json::to_vec(&kept).map_err(std::io::Error::other)?)?;
    std::fs::rename(part, path)
}

/// The ids of every marked track.
pub fn marked(dir: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::analysis::{Analyser, Dirs, Phase};
    use crate::engine::decode::MpvDecoder;
    use crate::{structure, waveform};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-marks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// 120 BPM (a beat is 0.5 s, a bar 2 s), bars from 0.5 s, as an analysis
    /// that got the drop and the outro wrong would have it.
    fn guessed() -> Structure {
        let mut found = Structure::none();
        (found.bpm, found.downbeat, found.phrase_bars, found.steady) = (120.0, 0.5, 8, 0.4);
        (found.drop, found.exit) = (Some(32.5), Some(160.5));
        found.sections = vec![
            Section { start: 0.0, end: 32.5, kind: Kind::Intro },
            Section { start: 32.5, end: 150.5, kind: Kind::Drop },
            Section { start: 150.5, end: 170.5, kind: Kind::Outro },
            Section { start: 170.5, end: 200.0, kind: Kind::Groove },
        ];
        found
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9)
    }

    #[test]
    fn bar_1_snaps_to_the_nearest_beat_and_the_rest_to_its_bars() {
        let mut marks = Marks::default();
        // A key pressed 0.12 s after the beat at 61 s: that beat.
        assert!(close(marks.mark(Field::Bar1, 61.12, 120.0, 0.5), 61.0));
        // Pressed a little early is the same beat; past half a beat, the next.
        let mut other = Marks::default();
        assert!(close(other.mark(Field::Bar1, 60.8, 120.0, 0.5), 61.0));
        assert!(close(other.mark(Field::Bar1, 61.3, 120.0, 0.5), 61.5));
        // The drop and the outro go to the bar lines of the marked bars
        // (61, 63, 65...), not of the guessed ones (60.5, 62.5...).
        assert!(close(marks.mark(Field::Drop, 64.4, 120.0, 0.5), 65.0));
        assert!(close(marks.mark(Field::Outro, 181.9, 120.0, 0.5), 181.0));
        // Without a bar 1 mark, the bars are the analysis's.
        let mut plain = Marks::default();
        assert!(close(plain.mark(Field::Drop, 64.4, 120.0, 0.5), 64.5));
        // Never before the track starts.
        assert!(close(plain.mark(Field::Outro, 0.1, 120.0, 1.5), 1.5));
        assert!(close(Some(nearest(0.1, 0.5, 0.25)), 0.25));
        assert!(close(Some(nearest(-3.0, 2.0, 0.5)), 0.5));
    }

    #[test]
    fn marking_the_same_place_again_takes_the_mark_away() {
        let mut marks = Marks::default();
        assert!(close(marks.mark(Field::Drop, 64.4, 120.0, 0.5), 64.5));
        assert_eq!(marks.mark(Field::Drop, 64.9, 120.0, 0.5), None, "the same bar line");
        assert!(marks.is_empty());
        // Somewhere else, it moves.
        marks.mark(Field::Drop, 64.4, 120.0, 0.5);
        assert!(close(marks.mark(Field::Drop, 70.0, 120.0, 0.5), 70.5));
    }

    #[test]
    fn marks_win_over_the_analysis() {
        let marks = Marks { bar1: Some(61.0), drop: Some(49.0), outro: Some(177.0), ..Marks::default() };
        let found = marks.over(guessed());
        // Bars start half a bar later than guessed, and are sure now.
        assert!(found.bars_sure);
        assert!(((found.downbeat - 1.0) / 2.0).fract().abs() < 1e-9, "{}", found.downbeat);
        assert_eq!((found.drop, found.exit), (Some(49.0), Some(177.0)));
        // The outro is where it was marked, and nowhere else.
        assert_eq!(found.outro(), Some(177.0));
        let outros = found.sections.iter().filter(|section| section.kind == Kind::Outro).count();
        assert_eq!(outros, 1, "{:?}", found.sections);
        assert_eq!(found.sections.last().map(|last| (last.start, last.end)), Some((177.0, 200.0)));
        // The tempo, the loudness and the rest are the analysis's.
        assert_eq!((found.bpm, found.phrase_bars, found.steady), (120.0, 8, 0.4));

        // Only bar 1 marked: the guessed drop and outro move onto its bars.
        let found = Marks { bar1: Some(61.0), ..Marks::default() }.over(guessed());
        let on_bar = |at: f64| ((at - found.downbeat) / 2.0 + 0.5).rem_euclid(1.0) - 0.5;
        assert!(on_bar(found.drop.unwrap()).abs() < 1e-9 && (found.drop.unwrap() - 32.5).abs() <= 1.0);
        assert!(on_bar(found.exit.unwrap()).abs() < 1e-9 && (found.exit.unwrap() - 160.5).abs() <= 1.0);

        // Only the drop marked: bar 1 stays a guess.
        let found = Marks { drop: Some(48.5), ..Marks::default() }.over(guessed());
        assert_eq!((found.downbeat, found.bars_sure, found.drop, found.exit), (0.5, false, Some(48.5), Some(160.5)));

        // No marks: the analysis as it is.
        assert_eq!(Marks::default().over(guessed()), guessed());

        // A track with no tempo found still has the places the user gave.
        let found = Marks { drop: Some(30.0), outro: Some(170.0), ..Marks::default() }.over(Structure::none());
        assert_eq!((found.drop, found.exit, found.bars_sure), (Some(30.0), Some(170.0), false));
    }

    #[test]
    fn marks_follow_the_beats_of_a_newer_analysis() {
        // Marked on a grid a new analysis has a few milliseconds elsewhere:
        // the mark names the beat, the analysis says where it is exactly.
        let marks = Marks { bar1: Some(61.0), drop: Some(49.0), ..Marks::default() };
        let mut newer = guessed();
        (newer.bpm, newer.downbeat, newer.drop) = (120.01, 0.512, None);
        let found = marks.over(newer.clone());
        let beats = (found.downbeat - newer.downbeat) / newer.beat();
        assert!((beats - beats.round()).abs() < 1e-9, "on one of its beats");
        assert!((found.downbeat - 61.0).abs() < 0.03, "{}", found.downbeat);
        let bars = (found.drop.unwrap() - found.downbeat) / newer.bar();
        assert!((bars - bars.round()).abs() < 1e-9 && (found.drop.unwrap() - 49.0).abs() < 0.03);
    }

    #[test]
    fn marks_are_kept_apart_from_the_analysis_and_outlive_it() {
        let dir = scratch("store");
        let (marks_dir, structure_dir) = (dir.join("marks"), dir.join("structure"));
        assert_eq!(load(&marks_dir, "abcdefghijk"), Marks::default(), "never marked");
        let mut marks = Marks::default();
        marks.mark(Field::Bar1, 61.1, 120.0, 0.5);
        marks.mark(Field::Outro, 177.2, 120.0, 0.5);
        store(&marks_dir, "abcdefghijk", &marks).unwrap();
        let kept = load(&marks_dir, "abcdefghijk");
        assert_eq!((kept.bar1, kept.drop, kept.outro), (Some(61.0), None, Some(177.0)));
        assert_eq!(marked(&marks_dir), ["abcdefghijk"]);

        // An analysis of another version is not read (the track is analysed
        // again): the marks are still there, and go on top of the new one.
        structure::store(&structure_dir, "abcdefghijk", &guessed()).unwrap();
        let path = structure_dir.join("abcdefghijk.json");
        let mut json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        json["version"] = serde_json::json!(json["version"].as_u64().unwrap() + 1);
        std::fs::write(&path, json.to_string()).unwrap();
        assert!(structure::load(&structure_dir, "abcdefghijk").is_none(), "another version");
        let kept = load(&marks_dir, "abcdefghijk");
        assert_eq!((kept.bar1, kept.outro), (Some(61.0), Some(177.0)));
        structure::store(&structure_dir, "abcdefghijk", &guessed()).unwrap();
        let found = kept.over(structure::load(&structure_dir, "abcdefghijk").unwrap());
        assert_eq!((found.downbeat, found.bars_sure, found.exit), (61.0, true, Some(177.0)));
        // What is kept of the analysis is still the guess: it is measured against the marks.
        assert_eq!(structure::load(&structure_dir, "abcdefghijk").unwrap().exit, Some(160.5));

        // The last mark taken away: no file.
        store(&marks_dir, "abcdefghijk", &Marks::default()).unwrap();
        assert!(marked(&marks_dir).is_empty());
        store(&marks_dir, "abcdefghijk", &Marks::default()).unwrap();
        // Not an id: nothing is written outside the folder.
        assert!(store(&marks_dir, "../escape", &marks).is_err());
        assert_eq!(load(&marks_dir, "../escape"), Marks::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_detectors_are_compared_with_the_marks() {
        let found = guessed();
        // Bar 1 on the guessed beat of the bar, the drop one bar off, no outro mark.
        let marks = Marks { bar1: Some(60.5), drop: Some(34.5), ..Marks::default() };
        let verdicts = compare(&marks, &found);
        assert_eq!(verdicts, [Verdict::Off(0.0), Verdict::Off(-1.0), Verdict::Unmarked]);
        assert_eq!(Field::ALL.map(|field| verdicts[field as usize].agrees(field)), [Some(true), Some(true), None]);
        // Bar 1 two beats off, the drop two bars off, an outro the analysis has not.
        let marks = Marks { bar1: Some(61.5), drop: Some(36.5), outro: Some(170.5), ..Marks::default() };
        let mut no_exit = found.clone();
        no_exit.exit = None;
        let verdicts = compare(&marks, &no_exit);
        assert_eq!(verdicts, [Verdict::Off(-2.0), Verdict::Off(-2.0), Verdict::Missing]);
        assert_eq!(Field::ALL.map(|field| verdicts[field as usize].agrees(field)), [Some(false), Some(false), Some(false)]);
        // One beat late is another beat of the bar.
        let late = compare(&Marks { bar1: Some(60.0), ..Marks::default() }, &found)[0];
        assert_eq!((late, late.agrees(Field::Bar1)), (Verdict::Off(1.0), Some(false)));
        // No tempo found: nothing to agree with.
        assert_eq!(compare(&marks, &Structure::none()), [Verdict::Missing; 3]);
    }

    /// The whole analysis of `file`, read now by this build into `dirs`.
    fn analysed_now(analyser: &Analyser, dirs: &Dirs, id: &str, file: &Path) -> Option<Structure> {
        analyser.submit(id, file, None, true);
        let end = Instant::now() + Duration::from_secs(180);
        while Instant::now() < end && !matches!(analyser.phase(id), Phase::Done | Phase::Failed) {
            std::thread::sleep(Duration::from_millis(20));
        }
        structure::load(&dirs.structure, id)
    }

    /// `dev/marks-eval.sh` (`KQ_MARKS_EVAL=1 cargo test --release -- marks_against_the_detectors --nocapture`):
    /// every marked track of the cache (`KQ_CACHE`, else the app's own)
    /// against what this build's detectors find in it, and the share that
    /// agrees per field. A track whose audio is on disk is analysed again,
    /// so a change to the detectors shows at once; the others are compared
    /// with their kept analysis ("kept"). Nothing in the cache is changed.
    #[test]
    fn marks_against_the_detectors() {
        if std::env::var_os("KQ_MARKS_EVAL").is_none() {
            return;
        }
        let cache = waveform::cache_dir();
        let ids = marked(&cache.join("marks"));
        println!("{} marked tracks in {}", ids.len(), cache.display());
        let work = scratch("eval");
        let dirs = Dirs::under(&work);
        let analyser = Analyser::new(dirs.clone(), Arc::new(MpvDecoder));
        let audio = |id: &str| {
            std::fs::read_dir(cache.join("audio")).ok()?.filter_map(|entry| entry.ok().map(|entry| entry.path())).find(|path| {
                path.file_stem().is_some_and(|stem| stem == id) && path.extension().is_some_and(|ext| ext != "part" && ext != "json")
            })
        };
        // Per field: marked, agreeing.
        let mut totals = [(0u32, 0u32); 3];
        for id in &ids {
            let marks = load(&cache.join("marks"), id);
            let (found, from) = match audio(id).and_then(|file| analysed_now(&analyser, &dirs, id, &file)) {
                Some(found) => (Some(found), "now"),
                None => (structure::load(&cache.join("structure"), id), "kept"),
            };
            let Some(found) = found else {
                println!("{id}  no analysis: not counted");
                continue;
            };
            let verdicts = compare(&marks, &found);
            let mut line = format!("{id}  {from:4}  {:6.2} BPM", found.bpm);
            for field in Field::ALL {
                let verdict = verdicts[field as usize];
                if let Some(agrees) = verdict.agrees(field) {
                    totals[field as usize].0 += 1;
                    totals[field as usize].1 += u32::from(agrees);
                }
                let unit = if field == Field::Bar1 { "beats" } else { "bars" };
                line += &match verdict {
                    Verdict::Unmarked => format!("  | {} -", field.name()),
                    Verdict::Missing => format!("  | {} MISSING (marked {:.1} s)", field.name(), marks.get(field).unwrap_or(0.0)),
                    Verdict::Off(by) if verdict.agrees(field) == Some(true) => format!("  | {} ok ({by:+.1} {unit})", field.name()),
                    Verdict::Off(by) => format!("  | {} OFF {by:+.1} {unit} (marked {:.1} s)", field.name(), marks.get(field).unwrap_or(0.0)),
                };
            }
            println!("{line}");
        }
        println!("---");
        for field in Field::ALL {
            let (count, agree) = totals[field as usize];
            let share = if count == 0 { "-".to_owned() } else { format!("{:.0} %", 100.0 * f64::from(agree) / f64::from(count)) };
            println!("{:6} {agree}/{count} agree  {share}", field.name());
        }
        let _ = std::fs::remove_dir_all(&work);
    }
}
