//! For measuring and UI work without a network: `KQ_LOCAL_TRACKS=<folder>`
//! (the one `dev/fixtures.sh` prints) makes the real engine play those three
//! synthetic tracks, whatever it is asked to start. Decks, mixing and beat
//! reading are the real ones; only the track list and the stream come from disk.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use kinora_core::beats::{BeatGrid, TrackBeats};
use kinora_core::dj::{DjOptions, DjSeed, DjSession, RadioPage, RadioRequest, RadioSource, Track, TrackKind};

use crate::engine::api::Services;
use crate::services::CoreServices;

const TRACKS: [(&str, &str, &str); 3] = [
    ("aaaaaaaaaaa", "Steady 120", "a-120bpm.opus"),
    ("bbbbbbbbbbb", "Late Drums 124", "b-124bpm-8s-intro.opus"),
    ("ccccccccccc", "Slow 96", "c-96bpm.opus"),
];

pub struct LocalServices {
    pub folder: PathBuf,
    pub real: CoreServices,
}

fn track(id: &str, title: &str) -> Track {
    Track {
        id: id.to_owned(),
        title: title.to_owned(),
        artists: Vec::new(),
        album: None,
        duration: Some(Duration::from_secs(100)),
        thumbnail: None,
        year: None,
        kind: TrackKind::Song,
    }
}

impl Services for LocalServices {
    fn start(&self, seed: DjSeed) -> Receiver<Result<DjSession, String>> {
        let page = RadioPage {
            tracks: TRACKS.iter().cycle().take(12).map(|(id, title, _)| track(id, title)).collect(),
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
        let _ = send.send(Err("no more here".to_owned()));
        receive
    }

    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
        let file = TRACKS.iter().find(|t| t.0 == video_id).map_or(TRACKS[2].2, |t| t.2);
        let (send, receive) = channel();
        let path = self.folder.join(file);
        // (Read in full, as a downloaded track is: bars and phrases.)
        self.real.analyse_file(video_id, &path);
        let _ = send.send(Ok(path.display().to_string()));
        receive
    }

    fn track_beats(&self, video_id: &str, uri: &str, entry: bool, length: Option<f64>) -> Receiver<Option<TrackBeats>> {
        self.real.track_beats(video_id, uri, entry, length)
    }

    fn grid_of(&self, uri: &str, start: f64, seconds: f64, near: Option<f64>) -> Receiver<Option<BeatGrid>> {
        self.real.grid_of(uri, start, seconds, near)
    }

    fn shape_of(&self, video_id: &str) -> Option<crate::engine::api::Shape> {
        self.real.shape_of(video_id)
    }
}
