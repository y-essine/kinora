//! [`crate::engine::api::Services`] on `kinora-core`.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use kinora_core::beats::{self, BeatGrid, TrackBeats};
use kinora_core::dj::{DjSeed, DjSession, RadioPage, RadioRequest, RadioSource, Track};
use kinora_core::{Core, Paths};
#[cfg(test)]
use kinora_core::AccountConfig;
use tokio::runtime::{Handle, Runtime};
use tokio::sync::Semaphore;

use crate::account::Account;
use crate::analysis::{Dirs, Phase};
use crate::engine::api::{Decoder, Pcm, Services};
use crate::resolver::Prio;
use crate::tracks::Tracks;

/// A track's beats wait this long for the one-pass analysis before they are
/// read the old way.
const ANALYSIS_WAIT: Duration = Duration::from_secs(40);
const DECODE_TIMEOUT: Duration = Duration::from_secs(30);
/// Decoding for beats stays in the background: never more than this at once.
const MAX_DECODING: usize = 2;
/// A session from a song that is on disk waits this long for its radio
/// before it starts with the song alone (no connection, or a bad one).
const LOCAL_START_AFTER: Duration = Duration::from_secs(5);
/// How many songs' titles are remembered for such a start.
const REMEMBERED: usize = 32;

pub struct CoreServices {
    core: Arc<Core>,
    account: Account,
    decoder: Arc<dyn Decoder>,
    decoding: Arc<Semaphore>,
    tracks: Arc<Tracks>,
    /// Where the user's marks are kept (see [`crate::marks`]).
    marks: PathBuf,
    /// Songs the user asked to start with, as the app showed them: what a
    /// session started without a connection knows about its first song.
    remembered: std::sync::Mutex<Vec<Track>>,
    runtime: Option<Runtime>,
}

impl CoreServices {
    pub fn new(
        cache_dir: PathBuf,
        account: impl Into<Account>,
        decoder: Arc<dyn Decoder>,
    ) -> Result<Self, String> {
        Self::with_audio_limit(cache_dir, account, decoder, None)
    }

    /// [`Self::new`] with the audio cache's size limit in bytes (for the
    /// songs that were only played; pinned ones do not count). The phone
    /// keeps less than the default 2 GB.
    pub fn with_audio_limit(
        cache_dir: PathBuf,
        account: impl Into<Account>,
        decoder: Arc<dyn Decoder>,
        audio_limit: Option<u64>,
    ) -> Result<Self, String> {
        let account: Account = account.into();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(MAX_DECODING + 2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let core = Arc::new(Core::new(Paths::new(cache_dir.clone())));
        let dirs = Dirs { beats: core.paths().beats_dir(), ..Dirs::under(&cache_dir) };
        let marks = cache_dir.join("marks");
        let tracks = Tracks::new(runtime.handle().clone(), cache_dir, dirs, decoder.clone(), account.clone(), "kinora-prepare", crate::waveform::connection_is_metered, audio_limit);
        Ok(Self {
            core,
            account,
            decoder,
            decoding: Arc::new(Semaphore::new(MAX_DECODING)),
            tracks,
            marks,
            remembered: std::sync::Mutex::new(Vec::new()),
            runtime: Some(runtime),
        })
    }

    /// The songs' files, their download queue and the connection (for the
    /// app's "downloaded" screens).
    pub fn tracks(&self) -> Arc<Tracks> {
        self.tracks.clone()
    }

    /// The app is about to start a session with this song: with its file on
    /// disk and no connection, [`Services::start`] plays it without asking
    /// YouTube for its radio, under this title, artist and cover.
    pub fn remember(&self, track: Track) {
        let mut remembered = self.remembered.lock().unwrap_or_else(|e| e.into_inner());
        remembered.retain(|known| known.id != track.id);
        remembered.push(track);
        if remembered.len() > REMEMBERED {
            remembered.remove(0);
        }
    }

    /// The song of a video seed, when it can start without a connection:
    /// its file is whole on disk and the app said what it is.
    fn local_start(&self, seed: &DjSeed) -> Option<Track> {
        let DjSeed::Video(id) = seed else {
            return None;
        };
        self.tracks.cache.path_of(id)?;
        self.remembered.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().find(|known| &known.id == id).cloned()
    }

    /// Loads the resolver helper in the background, shortly from now. Not
    /// done by `new`: tests and fixture runs never ask YouTube for anything.
    /// Reads a file on disk in full, as a downloaded track is read.
    pub fn analyse_file(&self, video_id: &str, path: &std::path::Path) {
        self.tracks.analyser.submit(video_id, path, None, true);
    }

    /// [`Self::analyse_file`] for a track that only comes later: after the others.
    pub fn analyse_ahead(&self, video_id: &str, path: &std::path::Path) {
        self.tracks.analyser.submit(video_id, path, None, false);
    }

    pub fn warm_up(&self) {
        self.tracks.warm_up();
        // The account's cookies take a couple of seconds to read from the
        // browser: read them now, not when the first song is clicked.
        let account = self.account.get();
        self.handle().spawn(async move {
            let _ = account.cookies().await;
            crate::timing::app("cookies_ready");
        });
    }

    /// Where the Decks view finds the stream of a video: its whole file when
    /// it is on disk, else the stream the decks were handed.
    pub fn streams(&self) -> crate::waveform::Resolver {
        let tracks = self.tracks.clone();
        Box::new(move |id| tracks.stream_of(id))
    }

    fn handle(&self) -> &Handle {
        self.runtime.as_ref().expect("the runtime lives until drop").handle()
    }

    /// Runs `work` in the background; its result arrives on the channel.
    fn answer<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
    ) -> Receiver<T> {
        let (send, receive) = channel();
        self.handle().spawn(async move {
            let _ = send.send(work.await);
        });
        receive
    }

    fn decode_then<T: Send + 'static>(
        &self,
        fallback: T,
        work: impl FnOnce(&dyn Decoder) -> T + Send + 'static,
    ) -> impl Future<Output = T> + Send + 'static {
        let (decoder, decoding) = (self.decoder.clone(), self.decoding.clone());
        async move {
            let Ok(_slot) = decoding.acquire_owned().await else {
                return fallback;
            };
            tokio::task::spawn_blocking(move || work(decoder.as_ref()))
                .await
                .unwrap_or(fallback)
        }
    }
}

impl Drop for CoreServices {
    fn drop(&mut self) {
        // Never waits for an extraction or a decode that is still running.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Services for CoreServices {
    fn start(&self, seed: DjSeed) -> Receiver<Result<DjSession, String>> {
        let (core, account) = (self.core.clone(), self.account.get());
        // A song that is on disk plays without its radio when the radio
        // cannot be had: the session is that song (the app queues what it
        // wants after it), and the queue is topped up once there is a
        // connection again.
        let local = self.local_start(&seed);
        let offline = self.tracks.offline();
        self.answer(async move {
            let alone = |track: Track| {
                let page = RadioPage { tracks: vec![track], continuation: None, source: RadioSource::Music, personal: false };
                let session = DjSession::start(seed.clone(), core.dj_settings().options(), page);
                // (A session takes its first page for the seed's radio and
                // never asks for that again. This one never had it: forget
                // that, so the queue is topped up from the song's radio as
                // soon as there is a connection.)
                serde_json::to_value(&session)
                    .ok()
                    .and_then(|mut kept| {
                        *kept.get_mut("seeds")? = serde_json::Value::Array(Vec::new());
                        serde_json::from_value(kept).ok()
                    })
                    .unwrap_or(session)
            };
            let session = match local {
                Some(track) if offline => Ok(alone(track)),
                Some(track) => match tokio::time::timeout(LOCAL_START_AFTER, core.dj_start(&account, seed.clone())).await {
                    Ok(Ok(session)) => Ok(session),
                    _ => Ok(alone(track)),
                },
                None if offline => Err(crate::tracks::NOT_DOWNLOADED.to_owned()),
                None => core.dj_start(&account, seed.clone()).await.map_err(|e| e.to_string()),
            };
            crate::timing::app("session_ready");
            session
        })
    }

    fn refill(&self, request: RadioRequest) -> Receiver<Result<RadioPage, String>> {
        let (core, account) = (self.core.clone(), self.account.get());
        self.answer(async move {
            core.dj_more(&account, &request).await.map_err(|e| e.to_string())
        })
    }

    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
        // A whole file on disk is answered without waiting for anything.
        if let Some(uri) = self.tracks.instant(video_id, true) {
            let (send, receive) = channel();
            let _ = send.send(Ok(uri));
            crate::timing::mark(video_id, "asked");
            return receive;
        }
        let (tracks, id) = (self.tracks.clone(), video_id.to_owned());
        self.answer(async move { tracks.prepare(&id, Prio::Now).await })
    }

    fn coming(&self, now: &[String], next: &[String]) {
        self.tracks.coming(now, next);
    }

    fn refused(&self, video_id: &str) {
        self.tracks.refused(video_id);
    }

    fn track_beats(
        &self,
        video_id: &str,
        uri: &str,
        entry: bool,
        length: Option<f64>,
    ) -> Receiver<Option<TrackBeats>> {
        let dir = self.core.paths().beats_dir();
        if let Some(known) = beats::load(&dir, video_id)
            && (!entry || known.entry.is_some())
        {
            return self.answer(async move { Some(known) });
        }
        // The song's file is on its way or being read: its beats come out
        // of that one pass, not out of another decode of the start.
        if matches!(self.tracks.analyser.phase(video_id), Phase::Pending | Phase::Decoding | Phase::Wave) {
            let (send, receive) = channel();
            let (tracks, decoder, id, uri) = (self.tracks.clone(), self.decoder.clone(), video_id.to_owned(), uri.to_owned());
            let spawned = std::thread::Builder::new().name("kq-beats-wait".into()).spawn(move || {
                let found = tracks
                    .analyser
                    .wait_beats(&id, ANALYSIS_WAIT)
                    .then(|| beats::load(&dir, &id))
                    .flatten()
                    .or_else(|| analyse_track(decoder.as_ref(), &dir, &id, &tracks.localise(&uri).unwrap_or(uri), entry, length));
                let _ = send.send(found);
            });
            if spawned.is_ok() {
                return receive;
            }
            let (send, receive) = channel();
            let _ = send.send(None);
            return receive;
        }
        let (id, uri) = (video_id.to_owned(), uri.to_owned());
        let uri = self.tracks.localise(&uri).unwrap_or(uri);
        let work = self.decode_then(None, move |decoder| {
            analyse_track(decoder, &dir, &id, &uri, entry, length)
        });
        self.answer(work)
    }

    fn shape_of(&self, video_id: &str) -> Option<crate::engine::api::Shape> {
        // What the user marked by ear goes over what the analysis guessed.
        let found = crate::marks::load(&self.marks, video_id).over(self.tracks.analyser.structure(video_id)?);
        // (Also with no tempo: its loudness still counts.)
        // (Sung parts are kept in seconds: they stay where they are when a
        // mark moves the bars.)
        let sung = if found.bpm > 1.0 {
            let bar = found.bar();
            crate::engine::api::Sung::of(&found.sung(), found.downbeat.rem_euclid(bar), bar)
        } else {
            Default::default()
        };
        (found.bpm > 0.0 || found.loudness.is_some() || found.key.is_some()).then(|| crate::engine::api::Shape {
            bpm: found.bpm,
            downbeat: found.downbeat,
            bars_sure: found.bars_sure,
            phrase_bars: found.phrase_bars,
            phrase_from: found.phrase_from,
            steady: found.steady,
            outro: found.outro(),
            drop: found.drop,
            exit: found.exit,
            build_end: found.build_end(),
            loudness: found.loudness,
            key: found.key,
            sung,
            levels: crate::engine::api::Levels::of(&found.levels),
        })
    }

    fn grid_of(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        near: Option<f64>,
    ) -> Receiver<Option<BeatGrid>> {
        let uri = uri.to_owned();
        let uri = self.tracks.localise(&uri).unwrap_or(uri);
        let work = self.decode_then(None, move |decoder| {
            let pcm = decoder
                .decode(&uri, start, seconds, beats::ANALYSIS_RATE, 1, DECODE_TIMEOUT)
                .map_err(|e| eprintln!("DJ: could not decode for the beats: {e}"))
                .ok()?;
            read_grid(&pcm, near)
        });
        self.answer(work)
    }
}

/// The beats of a track's start, and its entry when asked for, kept on disk.
fn analyse_track(
    decoder: &dyn Decoder,
    dir: &Path,
    id: &str,
    uri: &str,
    entry: bool,
    length: Option<f64>,
) -> Option<TrackBeats> {
    let seconds = if entry { beats::ENTRY_WINDOW } else { beats::INTRO };
    let pcm = decoder
        .decode(uri, 0.0, seconds, beats::ANALYSIS_RATE, 1, DECODE_TIMEOUT)
        .map_err(|e| eprintln!("DJ: could not decode {id} for its beats: {e}"))
        .ok()?;
    let (mono, rate) = beats::downmix(&pcm.samples, pcm.channels, pcm.rate, beats::ANALYSIS_RATE);
    if mono.is_empty() || rate == 0 {
        return None;
    }
    let intro = &mono[..mono.len().min((beats::INTRO * rate as f64) as usize)];
    let decoded = mono.len() as f64 / rate as f64;
    let mut analysed = TrackBeats::new(beats::analyse(intro, rate, 0.0, None), decoded);
    if entry {
        analysed = analysed.with_entry(beats::find_entry(&mono, rate, length));
    }
    if let Err(e) = beats::store(dir, id, &analysed) {
        eprintln!("DJ: could not keep the beats of {id}: {e}");
    }
    Some(analysed)
}

/// A clear grid from decoded audio: around `near` BPM when that finds one,
/// else at any tempo (tracks change).
fn read_grid(pcm: &Pcm, near: Option<f64>) -> Option<BeatGrid> {
    let (mono, rate) = beats::downmix(&pcm.samples, pcm.channels, pcm.rate, beats::ANALYSIS_RATE);
    if mono.is_empty() || rate == 0 {
        return None;
    }
    near.and_then(|bpm| beats::analyse(&mono, rate, pcm.start, Some(bpm)))
        .filter(BeatGrid::is_usable)
        .or_else(|| beats::analyse(&mono, rate, pcm.start, None))
        .filter(BeatGrid::is_usable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A kick drum at `bpm`, as mono PCM at the analysis rate.
    struct Clicks {
        bpm: f64,
        calls: AtomicUsize,
    }

    impl Decoder for Clicks {
        fn decode(
            &self,
            _uri: &str,
            start: f64,
            seconds: f64,
            rate: u32,
            channels: usize,
            _timeout: Duration,
        ) -> Result<Pcm, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let period = 60.0 / self.bpm;
            let samples = (0..(seconds * rate as f64) as usize)
                .map(|i| {
                    let t = start + i as f64 / rate as f64;
                    let since = t.rem_euclid(period);
                    ((-since * 40.0).exp() * (2.0 * std::f64::consts::PI * 70.0 * since).sin()) as f32
                })
                .collect();
            Ok(Pcm { samples, rate, channels, start })
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-services-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn services(dir: &Path, bpm: f64) -> (CoreServices, Arc<Clicks>) {
        let decoder = Arc::new(Clicks { bpm, calls: AtomicUsize::new(0) });
        let services =
            CoreServices::new(dir.to_owned(), AccountConfig::anonymous(), decoder.clone()).unwrap();
        (services, decoder)
    }

    #[test]
    fn track_beats_are_analysed_once_and_kept() {
        let dir = scratch("keep");
        let (services, decoder) = services(&dir, 120.0);
        let first = services
            .track_beats("abcdefghijk", "file:///x", false, Some(200.0))
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .expect("beats");
        let bpm = first.intro.expect("a grid").bpm;
        assert!((bpm - 120.0).abs() < 1.0, "{bpm}");
        let again = services
            .track_beats("abcdefghijk", "file:///x", false, Some(200.0))
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(again, Some(first));
        assert_eq!(decoder.calls.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn asking_for_the_entry_analyses_a_track_known_without_one() {
        let dir = scratch("entry");
        let (services, decoder) = services(&dir, 124.0);
        let plain = services
            .track_beats("abcdefghijl", "file:///x", false, Some(200.0))
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap();
        assert!(plain.entry.is_none());
        let with_entry = services
            .track_beats("abcdefghijl", "file:///x", true, Some(200.0))
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .unwrap();
        assert!(with_entry.entry.is_some());
        assert_eq!(decoder.calls.load(Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_shape_of_a_track_has_the_users_marks_over_its_analysis() {
        use crate::marks::{self, Field, Marks};
        let dir = scratch("marks");
        let (services, _) = services(&dir, 120.0);
        // An analysis that guessed: bars from 0.5 s, a drop at 32.5 s, no outro.
        let mut guessed = crate::structure::Structure::none();
        (guessed.bpm, guessed.downbeat, guessed.steady, guessed.drop) = (120.0, 0.5, 0.4, Some(32.5));
        (guessed.vocal, guessed.vocal_from) = (vec![0.1, 0.2, 0.9, 0.8, 0.1], 0.5);
        guessed.sections = vec![crate::structure::Section { start: 0.0, end: 200.0, kind: crate::structure::Kind::Groove }];
        crate::structure::store(&dir.join("structure"), "abcdefghijm", &guessed).unwrap();
        let shape = services.shape_of("abcdefghijm").expect("a shape");
        assert_eq!((shape.downbeat, shape.bars_sure, shape.drop, shape.exit), (0.5, false, Some(32.5), None));
        assert!(!shape.sung_at(4.0) && shape.sung_at(4.6) && shape.sung_at(8.4) && !shape.sung_at(8.6), "{:?}", shape.sung);

        // Marked while listening: bar 1 a beat later, the drop and the outro elsewhere.
        let mut marked = Marks::default();
        marked.mark(Field::Bar1, 61.1, 120.0, 0.5);
        marked.mark(Field::Drop, 49.2, 120.0, 0.5);
        marked.mark(Field::Outro, 176.8, 120.0, 0.5);
        marks::store(&dir.join("marks"), "abcdefghijm", &marked).unwrap();
        let shape = services.shape_of("abcdefghijm").expect("a shape");
        assert_eq!((shape.downbeat, shape.bars_sure), (61.0, true));
        assert_eq!((shape.drop, shape.exit, shape.outro), (Some(49.0), Some(177.0), Some(177.0)));
        assert_eq!((shape.bpm, shape.steady), (120.0, 0.4), "the rest is the analysis's");
        // Its sung bars (two to four as the analysis counted them, from 4.5 s)
        // are where they were, on the bars as they are now (from 1.0 s).
        assert!(!shape.sung_at(4.0) && shape.sung_at(5.5) && shape.sung_at(8.0) && !shape.sung_at(9.5), "{:?}", shape.sung);

        // The track is analysed again (a new version of the analysis found
        // other bars and another drop): the marks still win.
        (guessed.downbeat, guessed.drop, guessed.exit) = (1.5, Some(16.5), Some(150.5));
        crate::structure::store(&dir.join("structure"), "abcdefghijm", &guessed).unwrap();
        let shape = services.shape_of("abcdefghijm").expect("a shape");
        assert_eq!((shape.downbeat, shape.bars_sure, shape.drop, shape.exit), (61.0, true, Some(49.0), Some(177.0)));

        // Marks taken away: the analysis again.
        marks::store(&dir.join("marks"), "abcdefghijm", &Marks::default()).unwrap();
        let shape = services.shape_of("abcdefghijm").expect("a shape");
        assert_eq!((shape.downbeat, shape.bars_sure, shape.drop, shape.exit), (1.5, false, Some(16.5), Some(150.5)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn with_no_connection_a_downloaded_song_starts_and_plays_and_another_says_why_not() {
        use crate::tracks::{NOT_DOWNLOADED, Network};
        let dir = scratch("offline");
        std::fs::create_dir_all(dir.join("audio")).unwrap();
        std::fs::write(dir.join("audio").join("downloaded1.webm"), b"a whole file").unwrap();
        let (services, _) = services(&dir, 120.0);
        let song = |id: &str| Track {
            id: id.to_owned(),
            title: "Its title".to_owned(),
            artists: vec![kinora_core::dj::Artist { name: "Its artist".to_owned(), channel_id: None }],
            album: None,
            duration: Some(Duration::from_secs(200)),
            thumbnail: None,
            year: None,
            kind: kinora_core::dj::TrackKind::Video,
        };
        services.remember(song("downloaded1"));
        services.remember(song("notondisk01"));
        services.tracks().set_network(Network { online: false, metered: false });

        // On disk: a session of that song, at once, with what the app knows of it.
        let started = std::time::Instant::now();
        let session = services.start(DjSeed::Video("downloaded1".to_owned())).recv_timeout(Duration::from_secs(5)).unwrap().expect("a session");
        assert!(started.elapsed() < Duration::from_secs(1), "nothing was waited for");
        let current = session.current().expect("the song is current");
        assert_eq!((current.id.as_str(), current.title.as_str(), current.artists[0].name.as_str()), ("downloaded1", "Its title", "Its artist"));
        assert!(session.upcoming().is_empty());
        // (Its radio was never fetched: it is asked for once there is a connection.)
        assert_eq!(session.refill_request(), Some(RadioRequest::Start(DjSeed::Video("downloaded1".to_owned()))));
        let uri = services.prepare("downloaded1").recv_timeout(Duration::from_secs(5)).unwrap().expect("its file");
        assert!(uri.ends_with("downloaded1.webm"), "{uri}");

        // Not on disk: no session, and the DJ is told at once why a song cannot play.
        assert_eq!(services.start(DjSeed::Video("notondisk01".to_owned())).recv_timeout(Duration::from_secs(5)).unwrap().err().as_deref(), Some(NOT_DOWNLOADED));
        let started = std::time::Instant::now();
        assert_eq!(services.prepare("notondisk01").recv_timeout(Duration::from_secs(5)).unwrap().err().as_deref(), Some(NOT_DOWNLOADED));
        assert!(started.elapsed() < Duration::from_secs(1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_audio_cache_keeps_as_much_as_it_is_told() {
        let dir = scratch("limit");
        let (usual, _) = services(&dir, 120.0);
        assert_eq!(usual.tracks().cache.limit(), crate::audio_cache::DEFAULT_LIMIT);
        let small = CoreServices::with_audio_limit(dir.clone(), AccountConfig::anonymous(), Arc::new(Clicks { bpm: 120.0, calls: AtomicUsize::new(0) }), Some(600_000_000)).unwrap();
        assert_eq!(small.tracks().cache.limit(), 600_000_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn grid_of_keeps_the_position_of_the_stretch() {
        let dir = scratch("grid");
        let (services, _) = services(&dir, 128.0);
        let grid = services
            .grid_of("file:///x", 90.0, 20.0, Some(128.0))
            .recv_timeout(Duration::from_secs(20))
            .unwrap()
            .expect("a grid");
        assert!((grid.bpm - 128.0).abs() < 1.0, "{}", grid.bpm);
        let period = 60.0 / grid.bpm;
        let off = (grid.anchor / period + 0.5).rem_euclid(1.0) - 0.5;
        assert!(off.abs() * period < 0.03, "{} s off the beat", off * period);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
