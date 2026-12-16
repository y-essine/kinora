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
    /// The email the account can be found by; "" when it has none.
    pub email: String,
    /// The email being typed in: to sign in with, or to add to the account.
    pub mail: Mail,
}

/// Where the two steps of an email are (the address, then the code mailed to it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mail {
    pub busy: bool,
    /// The address a code went to; "" before that.
    pub sent: String,
    pub error: String,
}

struct Shared {
    store: Arc<Store>,
    runtime: Option<tokio::runtime::Runtime>,
    events: Sender<Event>,
    view: Mutex<View>,
    pairing: Mutex<(bool, String)>,
    mail: Mutex<Mail>,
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
        mail: Mutex::new(Mail::default()),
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
    let phone = DeviceState { track: Some(track(6)), position: 48.0, playing, at: now, volume: Some(0.7), queue: (7..12).map(track).collect(), mixing: false, video: None };
    let mut list = vec![device(me, name, "desktop", true, None)];
    match scene {
        "idle" => list.push(device("demo-phone", "Yessine’s iPhone", "phone", false, Some(phone))),
        "remote" => {
            list.push(device("demo-phone", "Yessine’s iPhone", "phone", true, Some(phone)));
            list.push(device("demo-pad", "iPad", "tablet", true, None));
        }
        // `watch` or `watch:ID`: the phone is off, with a video left 40 minutes ago.
        scene if scene == "watch" || scene.starts_with("watch:") => {
            let id = scene.strip_prefix("watch:").unwrap_or("demo-06-a");
            let mut video = demo_video(id, now - 40.0 * 60_000.0);
            // (As the server keeps a device that left: paused where it was.)
            video.paused = true;
            let mut phone = device("demo-phone", "Yessine’s iPhone", "phone", false, Some(DeviceState { at: video.at, video: Some(video), ..DeviceState::default() }));
            phone.since = now - 39.0 * 60_000.0;
            list.push(phone);
        }
        _ => list.push(device("demo-phone", "Yessine’s iPhone", "phone", true, None)),
    }
    vec![Event::Up, Event::Devices(list)]
}

/// A video of Watch mode's made-up feed (`KQ_WATCH_DEMO`), as a device would report it.
fn demo_video(id: &str, at: f64) -> proto::Video {
    let feed = std::env::var_os("KQ_WATCH_DEMO").map(std::path::PathBuf::from);
    let clips = feed
        .as_ref()
        .and_then(|dir| std::fs::read_to_string(dir.join("feed.json")).ok())
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .map(|feed| feed["clips"].clone());
    let clip = clips.as_ref().and_then(|clips| clips.as_array()?.iter().find(|clip| clip["id"] == id)).cloned().unwrap_or_default();
    let text = |key: &str| clip[key].as_str().unwrap_or("").to_owned();
    proto::Video {
        id: id.to_owned(),
        title: if clip.is_null() { "A video from the phone".to_owned() } else { text("title") },
        channel: text("channel"),
        thumb: feed.filter(|_| !text("thumb").is_empty()).map(|dir| format!("file://{}", dir.join(text("thumb")).display())),
        position: 48.0,
        duration: clip["seconds"].as_f64().unwrap_or(150.0),
        paused: false,
        at,
    }
}

/// This device's video in Watch mode, for the account's other devices
/// (`None`: it was closed). Goes out with the next report.
pub fn share_video(video: Option<proto::Video>) {
    act(Event::Video(video));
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
        email: user.as_ref().and_then(|user| user.email.clone()).unwrap_or_default(),
        mail: lock(&shared.mail).clone(),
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

/// An email address, as far as it can be told here.
pub fn email_ok(typed: &str) -> bool {
    let typed = typed.trim();
    let Some((who, host)) = typed.split_once('@') else { return false };
    let dot = host.rfind('.').is_some_and(|at| at > 0 && at + 1 < host.len());
    !who.is_empty() && dot && !host.contains('@') && !typed.contains(char::is_whitespace) && typed.len() <= 254
}

/// Why a step of an email did not work, as the phone says it. `adding`:
/// the email is being put on the account (else it is used to sign in).
pub fn mail_why(error: &ApiError, adding: bool) -> String {
    match error {
        ApiError::Offline => "Kinora’s server can’t be reached. Check the connection.".to_owned(),
        ApiError::Status(429, _) => "Too many tries. Wait a little.".to_owned(),
        ApiError::Status(409, _) if adding => "Another account already has that email.".to_owned(),
        ApiError::Status(404, _) if !adding => "No Kinora account has that email.".to_owned(),
        ApiError::Status(401, _) if !adding => "That code is wrong or expired.".to_owned(),
        ApiError::SignedOut => "Not signed in.".to_owned(),
        ApiError::Status(_, said) if said.is_empty() => "Something went wrong".to_owned(),
        ApiError::Status(_, said) => {
            // (The server's own words: "That code is wrong or expired.")
            let mut said = said.clone();
            if let Some(first) = said.get(..1) {
                let upper = first.to_uppercase();
                said.replace_range(..1, &upper);
            }
            said
        }
    }
}

/// One step of an email, on the runtime: `work` is the call, `then` what a
/// success changes.
fn mail_step<F>(shared: &'static Shared, adding: bool, work: F, then: impl FnOnce(&mut Mail) + Send + 'static)
where
    F: Future<Output = Result<(), ApiError>> + Send + 'static,
{
    let Some(runtime) = &shared.runtime else { return };
    {
        let mut mail = lock(&shared.mail);
        if mail.busy {
            return;
        }
        mail.busy = true;
        mail.error.clear();
    }
    wake();
    runtime.spawn(async move {
        let done = work.await;
        {
            let mut mail = lock(&shared.mail);
            mail.busy = false;
            match done {
                Ok(()) => then(&mut mail),
                Err(e) => mail.error = mail_why(&e, adding),
            }
        }
        wake();
    });
}

/// Step 1: mails a code to `typed`. Signed out, it must be an account's
/// email (to sign in with); signed in, it is put on the account.
pub fn mail_send(typed: &str) {
    let Some(shared) = SHARED.get() else { return };
    let email = typed.trim().to_owned();
    if !email_ok(&email) {
        lock(&shared.mail).error = "That doesn’t look like an email.".to_owned();
        return wake();
    }
    let adding = shared.store.signed_in();
    let to = email.clone();
    let work = async move { if adding { shared.store.add_email(&to).await } else { shared.store.request_code(&to).await } };
    mail_step(shared, adding, work, move |mail| mail.sent = email);
}

/// Step 2: the 6 digits that were mailed.
pub fn mail_confirm(typed: &str) {
    let Some(shared) = SHARED.get() else { return };
    let code: String = typed.chars().filter(char::is_ascii_digit).collect();
    let email = lock(&shared.mail).sent.clone();
    if email.is_empty() {
        return;
    }
    if code.len() != 6 {
        lock(&shared.mail).error = "The code is 6 digits.".to_owned();
        return wake();
    }
    let adding = shared.store.signed_in();
    let work = async move {
        if adding {
            shared.store.confirm_email(&email, &code).await?;
            lock(&shared.notices).push("Email added".to_owned());
        } else {
            shared.store.verify_code(&email, &code).await?;
        }
        Ok(())
    };
    mail_step(shared, adding, work, |mail| *mail = Mail::default());
}

/// Back to the first step, with nothing said.
pub fn mail_reset() {
    if let Some(shared) = SHARED.get() {
        let mut mail = lock(&shared.mail);
        if !mail.busy && *mail != Mail::default() {
            *mail = Mail::default();
            drop(mail);
            wake();
        }
    }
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
    fn an_email_is_told_from_something_else() {
        for good in ["dana@example.com", " a.b+c@mail.example.org "] {
            assert!(email_ok(good), "{good}");
        }
        for bad in ["", "dana", "dana@", "@example.com", "dana@example", "dana@.com", "dana@example.", "da na@example.com", "a@b@c.com"] {
            assert!(!email_ok(bad), "{bad}");
        }
    }

    #[test]
    fn what_went_wrong_with_an_email_is_said_as_on_the_phone() {
        let status = |status: u16, said: &str| ApiError::Status(status, said.to_owned());
        // Signing in.
        assert_eq!(mail_why(&status(404, "not found"), false), "No Kinora account has that email.");
        assert_eq!(mail_why(&status(401, "unauthorized"), false), "That code is wrong or expired.");
        // Adding one to the account.
        assert_eq!(mail_why(&status(409, "conflict"), true), "Another account already has that email.");
        assert_eq!(mail_why(&status(400, "That code is wrong or expired."), true), "That code is wrong or expired.");
        // Either.
        assert_eq!(mail_why(&status(429, "too many requests"), false), "Too many tries. Wait a little.");
        assert_eq!(mail_why(&status(429, ""), true), "Too many tries. Wait a little.");
        assert_eq!(mail_why(&ApiError::Offline, true), "Kinora’s server can’t be reached. Check the connection.");
        assert_eq!(mail_why(&status(400, "that is not an email"), false), "That is not an email");
        assert_eq!(mail_why(&status(500, ""), true), "Something went wrong");
    }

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
