//! The engine on real mpv decks and real decoding, in real time, silently.
//! Runs only with `KQ_NO_AUDIO` and `KQ_TEST_FIXTURES` set; takes about a minute.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use kinora_core::AccountConfig;
use kinora_core::beats::{BeatGrid, TrackBeats};
use kinora_core::dj::{
    DjOptions, DjSeed, DjSession, RadioPage, RadioRequest, RadioSource, Track, TrackKind,
};

use super::api::{Command, DjDriver, Phase, Services, Snapshot};
use super::decode::MpvDecoder;
use super::dj::DjEngine;
use super::mpv_deck::MpvDeck;
use crate::services::CoreServices;

const A: &str = "aaaaaaaaaaa";
const B: &str = "bbbbbbbbbbb";
const C: &str = "ccccccccccc";
const LENGTH: f64 = 100.0;

/// Local files for the tracks; the beats go through the real services.
struct LocalServices {
    fixtures: PathBuf,
    real: CoreServices,
}

fn track(id: &str, title: &str) -> Track {
    Track {
        id: id.to_owned(),
        title: title.to_owned(),
        artists: Vec::new(),
        album: None,
        duration: Some(Duration::from_secs_f64(LENGTH)),
        thumbnail: None,
        year: None,
        kind: TrackKind::Song,
    }
}

impl Services for LocalServices {
    fn start(&self, seed: DjSeed) -> Receiver<Result<DjSession, String>> {
        let page = RadioPage {
            tracks: vec![track(A, "A"), track(B, "B"), track(C, "C")],
            continuation: None,
            source: RadioSource::Music,
            personal: false,
        };
        let (send, receive) = channel();
        let _ = send.send(Ok(DjSession::start(seed, DjOptions::default(), page)));
        receive
    }

    fn refill(&self, _request: RadioRequest) -> Receiver<Result<RadioPage, String>> {
        let (send, receive) = channel();
        let _ = send.send(Err("no more in this test".to_owned()));
        receive
    }

    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
        let file = match video_id {
            A => "a-120bpm.opus",
            B => "b-124bpm-8s-intro.opus",
            _ => "c-96bpm.opus",
        };
        let (send, receive) = channel();
        let _ = send.send(Ok(self.fixtures.join(file).display().to_string()));
        receive
    }

    fn track_beats(
        &self,
        video_id: &str,
        uri: &str,
        entry: bool,
        length: Option<f64>,
    ) -> Receiver<Option<TrackBeats>> {
        self.real.track_beats(video_id, uri, entry, length)
    }

    fn grid_of(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        near: Option<f64>,
    ) -> Receiver<Option<BeatGrid>> {
        self.real.grid_of(uri, start, seconds, near)
    }
}

struct Run {
    saw_mix: bool,
    errors_ms: Vec<f64>,
    last_mix: Snapshot,
    end: Snapshot,
    took: f64,
}

fn run(fade: f64, match_beats: bool, start_on_beat: bool, name: &str) -> Option<Run> {
    std::env::var_os("KQ_NO_AUDIO")?;
    let fixtures = PathBuf::from(std::env::var_os("KQ_TEST_FIXTURES")?);
    let cache = std::env::temp_dir().join(format!("kq-real-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let real =
        CoreServices::new(cache.clone(), AccountConfig::anonymous(), Arc::new(MpvDecoder)).unwrap();
    let services = Arc::new(LocalServices { fixtures, real });
    let mut engine = DjEngine::new(MpvDeck::new().unwrap(), MpvDeck::new().unwrap(), services);
    engine.command(Command::SetMaster(1.0));
    engine.command(Command::SetCrossfade(fade));
    engine.command(Command::SetMatchBeats(match_beats));
    engine.command(Command::SetStartOnBeat(start_on_beat));
    engine.command(Command::Start(DjSeed::Video(A.to_owned())));

    let began = Instant::now();
    let tick_until = |engine: &mut DjEngine<MpvDeck>, seconds: f64, done: &mut dyn FnMut(&Snapshot) -> bool| {
        let until = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < until {
            engine.tick();
            if done(&engine.snapshot()) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    };
    assert!(
        tick_until(&mut engine, 20.0, &mut |s| s.phase == Phase::Playing),
        "never started: {:?}",
        engine.snapshot().error
    );
    // Leaves the engine the time it needs to read the beats before the fade.
    engine.command(Command::Seek(LENGTH - fade - 24.0));

    let (mut saw_mix, mut errors_ms, mut last_mix) = (false, Vec::new(), Snapshot::default());
    let finished = tick_until(&mut engine, 60.0, &mut |s| {
        if s.phase == Phase::Mixing {
            saw_mix = true;
            if let Some(error) = s.beat.error_ms {
                errors_ms.push(error);
            }
            last_mix = s.clone();
        }
        saw_mix && s.phase == Phase::Playing
    });
    let end = engine.snapshot();
    assert!(finished, "the fade never finished: {:?} {:?}", end.phase, end.error);
    let took = began.elapsed().as_secs_f64();
    drop(engine);
    let _ = std::fs::remove_dir_all(&cache);
    Some(Run { saw_mix, errors_ms, last_mix, end, took })
}

#[test]
fn a_plain_crossfade_hands_over_to_the_next_track() {
    let Some(run) = run(6.0, false, false, "plain") else {
        return;
    };
    assert!(run.saw_mix);
    assert_eq!(run.end.current.as_ref().map(|t| t.id.as_str()), Some(B));
    assert_eq!(run.end.error, None);
    assert!(run.end.position > 3.0 && run.end.position < 9.0, "{}", run.end.position);
    println!("plain: B at {:.2} s after the fade, {:.0} s in all", run.end.position, run.took);
}

#[test]
fn a_matched_crossfade_keeps_the_beats_together() {
    let Some(run) = run(12.0, true, true, "matched") else {
        return;
    };
    let beat = run.last_mix.beat;
    let mut sorted: Vec<f64> = run.errors_ms.iter().map(|e| e.abs()).collect();
    sorted.sort_by(f64::total_cmp);
    let at = |share: f64| sorted.get(((sorted.len() as f64 - 1.0) * share) as usize).copied();
    println!(
        "matched: out {:?} BPM, in {:?} BPM, stretch {:?} %, {} readings, |error| median {:?} ms, p90 {:?} ms, worst {:?} ms",
        beat.bpm_out, beat.bpm_in, beat.stretch_percent, sorted.len(), at(0.5), at(0.9), at(1.0)
    );
    assert!(beat.matched, "not matched: {beat:?}");
    assert!((beat.bpm_out.unwrap() - 120.0).abs() < 1.0);
    assert!((beat.bpm_in.unwrap() - 124.0).abs() < 1.0);
    assert!((beat.stretch_percent.unwrap() + 3.2).abs() < 0.5);
    assert!(at(0.5).expect("readings") < 25.0, "beats apart");
    assert_eq!(run.end.current.as_ref().map(|t| t.id.as_str()), Some(B));
    assert_eq!(run.end.error, None);
}
