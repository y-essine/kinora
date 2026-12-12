//! Kinora Connect on the desktop: this computer as one of the account's
//! devices. Signed in (by pairing with the phone, see [`auth`]), it is listed
//! to the account's other devices with what it plays, obeys them, and shows
//! and steers whichever of them has the music (see [`driver`]). The server's
//! side is `spikes/backend/docs/connect.md` (on the iOS branch).
//!
//! Three threads meet here: the DJ's (the [`driver::ConnectDriver`] around
//! the engine), one of a small runtime (the socket and the account's HTTP
//! calls), and Qt's (`crate::connect_bridge`, which reads [`view`] and
//! [`status`] when woken).
//!
//! `KQ_CONNECT=off`: none of it. `KQ_KINORA_API=<url>`: another server.
//! `KQ_CONNECT_DEMO=<scene>`: made-up devices and no network, for working on
//! the screens (`remote`: the phone plays; `idle`: the phone is off with a
//! song to go on with; anything else: the phone is there and silent).

pub mod auth;
pub mod driver;
pub mod proto;
pub mod socket;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use auth::{ApiError, Store};
use driver::{ConnectDriver, Event, Hooks, View};

use crate::engine::api::{Command, DjDriver};

/// What the screen shows of the account.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub signed_in: bool,
    pub user: String,
    /// This device's name.
    pub device: String,
    /// A pairing code is being tried.
    pub busy: bool,
    /// Why the last code did not work.
    pub error: String,
}

struct Shared {
    store: Arc<Store>,
    runtime: Option<tokio::runtime::Runtime>,
    events: Sender<Event>,
    view: Mutex<View>,
    pairing: Mutex<(bool, String)>,
    notices: Mutex<Vec<String>>,
    demo: bool,
}

static SHARED: OnceLock<Shared> = OnceLock::new();
/// Wakes the DJ's thread: an event waits for the driver.
static POKE: Mutex<Option<Sender<Command>>> = Mutex::new(None);
/// Tells the Qt side that [`view`], [`status`] or the notices changed.
static WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);

/// What the account's socket said that is not about devices (messages,
/// follows, what friends play: `docs/social.md`), as it came, until the
/// screen takes it.
static SOCIAL: Mutex<Vec<String>> = Mutex::new(Vec::new());
static SOCIAL_WAKE: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
/// More than this unread by the screen: the oldest go (it asks the server again anyway).
const SOCIAL_KEPT: usize = 200;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn wake() {
    if let Some(wake) = lock(&WAKE).as_ref() {
        wake();
    }
}

fn poke() {
    if let Some(commands) = lock(&POKE).as_ref() {
        let _ = commands.send(Command::Wake);
    }
}

/// Puts Kinora Connect in front of `driver`; with `KQ_CONNECT=off` it is
/// handed back as it is.
pub fn wrap(driver: Box<dyn DjDriver>) -> Box<dyn DjDriver> {
    if std::env::var("KQ_CONNECT").is_ok_and(|v| v == "off") || SHARED.get().is_some() {
        return driver;
    }
    let demo = std::env::var("KQ_CONNECT_DEMO").ok().filter(|scene| !scene.is_empty());
    let dir = crate::settings::default_path().parent().map(std::path::Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let base = std::env::var("KQ_KINORA_API").ok().filter(|base| base.starts_with("http")).unwrap_or_else(|| auth::DEFAULT_BASE.to_owned());
    let store = Arc::new(Store::open(dir, base.trim_end_matches('/').to_owned()));
    let (events, inbox) = std::sync::mpsc::channel::<Event>();
    let (out, outbox) = tokio::sync::mpsc::unbounded_channel();
    let ready = Arc::new(AtomicBool::new(demo.is_some()));

    let runtime = if demo.is_none() {
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).thread_name("kq-connect").enable_all().build();
        match runtime {
            Ok(runtime) => {
                let heard = events.clone();
                let hear: Arc<dyn Fn(Event) + Send + Sync> = Arc::new(move |event| {
                    let _ = heard.send(event);
                    poke();
                });
                runtime.spawn(socket::run(store.clone(), socket::Pace::default(), outbox, ready.clone(), hear));
                Some(runtime)
            }
            Err(e) => {
                eprintln!("Kinora Connect: no runtime: {e}");
                None
            }
        }
    } else {
        None
    };
    store.on_change(Box::new(wake));

    let (named, answers, is_demo) = (store.clone(), events.clone(), demo.is_some());
    let hooks = Hooks {
        send: Box::new(move |message| {
            if is_demo {
                // (The made-up devices do as they are told.)
                if let proto::Out::Command { id, .. } = message {
                    let _ = answers.send(Event::Ack { id, ok: true, error: None });
                }
                return true;
            }
            ready.load(Ordering::Acquire) && out.send(message).is_ok()
        }),
        publish: Box::new(|next| {
            if let Some(shared) = SHARED.get() {
                *lock(&shared.view) = next;
                wake();
            }
        }),
        notice: Box::new(|text| {
            if let Some(shared) = SHARED.get() {
                lock(&shared.notices).push(text);
                wake();
            }
        }),
        named: Box::new(move |name| named.adopt_name(name)),
        now: Box::new(auth::now_ms),
    };
    let me = store.device_id();
    if let Some(scene) = &demo {
        for event in demo_events(scene, &me, &store.device_name()) {
            let _ = events.send(event);
        }
    }
    let _ = SHARED.set(Shared {
        store,
        runtime,
        events,
        view: Mutex::new(View::default()),
        pairing: Mutex::new((false, String::new())),
        notices: Mutex::new(Vec::new()),
        demo: demo.is_some(),
    });
    Box::new(ConnectDriver::new(driver, me, inbox, hooks))
}

/// The made-up devices of `KQ_CONNECT_DEMO`.
fn demo_events(scene: &str, me: &str, name: &str) -> Vec<Event> {
    use proto::{Device, DeviceState, Track};
    let songs = crate::dj_bridge::demo_catalogue();
    let track = |index: usize| {
        let song = &songs[index % songs.len()];
        Track { id: song.id.clone(), title: song.title.clone(), artist: song.artist.clone(), cover: song.cover.clone(), duration: song.duration }
    };
    let now = auth::now_ms();
    let device = |id: &str, name: &str, kind: &str, online: bool, state: Option<DeviceState>| Device {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: kind.to_owned(),
        app: "kinora".to_owned(),
        play: true,
        online,
        state,
        since: now,
    };
    let playing = scene == "remote";
    let phone = DeviceState { track: Some(track(6)), position: 48.0, playing, at: now, volume: Some(0.7), queue: (7..12).map(track).collect(), mixing: false };
    let mut list = vec![device(me, name, "desktop", true, None)];
    match scene {
        "idle" => list.push(device("demo-phone", "Yessine’s iPhone", "phone", false, Some(phone))),
        "remote" => {
            list.push(device("demo-phone", "Yessine’s iPhone", "phone", true, Some(phone)));
            list.push(device("demo-pad", "iPad", "tablet", true, None));
        }
        _ => list.push(device("demo-phone", "Yessine’s iPhone", "phone", true, None)),
    }
    vec![Event::Up, Event::Devices(list)]
}

/// The account's tokens and its one HTTP client (every call to Kinora's
/// server goes through it); `None` without Kinora Connect.
pub fn store() -> Option<Arc<Store>> {
    SHARED.get().map(|shared| shared.store.clone())
}

/// Runs `work` on Kinora Connect's runtime, beside the socket. `false`:
/// there is none (the demo, or `KQ_CONNECT=off`), and nothing runs.
pub fn spawn(work: impl Future<Output = ()> + Send + 'static) -> bool {
    match SHARED.get().and_then(|shared| shared.runtime.as_ref()) {
        Some(runtime) => {
            runtime.spawn(work);
            true
        }
        None => false,
    }
}

/// The DJ's command channel, once it runs: events then wake it at once.
pub fn woken_by(commands: Sender<Command>) {
    *lock(&POKE) = Some(commands);
    poke();
}

/// Who to tell (on any thread) that there is something new to show.
pub fn on_wake(call: Box<dyn Fn() + Send>) {
    *lock(&WAKE) = Some(call);
}

/// `None`: this build runs without Kinora Connect.
pub fn status() -> Option<Status> {
    let shared = SHARED.get()?;
    let user = shared.store.user();
    let (busy, error) = lock(&shared.pairing).clone();
    Some(Status {
        signed_in: user.is_some() || shared.demo,
        user: user.map(|user| user.label()).unwrap_or_else(|| if shared.demo { "demo".to_owned() } else { String::new() }),
        device: shared.store.device_name(),
        busy,
        error,
    })
}

pub fn view() -> View {
    SHARED.get().map(|shared| lock(&shared.view).clone()).unwrap_or_default()
}

pub fn take_notices() -> Vec<String> {
    SHARED.get().map(|shared| std::mem::take(&mut *lock(&shared.notices))).unwrap_or_default()
}

/// From the socket: one social event, as its JSON.
pub fn pushed(event: String) {
    {
        let mut waiting = lock(&SOCIAL);
        if waiting.len() >= SOCIAL_KEPT {
            waiting.remove(0);
        }
        waiting.push(event);
    }
    if let Some(wake) = lock(&SOCIAL_WAKE).as_ref() {
        wake();
    }
}

/// Who to tell (on any thread) that [`take_social`] has something.
pub fn on_social(call: Box<dyn Fn() + Send>) {
    *lock(&SOCIAL_WAKE) = Some(call);
}

pub fn take_social() -> Vec<String> {
    std::mem::take(&mut *lock(&SOCIAL))
}

/// Something asked on the screen, for the driver.
pub fn act(event: Event) {
    if let Some(shared) = SHARED.get() {
        let _ = shared.events.send(event);
        poke();
    }
}

fn why(error: &ApiError) -> String {
    match error {
        ApiError::Offline => "Can’t reach Kinora. Check the connection and try again.".to_owned(),
        ApiError::Status(401 | 403 | 404, _) => "That code didn’t work. Codes last 5 minutes and work once: make a new one on the phone.".to_owned(),
        ApiError::Status(429, _) => "Too many tries from here. Wait a while, then try again.".to_owned(),
        ApiError::Status(status, said) if said.is_empty() => format!("Kinora answered with an error ({status})."),
        ApiError::Status(_, said) => format!("Kinora says: {said}."),
        ApiError::SignedOut => "Not signed in.".to_owned(),
    }
}

/// A pairing code as typed: its six letters and digits, in capitals.
pub fn tidy_code(typed: &str) -> Option<String> {
    let code: String = typed.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    (code.len() == 6).then_some(code)
}

/// Signs this computer in with the code the phone shows.
pub fn pair(typed: &str) {
    let Some(shared) = SHARED.get() else { return };
    let Some(runtime) = &shared.runtime else { return };
    let Some(code) = tidy_code(typed) else {
        *lock(&shared.pairing) = (false, "The code is 6 letters and digits.".to_owned());
        return wake();
    };
    {
        let mut pairing = lock(&shared.pairing);
        if pairing.0 {
            return;
        }
        *pairing = (true, String::new());
    }
    wake();
    runtime.spawn(async move {
        let done = shared.store.claim(&code).await;
        *lock(&shared.pairing) = (false, done.err().map(|e| why(&e)).unwrap_or_default());
        wake();
    });
}

pub fn clear_error() {
    if let Some(shared) = SHARED.get() {
        let mut pairing = lock(&shared.pairing);
        if !pairing.1.is_empty() {
            pairing.1.clear();
            drop(pairing);
            wake();
        }
    }
}

pub fn sign_out() {
    let Some(shared) = SHARED.get() else { return };
    let Some(runtime) = &shared.runtime else { return };
    runtime.spawn(shared.store.sign_out());
}

/// Renames this device, for every device of the account.
pub fn rename(name: &str) {
    let Some(shared) = SHARED.get() else { return };
    let Some(runtime) = &shared.runtime else { return };
    let name = name.to_owned();
    runtime.spawn(async move {
        if shared.store.rename(&name).await.is_err() {
            lock(&shared.notices).push("Couldn’t rename this device".to_owned());
            wake();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_code_is_tidied() {
        assert_eq!(tidy_code(" ab3-d9z "), Some("AB3D9Z".to_owned()));
        assert_eq!(tidy_code("abc"), None);
        assert_eq!(tidy_code("abcdefg"), None);
    }

    #[test]
    fn the_demo_scenes_list_this_device_first() {
        for (scene, others, online) in [("remote", 2, true), ("idle", 1, false), ("here", 1, true)] {
            let events = demo_events(scene, "me", "This one");
            let Event::Devices(list) = &events[1] else { panic!("no list") };
            assert_eq!(list[0].id, "me");
            assert_eq!(list.len() - 1, others);
            assert_eq!(list[1].online, online);
        }
    }
}
