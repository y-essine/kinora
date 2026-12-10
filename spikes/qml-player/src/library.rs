//! The music library behind the browsing screens: Home's shelves and feed,
//! search, what was played lately, and what is kept on disk between runs.
//!
//! No Qt here. [`Backend`] is where the music comes from: [`CoreBackend`]
//! asks `kinora-core` (YouTube), [`DemoBackend`] makes it up for working on
//! the screens without a network. [`Library`] runs a backend's slow calls on
//! their own threads and keeps the last Home and the recent picks under the
//! app's cache directory. [`Tickets`] is how an answer that was overtaken by
//! a newer question is told apart and dropped.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kinora_core::dj::{Track, TrackKind};
use kinora_core::search::{AlbumCard, SearchPage, SearchSource, cover_at};
use crate::account::Account;
use kinora_core::{Core, HomePage, Paths, PlaylistCard, PlaylistKind};
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

/// How long the kept Home is shown without asking YouTube again.
pub const HOME_FRESH: Duration = Duration::from_secs(15 * 60);
/// How many recent picks are kept.
pub const RECENT_LIMIT: usize = 8;
/// The chip Home opens on when the account's Home has it.
pub const DEFAULT_CHIP: &str = "Music";
/// The side small pictures (rows, tiles) are asked for.
const THUMB_SIDE: u32 = 120;

/// One thing a list shows and the DJ can play: a song, a video, a playlist,
/// an album, a mix.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// `song`, `video`, `mix`, `playlist`, `album`, or `mymix` (the account's
    /// endless mix, which has no id).
    pub kind: String,
    /// A video id for songs and videos, a playlist id for playlists and
    /// mixes, YouTube Music's browse id for albums.
    pub iid: String,
    pub title: String,
    /// Who it is by, and what else is worth a second line.
    pub subtitle: String,
    /// The picture at full size, for the player.
    pub cover: String,
    /// The picture for a row or a tile.
    pub thumb: String,
    /// Length in seconds; 0 when unknown or not a track.
    pub seconds: f64,
    /// A few characters over the picture: how many tracks, or nothing.
    pub badge: String,
    /// The picture is 16:9 (YouTube) rather than square (YouTube Music).
    pub wide: bool,
}

impl Item {
    pub fn is_track(&self) -> bool {
        matches!(self.kind.as_str(), "song" | "video")
    }

    /// The account's own mix.
    pub fn my_mix(signed_in: bool) -> Self {
        Self {
            kind: "mymix".to_owned(),
            title: if signed_in { "My Mix" } else { "Popular Mix" }.to_owned(),
            subtitle: if signed_in { "Picked for you, without an end" } else { "What plays everywhere right now" }.to_owned(),
            wide: true,
            ..Self::default()
        }
    }

    pub fn from_track(track: &Track) -> Self {
        let cover = track.thumbnail.as_ref().map(ToString::to_string).unwrap_or_default();
        let mut subtitle = track.artists_line();
        if let Some(album) = track.album.as_ref().filter(|a| !a.name.is_empty() && a.name != track.title) {
            if !subtitle.is_empty() {
                subtitle.push_str(" · ");
            }
            subtitle.push_str(&album.name);
        }
        Self {
            kind: if track.kind == TrackKind::Song { "song" } else { "video" }.to_owned(),
            iid: track.id.clone(),
            title: track.title.clone(),
            subtitle,
            thumb: cover_at(&cover, THUMB_SIDE),
            cover,
            seconds: track.duration.map_or(0.0, |d| d.as_secs_f64()),
            badge: String::new(),
            wide: track.kind != TrackKind::Song,
        }
    }

    /// `wide`: the listing's pictures are YouTube's (16:9).
    pub fn from_playlist(card: &PlaylistCard, wide: bool) -> Self {
        let cover = card.thumbnail.as_ref().map(ToString::to_string).unwrap_or_default();
        let (kind, name) = match card.kind {
            PlaylistKind::Mix => ("mix", "Mix"),
            PlaylistKind::Playlist => ("playlist", "Playlist"),
            PlaylistKind::Album => ("album", "Album"),
        };
        let subtitle = match card.owner.as_deref().map(str::trim).filter(|o| !o.is_empty()) {
            Some(owner) => format!("{name} · {owner}"),
            None => name.to_owned(),
        };
        Self {
            // An album from a playlist listing has a playlist id: it plays as one.
            kind: if kind == "album" { "playlist" } else { kind }.to_owned(),
            iid: card.id.clone(),
            title: card.title.clone(),
            subtitle,
            thumb: cover_at(&cover, THUMB_SIDE * 2),
            cover,
            seconds: 0.0,
            badge: card.video_count.map(|n| n.to_string()).unwrap_or_default(),
            wide,
        }
    }

    pub fn from_album(card: &AlbumCard) -> Self {
        let cover = card.thumbnail.as_ref().map(ToString::to_string).unwrap_or_default();
        let mut subtitle = card.kind.clone();
        for part in [card.artists.clone(), card.year.map(|y| y.to_string()).unwrap_or_default()] {
            if !part.is_empty() {
                subtitle.push_str(" · ");
                subtitle.push_str(&part);
            }
        }
        Self {
            kind: "album".to_owned(),
            iid: card.id.clone(),
            title: card.title.clone(),
            subtitle,
            thumb: cover_at(&cover, THUMB_SIDE * 2),
            cover,
            seconds: 0.0,
            badge: String::new(),
            wide: false,
        }
    }
}

/// A topic of the account's Home ("All", "Music", …).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chip {
    pub title: String,
    /// What loads its feed; `None` for the first one.
    pub token: Option<String>,
}

/// One page of the Home feed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FeedPage {
    pub videos: Vec<Item>,
    /// The page's mixes, playlists and albums.
    pub lists: Vec<Item>,
    /// Only on a first page.
    pub chips: Vec<Chip>,
    pub next: Option<String>,
}

impl FeedPage {
    pub fn from_home(page: &HomePage) -> Self {
        let videos = page
            .videos
            .iter()
            .filter(|v| v.is_live != Some(true) && v.duration.is_some())
            .map(|v| {
                let cover = v.thumbnail.as_ref().map(ToString::to_string).unwrap_or_default();
                let by = v.uploader.name.trim();
                Item {
                    kind: "video".to_owned(),
                    iid: v.id.id.clone(),
                    title: v.title.clone(),
                    subtitle: by.strip_suffix(" - Topic").unwrap_or(by).to_owned(),
                    thumb: cover.clone(),
                    cover,
                    seconds: v.duration.map_or(0.0, |d| d.num_seconds().max(0) as f64),
                    badge: String::new(),
                    wide: true,
                }
            })
            .collect();
        Self {
            videos,
            lists: page.playlists.iter().map(|card| Item::from_playlist(card, true)).collect(),
            chips: page.chips.iter().map(|c| Chip { title: c.title.clone(), token: c.token.clone() }).collect(),
            next: page.next.clone(),
        }
    }
}

/// A titled row of cards.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shelf {
    pub key: String,
    pub title: String,
    pub items: Vec<Item>,
}

/// Home's rows: the mixes (the account's own first), then its playlists.
/// A row without cards is left out.
pub fn shelves(signed_in: bool, mixes: &[Item], playlists: &[Item]) -> Vec<Shelf> {
    let mut made = vec![Item::my_mix(signed_in)];
    made.extend(mixes.iter().cloned());
    let mut out = vec![Shelf { key: "mixes".to_owned(), title: "Made for you".to_owned(), items: made }];
    if !playlists.is_empty() {
        out.push(Shelf { key: "playlists".to_owned(), title: "Your playlists".to_owned(), items: playlists.to_vec() });
    }
    out
}

/// What a search found, as the screen lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub tracks: Vec<Item>,
    /// Albums and playlists.
    pub lists: Vec<Item>,
    /// What was searched for instead, or nothing.
    pub corrected: String,
    /// The albums and playlists are still to be asked for.
    #[serde(skip)]
    pub lists_wanted: bool,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.lists.is_empty()
    }

    /// The tracks of a search. YouTube Music has albums and playlists to go
    /// with them; the plain YouTube fallback does not.
    pub fn from_page(page: &SearchPage) -> Self {
        Self {
            tracks: page.tracks.iter().map(Item::from_track).collect(),
            lists: Self::lists_of(page),
            corrected: page.corrected.clone().unwrap_or_default(),
            lists_wanted: page.source == SearchSource::Music && !page.tracks.is_empty(),
        }
    }

    /// A search's albums, then its playlists, with YouTube Music's square covers.
    pub fn lists_of(page: &SearchPage) -> Vec<Item> {
        let mut lists: Vec<Item> = page.albums.iter().map(Item::from_album).collect();
        lists.extend(page.playlists.iter().map(|card| Item::from_playlist(card, false)));
        lists
    }
}

/// Home as it was last shown, kept on disk so the next start shows it at once.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Home {
    /// When it was fetched, in seconds since 1970.
    pub saved: u64,
    pub shelves: Vec<Shelf>,
    pub chips: Vec<Chip>,
    /// The chip the feed belongs to (an index of `chips`).
    pub chip: usize,
    pub feed: Vec<Item>,
    pub next: Option<String>,
}

impl Home {
    pub fn is_fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.saved) < HOME_FRESH.as_secs()
    }
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Tells the newest question of a kind from the ones it overtook: take a
/// ticket when asking, and only use an answer whose ticket is still current.
#[derive(Debug, Default)]
pub struct Tickets(u64);

impl Tickets {
    pub fn issue(&mut self) -> u64 {
        self.0 += 1;
        self.0
    }

    pub fn is_current(&self, ticket: u64) -> bool {
        ticket == self.0
    }

    /// Whatever is on its way is no longer wanted.
    pub fn cancel(&mut self) {
        self.0 += 1;
    }
}

/// The last answers by query, so going back to one costs nothing.
#[derive(Debug, Default)]
pub struct SearchMemory {
    kept: VecDeque<(String, Found)>,
}

impl SearchMemory {
    const LIMIT: usize = 24;

    /// Queries that differ only in case or spacing are the same question.
    pub fn key(query: &str) -> String {
        query.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
    }

    pub fn get(&self, query: &str) -> Option<&Found> {
        let key = Self::key(query);
        self.kept.iter().find(|(q, _)| *q == key).map(|(_, found)| found)
    }

    pub fn put(&mut self, query: &str, found: Found) {
        let key = Self::key(query);
        self.kept.retain(|(q, _)| *q != key);
        self.kept.push_front((key, found));
        self.kept.truncate(Self::LIMIT);
    }
}

/// Puts a pick at the front of the recent ones, once.
pub fn remember(recent: &mut Vec<Item>, item: Item) {
    recent.retain(|r| !(r.kind == item.kind && r.iid == item.iid));
    recent.insert(0, item);
    recent.truncate(RECENT_LIMIT);
}

/// Whether a text is a link to play rather than words to search for.
pub fn is_link(text: &str) -> bool {
    let text = text.trim();
    !text.contains(char::is_whitespace)
        && (text.starts_with("http://") || text.starts_with("https://") || text.contains("youtu.be/") || text.contains("youtube.com/"))
}

/// What [`friendly`] says when YouTube no longer takes the account's sign-in.
pub const SIGN_IN_LOST: &str = "Signing in to YouTube did not work. The saved sign-in may have run out.";

/// An error as a person reads it: one short sentence, nothing technical.
pub fn friendly(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("not a bot") || lower.contains("confirm you") || lower.contains("captcha") {
        "YouTube wants to check that this is not a robot. Give it a while, then try again.".to_owned()
    } else if lower.contains("error sending request") || lower.contains("dns") || lower.contains("connect") || lower.contains("timed out") {
        "Could not reach YouTube. Check the connection and try again.".to_owned()
    } else if lower.contains("no youtube account") {
        "No YouTube account is connected.".to_owned()
    } else if lower.contains("signing in") || lower.contains("cookie") {
        SIGN_IN_LOST.to_owned()
    } else {
        "YouTube did not answer as expected. Try again in a moment.".to_owned()
    }
}

/// Where the library's music comes from. Every call blocks: [`Library::ask`]
/// runs them off the UI thread.
pub trait Backend: Send + Sync + 'static {
    fn signed_in(&self) -> bool;
    /// The first page of the account's Home, or of one of its chips.
    fn home(&self, chip: Option<&str>) -> Result<FeedPage, String>;
    fn more(&self, token: &str) -> Result<FeedPage, String>;
    /// The account's playlists, Liked and Watch Later among them.
    fn playlists(&self) -> Result<Vec<Item>, String>;
    /// The tracks for a query. [`Found::lists_wanted`] says whether
    /// [`Self::search_lists`] has more to add.
    fn search(&self, query: &str) -> Result<Found, String>;
    /// The albums and playlists for a query.
    fn search_lists(&self, query: &str) -> Result<Vec<Item>, String>;
    /// The playlist id an album plays as.
    fn album(&self, id: &str) -> Result<String, String>;
}

// ---------------------------------------------------------------------------
// YouTube, through kinora-core
// ---------------------------------------------------------------------------

pub struct CoreBackend {
    core: Arc<Core>,
    account: Account,
    runtime: Option<Runtime>,
}

impl CoreBackend {
    pub fn new(cache_dir: PathBuf, account: impl Into<Account>) -> Result<Self, String> {
        let account = account.into();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("kq-library-io")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { core: Arc::new(Core::new(Paths::new(cache_dir))), account, runtime: Some(runtime) })
    }

    fn wait<T>(&self, work: impl Future<Output = Result<T, kinora_core::Error>>) -> Result<T, String> {
        let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
        runtime.block_on(work).map_err(|e| {
            eprintln!("Library: {e}");
            friendly(&e.to_string())
        })
    }
}

impl CoreBackend {
    /// [`Self::wait`] for work done signed in: when YouTube says it is not,
    /// once more with cookies read from the browser again (it rotates them,
    /// and the ones saved at start stop working).
    fn signed<T, F: Future<Output = Result<T, kinora_core::Error>>>(&self, work: impl Fn() -> F) -> Result<T, String> {
        let runtime = self.runtime.as_ref().expect("the runtime lives until drop");
        match runtime.block_on(work()) {
            Err(e) if signed_out(&e.to_string()) => {
                eprintln!("Library: {e}; reading the account's cookies again");
                runtime.block_on(kinora_core::account::forget_cookies());
                self.wait(work())
            }
            done => done.map_err(|e| {
                eprintln!("Library: {e}");
                friendly(&e.to_string())
            }),
        }
    }
}

/// YouTube took the session for a signed-out one.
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

impl Backend for CoreBackend {
    fn signed_in(&self) -> bool {
        self.core.account_active(&self.account.get())
    }

    fn home(&self, chip: Option<&str>) -> Result<FeedPage, String> {
        let account = self.account.get();
        self.signed(|| self.core.home_with_playlists(&account, chip)).map(|page| FeedPage::from_home(&page))
    }

    fn more(&self, token: &str) -> Result<FeedPage, String> {
        let account = self.account.get();
        self.signed(|| self.core.home_more_with_playlists(&account, token)).map(|page| FeedPage::from_home(&page))
    }

    fn playlists(&self) -> Result<Vec<Item>, String> {
        let account = self.account.get();
        self.signed(|| self.core.account_playlists(&account))
            .map(|cards| cards.iter().map(|card| Item::from_playlist(card, true)).collect())
    }

    fn search(&self, query: &str) -> Result<Found, String> {
        self.wait(self.core.search(query)).map(|page| Found::from_page(&page))
    }

    fn search_lists(&self, query: &str) -> Result<Vec<Item>, String> {
        self.wait(self.core.search_lists(query)).map(|page| Found::lists_of(&page))
    }

    fn album(&self, id: &str) -> Result<String, String> {
        self.wait(self.core.album_playlist(id))
    }
}

// ---------------------------------------------------------------------------
// The library
// ---------------------------------------------------------------------------

pub struct Library {
    backend: Arc<dyn Backend>,
    /// Where Home and the recent picks are kept; `None` keeps nothing.
    dir: Option<PathBuf>,
    images: PathBuf,
    demo: bool,
}

fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KQ_CACHE") {
        return dir.into();
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("kinora-qml")
}

impl Library {
    /// The library for this run: made up when `KQ_DJ_DEMO` is set (then
    /// `KQ_LIB_DEMO` picks its mood, see [`DemoBackend`]) or when
    /// `KQ_LIB_DEMO` alone is (the real engine on local tracks, and not a
    /// word to YouTube: `dev/connect.sh`), YouTube otherwise.
    pub fn from_env() -> Self {
        let cache = cache_dir();
        if std::env::var_os("KQ_DJ_DEMO").is_some() || std::env::var_os("KQ_LIB_DEMO").is_some() {
            let mood = std::env::var("KQ_LIB_DEMO").unwrap_or_default();
            return Self {
                backend: Arc::new(DemoBackend::new(&mood, crate::dj_bridge::demo_catalogue())),
                dir: None,
                images: cache.join("images"),
                demo: true,
            };
        }
        let backend: Arc<dyn Backend> = match CoreBackend::new(cache.clone(), Account::shared()) {
            Ok(backend) => Arc::new(backend),
            Err(e) => {
                eprintln!("Library: {e}");
                Arc::new(DemoBackend::new("error", Vec::new()))
            }
        };
        Self { backend, dir: Some(cache.join("library")), images: cache.join("images"), demo: false }
    }

    pub fn with(backend: Arc<dyn Backend>, dir: Option<PathBuf>) -> Self {
        let images = dir.clone().unwrap_or_else(std::env::temp_dir).join("images");
        Self { backend, dir, images, demo: false }
    }

    pub fn signed_in(&self) -> bool {
        self.backend.signed_in()
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    /// Where downloaded pictures are kept.
    pub fn images_dir(&self) -> &Path {
        &self.images
    }

    /// Runs `work` on its own thread and hands its answer to `done` there.
    pub fn ask<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn Backend) -> T + Send + 'static,
        done: impl FnOnce(T) + Send + 'static,
    ) {
        let backend = self.backend.clone();
        let spawned = std::thread::Builder::new().name("kq-library".into()).spawn(move || done(work(backend.as_ref())));
        if let Err(e) = spawned {
            eprintln!("Library: could not start a thread: {e}");
        }
    }

    fn read<T: for<'de> Deserialize<'de>>(&self, name: &str) -> Option<T> {
        let text = std::fs::read_to_string(self.dir.as_ref()?.join(name)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn write<T: Serialize>(&self, name: &str, value: &T) {
        let Some(dir) = &self.dir else { return };
        let Ok(text) = serde_json::to_string(value) else { return };
        // Written beside and moved in: a reader never sees half a file.
        let (path, partial) = (dir.join(name), dir.join(format!("{name}.part")));
        let kept = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&partial, text))
            .and_then(|()| std::fs::rename(&partial, &path));
        if let Err(e) = kept {
            eprintln!("Library: could not keep {name}: {e}");
        }
    }

    pub fn kept_home(&self) -> Option<Home> {
        self.read("home.json")
    }

    pub fn keep_home(&self, home: &Home) {
        self.write("home.json", home);
    }

    /// Drops the kept Home (another account's is not this one's).
    pub fn forget_home(&self) {
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(dir.join("home.json"));
        }
    }

    pub fn recent(&self) -> Vec<Item> {
        if self.demo {
            return DemoBackend::recent(&crate::dj_bridge::demo_catalogue());
        }
        self.read("recent.json").unwrap_or_default()
    }

    pub fn keep_recent(&self, recent: &[Item]) {
        self.write("recent.json", &recent);
    }
}

// ---------------------------------------------------------------------------
// The demo
// ---------------------------------------------------------------------------

/// Made-up music. Its mood (`KQ_LIB_DEMO`): `anon` has no account, `loading`
/// never answers, `empty` answers with nothing, `error` always fails; anything
/// else is an account with mixes, playlists and an endless feed. In that mood
/// a search for `zzz` finds nothing, one for `fail` fails, and a one-letter
/// query answers late (after the longer ones typed since).
pub struct DemoBackend {
    mood: String,
    songs: Vec<Item>,
}

const DEMO_PAGE: usize = 36;
const DEMO_PAGES: usize = 12;
const DEMO_PLAYLISTS: &[(&str, &str, &str)] = &[
    ("LL", "Liked videos", ""),
    ("WL", "Watch later", ""),
    ("PLdemo-late-drives", "Late night drives", "74"),
    ("PLdemo-sunday", "Sunday kitchen", "38"),
    ("PLdemo-focus", "Focus, no words", "126"),
    ("PLdemo-coast", "Road to the coast", "52"),
    ("PLdemo-heavy", "Gym, heavy", "45"),
    ("PLdemo-rain", "Rain on the window (slow songs for long evenings)", "211"),
    ("PLdemo-2019", "Summer 2019", "63"),
    ("PLdemo-guests", "When guests come over", "29"),
];
const DEMO_MIXES: &[&str] = &["Chill Mix", "Lumen & Vale Mix", "Energy Mix", "Night Swim Radio", "Discover Mix", "Focus Mix", "Replay Mix", "Kasimir Mix"];
const DEMO_CHIPS: &[&str] = &["All", "Music", "Mixes", "Chill-out", "House", "Live", "Jazz", "Recently uploaded", "New to you"];

impl DemoBackend {
    pub fn new(mood: &str, catalogue: Vec<crate::engine::api::TrackView>) -> Self {
        let songs = catalogue
            .into_iter()
            .map(|track| {
                let cover = track.cover.unwrap_or_default();
                Item {
                    kind: "song".to_owned(),
                    iid: track.id,
                    title: track.title,
                    subtitle: track.artist,
                    thumb: cover.clone(),
                    cover,
                    seconds: track.duration.unwrap_or(0.0),
                    badge: String::new(),
                    wide: true,
                }
            })
            .collect();
        Self { mood: mood.to_owned(), songs }
    }

    fn pause(&self, millis: u64) -> Result<(), String> {
        match self.mood.as_str() {
            "loading" => loop {
                std::thread::sleep(Duration::from_secs(3600));
            },
            "error" => {
                std::thread::sleep(Duration::from_millis(millis));
                Err("Could not reach YouTube. Check the connection and try again.".to_owned())
            }
            _ => {
                std::thread::sleep(Duration::from_millis(millis));
                Ok(())
            }
        }
    }

    fn cover(&self, index: usize) -> String {
        if self.songs.is_empty() { String::new() } else { self.songs[index % self.songs.len()].cover.clone() }
    }

    fn list(&self, kind: &str, id: &str, title: &str, by: &str, badge: &str, picture: usize) -> Item {
        let cover = if matches!(id, "LL" | "WL") { String::new() } else { self.cover(picture) };
        Item {
            kind: kind.to_owned(),
            iid: id.to_owned(),
            title: title.to_owned(),
            subtitle: by.to_owned(),
            thumb: cover.clone(),
            cover,
            seconds: 0.0,
            badge: badge.to_owned(),
            wide: true,
        }
    }

    fn mixes(&self) -> Vec<Item> {
        DEMO_MIXES
            .iter()
            .enumerate()
            .map(|(i, title)| self.list("mix", &format!("RDdemo{i}"), title, "Mix · YouTube", "", i * 5 + 2))
            .collect()
    }

    /// Page `number` of a feed: every song once, in an order of its own.
    fn page(&self, chip: usize, number: usize) -> FeedPage {
        let count = self.songs.len();
        let videos = (0..DEMO_PAGE.min(count * 2))
            .filter(|_| count > 0)
            .map(|i| {
                let mut item = self.songs[(i * (5 + (chip + number) % 2 * 2) + chip * 3 + number * 7) % count].clone();
                item.kind = "video".to_owned();
                item
            })
            .collect();
        FeedPage {
            videos,
            lists: Vec::new(),
            chips: Vec::new(),
            next: (number + 1 < DEMO_PAGES && count > 0).then(|| format!("demo:{chip}:{}", number + 1)),
        }
    }

    /// What a demo account played lately.
    pub fn recent(catalogue: &[crate::engine::api::TrackView]) -> Vec<Item> {
        let demo = Self::new("", catalogue.to_vec());
        if demo.songs.len() < 12 {
            return Vec::new();
        }
        let mut recent = vec![
            demo.list("playlist", "PLdemo-late-drives", "Late night drives", "Playlist", "74", 4),
            demo.songs[6].clone(),
            demo.list("mix", "RDdemo0", "Chill Mix", "Mix · YouTube", "", 2),
            demo.songs[9].clone(),
            demo.list("playlist", "PLdemo-focus", "Focus, no words", "Playlist", "126", 8),
            demo.songs[13].clone(),
        ];
        recent.truncate(RECENT_LIMIT);
        recent
    }
}

impl Backend for DemoBackend {
    fn signed_in(&self) -> bool {
        self.mood != "anon"
    }

    fn home(&self, chip: Option<&str>) -> Result<FeedPage, String> {
        self.pause(450)?;
        if self.mood == "empty" {
            return Ok(FeedPage::default());
        }
        let index = chip.and_then(|token| token.strip_prefix("chip:")?.parse().ok()).unwrap_or(0);
        let mut page = self.page(index, 0);
        if chip.is_none() {
            page.lists = self.mixes();
            page.chips = DEMO_CHIPS
                .iter()
                .enumerate()
                .map(|(i, title)| Chip { title: (*title).to_owned(), token: (i > 0).then(|| format!("chip:{i}")) })
                .collect();
        }
        if DEMO_CHIPS.get(index) == Some(&"Mixes") {
            page.videos.clear();
            page.next = None;
            page.lists = self.mixes();
        }
        if DEMO_CHIPS.get(index) == Some(&"Jazz") {
            page.videos.clear();
            page.next = None;
        }
        Ok(page)
    }

    fn more(&self, token: &str) -> Result<FeedPage, String> {
        self.pause(500)?;
        let mut parts = token.split(':').skip(1).map(|n| n.parse::<usize>().unwrap_or(0));
        let (chip, number) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        Ok(self.page(chip, number))
    }

    fn playlists(&self) -> Result<Vec<Item>, String> {
        self.pause(300)?;
        if self.mood == "empty" {
            return Ok(Vec::new());
        }
        Ok(DEMO_PLAYLISTS
            .iter()
            .enumerate()
            .map(|(i, (id, title, count))| self.list("playlist", id, title, "Playlist", count, i * 3 + 1))
            .collect())
    }

    fn search(&self, query: &str) -> Result<Found, String> {
        let query = query.trim().to_lowercase();
        self.pause(if query.chars().count() < 2 { 1200 } else { 380 })?;
        if query.contains("fail") {
            return Err("Could not reach YouTube. Check the connection and try again.".to_owned());
        }
        if self.mood == "empty" || query.contains("zzz") {
            return Ok(Found::default());
        }
        let matches = |item: &&Item| item.title.to_lowercase().contains(&query) || item.subtitle.to_lowercase().contains(&query);
        let mut tracks: Vec<Item> = self.songs.iter().filter(matches).cloned().collect();
        // Words that match nothing still find music, as a real search would.
        let direct = tracks.len();
        let offset = query.bytes().map(usize::from).sum::<usize>();
        for i in 0..self.songs.len() {
            let song = &self.songs[(i + offset) % self.songs.len()];
            if tracks.len() >= 14.max(direct) {
                break;
            }
            if !tracks.iter().any(|t| t.iid == song.iid) {
                tracks.push(song.clone());
            }
        }
        for track in &mut tracks {
            track.wide = false;
        }
        Ok(Found { tracks, lists: Vec::new(), corrected: if query == "ambre" { "amber".to_owned() } else { String::new() }, lists_wanted: true })
    }

    fn search_lists(&self, query: &str) -> Result<Vec<Item>, String> {
        let tracks = self.search(query)?.tracks;
        let offset = query.trim().to_lowercase().bytes().map(usize::from).sum::<usize>();
        let mut lists = Vec::new();
        for (i, song) in tracks.iter().take(3).enumerate() {
            let mut album = self.list("album", &format!("MPREb_demo{i}"), &song.title, &format!("Album · {} · {}", song.subtitle, 2019 + i), "", 0);
            album.cover = song.cover.clone();
            album.thumb = song.cover.clone();
            album.wide = false;
            lists.push(album);
        }
        for (i, (id, title, count)) in DEMO_PLAYLISTS.iter().skip(2).take(4).enumerate() {
            let mut list = self.list("playlist", id, title, "Playlist · Kinora Demo", count, i * 3 + offset);
            list.wide = false;
            lists.push(list);
        }
        Ok(lists)
    }

    fn album(&self, id: &str) -> Result<String, String> {
        self.pause(250)?;
        Ok(format!("OLAK5uy_{}", id.trim_start_matches("MPREb_")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    use kinora_core::dj::{Album, Artist};

    fn song(index: usize) -> Item {
        Item { kind: "song".to_owned(), iid: format!("demo{index:07}"), title: format!("Song {index}"), ..Item::default() }
    }

    fn demo(mood: &str) -> DemoBackend {
        let catalogue = (0..18)
            .map(|i| crate::engine::api::TrackView {
                id: format!("demo{i:07}"),
                title: format!("Song {i}"),
                artist: format!("Artist {}", i % 5),
                cover: Some(format!("file:///covers/{i}.bmp")),
                duration: Some(200.0),
            })
            .collect();
        DemoBackend::new(mood, catalogue)
    }

    #[test]
    fn only_the_newest_ticket_is_current() {
        let mut tickets = Tickets::default();
        let first = tickets.issue();
        assert!(tickets.is_current(first));
        let second = tickets.issue();
        assert!(!tickets.is_current(first));
        assert!(tickets.is_current(second));
        tickets.cancel();
        assert!(!tickets.is_current(second));
    }

    /// A slow answer to an old query arrives after the fast answer to the
    /// new one, and must not replace it.
    #[test]
    fn a_late_answer_does_not_replace_a_newer_one() {
        struct Slow;
        impl Backend for Slow {
            fn signed_in(&self) -> bool {
                false
            }
            fn home(&self, _: Option<&str>) -> Result<FeedPage, String> {
                Err(String::new())
            }
            fn more(&self, _: &str) -> Result<FeedPage, String> {
                Err(String::new())
            }
            fn playlists(&self) -> Result<Vec<Item>, String> {
                Err(String::new())
            }
            fn search(&self, query: &str) -> Result<Found, String> {
                std::thread::sleep(Duration::from_millis(if query == "a" { 250 } else { 20 }));
                Ok(Found { corrected: query.to_owned(), ..Found::default() })
            }
            fn search_lists(&self, _: &str) -> Result<Vec<Item>, String> {
                Err(String::new())
            }
            fn album(&self, _: &str) -> Result<String, String> {
                Err(String::new())
            }
        }

        let library = Library::with(Arc::new(Slow), None);
        let mut tickets = Tickets::default();
        let (send, answers) = channel();
        for query in ["a", "amber"] {
            let (ticket, send) = (tickets.issue(), send.clone());
            library.ask(move |backend| backend.search(query), move |found| send.send((ticket, found)).unwrap());
        }
        let mut shown = None;
        for _ in 0..2 {
            let (ticket, found) = answers.recv_timeout(Duration::from_secs(5)).unwrap();
            if tickets.is_current(ticket) {
                shown = Some(found.unwrap().corrected);
            }
        }
        assert_eq!(shown.as_deref(), Some("amber"));
    }

    #[test]
    fn recent_picks_are_newest_first_and_listed_once() {
        let mut recent = Vec::new();
        for index in [1, 2, 3, 2] {
            remember(&mut recent, song(index));
        }
        let ids: Vec<&str> = recent.iter().map(|r| r.iid.as_str()).collect();
        assert_eq!(ids, ["demo0000002", "demo0000003", "demo0000001"]);
        for index in 10..30 {
            remember(&mut recent, song(index));
        }
        assert_eq!(recent.len(), RECENT_LIMIT);
        assert_eq!(recent[0].iid, "demo0000029");
        // The same id as another kind is another thing.
        remember(&mut recent, Item { kind: "playlist".to_owned(), ..song(29) });
        assert_eq!(recent.iter().filter(|r| r.iid == "demo0000029").count(), 2);
    }

    #[test]
    fn searches_are_remembered_by_their_words() {
        let mut memory = SearchMemory::default();
        memory.put("Daft  Punk ", Found { corrected: "one".to_owned(), ..Found::default() });
        assert_eq!(memory.get("daft punk").map(|f| f.corrected.as_str()), Some("one"));
        assert!(memory.get("daft").is_none());
        memory.put("daft punk", Found { corrected: "two".to_owned(), ..Found::default() });
        assert_eq!(memory.get("DAFT PUNK").map(|f| f.corrected.as_str()), Some("two"));
        for i in 0..40 {
            memory.put(&format!("query {i}"), Found::default());
        }
        assert_eq!(memory.kept.len(), SearchMemory::LIMIT);
        assert!(memory.get("daft punk").is_none());
    }

    #[test]
    fn home_and_recent_picks_survive_a_restart() {
        let dir = std::env::temp_dir().join(format!("kq-library-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let library = Library::with(Arc::new(demo("")), Some(dir.clone()));
        assert!(library.kept_home().is_none());
        assert!(library.recent().is_empty());

        let home = Home {
            saved: 1000,
            shelves: shelves(true, &[song(1)], &[song(2)]),
            chips: vec![Chip { title: "All".to_owned(), token: None }, Chip { title: "Music".to_owned(), token: Some("t".to_owned()) }],
            chip: 1,
            feed: vec![song(3), song(4)],
            next: Some("more".to_owned()),
        };
        library.keep_home(&home);
        library.keep_recent(&[song(5)]);

        let again = Library::with(Arc::new(demo("")), Some(dir.clone()));
        assert_eq!(again.kept_home(), Some(home.clone()));
        assert_eq!(again.recent(), [song(5)]);
        assert!(home.is_fresh(1000 + 60) && !home.is_fresh(1000 + HOME_FRESH.as_secs()));
        // A damaged file is no Home, not a crash.
        std::fs::write(dir.join("home.json"), "{ not json").unwrap();
        assert!(again.kept_home().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shelves_start_with_the_own_mix_and_hide_when_empty() {
        let signed = shelves(true, &[song(1)], &[]);
        assert_eq!(signed.len(), 1);
        assert_eq!(signed[0].items[0].kind, "mymix");
        assert_eq!(signed[0].items[0].title, "My Mix");
        assert_eq!(signed[0].items.len(), 2);
        let both = shelves(false, &[], &[song(2)]);
        assert_eq!(both[0].items[0].title, "Popular Mix");
        assert_eq!(both[1].key, "playlists");
    }

    #[test]
    fn links_are_told_from_words() {
        assert!(is_link("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(is_link(" youtu.be/dQw4w9WgXcQ "));
        assert!(is_link("music.youtube.com/playlist?list=PLabc"));
        assert!(!is_link("quarterback"));
        assert!(!is_link("daft punk youtube.com/ live"));
        assert!(!is_link(""));
    }

    #[test]
    fn errors_are_said_plainly() {
        assert!(friendly("error sending request for url (https://…)").starts_with("Could not reach YouTube"));
        assert!(friendly("Sign in to confirm you’re not a bot").contains("robot"));
        assert!(friendly("Signing in to YouTube failed: x").contains("sign-in"));
        assert!(!friendly("missing field `contents` at line 1").contains("field"));
    }

    #[test]
    fn tracks_and_lists_become_items() {
        let track = Track {
            id: "abcdefghijk".to_owned(),
            title: "Get Lucky".to_owned(),
            artists: vec![Artist { name: "Daft Punk".to_owned(), channel_id: None }],
            album: Some(Album { name: "Random Access Memories".to_owned(), id: None }),
            duration: Some(Duration::from_secs(249)),
            thumbnail: "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj".parse().ok(),
            year: None,
            kind: TrackKind::Song,
        };
        let item = Item::from_track(&track);
        assert_eq!((item.kind.as_str(), item.seconds, item.wide), ("song", 249.0, false));
        assert_eq!(item.subtitle, "Daft Punk · Random Access Memories");
        assert_eq!(item.thumb, "https://lh3.googleusercontent.com/abc=w120-h120-l90-rj");
        assert!(item.cover.contains("w544") && item.is_track());

        let card = PlaylistCard {
            id: "PLabc".to_owned(),
            title: "Road trip".to_owned(),
            kind: PlaylistKind::Playlist,
            thumbnail: None,
            owner: Some("Someone".to_owned()),
            owner_id: None,
            video_count: Some(24),
            first_video_id: None,
        };
        let item = Item::from_playlist(&card, true);
        assert_eq!((item.kind.as_str(), item.subtitle.as_str(), item.badge.as_str()), ("playlist", "Playlist · Someone", "24"));
        assert!(!item.is_track());
        let mix = Item::from_playlist(&PlaylistCard { kind: PlaylistKind::Mix, owner: None, video_count: None, ..card }, true);
        assert_eq!((mix.kind.as_str(), mix.subtitle.as_str(), mix.badge.as_str()), ("mix", "Mix", ""));
    }

    #[test]
    fn the_demo_has_every_mood() {
        let full = demo("");
        assert!(full.signed_in());
        let first = full.home(None).unwrap();
        assert_eq!(first.videos.len(), DEMO_PAGE);
        assert!(first.chips.len() > 3 && !first.lists.is_empty());
        let more = full.more(first.next.as_deref().unwrap()).unwrap();
        assert_eq!(more.videos.len(), DEMO_PAGE);
        assert_ne!(more.videos[0].iid, first.videos[0].iid);
        assert!(full.playlists().unwrap().len() > 4);
        let found = full.search("song 1").unwrap();
        assert!(found.tracks[0].title.contains("Song 1") && found.lists.is_empty() && found.lists_wanted);
        let lists = full.search_lists("song 1").unwrap();
        assert!(lists.iter().any(|l| l.kind == "album") && lists.iter().any(|l| l.kind == "playlist"));
        assert!(full.search("zzz").unwrap().is_empty());
        assert!(full.search("fail").is_err());
        assert!(full.album("MPREb_demo1").unwrap().starts_with("OLAK5uy_"));
        // The feed ends.
        let last = full.more(&format!("demo:0:{}", DEMO_PAGES - 1)).unwrap();
        assert!(last.next.is_none());

        assert!(!demo("anon").signed_in());
        assert!(demo("empty").home(None).unwrap().videos.is_empty());
        assert!(demo("empty").search("song").unwrap().is_empty());
        assert!(demo("error").home(None).is_err() && demo("error").search("song").is_err());
    }
}
