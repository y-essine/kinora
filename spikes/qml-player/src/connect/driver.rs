//! Kinora Connect on the DJ: a [`DjDriver`] around the real one.
//!
//! Everything that shows or steers the DJ (the QML screen, MPRIS and so the
//! media keys and the desktop's bar) goes through one driver. This one sits
//! in front of the engine and, per tick:
//!
//! - reports what the engine plays to the account's other devices (on every
//!   change, on seeks, and every 10 s while it plays);
//! - obeys the commands they send, on the engine, and acks them;
//! - picks the device this one is a remote for: another device plays and
//!   this one does not. Its [`Snapshot`] is then that device's song (position
//!   moved on from the server's stamp), and the commands it is given go to
//!   that device instead of the engine. So the player, the mini player and
//!   MPRIS show and steer the other device with nothing changed in them;
//! - moves playback between devices ("play on", "play here").
//!
//! The same rules as the phone's `connect/store.ts`. No socket in here: what
//! arrives comes as [`Event`]s, what leaves goes through [`Hooks`], and time
//! is asked of a hook too, so all of it is tested without a network.

use std::collections::HashMap;
use std::sync::mpsc::Receiver;
use std::time::Duration;

use kinora_core::dj::{Artist, DjSeed, Track as CoreTrack, TrackKind};
use serde::Serialize;
use serde_json::Value;

use super::proto::{Cmd, Device, DeviceState, Out, StateOut, Track, Video};
use crate::engine::api::{BeatView, Command, DjDriver, Phase, Snapshot, TrackView, plain_fade_for};

/// A report at least this often while it plays (ms).
const EVERY: f64 = 10_000.0;
/// At most four reports a second (the server drops past five).
const GAP: f64 = 260.0;
/// A position this far (s) from where the last report said it would be is a seek.
const JUMP: f64 = 1.5;
/// What was just asked of a device shows for this long, or until it reports.
const HOLD: f64 = 2_000.0;
/// A paused device is let go after this long: this one is itself again.
const STALE: f64 = 15.0 * 60_000.0;
/// A command with no answer by then did not arrive (the server says so at 5 s).
const ACK_WAIT: f64 = 7_000.0;
/// After moving playback, nothing is re-picked for this long: reports cross.
const TAKEOVER: f64 = 4_000.0;
const LOAD_WAIT: f64 = 30_000.0;
/// A dragged volume slider sends at most eight a second.
const VOLUME_GAP: f64 = 125.0;
/// "Play next" directly followed by "next" is "play this now".
const NEXT_WAIT: f64 = 80.0;

/// The engine's volume is linear amplitude; devices tell each other what
/// their slider shows (loudness).
pub fn level_of(master: f64) -> f64 {
    if master.is_finite() { master.clamp(0.0, 1.0).cbrt() } else { 0.0 }
}

pub fn master_of(level: f64) -> f64 {
    if level.is_finite() { level.clamp(0.0, 1.0).powi(3) } else { 0.0 }
}

/// What reaches the driver from outside: the socket, and the screen.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The socket is signed in (again).
    Up,
    Down,
    /// Signed out, or another account: nothing known is true any more.
    Reset,
    Devices(Vec<Device>),
    Command { id: String, cmd: Value },
    Ack { id: String, ok: bool, error: Option<String> },
    /// This device was forgotten from another one: quiet until the next launch.
    Forgotten,
    /// From the screen: move playback to this device.
    PlayOn(String),
    /// From the screen: this device's song goes on here.
    PlayHere(String),
    /// From the screen: a device's volume, `0.0..=1.0` as a slider shows it.
    Volume(String, f64),
    /// From Watch mode: the video open here and where it is; `None` when it was closed.
    Video(Option<Video>),
}

/// The driver's ways out.
pub struct Hooks {
    /// Says something on the socket; `false` when it is not signed in.
    pub send: Box<dyn Fn(Out) -> bool + Send>,
    /// What the screen shows of the devices changed.
    pub publish: Box<dyn Fn(View) + Send>,
    /// One line for the listener ("<device> isn't answering").
    pub notice: Box<dyn Fn(String) + Send>,
    /// The name the server holds for this device.
    pub named: Box<dyn Fn(&str) + Send>,
    /// This computer's clock, in ms since 1970.
    pub now: Box<dyn Fn() -> f64 + Send>,
}

/// One device, as the devices panel lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub me: bool,
    pub online: bool,
    /// It can play (not a remote only).
    pub play: bool,
    pub playing: bool,
    pub title: String,
    pub artist: String,
    pub cover: String,
    /// `0.0..=1.0`, as a slider shows it; -1: not known.
    pub volume: f64,
    /// The music is on this one.
    pub source: bool,
}

/// A song another device had, to go on with here.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ContinueView {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub cover: String,
    /// Which offer this is (device, song, when): to hide one that was dismissed.
    pub key: String,
}

/// A video another device has (or had) open, to go on with here.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct WatchOffer {
    /// The device.
    pub device: String,
    pub name: String,
    pub kind: String,
    pub online: bool,
    /// The video.
    pub id: String,
    pub title: String,
    pub channel: String,
    pub thumb: String,
    /// Seconds, true at `at` (this computer's clock, ms since 1970).
    pub position: f64,
    pub duration: f64,
    pub paused: bool,
    pub at: f64,
    /// When the device left (this computer's clock, ms since 1970); 0 while it is there.
    pub left: f64,
    /// Which offer this is (device and video): to hide one that was dismissed.
    pub key: String,
}

/// How long a video another device had is offered.
pub const WATCH_OFFERED: f64 = 12.0 * 60.0 * 60_000.0;

/// What the screen shows of Kinora Connect.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    /// The server lists this device.
    pub live: bool,
    /// This device first, then the others.
    pub devices: Vec<DeviceView>,
    /// Another device is online.
    pub others: bool,
    /// The device this one is a remote for.
    pub remote_id: String,
    pub remote_name: String,
    pub remote_kind: String,
    /// A transfer on its way, by target device.
    pub moving: String,
    pub resume: Option<ContinueView>,
    /// The video another device had last, within [`WATCH_OFFERED`].
    pub watch: Option<WatchOffer>,
}

fn has_session(snapshot: &Snapshot) -> bool {
    snapshot.phase != Phase::Idle && snapshot.current.is_some()
}

fn active(snapshot: &Snapshot) -> bool {
    matches!(snapshot.phase, Phase::Playing | Phase::Mixing | Phase::Starting)
}

/// Where a device's song is at `server_now` (ms): its last report, moved on.
pub fn position_at(state: &DeviceState, server_now: f64) -> f64 {
    let position = if state.playing { state.position + (server_now - state.at) / 1000.0 } else { state.position };
    let length = state.track.as_ref().and_then(|track| track.duration).filter(|length| *length > 0.0).unwrap_or(f64::INFINITY);
    position.clamp(0.0, length)
}

fn wire(track: &TrackView) -> Track {
    Track {
        id: track.id.clone(),
        title: track.title.clone(),
        artist: track.artist.clone(),
        // (A picture on this disk is of no use to another device.)
        cover: track.cover.clone().filter(|cover| cover.starts_with("http")),
        duration: track.duration.filter(|length| length.is_finite() && *length > 0.0),
    }
}

fn view(track: &Track) -> TrackView {
    TrackView { id: track.id.clone(), title: track.title.clone(), artist: track.artist.clone(), cover: track.cover.clone(), duration: track.duration }
}

/// A track from another device, as the engine takes one from outside a session.
fn core(track: &Track) -> CoreTrack {
    CoreTrack {
        id: track.id.clone(),
        title: track.title.clone(),
        artists: (!track.artist.is_empty()).then(|| Artist { name: track.artist.clone(), channel_id: None }).into_iter().collect(),
        album: None,
        duration: track.duration.filter(|length| length.is_finite() && *length > 0.0).map(Duration::from_secs_f64),
        thumbnail: track.cover.as_deref().and_then(|cover| cover.parse().ok()),
        year: None,
        kind: TrackKind::Video,
    }
}

/// A change asked of a device, laid over its last report until it reports again.
#[derive(Debug, Clone, Default)]
struct Patch {
    playing: Option<bool>,
    position: Option<f64>,
    at: Option<f64>,
    volume: Option<f64>,
    track: Option<Track>,
    queue: Option<Vec<Track>>,
}

impl Patch {
    fn over(self, old: Patch) -> Patch {
        Patch {
            playing: self.playing.or(old.playing),
            position: self.position.or(old.position),
            at: self.at.or(old.at),
            volume: self.volume.or(old.volume),
            track: self.track.or(old.track),
            queue: self.queue.or(old.queue),
        }
    }

    fn on(&self, state: Option<&DeviceState>, made: f64) -> DeviceState {
        let mut state = state.cloned().unwrap_or(DeviceState { at: made, ..DeviceState::default() });
        if let Some(playing) = self.playing {
            state.playing = playing;
        }
        if let Some(position) = self.position {
            state.position = position;
        }
        if let Some(at) = self.at {
            state.at = at;
        }
        if let Some(volume) = self.volume {
            state.volume = Some(volume);
        }
        if let Some(track) = &self.track {
            state.track = Some(track.clone());
        }
        if let Some(queue) = &self.queue {
            state.queue = queue.clone();
        }
        state
    }
}

struct Overlay {
    patch: Patch,
    /// The server's clock when it was asked.
    made: f64,
    /// This computer's clock when it stops showing.
    until: f64,
}

/// A song with where it is, to take over.
#[derive(Debug, Clone)]
struct Load {
    track: Track,
    position: f64,
    playing: bool,
    queue: Vec<Track>,
}

/// What an answer to a command sets off.
enum Then {
    Nothing,
    /// A button: say so when the device does not answer.
    Press { device: String, name: String, overlaid: bool },
    /// "Play on": the target has the song, now the old one lets go.
    Transfer { target: String, name: String, load: Load, from_here: bool, source: Option<String> },
}

struct Waiting {
    deadline: f64,
    then: Then,
}

/// A takeover under way on the engine.
struct Loading {
    id: String,
    position: f64,
    playing: bool,
    queue: Vec<Track>,
    /// The mix length to put back (the song is cut in).
    restore: Option<u32>,
    /// A session was started for it: the song is whatever plays first.
    fresh: bool,
    deadline: f64,
}

struct Sent {
    key: String,
    position: f64,
    playing: bool,
    at: f64,
}

pub struct ConnectDriver {
    inner: Box<dyn DjDriver>,
    events: Receiver<Event>,
    hooks: Hooks,
    me: String,

    /// The socket is signed in.
    up: bool,
    /// The server lists this device.
    live: bool,
    forgotten: bool,
    /// The devices as the server lists them.
    raw: Vec<Device>,
    /// The same, with what was just asked of them laid over.
    devices: Vec<Device>,
    overlays: HashMap<String, Overlay>,
    remote: Option<String>,
    moving: Option<String>,

    /// The server's clock minus this one's, in ms.
    offset: f64,
    own_offset: Option<f64>,
    low_offset: f64,
    /// When the report whose stamp tells the server's clock was sent.
    calibrating: Option<f64>,
    my_at: f64,

    sent: Option<Sent>,
    /// The next device list is the first of a connection: report whatever plays.
    first: bool,
    /// When this device last played (server ms).
    played_at: f64,

    hold_until: f64,
    was_playing: bool,
    obeyed_at: f64,

    waiting: HashMap<String, Waiting>,
    next_id: u64,
    loading: Option<Loading>,
    /// "Play next" just asked on a remote: with a "next" right after, it is "play now".
    next_up: Option<(Track, f64, bool)>,
    volume_next: Option<(String, f64)>,
    volume_at: f64,

    shown: Option<View>,
    dirty: bool,
    /// What of the engine the published view was made from.
    local_key: String,
    /// The video open in Watch mode here, and how many times it was told.
    video: Option<Video>,
    video_told: u64,
}

impl ConnectDriver {
    pub fn new(inner: Box<dyn DjDriver>, me: String, events: Receiver<Event>, hooks: Hooks) -> Self {
        Self {
            inner,
            events,
            hooks,
            me,
            up: false,
            live: false,
            forgotten: false,
            raw: Vec::new(),
            devices: Vec::new(),
            overlays: HashMap::new(),
            remote: None,
            moving: None,
            offset: 0.0,
            own_offset: None,
            low_offset: f64::NEG_INFINITY,
            calibrating: None,
            my_at: 0.0,
            sent: None,
            first: true,
            played_at: 0.0,
            hold_until: 0.0,
            was_playing: false,
            obeyed_at: 0.0,
            waiting: HashMap::new(),
            next_id: 1,
            loading: None,
            next_up: None,
            volume_next: None,
            volume_at: 0.0,
            shown: None,
            dirty: true,
            local_key: String::new(),
            video: None,
            video_told: 0,
        }
    }

    fn now(&self) -> f64 {
        (self.hooks.now)()
    }

    fn send(&self, out: Out) -> bool {
        (self.hooks.send)(out)
    }

    fn notice(&self, text: String) {
        (self.hooks.notice)(text);
    }

    /// The device this one is a remote for, while it is there with a song.
    fn remote_device(&self) -> Option<&Device> {
        let id = self.remote.as_deref()?;
        self.devices.iter().find(|d| d.id == id && d.online && d.state.as_ref().is_some_and(|state| state.track.is_some()))
    }

    fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    fn others(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.id != self.me)
    }

    // ------------------------------------------------------------ the list

    fn reshow(&mut self) {
        let overlays = &mut self.overlays;
        self.devices = self
            .raw
            .iter()
            .map(|d| {
                let Some(overlay) = overlays.get(&d.id) else { return d.clone() };
                // It has reported since: what it says is the truth again.
                if d.state.as_ref().is_some_and(|state| state.at > overlay.made + 150.0) {
                    overlays.remove(&d.id);
                    return d.clone();
                }
                Device { state: Some(overlay.patch.on(d.state.as_ref(), overlay.made)), ..d.clone() }
            })
            .collect();
        self.dirty = true;
    }

    fn expect(&mut self, id: &str, patch: Patch, now: f64) {
        let patch = match self.overlays.remove(id) {
            Some(old) => patch.over(old.patch),
            None => patch,
        };
        self.overlays.insert(id.to_owned(), Overlay { patch, made: now + self.offset, until: now + HOLD });
        self.reshow();
    }

    fn take_devices(&mut self, list: Vec<Device>, now: f64) {
        if self.forgotten {
            return;
        }
        let mine = list.iter().find(|d| d.id == self.me);
        if let Some(mine) = mine
            && !mine.name.is_empty()
        {
            (self.hooks.named)(&mine.name);
        }
        // The server stamps each state on receipt. This device's own, against
        // when it was sent, gives the server's clock (plus the trip there);
        // before that, the newest stamp seen is a lower bound.
        for d in &list {
            if let (true, Some(state)) = (d.online, &d.state) {
                self.low_offset = self.low_offset.max(state.at - now);
            }
        }
        if let Some(state) = mine.and_then(|mine| mine.state.as_ref())
            && state.at != self.my_at
        {
            self.my_at = state.at;
            if let Some(sent) = self.calibrating.take() {
                let sample = state.at - sent;
                self.own_offset = Some(self.own_offset.map_or(sample, |known| known.min(sample)));
            }
        }
        self.offset = self.own_offset.unwrap_or(if self.low_offset.is_finite() { self.low_offset } else { 0.0 }).round();
        let listed = mine.is_some();
        self.raw = list;
        let was_live = self.live;
        self.live = listed;
        self.reshow();
        if listed && (!was_live || self.first) {
            self.first = false;
            self.sent = None;
        }
    }

    // ------------------------------------------------------ commands out

    /// Sends a command to a device; `then` runs on its answer (or on none).
    fn command_to(&mut self, to: &str, cmd: Cmd, then: Then, now: f64) {
        let id = format!("{}-{:x}-{}", self.me.chars().take(8).collect::<String>(), now as u64, self.next_id);
        self.next_id += 1;
        if !self.live || !self.send(Out::Command { to: to.to_owned(), id: id.clone(), cmd }) {
            self.answered(then, false, now);
            return;
        }
        self.waiting.insert(id, Waiting { deadline: now + ACK_WAIT, then });
    }

    fn answered(&mut self, then: Then, ok: bool, now: f64) {
        match then {
            Then::Nothing => {}
            Then::Press { device, name, overlaid } => {
                if ok {
                    return;
                }
                if overlaid && self.overlays.remove(&device).is_some() {
                    self.reshow();
                }
                self.notice(format!("{name} isn’t answering"));
            }
            Then::Transfer { target, name, load, from_here, source } => {
                self.moving = None;
                self.dirty = true;
                if !ok {
                    self.notice(format!("{name} isn’t answering"));
                    return;
                }
                // It took over: the old one lets go, and this device is its remote.
                let patch = Patch {
                    track: Some(load.track),
                    position: Some(load.position),
                    playing: Some(true),
                    at: Some(now + self.offset),
                    queue: Some(load.queue),
                    volume: None,
                };
                self.expect(&target, patch, now);
                if from_here {
                    self.inner.command(Command::Pause);
                } else if let Some(source) = source {
                    self.command_to(&source, Cmd::Stop, Then::Nothing, now);
                }
                self.hold_until = now + TAKEOVER;
                self.remote = Some(target);
            }
        }
    }

    /// A command from a button: its effect shows at once.
    fn press(&mut self, device: &Device, cmd: Cmd, patch: Option<Patch>, now: f64) {
        let overlaid = patch.is_some();
        if let Some(patch) = patch {
            self.expect(&device.id, patch, now);
        }
        self.command_to(&device.id, cmd, Then::Press { device: device.id.clone(), name: device.name.clone(), overlaid }, now);
    }

    fn set_volume(&mut self, id: &str, level: f64, now: f64) {
        let level = if level.is_finite() { level.clamp(0.0, 1.0) } else { return };
        if id == self.me {
            self.inner.command(Command::SetMaster(master_of(level)));
            return;
        }
        self.expect(id, Patch { volume: Some(level), ..Patch::default() }, now);
        self.volume_next = Some((id.to_owned(), level));
        self.step_volume(now);
    }

    fn step_volume(&mut self, now: f64) {
        if self.volume_next.is_none() || now - self.volume_at < VOLUME_GAP {
            return;
        }
        if let Some((id, level)) = self.volume_next.take() {
            self.volume_at = now;
            self.command_to(&id, Cmd::Volume { v: level }, Then::Nothing, now);
        }
    }

    /// What the player's buttons do while this device is a remote: the same
    /// commands, to the device that plays.
    fn control(&mut self, remote: Device, command: Command, now: f64) {
        let Some(state) = remote.state.clone() else {
            return self.inner.command(command);
        };
        let server_now = now + self.offset;
        let place = position_at(&state, server_now);
        match command {
            Command::TogglePlay => {
                let next = if state.playing { Command::Pause } else { Command::Play };
                self.control(remote, next, now);
            }
            Command::Play => {
                let patch = Patch { playing: Some(true), position: Some(place), at: Some(server_now), ..Patch::default() };
                self.press(&remote, Cmd::Play, Some(patch), now);
            }
            Command::Pause => {
                let patch = Patch { playing: Some(false), position: Some(place), at: Some(server_now), ..Patch::default() };
                self.press(&remote, Cmd::Pause, Some(patch), now);
            }
            Command::Next => match self.next_up.take() {
                Some((track, _, _)) => self.press(&remote, Cmd::PlayNow { track }, None, now),
                None => self.press(&remote, Cmd::Next, None, now),
            },
            Command::Previous => self.press(&remote, Cmd::Previous, None, now),
            Command::Seek(to) => {
                let to = to.max(0.0);
                let patch = Patch { position: Some(to), at: Some(server_now), ..Patch::default() };
                self.press(&remote, Cmd::Seek { to }, Some(patch), now);
            }
            Command::SetMaster(master) => self.set_volume(&remote.id, level_of(master), now),
            // (Sent after a moment, unless a "next" makes it "play now".)
            Command::PlayNextTrack(track) => {
                self.flush_next(now);
                self.next_up = Some((wire(&TrackView::from(&track)), now, true));
            }
            // A row of the other device's queue: only "play it now" is offered from here.
            Command::PlayNext(id) => {
                self.flush_next(now);
                self.next_up = state.queue.iter().find(|track| track.id == id).map(|track| (track.clone(), now, false));
            }
            Command::Enqueue(track) => self.press(&remote, Cmd::Queue { track: wire(&TrackView::from(&track)) }, None, now),
            Command::Remove(_) | Command::MoveTo(..) | Command::Wake => {}
            // Starting something here, and everything about this device's own DJ.
            other => self.inner.command(other),
        }
    }

    /// A "play next" that no "next" followed: it joins the other device's queue.
    fn flush_next(&mut self, now: f64) {
        let Some((track, _, add)) = self.next_up.take() else { return };
        if !add {
            return;
        }
        match self.remote_device().cloned() {
            Some(remote) => self.press(&remote, Cmd::Queue { track }, None, now),
            None => self.inner.command(Command::PlayNextTrack(core(&track))),
        }
    }

    // ------------------------------------------------- which device plays

    fn pick_remote(&mut self, local: &Snapshot, now: f64) {
        if !self.live {
            if self.remote.take().is_some() {
                self.dirty = true;
            }
            return;
        }
        let here = active(local);
        let before = self.remote_device().cloned();
        // Something starts here while this was a remote (a playlist, a mix):
        // playback moves here, the other one stops.
        if here
            && !self.was_playing
            && now - self.obeyed_at > 3000.0
            && now > self.hold_until
            && let Some(before) = before.as_ref().filter(|d| d.state.as_ref().is_some_and(|state| state.playing))
        {
            let id = before.id.clone();
            self.command_to(&id, Cmd::Stop, Then::Nothing, now);
        }
        self.was_playing = here;
        let mut next = None;
        if !here && now >= self.hold_until {
            let server_now = now + self.offset;
            let fresh = |d: &Device| d.state.as_ref().is_some_and(|state| state.playing || server_now - state.at < STALE);
            next = match before {
                Some(before) if fresh(&before) => Some(before.id),
                _ => self
                    .others()
                    .filter(|d| d.online && d.state.as_ref().is_some_and(|state| state.track.is_some() && state.playing))
                    .max_by(|a, b| {
                        let at = |d: &Device| d.state.as_ref().map_or(0.0, |state| state.at);
                        at(a).total_cmp(&at(b))
                    })
                    .map(|d| d.id.clone()),
            };
        } else if !here && now < self.hold_until {
            next = self.remote.clone();
        }
        if next != self.remote {
            self.remote = next;
            self.dirty = true;
        }
    }

    // ------------------------------------------------ reporting this one

    fn report(&mut self, local: &Snapshot, now: f64) {
        if !self.live || self.forgotten {
            return;
        }
        let mixing = local.phase == Phase::Mixing;
        let playing = has_session(local) && active(local);
        // A video is open in Watch mode and no music sounds: the device has
        // no song for the others, it has the video.
        let watching = self.video.is_some() && !playing;
        let session = has_session(local) && !watching;
        let track = if session { local.current.as_ref() } else { None };
        let level = level_of(local.master);
        let queue: Vec<Track> = if session { local.queue.iter().take(20).map(wire).collect() } else { Vec::new() };
        let mut key = format!("{}|{playing}|{mixing}|{}|", track.map_or("", |track| track.id.as_str()), (level * 50.0).round());
        for queued in &queue {
            key.push_str(&queued.id);
            key.push(',');
        }
        if self.video.is_some() {
            // (Watch mode says when there is something new: every time it does, a report.)
            key.push_str(&format!("|video {}", self.video_told));
        }
        let position = if session { local.position } else { 0.0 };
        let (changed, jumped, due) = match &self.sent {
            None => (true, false, false),
            Some(last) => {
                let changed = last.key != key;
                let expected = if last.playing { last.position + (now - last.at) / 1000.0 } else { last.position };
                (changed, !changed && (position - expected).abs() > JUMP, playing && now - last.at >= EVERY)
            }
        };
        if !changed && !jumped && !due {
            return;
        }
        // A burst ends with its last state: the next tick tries again.
        if self.sent.as_ref().is_some_and(|last| now - last.at < GAP) {
            return;
        }
        let state = StateOut {
            track: track.map(wire),
            position: (position * 1000.0).round() / 1000.0,
            playing,
            volume: (level * 100.0).round() / 100.0,
            queue,
            mixing,
            video: self.video.clone(),
        };
        if !self.send(Out::State { state }) {
            return;
        }
        if playing || self.sent.as_ref().is_some_and(|last| last.playing) {
            self.played_at = now + self.offset;
        }
        self.calibrating = self.sent.as_ref().is_none_or(|last| now - last.at > 1500.0).then_some(now);
        self.sent = Some(Sent { key, position, playing, at: now });
    }

    // ------------------------------------------------- obeying commands

    fn obey(&mut self, id: String, cmd: Value, now: f64) {
        self.obeyed_at = now;
        let done = match serde_json::from_value::<Cmd>(cmd) {
            Ok(cmd) => self.run(cmd, now),
            Err(_) => Err("unknown command".to_owned()),
        };
        self.send(Out::Ack { id, ok: done.is_ok(), error: done.err() });
    }

    fn run(&mut self, cmd: Cmd, now: f64) -> Result<(), String> {
        let local = self.inner.snapshot();
        let session = has_session(&local);
        let nothing = || Err("nothing to play".to_owned());
        match cmd {
            Cmd::Play if session => self.inner.command(Command::Play),
            Cmd::Pause if session => self.inner.command(Command::Pause),
            Cmd::Next if session => self.inner.command(Command::Next),
            Cmd::Previous if session => self.inner.command(Command::Previous),
            Cmd::Seek { to } if session && to.is_finite() => self.inner.command(Command::Seek(to.max(0.0))),
            Cmd::Play | Cmd::Pause | Cmd::Next | Cmd::Previous | Cmd::Seek { .. } => return nothing(),
            Cmd::Volume { v } if v.is_finite() => self.inner.command(Command::SetMaster(master_of(v))),
            Cmd::Volume { .. } => return Err("what volume?".to_owned()),
            Cmd::Queue { track } | Cmd::PlayNow { track } if track.id.is_empty() => {
                let _ = track;
                return Err("no track".to_owned());
            }
            Cmd::Queue { track } if session => self.inner.command(Command::Enqueue(core(&track))),
            Cmd::PlayNow { track } if session => {
                if local.current.as_ref().is_none_or(|current| current.id != track.id) {
                    self.inner.command(Command::PlayNextTrack(core(&track)));
                    self.inner.command(Command::Next);
                }
            }
            Cmd::Queue { track } | Cmd::PlayNow { track } => self.inner.command(Command::Start(DjSeed::Video(track.id))),
            Cmd::Load { track, position, playing, queue } => {
                if track.id.is_empty() {
                    return Err("no track".to_owned());
                }
                return self.load_here(Load { track, position, playing, queue }, &local, now);
            }
            Cmd::Stop => {
                // Playback moved to another device: pause, and (through
                // `pick_remote`) become its remote.
                self.hold_until = 0.0;
                if session && active(&local) {
                    self.inner.command(Command::Pause);
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------ taking playback over

    /// Plays a song here from a position, as another device had it: the song
    /// is cut in (no mix from whatever was loaded), sought once it plays, and
    /// the rest of that device's queue goes right after it.
    fn load_here(&mut self, load: Load, local: &Snapshot, now: f64) -> Result<(), String> {
        self.end_loading(false);
        let session = has_session(local);
        let position = if load.position.is_finite() { load.position.max(0.0) } else { 0.0 };
        if session && local.current.as_ref().is_some_and(|current| current.id == load.track.id) {
            self.inner.command(Command::Seek(position));
            self.inner.command(if load.playing { Command::Play } else { Command::Pause });
            return Ok(());
        }
        let mut restore = None;
        if session {
            if local.fade_bars > 0 {
                restore = Some(local.fade_bars);
                self.inner.command(Command::SetFadeBars(0));
            }
            self.inner.command(Command::PlayNextTrack(core(&load.track)));
            self.inner.command(Command::Next);
        } else {
            self.inner.command(Command::Start(DjSeed::Video(load.track.id.clone())));
        }
        self.loading = Some(Loading {
            id: load.track.id,
            position,
            playing: load.playing,
            queue: load.queue,
            restore,
            fresh: !session,
            deadline: now + LOAD_WAIT,
        });
        Ok(())
    }

    fn step_loading(&mut self, local: &Snapshot, now: f64) {
        let Some(loading) = &self.loading else { return };
        let settled = matches!(local.phase, Phase::Playing | Phase::Paused);
        let there = local.current.as_ref().is_some_and(|current| loading.fresh || current.id == loading.id);
        if settled && there {
            self.end_loading(true);
        } else if local.phase == Phase::Error || now >= loading.deadline {
            self.end_loading(false);
        }
    }

    fn end_loading(&mut self, ok: bool) {
        let Some(loading) = self.loading.take() else { return };
        if let Some(bars) = loading.restore {
            self.inner.command(Command::SetFadeBars(bars));
        }
        if !ok {
            return;
        }
        if loading.position > 2.0 {
            self.inner.command(Command::Seek(loading.position));
        }
        // (A song cut in on a paused engine stays paused.)
        self.inner.command(if loading.playing { Command::Play } else { Command::Pause });
        // "Play next" in reverse keeps them in order right after the song.
        for track in loading.queue.iter().rev().filter(|track| track.id != loading.id && !track.id.is_empty()) {
            self.inner.command(Command::PlayNextTrack(core(track)));
        }
    }

    /// What this device plays, as a `load` for another one.
    fn own_load(&self, local: &Snapshot) -> Option<Load> {
        let track = local.current.as_ref().filter(|_| has_session(local))?;
        Some(Load { track: wire(track), position: local.position, playing: true, queue: local.queue.iter().take(20).map(wire).collect() })
    }

    /// Where playback is: the device this one is a remote for, this device
    /// if it has a song, else another with one.
    fn source(&self, local: &Snapshot) -> Option<Device> {
        if let Some(remote) = self.remote_device() {
            return Some(remote.clone());
        }
        if has_session(local) {
            return self.device(&self.me).cloned();
        }
        self.others()
            .filter(|d| d.state.as_ref().is_some_and(|state| state.track.is_some()))
            .max_by(|a, b| {
                let rank = |d: &Device| (d.online, d.state.as_ref().map_or(0.0, |state| state.at));
                let (a, b) = (rank(a), rank(b));
                a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
            })
            .cloned()
    }

    /// "Play here": takes a device's song (at its position, with its queue)
    /// and stops that device.
    fn play_here(&mut self, from: &Device, local: &Snapshot, now: f64) -> bool {
        let Some((state, track)) = from.state.as_ref().and_then(|state| Some((state, state.track.clone()?))) else {
            self.notice("Nothing is playing there".to_owned());
            return false;
        };
        self.hold_until = now + TAKEOVER;
        if self.remote.take().is_some() {
            self.dirty = true;
        }
        let load = Load { track, position: position_at(state, now + self.offset), playing: true, queue: state.queue.clone() };
        if let Err(why) = self.load_here(load, local, now) {
            self.hold_until = 0.0;
            self.notice(why);
            return false;
        }
        if from.online && from.id != self.me {
            let id = from.id.clone();
            self.command_to(&id, Cmd::Stop, Then::Nothing, now);
        }
        true
    }

    /// Moves playback to a device: it loads what plays (from wherever it
    /// plays), then the old one stops.
    fn play_on(&mut self, target: &str, local: &Snapshot, now: f64) {
        if self.moving.is_some() {
            return;
        }
        let Some(target) = self.device(target).cloned() else { return };
        let source = self.source(local);
        if target.id == self.me {
            if let Some(source) = source.filter(|source| source.id != self.me) {
                self.play_here(&source, local, now);
            }
            return;
        }
        if !target.online {
            return;
        }
        if source.as_ref().is_some_and(|source| source.id == target.id) {
            // Already there: this device becomes its remote (and it plays).
            if !target.state.as_ref().is_some_and(|state| state.playing) {
                let patch = Patch { playing: Some(true), at: Some(now + self.offset), ..Patch::default() };
                self.press(&target, Cmd::Play, Some(patch), now);
            }
            if active(local) {
                self.inner.command(Command::Pause);
            }
            self.hold_until = now + TAKEOVER;
            self.remote = Some(target.id);
            self.dirty = true;
            return;
        }
        let from_here = source.as_ref().is_none_or(|source| source.id == self.me);
        let load = if from_here {
            self.own_load(local)
        } else {
            source.as_ref().and_then(|source| source.state.as_ref()).and_then(|state| {
                Some(Load { track: state.track.clone()?, position: position_at(state, now + self.offset), playing: true, queue: state.queue.clone() })
            })
        };
        let Some(load) = load else {
            self.notice("Nothing is playing".to_owned());
            return;
        };
        self.moving = Some(target.id.clone());
        self.dirty = true;
        let cmd = Cmd::Load { track: load.track.clone(), position: load.position, playing: true, queue: load.queue.clone() };
        let then = Then::Transfer {
            target: target.id.clone(),
            name: target.name.clone(),
            load,
            from_here,
            source: source.filter(|source| !from_here && source.online).map(|source| source.id),
        };
        self.command_to(&target.id, cmd, then, now);
    }

    // ------------------------------------------------------------ a tick

    fn handle(&mut self, event: Event, now: f64) {
        match event {
            Event::Up => {
                self.up = true;
                self.first = true;
            }
            Event::Down => self.up = false,
            Event::Reset => {
                self.end_loading(false);
                self.up = false;
                self.live = false;
                self.forgotten = false;
                self.raw.clear();
                self.devices.clear();
                self.overlays.clear();
                self.remote = None;
                self.moving = None;
                self.waiting.clear();
                self.sent = None;
                self.first = true;
                self.own_offset = None;
                self.low_offset = f64::NEG_INFINITY;
                self.offset = 0.0;
                self.played_at = 0.0;
                self.next_up = None;
                self.volume_next = None;
                self.dirty = true;
            }
            Event::Devices(list) => self.take_devices(list, now),
            Event::Command { id, cmd } => self.obey(id, cmd, now),
            Event::Ack { id, ok, error: _ } => {
                if let Some(waiting) = self.waiting.remove(&id) {
                    self.answered(waiting.then, ok, now);
                }
            }
            Event::Forgotten => {
                self.forgotten = true;
                self.live = false;
                self.raw.clear();
                self.overlays.clear();
                self.reshow();
            }
            Event::PlayOn(id) => {
                let local = self.inner.snapshot();
                self.play_on(&id, &local, now);
            }
            Event::PlayHere(id) => {
                let local = self.inner.snapshot();
                if let Some(from) = self.device(&id).cloned() {
                    self.play_here(&from, &local, now);
                }
            }
            Event::Volume(id, level) => self.set_volume(&id, level, now),
            Event::Video(video) => {
                self.video = video;
                self.video_told += 1;
            }
        }
    }

    fn step(&mut self) {
        let now = self.now();
        let mut news = false;
        while let Ok(event) = self.events.try_recv() {
            self.handle(event, now);
            news = true;
        }
        // Not signed in, nothing under way: the engine is all there is.
        if !news && !self.up && !self.live && self.loading.is_none() && self.waiting.is_empty() && !self.dirty {
            return;
        }
        let local = self.inner.snapshot();
        self.step_loading(&local, now);
        let late: Vec<String> = self.waiting.iter().filter(|(_, waiting)| now >= waiting.deadline).map(|(id, _)| id.clone()).collect();
        for id in late {
            if let Some(waiting) = self.waiting.remove(&id) {
                self.answered(waiting.then, false, now);
            }
        }
        if self.overlays.values().any(|overlay| now >= overlay.until) {
            self.overlays.retain(|_, overlay| now < overlay.until);
            self.reshow();
        }
        self.step_volume(now);
        if self.next_up.as_ref().is_some_and(|(_, since, _)| now - *since >= NEXT_WAIT) {
            self.flush_next(now);
        }
        self.report(&local, now);
        self.pick_remote(&local, now);
        self.publish(&local, now);
    }

    // ------------------------------------------------ what the screen shows

    fn publish(&mut self, local: &Snapshot, now: f64) {
        let session = has_session(local);
        let here = active(local);
        let key = format!(
            "{}|{here}|{}|{}",
            local.current.as_ref().filter(|_| session).map_or("", |track| track.id.as_str()),
            (level_of(local.master) * 50.0).round(),
            self.played_at
        );
        if key != self.local_key {
            self.local_key = key;
            self.dirty = true;
        }
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let view = self.view(local, now);
        if self.shown.as_ref() != Some(&view) {
            self.shown = Some(view.clone());
            (self.hooks.publish)(view);
        }
    }

    fn view(&self, local: &Snapshot, now: f64) -> View {
        let session = has_session(local);
        let here = active(local);
        let remote = self.remote_device();
        let source = self.source(local).map(|d| d.id);
        let row = |d: &Device| {
            let me = d.id == self.me;
            let state = d.state.as_ref();
            let track = if me { local.current.as_ref().filter(|_| session).map(wire_shown) } else { state.and_then(|state| state.track.clone()) };
            DeviceView {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: d.kind.clone(),
                me,
                online: d.online,
                play: d.play,
                playing: if me { here } else { d.online && state.is_some_and(|state| state.playing) && track.is_some() },
                title: track.as_ref().map(|track| track.title.clone()).unwrap_or_default(),
                artist: track.as_ref().map(|track| track.artist.clone()).unwrap_or_default(),
                cover: track.as_ref().and_then(|track| track.cover.clone()).unwrap_or_default(),
                volume: if me { level_of(local.master) } else { state.and_then(|state| state.volume).unwrap_or(-1.0) },
                source: source.as_deref() == Some(d.id.as_str()),
            }
        };
        let mut devices: Vec<DeviceView> = self.devices.iter().filter(|d| d.id == self.me).map(&row).collect();
        devices.extend(self.others().filter(|d| d.online).map(&row));
        devices.extend(self.others().filter(|d| !d.online).map(&row));

        // The other device whose song could go on here: the one that played
        // last, when nothing plays here and this is no remote.
        let resume = (remote.is_none() && !here)
            .then(|| {
                self.others()
                    .filter_map(|d| {
                        let state = d.state.as_ref()?;
                        Some((d, state, state.track.as_ref()?))
                    })
                    .max_by(|a, b| a.1.at.total_cmp(&b.1.at))
            })
            .flatten()
            // (This device played after it and still has its song: nothing newer to go on with.)
            .filter(|(_, state, _)| !(session && self.played_at > state.at))
            .map(|(d, state, track)| ContinueView {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: d.kind.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                cover: track.cover.clone().unwrap_or_default(),
                key: format!("{}/{}/{}", d.id, track.id, state.at),
            });

        // The video another device had last (it may be off: the server keeps its last state).
        let server_now = now + self.offset;
        let watch = self
            .others()
            .filter_map(|d| {
                let state = d.state.as_ref()?;
                let video = state.video.as_ref().filter(|video| !video.id.is_empty())?;
                // (Offered for twelve hours after the device was last seen with it.)
                let seen = if d.online { server_now } else { d.since };
                (server_now - seen < WATCH_OFFERED).then_some((d, state, video))
            })
            .max_by(|a, b| a.2.at.total_cmp(&b.2.at))
            .map(|(d, _, video)| WatchOffer {
                device: d.id.clone(),
                name: d.name.clone(),
                kind: d.kind.clone(),
                online: d.online,
                id: video.id.clone(),
                title: video.title.clone(),
                channel: video.channel.clone(),
                thumb: video.thumb.clone().unwrap_or_default(),
                position: video.position,
                duration: video.duration,
                paused: video.paused,
                // (The server stamped them by its clock: said by this one's.)
                at: video.at - self.offset,
                left: if d.online { 0.0 } else { d.since - self.offset },
                key: format!("{}/{}", d.id, video.id),
            });

        View {
            live: self.live,
            others: self.others().any(|d| d.online),
            devices,
            remote_id: remote.map(|d| d.id.clone()).unwrap_or_default(),
            remote_name: remote.map(|d| d.name.clone()).unwrap_or_default(),
            remote_kind: remote.map(|d| d.kind.clone()).unwrap_or_default(),
            moving: self.moving.clone().unwrap_or_default(),
            resume,
            watch,
        }
    }
}

/// This device's own song for its row: its picture can be one on this disk.
fn wire_shown(track: &TrackView) -> Track {
    Track { cover: track.cover.clone(), ..wire(track) }
}

impl DjDriver for ConnectDriver {
    fn command(&mut self, command: Command) {
        if command == Command::Wake {
            // (The tick that follows a command reads what arrived.)
            return;
        }
        let now = self.now();
        match self.remote_device().cloned() {
            Some(remote) => self.control(remote, command, now),
            None => self.inner.command(command),
        }
    }

    fn tick(&mut self) {
        self.inner.tick();
        self.step();
    }

    fn snapshot(&self) -> Snapshot {
        let mut local = self.inner.snapshot();
        // (A takeover cuts the song in; the mix length it set aside is still the user's.)
        if let Some(bars) = self.loading.as_ref().and_then(|loading| loading.restore) {
            local.fade_bars = bars;
            local.crossfade = plain_fade_for(bars);
        }
        let Some((remote, state, track)) = self.remote_device().and_then(|d| {
            let state = d.state.as_ref()?;
            Some((d, state, state.track.as_ref()?))
        }) else {
            return local;
        };
        Snapshot {
            phase: if state.playing { Phase::Playing } else { Phase::Paused },
            current: Some(view(track)),
            incoming: None,
            queue: state.queue.iter().map(view).collect(),
            position: position_at(state, self.now() + self.offset),
            duration: track.duration.filter(|length| *length > 0.0),
            mix: 0.0,
            master: master_of(state.volume.unwrap_or(1.0)),
            beat: BeatView::default(),
            can_go_back: true,
            error: None,
            decks: Vec::new(),
            remote: Some(remote.name.clone()),
            ..local
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};

    use serde_json::json;

    use super::*;

    /// An engine that does what it is told at once, and remembers it.
    struct Fake {
        snapshot: Snapshot,
        log: Arc<Mutex<Vec<Command>>>,
        clock: Arc<Mutex<f64>>,
        last: f64,
    }

    fn song(id: &str) -> TrackView {
        TrackView { id: id.to_owned(), title: format!("Song {id}"), artist: "Someone".to_owned(), cover: Some(format!("https://img/{id}.jpg")), duration: Some(200.0) }
    }

    impl DjDriver for Fake {
        fn command(&mut self, command: Command) {
            self.log.lock().unwrap().push(command.clone());
            let s = &mut self.snapshot;
            match command {
                Command::Start(DjSeed::Video(id)) => {
                    s.phase = Phase::Playing;
                    s.current = Some(song(&id));
                    s.position = 0.0;
                    s.queue = vec![song("radio1")];
                }
                Command::Play if s.current.is_some() => s.phase = Phase::Playing,
                Command::Pause if s.current.is_some() => s.phase = Phase::Paused,
                Command::Seek(to) => s.position = to,
                Command::SetMaster(master) => s.master = master,
                Command::SetFadeBars(bars) => s.fade_bars = bars,
                Command::PlayNextTrack(track) => s.queue.insert(0, TrackView::from(&track)),
                Command::Enqueue(track) => s.queue.push(TrackView::from(&track)),
                Command::Next if !s.queue.is_empty() => {
                    s.current = Some(s.queue.remove(0));
                    s.position = 0.0;
                }
                _ => {}
            }
        }
        fn tick(&mut self) {
            // The song moves on with the clock.
            let now = *self.clock.lock().unwrap();
            if self.snapshot.phase == Phase::Playing {
                self.snapshot.position += (now - self.last) / 1000.0;
            }
            self.last = now;
        }
        fn snapshot(&self) -> Snapshot {
            self.snapshot.clone()
        }
    }

    struct Rig {
        driver: ConnectDriver,
        events: Sender<Event>,
        out: Arc<Mutex<Vec<Out>>>,
        views: Arc<Mutex<Vec<View>>>,
        notices: Arc<Mutex<Vec<String>>>,
        clock: Arc<Mutex<f64>>,
        log: Arc<Mutex<Vec<Command>>>,
    }

    const ME: &str = "11111111-me";
    const PHONE: &str = "22222222-phone";
    /// The server's clock is this far ahead of the rig's.
    const AHEAD: f64 = 5_000.0;

    impl Rig {
        fn new(snapshot: Snapshot) -> Self {
            let log = Arc::new(Mutex::new(Vec::new()));
            let (events, inbox) = channel();
            let out = Arc::new(Mutex::new(Vec::new()));
            let views = Arc::new(Mutex::new(Vec::new()));
            let notices = Arc::new(Mutex::new(Vec::new()));
            let clock = Arc::new(Mutex::new(1_000_000.0));
            let (o, v, n, c) = (out.clone(), views.clone(), notices.clone(), clock.clone());
            let hooks = Hooks {
                send: Box::new(move |message| {
                    o.lock().unwrap().push(message);
                    true
                }),
                publish: Box::new(move |view| v.lock().unwrap().push(view)),
                notice: Box::new(move |text| n.lock().unwrap().push(text)),
                named: Box::new(|_| {}),
                now: Box::new(move || *c.lock().unwrap()),
            };
            let fake = Fake { snapshot: Snapshot { master: 0.064, fade_bars: 8, ..snapshot }, log: log.clone(), clock: clock.clone(), last: 1_000_000.0 };
            Rig { driver: ConnectDriver::new(Box::new(fake), ME.to_owned(), inbox, hooks), events, out, views, notices, clock, log }
        }

        fn playing(id: &str) -> Self {
            Self::new(Snapshot { phase: Phase::Playing, current: Some(song(id)), position: 30.0, queue: vec![song("q1"), song("q2")], ..Snapshot::default() })
        }

        fn now(&self) -> f64 {
            *self.clock.lock().unwrap()
        }

        fn pass(&mut self, ms: f64) {
            *self.clock.lock().unwrap() += ms;
            self.driver.tick();
        }

        fn event(&mut self, event: Event) {
            self.events.send(event).unwrap();
            self.driver.tick();
        }

        fn me(&self) -> Device {
            Device { id: ME.into(), name: "Laptop".into(), kind: "desktop".into(), app: "kinora-desktop".into(), play: true, online: true, state: None, since: 0.0 }
        }

        fn phone(&self, track: Option<&str>, playing: bool, position: f64) -> Device {
            let state = DeviceState {
                track: track.map(|id| wire(&song(id))),
                position,
                playing,
                at: self.now() + AHEAD,
                volume: Some(0.8),
                queue: vec![wire(&song("pq1")), wire(&song("pq2"))],
                mixing: false,
                video: None,
            };
            Device { id: PHONE.into(), name: "iPhone".into(), kind: "phone".into(), app: "kinora".into(), play: true, online: true, state: Some(state), since: 0.0 }
        }

        /// Signed in, listed, with the phone as given.
        fn join(&mut self, phone: Option<Device>) {
            self.event(Event::Up);
            let mut list = vec![self.me()];
            list.extend(phone);
            self.event(Event::Devices(list));
        }

        fn sent(&self) -> Vec<Out> {
            std::mem::take(&mut *self.out.lock().unwrap())
        }

        fn commands(&self) -> Vec<Command> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }

        fn view(&self) -> View {
            self.views.lock().unwrap().last().cloned().unwrap_or_default()
        }

        fn states(out: &[Out]) -> Vec<&StateOut> {
            out.iter().filter_map(|o| if let Out::State { state } = o { Some(state) } else { None }).collect()
        }

        fn asked(out: &[Out]) -> Vec<(String, String, Cmd)> {
            out.iter().filter_map(|o| if let Out::Command { to, id, cmd } = o { Some((to.clone(), id.clone(), cmd.clone())) } else { None }).collect()
        }
    }

    #[test]
    fn volume_goes_over_the_wire_as_the_slider_shows_it() {
        assert!((level_of(0.064) - 0.4).abs() < 1e-9);
        assert!((master_of(0.4) - 0.064).abs() < 1e-9);
        assert_eq!(level_of(f64::NAN), 0.0);
        assert_eq!(master_of(7.0), 1.0);
    }

    #[test]
    fn nothing_is_said_before_the_server_lists_this_device() {
        let mut rig = Rig::playing("a");
        rig.pass(100.0);
        rig.event(Event::Up);
        rig.pass(100.0);
        assert!(rig.sent().is_empty());
        // Listed: the state goes out at once.
        let list = vec![rig.me()];
        rig.event(Event::Devices(list));
        let out = rig.sent();
        let states = Rig::states(&out);
        assert_eq!(states.len(), 1);
        let state = states[0];
        assert_eq!(state.track.as_ref().unwrap().id, "a");
        assert!(state.playing && !state.mixing);
        assert!((state.position - 30.2).abs() < 0.001, "{}", state.position);
        assert_eq!(state.volume, 0.4);
        assert_eq!(state.queue.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["q1", "q2"]);
        assert_eq!(state.track.as_ref().unwrap().cover.as_deref(), Some("https://img/a.jpg"));
    }

    #[test]
    fn it_reports_on_change_on_seek_and_every_ten_seconds() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.sent();
        // Nothing new: nothing said.
        for _ in 0..20 {
            rig.pass(100.0);
        }
        assert!(rig.sent().is_empty());
        // A seek.
        rig.driver.inner.command(Command::Seek(120.0));
        rig.pass(100.0);
        let out = rig.sent();
        assert_eq!(Rig::states(&out).len(), 1);
        assert!((Rig::states(&out)[0].position - 120.1).abs() < 0.001);
        // Paused: said at once (past the burst gap), then silence for good.
        rig.pass(300.0);
        rig.driver.inner.command(Command::Pause);
        rig.pass(20.0);
        let out = rig.sent();
        assert!(!Rig::states(&out)[0].playing);
        for _ in 0..150 {
            rig.pass(100.0);
        }
        assert!(rig.sent().is_empty(), "a paused device does not repeat itself");
        // Playing: every ten seconds.
        rig.driver.inner.command(Command::Play);
        rig.pass(20.0);
        assert_eq!(Rig::states(&rig.sent()).len(), 1);
        let mut reports = 0;
        for _ in 0..250 {
            rig.pass(100.0);
            reports += Rig::states(&rig.sent()).len();
        }
        assert_eq!(reports, 2, "25 s of playing is two reports");
    }

    #[test]
    fn a_burst_of_changes_ends_with_the_last_state() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.sent();
        rig.pass(300.0);
        for level in [0.1, 0.3, 0.5, 0.7, 0.9] {
            rig.driver.inner.command(Command::SetMaster(master_of(level)));
            rig.pass(20.0);
        }
        rig.pass(300.0);
        let out = rig.sent();
        let states = Rig::states(&out);
        assert!(states.len() <= 2, "{} reports for one drag", states.len());
        assert!((states.last().unwrap().volume - 0.9).abs() < 0.011);
    }

    #[test]
    fn it_obeys_commands_and_acks_them() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.sent();
        rig.commands();
        let ask = |rig: &mut Rig, cmd: Value| {
            rig.event(Event::Command { id: "c1".into(), cmd });
            let acks: Vec<(bool, Option<String>)> =
                rig.sent().into_iter().filter_map(|o| if let Out::Ack { ok, error, .. } = o { Some((ok, error)) } else { None }).collect();
            assert_eq!(acks.len(), 1);
            (acks[0].clone(), rig.commands())
        };
        assert_eq!(ask(&mut rig, json!({"c":"pause"})), ((true, None), vec![Command::Pause]));
        assert_eq!(ask(&mut rig, json!({"c":"play"})), ((true, None), vec![Command::Play]));
        assert_eq!(ask(&mut rig, json!({"c":"seek","to":61.5})), ((true, None), vec![Command::Seek(61.5)]));
        assert_eq!(ask(&mut rig, json!({"c":"next"})), ((true, None), vec![Command::Next]));
        assert_eq!(ask(&mut rig, json!({"c":"previous"})), ((true, None), vec![Command::Previous]));
        let (ack, did) = ask(&mut rig, json!({"c":"volume","v":0.5}));
        assert!(ack.0);
        assert!(matches!(did[..], [Command::SetMaster(m)] if (m - 0.125).abs() < 1e-9));
        let (ack, did) = ask(&mut rig, json!({"c":"queue","track":{"id":"zz","title":"Z","artist":"Y"}}));
        assert!(ack.0);
        assert!(matches!(&did[..], [Command::Enqueue(track)] if track.id == "zz" && track.title == "Z" && track.artists[0].name == "Y"));
        let (ack, did) = ask(&mut rig, json!({"c":"playNow","track":{"id":"now","title":"N","artist":"Y"}}));
        assert!(ack.0);
        assert!(matches!(&did[..], [Command::PlayNextTrack(track), Command::Next] if track.id == "now"));
        let (ack, did) = ask(&mut rig, json!({"c":"stop"}));
        assert!(ack.0);
        assert_eq!(did, vec![Command::Pause]);
        let (ack, did) = ask(&mut rig, json!({"c":"dance"}));
        assert_eq!(ack, (false, Some("unknown command".to_owned())));
        assert!(did.is_empty());
    }

    #[test]
    fn with_nothing_loaded_it_says_so_or_starts_from_the_song() {
        let mut rig = Rig::new(Snapshot::default());
        rig.join(None);
        rig.sent();
        rig.event(Event::Command { id: "c1".into(), cmd: json!({"c":"play"}) });
        assert_eq!(rig.sent(), vec![Out::Ack { id: "c1".into(), ok: false, error: Some("nothing to play".into()) }]);
        rig.event(Event::Command { id: "c2".into(), cmd: json!({"c":"playNow","track":{"id":"abc"}}) });
        assert_eq!(rig.commands(), vec![Command::Start(DjSeed::Video("abc".into()))]);
    }

    #[test]
    fn load_cuts_the_song_in_then_seeks_then_queues() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.sent();
        rig.commands();
        let cmd = json!({"c":"load","track":{"id":"new","title":"New","artist":"X"},"position":42.0,"playing":true,
                          "queue":[{"id":"n1"},{"id":"new"},{"id":"n2"}]});
        rig.event(Event::Command { id: "L".into(), cmd });
        let did = rig.commands();
        // Cut in: no mix from what was loaded, and the mix length comes back.
        assert!(matches!(&did[..], [Command::SetFadeBars(0), Command::PlayNextTrack(t), Command::Next, Command::SetFadeBars(8), Command::Seek(p), Command::Play,
            Command::PlayNextTrack(q2), Command::PlayNextTrack(q1)] if t.id == "new" && *p == 42.0 && q2.id == "n2" && q1.id == "n1"), "{did:?}");
        assert!(rig.sent().iter().any(|o| matches!(o, Out::Ack { ok: true, .. })));
        assert_eq!(rig.driver.snapshot().fade_bars, 8);
        let queue: Vec<String> = rig.driver.snapshot().queue.iter().map(|t| t.id.clone()).collect();
        assert_eq!(&queue[..2], ["n1", "n2"]);
    }

    #[test]
    fn load_of_the_song_that_is_here_only_seeks() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.commands();
        rig.event(Event::Command { id: "L".into(), cmd: json!({"c":"load","track":{"id":"a"},"position":99.0,"playing":false}) });
        assert_eq!(rig.commands(), vec![Command::Seek(99.0), Command::Pause]);
    }

    #[test]
    fn load_with_nothing_here_starts_from_the_song() {
        let mut rig = Rig::new(Snapshot::default());
        rig.join(None);
        rig.event(Event::Command { id: "L".into(), cmd: json!({"c":"load","track":{"id":"abc"},"position":50.0,"playing":true,"queue":[{"id":"n1"}]}) });
        let did = rig.commands();
        assert!(matches!(&did[..], [Command::Start(DjSeed::Video(id)), Command::Seek(p), Command::Play, Command::PlayNextTrack(q)] if id == "abc" && *p == 50.0 && q.id == "n1"), "{did:?}");
    }

    #[test]
    fn it_is_a_remote_when_another_device_plays_and_this_one_does_not() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        let shown = rig.driver.snapshot();
        assert_eq!(shown.remote.as_deref(), Some("iPhone"));
        assert_eq!(shown.phase, Phase::Playing);
        assert_eq!(shown.current.as_ref().unwrap().id, "p");
        assert_eq!(shown.duration, Some(200.0));
        assert_eq!(shown.queue.len(), 2);
        assert!((shown.master - master_of(0.8)).abs() < 1e-9);
        // Its position moves on with the clock (the server's, which is ahead).
        assert!((shown.position - 10.0).abs() < 0.05, "{}", shown.position);
        rig.pass(3000.0);
        assert!((rig.driver.snapshot().position - 13.0).abs() < 0.05);
        let view = rig.view();
        assert_eq!((view.remote_id.as_str(), view.remote_name.as_str(), view.others), (PHONE, "iPhone", true));
        assert!(view.devices[0].me && !view.devices[0].source);
        assert!(view.devices[1].source && view.devices[1].playing);
        assert!(view.resume.is_none(), "a remote offers no Continue");
    }

    #[test]
    fn it_is_no_remote_while_it_plays_itself() {
        let mut rig = Rig::playing("a");
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        assert_eq!(rig.driver.snapshot().remote, None);
        assert_eq!(rig.driver.snapshot().current.unwrap().id, "a");
        assert_eq!(rig.view().remote_id, "");
        // Its buttons are the engine's.
        rig.commands();
        rig.driver.command(Command::TogglePlay);
        assert_eq!(rig.commands(), vec![Command::TogglePlay]);
    }

    #[test]
    fn a_remotes_buttons_send_commands_and_show_at_once() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.sent();
        rig.driver.command(Command::TogglePlay);
        let out = rig.sent();
        let asked = Rig::asked(&out);
        assert_eq!(asked.len(), 1);
        assert_eq!((asked[0].0.as_str(), &asked[0].2), (PHONE, &Cmd::Pause));
        assert!(rig.commands().is_empty(), "nothing reaches this device's engine");
        // Shown paused before the phone says so.
        assert_eq!(rig.driver.snapshot().phase, Phase::Paused);
        rig.event(Event::Ack { id: asked[0].1.clone(), ok: true, error: None });
        assert!(rig.notices.lock().unwrap().is_empty());

        rig.driver.command(Command::Seek(77.0));
        assert_eq!(Rig::asked(&rig.sent())[0].2, Cmd::Seek { to: 77.0 });
        assert!((rig.driver.snapshot().position - 77.0).abs() < 0.01);
        rig.driver.command(Command::Next);
        rig.driver.command(Command::Previous);
        let out = rig.sent();
        assert_eq!(Rig::asked(&out).iter().map(|a| a.2.clone()).collect::<Vec<_>>(), vec![Cmd::Next, Cmd::Previous]);
        // Volume: the slider's value, and it shows at once.
        rig.pass(200.0);
        rig.driver.command(Command::SetMaster(master_of(0.5)));
        let out = rig.sent();
        assert!(matches!(Rig::asked(&out)[0].2, Cmd::Volume { v } if (v - 0.5).abs() < 1e-9));
        assert!((rig.driver.snapshot().master - master_of(0.5)).abs() < 1e-9);
        // Its settings stay this device's own.
        rig.driver.command(Command::SetMatchBeats(true));
        assert_eq!(rig.commands(), vec![Command::SetMatchBeats(true)]);
    }

    #[test]
    fn a_device_that_does_not_answer_is_said_once_and_the_press_undone() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.driver.command(Command::Pause);
        assert_eq!(rig.driver.snapshot().phase, Phase::Paused);
        let id = Rig::asked(&rig.sent())[0].1.clone();
        rig.event(Event::Ack { id, ok: false, error: Some("gone".into()) });
        assert_eq!(*rig.notices.lock().unwrap(), vec!["iPhone isn’t answering".to_owned()]);
        assert_eq!(rig.driver.snapshot().phase, Phase::Playing, "it still plays, as far as anyone knows");
        // No answer at all: the same, after a while.
        rig.driver.command(Command::Pause);
        rig.pass(ACK_WAIT + 100.0);
        assert_eq!(rig.notices.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_song_picked_while_a_remote_plays_there() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.sent();
        let pick = core(&wire(&song("picked")));
        // "Play now" is "play next" then "next".
        rig.driver.command(Command::PlayNextTrack(pick.clone()));
        rig.driver.command(Command::Next);
        let out = rig.sent();
        assert!(matches!(&Rig::asked(&out)[..], [(_, _, Cmd::PlayNow { track })] if track.id == "picked"));
        // "Play next" alone joins its queue.
        rig.driver.command(Command::PlayNextTrack(pick.clone()));
        rig.pass(NEXT_WAIT + 20.0);
        let out = rig.sent();
        assert!(matches!(&Rig::asked(&out)[..], [(_, _, Cmd::Queue { track })] if track.id == "picked"));
        rig.driver.command(Command::Enqueue(pick));
        assert!(matches!(&Rig::asked(&rig.sent())[..], [(_, _, Cmd::Queue { .. })]));
        // A row of its queue, played now.
        rig.driver.command(Command::PlayNext("pq2".into()));
        rig.driver.command(Command::Next);
        let out = rig.sent();
        assert!(matches!(&Rig::asked(&out)[..], [(_, _, Cmd::PlayNow { track })] if track.id == "pq2"));
        assert!(rig.commands().is_empty());
    }

    #[test]
    fn starting_something_here_stops_the_device_it_was_a_remote_for() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.pass(TAKEOVER);
        rig.sent();
        rig.driver.command(Command::Start(DjSeed::Video("mine".into())));
        rig.pass(20.0);
        assert_eq!(rig.commands(), vec![Command::Start(DjSeed::Video("mine".into()))]);
        let out = rig.sent();
        assert!(Rig::asked(&out).iter().any(|(to, _, cmd)| to == PHONE && *cmd == Cmd::Stop), "{out:?}");
        assert_eq!(rig.driver.snapshot().remote, None);
    }

    #[test]
    fn a_remote_paused_for_long_is_let_go() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        let paused = rig.phone(Some("p"), false, 50.0);
        let me = rig.me();
        rig.event(Event::Devices(vec![me, paused]));
        assert_eq!(rig.driver.snapshot().phase, Phase::Paused);
        assert!(rig.driver.snapshot().remote.is_some(), "a pause keeps the remote");
        rig.pass(STALE - 60_000.0);
        assert!(rig.driver.snapshot().remote.is_some());
        rig.pass(120_000.0);
        assert_eq!(rig.driver.snapshot().remote, None);
        // Its song can still be gone on with from here.
        assert_eq!(rig.view().resume.as_ref().map(|r| r.title.as_str()), Some("Song p"));
    }

    #[test]
    fn play_on_moves_what_plays_here_then_pauses_here() {
        let mut rig = Rig::playing("a");
        let phone = rig.phone(None, false, 0.0);
        rig.join(Some(phone));
        rig.sent();
        rig.commands();
        rig.event(Event::PlayOn(PHONE.into()));
        let out = rig.sent();
        let asked = Rig::asked(&out);
        assert!(matches!(&asked[..], [(to, _, Cmd::Load { track, position, playing: true, queue })] if to == PHONE && track.id == "a" && *position == 30.0 && queue.len() == 2), "{asked:?}");
        assert_eq!(rig.view().moving, PHONE);
        assert!(rig.commands().is_empty(), "it plays on until the other one has it");
        rig.event(Event::Ack { id: asked[0].1.clone(), ok: true, error: None });
        assert_eq!(rig.commands(), vec![Command::Pause]);
        assert_eq!(rig.view().moving, "");
        // This device is now its remote, showing the song there already.
        let shown = rig.driver.snapshot();
        assert_eq!(shown.remote.as_deref(), Some("iPhone"));
        assert_eq!(shown.current.unwrap().id, "a");
        assert_eq!(shown.phase, Phase::Playing);
    }

    #[test]
    fn a_transfer_nobody_answers_changes_nothing() {
        let mut rig = Rig::playing("a");
        let phone = rig.phone(None, false, 0.0);
        rig.join(Some(phone));
        rig.commands();
        rig.event(Event::PlayOn(PHONE.into()));
        let id = Rig::asked(&rig.sent())[0].1.clone();
        rig.event(Event::Ack { id, ok: false, error: Some("gone".into()) });
        assert!(rig.commands().is_empty());
        assert_eq!(rig.view().moving, "");
        assert_eq!(rig.notices.lock().unwrap().len(), 1);
        assert_eq!(rig.driver.snapshot().remote, None);
    }

    #[test]
    fn play_here_takes_the_song_at_its_position_and_stops_the_other() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.pass(5000.0);
        rig.sent();
        rig.commands();
        rig.event(Event::PlayOn(ME.into()));
        let did = rig.commands();
        assert!(matches!(&did[..], [Command::Start(DjSeed::Video(id)), Command::Seek(p), Command::Play, Command::PlayNextTrack(q2), Command::PlayNextTrack(q1)]
            if id == "p" && (*p - 15.0).abs() < 0.1 && q2.id == "pq2" && q1.id == "pq1"), "{did:?}");
        let out = rig.sent();
        assert!(Rig::asked(&out).iter().any(|(to, _, cmd)| to == PHONE && *cmd == Cmd::Stop));
        assert_eq!(rig.driver.snapshot().remote, None);
        assert_eq!(rig.driver.snapshot().current.unwrap().id, "p");
    }

    #[test]
    fn continue_is_offered_from_the_device_that_played_last_even_when_it_is_off() {
        let mut rig = Rig::new(Snapshot::default());
        let mut gone = rig.phone(Some("p"), false, 80.0);
        gone.online = false;
        rig.join(Some(gone));
        assert_eq!(rig.driver.snapshot().remote, None, "a device that is off is no remote");
        let view = rig.view();
        let resume = view.resume.expect("its song is offered");
        assert_eq!((resume.id.as_str(), resume.name.as_str(), resume.title.as_str()), (PHONE, "iPhone", "Song p"));
        assert!(!view.others);
        rig.commands();
        rig.event(Event::PlayHere(PHONE.into()));
        let did = rig.commands();
        assert!(matches!(&did[..], [Command::Start(DjSeed::Video(id)), Command::Seek(p), Command::Play, ..] if id == "p" && *p == 80.0), "{did:?}");
        assert!(Rig::asked(&rig.sent()).is_empty(), "nobody to stop");
        rig.pass(100.0);
        assert!(rig.view().resume.is_none());
    }

    #[test]
    fn volume_of_another_device_is_sent_at_most_eight_times_a_second() {
        let mut rig = Rig::playing("a");
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone));
        rig.pass(500.0);
        rig.sent();
        for step in 0..50 {
            rig.event(Event::Volume(PHONE.into(), f64::from(step) / 50.0));
            rig.pass(10.0);
        }
        rig.pass(200.0);
        let out = rig.sent();
        let levels: Vec<f64> = Rig::asked(&out).into_iter().filter_map(|(_, _, cmd)| if let Cmd::Volume { v } = cmd { Some(v) } else { None }).collect();
        assert!((3..=6).contains(&levels.len()), "{} sends in half a second", levels.len());
        assert!((levels.last().unwrap() - 0.98).abs() < 1e-9, "the last one always goes");
        // This device's own goes straight to the engine.
        rig.commands();
        rig.event(Event::Volume(ME.into(), 0.5));
        assert!(matches!(rig.commands()[..], [Command::SetMaster(m)] if (m - 0.125).abs() < 1e-9));
    }

    #[test]
    fn the_servers_clock_is_learnt_from_its_stamp_on_this_devices_own_report() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        // The server stamped the report 40 ms after it left (its clock is AHEAD).
        let mut me = rig.me();
        me.state = Some(DeviceState { track: Some(wire(&song("a"))), position: 30.0, playing: true, at: rig.now() + AHEAD + 40.0, ..DeviceState::default() });
        rig.event(Event::Devices(vec![me]));
        assert_eq!(rig.driver.offset, AHEAD + 40.0);
    }

    #[test]
    fn signing_out_or_being_forgotten_ends_it() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone.clone()));
        assert!(rig.driver.snapshot().remote.is_some());
        rig.event(Event::Reset);
        assert_eq!(rig.driver.snapshot().remote, None);
        assert!(!rig.view().live && rig.view().devices.is_empty());
        rig.join(Some(phone.clone()));
        assert!(rig.driver.snapshot().remote.is_some());
        rig.event(Event::Forgotten);
        assert_eq!(rig.driver.snapshot().remote, None);
        let me = rig.me();
        rig.event(Event::Devices(vec![me, phone]));
        assert!(!rig.view().live, "quiet until the next launch");
    }

    #[test]
    fn the_remote_is_kept_through_a_reconnect() {
        let mut rig = Rig::new(Snapshot::default());
        let phone = rig.phone(Some("p"), true, 10.0);
        rig.join(Some(phone.clone()));
        rig.event(Event::Down);
        assert!(rig.driver.snapshot().remote.is_some());
        rig.event(Event::Up);
        rig.sent();
        let me = rig.me();
        rig.event(Event::Devices(vec![me, phone]));
        assert!(rig.driver.snapshot().remote.is_some());
        assert_eq!(Rig::states(&rig.sent()).len(), 1, "a new connection hears the state again");
    }

    fn video(id: &str, position: f64, paused: bool, at: f64) -> Video {
        Video { id: id.into(), title: format!("Video {id}"), channel: "A channel".into(), thumb: Some(format!("https://i/{id}.jpg")), position, duration: 600.0, paused, at }
    }

    #[test]
    fn a_video_open_in_watch_mode_is_told_beside_a_null_track_and_dropped_when_closed() {
        // A song waits, paused, while a video is watched.
        let mut rig = Rig::new(Snapshot { phase: Phase::Paused, current: Some(song("a")), position: 30.0, ..Snapshot::default() });
        rig.join(None);
        let first = rig.sent();
        let states = Rig::states(&first);
        assert!(states.last().unwrap().track.is_some() && states.last().unwrap().video.is_none(), "the music's report is what it was");

        rig.pass(1000.0);
        rig.event(Event::Video(Some(video("v", 12.0, false, 77.0))));
        let out = rig.sent();
        let states = Rig::states(&out);
        assert_eq!(states.len(), 1);
        assert!(states[0].track.is_none() && states[0].queue.is_empty() && !states[0].playing);
        assert_eq!(states[0].video, Some(video("v", 12.0, false, 77.0)));

        // Nothing new from Watch mode: nothing is said again.
        rig.pass(20_000.0);
        assert!(Rig::states(&rig.sent()).is_empty());
        // Every time it tells (a pause, a seek, its 15 s), one report.
        rig.event(Event::Video(Some(video("v", 27.0, true, 99.0))));
        let out = rig.sent();
        assert_eq!(Rig::states(&out).last().unwrap().video.as_ref().map(|v| (v.position, v.paused)), Some((27.0, true)));

        // Closed: the video is gone from the report, the song is back.
        rig.pass(1000.0);
        rig.event(Event::Video(None));
        let out = rig.sent();
        let states = Rig::states(&out);
        assert_eq!(states.len(), 1);
        assert!(states[0].video.is_none() && states[0].track.as_ref().is_some_and(|track| track.id == "a"));
    }

    #[test]
    fn music_that_plays_keeps_its_track_beside_the_video() {
        let mut rig = Rig::playing("a");
        rig.join(None);
        rig.sent();
        rig.pass(1000.0);
        rig.event(Event::Video(Some(video("v", 5.0, true, 1.0))));
        let out = rig.sent();
        let state = Rig::states(&out).last().copied().expect("a report").clone();
        assert!(state.playing && state.track.is_some_and(|track| track.id == "a") && state.video.is_some());
    }

    #[test]
    fn a_video_another_device_had_is_offered_for_twelve_hours() {
        let mut rig = Rig::new(Snapshot::default());
        let mut phone = rig.phone(None, false, 0.0);
        phone.state.as_mut().unwrap().video = Some(video("v", 120.0, false, 5.0));
        phone.online = false;
        phone.since = 7_000.0;
        rig.join(Some(phone.clone()));
        let view = rig.view();
        assert!(view.resume.is_none(), "no song to go on with");
        assert_eq!(rig.driver.snapshot().remote, None, "a video makes no remote");
        let offer = view.watch.expect("its video is offered");
        assert_eq!((offer.device.as_str(), offer.name.as_str(), offer.id.as_str(), offer.title.as_str()), (PHONE, "iPhone", "v", "Video v"));
        assert_eq!((offer.position, offer.duration, offer.paused, offer.at, offer.left, offer.online), (120.0, 600.0, false, 5.0, 7_000.0, false));
        assert_eq!(offer.key, format!("{PHONE}/v"));

        // Thirteen hours later the list comes again: too old to offer.
        rig.pass(13.0 * 3_600_000.0);
        let me = rig.me();
        rig.event(Event::Devices(vec![me, phone.clone()]));
        assert!(rig.view().watch.is_none());

        // It has no video any more: nothing to offer.
        let mut rig = Rig::new(Snapshot::default());
        phone.state.as_mut().unwrap().video = None;
        rig.join(Some(phone));
        assert!(rig.view().watch.is_none());
    }
}
