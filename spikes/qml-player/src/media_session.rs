//! The system's media controls: MPRIS on Linux (media keys, `playerctl`, the
//! desktop's bar). Follows [`crate::engine::api::Snapshot`] and answers with
//! [`crate::engine::api::Command`]s, so it never touches a deck.
//!
//! One thread owns the D-Bus connection and polls the latest snapshot about
//! every 200 ms to tell listeners what changed. Every property read, though,
//! looks at the snapshot as it is then, so `Position` is always current and a
//! bar never has to wait for the next poll. Without a session bus (or off
//! Linux) it logs once and does nothing.
//!
//! The same pitfalls as the GTK app's `gui/mpris.rs` are kept in mind: one
//! player for the whole app, `Next` and `Previous` go where the buttons go
//! (the engine crossfades), the title and artwork come from the track, and
//! `PropertiesChanged` is sent only for what really changed.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::engine::api::{Command, Phase, Snapshot, TrackView};

/// How often the snapshot is looked at for changes to announce.
const POLL: Duration = Duration::from_millis(200);
/// A position this far from where the playback should be is a seek.
const JUMP_SECONDS: f64 = 0.6;
/// The bus name; the GTK app owns it too when installed and running.
const DEFAULT_NAME: &str = "org.mpris.MediaPlayer2.kinora";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";
const TRACK_PREFIX: &str = "/io/github/y_essine/Kinora/track/";

/// Handle to the MPRIS thread; dropping it releases the bus name.
pub struct MediaSession {
    #[cfg(target_os = "linux")]
    linux: linux::Handle,
}

#[cfg(target_os = "linux")]
impl MediaSession {
    /// Starts following `latest` and answering the media keys with `commands`.
    ///
    /// Returns at once: the bus is joined on the new thread, and when there is
    /// none this logs once and does nothing. `on_raise` and `on_quit` are
    /// called on the D-Bus thread, so they should only hand the request over
    /// to the UI thread.
    pub fn spawn(
        commands: Sender<Command>,
        latest: Arc<Mutex<Snapshot>>,
        on_raise: Box<dyn Fn() + Send + Sync>,
        on_quit: Box<dyn Fn() + Send + Sync>,
    ) -> Result<MediaSession, String> {
        let wanted = std::env::var("KQ_MPRIS_NAME").ok();
        let linux = linux::spawn(None, wanted, commands, latest, on_raise, on_quit)?;
        Ok(MediaSession { linux })
    }

    /// The bus name this player got, once it has one.
    #[allow(dead_code)]
    pub fn bus_name(&self) -> Option<String> {
        self.linux.name()
    }
}

#[cfg(not(target_os = "linux"))]
impl MediaSession {
    /// No media controls on this platform: does nothing.
    pub fn spawn(
        commands: Sender<Command>,
        latest: Arc<Mutex<Snapshot>>,
        on_raise: Box<dyn Fn() + Send + Sync>,
        on_quit: Box<dyn Fn() + Send + Sync>,
    ) -> Result<MediaSession, String> {
        let _ = (commands, latest, on_raise, on_quit);
        Ok(MediaSession {})
    }

    #[allow(dead_code)]
    pub fn bus_name(&self) -> Option<String> {
        None
    }
}

/// A video of Watch mode on the same media controls. While one is shown
/// here, the bar, the media keys and `playerctl` see and steer the video
/// instead of the DJ: there is one player for the whole app, and it is
/// whatever was started last (the screens never let both sound at once).
pub mod video {
    use super::*;

    /// The video as the controls show it.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub struct Now {
        pub id: String,
        pub title: String,
        pub channel: String,
        /// Its picture, a link or a file.
        pub art: String,
        pub position: f64,
        /// 0 when unknown (live).
        pub duration: f64,
        pub playing: bool,
        /// `0.0..=1.0`.
        pub volume: f64,
        /// How fast it plays: the position moves on that much faster between reports.
        pub rate: f64,
        pub can_go_previous: bool,
    }

    type Steer = Box<dyn Fn(Command) + Send + Sync>;
    static HELD: Mutex<Option<(Now, Instant)>> = Mutex::new(None);
    static STEER: Mutex<Option<Steer>> = Mutex::new(None);

    /// The video is this now. Told on every change and now and then while it
    /// plays; in between the position is counted on from the last report.
    pub fn show(now: Now) {
        *lock(&HELD) = Some((now, Instant::now()));
    }

    /// No video has the controls any more: they are the DJ's again.
    pub fn clear() {
        *lock(&HELD) = None;
    }

    /// Who gets the controls' commands while a video is shown. Called on the
    /// D-Bus thread: it should only hand them over to the UI thread.
    pub fn steer_with(steer: impl Fn(Command) + Send + Sync + 'static) {
        *lock(&STEER) = Some(Box::new(steer));
    }

    pub(super) fn view_at(held: &(Now, Instant), at: Instant) -> View {
        let (now, since) = held;
        let mut position = now.position;
        if now.playing {
            position += at.saturating_duration_since(*since).as_secs_f64() * if now.rate > 0.0 { now.rate } else { 1.0 };
        }
        if now.duration > 0.0 {
            position = position.min(now.duration);
        }
        View {
            track: Some(TrackView {
                id: now.id.clone(),
                title: now.title.clone(),
                artist: now.channel.clone(),
                cover: Some(now.art.clone()).filter(|art| !art.is_empty()),
                duration: Some(now.duration).filter(|d| *d > 0.0),
            }),
            position: if position.is_finite() { position.max(0.0) } else { 0.0 },
            duration: Some(now.duration).filter(|d| *d > 0.0),
            status: if now.playing { Status::Playing } else { Status::Paused },
            volume: if now.volume.is_finite() { now.volume.clamp(0.0, 1.0) } else { 1.0 },
            can_go_previous: now.can_go_previous,
        }
    }

    /// What the controls show, when a video has them.
    pub(super) fn view() -> Option<View> {
        lock(&HELD).as_ref().map(|held| view_at(held, Instant::now()))
    }

    /// Hands a command to the video when it has the controls; `false`: it is the DJ's.
    pub(super) fn take(command: &Command) -> bool {
        if lock(&HELD).is_none() {
            return false;
        }
        if let Some(steer) = lock(&STEER).as_ref() {
            steer(command.clone());
        }
        true
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------
// Pure logic: no D-Bus, so it is tested without a bus.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Playing,
    Paused,
    Stopped,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::Playing => "Playing",
            Status::Paused => "Paused",
            Status::Stopped => "Stopped",
        }
    }
}

/// What a media bar should show for a [`Snapshot`].
#[derive(Debug, Clone, PartialEq)]
struct View {
    /// The track to show: the incoming one once a mix is past halfway.
    track: Option<TrackView>,
    /// Where `track` is, in seconds.
    position: f64,
    duration: Option<f64>,
    status: Status,
    /// The overall volume, `0.0..=1.0`.
    volume: f64,
    can_go_previous: bool,
}

impl View {
    fn of(snapshot: &Snapshot) -> View {
        // Past halfway, the incoming track is the one being heard. It stays
        // shown after the engine swaps decks (it is then `current`), so the
        // title does not flicker back and forth around the swap.
        let incoming = match (&snapshot.incoming, snapshot.phase) {
            (Some(track), Phase::Mixing) if snapshot.mix > 0.5 => Some(track),
            _ => None,
        };
        let (track, position, duration) = match incoming {
            Some(track) => {
                // The incoming deck's position is not in the snapshot: its
                // time since the fade began is the progress of the fade.
                let heard = (snapshot.mix * snapshot.crossfade).max(0.0);
                (Some(track.clone()), heard, track.duration)
            }
            None => (
                snapshot.current.clone(),
                snapshot.position,
                snapshot
                    .duration
                    .or(snapshot.current.as_ref().and_then(|t| t.duration)),
            ),
        };
        let position = if position.is_finite() {
            position.max(0.0)
        } else {
            0.0
        };
        let status = match snapshot.phase {
            Phase::Playing | Phase::Mixing => Status::Playing,
            Phase::Paused => Status::Paused,
            Phase::Starting if track.is_some() => Status::Paused,
            Phase::Starting | Phase::Idle | Phase::Error => Status::Stopped,
        };
        let volume = if snapshot.master.is_finite() {
            snapshot.master.clamp(0.0, 1.0)
        } else {
            1.0
        };
        View {
            track,
            position,
            duration,
            status,
            volume,
            can_go_previous: snapshot.can_go_back,
        }
    }

    fn has_track(&self) -> bool {
        self.track.is_some()
    }

    fn position_us(&self) -> i64 {
        seconds_to_us(self.position)
    }

    fn trackid(&self) -> String {
        match &self.track {
            Some(track) => track_path(&track.id),
            None => NO_TRACK.to_owned(),
        }
    }

    fn meta(&self) -> Meta {
        Meta::of(self.track.as_ref(), self.duration)
    }
}

fn seconds_to_us(seconds: f64) -> i64 {
    if seconds.is_finite() {
        (seconds * 1e6).round() as i64
    } else {
        0
    }
}

/// A D-Bus object path for a video id. Object path elements allow only
/// `[A-Za-z0-9_]` while ids hold `-` and `_`, so every other byte (and `_`
/// itself, to keep it one-to-one) becomes `_` and two hex digits.
fn track_path(id: &str) -> String {
    let mut path = String::from(TRACK_PREFIX);
    path.push('v');
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() {
            path.push(byte as char);
        } else {
            path.push_str(&format!("_{byte:02x}"));
        }
    }
    path
}

/// The watch page of a video; the id is percent-encoded to be safe in a URL.
fn watch_url(id: &str) -> String {
    let mut url = String::from("https://www.youtube.com/watch?v=");
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            url.push(byte as char);
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// The `Metadata` property, before it becomes a D-Bus dictionary.
#[derive(Debug, Clone, PartialEq)]
struct Meta {
    trackid: String,
    length_us: Option<i64>,
    title: Option<String>,
    artists: Vec<String>,
    art_url: Option<String>,
    url: Option<String>,
}

impl Meta {
    fn of(track: Option<&TrackView>, duration: Option<f64>) -> Meta {
        let Some(track) = track else {
            return Meta {
                trackid: NO_TRACK.to_owned(),
                length_us: None,
                title: None,
                artists: Vec::new(),
                art_url: None,
                url: None,
            };
        };
        let non_empty = |text: &str| (!text.trim().is_empty()).then(|| text.to_owned());
        Meta {
            trackid: track_path(&track.id),
            length_us: duration
                .or(track.duration)
                .filter(|d| d.is_finite() && *d > 0.0)
                .map(seconds_to_us)
                .filter(|us| *us > 0),
            title: Some(track.title.clone()),
            artists: non_empty(&track.artist).into_iter().collect(),
            art_url: track.cover.as_deref().and_then(non_empty),
            url: non_empty(&track.id).map(|id| watch_url(&id)),
        }
    }
}

/// The properties announced with `PropertiesChanged` (never `Position`).
#[derive(Debug, Clone, PartialEq)]
struct Props {
    status: Status,
    meta: Meta,
    /// Thousandths, so a fade of the volume does not flood the bus.
    volume_milli: i64,
    can_go_next: bool,
    can_go_previous: bool,
    can_play: bool,
    can_pause: bool,
    can_seek: bool,
}

impl Props {
    fn of(view: &View) -> Props {
        Props {
            status: view.status,
            meta: view.meta(),
            volume_milli: (view.volume * 1000.0).round() as i64,
            can_go_next: view.has_track(),
            can_go_previous: view.can_go_previous,
            can_play: view.has_track(),
            can_pause: view.has_track(),
            can_seek: view.has_track(),
        }
    }

    /// The names of the properties that differ from `old`.
    fn changed_since(&self, old: &Props) -> Vec<&'static str> {
        let mut names = Vec::new();
        let mut check = |changed: bool, name: &'static str| {
            if changed {
                names.push(name)
            }
        };
        check(self.status != old.status, "PlaybackStatus");
        check(self.meta != old.meta, "Metadata");
        check(self.volume_milli != old.volume_milli, "Volume");
        check(self.can_go_next != old.can_go_next, "CanGoNext");
        check(self.can_go_previous != old.can_go_previous, "CanGoPrevious");
        check(self.can_play != old.can_play, "CanPlay");
        check(self.can_pause != old.can_pause, "CanPause");
        check(self.can_seek != old.can_seek, "CanSeek");
        names
    }
}

/// Whether a position at `now` is further from the previous one than playing
/// since then explains.
fn is_jump(previous: f64, was_playing: bool, elapsed: Duration, now: f64) -> bool {
    let expected = if was_playing {
        previous + elapsed.as_secs_f64()
    } else {
        previous
    };
    (now - expected).abs() > JUMP_SECONDS
}

struct Seen {
    trackid: String,
    position: f64,
    playing: bool,
    at: Instant,
}

/// Finds the moments `Seeked` is for: the user seeking, or the track changing.
#[derive(Default)]
struct SeekWatch {
    last: Option<Seen>,
}

impl SeekWatch {
    /// Looks at the view at `now`; gives the position to announce, in µs.
    fn observe(&mut self, view: &View, now: Instant) -> Option<i64> {
        let trackid = view.trackid();
        let seen = Seen {
            trackid,
            position: view.position,
            playing: view.status == Status::Playing,
            at: now,
        };
        let announce = match &self.last {
            // Nothing to compare with yet; clients read `Position` on start.
            None => false,
            Some(last) if last.trackid != seen.trackid => view.has_track(),
            Some(last) => {
                view.has_track()
                    && is_jump(
                        last.position,
                        last.playing,
                        now.saturating_duration_since(last.at),
                        seen.position,
                    )
            }
        };
        self.last = Some(seen);
        announce.then(|| view.position_us())
    }
}

/// The names to try on the bus, the wanted one first.
fn name_candidates(wanted: Option<&str>, pid: u32) -> [String; 2] {
    let base = wanted.filter(|n| !n.is_empty()).unwrap_or(DEFAULT_NAME);
    [base.to_owned(), format!("{base}.instance{pid}")]
}

/// What `Seek` asks of the engine for a relative `offset_us` from `view`.
fn seek_command(view: &View, offset_us: i64) -> Option<Command> {
    if !view.has_track() {
        return None;
    }
    let target = view.position + offset_us as f64 / 1e6;
    match view.duration {
        // Seeking past the end skips to the next track (MPRIS says so).
        Some(duration) if target >= duration && offset_us > 0 => Some(Command::Next),
        _ => Some(Command::Seek(target.max(0.0))),
    }
}

/// What `SetPosition` asks of the engine; `None` for a stale track id or a
/// position outside the track.
fn set_position_command(view: &View, trackid: &str, position_us: i64) -> Option<Command> {
    if !view.has_track() || trackid != view.trackid() || position_us < 0 {
        return None;
    }
    let seconds = position_us as f64 / 1e6;
    match view.duration {
        Some(duration) if seconds > duration => None,
        _ => Some(Command::Seek(seconds)),
    }
}

// ---------------------------------------------------------------------------
// D-Bus.
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread::{self, JoinHandle, Thread};

    use zbus::blocking::{Connection, connection::Builder};
    use zbus::fdo::{RequestNameFlags, RequestNameReply};
    use zbus::zvariant::{Array, ObjectPath, OwnedValue, Value};

    use super::*;

    const PATH: &str = "/org/mpris/MediaPlayer2";
    const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

    /// What the D-Bus objects need, shared by both of them.
    struct Shared {
        commands: Sender<Command>,
        latest: Arc<Mutex<Snapshot>>,
        on_raise: Box<dyn Fn() + Send + Sync>,
        on_quit: Box<dyn Fn() + Send + Sync>,
    }

    impl Shared {
        fn view(&self) -> View {
            // A video of Watch mode has the controls while it is shown.
            video::view().unwrap_or_else(|| View::of(&lock(&self.latest)))
        }

        fn send(&self, command: Command) {
            if video::take(&command) {
                return;
            }
            // The engine may be gone already, on quit: nothing to do then.
            let _ = self.commands.send(command);
        }
    }

    struct Root(Arc<Shared>);

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl Root {
        fn raise(&self) {
            (self.0.on_raise)();
        }

        fn quit(&self) {
            (self.0.on_quit)();
        }

        #[zbus(property)]
        fn can_quit(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn can_raise(&self) -> bool {
            true
        }

        #[zbus(property)]
        fn has_track_list(&self) -> bool {
            false
        }

        #[zbus(property)]
        fn identity(&self) -> String {
            "Kinora".to_owned()
        }

        #[zbus(property)]
        fn desktop_entry(&self) -> String {
            "io.github.y_essine.Kinora".to_owned()
        }

        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<String> {
            Vec::new()
        }

        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<String> {
            Vec::new()
        }
    }

    struct Player(Arc<Shared>);

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Player {
        fn next(&self) {
            self.0.send(Command::Next);
        }

        fn previous(&self) {
            self.0.send(Command::Previous);
        }

        fn pause(&self) {
            self.0.send(Command::Pause);
        }

        fn play_pause(&self) {
            self.0.send(Command::TogglePlay);
        }

        /// There is no "stopped but loaded" in the engine: it pauses.
        fn stop(&self) {
            self.0.send(Command::Pause);
        }

        fn play(&self) {
            self.0.send(Command::Play);
        }

        fn seek(&self, offset: i64) {
            if let Some(command) = seek_command(&self.0.view(), offset) {
                self.0.send(command);
            }
        }

        fn set_position(&self, track_id: ObjectPath<'_>, position: i64) {
            if let Some(command) = set_position_command(&self.0.view(), track_id.as_str(), position)
            {
                self.0.send(command);
            }
        }

        fn open_uri(&self, _uri: String) {}

        #[zbus(signal)]
        async fn seeked(
            emitter: &zbus::object_server::SignalEmitter<'_>,
            position: i64,
        ) -> zbus::Result<()>;

        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.0.view().status.as_str().to_owned()
        }

        #[zbus(property(emits_changed_signal = "false"))]
        fn rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn set_rate(&self, _rate: f64) {}

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            metadata_dict(&self.0.view().meta())
        }

        /// The poller announces volume changes once the engine has applied
        /// them, so the value in the signal is never the old one.
        #[zbus(property(emits_changed_signal = "false"))]
        fn volume(&self) -> f64 {
            self.0.view().volume
        }

        #[zbus(property)]
        fn set_volume(&self, volume: f64) {
            if volume.is_finite() {
                self.0.send(Command::SetMaster(volume.clamp(0.0, 1.0)));
            }
        }

        /// Always read live, as the spec says it must not be cached.
        #[zbus(property(emits_changed_signal = "false"))]
        fn position(&self) -> i64 {
            self.0.view().position_us()
        }

        #[zbus(property)]
        fn minimum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn maximum_rate(&self) -> f64 {
            1.0
        }

        #[zbus(property)]
        fn can_go_next(&self) -> bool {
            self.0.view().has_track()
        }

        #[zbus(property)]
        fn can_go_previous(&self) -> bool {
            self.0.view().can_go_previous
        }

        #[zbus(property)]
        fn can_play(&self) -> bool {
            self.0.view().has_track()
        }

        #[zbus(property)]
        fn can_pause(&self) -> bool {
            self.0.view().has_track()
        }

        #[zbus(property)]
        fn can_seek(&self) -> bool {
            self.0.view().has_track()
        }

        #[zbus(property)]
        fn can_control(&self) -> bool {
            true
        }
    }

    fn own(value: impl Into<Value<'static>>) -> OwnedValue {
        OwnedValue::try_from(value.into()).expect("A value without file descriptors")
    }

    fn metadata_dict(meta: &Meta) -> HashMap<String, OwnedValue> {
        let mut dict = HashMap::new();
        if let Ok(path) = ObjectPath::try_from(meta.trackid.clone()) {
            dict.insert("mpris:trackid".to_owned(), own(path));
        }
        if let Some(us) = meta.length_us {
            dict.insert("mpris:length".to_owned(), own(us));
        }
        if let Some(title) = &meta.title {
            dict.insert("xesam:title".to_owned(), own(title.clone()));
        }
        if meta.title.is_some() {
            let artists: Vec<Value<'static>> =
                meta.artists.iter().cloned().map(Value::from).collect();
            let mut array = Array::new(&zbus::zvariant::signature::Signature::Str);
            for artist in artists {
                let _ = array.append(artist);
            }
            dict.insert("xesam:artist".to_owned(), own(Value::Array(array)));
        }
        if let Some(art) = &meta.art_url {
            dict.insert("mpris:artUrl".to_owned(), own(art.clone()));
        }
        if let Some(url) = &meta.url {
            dict.insert("xesam:url".to_owned(), own(url.clone()));
        }
        dict
    }

    /// The value of the property `name` as `Props` holds it.
    fn property_value(name: &str, props: &Props, view: &View) -> Option<Value<'static>> {
        Some(match name {
            "PlaybackStatus" => Value::from(props.status.as_str()),
            "Metadata" => Value::from(
                metadata_dict(&props.meta)
                    .into_iter()
                    .map(|(k, v)| (k, Value::from(v)))
                    .collect::<HashMap<_, _>>(),
            ),
            "Volume" => Value::from(view.volume),
            "CanGoNext" => Value::from(props.can_go_next),
            "CanGoPrevious" => Value::from(props.can_go_previous),
            "CanPlay" => Value::from(props.can_play),
            "CanPause" => Value::from(props.can_pause),
            "CanSeek" => Value::from(props.can_seek),
            _ => return None,
        })
    }

    pub(super) struct Handle {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
        waker: Thread,
        name: Arc<Mutex<Option<String>>>,
    }

    impl Handle {
        pub(super) fn name(&self) -> Option<String> {
            lock(&self.name).clone()
        }
    }

    impl Drop for Handle {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            self.waker.unpark();
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// `address`: a bus to join instead of the session bus (the tests use a
    /// private one); `wanted`: the bus name to try first.
    pub(super) fn spawn(
        address: Option<String>,
        wanted: Option<String>,
        commands: Sender<Command>,
        latest: Arc<Mutex<Snapshot>>,
        on_raise: Box<dyn Fn() + Send + Sync>,
        on_quit: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Handle, String> {
        let shared = Arc::new(Shared {
            commands,
            latest,
            on_raise,
            on_quit,
        });
        let stop = Arc::new(AtomicBool::new(false));
        let name = Arc::new(Mutex::new(None));
        let thread = {
            let (stop, name) = (stop.clone(), name.clone());
            thread::Builder::new()
                .name("kinora-mpris".into())
                .spawn(move || run(address, wanted, shared, stop, name))
                .map_err(|e| format!("MPRIS: could not start its thread: {e}"))?
        };
        Ok(Handle {
            stop,
            waker: thread.thread().clone(),
            thread: Some(thread),
            name,
        })
    }

    fn connect(address: Option<&str>, shared: &Arc<Shared>) -> zbus::Result<Connection> {
        let builder = match address {
            Some(address) => Builder::address(address)?,
            None => Builder::session()?,
        };
        builder
            .serve_at(PATH, Root(shared.clone()))?
            .serve_at(PATH, Player(shared.clone()))?
            .build()
    }

    /// Takes the wanted name, or the one with this process' id when another
    /// player (the installed GTK Kinora) has it. Never takes a name over.
    fn claim_name(connection: &Connection, wanted: Option<&str>) -> Result<String, String> {
        let mut last = String::new();
        for name in name_candidates(wanted, std::process::id()) {
            match connection
                .request_name_with_flags(name.as_str(), RequestNameFlags::DoNotQueue.into())
            {
                Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
                    return Ok(name);
                }
                Ok(_) | Err(zbus::Error::NameTaken) => last = format!("{name} is taken"),
                Err(e) => return Err(format!("{name}: {e}")),
            }
        }
        Err(last)
    }

    fn run(
        address: Option<String>,
        wanted: Option<String>,
        shared: Arc<Shared>,
        stop: Arc<AtomicBool>,
        name: Arc<Mutex<Option<String>>>,
    ) {
        let connection = match connect(address.as_deref(), &shared) {
            Ok(connection) => connection,
            Err(e) => return eprintln!("MPRIS: no session bus, media controls are off ({e})"),
        };
        match claim_name(&connection, wanted.as_deref()) {
            Ok(claimed) => {
                eprintln!("MPRIS: {claimed}");
                *lock(&name) = Some(claimed);
            }
            Err(e) => {
                return eprintln!("MPRIS: could not own a bus name, media controls are off ({e})");
            }
        }

        let mut props = Props::of(&shared.view());
        let mut watch = SeekWatch::default();
        watch.observe(&shared.view(), Instant::now());
        let mut warned = false;
        while !stop.load(Ordering::SeqCst) {
            thread::park_timeout(POLL);
            if stop.load(Ordering::SeqCst) {
                break;
            }
            // One look at the snapshot for everything, so the announcements
            // agree with each other.
            let view = shared.view();
            let now = Instant::now();
            let mut result = Ok(());

            let next = Props::of(&view);
            let changed = next.changed_since(&props);
            if !changed.is_empty() {
                result = result.and(emit_changed(&connection, &changed, &next, &view));
                props = next;
            }
            if let Some(position) = watch.observe(&view, now) {
                result = result.and(connection.emit_signal(
                    None::<&str>,
                    PATH,
                    PLAYER,
                    "Seeked",
                    &position,
                ));
            }
            if let Err(e) = result
                && !std::mem::replace(&mut warned, true)
            {
                eprintln!("MPRIS: could not send a signal ({e})");
            }
        }
    }

    fn emit_changed(
        connection: &Connection,
        names: &[&'static str],
        props: &Props,
        view: &View,
    ) -> zbus::Result<()> {
        let changed: HashMap<&str, Value<'static>> = names
            .iter()
            .filter_map(|name| Some((*name, property_value(name, props, view)?)))
            .collect();
        connection.emit_signal(
            None::<&str>,
            PATH,
            "org.freedesktop.DBus.Properties",
            "PropertiesChanged",
            &(PLAYER, changed, Vec::<&str>::new()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, title: &str, duration: Option<f64>) -> TrackView {
        TrackView {
            id: id.into(),
            title: title.into(),
            artist: "Some Artist".into(),
            cover: Some("https://i.ytimg.com/vi/x/hq.jpg".into()),
            duration,
        }
    }

    fn playing(id: &str, position: f64) -> Snapshot {
        Snapshot {
            phase: Phase::Playing,
            current: Some(track(id, "Song", Some(200.0))),
            position,
            duration: Some(200.0),
            master: 0.8,
            crossfade: 8.0,
            fade_bars: 4,
            ..Default::default()
        }
    }

    fn valid_path(path: &str) -> bool {
        path.starts_with('/')
            && !path.ends_with('/')
            && !path.contains("//")
            && path
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '/')
    }

    #[test]
    fn a_video_shows_as_a_track_and_its_position_moves_on_between_reports() {
        let now = video::Now {
            id: "dQw4w9WgXcQ".into(),
            title: "A video".into(),
            channel: "A channel".into(),
            art: String::new(),
            position: 10.0,
            duration: 60.0,
            playing: true,
            volume: 0.5,
            rate: 2.0,
            can_go_previous: false,
        };
        let told = Instant::now();
        let view = video::view_at(&(now.clone(), told), told + Duration::from_secs(5));
        assert_eq!(view.status, Status::Playing);
        assert!((view.position - 20.0).abs() < 1e-9);
        let meta = view.meta();
        assert_eq!((meta.title.as_deref(), meta.artists.first().map(String::as_str)), (Some("A video"), Some("A channel")));
        assert_eq!(meta.art_url, None);
        // Never past its end; paused, it stays where it was reported.
        assert_eq!(video::view_at(&(now.clone(), told), told + Duration::from_secs(500)).position, 60.0);
        let paused = video::Now { playing: false, ..now };
        let view = video::view_at(&(paused, told), told + Duration::from_secs(5));
        assert_eq!((view.status, view.position), (Status::Paused, 10.0));
    }

    #[test]
    fn trackid_is_a_valid_object_path_for_any_id() {
        for id in [
            "dQw4w9WgXcQ",
            "a-b_c",
            "-leading",
            "_x_",
            "9",
            "",
            "é/ü ?",
            "a.b",
        ] {
            let path = track_path(id);
            assert!(valid_path(&path), "{id:?} gave {path:?}");
            assert!(path.starts_with(TRACK_PREFIX));
        }
        assert_eq!(
            track_path("dQw4w9WgXcQ"),
            format!("{TRACK_PREFIX}vdQw4w9WgXcQ")
        );
        assert_eq!(track_path("a-b_c"), format!("{TRACK_PREFIX}va_2db_5fc"));
    }

    #[test]
    fn trackid_encoding_is_one_to_one() {
        let ids = ["a-b", "a_b", "a_2db", "a-b_", "ab", "a b", "a%b", "é", ""];
        let paths: Vec<_> = ids.iter().map(|id| track_path(id)).collect();
        for (i, a) in paths.iter().enumerate() {
            for (j, b) in paths.iter().enumerate() {
                assert_eq!(i == j, a == b, "{:?} vs {:?}", ids[i], ids[j]);
            }
        }
    }

    #[test]
    fn metadata_of_a_track() {
        let meta = Meta::of(Some(&track("abc-_1", "Title", Some(200.5))), None);
        assert_eq!(meta.trackid, track_path("abc-_1"));
        assert_eq!(meta.length_us, Some(200_500_000));
        assert_eq!(meta.title.as_deref(), Some("Title"));
        assert_eq!(meta.artists, vec!["Some Artist".to_owned()]);
        assert_eq!(
            meta.art_url.as_deref(),
            Some("https://i.ytimg.com/vi/x/hq.jpg")
        );
        assert_eq!(
            meta.url.as_deref(),
            Some("https://www.youtube.com/watch?v=abc-_1")
        );
    }

    #[test]
    fn metadata_leaves_out_what_is_unknown() {
        let mut bare = track("id", "T", None);
        bare.artist = "  ".into();
        bare.cover = None;
        let meta = Meta::of(Some(&bare), None);
        assert_eq!(meta.length_us, None);
        assert!(meta.artists.is_empty());
        assert_eq!(meta.art_url, None);
        // The snapshot's duration fills in a length the track lacks.
        assert_eq!(
            Meta::of(Some(&bare), Some(10.0)).length_us,
            Some(10_000_000)
        );
        // A zero or broken length is not announced.
        assert_eq!(Meta::of(Some(&bare), Some(0.0)).length_us, None);
        assert_eq!(Meta::of(Some(&bare), Some(f64::NAN)).length_us, None);
    }

    #[test]
    fn metadata_without_a_track_is_only_the_no_track_id() {
        let meta = Meta::of(None, Some(5.0));
        assert_eq!(meta.trackid, NO_TRACK);
        assert_eq!(meta.title, None);
        assert_eq!(meta.length_us, None);
        assert_eq!(meta.url, None);
    }

    #[test]
    fn watch_url_escapes_the_id() {
        assert_eq!(watch_url("a-b_c"), "https://www.youtube.com/watch?v=a-b_c");
        assert_eq!(watch_url("a&b"), "https://www.youtube.com/watch?v=a%26b");
    }

    #[test]
    fn status_follows_the_phase() {
        let status = |phase, with_track: bool| {
            let mut s = playing("a", 1.0);
            s.phase = phase;
            if !with_track {
                s.current = None;
            }
            View::of(&s).status
        };
        assert_eq!(status(Phase::Playing, true), Status::Playing);
        assert_eq!(status(Phase::Mixing, true), Status::Playing);
        assert_eq!(status(Phase::Paused, true), Status::Paused);
        assert_eq!(status(Phase::Starting, true), Status::Paused);
        assert_eq!(status(Phase::Starting, false), Status::Stopped);
        assert_eq!(status(Phase::Idle, false), Status::Stopped);
        assert_eq!(status(Phase::Error, true), Status::Stopped);
    }

    #[test]
    fn view_clamps_volume_and_position() {
        let mut s = playing("a", -3.0);
        s.master = 7.0;
        let view = View::of(&s);
        assert_eq!(view.volume, 1.0);
        assert_eq!(view.position, 0.0);
        s.master = f64::NAN;
        s.position = f64::NAN;
        let view = View::of(&s);
        assert_eq!(view.volume, 1.0);
        assert_eq!(view.position_us(), 0);
    }

    fn mixing(mix: f64) -> Snapshot {
        let mut s = playing("out", 190.0);
        s.phase = Phase::Mixing;
        s.incoming = Some(track("in", "Next song", Some(180.0)));
        s.mix = mix;
        s
    }

    #[test]
    fn mix_switches_to_the_incoming_track_after_halfway() {
        let before = View::of(&mixing(0.5));
        assert_eq!(before.track.as_ref().map(|t| t.id.as_str()), Some("out"));
        assert_eq!(before.position, 190.0);
        let after = View::of(&mixing(0.6));
        assert_eq!(after.track.as_ref().map(|t| t.id.as_str()), Some("in"));
        assert_eq!(after.duration, Some(180.0));
        // 60 % of an 8 s fade.
        assert!((after.position - 4.8).abs() < 1e-9);
        assert_eq!(after.status, Status::Playing);
    }

    #[test]
    fn metadata_is_stable_when_the_engine_swaps_decks() {
        let mut changes = 0;
        let mut last = Props::of(&View::of(&mixing(0.55)));
        // Mixing to the end, then the swap: the incoming track becomes the
        // current one and the phase goes back to Playing.
        let mut steps: Vec<Snapshot> = [0.7, 0.9, 1.0].into_iter().map(mixing).collect();
        let mut swapped = playing("in", 6.5);
        swapped.duration = Some(180.0);
        swapped.current = Some(track("in", "Next song", Some(180.0)));
        steps.push(swapped.clone());
        swapped.position = 6.7;
        steps.push(swapped);
        for step in steps {
            let props = Props::of(&View::of(&step));
            if !props.changed_since(&last).is_empty() {
                changes += 1;
            }
            last = props;
        }
        assert_eq!(changes, 0, "the metadata flickered");
    }

    #[test]
    fn props_report_only_what_changed() {
        let base = Props::of(&View::of(&playing("a", 10.0)));
        // Progress alone changes nothing announced (Position never is).
        assert!(
            Props::of(&View::of(&playing("a", 99.0)))
                .changed_since(&base)
                .is_empty()
        );
        let mut paused = playing("a", 10.0);
        paused.phase = Phase::Paused;
        assert_eq!(
            Props::of(&View::of(&paused)).changed_since(&base),
            ["PlaybackStatus"]
        );
        assert_eq!(
            Props::of(&View::of(&playing("b", 10.0))).changed_since(&base),
            ["Metadata"]
        );
        let mut s = playing("a", 10.0);
        s.master = 0.3;
        s.can_go_back = true;
        assert_eq!(
            Props::of(&View::of(&s)).changed_since(&base),
            ["Volume", "CanGoPrevious"]
        );
        // Volume noise below a thousandth is not announced.
        let mut s = playing("a", 10.0);
        s.master = 0.8004;
        assert!(Props::of(&View::of(&s)).changed_since(&base).is_empty());
        // The first track appearing.
        let idle = Props::of(&View::of(&Snapshot::default()));
        assert_eq!(
            base.changed_since(&idle),
            [
                "PlaybackStatus",
                "Metadata",
                "Volume",
                "CanGoNext",
                "CanPlay",
                "CanPause",
                "CanSeek"
            ]
        );
    }

    #[test]
    fn jump_detection() {
        let secs = Duration::from_secs_f64;
        // Playing normally, with some scheduling noise.
        assert!(!is_jump(10.0, true, secs(0.2), 10.2));
        assert!(!is_jump(10.0, true, secs(0.2), 10.45));
        assert!(!is_jump(10.0, true, secs(1.0), 10.7));
        // Paused: the position holds.
        assert!(!is_jump(10.0, false, secs(0.2), 10.0));
        assert!(is_jump(10.0, false, secs(0.2), 11.0));
        // Seeks, forward and back.
        assert!(is_jump(10.0, true, secs(0.2), 60.0));
        assert!(is_jump(10.0, true, secs(0.2), 2.0));
        // A late poll is not a jump.
        assert!(!is_jump(10.0, true, secs(5.0), 15.1));
    }

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn seek_watch_announces_seeks_and_track_changes_only() {
        let base = Instant::now();
        let mut watch = SeekWatch::default();
        let view = |id, position| View::of(&playing(id, position));
        // Nothing before the first look, nor while playing along.
        assert_eq!(watch.observe(&view("a", 10.0), at(base, 0)), None);
        assert_eq!(watch.observe(&view("a", 10.2), at(base, 200)), None);
        assert_eq!(watch.observe(&view("a", 10.41), at(base, 400)), None);
        // The user seeks.
        assert_eq!(
            watch.observe(&view("a", 120.0), at(base, 600)),
            Some(120_000_000)
        );
        // And playback goes on from there.
        assert_eq!(watch.observe(&view("a", 120.2), at(base, 800)), None);
        // A new track starts.
        assert_eq!(
            watch.observe(&view("b", 0.1), at(base, 1000)),
            Some(100_000)
        );
        assert_eq!(watch.observe(&view("b", 0.3), at(base, 1200)), None);
        // Pausing and resuming where it was is not a jump.
        let mut paused = playing("b", 0.3);
        paused.phase = Phase::Paused;
        assert_eq!(watch.observe(&View::of(&paused), at(base, 1400)), None);
        assert_eq!(watch.observe(&View::of(&paused), at(base, 3400)), None);
        assert_eq!(watch.observe(&view("b", 0.4), at(base, 3600)), None);
        // Nothing playing any more: nothing to announce.
        assert_eq!(
            watch.observe(&View::of(&Snapshot::default()), at(base, 3800)),
            None
        );
        // A track after nothing is a track change.
        assert_eq!(watch.observe(&view("c", 0.0), at(base, 4000)), Some(0));
    }

    #[test]
    fn seek_watch_is_quiet_through_a_crossfade_swap() {
        let base = Instant::now();
        let mut watch = SeekWatch::default();
        let mut ms = 0;
        let mut step = |snapshot: Snapshot| {
            ms += 200;
            watch.observe(&View::of(&snapshot), at(base, ms))
        };
        let mut out = playing("out", 190.0);
        out.phase = Phase::Mixing;
        out.incoming = Some(track("in", "In", Some(180.0)));
        out.mix = 0.4;
        assert_eq!(step(out.clone()), None);
        out.position = 190.2;
        out.mix = 0.45;
        assert_eq!(step(out.clone()), None);
        // Halfway: the shown track changes, which is announced once.
        out.position = 190.4;
        out.mix = 0.6;
        assert!(step(out.clone()).is_some());
        out.position = 190.6;
        out.mix = 0.65;
        assert_eq!(step(out), None);
        // The swap, with the incoming track now at about where we showed it
        // (0.65 of 8 s is 5.2 s).
        let mut swapped = playing("in", 5.3);
        swapped.current = Some(track("in", "In", Some(180.0)));
        assert_eq!(step(swapped.clone()), None);
        swapped.position = 5.5;
        assert_eq!(step(swapped), None);
    }

    #[test]
    fn bus_names() {
        let [first, second] = name_candidates(None, 42);
        assert_eq!(first, "org.mpris.MediaPlayer2.kinora");
        assert_eq!(second, "org.mpris.MediaPlayer2.kinora.instance42");
        let [first, second] = name_candidates(Some("org.mpris.MediaPlayer2.test"), 7);
        assert_eq!(first, "org.mpris.MediaPlayer2.test");
        assert_eq!(second, "org.mpris.MediaPlayer2.test.instance7");
        assert_eq!(
            name_candidates(Some(""), 1)[0],
            "org.mpris.MediaPlayer2.kinora"
        );
    }

    #[test]
    fn seek_is_relative_to_the_position() {
        let view = View::of(&playing("a", 30.0));
        assert_eq!(seek_command(&view, 10_000_000), Some(Command::Seek(40.0)));
        assert_eq!(seek_command(&view, -5_000_000), Some(Command::Seek(25.0)));
        // Before the start: the start. Past the end: the next track.
        assert_eq!(seek_command(&view, -60_000_000), Some(Command::Seek(0.0)));
        assert_eq!(seek_command(&view, 500_000_000), Some(Command::Next));
        assert_eq!(
            seek_command(&View::of(&Snapshot::default()), 1_000_000),
            None
        );
    }

    #[test]
    fn set_position_ignores_a_stale_track() {
        let view = View::of(&playing("a", 30.0));
        let id = track_path("a");
        assert_eq!(
            set_position_command(&view, &id, 90_000_000),
            Some(Command::Seek(90.0))
        );
        assert_eq!(
            set_position_command(&view, &track_path("old"), 90_000_000),
            None
        );
        assert_eq!(set_position_command(&view, NO_TRACK, 1), None);
        assert_eq!(set_position_command(&view, &id, -1), None);
        assert_eq!(set_position_command(&view, &id, 900_000_000), None);
    }
}

/// The real thing on a private bus, with the real `playerctl`. Never the
/// user's session bus: it starts its own `dbus-daemon`, hands the address to
/// `playerctl` and to the player explicitly, and skips when either program
/// is missing.
#[cfg(all(test, target_os = "linux"))]
mod bus_tests {
    use std::collections::HashMap;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command as Process, Stdio};
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;
    use std::time::{Duration, Instant};

    use zbus::blocking::{Connection, MessageIterator, connection::Builder};
    use zbus::zvariant::{ObjectPath, OwnedValue};

    use super::*;

    const NAME: &str = "org.mpris.MediaPlayer2.kqtest";
    const SHORT: &str = "kqtest";
    const CONFIG: &str = r#"<busconfig>
  <type>session</type>
  <listen>unix:tmpdir=/tmp</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#;

    fn have(program: &str) -> bool {
        Process::new(program)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
    }

    /// A `dbus-daemon` of our own (an abstract socket, so nothing on disk but
    /// its config), killed on drop (only this child).
    struct PrivateBus {
        child: Child,
        address: String,
        _dir: std::path::PathBuf,
    }

    impl PrivateBus {
        fn start() -> PrivateBus {
            let dir = std::env::temp_dir().join(format!("kq-mpris-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let config = dir.join("bus.conf");
            std::fs::write(&config, CONFIG).unwrap();
            let mut child = Process::new("dbus-daemon")
                .arg(format!("--config-file={}", config.display()))
                .args(["--nofork", "--print-address=1"])
                .stdout(Stdio::piped())
                .spawn()
                .expect("dbus-daemon starts");
            let mut address = String::new();
            BufReader::new(child.stdout.take().unwrap())
                .read_line(&mut address)
                .unwrap();
            let address = address.trim().to_owned();
            assert!(address.starts_with("unix:"), "address {address:?}");
            // A fresh socket name of our own daemon, never the user's bus.
            assert_ne!(
                Some(address.as_str()),
                std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().as_deref(),
                "that is the session bus"
            );
            PrivateBus {
                child,
                address,
                _dir: dir,
            }
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self._dir);
        }
    }

    fn playerctl(bus: &PrivateBus, player: &str, args: &[&str]) -> String {
        let output = Process::new("playerctl")
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .env_remove("XDG_RUNTIME_DIR")
            .args(["-p", player])
            .args(args)
            .output()
            .expect("playerctl runs");
        assert!(
            output.status.success(),
            "playerctl {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Signal {
        /// The names of the changed properties, and the status and the
        /// trackid when they are among them.
        Changed {
            names: Vec<String>,
            status: Option<String>,
            trackid: Option<String>,
        },
        Seeked(i64),
    }

    /// Collects the signals the player sends, on a bus connection of its own.
    struct Listener {
        signals: Arc<Mutex<Vec<Signal>>>,
        _connection: Connection,
    }

    impl Listener {
        fn start(bus: &PrivateBus) -> Listener {
            let connection = Builder::address(bus.address.as_str())
                .unwrap()
                .build()
                .unwrap();
            let rule = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .path("/org/mpris/MediaPlayer2")
                .unwrap()
                .build();
            let messages = MessageIterator::for_match_rule(rule, &connection, None).unwrap();
            let signals = Arc::new(Mutex::new(Vec::new()));
            let sink = signals.clone();
            thread::spawn(move || {
                for message in messages {
                    let Ok(message) = message else { continue };
                    let header = message.header();
                    let body = message.body();
                    let signal = match header.member().map(|m| m.as_str()) {
                        Some("Seeked") => body.deserialize::<i64>().ok().map(Signal::Seeked),
                        Some("PropertiesChanged") => body
                            .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
                            .ok()
                            .filter(|(interface, _, _)| {
                                interface == "org.mpris.MediaPlayer2.Player"
                            })
                            .map(|(_, changed, _)| {
                                let mut names: Vec<_> = changed.keys().cloned().collect();
                                names.sort();
                                let status = changed
                                    .get("PlaybackStatus")
                                    .and_then(|v| String::try_from(v.try_clone().ok()?).ok());
                                let trackid = changed.get("Metadata").and_then(|v| {
                                    let meta: HashMap<String, OwnedValue> =
                                        v.try_clone().ok()?.try_into().ok()?;
                                    let path: ObjectPath =
                                        meta.get("mpris:trackid")?.downcast_ref().ok()?;
                                    Some(path.to_string())
                                });
                                Signal::Changed {
                                    names,
                                    status,
                                    trackid,
                                }
                            }),
                        _ => None,
                    };
                    if let Some(signal) = signal {
                        lock(&sink).push(signal);
                    }
                }
            });
            Listener {
                signals,
                _connection: connection,
            }
        }

        /// The signals since the last call, after letting a few polls pass.
        fn settle(&self) -> Vec<Signal> {
            thread::sleep(Duration::from_millis(900));
            std::mem::take(&mut *lock(&self.signals))
        }
    }

    fn recv(commands: &Receiver<Command>) -> Command {
        commands
            .recv_timeout(Duration::from_secs(3))
            .expect("a command")
    }

    fn no_command(commands: &Receiver<Command>) {
        assert_eq!(
            commands.recv_timeout(Duration::from_millis(400)),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
        );
    }

    fn song(id: &str, title: &str, duration: f64) -> TrackView {
        TrackView {
            id: id.into(),
            title: title.into(),
            artist: "Some Artist".into(),
            cover: Some("https://i.ytimg.com/vi/x/hq.jpg".into()),
            duration: Some(duration),
        }
    }

    fn set(latest: &Arc<Mutex<Snapshot>>, change: impl FnOnce(&mut Snapshot)) {
        change(&mut lock(latest));
    }

    #[test]
    fn answers_playerctl_on_a_private_bus() {
        if !have("dbus-daemon") || !have("playerctl") {
            eprintln!("skipped: needs dbus-daemon and playerctl");
            return;
        }
        let bus = PrivateBus::start();
        let latest = Arc::new(Mutex::new(Snapshot {
            phase: Phase::Playing,
            current: Some(song("a-b_c1234", "Song A", 200.0)),
            position: 30.0,
            duration: Some(200.0),
            master: 0.8,
            crossfade: 8.0,
            fade_bars: 4,
            can_go_back: true,
            ..Default::default()
        }));
        let (commands, received) = channel();
        let raised = Arc::new(Mutex::new(0));
        let quit = Arc::new(Mutex::new(0));
        let session = linux::spawn(
            Some(bus.address.clone()),
            Some(NAME.to_owned()),
            commands.clone(),
            latest.clone(),
            {
                let raised = raised.clone();
                Box::new(move || *lock(&raised) += 1)
            },
            {
                let quit = quit.clone();
                Box::new(move || *lock(&quit) += 1)
            },
        )
        .unwrap();
        let started = Instant::now();
        while session.name().is_none() {
            assert!(started.elapsed() < Duration::from_secs(5), "no bus name");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(session.name().as_deref(), Some(NAME));

        // A second player (the other Kinora) takes the instance name.
        let (other_commands, _other_received) = channel();
        let other = linux::spawn(
            Some(bus.address.clone()),
            Some(NAME.to_owned()),
            other_commands,
            latest.clone(),
            Box::new(|| {}),
            Box::new(|| {}),
        )
        .unwrap();
        let started = Instant::now();
        while other.name().is_none() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "no fallback name"
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(
            other.name(),
            Some(format!("{NAME}.instance{}", std::process::id()))
        );
        assert_eq!(
            session.name().as_deref(),
            Some(NAME),
            "the first one keeps its name"
        );
        let instance = format!("{SHORT}.instance{}", std::process::id());
        assert_eq!(playerctl(&bus, &instance, &["status"]), "Playing");
        drop(other);

        let listener = Listener::start(&bus);

        // Status, position, volume, metadata.
        assert_eq!(playerctl(&bus, SHORT, &["status"]), "Playing");
        let position: f64 = playerctl(&bus, SHORT, &["position"]).parse().unwrap();
        assert!((position - 30.0).abs() < 0.01, "position {position}");
        assert_eq!(playerctl(&bus, SHORT, &["volume"]), "0.800000");
        let format = "{{title}}|{{artist}}|{{mpris:length}}|{{mpris:artUrl}}|{{xesam:url}}|{{mpris:trackid}}";
        assert_eq!(
            playerctl(&bus, SHORT, &["metadata", "--format", format]),
            format!(
                "Song A|Some Artist|200000000|https://i.ytimg.com/vi/x/hq.jpg|\
                 https://www.youtube.com/watch?v=a-b_c1234|'{}'",
                track_path("a-b_c1234")
            )
        );
        // Position is live: it moves with the snapshot at once, no poll.
        set(&latest, |s| s.position = 61.25);
        let position: f64 = playerctl(&bus, SHORT, &["position"]).parse().unwrap();
        assert!((position - 61.25).abs() < 0.01, "position {position}");
        set(&latest, |s| s.position = 30.0);
        // The root interface.
        let identity = Process::new("busctl")
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .args([
                "--user",
                "get-property",
                NAME,
                "/org/mpris/MediaPlayer2",
                "org.mpris.MediaPlayer2",
                "DesktopEntry",
            ])
            .output();
        if let Ok(identity) = identity {
            assert!(
                String::from_utf8_lossy(&identity.stdout).contains("io.github.y_essine.Kinora")
            );
        }
        listener.settle();

        // Volume: set goes to the engine, and the poller announces the new
        // value once the engine has applied it.
        assert_eq!(playerctl(&bus, SHORT, &["volume", "0.4"]), "");
        assert_eq!(recv(&received), Command::SetMaster(0.4));
        set(&latest, |s| s.master = 0.4);
        assert_eq!(playerctl(&bus, SHORT, &["volume"]), "0.400000");
        assert_eq!(
            listener.settle(),
            [Signal::Changed {
                names: vec!["Volume".into()],
                status: None,
                trackid: None
            }]
        );
        playerctl(&bus, SHORT, &["volume", "7"]);
        assert_eq!(recv(&received), Command::SetMaster(1.0));
        set(&latest, |s| s.master = 0.8);
        listener.settle();

        // Transport.
        playerctl(&bus, SHORT, &["play-pause"]);
        assert_eq!(recv(&received), Command::TogglePlay);
        playerctl(&bus, SHORT, &["play"]);
        assert_eq!(recv(&received), Command::Play);
        playerctl(&bus, SHORT, &["pause"]);
        assert_eq!(recv(&received), Command::Pause);
        playerctl(&bus, SHORT, &["stop"]);
        assert_eq!(recv(&received), Command::Pause);
        playerctl(&bus, SHORT, &["next"]);
        assert_eq!(recv(&received), Command::Next);
        playerctl(&bus, SHORT, &["previous"]);
        assert_eq!(recv(&received), Command::Previous);

        // Seeks arrive as the right command.
        playerctl(&bus, SHORT, &["position", "10+"]);
        assert_eq!(recv(&received), Command::Seek(40.0));
        playerctl(&bus, SHORT, &["position", "5-"]);
        assert_eq!(recv(&received), Command::Seek(25.0));
        playerctl(&bus, SHORT, &["position", "100"]);
        assert_eq!(recv(&received), Command::Seek(100.0));
        playerctl(&bus, SHORT, &["position", "500+"]);
        assert_eq!(recv(&received), Command::Next, "past the end skips");
        // A stale track id and OpenUri do nothing.
        let client = Builder::address(bus.address.as_str())
            .unwrap()
            .build()
            .unwrap();
        fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(
            client: &Connection,
            interface: &str,
            method: &str,
            body: &B,
        ) {
            client
                .call_method(
                    Some(NAME),
                    "/org/mpris/MediaPlayer2",
                    Some(interface),
                    method,
                    body,
                )
                .unwrap();
        }
        const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
        const ROOT: &str = "org.mpris.MediaPlayer2";
        let stale = ObjectPath::try_from(track_path("an-old-track")).unwrap();
        call(&client, PLAYER, "SetPosition", &(stale, 50_000_000i64));
        call(&client, PLAYER, "OpenUri", &("https://example.com/x",));
        no_command(&received);
        let current = ObjectPath::try_from(track_path("a-b_c1234")).unwrap();
        call(&client, PLAYER, "SetPosition", &(current, 50_000_000i64));
        assert_eq!(recv(&received), Command::Seek(50.0));
        // Raise and Quit reach the app.
        call(&client, ROOT, "Raise", &());
        call(&client, ROOT, "Quit", &());
        assert_eq!((*lock(&raised), *lock(&quit)), (1, 1));
        listener.settle();

        // Playing along sends nothing, not even Position.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1400) {
            let t = 30.0 + start.elapsed().as_secs_f64();
            set(&latest, |s| s.position = t);
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(listener.signals.lock().unwrap().clone(), []);
        let along = 30.0 + start.elapsed().as_secs_f64();

        // A pause is a change of status.
        set(&latest, |s| {
            s.phase = Phase::Paused;
            s.position = along;
        });
        assert_eq!(
            listener.settle(),
            [Signal::Changed {
                names: vec!["PlaybackStatus".into()],
                status: Some("Paused".into()),
                trackid: None
            }]
        );
        assert_eq!(playerctl(&bus, SHORT, &["status"]), "Paused");
        set(&latest, |s| s.phase = Phase::Playing);
        listener.settle();

        // A seek from outside is a jump.
        set(&latest, |s| s.position = 150.0);
        let signals = listener.settle();
        assert_eq!(signals, [Signal::Seeked(150_000_000)]);

        // A new track: metadata changes, and Seeked says where it is.
        let b = track_path("next-track_1");
        set(&latest, |s| {
            s.current = Some(song("next-track_1", "Song B", 180.0));
            s.duration = Some(180.0);
            s.position = 0.3;
            s.can_go_back = false;
        });
        let signals = listener.settle();
        assert_eq!(
            signals,
            [
                Signal::Changed {
                    names: vec!["CanGoPrevious".into(), "Metadata".into()],
                    status: None,
                    trackid: Some(b.clone())
                },
                Signal::Seeked(300_000)
            ]
        );
        assert_eq!(playerctl(&bus, SHORT, &["metadata", "title"]), "Song B");

        // A crossfade: the old track until halfway, then the incoming one,
        // and no change at all when the engine swaps the decks.
        let c = track_path("third-track");
        set(&latest, |s| s.position = 172.0);
        assert_eq!(listener.settle(), [Signal::Seeked(172_000_000)]);
        set(&latest, |s| {
            s.phase = Phase::Mixing;
            s.incoming = Some(song("third-track", "Song C", 240.0));
            s.mix = 0.3;
            s.position = 172.1;
        });
        assert_eq!(listener.settle(), []);
        set(&latest, |s| s.mix = 0.6);
        let signals = listener.settle();
        assert_eq!(
            signals,
            [
                Signal::Changed {
                    names: vec!["Metadata".into()],
                    status: None,
                    trackid: Some(c)
                },
                Signal::Seeked(4_800_000)
            ]
        );
        assert_eq!(playerctl(&bus, SHORT, &["metadata", "title"]), "Song C");
        set(&latest, |s| {
            s.phase = Phase::Playing;
            s.current = Some(song("third-track", "Song C", 240.0));
            s.incoming = None;
            s.mix = 0.0;
            s.duration = Some(240.0);
            s.position = 5.2;
        });
        assert_eq!(listener.settle(), []);
        assert_eq!(playerctl(&bus, SHORT, &["metadata", "title"]), "Song C");

        // Nothing playing.
        set(&latest, |s| {
            *s = Snapshot {
                master: 0.8,
                ..Default::default()
            }
        });
        listener.settle();
        assert_eq!(playerctl(&bus, SHORT, &["status"]), "Stopped");
        drop(session);
        // The name is released on drop.
        let names = Process::new("playerctl")
            .env("DBUS_SESSION_BUS_ADDRESS", &bus.address)
            .arg("-l")
            .output()
            .unwrap();
        assert!(!String::from_utf8_lossy(&names.stdout).contains(SHORT));
    }

    #[test]
    fn without_a_bus_it_does_nothing_and_does_not_crash() {
        let (commands, _received) = channel();
        let session = linux::spawn(
            Some("unix:path=/nonexistent/kinora-mpris-test".to_owned()),
            None,
            commands,
            Arc::new(Mutex::new(Snapshot::default())),
            Box::new(|| {}),
            Box::new(|| {}),
        )
        .expect("spawning never fails for want of a bus");
        thread::sleep(Duration::from_millis(300));
        assert_eq!(session.name(), None);
        drop(session);
    }

    /// The public entry point on the session bus; only under `dbus-run-session`
    /// with `KQ_MPRIS_NAME` set to a test name, so it cannot reach a real bus:
    /// `KQ_MPRIS_TEST_SESSION=1 KQ_MPRIS_NAME=org.mpris.MediaPlayer2.kqtest2 dbus-run-session -- cargo test`.
    #[test]
    fn public_spawn_uses_the_session_bus_and_the_name_override() {
        let name = std::env::var("KQ_MPRIS_NAME").unwrap_or_default();
        if std::env::var("KQ_MPRIS_TEST_SESSION").is_err()
            || !name.starts_with("org.mpris.MediaPlayer2.kqtest")
        {
            eprintln!(
                "skipped: needs KQ_MPRIS_TEST_SESSION=1 and a kqtest KQ_MPRIS_NAME, under dbus-run-session"
            );
            return;
        }
        let (commands, received) = channel();
        let latest = Arc::new(Mutex::new(Snapshot {
            phase: Phase::Paused,
            current: Some(song("x", "Public", 10.0)),
            master: 0.5,
            ..Default::default()
        }));
        let session =
            MediaSession::spawn(commands, latest, Box::new(|| {}), Box::new(|| {})).unwrap();
        let started = Instant::now();
        while session.bus_name().is_none() {
            assert!(started.elapsed() < Duration::from_secs(5), "no bus name");
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(session.bus_name().as_deref(), Some(name.as_str()));
        let short = name.trim_start_matches("org.mpris.MediaPlayer2.");
        let output = Process::new("playerctl")
            .args(["-p", short, "status"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "Paused");
        Process::new("playerctl")
            .args(["-p", short, "next"])
            .status()
            .unwrap();
        assert_eq!(recv(&received), Command::Next);
    }
}
