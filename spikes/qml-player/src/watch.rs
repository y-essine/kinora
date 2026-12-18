//! Watch mode behind its screens: where videos come from, what plays one,
//! and what is remembered of what was watched.
//!
//! No Qt here. [`Backend`] is where videos come from: [`CoreBackend`] asks
//! YouTube (`kinora-core` for what is listed, `kstream` for the streams,
//! which stays anonymous), [`DemoBackend`] reads a folder of local videos and
//! a made-up feed (`KQ_WATCH_DEMO`, see `dev/watch-fixtures.sh`) so every
//! screen and the player run without a network. [`Watch`] runs a backend's
//! slow calls on their own threads and keeps the last Home under the app's
//! cache directory; [`Store`] is the local memory of what was watched and
//! how far (Continue watching, History, the red bars on the cards).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use kinora_core::watch::{ChannelCard, ChannelPage, Clip, Details, Found, ListCard, ListPage, chapters_in};
use kinora_core::{Core, Paths};
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

use crate::account::Account;
use crate::dearrow::DeArrow;
use crate::library::{self, Chip, friendly};
use crate::offline::{self, Offline};
pub use crate::sponsor::Segment;

/// What Auto plays at most: sharp on a laptop, decoded by hardware everywhere.
pub const AUTO_HEIGHT: u32 = 1080;
/// What plays at most on a connection that counts its data, unless a higher
/// one is picked for the video at hand.
pub const METERED_HEIGHT: u32 = 480;
/// What plays at most in Light (`crate::perf`), unless picked for the video;
/// and when videos are decoded on the CPU.
pub const LIGHT_HEIGHT: u32 = 720;
pub const LIGHT_SOFT_HEIGHT: u32 = 480;
/// The picture a video starts on when it is to play higher than this: its
/// first frame is a fraction of the data, and the sharp one takes over.
pub const QUICK_HEIGHT: u32 = 360;
/// Below this target the start is the target itself (nothing to gain).
const QUICK_FROM: u32 = 720;
/// A lookup made ahead (the pointer rested on a card) is not made twice within this.
const WARM_FOR: Duration = Duration::from_secs(60 * 60);
/// How long the kept Home is shown before YouTube is asked again.
const HOME_FRESH: u64 = 15 * 60;
/// How many watched videos are remembered.
const SEEN_LIMIT: usize = 300;
/// A video counts as started after this many seconds.
const STARTED: f64 = 10.0;

/// The height to play at. `wanted` is the remembered choice (0: Auto), or,
/// with `chosen`, what was just picked for this video: only that goes above
/// the metered cap.
pub fn height_for(wanted: u32, chosen: bool, metered: bool) -> u32 {
    limit_for(wanted, chosen, metered, light_cap())
}

/// [`height_for`], with Light's cap (0: none): like the metered one, a
/// height picked for the video at hand goes above it.
pub fn limit_for(wanted: u32, chosen: bool, metered: bool, light: u32) -> u32 {
    let base = if wanted > 0 { wanted } else { AUTO_HEIGHT };
    let base = if metered && !chosen { base.min(METERED_HEIGHT) } else { base };
    if light > 0 && !chosen { base.min(light) } else { base }
}

/// What Light holds videos to (0 while Full): 720p, or 480p when they are
/// decoded on the CPU.
pub fn light_cap() -> u32 {
    if !crate::perf::light() {
        0
    } else if crate::perf::software_video() {
        LIGHT_SOFT_HEIGHT
    } else {
        LIGHT_HEIGHT
    }
}

/// One page of a feed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub clips: Vec<Clip>,
    pub next: Option<String>,
    /// Home's topics ("All", "Gaming", "News", …): only with its first page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chips: Vec<Chip>,
}

/// The topics of YouTube's Home that Watch offers: those whose feed is
/// videos. Playlists and mixes are Music mode's, and what is live is left
/// out of Watch's lists.
pub fn topics(chips: Vec<Chip>) -> Vec<Chip> {
    const NOT_VIDEOS: &[&str] = &["Mixes", "Playlists", "Live"];
    let chips: Vec<Chip> = chips.into_iter().filter(|c| !NOT_VIDEOS.contains(&c.title.as_str())).collect();
    // (One topic is no choice.)
    if chips.len() > 1 { chips } else { Vec::new() }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CaptionView {
    pub url: String,
    pub lang: String,
    pub name: String,
    #[serde(default)]
    pub auto: bool,
}

/// What the player needs to show a video. Its links are never logged.
#[derive(Clone, Default, PartialEq, Serialize)]
pub struct Play {
    pub id: String,
    /// The picture: a link or a file. It carries the sound too when `audio` is empty.
    pub video: String,
    /// The sound, when it comes apart from the picture.
    pub audio: String,
    /// What the links' server expects to be asked by; empty for none.
    pub user_agent: String,
    /// The height that plays; 0 when the stream picks its own (live).
    pub height: u32,
    /// The heights there are, highest first.
    pub heights: Vec<u32>,
    pub captions: Vec<CaptionView>,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub description: String,
    pub views: Option<u64>,
    pub seconds: f64,
    pub live: bool,
    /// The connection counts its data.
    pub metered: bool,
    /// The height was held down because of that.
    pub capped: bool,
    /// Light mode's cap on Auto (0: Full).
    pub light_cap: u32,
    /// A lighter picture of the same video to start on (see [`QUICK_HEIGHT`]);
    /// empty when `video` is what starts.
    pub start: String,
    pub start_height: u32,
    /// How long finding the streams took, and whether they had been looked
    /// up ahead ([`Backend::warm`]).
    pub lookup_ms: u32,
    pub warm: bool,
    /// It plays from this computer's files (a video saved offline).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub offline: bool,
}

/// Where Watch mode's videos come from. Every call blocks: [`Watch::ask`]
/// runs them off the UI thread.
pub trait Backend: Send + Sync + 'static {
    fn signed_in(&self) -> bool;
    /// The account's recommendations: the first page, or the one after `token`.
    fn home(&self, token: Option<&str>) -> Result<Page, String>;
    /// The latest uploads of the channels the account follows.
    fn subscriptions(&self) -> Result<Vec<Clip>, String>;
    fn search(&self, query: &str) -> Result<Found, String>;
    fn channel(&self, id: &str) -> Result<ChannelPage, String>;
    fn playlist(&self, id: &str) -> Result<ListPage, String>;
    fn details(&self, id: &str) -> Result<Details, String>;
    /// The streams of a video (see [`height_for`]); `fresh` asks again
    /// instead of using links handed out before.
    fn play(&self, id: &str, wanted: u32, chosen: bool, fresh: bool) -> Result<Play, String>;
    /// Looks a video's streams up ahead of the click, so [`Backend::play`]
    /// finds them there: once per video, and never on a connection that
    /// counts its data.
    fn warm(&self, id: &str);
    /// The parts of a video people marked as not the video (SponsorBlock,
    /// see `crate::sponsor`); none when nothing is known, whatever the reason.
    fn segments(&self, _id: &str) -> Vec<Segment> {
        Vec::new()
    }
    /// The streams of a video to save it offline (see `crate::offline`):
    /// looked up as for playing, the picture at `height` at most.
    fn offline(&self, _id: &str, _height: u32, _fresh: bool) -> Result<offline::Found, offline::Miss> {
        Err(offline::Miss::Never("This video cannot be saved".to_owned()))
    }
}

/// What a list shows of `clips`: without the Shorts when they are hidden,
/// and without the videos in `done` (watched to the end, when those are).
pub fn listed(clips: &[Clip], hide_shorts: bool, done: &HashSet<&str>) -> Vec<Clip> {
    clips.iter().filter(|clip| !(hide_shorts && clip.short) && !done.contains(clip.id.as_str())).cloned().collect()
}

/// A backend as the offline queue asks it.
struct Lookups(Arc<dyn Backend>);

impl offline::Finder for Lookups {
    fn find(&self, id: &str, height: u32, fresh: bool) -> Result<offline::Found, offline::Miss> {
        self.0.offline(id, height, fresh)
    }

    fn segments(&self, id: &str) -> Vec<Segment> {
        self.0.segments(id)
    }
}

/// Why a video's streams could not be had for a download, from what
/// YouTube answered: a push back stops the queue, what will never play is
/// not tried again.
pub fn miss_of(said: &str) -> offline::Miss {
    let lower = said.to_lowercase();
    if lower.contains("your age") || lower.contains("age-restricted") || lower.contains("age restricted") {
        offline::Miss::Never(unplayable(said))
    } else if crate::audio_cache::pushed_back(said) || lower.contains("confirm you") || lower.contains("captcha") {
        offline::Miss::Blocked
    } else if ["private", "members", "payment", "purchase", "unavailable", "removed", "not available"].iter().any(|mark| lower.contains(mark)) {
        offline::Miss::Never(unplayable(said))
    } else {
        offline::Miss::Later(unplayable(said))
    }
}

/// A stream as the download code takes one. Its link is used there and
/// nowhere else.
fn source_of(stream: &kstream::Stream, user_agent: &str) -> crate::audio_cache::Source {
    let ext = match stream.mime_type() {
        "video/mp4" => "mp4",
        "audio/mp4" => "m4a",
        "video/webm" | "audio/webm" => "webm",
        _ => "bin",
    };
    crate::audio_cache::Source {
        url: stream.url.to_string(),
        headers: if user_agent.is_empty() { Vec::new() } else { vec![("User-Agent".to_owned(), user_agent.to_owned())] },
        size: stream.content_length.filter(|size| *size > 0),
        ext: ext.to_owned(),
        key: stream.itag.to_string(),
    }
}

/// What the offline queue gets for a looked-up video.
pub fn offline_of(playback: &kstream::Playback, height: u32) -> Result<offline::Found, offline::Miss> {
    if playback.live {
        return Err(offline::Miss::Never("Live videos cannot be saved".to_owned()));
    }
    let user_agent = playback.profile.user_agent();
    let video = playback.video_at(height).ok_or_else(|| offline::Miss::Never("This video cannot be saved".to_owned()))?;
    let audio = playback
        .best_audio()
        .or_else(|| playback.audio.iter().filter(|s| !s.ciphered && s.audio_default).max_by_key(|s| s.bitrate))
        .ok_or_else(|| offline::Miss::Never("This video cannot be saved".to_owned()))?;
    Ok(offline::Found {
        video: source_of(video, user_agent),
        audio: Some(source_of(audio, user_agent)),
        height: video.height.unwrap_or(0),
        user_agent: user_agent.to_owned(),
        meta: offline::Meta {
            title: playback.title.clone(),
            channel: playback.author.clone(),
            channel_id: playback.channel_id.clone(),
            description: playback.description.clone(),
            seconds: playback.duration.unwrap_or(0.0),
            views: playback.views,
            chapters: chapters_in(&playback.description),
            ..offline::Meta::default()
        },
        captions: playback
            .captions
            .iter()
            .map(|c| CaptionView { url: c.url.to_string(), lang: c.lang.clone(), name: c.name.clone(), auto: c.auto })
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// YouTube
// ---------------------------------------------------------------------------

pub struct CoreBackend {
    core: Arc<Core>,
    account: Account,
    youtube: Option<kstream::Youtube>,
    runtime: Option<Runtime>,
    /// One lookup of a video at a time: the click that comes while it is
    /// being looked up ahead waits for that answer instead of asking again.
    looking: Mutex<HashMap<String, Arc<Mutex<()>>>>,
    /// The videos looked up ahead, and when.
    warmed: Mutex<HashMap<String, Instant>>,
    /// Where SponsorBlock's answers are kept for a day.
    sponsor_dir: PathBuf,
}

impl CoreBackend {
    pub fn new(cache_dir: PathBuf, account: impl Into<Account>) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("kq-watch-io")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        // The same lookup as the music's (`Resolver::use_fast_lookup`): one
        // request as YouTube's visionOS app, without the account, its
        // visitor id its own.
        let options = kstream::PlayerOptions::new()
            .profiles(vec![kstream::ProfileId::VisionOs])
            .cache_dir(cache_dir.join("kstream"))
            .timeout(Duration::from_secs(8));
        let youtube = {
            let _inside = runtime.enter();
            kstream::Youtube::new(options).map_err(|e| eprintln!("Watch: {e}")).ok()
        };
        let sponsor_dir = cache_dir.join("sponsor");
        crate::sponsor::Cache::new(sponsor_dir.clone()).sweep(library::now());
        Ok(Self {
            core: Arc::new(Core::new(Paths::new(cache_dir))),
            account: account.into(),
            youtube,
            runtime: Some(runtime),
            looking: Mutex::default(),
            warmed: Mutex::default(),
            sponsor_dir,
        })
    }

    fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("the runtime lives until drop")
    }

    /// A video's streams (kstream keeps them while its links live).
    fn look(&self, youtube: &kstream::Youtube, id: &str, fresh: bool) -> Result<kstream::Playback, kstream::Error> {
        let turn = self.looking.lock().unwrap_or_else(|e| e.into_inner()).entry(id.to_owned()).or_default().clone();
        let _mine = turn.lock().unwrap_or_else(|e| e.into_inner());
        self.runtime().block_on(async { if fresh { youtube.refresh(id).await } else { youtube.player(id).await } })
    }

    fn warmed(&self, id: &str) -> bool {
        self.warmed.lock().unwrap_or_else(|e| e.into_inner()).get(id).is_some_and(|at| at.elapsed() < WARM_FOR)
    }

    fn wait<T>(&self, work: impl Future<Output = Result<T, kinora_core::Error>>) -> Result<T, String> {
        self.runtime().block_on(work).map_err(|e| {
            eprintln!("Watch: {e}");
            friendly(&e.to_string())
        })
    }

    /// [`Self::wait`] for work done signed in: when YouTube says it is not,
    /// once more with cookies read from the browser again.
    fn signed<T, F: Future<Output = Result<T, kinora_core::Error>>>(&self, work: impl Fn() -> F) -> Result<T, String> {
        match self.runtime().block_on(work()) {
            Err(e) if signed_out(&e.to_string()) => {
                eprintln!("Watch: {e}; reading the account's cookies again");
                self.runtime().block_on(kinora_core::account::forget_cookies());
                self.wait(work())
            }
            done => done.map_err(|e| {
                eprintln!("Watch: {e}");
                friendly(&e.to_string())
            }),
        }
    }
}

fn signed_out(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains("not logged in") || error.contains("signing in to youtube failed")
}

impl Drop for CoreBackend {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// Why a video gave no stream, as a person reads it. `said` is what YouTube
/// answered (never a link).
pub fn unplayable(said: &str) -> String {
    let said = said.to_lowercase();
    if said.contains("your age") || said.contains("age-restricted") || said.contains("age restricted") {
        "This video is age-restricted: YouTube only plays it signed in, and Kinora plays without the account.".to_owned()
    } else if said.contains("not a bot") || said.contains("confirm you") || said.contains("captcha") {
        friendly("not a bot")
    } else if said.contains("request failed") || said.contains("timed out") {
        friendly("error sending request")
    } else if said.contains("private") {
        "This video is private.".to_owned()
    } else if said.contains("members") || said.contains("payment") || said.contains("purchase") {
        "This video is for paying members only.".to_owned()
    } else if said.contains("unavailable") || said.contains("removed") || said.contains("not available") {
        "This video is not available.".to_owned()
    } else {
        "YouTube gave no stream for this video. Try again in a moment.".to_owned()
    }
}

/// What the player gets for a looked-up video.
pub fn play_of(playback: &kstream::Playback, wanted: u32, chosen: bool, metered: bool) -> Result<Play, String> {
    let limit = height_for(wanted, chosen, metered);
    let mut play = Play {
        id: playback.video_id.clone(),
        user_agent: playback.profile.user_agent().to_owned(),
        captions: playback
            .captions
            .iter()
            .map(|c| CaptionView { url: c.url.to_string(), lang: c.lang.clone(), name: c.name.clone(), auto: c.auto })
            .collect(),
        title: playback.title.clone(),
        channel: playback.author.clone(),
        channel_id: playback.channel_id.clone(),
        description: playback.description.clone(),
        views: playback.views,
        seconds: playback.duration.unwrap_or(0.0),
        live: playback.live,
        metered,
        light_cap: light_cap(),
        ..Play::default()
    };
    let audio = playback
        .best_audio()
        .or_else(|| playback.audio.iter().filter(|s| !s.ciphered && s.audio_default).max_by_key(|s| s.bitrate));
    match (playback.video_at(limit).filter(|_| !playback.live), audio, &playback.hls_url) {
        (Some(video), Some(audio), _) => {
            play.video = video.url.to_string();
            play.audio = audio.url.to_string();
            play.height = video.height.unwrap_or(0);
            play.heights = playback.heights();
            play.capped = metered && !chosen && play.heights.first().is_some_and(|best| *best > play.height);
            // Left to pick, it starts light and sharpens once it plays.
            if !chosen && play.height >= QUICK_FROM {
                if let Some(quick) = playback.video_at(QUICK_HEIGHT).filter(|s| s.height.is_some_and(|h| h < play.height)) {
                    play.start = quick.url.to_string();
                    play.start_height = quick.height.unwrap_or(0);
                }
            }
        }
        // Live, or nothing direct: the stream that adapts by itself.
        (_, _, Some(hls)) => play.video = hls.to_string(),
        _ => return Err(unplayable("")),
    }
    Ok(play)
}

impl Backend for CoreBackend {
    fn signed_in(&self) -> bool {
        self.core.account_active(&self.account.get())
    }

    fn home(&self, token: Option<&str>) -> Result<Page, String> {
        let account = self.account.get();
        let page = match token {
            Some(token) => self.signed(|| self.core.home_more(&account, token)),
            None => self.signed(|| self.core.home(&account, None)),
        }?;
        Ok(Page {
            clips: page.videos.iter().filter(|v| v.is_live != Some(true)).map(Clip::from_video).collect(),
            next: page.next,
            chips: topics(page.chips.iter().map(|c| Chip { title: c.title.clone(), token: c.token.clone() }).collect()),
        })
    }

    fn subscriptions(&self) -> Result<Vec<Clip>, String> {
        let account = self.account.get();
        self.signed(|| self.core.watch_subscriptions(&account))
    }

    fn search(&self, query: &str) -> Result<Found, String> {
        self.wait(self.core.watch_search(query))
    }

    fn channel(&self, id: &str) -> Result<ChannelPage, String> {
        self.wait(self.core.watch_channel(id))
    }

    fn playlist(&self, id: &str) -> Result<ListPage, String> {
        let account = self.account.get();
        self.signed(|| self.core.watch_playlist(&account, id))
    }

    fn details(&self, id: &str) -> Result<Details, String> {
        let account = self.account.get();
        self.signed(|| self.core.watch_details(&account, id))
    }

    fn play(&self, id: &str, wanted: u32, chosen: bool, fresh: bool) -> Result<Play, String> {
        let youtube = self.youtube.as_ref().ok_or_else(|| unplayable(""))?;
        let metered = crate::waveform::connection_is_metered();
        let warm = !fresh && self.warmed(id);
        let began = Instant::now();
        let playback = self.look(youtube, id, fresh).map_err(|e| {
            let said: Vec<&str> = e.attempts().iter().map(|a| a.result.as_str()).collect();
            eprintln!("Watch: no stream for {id}: {}", said.join("; "));
            unplayable(&said.join(" "))
        })?;
        let mut play = play_of(&playback, wanted, chosen, metered)?;
        play.lookup_ms = began.elapsed().as_millis() as u32;
        play.warm = warm;
        Ok(play)
    }

    fn warm(&self, id: &str) {
        let Some(youtube) = self.youtube.as_ref() else { return };
        if crate::waveform::connection_is_metered() || self.warmed(id) {
            return;
        }
        self.warmed.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned(), Instant::now());
        // (What it says, if it fails, is said when the video is opened.)
        let _ = self.look(youtube, id, false);
    }

    fn segments(&self, id: &str) -> Vec<Segment> {
        crate::sponsor::segments(&self.sponsor_dir, self.runtime(), id, library::now())
    }

    fn offline(&self, id: &str, height: u32, fresh: bool) -> Result<offline::Found, offline::Miss> {
        let youtube = self.youtube.as_ref().ok_or_else(|| offline::Miss::Later(unplayable("")))?;
        // (The same anonymous lookup as for playing; its links stay in memory.)
        let playback = self.look(youtube, id, fresh).map_err(|e| {
            let said: Vec<&str> = e.attempts().iter().map(|a| a.result.as_str()).collect();
            eprintln!("Watch: no stream to save for {id}: {}", said.join("; "));
            miss_of(&said.join(" "))
        })?;
        offline_of(&playback, height)
    }
}

// ---------------------------------------------------------------------------
// The demo: local videos and a made-up feed
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DemoClip {
    #[serde(flatten)]
    clip: Clip,
    description: String,
    /// Height to file, the sound apart in `audio`.
    renditions: BTreeMap<u32, String>,
    audio: String,
    captions: Vec<CaptionView>,
    likes: Option<u32>,
    /// What SponsorBlock would say of it.
    segments: Vec<Segment>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DemoChannel {
    #[serde(flatten)]
    card: ChannelCard,
    banner: String,
    about: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DemoList {
    #[serde(flatten)]
    card: ListCard,
    clips: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DemoFeed {
    clips: Vec<DemoClip>,
    channels: Vec<DemoChannel>,
    lists: Vec<DemoList>,
    subscriptions: Vec<String>,
    later: Vec<String>,
}

/// A folder made by `dev/watch-fixtures.sh`: `feed.json` and the files it
/// names. A search for `zzz` finds nothing, one for `fail` fails; a clip
/// whose id starts with `blocked` gives no stream. `KQ_WATCH_DEMO_ANON` is a
/// run without an account, `KQ_METERED` counts as everywhere.
pub struct DemoBackend {
    dir: PathBuf,
    feed: DemoFeed,
    anon: bool,
    warmed: Mutex<HashSet<String>>,
    /// What the made-up videos are downloaded from, started with the first download.
    server: std::sync::OnceLock<Option<offline::folder_server::Server>>,
}

const DEMO_PAGE: usize = 12;
const DEMO_CHIPS: &[&str] = &["All", "Music", "Mixes", "Gaming", "News", "Live", "Podcasts", "Cooking", "Nature", "Recently uploaded", "New to you"];

impl DemoBackend {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(dir.join("feed.json")).map_err(|e| format!("{}: {e}", dir.join("feed.json").display()))?;
        let mut feed: DemoFeed = serde_json::from_str(&text).map_err(|e| format!("feed.json: {e}"))?;
        let at = |name: &str| if name.is_empty() || name.contains("://") { name.to_owned() } else { format!("file://{}", dir.join(name).display()) };
        for clip in &mut feed.clips {
            clip.clip.thumb = at(&clip.clip.thumb);
        }
        for channel in &mut feed.channels {
            channel.card.avatar = at(&channel.card.avatar);
            channel.banner = at(&channel.banner);
        }
        for list in &mut feed.lists {
            list.card.thumb = at(&list.card.thumb);
        }
        Ok(Self { dir: dir.to_owned(), feed, anon: std::env::var_os("KQ_WATCH_DEMO_ANON").is_some(), warmed: Mutex::default(), server: std::sync::OnceLock::new() })
    }

    fn pause(millis: u64) {
        std::thread::sleep(Duration::from_millis(millis));
    }

    fn find(&self, id: &str) -> Result<&DemoClip, String> {
        self.feed.clips.iter().find(|c| c.clip.id == id).ok_or_else(|| "This video is not available.".to_owned())
    }

    fn named(&self, ids: &[String]) -> Vec<Clip> {
        ids.iter().filter_map(|id| self.find(id).ok()).map(|c| c.clip.clone()).collect()
    }

    fn file(&self, name: &str) -> String {
        if name.is_empty() { String::new() } else { self.dir.join(name).display().to_string() }
    }
}

impl Backend for DemoBackend {
    fn signed_in(&self) -> bool {
        !self.anon
    }

    fn home(&self, token: Option<&str>) -> Result<Page, String> {
        Self::pause(350);
        if self.anon {
            return Err(friendly("no youtube account"));
        }
        // A topic: some of the videos, in another order; the last one has none.
        if let Some(topic) = token.and_then(|t| t.strip_prefix("chip:")?.parse::<usize>().ok()) {
            let count = self.feed.clips.len();
            let some = if topic + 1 == DEMO_CHIPS.len() { 0 } else { count.min(9) };
            let clips = (0..some).map(|i| self.feed.clips[(topic * 5 + i * 2) % count].clip.clone()).collect();
            return Ok(Page { clips, next: None, chips: Vec::new() });
        }
        let from: usize = token.and_then(|t| t.parse().ok()).unwrap_or(0);
        let clips: Vec<Clip> = self.feed.clips.iter().skip(from).take(DEMO_PAGE).map(|c| c.clip.clone()).collect();
        let next = (from + DEMO_PAGE < self.feed.clips.len()).then(|| (from + DEMO_PAGE).to_string());
        let chips = if from == 0 {
            topics(DEMO_CHIPS.iter().enumerate().map(|(i, title)| Chip { title: (*title).to_owned(), token: (i > 0).then(|| format!("chip:{i}")) }).collect())
        } else {
            Vec::new()
        };
        Ok(Page { clips, next, chips })
    }

    fn subscriptions(&self) -> Result<Vec<Clip>, String> {
        Self::pause(300);
        if self.anon {
            return Err(friendly("no youtube account"));
        }
        Ok(self.named(&self.feed.subscriptions))
    }

    fn search(&self, query: &str) -> Result<Found, String> {
        Self::pause(300);
        let query = query.trim().to_lowercase();
        if query.contains("fail") {
            return Err(friendly("error sending request"));
        }
        if query.contains("zzz") {
            return Ok(Found::default());
        }
        let hit = |text: &str| query.split_whitespace().all(|word| text.to_lowercase().contains(word));
        let mut found = Found {
            clips: self.feed.clips.iter().filter(|c| hit(&format!("{} {}", c.clip.title, c.clip.channel))).map(|c| c.clip.clone()).collect(),
            channels: self.feed.channels.iter().filter(|c| hit(&c.card.name)).map(|c| c.card.clone()).collect(),
            lists: self.feed.lists.iter().filter(|l| hit(&l.card.title)).map(|l| l.card.clone()).collect(),
            corrected: String::new(),
        };
        // Words that name nothing still find something to look at.
        if found.clips.is_empty() && found.channels.is_empty() && found.lists.is_empty() {
            found.clips = self.feed.clips.iter().take(8).map(|c| c.clip.clone()).collect();
        }
        Ok(found)
    }

    fn channel(&self, id: &str) -> Result<ChannelPage, String> {
        Self::pause(300);
        let channel = self.feed.channels.iter().find(|c| c.card.id == id).ok_or_else(|| "This channel is not available.".to_owned())?;
        Ok(ChannelPage {
            channel: channel.card.clone(),
            banner: channel.banner.clone(),
            about: channel.about.clone(),
            clips: self.feed.clips.iter().filter(|c| c.clip.channel_id == id).map(|c| c.clip.clone()).collect(),
        })
    }

    fn playlist(&self, id: &str) -> Result<ListPage, String> {
        Self::pause(300);
        if id == "WL" {
            let clips = self.named(&self.feed.later);
            let list = ListCard { id: "WL".to_owned(), title: "Watch later".to_owned(), count: Some(clips.len() as u64), ..ListCard::default() };
            return Ok(ListPage { list, clips });
        }
        let list = self.feed.lists.iter().find(|l| l.card.id == id).ok_or_else(|| "This playlist is not available.".to_owned())?;
        Ok(ListPage { list: list.card.clone(), clips: self.named(&list.clips) })
    }

    fn details(&self, id: &str) -> Result<Details, String> {
        Self::pause(450);
        let clip = self.find(id)?;
        let at = self.feed.clips.iter().position(|c| c.clip.id == id).unwrap_or(0);
        let count = self.feed.clips.len();
        let channel = self.feed.channels.iter().find(|c| c.card.id == clip.clip.channel_id).map(|c| c.card.clone()).unwrap_or_default();
        Ok(Details {
            clip: clip.clip.clone(),
            description: clip.description.clone(),
            likes: clip.likes,
            chapters: Vec::new(),
            channel,
            next: (1..count.min(13)).map(|step| self.feed.clips[(at + step * 5) % count].clip.clone()).filter(|c| c.id != id).collect(),
        })
    }

    fn warm(&self, id: &str) {
        if crate::waveform::connection_is_metered() || !self.warmed.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_owned()) {
            return;
        }
        Self::pause(250);
    }

    fn segments(&self, id: &str) -> Vec<Segment> {
        Self::pause(200);
        self.find(id).map(|clip| clip.segments.clone()).unwrap_or_default()
    }

    /// Downloaded like a real one, from a server on this machine
    /// (`KQ_OFFLINE_SLOW=MS` makes each answer wait, to look at a download).
    /// An id that starts with `botcheck` is YouTube pushing back.
    fn offline(&self, id: &str, height: u32, _fresh: bool) -> Result<offline::Found, offline::Miss> {
        Self::pause(250);
        if id.starts_with("botcheck") {
            return Err(offline::Miss::Blocked);
        }
        if id.starts_with("blocked") {
            return Err(miss_of("LOGIN_REQUIRED: Sign in to confirm your age"));
        }
        let clip = self.find(id).map_err(offline::Miss::Never)?;
        let server = self
            .server
            .get_or_init(|| {
                let server = offline::folder_server::serve(self.dir.clone()).map_err(|e| eprintln!("Watch: {e}")).ok()?;
                let slow = std::env::var("KQ_OFFLINE_SLOW").ok().and_then(|ms| ms.parse().ok()).unwrap_or(0);
                server.knobs.delay_ms.store(slow, std::sync::atomic::Ordering::SeqCst);
                Some(server)
            })
            .as_ref()
            .ok_or_else(|| offline::Miss::Later(unplayable("")))?;
        let at = |name: &str| crate::audio_cache::Source {
            url: format!("{}{name}", server.base),
            headers: Vec::new(),
            size: None,
            ext: name.rsplit('.').next().unwrap_or("bin").to_owned(),
            key: name.to_owned(),
        };
        let heights: Vec<u32> = clip.renditions.keys().rev().copied().collect();
        let height = heights.iter().copied().find(|h| *h <= height).or(heights.last().copied()).ok_or_else(|| offline::Miss::Never(unplayable("")))?;
        Ok(offline::Found {
            video: at(&clip.renditions[&height]),
            audio: (!clip.audio.is_empty()).then(|| at(&clip.audio)),
            height,
            user_agent: String::new(),
            meta: offline::Meta {
                title: clip.clip.title.clone(),
                channel: clip.clip.channel.clone(),
                channel_id: clip.clip.channel_id.clone(),
                description: clip.description.clone(),
                seconds: clip.clip.seconds,
                views: clip.clip.views,
                chapters: chapters_in(&clip.description),
                ..offline::Meta::default()
            },
            captions: clip.captions.iter().map(|c| CaptionView { url: format!("{}{}", server.base, c.url), ..c.clone() }).collect(),
        })
    }

    fn play(&self, id: &str, wanted: u32, chosen: bool, _fresh: bool) -> Result<Play, String> {
        // (The lookup a real video needs, unless it was made ahead.)
        let warm = self.warmed.lock().unwrap_or_else(|e| e.into_inner()).contains(id);
        let began = Instant::now();
        if !warm {
            Self::pause(250);
        }
        if id.starts_with("blocked") {
            return Err(unplayable("LOGIN_REQUIRED: Sign in to confirm your age"));
        }
        let clip = self.find(id)?;
        let metered = crate::waveform::connection_is_metered();
        let limit = height_for(wanted, chosen, metered);
        let heights: Vec<u32> = clip.renditions.keys().rev().copied().collect();
        let height = heights.iter().copied().find(|h| *h <= limit).or(heights.last().copied()).ok_or_else(|| unplayable(""))?;
        let quick = heights.iter().copied().find(|h| *h <= QUICK_HEIGHT).filter(|h| !chosen && height >= QUICK_FROM && *h < height);
        Ok(Play {
            start: quick.map(|h| self.file(&clip.renditions[&h])).unwrap_or_default(),
            start_height: quick.unwrap_or(0),
            lookup_ms: began.elapsed().as_millis() as u32,
            warm,
            id: id.to_owned(),
            video: self.file(&clip.renditions[&height]),
            audio: self.file(&clip.audio),
            user_agent: String::new(),
            height,
            capped: metered && !chosen && heights.first().is_some_and(|best| *best > height),
            light_cap: light_cap(),
            heights,
            captions: clip.captions.iter().map(|c| CaptionView { url: self.file(&c.url), ..c.clone() }).collect(),
            title: clip.clip.title.clone(),
            channel: clip.clip.channel.clone(),
            channel_id: clip.clip.channel_id.clone(),
            description: clip.description.clone(),
            views: clip.clip.views,
            seconds: clip.clip.seconds,
            live: false,
            metered,
            offline: false,
        })
    }
}

// ---------------------------------------------------------------------------
// What was watched
// ---------------------------------------------------------------------------

/// A video that was watched, and how far.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    #[serde(flatten)]
    pub clip: Clip,
    pub position: f64,
    pub duration: f64,
    /// When it was last watched, in seconds since 1970.
    pub at: u64,
}

impl Seen {
    /// Watched to the end: the last twentieth (ten seconds at least) is credits.
    pub fn done(&self) -> bool {
        self.duration > 0.0 && self.position >= self.duration - (self.duration * 0.05).max(10.0)
    }

    pub fn fraction(&self) -> f64 {
        if self.duration <= 0.0 {
            0.0
        } else if self.done() {
            1.0
        } else {
            (self.position / self.duration).clamp(0.0, 1.0)
        }
    }

    /// Worth going on with: started, not finished.
    pub fn open(&self) -> bool {
        self.position >= STARTED && !self.done()
    }
}

/// What was watched, the latest first, kept in one file.
#[derive(Debug, Default)]
pub struct Store {
    path: Option<PathBuf>,
    seen: Vec<Seen>,
}

impl Store {
    /// `dir`: where `seen.json` is kept; `None` keeps nothing.
    pub fn load(dir: Option<&Path>) -> Self {
        let path = dir.map(|dir| dir.join("seen.json"));
        let seen = path
            .as_ref()
            .and_then(|path| std::fs::read_to_string(path).ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        Self { path, seen }
    }

    pub fn all(&self) -> &[Seen] {
        &self.seen
    }

    /// Where to go on from: the start for a video that was finished or
    /// hardly begun.
    pub fn resume(&self, id: &str) -> f64 {
        self.seen.iter().find(|s| s.clip.id == id).filter(|s| s.open()).map_or(0.0, |s| s.position)
    }

    /// `clip` is at `position` of `duration` now: it leads the list.
    pub fn note(&mut self, clip: &Clip, position: f64, duration: f64, now: u64) {
        if clip.id.is_empty() || !position.is_finite() || !duration.is_finite() {
            return;
        }
        let mut clip = clip.clone();
        if clip.seconds <= 0.0 {
            clip.seconds = duration;
        }
        self.seen.retain(|s| s.clip.id != clip.id);
        self.seen.insert(0, Seen { clip, position: position.max(0.0), duration: duration.max(0.0), at: now });
        self.seen.truncate(SEEN_LIMIT);
    }

    pub fn forget(&mut self, id: &str) {
        self.seen.retain(|s| s.clip.id != id);
    }

    pub fn clear(&mut self) {
        self.seen.clear();
    }

    /// Written beside and moved in: a reader never sees half a file.
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let Ok(text) = serde_json::to_string(&self.seen) else { return };
        let partial = path.with_extension("json.part");
        let kept = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&partial, text))
            .and_then(|()| std::fs::rename(&partial, path));
        if let Err(e) = kept {
            eprintln!("Watch: could not keep what was watched: {e}");
        }
    }
}

// ---------------------------------------------------------------------------
// Watch mode
// ---------------------------------------------------------------------------

/// Home as it was last shown.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Home {
    pub saved: u64,
    pub feed: Page,
    pub subscriptions: Vec<Clip>,
    pub later: Vec<Clip>,
}

impl Home {
    pub fn is_fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.saved) < HOME_FRESH
    }
}

pub struct Watch {
    backend: Arc<dyn Backend>,
    /// Where Home and what was watched are kept; `None` keeps nothing.
    dir: Option<PathBuf>,
    demo: bool,
    /// The videos saved to this computer; `None` where nothing is kept.
    offline: Option<Offline>,
    dearrow: DeArrow,
}

/// Where the application keeps what is the user's own (not a cache): under
/// `XDG_DATA_HOME`. `KQ_DATA` says so instead.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KQ_DATA") {
        return dir.into();
    }
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir)
        .join("kinora-qml")
}

/// The connection, as the offline queue asks about it.
pub fn link_now() -> offline::Link {
    if !crate::waveform::connection_is_up() {
        offline::Link::Down
    } else if crate::waveform::connection_is_metered() {
        offline::Link::Metered
    } else {
        offline::Link::Up
    }
}

fn offline_in(dir: PathBuf, backend: &Arc<dyn Backend>) -> Option<Offline> {
    let pace = if std::env::var("KQ_OFFLINE_PACE").is_ok_and(|pace| pace == "fast") { offline::Pace::fast() } else { offline::Pace::default() };
    Offline::open(dir, Arc::new(Lookups(backend.clone())), link_now, pace).map_err(|e| eprintln!("Watch: offline videos: {e}")).ok()
}

impl Watch {
    /// Watch mode for this run: the folder `KQ_WATCH_DEMO` names (nothing is
    /// asked of YouTube, what is watched is kept in the run's own cache), a
    /// made-up empty one in the other demos, YouTube otherwise.
    pub fn from_env() -> Self {
        let cache = crate::cache_dir();
        if let Some(dir) = std::env::var_os("KQ_WATCH_DEMO").filter(|dir| !dir.is_empty()) {
            let backend: Arc<dyn Backend> = match DemoBackend::open(Path::new(&dir)) {
                Ok(backend) => Arc::new(backend),
                Err(e) => {
                    eprintln!("Watch: {e}");
                    Arc::new(Nothing)
                }
            };
            let offline = offline_in(data_dir().join("offline-demo"), &backend);
            return Self { backend, dir: Some(cache.join("watch-demo")), demo: true, offline, dearrow: DeArrow::demo() };
        }
        if std::env::var_os("KQ_DJ_DEMO").is_some() || std::env::var_os("KQ_LIB_DEMO").is_some() {
            return Self { backend: Arc::new(Nothing), dir: None, demo: true, offline: None, dearrow: DeArrow::demo() };
        }
        let backend: Arc<dyn Backend> = match CoreBackend::new(cache.clone(), Account::shared()) {
            Ok(backend) => Arc::new(backend),
            Err(e) => {
                eprintln!("Watch: {e}");
                Arc::new(Nothing)
            }
        };
        let offline = offline_in(data_dir().join("offline"), &backend);
        Self { backend, dir: Some(cache.join("watch")), demo: false, offline, dearrow: DeArrow::new(cache.join("dearrow.json")) }
    }

    pub fn with(backend: Arc<dyn Backend>, dir: Option<PathBuf>) -> Self {
        Self { backend, dir, demo: false, offline: None, dearrow: DeArrow::demo() }
    }

    pub fn offline(&self) -> Option<&Offline> {
        self.offline.as_ref()
    }

    pub fn dearrow(&self) -> &DeArrow {
        &self.dearrow
    }

    pub fn signed_in(&self) -> bool {
        self.backend.signed_in()
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    pub fn store(&self) -> Store {
        Store::load(self.dir.as_deref())
    }

    /// Runs `work` on its own thread and hands its answer to `done` there.
    pub fn ask<T: Send + 'static>(&self, work: impl FnOnce(&dyn Backend) -> T + Send + 'static, done: impl FnOnce(T) + Send + 'static) {
        let backend = self.backend.clone();
        let spawned = std::thread::Builder::new().name("kq-watch".into()).spawn(move || done(work(backend.as_ref())));
        if let Err(e) = spawned {
            eprintln!("Watch: could not start a thread: {e}");
        }
    }

    pub fn kept_home(&self) -> Option<Home> {
        let text = std::fs::read_to_string(self.dir.as_ref()?.join("home.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    pub fn keep_home(&self, home: &Home) {
        let Some(dir) = &self.dir else { return };
        let Ok(text) = serde_json::to_string(home) else { return };
        let (path, partial) = (dir.join("home.json"), dir.join("home.json.part"));
        let kept = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&partial, text)).and_then(|()| std::fs::rename(&partial, &path));
        if let Err(e) = kept {
            eprintln!("Watch: could not keep Home: {e}");
        }
    }
}

/// Nothing to watch: the other demos, or a backend that could not start.
struct Nothing;

impl Backend for Nothing {
    fn signed_in(&self) -> bool {
        false
    }
    fn home(&self, _token: Option<&str>) -> Result<Page, String> {
        Ok(Page::default())
    }
    fn subscriptions(&self) -> Result<Vec<Clip>, String> {
        Ok(Vec::new())
    }
    fn search(&self, _query: &str) -> Result<Found, String> {
        Ok(Found::default())
    }
    fn channel(&self, _id: &str) -> Result<ChannelPage, String> {
        Err("This channel is not available.".to_owned())
    }
    fn playlist(&self, _id: &str) -> Result<ListPage, String> {
        Err("This playlist is not available.".to_owned())
    }
    fn details(&self, _id: &str) -> Result<Details, String> {
        Err("This video is not available.".to_owned())
    }
    fn warm(&self, _id: &str) {}

    fn play(&self, _id: &str, _wanted: u32, _chosen: bool, _fresh: bool) -> Result<Play, String> {
        Err(unplayable(""))
    }
}

/// A video id out of what was typed or pasted: a link to a video, or the
/// eleven characters themselves.
pub fn video_id_in(text: &str) -> Option<String> {
    let text = text.trim();
    let is_id = |id: &str| id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if !library::is_link(text) {
        return None;
    }
    let after = |mark: &str| text.split_once(mark).map(|(_, rest)| rest.chars().take(11).collect::<String>());
    ["v=", "youtu.be/", "/shorts/", "/live/", "/embed/"].into_iter().filter_map(after).find(|id| is_id(id))
}

/// A playlist id out of a link (`list=`), when the link names no video.
pub fn playlist_id_in(text: &str) -> Option<String> {
    let text = text.trim();
    if !library::is_link(text) {
        return None;
    }
    let (_, rest) = text.split_once("list=")?;
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    (id.len() >= 2).then_some(id)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn clip(id: &str) -> Clip {
        Clip { id: id.to_owned(), title: format!("Video {id}"), channel: "A channel".to_owned(), seconds: 600.0, ..Clip::default() }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("kq-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn auto_is_1080_and_a_metered_connection_holds_it_at_480() {
        assert_eq!(height_for(0, false, false), 1080);
        assert_eq!(height_for(0, false, true), 480);
        // A remembered choice is held down too, a lower one is kept.
        assert_eq!(height_for(1440, false, false), 1440);
        assert_eq!(height_for(1440, false, true), 480);
        assert_eq!(height_for(360, false, true), 360);
        // Picked for this video just now: as asked, metered or not.
        assert_eq!(height_for(1080, true, true), 1080);
        // Light: Auto and a remembered height are held to its cap, a height picked now is not.
        assert_eq!(limit_for(0, false, false, 720), 720);
        assert_eq!(limit_for(1440, false, false, 720), 720);
        assert_eq!(limit_for(0, false, true, 720), 480);
        assert_eq!(limit_for(1080, true, false, 480), 1080);
        assert_eq!(limit_for(360, false, false, 720), 360);
    }

    #[test]
    fn a_video_resumes_where_it_was_left_unless_hardly_begun_or_finished() {
        let mut store = Store::load(None);
        store.note(&clip("a"), 240.0, 600.0, 1);
        store.note(&clip("b"), 4.0, 600.0, 2);
        store.note(&clip("c"), 595.0, 600.0, 3);
        assert_eq!(store.resume("a"), 240.0);
        assert_eq!(store.resume("b"), 0.0);
        assert_eq!(store.resume("c"), 0.0);
        assert_eq!(store.resume("never"), 0.0);
        let by_id = |id: &str| store.all().iter().find(|s| s.clip.id == id).unwrap().clone();
        assert!(by_id("a").open() && !by_id("b").open() && !by_id("c").open());
        assert!(by_id("c").done());
        assert_eq!(by_id("a").fraction(), 0.4);
        assert_eq!(by_id("c").fraction(), 1.0);
        // A long video's last twentieth is its end; a short one's last ten seconds.
        let long = Seen { clip: clip("l"), position: 3450.0, duration: 3600.0, at: 0 };
        assert!(long.done());
        let short = Seen { clip: clip("s"), position: 45.0, duration: 60.0, at: 0 };
        assert!(!short.done());
    }

    #[test]
    fn the_latest_watched_leads_once_and_is_kept_on_disk() {
        let dir = temp("store");
        let mut store = Store::load(Some(&dir));
        store.note(&clip("a"), 20.0, 600.0, 1);
        store.note(&clip("b"), 30.0, 600.0, 2);
        store.note(&clip("a"), 90.0, 600.0, 3);
        let ids: Vec<&str> = store.all().iter().map(|s| s.clip.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        store.save();
        let again = Store::load(Some(&dir));
        assert_eq!(again.all(), store.all());
        assert_eq!(again.resume("a"), 90.0);
        // Not a number, or no id: nothing is noted.
        store.note(&clip("x"), f64::NAN, 600.0, 4);
        store.note(&clip(""), 10.0, 600.0, 4);
        assert_eq!(store.all().len(), 2);
        store.forget("a");
        assert_eq!(store.all().len(), 1);
        for extra in 0..SEEN_LIMIT + 5 {
            store.note(&clip(&format!("n{extra}")), 50.0, 600.0, 10);
        }
        assert_eq!(store.all().len(), SEEN_LIMIT);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn links_to_videos_and_playlists_are_told_from_words() {
        assert_eq!(video_id_in("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=12").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id_in("https://youtu.be/dQw4w9WgXcQ?si=abc").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id_in("youtube.com/shorts/dQw4w9WgXcQ").as_deref(), Some("dQw4w9WgXcQ"));
        assert_eq!(video_id_in("how to brew tea"), None);
        assert_eq!(video_id_in("https://www.youtube.com/playlist?list=PLabc_123-x"), None);
        assert_eq!(playlist_id_in("https://www.youtube.com/playlist?list=PLabc_123-x&si=1").as_deref(), Some("PLabc_123-x"));
        assert_eq!(playlist_id_in("list=PLabc"), None);
    }

    #[test]
    fn what_youtube_refuses_is_said_plainly() {
        assert!(unplayable("LOGIN_REQUIRED: Sign in to confirm you're not a bot").contains("robot"));
        assert!(unplayable("LOGIN_REQUIRED: Sign in to confirm your age").contains("age-restricted"));
        assert!(unplayable("request failed: error sending request").contains("reach YouTube"));
        assert!(unplayable("UNPLAYABLE: This video is private").contains("private"));
        assert!(unplayable("ERROR: Video unavailable").contains("not available"));
        assert!(unplayable("").contains("no stream"));
    }

    fn stream(itag: u32, mime: &str, codec: &str, height: Option<u32>, bitrate: u64) -> kstream::Stream {
        kstream::Stream {
            itag,
            mime: mime.to_owned(),
            codec: codec.to_owned(),
            bitrate,
            width: height.map(|h| h * 16 / 9),
            height,
            fps: height.map(|_| 30),
            url: url::Url::parse(&format!("https://rr1---sn-x.googlevideo.com/videoplayback?itag={itag}")).unwrap(),
            init_range: Some((0, 700)),
            index_range: Some((701, 1000)),
            content_length: Some(1_000_000),
            audio_track: None,
            audio_default: true,
            hdr: false,
            ciphered: false,
        }
    }

    fn playback() -> kstream::Playback {
        kstream::Playback {
            video_id: "abcdefghijk".into(),
            profile: kstream::ProfileId::VisionOs,
            title: "A video".into(),
            duration: Some(600.0),
            live: false,
            hls_url: None,
            expires_in: 21_600,
            expires_at: Instant::now() + Duration::from_secs(3600),
            audio: vec![stream(140, "audio/mp4", "mp4a.40.2", None, 130_000), stream(251, "audio/webm", "opus", None, 140_000)],
            video: vec![
                stream(137, "video/mp4", "avc1.640028", Some(1080), 4_000_000),
                stream(136, "video/mp4", "avc1.4d401f", Some(720), 2_000_000),
                stream(135, "video/mp4", "avc1.4d401e", Some(480), 1_000_000),
                stream(313, "video/webm", "vp09.00.50.08", Some(2160), 12_000_000),
            ],
            visitor_data: None,
            format_count: 6,
            tracking: None,
            author: "A channel".into(),
            channel_id: "UCabc".into(),
            description: "0:00 Intro".into(),
            views: Some(1234),
            captions: vec![kstream::Caption { url: url::Url::parse("https://www.youtube.com/api/timedtext?v=a&fmt=vtt").unwrap(), lang: "en".into(), name: "English".into(), auto: false }],
        }
    }

    #[test]
    fn the_player_gets_picture_and_sound_apart_at_the_height_that_fits() {
        let play = play_of(&playback(), 0, false, false).unwrap();
        assert!(play.video.contains("itag=137") && play.audio.contains("itag=251"));
        assert_eq!((play.height, play.capped, play.metered), (1080, false, false));
        assert_eq!(play.heights, [2160, 1080, 720, 480]);
        assert_eq!((play.channel.as_str(), play.captions.len(), play.seconds), ("A channel", 1, 600.0));
        assert!(!play.user_agent.is_empty());

        let metered = play_of(&playback(), 0, false, true).unwrap();
        assert!(metered.video.contains("itag=135"));
        assert_eq!((metered.height, metered.capped, metered.metered), (480, true, true));
        // Picked just now: played as asked, and nothing was held down.
        let picked = play_of(&playback(), 720, true, true).unwrap();
        assert_eq!((picked.height, picked.capped), (720, false));
    }

    #[test]
    fn a_download_gets_the_picture_at_its_height_and_the_best_sound_with_their_sizes() {
        let found = offline_of(&playback(), 720).ok().unwrap();
        assert!(found.video.url.contains("itag=136") && found.audio.as_ref().unwrap().url.contains("itag=251"));
        assert_eq!((found.height, found.video.ext.as_str(), found.video.key.as_str(), found.video.size), (720, "mp4", "136", Some(1_000_000)));
        assert_eq!(found.audio.as_ref().unwrap().ext, "webm");
        // Asked as the player asks: the same client's name, and nothing else.
        assert_eq!(found.video.headers.len(), 1);
        assert_eq!(found.video.headers[0].0, "User-Agent");
        assert_eq!((found.meta.title.as_str(), found.meta.description.as_str(), found.captions.len()), ("A video", "0:00 Intro", 1));
        // Auto's 1080p; a height the video does not have gives the next one down.
        assert!(offline_of(&playback(), offline::AUTO_HEIGHT).ok().unwrap().video.url.contains("itag=137"));
        assert_eq!(offline_of(&playback(), 900).ok().unwrap().height, 720);
        let live = kstream::Playback { live: true, ..playback() };
        assert_eq!(offline_of(&live, 720).err(), Some(offline::Miss::Never("Live videos cannot be saved".to_owned())));
    }

    #[test]
    fn a_bot_check_stops_downloads_and_what_never_plays_is_not_tried_again() {
        for said in ["LOGIN_REQUIRED: Sign in to confirm you're not a bot", "HTTP 429 Too Many Requests", "please solve this captcha"] {
            assert_eq!(miss_of(said), offline::Miss::Blocked, "{said}");
        }
        // (Age is asked for with nearly the same words: that is not a push back.)
        assert!(matches!(miss_of("LOGIN_REQUIRED: Sign in to confirm your age"), offline::Miss::Never(why) if why.contains("age-restricted")));
        assert!(matches!(miss_of("UNPLAYABLE: This video is private"), offline::Miss::Never(_)));
        assert!(matches!(miss_of("ERROR: Video unavailable"), offline::Miss::Never(_)));
        assert!(matches!(miss_of("request failed: timed out"), offline::Miss::Later(_)));
        assert!(matches!(miss_of(""), offline::Miss::Later(_)));
    }

    #[test]
    fn shorts_and_finished_videos_are_left_out_of_a_list_when_asked() {
        let clips = [clip("one"), Clip { short: true, ..clip("two") }, clip("three")];
        let ids = |list: Vec<Clip>| list.into_iter().map(|c| c.id).collect::<Vec<_>>();
        let none = HashSet::new();
        assert_eq!(ids(listed(&clips, true, &none)), ["one", "three"]);
        assert_eq!(ids(listed(&clips, false, &none)), ["one", "two", "three"]);
        assert_eq!(ids(listed(&clips, true, &HashSet::from(["three"]))), ["one"]);
        // A Short is marked in what is kept, and only there.
        let kept = serde_json::to_string(&clips[..2]).unwrap();
        assert_eq!(kept.matches("\"short\":true").count(), 1);
        assert!(!kept.contains("\"short\":false"));
        assert!(serde_json::from_str::<Vec<Clip>>(&kept).unwrap()[1].short);
    }

    #[test]
    fn a_made_up_video_is_saved_through_the_real_queue_and_plays_from_its_files() {
        // (A folder of its own: the other test's is made anew while this one runs.)
        let dir = temp("demo-saved");
        std::fs::copy(demo_dir_in("demo-saved-feed").join("feed.json"), dir.join("feed.json")).unwrap();
        for (name, size) in [("one-360.mp4", 30_000), ("one-720.mp4", 90_000), ("one.m4a", 9_000), ("one.jpg", 700)] {
            std::fs::write(dir.join(name), vec![7u8; size]).unwrap();
        }
        std::fs::write(dir.join("one.en.vtt"), "WEBVTT\n\n00:00.000 --> 00:02.000\nTea\n").unwrap();
        let backend: Arc<dyn Backend> = Arc::new(DemoBackend::open(&dir).unwrap());
        let saved = Offline::open(dir.join("saved"), Arc::new(Lookups(backend.clone())), || offline::Link::Up, offline::Pace::fast()).unwrap();
        let one = backend.search("tea").unwrap().clips.remove(0);
        saved.save(&one, 480, 0, "").unwrap();
        saved.save(&clip("blocked1"), 0, 0, "").unwrap();
        let began = Instant::now();
        while saved.list().iter().any(|s| matches!(s.state, offline::State::Queued | offline::State::Downloading)) {
            assert!(began.elapsed() < Duration::from_secs(20), "the downloads did not end");
            std::thread::sleep(Duration::from_millis(20));
        }
        let play = saved.play("one").expect("saved");
        // 480p asked for: the 360p there is.
        assert_eq!((play.height, play.offline, play.title.as_str()), (360, true, "Tea, slowly"));
        assert_eq!(std::fs::read(&play.video).unwrap().len(), 30_000);
        assert_eq!(std::fs::read(&play.audio).unwrap().len(), 9_000);
        assert!(std::fs::read_to_string(&play.captions[0].url).unwrap().contains("Tea"));
        let meta = saved.meta("one").unwrap();
        assert_eq!((meta.chapters.len(), meta.segments.len()), (3, 2));
        assert!(saved.thumb("one").is_some());
        // The one YouTube only plays signed in says so, and was asked for once.
        let blocked = saved.get("blocked1").unwrap();
        assert_eq!(blocked.state, offline::State::Failed);
        assert!(blocked.error.contains("age-restricted"));
    }

    #[test]
    fn left_to_pick_it_starts_on_a_light_picture_and_a_chosen_height_does_not() {
        let mut all = playback();
        all.video.push(stream(134, "video/mp4", "avc1.4d401e", Some(360), 500_000));
        let play = play_of(&all, 0, false, false).unwrap();
        assert!(play.start.contains("itag=134") && play.video.contains("itag=137"));
        assert_eq!(play.start_height, 360);
        // No 360p: the lowest there is.
        assert!(play_of(&playback(), 0, false, false).unwrap().start.contains("itag=135"));
        // The height the user picked plays from its first frame; so does a low one.
        assert!(play_of(&all, 1080, true, false).unwrap().start.is_empty());
        assert!(play_of(&all, 0, false, true).unwrap().start.is_empty());
    }

    #[test]
    fn a_live_video_plays_the_stream_that_adapts_by_itself() {
        let mut live = playback();
        live.live = true;
        live.hls_url = Some(url::Url::parse("https://manifest.googlevideo.com/api/manifest/hls_variant/x.m3u8").unwrap());
        let play = play_of(&live, 0, false, false).unwrap();
        assert!(play.video.ends_with(".m3u8") && play.audio.is_empty());
        assert!(play.heights.is_empty() && play.live);
        // Nothing at all to play.
        let mut none = playback();
        none.video.clear();
        assert!(play_of(&none, 0, false, false).is_err());
    }

    fn demo_dir() -> PathBuf {
        demo_dir_in("demo")
    }

    fn demo_dir_in(name: &str) -> PathBuf {
        let dir = temp(name);
        std::fs::write(
            dir.join("feed.json"),
            r#"{
              "clips": [
                {"id": "one", "title": "Tea, slowly", "channel": "Kettle", "channel_id": "UCkettle", "thumb": "one.jpg", "seconds": 90, "views": 1200, "age": "2 days ago", "live": false,
                 "description": "0:00 Intro\n0:30 Water\n1:00 Leaves", "renditions": {"360": "one-360.mp4", "720": "one-720.mp4"}, "audio": "one.m4a",
                 "captions": [{"url": "one.en.vtt", "lang": "en", "name": "English"}],
                 "segments": [{"start": 20, "end": 35, "category": "sponsor"}, {"start": 0, "end": 8, "category": "intro"}]},
                {"id": "two", "title": "Bread at home", "channel": "Oven", "channel_id": "UCoven", "thumb": "two.jpg", "seconds": 200, "views": null, "age": "", "live": false,
                 "renditions": {"720": "two-720.mp4"}},
                {"id": "blocked1", "title": "Not for everyone", "channel": "Oven", "channel_id": "UCoven", "thumb": "", "seconds": 10, "age": "", "live": false}
              ],
              "channels": [{"id": "UCoven", "name": "Oven", "avatar": "oven.jpg", "subscribers": 5000, "handle": "@oven", "about": "Bread."}],
              "lists": [{"id": "PLbake", "title": "Baking", "thumb": "two.jpg", "owner": "Oven", "count": 2, "clips": ["two", "one", "gone"]}],
              "subscriptions": ["two"],
              "later": ["one"]
            }"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn the_demo_folder_is_a_whole_youtube() {
        let dir = demo_dir();
        // SAFETY: tests that read this variable all set it to the same value.
        unsafe { std::env::set_var("KQ_METERED", "no") };
        let demo = DemoBackend::open(&dir).unwrap();
        let home = demo.home(None).unwrap();
        assert_eq!((home.clips.len(), home.next.is_none()), (3, true));
        assert_eq!(home.clips[0].thumb, format!("file://{}", dir.join("one.jpg").display()));
        assert_eq!(demo.subscriptions().unwrap()[0].id, "two");
        assert_eq!(demo.search("bread").unwrap().clips[0].id, "two");
        assert_eq!(demo.search("oven").unwrap().channels[0].handle, "@oven");
        assert!(demo.search("zzz").unwrap().clips.is_empty() && demo.search("fail").is_err());
        let channel = demo.channel("UCoven").unwrap();
        assert_eq!((channel.clips.len(), channel.about.as_str()), (2, "Bread."));
        // A list plays in its own order; a video that is gone is left out.
        let list = demo.playlist("PLbake").unwrap();
        assert_eq!(list.clips.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["two", "one"]);
        assert_eq!(demo.playlist("WL").unwrap().clips[0].id, "one");
        let details = demo.details("one").unwrap();
        assert_eq!(chapters_in(&details.description).len(), 3);
        assert!(details.next.iter().all(|c| c.id != "one") && !details.next.is_empty());

        let play = demo.play("one", 0, false, false).unwrap();
        assert_eq!((play.height, play.heights.clone()), (720, vec![720, 360]));
        assert_eq!(play.video, dir.join("one-720.mp4").display().to_string());
        assert_eq!(play.audio, dir.join("one.m4a").display().to_string());
        assert_eq!(play.captions[0].url, dir.join("one.en.vtt").display().to_string());
        assert_eq!((play.start.clone(), play.start_height, play.warm), (dir.join("one-360.mp4").display().to_string(), 360, false));
        assert_eq!(demo.play("one", 360, true, false).unwrap().height, 360);
        assert!(demo.play("one", 720, true, false).unwrap().start.is_empty());
        // Looked up ahead: the click finds it there.
        demo.warm("two");
        let warm = demo.play("two", 0, false, false).unwrap();
        assert!(warm.warm && warm.lookup_ms < 200);
        assert!(demo.play("blocked1", 0, false, false).err().unwrap().contains("age-restricted"));
        assert_eq!(demo.segments("one")[0], Segment { start: 20.0, end: 35.0, category: "sponsor".into() });
        assert!(demo.segments("two").is_empty() && demo.segments("nowhere").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_has_the_topics_that_are_videos() {
        let demo = DemoBackend::open(&demo_dir_in("topics")).unwrap();
        let home = demo.home(None).unwrap();
        let titles: Vec<&str> = home.chips.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles[..3], ["All", "Music", "Gaming"]);
        assert!(!titles.contains(&"Mixes") && !titles.contains(&"Live") && home.chips[0].token.is_none());
        // A topic is a feed of its own, without the topics again.
        let gaming = demo.home(home.chips[2].token.as_deref()).unwrap();
        assert!(!gaming.clips.is_empty() && gaming.chips.is_empty() && gaming.next.is_none());
        assert_ne!(gaming.clips[0].id, home.clips[0].id);
        assert!(demo.home(home.chips.last().unwrap().token.as_deref()).unwrap().clips.is_empty());
        // One topic alone is nothing to choose from.
        assert!(topics(vec![Chip { title: "All".into(), token: None }, Chip { title: "Mixes".into(), token: Some("m".into()) }]).is_empty());
    }

    #[test]
    fn home_is_kept_for_the_next_start() {
        let dir = temp("home");
        let watch = Watch::with(Arc::new(Nothing), Some(dir.clone()));
        assert!(watch.kept_home().is_none());
        let home = Home { saved: 100, feed: Page { clips: vec![clip("a")], next: Some("t".into()), chips: vec![Chip { title: "All".into(), token: None }, Chip { title: "News".into(), token: Some("n".into()) }] }, subscriptions: vec![clip("b")], later: Vec::new() };
        watch.keep_home(&home);
        assert_eq!(watch.kept_home(), Some(home.clone()));
        assert!(home.is_fresh(100 + HOME_FRESH - 1) && !home.is_fresh(100 + HOME_FRESH));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
