//! The listener's own library: the songs they like and the playlists they
//! make. Kept on this computer first (at once, and without a connection)
//! and, with a Kinora account, the same on every device of it: the server's
//! library holds one document per like and per playlist (`like/<video id>`,
//! `playlist/<id>`), each with a version. The phone app writes the same
//! documents (`spikes/ios/app/src/data/library.ts`), so the shapes here are
//! its shapes, and what it adds to them that this app does not know is kept.
//!
//! A sync pushes what changed here, then pulls what changed elsewhere:
//!
//! - Every local change marks its document dirty. A push sends the dirty
//!   ones with the version last seen; a stale one comes back as a conflict
//!   with the server's version and goes up again on it (the last writer
//!   wins). A document changed again while its push was on the way stays
//!   dirty.
//! - A pull asks for everything after a cursor. A document that is dirty
//!   here is not overwritten: this side's change is newer and goes up next.
//! - The first sync with an account (or with another one) sends everything
//!   that is here and pulls from the start: likes made before signing in
//!   are not lost, and since a like's key is its song, one liked on both
//!   sides is there once.
//!
//! No network and no Qt in this file: [`Lib`] is the data and the steps of
//! a sync, and `crate::mylib_sync` drives them.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// At most this many writes a request (the server takes 500).
const BATCH: usize = 200;
/// ...and about this many bytes (the server takes 1 MB).
const BATCH_BYTES: usize = 700_000;

fn whole<S: serde::Serializer>(value: &f64, to: S) -> Result<S::Ok, S::Error> {
    // (Times are milliseconds since 1970, written as the phone writes them.)
    to.serialize_i64(*value as i64)
}

/// A song, as the phone app keeps one (its `TrackView`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Liked {
    pub track: Song,
    /// When it was liked, ms since 1970.
    #[serde(default, serialize_with = "whole")]
    pub at: f64,
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<Song>,
    #[serde(default, serialize_with = "whole")]
    pub created: f64,
    #[serde(default, serialize_with = "whole")]
    pub updated: f64,
    /// (Where it was imported from, and whatever else the phone keeps.)
    #[serde(flatten)]
    pub more: Map<String, Value>,
}

/// A document as the server keeps it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Doc {
    pub kind: String,
    pub key: String,
    #[serde(default)]
    pub body: Option<Value>,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub version: i64,
    #[serde(default)]
    pub seq: i64,
}

/// One write of a push.
#[derive(Debug, Clone, PartialEq)]
pub struct Write {
    pub kind: String,
    pub key: String,
    /// `None` deletes.
    pub body: Option<Value>,
    pub if_version: Option<i64>,
    /// The local change this carries (see [`Lib::pushed`]).
    change: u64,
}

impl Write {
    pub fn json(&self) -> Value {
        let mut out = serde_json::json!({ "kind": self.kind, "key": self.key, "body": self.body });
        if let Some(version) = self.if_version {
            out["if_version"] = version.into();
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lib {
    #[serde(default)]
    pub likes: BTreeMap<String, Liked>,
    #[serde(default)]
    pub playlists: BTreeMap<String, Playlist>,
    /// The server's versions, for writes (`kind/key`).
    #[serde(default)]
    versions: BTreeMap<String, i64>,
    /// Changes the server does not have yet (`kind/key`), each with the
    /// number of the change that made it.
    #[serde(default)]
    dirty: BTreeMap<String, u64>,
    #[serde(default)]
    changes: u64,
    #[serde(default)]
    cursor: i64,
    /// The account these were synced with.
    #[serde(default)]
    user: Option<String>,
    /// Liked songs are downloaded and kept (only here, never synced).
    #[serde(default = "yes")]
    pub download_likes: bool,
    /// Friends and messages are on (only here, never synced). Off: nothing
    /// of them is asked of the server, and their sections are not shown.
    #[serde(default = "yes")]
    pub social: bool,
}

fn yes() -> bool {
    true
}

fn split(name: &str) -> (&str, &str) {
    name.split_once('/').unwrap_or((name, ""))
}

impl Lib {
    pub fn new() -> Self {
        Self { download_likes: true, social: true, ..Self::default() }
    }

    /// What is kept in `path`; a missing or damaged file is an empty library.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_else(Self::new)
    }

    /// Written beside and moved in: a reader never sees half a file.
    pub fn save(&self, path: &Path) {
        let Ok(text) = serde_json::to_string(self) else { return };
        let partial = path.with_extension(format!("json.{}.part", std::process::id()));
        let kept = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&partial, text))
            .and_then(|()| std::fs::rename(&partial, path));
        if let Err(e) = kept {
            let _ = std::fs::remove_file(&partial);
            eprintln!("Library: could not keep {}: {e}", path.display());
        }
    }

    fn mark(&mut self, kind: &str, key: &str) {
        self.changes += 1;
        self.dirty.insert(format!("{kind}/{key}"), self.changes);
    }

    /// Something waits to go up.
    pub fn is_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    // ---- Likes ----

    pub fn is_liked(&self, id: &str) -> bool {
        self.likes.contains_key(id)
    }

    /// Likes a song, or takes the like back. Says whether it is liked now.
    pub fn toggle_like(&mut self, song: Song, now: f64) -> bool {
        if song.id.is_empty() {
            return false;
        }
        let id = song.id.clone();
        let liked = self.likes.remove(&id).is_none();
        if liked {
            self.likes.insert(id.clone(), Liked { track: song, at: now, more: Map::new() });
        }
        self.mark("like", &id);
        liked
    }

    /// The liked songs, newest first (the order they are downloaded in).
    pub fn liked(&self) -> Vec<&Liked> {
        let mut all: Vec<&Liked> = self.likes.values().collect();
        all.sort_by(|a, b| b.at.total_cmp(&a.at).then_with(|| a.track.id.cmp(&b.track.id)));
        all
    }

    // ---- Playlists ----

    /// A new playlist with these songs. `id`: a new id (see [`new_id`]).
    pub fn create_playlist(&mut self, id: String, name: &str, tracks: Vec<Song>, now: f64) -> Playlist {
        let name = Some(name.trim()).filter(|name| !name.is_empty()).unwrap_or("New playlist").to_owned();
        let playlist = Playlist { id: id.clone(), name, tracks, created: now, updated: now, more: Map::new() };
        self.playlists.insert(id.clone(), playlist.clone());
        self.mark("playlist", &id);
        playlist
    }

    fn edit(&mut self, id: &str, now: f64, change: impl FnOnce(&mut Playlist) -> bool) -> bool {
        let Some(playlist) = self.playlists.get_mut(id) else { return false };
        if !change(playlist) {
            return false;
        }
        playlist.updated = now;
        self.mark("playlist", id);
        true
    }

    /// Adds a song (once) at the end; `false` when it was there already.
    pub fn add_to_playlist(&mut self, id: &str, song: Song, now: f64) -> bool {
        self.edit(id, now, |playlist| {
            let new = !song.id.is_empty() && playlist.tracks.iter().all(|track| track.id != song.id);
            if new {
                playlist.tracks.push(song);
            }
            new
        })
    }

    pub fn remove_from_playlist(&mut self, id: &str, song: &str, now: f64) -> bool {
        self.edit(id, now, |playlist| {
            let before = playlist.tracks.len();
            playlist.tracks.retain(|track| track.id != song);
            playlist.tracks.len() != before
        })
    }

    pub fn rename_playlist(&mut self, id: &str, name: &str, now: f64) -> bool {
        let name = name.trim();
        self.edit(id, now, |playlist| {
            let new = !name.is_empty() && playlist.name != name;
            if new {
                playlist.name = name.to_owned();
            }
            new
        })
    }

    pub fn delete_playlist(&mut self, id: &str) -> bool {
        let was = self.playlists.remove(id).is_some();
        if was {
            self.mark("playlist", id);
        }
        was
    }

    /// The playlists, last changed first.
    pub fn listed(&self) -> Vec<&Playlist> {
        let mut all: Vec<&Playlist> = self.playlists.values().collect();
        all.sort_by(|a, b| b.updated.total_cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        all
    }

    // ---- The steps of a sync ----

    /// A sync with this account begins. With another account than the last
    /// time (or the first one): everything here goes up to it, and it is
    /// read from its start.
    pub fn account(&mut self, user: &str) {
        if self.user.as_deref() == Some(user) {
            return;
        }
        self.user = Some(user.to_owned());
        self.versions.clear();
        self.cursor = 0;
        let all: Vec<String> = self.likes.keys().map(|key| format!("like/{key}")).chain(self.playlists.keys().map(|key| format!("playlist/{key}"))).collect();
        for name in all {
            self.changes += 1;
            self.dirty.entry(name).or_insert(self.changes);
        }
    }

    fn body_of(&self, kind: &str, key: &str) -> Option<Value> {
        match kind {
            "like" => self.likes.get(key).and_then(|liked| serde_json::to_value(liked).ok()),
            "playlist" => self.playlists.get(key).and_then(|playlist| serde_json::to_value(playlist).ok()),
            _ => None,
        }
    }

    /// What goes up, a request at a time.
    pub fn pending(&self) -> Vec<Vec<Write>> {
        let mut chunks: Vec<Vec<Write>> = Vec::new();
        let mut size = 0;
        for (name, change) in &self.dirty {
            let (kind, key) = split(name);
            let body = self.body_of(kind, key);
            let bytes = body.as_ref().map_or(4, |body| body.to_string().len()) + 120;
            if chunks.last().is_none_or(|chunk| chunk.len() >= BATCH || size + bytes > BATCH_BYTES) {
                chunks.push(Vec::new());
                size = 0;
            }
            size += bytes;
            let write = Write { kind: kind.to_owned(), key: key.to_owned(), body, if_version: self.versions.get(name).copied(), change: *change };
            chunks.last_mut().expect("just pushed").push(write);
        }
        chunks
    }

    /// The server's answer to one request of [`Self::pending`]. `true`: some
    /// writes were stale and go up again, on the versions it said.
    pub fn pushed(&mut self, chunk: &[Write], written: &[Doc], conflicts: &[Value]) -> bool {
        let mut stale = Vec::new();
        for doc in written {
            self.versions.insert(format!("{}/{}", doc.kind, doc.key), doc.version);
        }
        for current in conflicts {
            // (`null`: the server has no such document after all. It goes up without a version.)
            let Ok(doc) = serde_json::from_value::<Doc>(current.clone()) else { continue };
            let name = format!("{}/{}", doc.kind, doc.key);
            self.versions.insert(name.clone(), doc.version);
            stale.push(name);
        }
        let landed: Vec<String> = written.iter().map(|doc| format!("{}/{}", doc.kind, doc.key)).collect();
        let mut again = !stale.is_empty();
        for write in chunk {
            let name = format!("{}/{}", write.kind, write.key);
            if stale.contains(&name) {
                continue;
            }
            if !landed.contains(&name) {
                // Neither written nor in conflict with something: a conflict with nothing.
                self.versions.remove(&name);
                again = true;
                continue;
            }
            // (Changed again since this was sent: that change is still to go.)
            if self.dirty.get(&name) == Some(&write.change) {
                self.dirty.remove(&name);
            }
        }
        again
    }

    pub fn cursor(&self) -> i64 {
        self.cursor
    }

    /// A page of what changed on the server. `true`: something here changed.
    pub fn pulled(&mut self, changes: &[Doc], cursor: i64) -> bool {
        let mut changed = false;
        for doc in changes {
            let name = format!("{}/{}", doc.kind, doc.key);
            self.versions.insert(name.clone(), doc.version);
            // Ours is newer: it goes up next.
            if self.dirty.contains_key(&name) {
                continue;
            }
            let body = doc.body.as_ref().filter(|body| !doc.deleted && !body.is_null());
            match doc.kind.as_str() {
                "like" => match body.map(|body| serde_json::from_value::<Liked>(body.clone())) {
                    None => changed |= self.likes.remove(&doc.key).is_some(),
                    Some(Ok(liked)) if liked.track.id == doc.key => changed |= self.likes.insert(doc.key.clone(), liked.clone()).as_ref() != Some(&liked),
                    Some(_) => {}
                },
                "playlist" => match body.map(|body| serde_json::from_value::<Playlist>(body.clone())) {
                    None => changed |= self.playlists.remove(&doc.key).is_some(),
                    Some(Ok(playlist)) if playlist.id == doc.key => {
                        changed |= self.playlists.insert(doc.key.clone(), playlist.clone()).as_ref() != Some(&playlist);
                    }
                    Some(_) => {}
                },
                _ => {}
            }
        }
        self.cursor = self.cursor.max(cursor);
        changed
    }
}

/// An id for a new playlist, as the phone makes them: the time and a few
/// random letters, in base 36.
pub fn new_id(now_ms: f64) -> String {
    fn base36(mut number: u64) -> String {
        let mut out = Vec::new();
        loop {
            out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(number % 36) as usize]);
            number /= 36;
            if number == 0 {
                break;
            }
        }
        out.reverse();
        String::from_utf8(out).unwrap_or_default()
    }
    let mut random = [0u8; 4];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut file| std::io::Read::read_exact(&mut file, &mut random));
    if read.is_err() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
        random = (nanos ^ std::process::id().rotate_left(16)).to_le_bytes();
    }
    format!("{}{:0>6}", base36(now_ms.max(0.0) as u64), base36(u64::from(u32::from_le_bytes(random)) % 36u64.pow(6)))
}

#[cfg(test)]
pub mod tests {
    use serde_json::json;

    use super::*;

    pub fn song(id: &str) -> Song {
        Song { id: id.to_owned(), title: format!("Title of {id}"), artist: "Someone".to_owned(), cover: Some(format!("https://covers.test/{id}.jpg")), duration: Some(200.0), more: Map::new() }
    }

    /// The server's library, as `spikes/backend/src/library.rs` keeps it.
    #[derive(Default)]
    pub struct Server {
        docs: BTreeMap<String, Doc>,
        seq: i64,
        pub requests: usize,
    }

    impl Server {
        fn write(&mut self, kind: &str, key: &str, body: Option<Value>, if_version: Option<i64>) -> Option<Doc> {
            let name = format!("{kind}/{key}");
            let version = match self.docs.get(&name) {
                Some(doc) if if_version.is_some_and(|version| version != doc.version) => return None,
                Some(doc) => doc.version + 1,
                None => 1,
            };
            self.seq += 1;
            let doc = Doc { kind: kind.to_owned(), key: key.to_owned(), deleted: body.is_none(), body, version, seq: self.seq };
            self.docs.insert(name, doc.clone());
            Some(doc)
        }

        pub fn batch(&mut self, writes: &[Write]) -> (Vec<Doc>, Vec<Value>) {
            self.requests += 1;
            assert!(writes.len() <= 500, "the server takes 500 writes at most");
            let (mut written, mut conflicts) = (Vec::new(), Vec::new());
            for write in writes {
                match self.write(&write.kind, &write.key, write.body.clone(), write.if_version) {
                    Some(doc) => written.push(doc),
                    None => {
                        let doc = &self.docs[&format!("{}/{}", write.kind, write.key)];
                        conflicts.push(json!({ "kind": doc.kind, "key": doc.key, "body": doc.body, "deleted": doc.deleted, "version": doc.version, "seq": doc.seq }));
                    }
                }
            }
            (written, conflicts)
        }

        pub fn changes(&self, since: i64, limit: usize) -> (Vec<Doc>, i64, bool) {
            let mut after: Vec<Doc> = self.docs.values().filter(|doc| doc.seq > since).cloned().collect();
            after.sort_by_key(|doc| doc.seq);
            let more = after.len() > limit;
            after.truncate(limit);
            let cursor = after.last().map_or(since, |doc| doc.seq);
            (after, cursor, more)
        }

        pub fn has(&self, name: &str) -> bool {
            self.docs.get(name).is_some_and(|doc| !doc.deleted)
        }

        fn live(&self) -> Vec<String> {
            self.docs.iter().filter(|(_, doc)| !doc.deleted).map(|(name, _)| name.clone()).collect()
        }
    }

    /// A whole sync, as `mylib_sync` runs one.
    pub fn sync(lib: &mut Lib, server: &mut Server, user: &str) {
        lib.account(user);
        for _ in 0..8 {
            let mut again = false;
            for chunk in lib.pending() {
                let (written, conflicts) = server.batch(&chunk);
                again |= lib.pushed(&chunk, &written, &conflicts);
            }
            if !again {
                break;
            }
        }
        loop {
            let (changes, cursor, more) = server.changes(lib.cursor(), 3);
            lib.pulled(&changes, cursor);
            if !more {
                break;
            }
        }
    }

    fn ids(lib: &Lib) -> Vec<&str> {
        lib.likes.keys().map(String::as_str).collect()
    }

    #[test]
    fn the_first_sync_keeps_the_likes_of_both_sides_once_each() {
        let mut server = Server::default();
        // The phone: likes of its own, in sync.
        let mut phone = Lib::new();
        phone.toggle_like(song("both"), 1000.0);
        phone.toggle_like(song("phone"), 2000.0);
        sync(&mut phone, &mut server, "u1");
        // The computer liked songs before it ever signed in.
        let mut desk = Lib::new();
        desk.toggle_like(song("both"), 500.0);
        desk.toggle_like(song("desk"), 3000.0);
        assert!(desk.is_dirty());
        sync(&mut desk, &mut server, "u1");
        assert_eq!(ids(&desk), ["both", "desk", "phone"], "nothing lost, nothing twice");
        assert!(!desk.is_dirty());
        assert_eq!(server.live(), ["like/both", "like/desk", "like/phone"]);
        // And the phone gets the computer's.
        sync(&mut phone, &mut server, "u1");
        assert_eq!(ids(&phone), ["both", "desk", "phone"]);
        assert_eq!(phone.likes["desk"].track.title, "Title of desk");
        assert_eq!(phone.liked().iter().map(|liked| liked.track.id.as_str()).collect::<Vec<_>>(), ["desk", "phone", "both"], "newest first");
        // A sync with nothing new asks, and changes nothing.
        let before = desk.clone();
        sync(&mut desk, &mut server, "u1");
        assert_eq!(desk, before);
    }

    #[test]
    fn a_like_and_its_taking_back_go_both_ways() {
        let (mut server, mut phone, mut desk) = (Server::default(), Lib::new(), Lib::new());
        phone.toggle_like(song("aaa"), 1.0);
        sync(&mut phone, &mut server, "u1");
        sync(&mut desk, &mut server, "u1");
        assert!(desk.is_liked("aaa"));
        // Taken back on the phone: gone here.
        assert!(!phone.toggle_like(song("aaa"), 2.0));
        sync(&mut phone, &mut server, "u1");
        assert!(!server.has("like/aaa"));
        sync(&mut desk, &mut server, "u1");
        assert!(!desk.is_liked("aaa"));
        // Liked here: there on the phone.
        assert!(desk.toggle_like(song("bbb"), 3.0));
        sync(&mut desk, &mut server, "u1");
        sync(&mut phone, &mut server, "u1");
        assert!(phone.is_liked("bbb"));
        // Taken back here without a connection, synced later: it does not come back.
        desk.toggle_like(song("bbb"), 4.0);
        sync(&mut desk, &mut server, "u1");
        assert!(!desk.is_liked("bbb") && !server.has("like/bbb"));
        sync(&mut phone, &mut server, "u1");
        assert!(!phone.is_liked("bbb"));
    }

    #[test]
    fn a_stale_write_goes_up_again_and_the_last_writer_wins() {
        let (mut server, mut phone, mut desk) = (Server::default(), Lib::new(), Lib::new());
        let list = phone.create_playlist("p1".into(), "Road", vec![song("a")], 1.0);
        sync(&mut phone, &mut server, "u1");
        sync(&mut desk, &mut server, "u1");
        assert_eq!(desk.playlists["p1"], list);
        // Both change it; the phone syncs first.
        phone.add_to_playlist("p1", song("b"), 2.0);
        sync(&mut phone, &mut server, "u1");
        desk.rename_playlist("p1", "Road trip", 3.0);
        let before = server.requests;
        sync(&mut desk, &mut server, "u1");
        assert_eq!(server.requests - before, 2, "refused once, then taken");
        assert!(!desk.is_dirty());
        sync(&mut phone, &mut server, "u1");
        assert_eq!(phone.playlists["p1"].name, "Road trip");
        assert_eq!(phone.playlists["p1"], desk.playlists["p1"]);
    }

    #[test]
    fn a_change_made_while_a_push_is_on_its_way_still_goes_up() {
        let (mut server, mut desk) = (Server::default(), Lib::new());
        desk.account("u1");
        desk.toggle_like(song("aaa"), 1.0);
        let chunk = desk.pending().remove(0);
        // The answer is on its way; the like is taken back meanwhile.
        desk.toggle_like(song("aaa"), 2.0);
        let (written, conflicts) = server.batch(&chunk);
        assert!(!desk.pushed(&chunk, &written, &conflicts));
        assert!(desk.is_dirty(), "the second change is not forgotten");
        sync(&mut desk, &mut server, "u1");
        assert!(!server.has("like/aaa") && !desk.is_dirty());
        // What the server says of a document that is dirty here does not undo it.
        desk.toggle_like(song("bbb"), 3.0);
        desk.pulled(&[Doc { kind: "like".into(), key: "bbb".into(), body: None, deleted: true, version: 4, seq: 99 }], 99);
        assert!(desk.is_liked("bbb"));
    }

    #[test]
    fn another_account_starts_over_with_what_is_here() {
        let (mut first, mut second, mut desk) = (Server::default(), Server::default(), Lib::new());
        desk.toggle_like(song("aaa"), 1.0);
        desk.create_playlist("p1".into(), " ", Vec::new(), 1.0);
        sync(&mut desk, &mut first, "u1");
        assert!(desk.cursor() > 0);
        sync(&mut desk, &mut second, "u2");
        assert_eq!(second.live(), ["like/aaa", "playlist/p1"]);
        assert_eq!(desk.playlists["p1"].name, "New playlist");
    }

    #[test]
    fn many_changes_go_up_in_requests_the_server_takes() {
        let (mut server, mut desk) = (Server::default(), Lib::new());
        for index in 0..450 {
            desk.toggle_like(song(&format!("song{index:04}")), f64::from(index));
        }
        // (A big playlist, as one imported from Spotify: a request of its own.)
        let many: Vec<Song> = (0..5900).map(|index| song(&format!("big{index:05}"))).collect();
        desk.create_playlist("big".into(), "Big", many, 1.0);
        desk.account("u1");
        let chunks = desk.pending();
        assert!(chunks.len() >= 4, "{}", chunks.len());
        assert!(chunks.iter().all(|chunk| chunk.len() <= BATCH));
        for chunk in &chunks {
            let bytes: usize = chunk.iter().map(|write| write.json().to_string().len()).sum();
            assert!(chunk.len() == 1 || bytes < 800_000, "{bytes}");
        }
        sync(&mut desk, &mut server, "u1");
        assert_eq!(server.live().len(), 451);
        assert!(!desk.is_dirty());
    }

    #[test]
    fn what_the_phone_adds_to_a_document_is_kept() {
        let mut desk = Lib::new();
        let body = json!({ "id": "p9", "name": "From Spotify", "tracks": [{ "id": "a", "title": "A", "artist": "B", "cover": null, "duration": null, "album": "X" }],
            "created": 1765400000000i64, "updated": 1765400000001i64, "source": { "spotify": "37i9" } });
        desk.pulled(&[Doc { kind: "playlist".into(), key: "p9".into(), body: Some(body.clone()), deleted: false, version: 2, seq: 5 }], 5);
        assert_eq!(serde_json::to_value(&desk.playlists["p9"]).unwrap(), body);
        // A document that does not read as what its kind says is left alone.
        desk.pulled(&[Doc { kind: "like".into(), key: "x".into(), body: Some(json!({ "nonsense": true })), deleted: false, version: 1, seq: 6 }], 6);
        assert!(desk.likes.is_empty());
        // It goes up on the version the server said.
        desk.add_to_playlist("p9", song("b"), 9.0);
        assert!(!desk.add_to_playlist("p9", song("b"), 10.0), "a song is in a playlist once");
        let write = desk.pending().remove(0).remove(0);
        assert_eq!(write.if_version, Some(2));
        assert_eq!(write.json()["body"]["source"]["spotify"], "37i9");
        assert_eq!(write.json()["body"]["updated"], 9);
    }

    #[test]
    fn the_library_survives_a_restart_and_a_damaged_file() {
        let path = std::env::temp_dir().join(format!("kq-mylib-{}", std::process::id())).join("kinora-library.json");
        let mut lib = Lib::new();
        lib.toggle_like(song("aaa"), 1.0);
        lib.create_playlist(new_id(1.7e12), "Mine", vec![song("b")], 2.0);
        lib.download_likes = false;
        lib.save(&path);
        let again = Lib::load(&path);
        assert_eq!(again, lib);
        assert!(again.is_dirty() && !again.download_likes);
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Lib::load(&path), Lib::new());
        assert!(Lib::new().download_likes && Lib::new().social);
        assert_ne!(new_id(1.7e12), new_id(1.7e12));
        assert!(new_id(1.7e12).chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn playlists_are_edited_and_listed_last_changed_first() {
        let mut lib = Lib::new();
        lib.create_playlist("one".into(), "One", vec![song("a"), song("b")], 1.0);
        lib.create_playlist("two".into(), "Two", Vec::new(), 2.0);
        assert!(lib.remove_from_playlist("one", "a", 5.0));
        assert!(!lib.remove_from_playlist("one", "zzz", 6.0));
        assert!(!lib.rename_playlist("one", "  ", 7.0) && !lib.rename_playlist("gone", "X", 7.0));
        assert_eq!(lib.listed().iter().map(|playlist| playlist.id.as_str()).collect::<Vec<_>>(), ["one", "two"]);
        assert!(lib.delete_playlist("two") && !lib.delete_playlist("two"));
        assert!(!lib.toggle_like(Song::default(), 1.0), "a song without an id is not liked");
        assert!(lib.likes.is_empty());
    }
}
