//! [`crate::engine::api::Services`] on `kinora-core`.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use kinora_core::beats::{self, BeatGrid, TrackBeats};
use kinora_core::dj::{DjSeed, DjSession, RadioPage, RadioRequest};
use kinora_core::{AccountConfig, Core, Paths, streams};
use tokio::runtime::{Handle, Runtime};
use tokio::sync::Semaphore;

use crate::engine::api::{Decoder, Pcm, Services};

/// How long a track may take to prepare, waiting for a free slot included
/// (`kinora-core` runs at most two extractions at a time).
const PREPARE_TIMEOUT: Duration = Duration::from_secs(60);
const PREPARE_RETRY: Duration = Duration::from_millis(250);
const DECODE_TIMEOUT: Duration = Duration::from_secs(30);
/// Decoding for beats stays in the background: never more than this at once.
const MAX_DECODING: usize = 2;

pub struct CoreServices {
    core: Arc<Core>,
    account: AccountConfig,
    decoder: Arc<dyn Decoder>,
    decoding: Arc<Semaphore>,
    runtime: Option<Runtime>,
}

impl CoreServices {
    pub fn new(
        cache_dir: PathBuf,
        account: AccountConfig,
        decoder: Arc<dyn Decoder>,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .max_blocking_threads(MAX_DECODING + 2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            core: Arc::new(Core::new(Paths::new(cache_dir))),
            account,
            decoder,
            decoding: Arc::new(Semaphore::new(MAX_DECODING)),
            runtime: Some(runtime),
        })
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
        let (core, account) = (self.core.clone(), self.account.clone());
        self.answer(async move {
            core.dj_start(&account, seed).await.map_err(|e| e.to_string())
        })
    }

    fn refill(&self, request: RadioRequest) -> Receiver<Result<RadioPage, String>> {
        let (core, account) = (self.core.clone(), self.account.clone());
        self.answer(async move {
            core.dj_more(&account, &request).await.map_err(|e| e.to_string())
        })
    }

    fn prepare(&self, video_id: &str) -> Receiver<Result<String, String>> {
        let dir = self.core.paths().streams_dir();
        let (account, id) = (self.account.clone(), video_id.to_owned());
        self.answer(prepare_audio(dir, account, id))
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
        let (id, uri) = (video_id.to_owned(), uri.to_owned());
        let work = self.decode_then(None, move |decoder| {
            analyse_track(decoder, &dir, &id, &uri, entry, length)
        });
        self.answer(work)
    }

    fn grid_of(
        &self,
        uri: &str,
        start: f64,
        seconds: f64,
        near: Option<f64>,
    ) -> Receiver<Option<BeatGrid>> {
        let uri = uri.to_owned();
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

/// `kinora-core` answers at once without preparing when its two slots are
/// busy or when the same track is already on its way, so this asks until the
/// track is there.
async fn prepare_audio(
    dir: PathBuf,
    account: AccountConfig,
    id: String,
) -> Result<String, String> {
    let deadline = Instant::now() + PREPARE_TIMEOUT;
    let cookies = account.cookies().await.ok().flatten();
    loop {
        if let Some(uri) = streams::prepared_audio(&id) {
            return Ok(uri);
        }
        streams::prepare_audio_with_ytdlp(dir.clone(), id.clone(), cookies.clone())
            .await
            .map_err(|e| e.to_string())?;
        if let Some(uri) = streams::prepared_audio(&id) {
            return Ok(uri);
        }
        if Instant::now() >= deadline {
            return Err(format!("{id} took too long to prepare"));
        }
        tokio::time::sleep(PREPARE_RETRY).await;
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
