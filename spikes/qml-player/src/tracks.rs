//! From a video id to something the decks can play, as fast as it can be:
//!
//! 1. a whole file on disk ([`crate::audio_cache`]): nothing to wait for;
//! 2. else the stream, from what is remembered or from the resolver helper
//!    ([`crate::resolver`]): the direct link, which plays at once while the
//!    file is fetched behind it, or the HLS manifest when there is no such link;
//! 3. when the file arrives, the one-pass analysis ([`crate::analysis`]) reads it.
//!
//! The source a deck is given is decided when it loads and never changed
//! under it: a track that started from the link finishes from the link.
//!
//! Ahead of time ([`Tracks::coming`]): the next tracks of the session (two,
//! or a few more while the DJ puts them in order) are resolved and fetched at
//! low priority, the soonest first, and that work is cancelled when the queue
//! changes. On a metered connection nothing is prefetched or fetched
//! whole: only what is played is streamed.
//!
//! Offline: the songs pinned in the cache (the liked ones, see
//! [`crate::audio_cache`]) are fetched in the background by its download
//! queue, which gets their streams and the state of the connection from here
//! ([`PinsOf`]). Where the system says what the connection is
//! ([`Tracks::set_network`], the phone), a song that is not on disk fails at
//! once with no connection, with a message that says so.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[cfg(test)]
use kinora_core::AccountConfig;

use crate::account::Account;
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::analysis::{Analyser, Phase};
use crate::audio_cache::{self, AudioCache, Priority, Source};
use crate::resolver::{self, Kind, Prio, Request, Resolved, Resolver};
use crate::{sources, timing};

/// How long an answer about the connection is good for.
const METERED_FRESH: Duration = Duration::from_secs(20);
/// Ahead of time, this many tracks are fetched side by side (the next two);
/// the ones after them wait for the line to be free, so that they never slow
/// down the track that is needed first.
const SIDE_BY_SIDE: usize = 2;
/// How often a track further ahead looks whether the line is free.
const LINE_FREE_EVERY: Duration = Duration::from_millis(500);
/// The helper loads Python and yt-dlp this long after launch.
const WARM_UP_AFTER: Duration = Duration::from_millis(1200);
/// What a song that is not on disk fails with when there is no connection.
pub const NOT_DOWNLOADED: &str = "No connection, and this song is not downloaded";

/// The connection, as the system tells it (the phone does; see [`Tracks::set_network`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    pub online: bool,
    /// Counts its data: cellular, a hotspot, Low Data Mode.
    pub metered: bool,
}

/// Whether the connection counts its data, asked at most every few seconds.
pub struct Metered {
    asked: Mutex<Option<(bool, Instant)>>,
    ask: Box<dyn Fn() -> bool + Send + Sync>,
}

impl Metered {
    pub fn new(ask: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self { asked: Mutex::new(None), ask: Box::new(ask) }
    }

    /// The last answer, if it is fresh. Never blocks.
    pub fn known(&self) -> Option<bool> {
        self.asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .filter(|(_, at)| at.elapsed() < METERED_FRESH)
            .map(|(metered, _)| metered)
    }

    /// The answer; asks (a few commands) when the last one is stale.
    pub fn get(&self) -> bool {
        if let Some(known) = self.known() {
            return known;
        }
        let metered = (self.ask)();
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = Some((metered, Instant::now()));
        metered
    }
}

pub struct Tracks {
    handle: Handle,
    pub resolver: Resolver,
    pub cache: Arc<AudioCache>,
    pub analyser: Analyser,
    metered: Arc<Metered>,
    account: Account,
    /// The stream each video was last handed out as.
    uris: Mutex<HashMap<String, String>>,
    /// Videos a download is being watched for.
    watching: Mutex<Vec<String>>,
    /// Counts the plans of what is coming, so an old one stops.
    plan: AtomicU64,
    planned: Mutex<Vec<String>>,
    /// Videos whose direct link a deck refused: they go by their manifest.
    refused: Mutex<Vec<String>>,
    /// The connection as the system tells it, where it does (else `None`:
    /// nothing is known but what [`Metered`] finds out).
    network: Mutex<Option<Network>>,
}

/// The download queue of the pinned songs asks [`Tracks`] through this.
struct PinsOf(Weak<Tracks>);

impl audio_cache::PinSource for PinsOf {
    fn locate(&self, id: String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Source, audio_cache::Error>> + Send>> {
        let tracks = self.0.upgrade();
        Box::pin(async move {
            let Some(tracks) = tracks else {
                return Err(audio_cache::Error::Cancelled);
            };
            // In the background, a bot check is not answered with the
            // account: it stops the queue (and one that was just seen while
            // playing does too). Nothing else is tried either: the lookup is
            // the one that plays, with its one client.
            if tracks.resolver.bot_check_held() {
                return Err(audio_cache::Error::Blocked(resolver::Error::BotCheck.to_string()));
            }
            let request = Request { video: id.clone(), prio: Prio::Later, hls: false, cookies: None };
            let resolved = tracks.resolver.resolve(request).await.map_err(|error| match error {
                resolver::Error::BotCheck => audio_cache::Error::Blocked(error.to_string()),
                resolver::Error::Other(why) if audio_cache::pushed_back(&why) => audio_cache::Error::Blocked(why),
                resolver::Error::Other(why) => audio_cache::Error::Failed(why),
            })?;
            match resolved.kind {
                Kind::Direct(direct) => Ok(Source {
                    url: direct.url.clone(),
                    headers: direct.headers.clone(),
                    size: direct.size,
                    ext: direct.ext.clone(),
                    key: direct.format.clone(),
                }),
                Kind::Hls(_) => Err(audio_cache::Error::Failed("it has no file to fetch, only a stream".into())),
            }
        })
    }

    fn link(&self) -> audio_cache::Link {
        let Some(tracks) = self.0.upgrade() else {
            return audio_cache::Link::Offline;
        };
        match tracks.network() {
            Some(Network { online: false, .. }) => audio_cache::Link::Offline,
            Some(Network { metered: true, .. }) => audio_cache::Link::Metered,
            Some(_) => audio_cache::Link::Free,
            None if tracks.metered.get() => audio_cache::Link::Metered,
            None => audio_cache::Link::Free,
        }
    }

    fn ended(&self, id: &str, outcome: &Result<PathBuf, audio_cache::Error>) {
        let Some(tracks) = self.0.upgrade() else {
            return;
        };
        match outcome {
            // Read now, in the background: offline, its beats and its
            // structure are there when it is mixed.
            Ok(path) => tracks.analyser.submit(id, path, None, false),
            // Its link no longer works: the next try extracts again.
            Err(audio_cache::Error::Expired) => tracks.resolver.forget(id),
            Err(audio_cache::Error::Cancelled) => {}
            Err(error) => eprintln!("DJ: could not download {id}: {error}"),
        }
    }
}

fn file_uri(path: &std::path::Path) -> Option<String> {
    url::Url::from_file_path(path).ok().map(|url| url.to_string())
}

impl Tracks {
    pub fn new(
        handle: Handle,
        cache_dir: PathBuf,
        dirs: crate::analysis::Dirs,
        decoder: Arc<dyn crate::engine::api::Decoder>,
        account: Account,
        program: &str,
        metered: impl Fn() -> bool + Send + Sync + 'static,
        // The size limit of the audio cache in bytes (songs that were only
        // played; pinned ones do not count). `None`: the default, 2 GB.
        // `KQ_AUDIO_CACHE_MB` goes over both.
        cache_limit: Option<u64>,
    ) -> Arc<Self> {
        let metered = Arc::new(Metered::new(metered));
        let limit = std::env::var("KQ_AUDIO_CACHE_MB")
            .ok()
            .and_then(|mb| mb.parse::<u64>().ok())
            .map_or(cache_limit.unwrap_or(audio_cache::DEFAULT_LIMIT), |mb| mb * 1_000_000);
        let asked = metered.clone();
        let cache = AudioCache::new(cache_dir.join("audio"), limit, handle.clone(), move || {
            // (Fresh: `prepare` asks before it fetches. If it is stale, a
            // slow answer would hold a worker, so it counts as not metered
            // only when it was asked not long ago.)
            asked.known().unwrap_or_else(|| asked.get())
        });
        let analyser = Analyser::new(dirs, decoder);
        crate::analysis::install(analyser.clone());
        let resolver = Resolver::new(handle.clone(), cache_dir.clone(), cache_dir.join("streams"), program);
        // (Tests never reach YouTube; `KQ_NO_FAST_LOOKUP=1` tries the helper only.)
        if !cfg!(test) && std::env::var_os("KQ_NO_FAST_LOOKUP").is_none_or(|v| v.is_empty() || v == "0") {
            resolver.use_fast_lookup(cache_dir.join("kstream"));
        }
        let tracks = Arc::new(Self {
            handle,
            resolver,
            cache,
            analyser,
            metered,
            account,
            uris: Mutex::new(HashMap::new()),
            watching: Mutex::new(Vec::new()),
            plan: AtomicU64::new(0),
            planned: Mutex::new(Vec::new()),
            refused: Mutex::new(Vec::new()),
            network: Mutex::new(None),
        });
        // (Does nothing until a song is pinned.)
        tracks.cache.start_downloads(Arc::new(PinsOf(Arc::downgrade(&tracks))), audio_cache::Pace::default());
        tracks
    }

    /// The system says what the connection is (the phone does, on every
    /// change). The download queue of the pinned songs looks again.
    pub fn set_network(&self, network: Network) {
        *self.network.lock().unwrap_or_else(|e| e.into_inner()) = Some(network);
        self.cache.poke_downloads();
    }

    /// The connection as the system told it, if it ever did.
    pub fn network(&self) -> Option<Network> {
        *self.network.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The system says there is no connection.
    pub fn offline(&self) -> bool {
        self.network().is_some_and(|network| !network.online)
    }

    /// Loads the resolver helper in the background, a moment from now.
    pub fn warm_up(&self) {
        self.resolver.warm_up_after(WARM_UP_AFTER);
        // The connection is looked at too, off the first track's way.
        let metered = self.metered.clone();
        self.handle.spawn_blocking(move || {
            metered.get();
        });
    }

    /// What to open for a video that was prepared: its whole file when it is
    /// there, else the stream it was handed out as.
    pub fn stream_of(&self, id: &str) -> Option<String> {
        if let Some(path) = self.cache.path_of(id) {
            return path.to_str().map(str::to_owned);
        }
        self.uris.lock().unwrap_or_else(|e| e.into_inner()).get(id).cloned()
    }

    /// The local file for a stream the decks were handed, when the song is on disk.
    pub fn localise(&self, uri: &str) -> Option<String> {
        let id = sources::id_of(uri)?;
        self.cache.path_of(&id)?.to_str().map(str::to_owned)
    }

    fn note_uri(&self, id: &str, uri: &str) {
        self.uris.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned(), uri.to_owned());
    }

    /// A video that is already a whole file: the answer without any waiting.
    /// The analysis is asked for if what it makes is not kept yet.
    pub fn instant(&self, id: &str, urgent: bool) -> Option<String> {
        let path = self.cache.path_of(id)?;
        let uri = path.to_str()?.to_owned();
        self.note_uri(id, &uri);
        self.analyser.submit(id, &path, None, urgent);
        timing::note(id, "cached", "whole file on disk");
        Some(uri)
    }

    /// Something to play for `id`: waits for the stream, not for the file.
    pub async fn prepare(self: &Arc<Self>, id: &str, prio: Prio) -> Result<String, String> {
        timing::mark(id, "asked");
        if let Some(uri) = self.instant(id, prio == Prio::Now) {
            return Ok(uri);
        }
        // Known to be offline: no file, no song. Said at once, so the DJ
        // moves on to one it has instead of waiting for requests to fail.
        if self.offline() {
            return Err(NOT_DOWNLOADED.to_owned());
        }
        // (The first answer about the connection runs beside the extraction.)
        let metered = {
            let me = self.clone();
            self.handle.spawn_blocking(move || me.metered.get())
        };
        let started = Instant::now();
        let hls = self.refused.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|known| known == id);
        let from_memory = !hls && self.resolver.cached(id).is_some();
        let resolved = self.resolve(id, prio, hls).await?;
        timing::note(
            id,
            "resolved",
            &format!("{:.0}ms, {}", started.elapsed().as_secs_f64() * 1e3, if from_memory { "remembered" } else { "extracted" }),
        );
        let metered = metered.await.unwrap_or(false);

        let uri = match &resolved.kind {
            Kind::Hls(path) => file_uri(path).ok_or_else(|| "its manifest has no address".to_owned())?,
            Kind::Direct(direct) => {
                sources::register(&direct.url, id, direct.user_agent());
                if !metered {
                    self.fetch(id, direct, prio);
                }
                // The file if it is already there (a prefetch that finished
                // while this waited), else the link: plays at once.
                self.cache.path_of(id).and_then(|path| path.to_str().map(str::to_owned)).unwrap_or_else(|| direct.url.clone())
            }
        };
        self.note_uri(id, &uri);
        Ok(uri)
    }

    /// A deck could not open the direct link of a video: from now on it is
    /// played from its HLS manifest, which the helper makes from the same
    /// extraction. The file on disk (if the fetch got that far) is still good.
    pub fn refused(&self, id: &str) {
        self.resolver.forget(id);
        let mut refused = self.refused.lock().unwrap_or_else(|e| e.into_inner());
        if !refused.iter().any(|known| known == id) {
            refused.push(id.to_owned());
        }
    }

    /// The stream of a video; after a bot check, with the account.
    async fn resolve(&self, id: &str, prio: Prio, hls: bool) -> Result<Resolved, String> {
        let mut cookies = if self.resolver.bot_check_held() { self.account.get().cookies().await.ok().flatten() } else { None };
        loop {
            let request = Request { video: id.to_owned(), prio, hls, cookies: cookies.clone() };
            match self.resolver.resolve(request).await {
                Ok(resolved) => return Ok(resolved),
                Err(resolver::Error::BotCheck) if cookies.is_none() => {
                    cookies = self.account.get().cookies().await.ok().flatten();
                    if cookies.is_none() {
                        return Err(resolver::Error::BotCheck.to_string());
                    }
                    self.resolver.note_bot_check();
                }
                Err(e) => return Err(e.to_string()),
            }
        }
    }

    /// Starts fetching a direct file, and has the analysis read it when it is whole.
    fn fetch(self: &Arc<Self>, id: &str, direct: &resolver::Direct, prio: Prio) {
        let source = Source {
            url: direct.url.clone(),
            headers: direct.headers.clone(),
            size: direct.size,
            ext: direct.ext.clone(),
            key: direct.format.clone(),
        };
        let priority = if prio == Prio::Now { Priority::Now } else { Priority::Later };
        let began = Instant::now();
        match self.cache.fetch(id, source, priority) {
            Ok(receiver) => {
                self.analyser.expect(id);
                self.watch(id, receiver, began);
            }
            Err(audio_cache::Error::Metered) => {}
            Err(e) => eprintln!("DJ: could not fetch {id}: {e}"),
        }
    }

    fn watch(self: &Arc<Self>, id: &str, mut receiver: watch::Receiver<audio_cache::State>, began: Instant) {
        {
            let mut watching = self.watching.lock().unwrap_or_else(|e| e.into_inner());
            if watching.iter().any(|known| known == id) {
                return;
            }
            watching.push(id.to_owned());
        }
        let (me, id) = (self.clone(), id.to_owned());
        self.handle.spawn(async move {
            let outcome = loop {
                let state = receiver.borrow_and_update().clone();
                if !matches!(state, audio_cache::State::Running { .. }) {
                    break state;
                }
                if receiver.changed().await.is_err() {
                    break receiver.borrow().clone();
                }
            };
            me.watching.lock().unwrap_or_else(|e| e.into_inner()).retain(|known| *known != id);
            match outcome {
                audio_cache::State::Done(path) => {
                    timing::note(&id, "download", &format!("{:.0}ms", began.elapsed().as_secs_f64() * 1e3));
                    me.analyser.submit(&id, &path, None, false);
                }
                audio_cache::State::Failed(error) => {
                    if error == audio_cache::Error::Expired {
                        // Its link no longer works: the next ask extracts again.
                        me.resolver.forget(&id);
                    }
                    if error != audio_cache::Error::Cancelled {
                        eprintln!("DJ: could not fetch {id}: {error}");
                    }
                    me.analyser.abandon(&id);
                }
                audio_cache::State::Running { .. } => {}
            }
        });
    }

    /// What is heard (`now`) and what comes next (`next`) changed: the next
    /// tracks are got ready at low priority and what is no longer wanted
    /// is cancelled. Does nothing on a metered connection.
    pub fn coming(self: &Arc<Self>, now: &[String], next: &[String]) {
        let keep: Vec<String> = now.iter().chain(next).cloned().collect();
        self.cache.protect(&keep);
        let generation = self.plan.fetch_add(1, Ordering::SeqCst) + 1;
        let stale: Vec<String> = {
            let mut planned = self.planned.lock().unwrap_or_else(|e| e.into_inner());
            let stale = planned.iter().filter(|id| !keep.contains(id)).cloned().collect();
            *planned = next.to_vec();
            stale
        };
        self.resolver.cancel(&stale);
        self.cache.cancel_later_except(&keep);
        for id in &stale {
            self.analyser.abandon(id);
        }
        if next.is_empty() {
            return;
        }
        let (me, next) = (self.clone(), next.to_vec());
        self.handle.spawn(async move {
            let metered = {
                let asked = me.clone();
                tokio::task::spawn_blocking(move || asked.metered.get()).await.unwrap_or(false)
            };
            if metered {
                return;
            }
            // One after the other: the first is the one that is needed first.
            for (index, id) in next.into_iter().enumerate() {
                // (Light: one at a time.)
                let side_by_side = if crate::perf::light() { 1 } else { SIDE_BY_SIDE };
                while index >= side_by_side && me.cache.busy() && me.plan.load(Ordering::SeqCst) == generation {
                    tokio::time::sleep(LINE_FREE_EVERY).await;
                }
                if me.plan.load(Ordering::SeqCst) != generation {
                    return;
                }
                if me.phase_is_ready(&id) {
                    continue;
                }
                if let Err(why) = me.prepare(&id, Prio::Later).await {
                    if why != "cancelled" {
                        eprintln!("DJ: could not get {id} ready ahead of time: {why}");
                    }
                }
            }
        });
    }

    /// Nothing is left to do ahead of time for this video.
    fn phase_is_ready(&self, id: &str) -> bool {
        self.cache.path_of(id).is_some() && matches!(self.analyser.phase(id), Phase::Done | Phase::Unknown | Phase::Wave)
            && self.analyser.is_kept(id)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::Ordering;

    use super::*;
    use crate::audio_cache::test_server::{self, Server};
    use crate::engine::decode::MpvDecoder;

    struct Rig {
        runtime: tokio::runtime::Runtime,
        dir: PathBuf,
        server: Server,
        song: PathBuf,
    }

    fn rig(name: &str) -> Option<Rig> {
        let fixtures = std::env::var_os("KQ_TEST_FIXTURES")?;
        let song = PathBuf::from(fixtures).join("song-128bpm.opus");
        if !song.is_file() {
            eprintln!("SKIPPED: no fixture song-128bpm.opus");
            return None;
        }
        let dir = std::env::temp_dir().join(format!("kq-tracks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let server = test_server::serve(std::fs::read(&song).unwrap());
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        Some(Rig { runtime, dir, server, song })
    }

    impl Rig {
        /// A stand-in for `kinora-prepare --serve` that points at the test server.
        fn helper(&self) -> String {
            let script = self.dir.join("fake-prepare");
            let size = std::fs::metadata(&self.song).unwrap().len();
            let body = format!(
                r#"#!/bin/sh
echo '{{"ready":true}}'
while read line; do
  case "$line" in
    *'"op":"resolve"'*)
      id=$(echo "$line" | sed 's/.*"id":\([0-9]*\).*/\1/')
      echo "$line" >> "{dir}/asked"
      case "$line" in
        *'"mode":"hls"'*)
          echo '#EXTM3U' > "{dir}/x.audio.m3u8"
          printf '{{"id":%s,"ok":true,"kind":"hls","path":"{dir}/x.audio.m3u8","expires":%s}}\n' "$id" $(( $(date +%s) + 7200 )) ;;
        *)
          printf '{{"id":%s,"ok":true,"kind":"direct","url":"{url}","ext":"webm","size":{size},"duration":100.0,"expires":%s,"headers":{{"User-Agent":"T/1"}},"format":"251"}}\n' "$id" $(( $(date +%s) + 7200 )) ;;
      esac ;;
  esac
done
"#,
                dir = self.dir.display(),
                url = self.server.url,
            );
            std::fs::write(&script, body).unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            script.display().to_string()
        }

        fn tracks(&self, metered: bool) -> Arc<Tracks> {
            let dirs = crate::analysis::Dirs::under(&self.dir);
            Tracks::new(
                self.runtime.handle().clone(),
                self.dir.clone(),
                dirs,
                Arc::new(MpvDecoder),
                AccountConfig::anonymous().into(),
                &self.helper(),
                move || metered,
                None,
            )
        }

        fn asked(&self) -> usize {
            std::fs::read_to_string(self.dir.join("asked")).map_or(0, |text| text.lines().count())
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let until = Instant::now() + Duration::from_secs(30);
        while !done() {
            assert!(Instant::now() < until, "never: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_new_track_plays_from_its_link_and_is_fetched_and_read_once() {
        let Some(rig) = rig("new") else {
            return;
        };
        let tracks = rig.tracks(false);
        let uri = rig.runtime.block_on(tracks.prepare("abcdefghijk", Prio::Now)).unwrap();
        // The link (the file is not there yet), or the file if the fetch was quick.
        assert!(uri == rig.server.url || uri.ends_with("abcdefghijk.webm"), "{uri}");
        wait("the file", || tracks.cache.path_of("abcdefghijk").is_some());
        wait("the analysis", || tracks.analyser.phase("abcdefghijk") == Phase::Done);
        assert_eq!(rig.server.stats.agents.lock().unwrap().first().map(String::as_str), Some("T/1"));
        let downloaded = rig.server.stats.bytes.load(Ordering::SeqCst);
        assert_eq!(downloaded as u64, std::fs::metadata(&rig.song).unwrap().len(), "one download");

        // The same song again, and after a restart: the file, at once, with no
        // extraction and no request.
        let local = tracks.stream_of("abcdefghijk").unwrap();
        assert!(local.ends_with("abcdefghijk.webm"));
        let started = Instant::now();
        assert_eq!(tracks.instant("abcdefghijk", true), Some(local.clone()));
        assert!(started.elapsed() < Duration::from_millis(20));
        let restarted = rig.tracks(false);
        assert_eq!(restarted.instant("abcdefghijk", true), Some(local.clone()));
        assert_eq!(restarted.analyser.phase("abcdefghijk"), Phase::Done, "its analysis is kept");
        assert_eq!(rig.asked(), 1);
        assert_eq!(rig.server.stats.bytes.load(Ordering::SeqCst), downloaded);

        // Anything that opens the stream the deck was given opens the file.
        sources::register("http://example.invalid/x", "abcdefghijk", None);
        assert_eq!(tracks.localise("http://example.invalid/x"), Some(local));
        assert_eq!(tracks.localise("http://example.invalid/unknown"), None);
    }

    #[test]
    fn a_refused_link_is_replaced_by_the_manifest() {
        let Some(rig) = rig("refused") else {
            return;
        };
        let tracks = rig.tracks(true);
        let first = rig.runtime.block_on(tracks.prepare("refusedrefu", Prio::Now)).unwrap();
        assert_eq!(first, rig.server.url);
        tracks.refused("refusedrefu");
        let second = rig.runtime.block_on(tracks.prepare("refusedrefu", Prio::Now)).unwrap();
        assert!(second.starts_with("file://") && second.ends_with("x.audio.m3u8"), "{second}");
        assert_eq!(rig.asked(), 2, "the memory of the refused link was dropped");
        // And it stays so: the manifest is what is remembered now.
        assert_eq!(rig.runtime.block_on(tracks.prepare("refusedrefu", Prio::Now)).unwrap(), second);
    }

    #[test]
    fn a_metered_connection_streams_and_fetches_nothing() {
        let Some(rig) = rig("metered") else {
            return;
        };
        let tracks = rig.tracks(true);
        let uri = rig.runtime.block_on(tracks.prepare("meteredmete", Prio::Now)).unwrap();
        assert_eq!(uri, rig.server.url, "plays from the link");
        // Ahead of time: not even the extraction.
        // (Six: as many as the DJ asks for while it puts its queue in order.)
        let next: Vec<String> = (1..=6).map(|n| format!("nextnextne{n}")).collect();
        tracks.coming(&["meteredmete".to_owned()], &next);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(rig.asked(), 1, "only the track that is played was resolved");
        assert_eq!(rig.server.stats.bytes.load(Ordering::SeqCst), 0, "not a byte fetched whole");
        assert!(tracks.cache.path_of("meteredmete").is_none());
        assert_eq!(tracks.analyser.phase("meteredmete"), Phase::Unknown, "the view goes the old way");
    }

    #[test]
    fn the_next_two_tracks_are_ready_before_they_are_asked_for() {
        let Some(rig) = rig("ahead") else {
            return;
        };
        let tracks = rig.tracks(false);
        tracks.coming(&["nowplaying1".to_owned()], &["aheadahead1".to_owned(), "aheadahead2".to_owned()]);
        wait("both fetched and read", || {
            ["aheadahead1", "aheadahead2"].iter().all(|id| tracks.cache.path_of(id).is_some() && tracks.analyser.phase(id) == Phase::Done)
        });
        assert_eq!(rig.asked(), 2, "the next two, one extraction each");
        // Asked for later: answered at once, from disk, no more asking.
        let started = Instant::now();
        assert!(tracks.instant("aheadahead1", true).is_some());
        assert!(started.elapsed() < Duration::from_millis(20));
        assert_eq!(rig.asked(), 2);

        // The queue changed: what is not wanted any more is dropped, the rest kept.
        tracks.coming(&["aheadahead2".to_owned()], &["aheadahead1".to_owned()]);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(rig.asked(), 2, "nothing is fetched twice");
        assert!(tracks.cache.path_of("aheadahead2").is_some());
    }

    #[test]
    fn tracks_further_ahead_are_fetched_too_after_the_next_ones() {
        let Some(rig) = rig("further") else {
            return;
        };
        let tracks = rig.tracks(false);
        let next: Vec<String> = (1..=5).map(|n| format!("furtherfur{n}")).collect();
        tracks.coming(&["nowplaying2".to_owned()], &next);
        wait("all fetched and read", || next.iter().all(|id| tracks.cache.path_of(id).is_some() && tracks.analyser.phase(id) == Phase::Done));
        assert_eq!(rig.asked(), 5, "one extraction each");
        let asked = std::fs::read_to_string(rig.dir.join("asked")).unwrap();
        let place = |id: &str| asked.lines().position(|line| line.contains(id)).unwrap();
        assert!(next.windows(2).all(|pair| place(&pair[0]) < place(&pair[1])), "the soonest first: {asked}");
    }

    /// `KQ_MEASURE_FILE=<audio file> KQ_TIMING=1 cargo test --release -- measure_a_song --nocapture`:
    /// the stages of a song that is served from this machine, with the real
    /// resolver replaced by a script: what the app itself costs.
    #[test]
    fn measure_a_song() {
        let Some(file) = std::env::var_os("KQ_MEASURE_FILE") else {
            return;
        };
        let Some(mut rig) = rig("measure") else {
            return;
        };
        rig.song = PathBuf::from(file);
        rig.server = test_server::serve(std::fs::read(&rig.song).unwrap());
        let tracks = rig.tracks(false);
        let started = Instant::now();
        let uri = rig.runtime.block_on(tracks.prepare("measuremeee", Prio::Now)).unwrap();
        eprintln!("prepared in {:.0}ms ({})", started.elapsed().as_secs_f64() * 1e3, if uri.starts_with("http") { "link" } else { "file" });
        wait("the analysis", || tracks.analyser.phase("measuremeee") == Phase::Done);
        eprintln!("all in {:.0}ms", started.elapsed().as_secs_f64() * 1e3);
        let started = Instant::now();
        let again = tracks.instant("measuremeee", true);
        eprintln!("replay answered in {:.3}ms ({})", started.elapsed().as_secs_f64() * 1e3, again.is_some());
    }
}
