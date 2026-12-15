//! Keeps the screen awake while a video plays: asks the desktop not to dim,
//! lock or sleep on idle, and lets it again the moment the video pauses.
//!
//! Over D-Bus, the way every desktop takes it from a player that draws into
//! its own window: `org.freedesktop.ScreenSaver.Inhibit` (hypridle, KDE,
//! GNOME's shim), else the desktop portal's `Inhibit` (flag 8: idle). The
//! desktop drops the request by itself should the app die. One thread owns
//! the connection and does the asking, so the UI never waits on the bus;
//! nothing is connected until the first video plays. `KQ_NO_INHIBIT` turns
//! it off (tests and demos must not keep anyone's screen awake).

use std::sync::Mutex;
use std::sync::mpsc::{Sender, channel};

static WISHES: Mutex<Option<Sender<bool>>> = Mutex::new(None);

/// Whether the screen should stay awake from now on. Cheap, from any thread.
pub fn keep_awake(on: bool) {
    if std::env::var_os("KQ_NO_INHIBIT").is_some() {
        return;
    }
    let mut wishes = WISHES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if wishes.is_none() {
        if !on {
            return;
        }
        let (sender, receiver) = channel();
        let spawned = std::thread::Builder::new().name("kq-idle".into()).spawn(move || imp::run(receiver));
        if spawned.is_err() {
            return;
        }
        *wishes = Some(sender);
    }
    if let Some(sender) = wishes.as_ref() {
        let _ = sender.send(on);
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use std::collections::HashMap;
    use std::sync::mpsc::Receiver;

    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, Value};

    const WHY: &str = "Playing a video";

    /// What was asked for, and how to take it back.
    enum Held {
        ScreenSaver(u32),
        Portal(OwnedObjectPath),
    }

    fn screen_saver(bus: &Connection) -> zbus::Result<Proxy<'static>> {
        Proxy::new(bus, "org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver", "org.freedesktop.ScreenSaver")
    }

    fn hold(bus: &Connection) -> Option<Held> {
        if let Ok(cookie) = screen_saver(bus).and_then(|saver| saver.call::<_, _, u32>("Inhibit", &("Kinora", WHY))) {
            return Some(Held::ScreenSaver(cookie));
        }
        let portal = Proxy::new(bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Inhibit").ok()?;
        let options: HashMap<&str, Value<'_>> = HashMap::from([("reason", Value::from(WHY))]);
        portal.call::<_, _, OwnedObjectPath>("Inhibit", &("", 8u32, options)).ok().map(Held::Portal)
    }

    fn release(bus: &Connection, held: Held) {
        match held {
            Held::ScreenSaver(cookie) => {
                let _ = screen_saver(bus).and_then(|saver| saver.call::<_, _, ()>("UnInhibit", &(cookie,)));
            }
            Held::Portal(request) => {
                let _ = Proxy::new(bus, "org.freedesktop.portal.Desktop", request, "org.freedesktop.portal.Request")
                    .and_then(|request| request.call::<_, _, ()>("Close", &()));
            }
        }
    }

    pub fn run(wishes: Receiver<bool>) {
        let Ok(bus) = Connection::session() else {
            return eprintln!("Idle: no session bus, the screen may dim during a video");
        };
        let mut held = None;
        let mut warned = false;
        while let Ok(mut on) = wishes.recv() {
            // Only the last wish counts.
            while let Ok(newer) = wishes.try_recv() {
                on = newer;
            }
            match (on, held.take()) {
                (true, None) => {
                    held = hold(&bus);
                    if held.is_none() && !std::mem::replace(&mut warned, true) {
                        eprintln!("Idle: the desktop takes no request to stay awake, the screen may dim during a video");
                    }
                }
                (true, kept) => held = kept,
                (false, Some(kept)) => release(&bus, kept),
                (false, None) => {}
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub fn run(wishes: std::sync::mpsc::Receiver<bool>) {
        while wishes.recv().is_ok() {}
    }
}
