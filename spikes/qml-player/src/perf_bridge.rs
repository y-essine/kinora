//! What QML sees of the performance tier (`PerfController`, made once by
//! `Theme.qml`): Full or Light, the user's choice, and why Automatic picked
//! what it did. See `crate::perf`.

use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};

use cxx_qt::Threading;
use cxx_qt_lib::QString;

use crate::perf;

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
        /// Light is on: draw and fetch less.
        #[qproperty(bool, light)]
        /// "auto", "full" or "light": what Settings › Performance shows as picked.
        #[qproperty(QString, choice)]
        /// "light" or "full" while `KQ_TIER` decides (the choice then does nothing); "" otherwise.
        #[qproperty(QString, forced)]
        /// What Automatic would pick.
        #[qproperty(bool, auto_light)]
        /// Why (one reason a line); when Automatic is Full, what was seen of the machine.
        #[qproperty(QString, reasons)]
        /// One line on the machine.
        #[qproperty(QString, summary)]
        type PerfController = super::PerfControllerRust;

        #[qinvokable]
        fn choose(self: Pin<&mut PerfController>, choice: &QString);
        /// mpv's `hwdec-current` for a video that plays.
        #[qinvokable]
        fn saw_decoder(self: Pin<&mut PerfController>, hwdec: &QString);
    }

    impl cxx_qt::Threading for PerfController {}
    impl cxx_qt::Initialize for PerfController {}
}

#[derive(Default)]
pub struct PerfControllerRust {
    light: bool,
    choice: QString,
    forced: QString,
    auto_light: bool,
    reasons: QString,
    summary: QString,
}

/// A refresh is already on its way to the Qt thread.
static PENDING: AtomicBool = AtomicBool::new(false);

impl cxx_qt::Initialize for qobject::PerfController {
    fn initialize(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        perf::on_change(Box::new(move || {
            if !PENDING.swap(true, Ordering::AcqRel) {
                let queued = thread.queue(|controller: Pin<&mut qobject::PerfController>| {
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

impl qobject::PerfController {
    fn refresh(mut self: Pin<&mut Self>) {
        let report = perf::report();
        self.as_mut().set_choice(QString::from(report.choice.name()));
        self.as_mut().set_forced(QString::from(report.forced.as_str()));
        self.as_mut().set_auto_light(report.auto.light);
        self.as_mut().set_reasons(QString::from(report.auto.reasons.join("\n").as_str()));
        self.as_mut().set_summary(QString::from(report.summary.as_str()));
        self.as_mut().set_light(report.light);
    }

    pub fn choose(mut self: Pin<&mut Self>, choice: &QString) {
        if let Some(choice) = perf::Choice::from_name(&choice.to_string()) {
            perf::choose(choice);
        }
        // (Said at once, not only when the listener's turn comes.)
        self.as_mut().refresh();
    }

    pub fn saw_decoder(self: Pin<&mut Self>, hwdec: &QString) {
        perf::saw_decoder(&hwdec.to_string());
    }
}

/// What draws the window (`GL_RENDERER`), from the render thread once the first frame is drawn.
///
/// # Safety
/// `renderer` is null or a NUL-terminated string that lives for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kq_perf_renderer(renderer: *const std::ffi::c_char) {
    if renderer.is_null() {
        return;
    }
    // SAFETY: the caller hands a valid C string (see above).
    let text = unsafe { std::ffi::CStr::from_ptr(renderer) }.to_string_lossy().into_owned();
    // (Off the render thread: the listeners may take locks the Qt thread holds.)
    let _ = std::thread::Builder::new().name("kq-perf".into()).spawn(move || perf::set_renderer(&text));
}
