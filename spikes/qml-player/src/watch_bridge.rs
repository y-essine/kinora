//! What QML sees of Watch mode (`WatchController`): Home's shelves, search,
//! a channel's or a playlist's page, what the player needs for a video, and
//! what was watched, as states and JSON lists.
//!
//! As in the library's controller, every question runs on a thread of
//! [`Watch`] and comes back to the Qt thread with the ticket it was asked
//! under; an answer that was overtaken is dropped. The controller is made
//! with Watch mode's screen, the first time the mode is opened: a session
//! that only plays music never builds it.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::Arc;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use serde_json::{Value, json};

use crate::engine::api::Command;
use crate::library::{self, Tickets};
use crate::media_session::video;
use crate::watch::{self, Backend, ChannelPage, Clip, Details, Found, Home, ListPage, Page, Play, Store, Watch};

/// The feed stops growing here.
const FEED_LIMIT: usize = 600;
/// How much of the feed is kept on disk for the next start.
const KEPT_FEED: usize = 48;
const MIN_QUERY: usize = 2;
/// How many videos the Continue watching row and the History page show.
const CONTINUE_LIMIT: usize = 12;
const HISTORY_LIMIT: usize = 120;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        /// Watch mode, for QML. `homeState`: `loading`, `ready`, `empty`,
        /// `anon` (no account: nothing is recommended), `error`. `feedMore`:
        /// nothing, `loading`, `end`, `error`. `subsState`: `idle`,
        /// `loading`, `ready`, `error`. `searchState`: `idle`, `loading`,
        /// `ready`, `empty`, `error`. `pageState` and `playState`: `idle`,
        /// `loading`, `ready`, `error`.
        #[qobject]
        #[qml_element]
        #[qproperty(bool, signed_in)]
        #[qproperty(bool, demo)]
        #[qproperty(QString, home_state)]
        #[qproperty(QString, home_error)]
        #[qproperty(bool, refreshing)]
        #[qproperty(QString, feed_json)]
        #[qproperty(QString, feed_more)]
        #[qproperty(QString, subs_state)]
        #[qproperty(QString, subs_json)]
        #[qproperty(QString, later_json)]
        /// `{ "continue": [...], "history": [...] }`: clips with `position`, `duration` and `at`.
        #[qproperty(QString, seen_json)]
        /// How much of each watched video was seen: `{ id: 0..1 }`.
        #[qproperty(QString, progress_json)]
        #[qproperty(QString, search_state)]
        #[qproperty(QString, search_error)]
        #[qproperty(QString, search_json)]
        #[qproperty(QString, search_query)]
        /// A channel (`kind: "channel"`) or a playlist (`kind: "list"`) that was opened.
        #[qproperty(QString, page_state)]
        #[qproperty(QString, page_error)]
        #[qproperty(QString, page_json)]
        #[qproperty(QString, play_state)]
        #[qproperty(QString, play_error)]
        /// What the player loads (see `watch::Play`), with `chapters` read from the description.
        #[qproperty(QString, play_json)]
        /// The video's page (see `watch::Details`); `{}` until it is there.
        #[qproperty(QString, details_json)]
        type WatchController = super::WatchControllerRust;

        /// More of the feed arrived: a JSON list to add at its end.
        #[qsignal]
        fn feed_appended(self: Pin<&mut WatchController>, json: QString);
        /// Something to tell in a line.
        #[qsignal]
        fn notice(self: Pin<&mut WatchController>, text: QString);
        /// The system's media controls ask the video for something: `play`,
        /// `pause`, `toggle`, `next`, `previous`, `seek` (to `value`
        /// seconds), `volume` (`value` in 0..1).
        #[qsignal]
        fn media(self: Pin<&mut WatchController>, what: QString, value: f64);
        /// The parts of video `id` that are not the video (SponsorBlock): a
        /// JSON list of `{ start, end, category }`, empty when none are known.
        #[qsignal]
        fn segments(self: Pin<&mut WatchController>, id: QString, json: QString);
        /// The answer to [`look`]: what a player loads (as `playJson`), or why not.
        #[qsignal]
        fn looked(self: Pin<&mut WatchController>, slot: QString, id: QString, json: QString, error: QString);

        /// Watch mode is on screen for the first time: shows the kept Home
        /// and asks for a new one when that is old.
        #[qinvokable]
        fn open(self: Pin<&mut WatchController>);
        #[qinvokable]
        fn refresh(self: Pin<&mut WatchController>);
        #[qinvokable]
        fn load_more(self: Pin<&mut WatchController>);
        /// Searches for `text`; fewer than two characters clears the search.
        #[qinvokable]
        fn search(self: Pin<&mut WatchController>, text: &QString);
        /// What a pasted text links to: `video:ID`, `list:ID`, or nothing for words.
        #[qinvokable]
        fn link_of(self: &WatchController, text: &QString) -> QString;
        #[qinvokable]
        fn open_channel(self: Pin<&mut WatchController>, id: &QString);
        #[qinvokable]
        fn open_playlist(self: Pin<&mut WatchController>, id: &QString);
        #[qinvokable]
        fn close_page(self: Pin<&mut WatchController>);
        /// Finds the streams of a video (`clip` as JSON, an `id` at least)
        /// and its page. `wanted`: the height to play at most, 0 for Auto;
        /// `chosen`: picked for this video just now (goes above the metered
        /// cap); `fresh`: the links handed out before did not play.
        #[qinvokable]
        fn play(self: Pin<&mut WatchController>, clip: &QString, wanted: i32, chosen: bool, fresh: bool);
        /// The player was closed: nothing is on its way any more.
        /// The pointer rests on a video's card (or what plays is about to
        /// end before it): its streams are looked up ahead.
        #[qinvokable]
        fn warm(self: &WatchController, id: &QString);
        /// The first picture of the video shows, `millis` after it was asked for.
        #[qinvokable]
        fn first_frame(self: &WatchController, millis: i32, lookup: i32, warm: bool);
        #[qinvokable]
        fn stop(self: Pin<&mut WatchController>);
        /// Where a video was left, in seconds; 0 to start from the beginning.
        #[qinvokable]
        fn resume_at(self: &WatchController, id: &QString) -> f64;
        /// The video that plays is here now. `publish`: the shelves and the
        /// cards' bars are told (on pause, at the end, on leaving), not only the disk.
        #[qinvokable]
        fn note(self: Pin<&mut WatchController>, position: f64, duration: f64, publish: bool);
        #[qinvokable]
        fn forget(self: Pin<&mut WatchController>, id: &QString);
        #[qinvokable]
        fn clear_history(self: Pin<&mut WatchController>);
        /// The video as the system's media controls show it now.
        #[qinvokable]
        fn session(self: &WatchController, position: f64, duration: f64, playing: bool, volume: f64, rate: f64, can_go_previous: bool);
        /// The video no longer has the media controls (the music does, or nothing).
        #[qinvokable]
        fn session_end(self: &WatchController);
        /// Whether the screen is kept from dimming (a video plays).
        #[qinvokable]
        fn keep_awake(self: &WatchController, on: bool);
        /// Asks for a video's skippable parts; the answer is `segments`.
        /// Once a day per video, off this thread; never an error.
        #[qinvokable]
        fn segments_for(self: Pin<&mut WatchController>, id: &QString);
        /// The streams of a video for a second player (the other side of a
        /// split): like `play`, but beside the video that plays, which stays
        /// what it is. `slot` comes back with the answer (`looked`).
        #[qinvokable]
        fn look(self: Pin<&mut WatchController>, slot: &QString, clip: &QString, wanted: i32, chosen: bool, fresh: bool);
        /// `note` for a video that is not the one in the main player.
        #[qinvokable]
        fn note_clip(self: Pin<&mut WatchController>, clip: &QString, position: f64, duration: f64, publish: bool);
        /// Tells the account's other devices where the video is (Kinora
        /// Connect), so one of them can go on with it. `stop` takes it back.
        #[qinvokable]
        fn share(self: &WatchController, position: f64, duration: f64, paused: bool);
    }

    impl cxx_qt::Threading for WatchController {}
    impl cxx_qt::Initialize for WatchController {}
}

#[derive(Default)]
pub struct WatchControllerRust {
    signed_in: bool,
    demo: bool,
    home_state: QString,
    home_error: QString,
    refreshing: bool,
    feed_json: QString,
    feed_more: QString,
    subs_state: QString,
    subs_json: QString,
    later_json: QString,
    seen_json: QString,
    progress_json: QString,
    search_state: QString,
    search_error: QString,
    search_json: QString,
    search_query: QString,
    page_state: QString,
    page_error: QString,
    page_json: QString,
    play_state: QString,
    play_error: QString,
    play_json: QString,
    details_json: QString,

    watch: Option<Arc<Watch>>,
    store: Store,
    opened: bool,
    saved: u64,
    feed: Vec<Clip>,
    next: Option<String>,
    subscriptions: Vec<Clip>,
    later: Vec<Clip>,
    /// Answers of a refresh still on their way.
    parts: u8,
    /// The video in the player.
    current: Option<Clip>,
    home_tickets: Tickets,
    more_tickets: Tickets,
    search_tickets: Tickets,
    page_tickets: Tickets,
    play_tickets: Tickets,
    details_tickets: Tickets,
}

fn qs(text: &str) -> QString {
    QString::from(text)
}

/// A clip as QML hands one over (an `id` at least).
fn clip_of(json: &QString) -> Option<Clip> {
    let clip = serde_json::from_str::<Value>(&json.to_string()).ok()?;
    let text = |key: &str| clip[key].as_str().unwrap_or("").to_owned();
    let clip = Clip {
        id: text("id"),
        title: text("title"),
        channel: text("channel"),
        channel_id: text("channel_id"),
        thumb: text("thumb"),
        seconds: clip["seconds"].as_f64().unwrap_or(0.0),
        views: clip["views"].as_u64(),
        age: text("age"),
        live: clip["live"].as_bool().unwrap_or(false),
    };
    (!clip.id.is_empty()).then_some(clip)
}

fn json_of<T: serde::Serialize>(value: &T) -> QString {
    qs(&serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned()))
}

impl cxx_qt::Initialize for qobject::WatchController {
    fn initialize(mut self: Pin<&mut Self>) {
        let watch = Arc::new(Watch::from_env());
        self.as_mut().set_signed_in(watch.signed_in());
        self.as_mut().set_demo(watch.is_demo());
        self.as_mut().set_home_state(qs("loading"));
        for empty in [Self::set_feed_json, Self::set_subs_json, Self::set_later_json] {
            empty(self.as_mut(), qs("[]"));
        }
        for empty in [Self::set_progress_json, Self::set_search_json, Self::set_page_json, Self::set_play_json, Self::set_details_json] {
            empty(self.as_mut(), qs("{}"));
        }
        for idle in [Self::set_subs_state, Self::set_search_state, Self::set_page_state, Self::set_play_state] {
            idle(self.as_mut(), qs("idle"));
        }
        self.as_mut().set_seen_json(qs("{\"continue\":[],\"history\":[]}"));
        self.as_mut().rust_mut().store = watch.store();
        self.as_mut().rust_mut().watch = Some(watch);

        // The media keys reach the video through here while it has the controls.
        let thread = std::sync::Mutex::new(self.qt_thread());
        video::steer_with(move |command| {
            let (what, value) = match command {
                Command::Play => ("play", 0.0),
                Command::Pause => ("pause", 0.0),
                Command::TogglePlay => ("toggle", 0.0),
                Command::Next => ("next", 0.0),
                Command::Previous => ("previous", 0.0),
                Command::Seek(seconds) => ("seek", seconds),
                Command::SetMaster(volume) => ("volume", volume),
                _ => return,
            };
            if let Ok(thread) = thread.lock() {
                let _ = thread.queue(move |controller| controller.media(qs(what), value));
            }
        });
    }
}

type Controller<'a> = Pin<&'a mut qobject::WatchController>;

impl qobject::WatchController {
    fn watch(&self) -> Arc<Watch> {
        self.watch.clone().expect("set when the controller was made")
    }

    /// Asks the backend off this thread; `apply` gets the answer back on it.
    fn ask<T: Send + 'static>(
        self: Pin<&mut Self>,
        work: impl FnOnce(&dyn Backend) -> T + Send + 'static,
        apply: impl FnOnce(Controller, T) + Send + 'static,
    ) {
        let thread = self.qt_thread();
        self.watch().ask(work, move |answer| {
            let _ = thread.queue(move |controller| apply(controller, answer));
        });
    }

    /// The rows of what was watched, and every card's red bar.
    fn show_seen(mut self: Pin<&mut Self>) {
        let all = self.store.all();
        let going: Vec<_> = all.iter().filter(|s| s.open()).take(CONTINUE_LIMIT).collect();
        let history: Vec<_> = all.iter().take(HISTORY_LIMIT).collect();
        let progress: BTreeMap<&str, f64> = all.iter().filter(|s| s.fraction() > 0.0).map(|s| (s.clip.id.as_str(), (s.fraction() * 1000.0).round() / 1000.0)).collect();
        let (seen, progress) = (json_of(&json!({ "continue": going, "history": history })), json_of(&progress));
        self.as_mut().set_seen_json(seen);
        self.as_mut().set_progress_json(progress);
    }

    fn show_feed(mut self: Pin<&mut Self>, page: Page) {
        self.as_mut().rust_mut().more_tickets.cancel();
        self.as_mut().set_home_state(qs(if page.clips.is_empty() { "empty" } else { "ready" }));
        self.as_mut().set_feed_more(qs(if page.next.is_some() { "" } else { "end" }));
        self.as_mut().set_feed_json(json_of(&page.clips));
        let mut rust = self.as_mut().rust_mut();
        rust.feed = page.clips;
        rust.next = page.next;
    }

    /// Keeps Home as it is now for the next start, off this thread.
    fn keep(self: Pin<&mut Self>) {
        if self.saved == 0 || !self.signed_in {
            return;
        }
        let home = Home {
            saved: self.saved,
            feed: Page { clips: self.feed.iter().take(KEPT_FEED).cloned().collect(), next: if self.feed.len() <= KEPT_FEED { self.next.clone() } else { None } },
            subscriptions: self.subscriptions.clone(),
            later: self.later.clone(),
        };
        let watch = self.watch();
        let _ = std::thread::Builder::new().name("kq-watch-keep".into()).spawn(move || watch.keep_home(&home));
    }

    pub fn open(mut self: Pin<&mut Self>) {
        if self.opened {
            return;
        }
        self.as_mut().rust_mut().opened = true;
        self.as_mut().show_seen();
        if !self.signed_in {
            self.as_mut().set_feed_more(qs("end"));
            self.as_mut().set_home_state(qs("anon"));
            return;
        }
        let Some(home) = self.watch().kept_home() else {
            self.refresh();
            return;
        };
        let fresh = home.is_fresh(library::now());
        self.as_mut().set_subs_json(json_of(&home.subscriptions));
        self.as_mut().set_subs_state(qs("ready"));
        self.as_mut().set_later_json(json_of(&home.later));
        {
            let mut rust = self.as_mut().rust_mut();
            rust.saved = home.saved;
            rust.subscriptions = home.subscriptions;
            rust.later = home.later;
        }
        self.as_mut().show_feed(home.feed);
        if !fresh {
            self.refresh();
        }
    }

    pub fn refresh(mut self: Pin<&mut Self>) {
        if !self.signed_in || self.watch.is_none() {
            return;
        }
        let ticket = self.as_mut().rust_mut().home_tickets.issue();
        self.as_mut().rust_mut().parts = 3;
        self.as_mut().set_refreshing(true);
        if self.saved == 0 {
            self.as_mut().set_home_state(qs("loading"));
            self.as_mut().set_subs_state(qs("loading"));
        }
        self.as_mut().ask(|backend| backend.home(None), move |controller, page| controller.take_home(ticket, page));
        self.as_mut().ask(|backend| backend.subscriptions(), move |controller, clips| controller.take_subscriptions(ticket, clips));
        self.ask(|backend| backend.playlist("WL"), move |controller, list| controller.take_later(ticket, list));
    }

    fn part_done(mut self: Pin<&mut Self>) {
        let left = self.parts.saturating_sub(1);
        self.as_mut().rust_mut().parts = left;
        if left == 0 {
            self.as_mut().set_refreshing(false);
            self.keep();
        }
    }

    fn take_home(mut self: Pin<&mut Self>, ticket: u64, page: Result<Page, String>) {
        if !self.home_tickets.is_current(ticket) {
            return;
        }
        match page {
            Ok(page) => {
                self.as_mut().rust_mut().saved = library::now();
                self.as_mut().show_feed(page);
            }
            Err(e) if self.feed.is_empty() => {
                self.as_mut().set_home_error(qs(&e));
                self.as_mut().set_home_state(qs("error"));
            }
            // What is on screen stays; say why it is not newer.
            Err(e) => self.as_mut().notice(qs(&e)),
        }
        self.part_done();
    }

    fn take_subscriptions(mut self: Pin<&mut Self>, ticket: u64, clips: Result<Vec<Clip>, String>) {
        if !self.home_tickets.is_current(ticket) {
            return;
        }
        match clips {
            Ok(clips) => {
                self.as_mut().set_subs_json(json_of(&clips));
                self.as_mut().set_subs_state(qs("ready"));
                self.as_mut().rust_mut().subscriptions = clips;
            }
            Err(_) if self.subscriptions.is_empty() => self.as_mut().set_subs_state(qs("error")),
            Err(_) => {}
        }
        self.part_done();
    }

    fn take_later(mut self: Pin<&mut Self>, ticket: u64, list: Result<ListPage, String>) {
        if !self.home_tickets.is_current(ticket) {
            return;
        }
        if let Ok(list) = list {
            self.as_mut().set_later_json(json_of(&list.clips));
            self.as_mut().rust_mut().later = list.clips;
        }
        self.part_done();
    }

    pub fn load_more(mut self: Pin<&mut Self>) {
        let state = self.feed_more.to_string();
        if !(state.is_empty() || state == "error") || self.home_state.to_string() != "ready" {
            return;
        }
        let Some(token) = self.next.clone() else { return };
        let ticket = self.as_mut().rust_mut().more_tickets.issue();
        self.as_mut().set_feed_more(qs("loading"));
        self.ask(move |backend| backend.home(Some(&token)), move |controller, page| controller.take_more(ticket, page));
    }

    fn take_more(mut self: Pin<&mut Self>, ticket: u64, page: Result<Page, String>) {
        if !self.more_tickets.is_current(ticket) {
            return;
        }
        let Ok(mut page) = page else {
            self.as_mut().set_feed_more(qs("error"));
            return;
        };
        // (A page may repeat what is listed already.)
        page.clips.retain(|clip| self.feed.iter().all(|had| had.id != clip.id));
        let room = FEED_LIMIT.saturating_sub(self.feed.len());
        page.clips.truncate(room);
        let more = !page.clips.is_empty() && page.clips.len() < room && page.next.is_some();
        if !page.clips.is_empty() {
            self.as_mut().feed_appended(json_of(&page.clips));
        }
        self.as_mut().set_feed_more(qs(if more { "" } else { "end" }));
        let mut rust = self.as_mut().rust_mut();
        rust.feed.append(&mut page.clips);
        rust.next = page.next.filter(|_| more);
    }

    pub fn search(mut self: Pin<&mut Self>, text: &QString) {
        let query = text.to_string().trim().to_owned();
        if query.chars().count() < MIN_QUERY {
            self.as_mut().rust_mut().search_tickets.cancel();
            self.as_mut().set_search_state(qs("idle"));
            self.as_mut().set_search_json(qs("{}"));
            self.as_mut().set_search_query(qs(""));
            return;
        }
        if query == self.search_query.to_string() && matches!(self.search_state.to_string().as_str(), "ready" | "loading") {
            return;
        }
        let ticket = self.as_mut().rust_mut().search_tickets.issue();
        self.as_mut().set_search_query(qs(&query));
        self.as_mut().set_search_state(qs("loading"));
        self.ask(move |backend| backend.search(&query), move |controller, found| controller.take_found(ticket, found));
    }

    fn take_found(mut self: Pin<&mut Self>, ticket: u64, found: Result<Found, String>) {
        if !self.search_tickets.is_current(ticket) {
            return;
        }
        match found {
            Ok(found) => {
                let empty = found.clips.is_empty() && found.channels.is_empty() && found.lists.is_empty();
                self.as_mut().set_search_json(json_of(&found));
                self.as_mut().set_search_state(qs(if empty { "empty" } else { "ready" }));
            }
            Err(e) => {
                self.as_mut().set_search_error(qs(&e));
                self.as_mut().set_search_state(qs("error"));
            }
        }
    }

    pub fn link_of(&self, text: &QString) -> QString {
        let text = text.to_string();
        match (watch::video_id_in(&text), watch::playlist_id_in(&text)) {
            (Some(id), _) => qs(&format!("video:{id}")),
            (None, Some(id)) => qs(&format!("list:{id}")),
            (None, None) => qs(""),
        }
    }

    fn open_page<T: serde::Serialize + Send + 'static>(
        mut self: Pin<&mut Self>,
        kind: &'static str,
        work: impl FnOnce(&dyn Backend) -> Result<T, String> + Send + 'static,
    ) {
        let ticket = self.as_mut().rust_mut().page_tickets.issue();
        self.as_mut().set_page_json(json_of(&json!({ "kind": kind })));
        self.as_mut().set_page_state(qs("loading"));
        self.ask(work, move |mut controller, page| {
            if !controller.page_tickets.is_current(ticket) {
                return;
            }
            match page.map(|page| serde_json::to_value(&page).unwrap_or(Value::Null)) {
                Ok(mut page) => {
                    page["kind"] = json!(kind);
                    controller.as_mut().set_page_json(json_of(&page));
                    controller.as_mut().set_page_state(qs("ready"));
                }
                Err(e) => {
                    controller.as_mut().set_page_error(qs(&e));
                    controller.as_mut().set_page_state(qs("error"));
                }
            }
        });
    }

    pub fn open_channel(self: Pin<&mut Self>, id: &QString) {
        let id = id.to_string();
        self.open_page::<ChannelPage>("channel", move |backend| backend.channel(&id));
    }

    pub fn open_playlist(self: Pin<&mut Self>, id: &QString) {
        let id = id.to_string();
        self.open_page::<ListPage>("list", move |backend| backend.playlist(&id));
    }

    pub fn close_page(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().page_tickets.cancel();
        self.as_mut().set_page_state(qs("idle"));
        self.as_mut().set_page_json(qs("{}"));
    }

    pub fn play(mut self: Pin<&mut Self>, clip: &QString, wanted: i32, chosen: bool, fresh: bool) {
        let Some(clip) = clip_of(clip) else { return };
        let id = clip.id.clone();
        let same = self.current.as_ref().is_some_and(|c| c.id == id);
        let ticket = self.as_mut().rust_mut().play_tickets.issue();
        self.as_mut().set_play_state(qs("loading"));
        if !same {
            // Another video: its page is asked for beside its streams.
            self.as_mut().rust_mut().current = Some(clip);
            self.as_mut().set_play_json(qs("{}"));
            self.as_mut().set_details_json(qs("{}"));
            let details = self.as_mut().rust_mut().details_tickets.issue();
            let asked = id.clone();
            self.as_mut().ask(move |backend| backend.details(&asked), move |controller, page| controller.take_details(details, page));
        }
        let wanted = wanted.max(0) as u32;
        self.ask(move |backend| backend.play(&id, wanted, chosen, fresh), move |controller, play| controller.take_play(ticket, play));
    }

    fn take_play(mut self: Pin<&mut Self>, ticket: u64, play: Result<Play, String>) {
        if !self.play_tickets.is_current(ticket) {
            return;
        }
        match play {
            Ok(play) => {
                // What the card did not know (a pasted link has only an id).
                if let Some(current) = self.as_mut().rust_mut().current.as_mut() {
                    if current.title.is_empty() {
                        current.title = play.title.clone();
                    }
                    if current.channel.is_empty() {
                        current.channel = play.channel.clone();
                        current.channel_id = play.channel_id.clone();
                    }
                    if current.seconds <= 0.0 {
                        current.seconds = play.seconds;
                    }
                }
                let mut value = serde_json::to_value(&play).unwrap_or(Value::Null);
                value["chapters"] = json!(watch::chapters_in(&play.description));
                self.as_mut().set_play_json(json_of(&value));
                self.as_mut().set_play_state(qs("ready"));
            }
            Err(e) => {
                self.as_mut().set_play_error(qs(&e));
                self.as_mut().set_play_state(qs("error"));
            }
        }
    }

    fn take_details(mut self: Pin<&mut Self>, ticket: u64, page: Result<Details, String>) {
        if !self.details_tickets.is_current(ticket) {
            return;
        }
        // (Without its page a video still plays: the player has the title
        // and the description from the stream lookup.)
        let Ok(mut page) = page else { return };
        if page.chapters.is_empty() {
            page.chapters = watch::chapters_in(&page.description);
        }
        if let Some(current) = self.as_mut().rust_mut().current.as_mut() {
            if current.thumb.is_empty() {
                current.thumb = page.clip.thumb.clone();
            }
            if current.title.is_empty() {
                current.title = page.clip.title.clone();
            }
            if current.views.is_none() {
                current.views = page.clip.views;
            }
            if current.age.is_empty() {
                current.age = page.clip.age.clone();
            }
        }
        self.set_details_json(json_of(&page));
    }

    pub fn warm(&self, id: &QString) {
        let id = id.to_string();
        if !id.is_empty() {
            self.watch().ask(move |backend| backend.warm(&id), |()| {});
        }
    }

    pub fn first_frame(&self, millis: i32, lookup: i32, warm: bool) {
        let said = format!("first frame in {millis} ms (lookup {lookup} ms, warm {})", if warm { "yes" } else { "no" });
        eprintln!("Watch: {said}");
        crate::devlog::line("watch", &said);
    }

    pub fn stop(mut self: Pin<&mut Self>) {
        {
            let mut rust = self.as_mut().rust_mut();
            rust.play_tickets.cancel();
            rust.details_tickets.cancel();
            rust.current = None;
        }
        self.as_mut().set_play_state(qs("idle"));
        self.as_mut().set_play_json(qs("{}"));
        self.as_mut().set_details_json(qs("{}"));
        video::clear();
        crate::idle::keep_awake(false);
        crate::connect::share_video(None);
    }

    pub fn resume_at(&self, id: &QString) -> f64 {
        self.store.resume(&id.to_string())
    }

    pub fn note(mut self: Pin<&mut Self>, position: f64, duration: f64, publish: bool) {
        let Some(clip) = self.current.clone() else { return };
        if duration <= 0.0 || clip.live {
            return;
        }
        self.as_mut().rust_mut().store.note(&clip, position, duration, library::now());
        self.store.save();
        if publish {
            self.show_seen();
        }
    }

    pub fn forget(mut self: Pin<&mut Self>, id: &QString) {
        self.as_mut().rust_mut().store.forget(&id.to_string());
        self.store.save();
        self.show_seen();
    }

    pub fn clear_history(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().store.clear();
        self.store.save();
        self.show_seen();
    }

    pub fn session(&self, position: f64, duration: f64, playing: bool, volume: f64, rate: f64, can_go_previous: bool) {
        let Some(clip) = &self.current else { return };
        video::show(video::Now {
            id: clip.id.clone(),
            title: clip.title.clone(),
            channel: clip.channel.clone(),
            art: clip.thumb.clone(),
            position,
            duration: if duration.is_finite() { duration.max(0.0) } else { 0.0 },
            playing,
            volume,
            rate,
            can_go_previous,
        });
    }

    pub fn session_end(&self) {
        video::clear();
    }

    pub fn keep_awake(&self, on: bool) {
        crate::idle::keep_awake(on);
    }

    pub fn segments_for(self: Pin<&mut Self>, id: &QString) {
        let id = id.to_string();
        if id.is_empty() {
            return;
        }
        let asked = id.clone();
        self.ask(move |backend| backend.segments(&asked), move |controller, found| controller.segments(qs(&id), json_of(&found)));
    }

    pub fn look(self: Pin<&mut Self>, slot: &QString, clip: &QString, wanted: i32, chosen: bool, fresh: bool) {
        let Some(clip) = clip_of(clip) else { return };
        let (slot, id, wanted) = (slot.to_string(), clip.id, wanted.max(0) as u32);
        let asked = id.clone();
        self.ask(
            move |backend| backend.play(&asked, wanted, chosen, fresh),
            move |controller, play| match play {
                Ok(play) => {
                    let mut value = serde_json::to_value(&play).unwrap_or(Value::Null);
                    value["chapters"] = json!(watch::chapters_in(&play.description));
                    controller.looked(qs(&slot), qs(&id), json_of(&value), qs(""));
                }
                Err(e) => controller.looked(qs(&slot), qs(&id), qs("{}"), qs(&e)),
            },
        );
    }

    pub fn note_clip(mut self: Pin<&mut Self>, clip: &QString, position: f64, duration: f64, publish: bool) {
        let Some(clip) = clip_of(clip) else { return };
        if duration <= 0.0 || clip.live {
            return;
        }
        self.as_mut().rust_mut().store.note(&clip, position, duration, library::now());
        self.store.save();
        if publish {
            self.show_seen();
        }
    }

    pub fn share(&self, position: f64, duration: f64, paused: bool) {
        let Some(clip) = &self.current else { return };
        if clip.live || !position.is_finite() {
            return;
        }
        crate::connect::share_video(Some(crate::connect::proto::Video {
            id: clip.id.clone(),
            title: clip.title.clone(),
            channel: clip.channel.clone(),
            // (A picture on this disk is of no use to another device.)
            thumb: Some(clip.thumb.clone()).filter(|thumb| thumb.starts_with("http")),
            position: (position.max(0.0) * 10.0).round() / 10.0,
            duration: if duration.is_finite() { duration.max(0.0).round() } else { 0.0 },
            paused,
            // (The server stamps when.)
            at: 0.0,
        }));
    }
}
