//! What QML sees of the library (`LibraryController`): Home's shelves and
//! feed, search, and the recent picks, as states and JSON lists.
//!
//! Every question to YouTube runs on a thread of [`Library`] and comes back
//! to the Qt thread with the ticket it was asked under; an answer whose
//! ticket was overtaken is dropped, so a slow answer never replaces a newer
//! one. Lists go to QML as JSON once (a page at a time for the feed); QML
//! keeps them in list models and builds only the rows that are on screen.

use std::pin::Pin;
use std::sync::Arc;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::account;
use crate::library::{self, Chip, FeedPage, Found, Home, Item, Library, SearchMemory, Tickets};

/// The feed stops growing here: more is rarely scrolled to, and it bounds memory.
const FEED_LIMIT: usize = 720;
/// How much of the feed is kept on disk for the next start.
const KEPT_FEED: usize = 60;
/// A search needs this many characters.
const MIN_QUERY: usize = 2;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        /// The library, for QML. `homeState`: `loading`, `ready`, `error`.
        /// `feedState`: `loading`, `ready`, `empty`, `error`. `feedMore`:
        /// nothing, `loading`, `end`, `error`. `searchState`: `idle`,
        /// `loading`, `ready`, `empty`, `error`.
        #[qobject]
        #[qml_element]
        #[qproperty(bool, signed_in)]
        #[qproperty(bool, demo)]
        #[qproperty(QString, home_state)]
        #[qproperty(QString, home_error)]
        #[qproperty(bool, refreshing)]
        #[qproperty(QString, shelves_json)]
        #[qproperty(QString, recent_json)]
        #[qproperty(QString, chips_json)]
        #[qproperty(i32, chip)]
        #[qproperty(QString, feed_state)]
        #[qproperty(QString, feed_json)]
        #[qproperty(QString, feed_more)]
        #[qproperty(QString, search_state)]
        #[qproperty(QString, search_error)]
        #[qproperty(QString, search_json)]
        #[qproperty(QString, search_query)]
        /// The account in use ("hellyeah · Chromium"; "" without one).
        #[qproperty(QString, account_name)]
        /// YouTube no longer takes the account's sign-in.
        #[qproperty(bool, sign_in_lost)]
        /// The browser profiles to switch to: `idle`, `loading`, `ready`, `error`.
        #[qproperty(QString, accounts_state)]
        #[qproperty(QString, accounts_json)]
        #[qproperty(QString, accounts_error)]
        type LibraryController = super::LibraryControllerRust;

        /// More of the feed arrived: a JSON list to add at its end.
        #[qsignal]
        fn feed_appended(self: Pin<&mut LibraryController>, json: QString);
        /// An album was found as a playlist: start it.
        #[qsignal]
        fn album_ready(self: Pin<&mut LibraryController>, id: QString, title: QString);
        /// Something to tell the listener in a line.
        #[qsignal]
        fn notice(self: Pin<&mut LibraryController>, text: QString);

        /// Keeps downloaded pictures on disk. Call once, when QML is up.
        #[qinvokable]
        fn attach(self: Pin<&mut LibraryController>);
        /// The library is on screen for the first time: shows the kept Home
        /// and asks for a new one when that is old.
        #[qinvokable]
        fn open(self: Pin<&mut LibraryController>);
        #[qinvokable]
        fn refresh(self: Pin<&mut LibraryController>);
        #[qinvokable]
        fn select_chip(self: Pin<&mut LibraryController>, index: i32);
        #[qinvokable]
        fn load_more(self: Pin<&mut LibraryController>);
        /// Searches for `text`; fewer than two characters clears the search.
        #[qinvokable]
        fn search(self: Pin<&mut LibraryController>, text: &QString);
        /// Finds how an album plays, then says `albumReady`.
        #[qinvokable]
        fn open_album(self: Pin<&mut LibraryController>, id: &QString, title: &QString);
        /// A card (as JSON) was played: it leads the recent picks.
        #[qinvokable]
        fn remember(self: Pin<&mut LibraryController>, item: &QString);
        /// Whether a text is a link to play rather than words to search for.
        #[qinvokable]
        fn is_link(self: &LibraryController, text: &QString) -> bool;
        /// Looks for browser profiles signed in to YouTube (`accountsJson`).
        #[qinvokable]
        fn list_accounts(self: Pin<&mut LibraryController>);
        /// Signs in with the listed profile at `index`, and loads its Home.
        #[qinvokable]
        fn use_account(self: Pin<&mut LibraryController>, index: i32);
        #[qinvokable]
        fn sign_out(self: Pin<&mut LibraryController>);
        /// Opens YouTube in the account's browser profile, to sign in there again.
        #[qinvokable]
        fn sign_in_again(self: Pin<&mut LibraryController>);
    }

    unsafe extern "C++" {
        include!("net_cache.h");
        /// Gives the object's QML engine a picture cache in `dir`.
        #[cxx_name = "kqInstallImageCache"]
        fn install_image_cache(object: Pin<&mut LibraryController>, dir: &QString);
    }

    impl cxx_qt::Threading for LibraryController {}
    impl cxx_qt::Initialize for LibraryController {}
}

#[derive(Default)]
pub struct LibraryControllerRust {
    signed_in: bool,
    demo: bool,
    home_state: QString,
    home_error: QString,
    refreshing: bool,
    shelves_json: QString,
    recent_json: QString,
    chips_json: QString,
    chip: i32,
    feed_state: QString,
    feed_json: QString,
    feed_more: QString,
    search_state: QString,
    search_error: QString,
    search_json: QString,
    search_query: QString,
    account_name: QString,
    sign_in_lost: bool,
    accounts_state: QString,
    accounts_json: QString,
    accounts_error: QString,

    library: Option<Arc<Library>>,
    opened: bool,
    /// Home has been fetched in this run (or was fresh on disk).
    saved: u64,
    mixes: Vec<Item>,
    playlists: Vec<Item>,
    chips: Vec<Chip>,
    feed: Vec<Item>,
    next: Option<String>,
    /// The first chip's feed, kept so going back to it asks nothing.
    all: Option<(Vec<Item>, Option<String>)>,
    recent: Vec<Item>,
    /// Answers of a refresh still on their way.
    parts: u8,
    home_tickets: Tickets,
    feed_tickets: Tickets,
    more_tickets: Tickets,
    search_tickets: Tickets,
    album_tickets: Tickets,
    memory: SearchMemory,
    profiles: Vec<account::Profile>,
    account_tickets: Tickets,
}

fn qs(text: &str) -> QString {
    QString::from(text)
}

fn json<T: serde::Serialize>(value: &T) -> QString {
    qs(&serde_json::to_string(value).unwrap_or_else(|_| "[]".to_owned()))
}

impl cxx_qt::Initialize for qobject::LibraryController {
    fn initialize(mut self: Pin<&mut Self>) {
        let library = Arc::new(Library::from_env());
        self.as_mut().set_signed_in(library.signed_in());
        self.as_mut().set_demo(library.is_demo());
        self.as_mut().set_home_state(qs("loading"));
        self.as_mut().set_feed_state(qs("loading"));
        self.as_mut().set_search_state(qs("idle"));
        for empty in [Self::set_shelves_json, Self::set_recent_json, Self::set_chips_json, Self::set_feed_json] {
            empty(self.as_mut(), qs("[]"));
        }
        self.as_mut().set_search_json(qs("{}"));
        self.as_mut().set_accounts_state(qs("idle"));
        self.as_mut().set_accounts_json(qs("[]"));
        if !library.is_demo() {
            self.as_mut().set_account_name(qs(&account::label()));
        }
        self.as_mut().rust_mut().library = Some(library);
    }
}

type Controller<'a> = Pin<&'a mut qobject::LibraryController>;

impl qobject::LibraryController {
    fn library(&self) -> Arc<Library> {
        self.library.clone().expect("set when the controller was made")
    }

    /// Asks the backend off this thread; `apply` gets the answer back on it.
    fn ask<T: Send + 'static>(
        self: Pin<&mut Self>,
        work: impl FnOnce(&dyn library::Backend) -> T + Send + 'static,
        apply: impl FnOnce(Controller, T) + Send + 'static,
    ) {
        let thread = self.qt_thread();
        self.library().ask(work, move |answer| {
            let _ = thread.queue(move |controller| apply(controller, answer));
        });
    }

    fn show_shelves(mut self: Pin<&mut Self>) {
        let shelves = library::shelves(self.signed_in, &self.mixes, &self.playlists);
        self.as_mut().set_shelves_json(json(&shelves));
    }

    fn show_feed(mut self: Pin<&mut Self>, items: Vec<Item>, next: Option<String>) {
        self.as_mut().rust_mut().more_tickets.cancel();
        self.as_mut().set_feed_state(qs(if items.is_empty() { "empty" } else { "ready" }));
        self.as_mut().set_feed_more(qs(if next.is_some() { "" } else { "end" }));
        self.as_mut().set_feed_json(json(&items));
        let mut rust = self.as_mut().rust_mut();
        rust.feed = items;
        rust.next = next;
    }

    /// Keeps Home as it is now for the next start, off this thread.
    fn keep(self: Pin<&mut Self>) {
        if self.saved == 0 || !self.signed_in {
            return;
        }
        let home = Home {
            saved: self.saved,
            shelves: library::shelves(true, &self.mixes, &self.playlists),
            chips: self.chips.clone(),
            chip: self.chip.max(0) as usize,
            feed: self.feed.iter().take(KEPT_FEED).cloned().collect(),
            next: if self.feed.len() <= KEPT_FEED { self.next.clone() } else { None },
        };
        let library = self.library();
        let _ = std::thread::Builder::new().name("kq-library-keep".into()).spawn(move || library.keep_home(&home));
    }

    pub fn attach(self: Pin<&mut Self>) {
        let dir = self.library().images_dir().display().to_string();
        qobject::install_image_cache(self, &qs(&dir));
    }

    pub fn open(mut self: Pin<&mut Self>) {
        if self.opened {
            return;
        }
        self.as_mut().rust_mut().opened = true;
        let library = self.library();
        let recent = library.recent();
        self.as_mut().set_recent_json(json(&recent));
        self.as_mut().rust_mut().recent = recent;

        if !self.signed_in {
            self.as_mut().show_shelves();
            self.as_mut().set_feed_state(qs("empty"));
            self.as_mut().set_feed_more(qs("end"));
            self.as_mut().set_home_state(qs("ready"));
            return;
        }
        let Some(home) = library.kept_home() else {
            self.refresh();
            return;
        };
        // (A Home kept on another topic, from when there was a choice, is asked for again.)
        let music = home.chips.iter().position(|c| c.title == library::DEFAULT_CHIP).unwrap_or(0);
        let fresh = home.is_fresh(library::now()) && home.chip == music;
        let section = |key: &str| home.shelves.iter().find(|s| s.key == key).map(|s| s.items.clone()).unwrap_or_default();
        let mixes: Vec<Item> = section("mixes").into_iter().filter(|i| i.kind != "mymix").collect();
        let playlists = section("playlists");
        self.as_mut().set_chips_json(json(&home.chips));
        self.as_mut().set_chip(home.chip.min(home.chips.len().saturating_sub(1)) as i32);
        {
            let mut rust = self.as_mut().rust_mut();
            rust.mixes = mixes;
            rust.playlists = playlists;
            rust.chips = home.chips;
            rust.saved = home.saved;
        }
        self.as_mut().show_shelves();
        self.as_mut().show_feed(home.feed, home.next);
        self.as_mut().set_home_state(qs("ready"));
        if !fresh {
            self.refresh();
        }
    }

    pub fn refresh(mut self: Pin<&mut Self>) {
        if !self.signed_in || self.library.is_none() {
            return;
        }
        let ticket = self.as_mut().rust_mut().home_tickets.issue();
        self.as_mut().rust_mut().parts = 2;
        self.as_mut().set_refreshing(true);
        if self.saved == 0 {
            self.as_mut().set_home_state(qs("loading"));
            self.as_mut().set_feed_state(qs("loading"));
        }
        self.as_mut().ask(|backend| backend.home(None), move |controller, page| controller.take_home(ticket, page));
        self.ask(|backend| backend.playlists(), move |controller, lists| controller.take_playlists(ticket, lists));
    }

    fn part_done(mut self: Pin<&mut Self>) {
        let left = self.parts.saturating_sub(1);
        self.as_mut().rust_mut().parts = left;
        if left == 0 {
            self.as_mut().set_refreshing(false);
            self.keep();
        }
    }

    fn take_home(mut self: Pin<&mut Self>, ticket: u64, page: Result<FeedPage, String>) {
        if !self.home_tickets.is_current(ticket) {
            return;
        }
        let page = match page {
            Ok(page) => page,
            Err(e) => {
                self.as_mut().set_sign_in_lost(e == library::SIGN_IN_LOST);
                if self.saved == 0 {
                    self.as_mut().set_home_error(qs(&e));
                    self.as_mut().set_home_state(qs("error"));
                } else {
                    // What is on screen stays; say why it is not newer.
                    self.as_mut().notice(qs(&e));
                }
                self.part_done();
                return;
            }
        };
        self.as_mut().set_sign_in_lost(false);
        // Music mode's Home is the music of the account's Home: its other
        // topics (Gaming, News, …) are Watch mode's to choose from.
        let index = page.chips.iter().position(|c| c.title == library::DEFAULT_CHIP).unwrap_or(0);
        let token = page.chips.get(index).and_then(|c| c.token.clone()).filter(|_| index > 0);
        let had_feed = self.saved != 0 && !self.feed.is_empty();
        self.as_mut().set_chips_json(json(&page.chips));
        self.as_mut().set_chip(if token.is_some() { index as i32 } else { 0 });
        {
            let mut rust = self.as_mut().rust_mut();
            rust.mixes = page.lists;
            rust.chips = page.chips;
            rust.all = Some((page.videos.clone(), page.next.clone()));
            rust.saved = library::now();
        }
        self.as_mut().show_shelves();
        self.as_mut().set_home_state(qs("ready"));
        match token {
            Some(token) => {
                let ticket = self.as_mut().rust_mut().feed_tickets.issue();
                if !had_feed {
                    self.as_mut().set_feed_state(qs("loading"));
                }
                self.as_mut().ask(move |backend| backend.home(Some(&token)), move |controller, page| controller.take_feed(ticket, page));
            }
            None => {
                self.as_mut().rust_mut().feed_tickets.cancel();
                self.as_mut().show_feed(page.videos, page.next);
            }
        }
        self.part_done();
    }

    fn take_playlists(mut self: Pin<&mut Self>, ticket: u64, lists: Result<Vec<Item>, String>) {
        if !self.home_tickets.is_current(ticket) {
            return;
        }
        if let Ok(lists) = lists {
            self.as_mut().rust_mut().playlists = lists;
            self.as_mut().show_shelves();
        }
        self.part_done();
    }

    fn take_feed(mut self: Pin<&mut Self>, ticket: u64, page: Result<FeedPage, String>) {
        if !self.feed_tickets.is_current(ticket) {
            return;
        }
        match page {
            Ok(mut page) => {
                // A chip of playlists and mixes shows them as its feed; in a
                // feed of videos, the ones on the shelf above are not repeated.
                let mut items = std::mem::take(&mut page.lists);
                if !page.videos.is_empty() {
                    items.retain(|list| self.mixes.iter().all(|mix| mix.iid != list.iid));
                }
                items.append(&mut page.videos);
                if self.chip == 0 {
                    self.as_mut().rust_mut().all = Some((items.clone(), page.next.clone()));
                }
                self.as_mut().show_feed(items, page.next);
                self.keep();
            }
            Err(e) => {
                self.as_mut().set_home_error(qs(&e));
                self.as_mut().set_feed_state(qs("error"));
            }
        }
    }

    pub fn select_chip(mut self: Pin<&mut Self>, index: i32) {
        let Some(chip) = self.chips.get(index.max(0) as usize).cloned() else { return };
        if index == self.chip && self.feed_state.to_string() != "error" {
            return;
        }
        self.as_mut().set_chip(index);
        let ticket = self.as_mut().rust_mut().feed_tickets.issue();
        if index == 0
            && let Some((items, next)) = self.all.clone()
        {
            self.as_mut().show_feed(items, next);
            self.keep();
            return;
        }
        self.as_mut().rust_mut().more_tickets.cancel();
        self.as_mut().set_feed_json(qs("[]"));
        self.as_mut().set_feed_more(qs("end"));
        self.as_mut().set_feed_state(qs("loading"));
        self.as_mut().rust_mut().feed.clear();
        self.ask(move |backend| backend.home(chip.token.as_deref()), move |controller, page| controller.take_feed(ticket, page));
    }

    pub fn load_more(mut self: Pin<&mut Self>) {
        let state = self.feed_more.to_string();
        if !(state.is_empty() || state == "error") || self.feed_state.to_string() != "ready" {
            return;
        }
        let Some(token) = self.next.clone() else { return };
        let ticket = self.as_mut().rust_mut().more_tickets.issue();
        self.as_mut().set_feed_more(qs("loading"));
        self.ask(move |backend| backend.more(&token), move |controller, page| controller.take_more(ticket, page));
    }

    fn take_more(mut self: Pin<&mut Self>, ticket: u64, page: Result<FeedPage, String>) {
        if !self.more_tickets.is_current(ticket) {
            return;
        }
        let mut page = match page {
            Ok(page) => page,
            Err(_) => {
                self.as_mut().set_feed_more(qs("error"));
                return;
            }
        };
        let mut items = std::mem::take(&mut page.lists);
        items.append(&mut page.videos);
        let room = FEED_LIMIT.saturating_sub(self.feed.len());
        items.truncate(room);
        // A page without anything new is the end, whatever it says comes next.
        let more = !items.is_empty() && items.len() < room && page.next.is_some();
        if !items.is_empty() {
            self.as_mut().feed_appended(json(&items));
        }
        self.as_mut().set_feed_more(qs(if more { "" } else { "end" }));
        let mut rust = self.as_mut().rust_mut();
        rust.feed.append(&mut items);
        rust.next = page.next.filter(|_| more);
    }

    fn show_found(mut self: Pin<&mut Self>, query: &str, found: &Found) {
        self.as_mut().set_search_json(json(found));
        self.as_mut().set_search_query(qs(query));
        self.as_mut().set_search_state(qs(if found.is_empty() { "empty" } else { "ready" }));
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
        if let Some(found) = self.memory.get(&query).cloned() {
            let ticket = self.as_mut().rust_mut().search_tickets.issue();
            self.as_mut().show_found(&query, &found);
            // Remembered from an answer that was overtaken before its lists.
            if found.lists_wanted {
                let asked = query.clone();
                self.ask(move |backend| backend.search_lists(&asked), move |controller, lists| controller.take_lists(ticket, query, lists));
            }
            return;
        }
        let ticket = self.as_mut().rust_mut().search_tickets.issue();
        self.as_mut().set_search_state(qs("loading"));
        let asked = query.clone();
        self.ask(move |backend| backend.search(&asked), move |controller, found| controller.take_found(ticket, query, found));
    }

    fn take_found(mut self: Pin<&mut Self>, ticket: u64, query: String, found: Result<Found, String>) {
        // An answer nobody waits for is still worth keeping for later.
        if let Ok(found) = &found {
            self.as_mut().rust_mut().memory.put(&query, found.clone());
        }
        if !self.search_tickets.is_current(ticket) {
            return;
        }
        match found {
            Ok(found) => {
                self.as_mut().show_found(&query, &found);
                // The songs are on screen: now what holds songs, under the
                // same ticket, so a newer search drops this answer too.
                if found.lists_wanted {
                    let asked = query.clone();
                    self.ask(move |backend| backend.search_lists(&asked), move |controller, lists| controller.take_lists(ticket, query, lists));
                }
            }
            Err(e) => {
                self.as_mut().set_search_query(qs(&query));
                self.as_mut().set_search_error(qs(&e));
                self.as_mut().set_search_state(qs("error"));
            }
        }
    }

    fn take_lists(mut self: Pin<&mut Self>, ticket: u64, query: String, lists: Result<Vec<Item>, String>) {
        let Ok(lists) = lists else { return };
        let Some(mut found) = self.memory.get(&query).cloned() else { return };
        found.lists = lists;
        found.lists_wanted = false;
        self.as_mut().rust_mut().memory.put(&query, found.clone());
        if self.search_tickets.is_current(ticket) {
            self.show_found(&query, &found);
        }
    }

    pub fn open_album(mut self: Pin<&mut Self>, id: &QString, title: &QString) {
        let (id, title) = (id.to_string(), title.to_string());
        let ticket = self.as_mut().rust_mut().album_tickets.issue();
        self.ask(move |backend| backend.album(&id), move |mut controller, playlist| {
            if !controller.album_tickets.is_current(ticket) {
                return;
            }
            match playlist {
                Ok(playlist) => controller.as_mut().album_ready(qs(&playlist), qs(&title)),
                Err(e) => controller.as_mut().notice(qs(&e)),
            }
        });
    }

    pub fn remember(mut self: Pin<&mut Self>, item: &QString) {
        let Ok(item) = serde_json::from_str::<Item>(&item.to_string()) else { return };
        if item.kind == "mymix" || (item.iid.is_empty() && item.kind != "mymix") {
            return;
        }
        let mut recent = self.recent.clone();
        library::remember(&mut recent, item);
        self.as_mut().set_recent_json(json(&recent));
        self.as_mut().rust_mut().recent = recent.clone();
        let library = self.library();
        if !library.is_demo() {
            let _ = std::thread::Builder::new().name("kq-library-keep".into()).spawn(move || library.keep_recent(&recent));
        }
    }

    pub fn is_link(&self, text: &QString) -> bool {
        library::is_link(&text.to_string())
    }
}

// ---------------------------------------------------------------------------
// The account
// ---------------------------------------------------------------------------

impl qobject::LibraryController {
    pub fn list_accounts(mut self: Pin<&mut Self>) {
        let ticket = self.as_mut().rust_mut().account_tickets.issue();
        self.as_mut().set_accounts_state(qs("loading"));
        let thread = self.qt_thread();
        let looked = std::thread::Builder::new().name("kq-accounts".into()).spawn(move || {
            let found = account::profiles();
            let _ = thread.queue(move |controller| controller.take_accounts(ticket, found));
        });
        if looked.is_err() {
            self.as_mut().set_accounts_error(qs("Could not look for browsers."));
            self.set_accounts_state(qs("error"));
        }
    }

    fn take_accounts(mut self: Pin<&mut Self>, ticket: u64, found: Result<Vec<account::Profile>, String>) {
        if !self.account_tickets.is_current(ticket) {
            return;
        }
        match found {
            Ok(list) => {
                self.as_mut().set_accounts_json(json(&list));
                self.as_mut().rust_mut().profiles = list;
                self.set_accounts_state(qs("ready"));
            }
            Err(e) => {
                self.as_mut().set_accounts_error(qs(&e));
                self.set_accounts_state(qs("error"));
            }
        }
    }

    pub fn use_account(mut self: Pin<&mut Self>, index: i32) {
        let Some(profile) = self.profiles.get(index.max(0) as usize).cloned() else { return };
        if profile.current && !self.sign_in_lost {
            return;
        }
        self.as_mut().switch_to(profile.command.clone(), profile.label());
        self.notice(qs(&format!("Signed in as {}", profile.name)));
    }

    pub fn sign_out(mut self: Pin<&mut Self>) {
        if self.account_name.is_empty() {
            return;
        }
        self.as_mut().switch_to(String::new(), String::new());
        self.notice(qs("Signed out. Home is YouTube's own now."));
    }

    pub fn sign_in_again(mut self: Pin<&mut Self>) {
        match account::open_in_browser() {
            Ok(()) => self.notice(qs("Sign in to YouTube there, then come back and refresh.")),
            Err(e) => self.as_mut().notice(qs(&e)),
        }
    }

    /// Signs in with `command` from now on, then shows that account's Home.
    fn switch_to(mut self: Pin<&mut Self>, command: String, label: String) {
        account::choose(&command, &label);
        let marked: Vec<account::Profile> =
            self.profiles.iter().cloned().map(|p| account::Profile { current: p.command == command, ..p }).collect();
        self.as_mut().set_accounts_json(json(&marked));
        self.as_mut().rust_mut().profiles = marked;
        self.as_mut().set_account_name(qs(&label));
        self.as_mut().set_sign_in_lost(false);

        // Nothing of the old account's Home stays, on screen or on disk.
        let library = self.library();
        library.forget_home();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.home_tickets.cancel();
            rust.feed_tickets.cancel();
            rust.more_tickets.cancel();
            rust.mixes.clear();
            rust.playlists.clear();
            rust.chips.clear();
            rust.feed.clear();
            rust.all = None;
            rust.next = None;
            rust.saved = 0;
            rust.parts = 0;
        }
        self.as_mut().set_refreshing(false);
        self.as_mut().set_chips_json(qs("[]"));
        self.as_mut().set_chip(0);
        self.as_mut().set_feed_json(qs("[]"));
        self.as_mut().set_home_error(qs(""));
        let signed_in = library.signed_in();
        self.as_mut().set_signed_in(signed_in);
        self.as_mut().show_shelves();
        if signed_in {
            self.refresh();
        } else {
            self.as_mut().set_feed_state(qs("empty"));
            self.as_mut().set_feed_more(qs("end"));
            self.set_home_state(qs("ready"));
        }
    }
}
