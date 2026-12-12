//! What QML sees of the listener's own library (`MyLibrary`): the liked
//! songs, the playlists, whether they are in step with the Kinora account,
//! and the songs kept for playing without a connection. The data and its
//! sync are `crate::mylib` and `crate::mylib_sync`; this only shows them and
//! passes on what is asked on screen.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;
use serde_json::json;

use crate::mylib::Song;
use crate::mylib_sync as lib;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    unsafe extern "RustQt" {
        #[qobject]
        #[qml_element]
        /// The liked songs, newest first: `id`, `title`, `artist`, `cover`,
        /// `duration`, `at`.
        #[qproperty(QString, likes_json)]
        /// The playlists, last changed first: `id`, `name`, `count`,
        /// `cover` (of its first song), `updated`.
        #[qproperty(QString, playlists_json)]
        /// Goes up with every change of the library (an open playlist reads itself again).
        #[qproperty(i32, revision)]
        /// `off` (no Kinora account), `syncing`, `offline`, `ok`.
        #[qproperty(QString, sync_state)]
        /// Liked songs are downloaded and kept on this computer.
        #[qproperty(bool, download_likes)]
        /// Friends and messages are on (Settings).
        #[qproperty(bool, social_on)]
        /// There is an audio cache to keep them in (not in the demo).
        #[qproperty(bool, offline_supported)]
        /// "12 of 80 songs · 340 MB · Downloading".
        #[qproperty(QString, offline_line)]
        /// The ids of the liked songs that are on disk, as a JSON list.
        #[qproperty(QString, downloaded_json)]
        #[qproperty(i32, downloaded_count)]
        /// "340 MB": the downloaded likes, and the songs that were only played.
        #[qproperty(QString, downloaded_size)]
        #[qproperty(QString, cached_size)]
        #[qproperty(bool, has_cached)]
        type MyLibrary = super::MyLibraryRust;

        /// Likes a song (`{id, title, artist, cover, duration}` as JSON) or
        /// takes the like back; says whether it is liked now.
        #[qinvokable]
        fn toggle_like(self: Pin<&mut MyLibrary>, track: &QString) -> bool;
        /// A new playlist with these songs (a JSON list, or ""); its id.
        #[qinvokable]
        fn create_playlist(self: Pin<&mut MyLibrary>, name: &QString, tracks: &QString) -> QString;
        /// Adds a song at the end; `false` when it was there already.
        #[qinvokable]
        fn add_to_playlist(self: Pin<&mut MyLibrary>, id: &QString, track: &QString) -> bool;
        #[qinvokable]
        fn remove_from_playlist(self: Pin<&mut MyLibrary>, id: &QString, song: &QString);
        #[qinvokable]
        fn rename_playlist(self: Pin<&mut MyLibrary>, id: &QString, name: &QString);
        #[qinvokable]
        fn delete_playlist(self: Pin<&mut MyLibrary>, id: &QString);
        /// A playlist with its songs: `{id, name, tracks}`; "" when there is none.
        #[qinvokable]
        fn playlist(self: &MyLibrary, id: &QString) -> QString;
        /// Asks the account for the other devices' changes now.
        #[qinvokable]
        fn sync_now(self: Pin<&mut MyLibrary>);
        /// Looks at the downloads again (while a screen shows them).
        #[qinvokable]
        fn poll(self: Pin<&mut MyLibrary>);
        #[qinvokable]
        fn set_download_likes_to(self: Pin<&mut MyLibrary>, on: bool);
        /// Friends and messages on or off.
        #[qinvokable]
        fn set_social_to(self: Pin<&mut MyLibrary>, on: bool);
        /// The window is on screen (or not): off screen, nothing is synced on a timer.
        #[qinvokable]
        fn set_on_screen(self: Pin<&mut MyLibrary>, on: bool);
        /// Deletes the downloaded songs and turns the downloads off. They stay liked.
        #[qinvokable]
        fn remove_downloads(self: Pin<&mut MyLibrary>);
        /// Deletes the cached songs that are not liked.
        #[qinvokable]
        fn clear_cached(self: Pin<&mut MyLibrary>);
    }

    impl cxx_qt::Threading for MyLibrary {}
    impl cxx_qt::Initialize for MyLibrary {}
}

#[derive(Default)]
pub struct MyLibraryRust {
    likes_json: QString,
    playlists_json: QString,
    revision: i32,
    sync_state: QString,
    download_likes: bool,
    social_on: bool,
    offline_supported: bool,
    offline_line: QString,
    downloaded_json: QString,
    downloaded_count: i32,
    downloaded_size: QString,
    cached_size: QString,
    has_cached: bool,

    /// What the lists were made from, to say nothing when nothing changed.
    shown: (String, String),
}

/// A refresh is already on its way to the Qt thread.
static PENDING: AtomicBool = AtomicBool::new(false);

fn qs(text: &str) -> QString {
    QString::from(text)
}

/// A song as QML hands one over, in the shape the phone keeps (nothing known is `null`).
fn tidy(mut song: Song) -> Song {
    song.cover = song.cover.filter(|cover| !cover.is_empty());
    song.duration = song.duration.filter(|seconds| *seconds > 0.0);
    song
}

fn song_of(text: &QString) -> Option<Song> {
    serde_json::from_str::<Song>(&text.to_string()).ok().filter(|song| !song.id.is_empty()).map(tidy)
}

impl cxx_qt::Initialize for qobject::MyLibrary {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().set_likes_json(qs("[]"));
        self.as_mut().set_playlists_json(qs("[]"));
        self.as_mut().set_downloaded_json(qs("[]"));
        let thread = self.qt_thread();
        lib::on_wake(Box::new(move || {
            if !PENDING.swap(true, Ordering::AcqRel) {
                let queued = thread.queue(|library: Pin<&mut qobject::MyLibrary>| {
                    PENDING.store(false, Ordering::Release);
                    library.refresh();
                });
                if queued.is_err() {
                    PENDING.store(false, Ordering::Release);
                }
            }
        }));
        lib::start();
        self.refresh();
    }
}

impl qobject::MyLibrary {
    /// Brings the properties up to the library as it is now.
    fn refresh(mut self: Pin<&mut Self>) {
        let (likes, playlists) = lib::read(|library| {
            let likes: Vec<_> = library
                .liked()
                .iter()
                .map(|liked| {
                    let track = &liked.track;
                    json!({ "id": track.id, "title": track.title, "artist": track.artist, "cover": track.cover.clone().unwrap_or_default(),
                            "duration": track.duration.unwrap_or(0.0), "at": liked.at })
                })
                .collect();
            let playlists: Vec<_> = library
                .listed()
                .iter()
                .map(|playlist| {
                    let cover = playlist.tracks.iter().find_map(|track| track.cover.clone().filter(|cover| !cover.is_empty())).unwrap_or_default();
                    json!({ "id": playlist.id, "name": playlist.name, "count": playlist.tracks.len(), "cover": cover, "updated": playlist.updated })
                })
                .collect();
            (serde_json::Value::from(likes).to_string(), serde_json::Value::from(playlists).to_string())
        });
        if self.shown.0 != likes {
            self.as_mut().set_likes_json(qs(&likes));
        }
        if self.shown.1 != playlists {
            self.as_mut().set_playlists_json(qs(&playlists));
        }
        if self.shown.0 != likes || self.shown.1 != playlists {
            let next = self.revision.wrapping_add(1);
            self.as_mut().set_revision(next);
            self.as_mut().rust_mut().shown = (likes, playlists);
        }
        self.as_mut().set_sync_state(qs(lib::state()));
        self.poll();
    }

    pub fn poll(mut self: Pin<&mut Self>) {
        let offline = lib::offline();
        self.as_mut().set_download_likes(offline.enabled);
        self.as_mut().set_social_on(lib::social_on());
        self.as_mut().set_offline_supported(offline.supported);
        self.as_mut().set_offline_line(qs(&offline.line));
        self.as_mut().set_downloaded_count(offline.on_disk.len() as i32);
        self.as_mut().set_downloaded_size(qs(&lib::size_text(offline.bytes)));
        self.as_mut().set_cached_size(qs(&lib::size_text(offline.cached)));
        self.as_mut().set_has_cached(offline.cached > 0);
        let ids = serde_json::to_string(&offline.on_disk).unwrap_or_else(|_| "[]".to_owned());
        if self.downloaded_json.to_string() != ids {
            self.as_mut().set_downloaded_json(qs(&ids));
        }
    }

    pub fn toggle_like(self: Pin<&mut Self>, track: &QString) -> bool {
        let Some(song) = song_of(track) else { return false };
        let liked = lib::edit(|library| library.toggle_like(song, lib::now()));
        self.refresh();
        liked
    }

    pub fn create_playlist(mut self: Pin<&mut Self>, name: &QString, tracks: &QString) -> QString {
        let tracks: Vec<Song> = serde_json::from_str::<Vec<Song>>(&tracks.to_string()).unwrap_or_default().into_iter().filter(|song| !song.id.is_empty()).map(tidy).collect();
        let now = lib::now();
        let made = lib::edit(|library| library.create_playlist(crate::mylib::new_id(now), &name.to_string(), tracks, now));
        // (At once: whoever asked opens it next.)
        self.as_mut().refresh();
        qs(&made.id)
    }

    pub fn add_to_playlist(self: Pin<&mut Self>, id: &QString, track: &QString) -> bool {
        let Some(song) = song_of(track) else { return false };
        let added = lib::edit(|library| library.add_to_playlist(&id.to_string(), song, lib::now()));
        self.refresh();
        added
    }

    pub fn remove_from_playlist(self: Pin<&mut Self>, id: &QString, song: &QString) {
        lib::edit(|library| library.remove_from_playlist(&id.to_string(), &song.to_string(), lib::now()));
        self.refresh();
    }

    pub fn rename_playlist(self: Pin<&mut Self>, id: &QString, name: &QString) {
        lib::edit(|library| library.rename_playlist(&id.to_string(), &name.to_string(), lib::now()));
        self.refresh();
    }

    pub fn delete_playlist(self: Pin<&mut Self>, id: &QString) {
        lib::edit(|library| library.delete_playlist(&id.to_string()));
        self.refresh();
    }

    pub fn playlist(&self, id: &QString) -> QString {
        let found = lib::read(|library| {
            library.playlists.get(&id.to_string()).map(|playlist| {
                let tracks: Vec<_> = playlist
                    .tracks
                    .iter()
                    .map(|track| json!({ "id": track.id, "title": track.title, "artist": track.artist, "cover": track.cover.clone().unwrap_or_default(), "duration": track.duration.unwrap_or(0.0) }))
                    .collect();
                json!({ "id": playlist.id, "name": playlist.name, "tracks": tracks }).to_string()
            })
        });
        qs(&found.unwrap_or_default())
    }

    pub fn sync_now(self: Pin<&mut Self>) {
        lib::sync_now();
    }

    pub fn set_social_to(mut self: Pin<&mut Self>, on: bool) {
        lib::set_social(on);
        self.as_mut().set_social_on(on);
    }

    pub fn set_on_screen(self: Pin<&mut Self>, on: bool) {
        lib::set_visible(on);
    }

    pub fn set_download_likes_to(self: Pin<&mut Self>, on: bool) {
        lib::set_download_likes(on);
        self.refresh();
    }

    pub fn remove_downloads(self: Pin<&mut Self>) {
        lib::remove_downloads();
        self.refresh();
    }

    pub fn clear_cached(self: Pin<&mut Self>) {
        lib::clear_cached();
        self.refresh();
    }
}
