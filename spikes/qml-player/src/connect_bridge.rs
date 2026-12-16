//! What QML sees of Kinora Connect (`ConnectController`): the Kinora account
//! (pairing with the phone, signing out, this device's name), the account's
//! devices with what each plays, and moving playback between them. The
//! music itself (whose song the player shows, where its buttons go) is the
//! DJ's: see `crate::connect::driver`.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::connect::{self, driver::Event};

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
        /// This build has Kinora Connect.
        #[qproperty(bool, available)]
        #[qproperty(bool, signed_in)]
        #[qproperty(QString, user_name)]
        /// This device's name, as the account's other devices see it.
        #[qproperty(QString, device_name)]
        /// A pairing code is being tried.
        #[qproperty(bool, pairing)]
        /// Why the last code did not work; "" otherwise.
        #[qproperty(QString, pair_error)]
        /// The email the account can be found by; "" when it has none.
        #[qproperty(QString, email)]
        /// An email is being worked on (to sign in with, or to add): a call
        /// is under way, the address a code went to ("" before), and why
        /// the last step did not work ("" otherwise).
        #[qproperty(bool, mail_busy)]
        #[qproperty(QString, mail_sent)]
        #[qproperty(QString, mail_error)]
        /// The server lists this device.
        #[qproperty(bool, live)]
        /// Another device of the account is online.
        #[qproperty(bool, has_others)]
        /// This device first, then the others: `id`, `name`, `kind`, `me`,
        /// `online`, `play`, `playing`, `title`, `artist`, `cover`, `volume`
        /// (0..1 as a slider shows it; -1: not known), `source` (the music
        /// is there).
        #[qproperty(QString, devices_json)]
        /// The device this one is a remote for; "" when it is none.
        #[qproperty(QString, remote_id)]
        #[qproperty(QString, remote_name)]
        #[qproperty(QString, remote_kind)]
        /// The device playback is moving to; "" when it is not moving.
        #[qproperty(QString, moving)]
        /// A song another device had, to go on with here (`id`, `name`,
        /// `kind`, `title`, `artist`, `cover`, `key`); "" when there is none.
        #[qproperty(QString, resume_json)]
        /// A video another device has or had open, to go on with here
        /// (`device`, `name`, `kind`, `online`, `id`, `title`, `channel`,
        /// `thumb`, `position`, `duration`, `paused`, `at`, `left`, `key`);
        /// "" when there is none.
        #[qproperty(QString, watch_json)]
        type ConnectController = super::ConnectControllerRust;

        /// One line to tell the listener ("<device> isn't answering").
        #[qsignal]
        fn notice(self: Pin<&mut ConnectController>, text: QString);

        /// Signs in with the code a signed-in device shows.
        #[qinvokable]
        fn pair(self: Pin<&mut ConnectController>, code: &QString);
        #[qinvokable]
        fn clear_pair_error(self: Pin<&mut ConnectController>);
        #[qinvokable]
        fn sign_out(self: Pin<&mut ConnectController>);
        /// Mails a code to this address: signed out, to sign in with the
        /// account that has it; signed in, to put it on the account.
        #[qinvokable]
        fn mail_send(self: Pin<&mut ConnectController>, email: &QString);
        /// The 6 digits that were mailed.
        #[qinvokable]
        fn mail_confirm(self: Pin<&mut ConnectController>, code: &QString);
        /// Back to the address, with nothing said.
        #[qinvokable]
        fn mail_reset(self: Pin<&mut ConnectController>);
        /// Renames this device for the whole account.
        #[qinvokable]
        fn rename(self: Pin<&mut ConnectController>, name: &QString);
        /// Moves playback to a device (this one: "play here").
        #[qinvokable]
        fn play_on(self: Pin<&mut ConnectController>, id: &QString);
        /// Goes on here with the song a device had.
        #[qinvokable]
        fn resume_from(self: Pin<&mut ConnectController>, id: &QString);
        /// A device's volume, 0..1 as a slider shows it.
        #[qinvokable]
        fn set_volume(self: Pin<&mut ConnectController>, id: &QString, level: f64);
    }

    impl cxx_qt::Threading for ConnectController {}
    impl cxx_qt::Initialize for ConnectController {}
}

#[derive(Default)]
pub struct ConnectControllerRust {
    available: bool,
    signed_in: bool,
    user_name: QString,
    device_name: QString,
    pairing: bool,
    pair_error: QString,
    email: QString,
    mail_busy: bool,
    mail_sent: QString,
    mail_error: QString,
    live: bool,
    has_others: bool,
    devices_json: QString,
    remote_id: QString,
    remote_name: QString,
    remote_kind: QString,
    moving: QString,
    resume_json: QString,
    watch_json: QString,

    shown: Option<(connect::Status, connect::driver::View)>,
}

/// A refresh is already on its way to the Qt thread.
static PENDING: AtomicBool = AtomicBool::new(false);

fn qs(text: &str) -> QString {
    QString::from(text)
}

impl cxx_qt::Initialize for qobject::ConnectController {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().set_devices_json(qs("[]"));
        if connect::status().is_none() {
            return;
        }
        self.as_mut().set_available(true);
        let thread = self.qt_thread();
        connect::on_wake(Box::new(move || {
            if !PENDING.swap(true, Ordering::AcqRel) {
                let queued = thread.queue(|controller: Pin<&mut qobject::ConnectController>| {
                    PENDING.store(false, Ordering::Release);
                    controller.refresh();
                });
                if queued.is_err() {
                    PENDING.store(false, Ordering::Release);
                }
            }
        }));
        self.refresh();
    }
}

impl qobject::ConnectController {
    /// Brings the properties up to what is known now; only what changed is said.
    fn refresh(mut self: Pin<&mut Self>) {
        for text in connect::take_notices() {
            self.as_mut().notice(qs(&text));
        }
        let Some(status) = connect::status() else { return };
        let view = connect::view();
        if self.shown.as_ref().is_some_and(|(s, v)| *s == status && *v == view) {
            return;
        }
        let (old_status, old_view) = self.as_mut().rust_mut().shown.take().unzip();
        if old_status.as_ref() != Some(&status) {
            self.as_mut().set_signed_in(status.signed_in);
            self.as_mut().set_user_name(qs(&status.user));
            self.as_mut().set_device_name(qs(&status.device));
            self.as_mut().set_pairing(status.busy);
            self.as_mut().set_pair_error(qs(&status.error));
            self.as_mut().set_email(qs(&status.email));
            self.as_mut().set_mail_busy(status.mail.busy);
            self.as_mut().set_mail_sent(qs(&status.mail.sent));
            self.as_mut().set_mail_error(qs(&status.mail.error));
        }
        if old_view.as_ref() != Some(&view) {
            let old = old_view.unwrap_or_default();
            // (The setters say nothing when the value is the same.)
            self.as_mut().set_live(view.live);
            self.as_mut().set_has_others(view.live && view.others);
            if old.devices != view.devices || self.devices_json.is_empty() {
                self.as_mut().set_devices_json(qs(&serde_json::to_string(&view.devices).unwrap_or_else(|_| "[]".to_owned())));
            }
            self.as_mut().set_remote_id(qs(&view.remote_id));
            self.as_mut().set_remote_name(qs(&view.remote_name));
            self.as_mut().set_remote_kind(qs(&view.remote_kind));
            self.as_mut().set_moving(qs(&view.moving));
            if old.resume != view.resume {
                let json = view.resume.as_ref().and_then(|resume| serde_json::to_string(resume).ok()).unwrap_or_default();
                self.as_mut().set_resume_json(qs(&json));
            }
            if old.watch != view.watch {
                let json = view.watch.as_ref().and_then(|offer| serde_json::to_string(offer).ok()).unwrap_or_default();
                self.as_mut().set_watch_json(qs(&json));
            }
        }
        self.as_mut().rust_mut().shown = Some((status, view));
    }

    pub fn pair(self: Pin<&mut Self>, code: &QString) {
        connect::pair(&code.to_string());
    }

    pub fn clear_pair_error(self: Pin<&mut Self>) {
        connect::clear_error();
    }

    pub fn mail_send(self: Pin<&mut Self>, email: &QString) {
        connect::mail_send(&email.to_string());
    }

    pub fn mail_confirm(self: Pin<&mut Self>, code: &QString) {
        connect::mail_confirm(&code.to_string());
    }

    pub fn mail_reset(self: Pin<&mut Self>) {
        connect::mail_reset();
    }

    pub fn sign_out(self: Pin<&mut Self>) {
        connect::sign_out();
    }

    pub fn rename(self: Pin<&mut Self>, name: &QString) {
        connect::rename(&name.to_string());
    }

    pub fn play_on(self: Pin<&mut Self>, id: &QString) {
        connect::act(Event::PlayOn(id.to_string()));
    }

    pub fn resume_from(self: Pin<&mut Self>, id: &QString) {
        connect::act(Event::PlayHere(id.to_string()));
    }

    pub fn set_volume(self: Pin<&mut Self>, id: &QString, level: f64) {
        connect::act(Event::Volume(id.to_string(), level));
    }
}
