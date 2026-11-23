//! Spike: Kinora's DJ in Qt Quick, on libmpv and `kinora-core`.
//!
//! `KQ_DJ_DEMO[=scene]` runs the DJ screen on made-up data (no sound, no
//! network); `KQ_TEST=A,B` or `KQ_TWO_DECK` opens the earlier two-deck test
//! screen; `KQ_QML_DIR` loads the QML from that folder instead of the binary.

mod bridge;
#[allow(dead_code)]
mod dj_bridge;
#[allow(dead_code)]
mod engine;
#[allow(dead_code)]
mod media_session;
#[allow(dead_code)]
mod services;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};

unsafe extern "C" {
    /// Selects OpenGL for Qt Quick; must run before the application exists.
    fn kq_setup();
}

/// The DJ the screen drives. The demo for now; the real engine is installed
/// here once it exists (`DjHost::spawn(Box::new(engine))`), and whatever else
/// follows it (MPRIS) takes its `commands` and `latest` from the same host.
fn install_dj() {
    if let Ok(scene) = std::env::var("KQ_DJ_DEMO") {
        let demo = dj_bridge::DemoDriver::from_env(&scene);
        dj_bridge::install_host(dj_bridge::DjHost::spawn(Box::new(demo)));
    }
}

fn main() {
    // SAFETY: takes no arguments and runs once, before any Qt object is created.
    unsafe { kq_setup() };

    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let screen = if set("KQ_TEST") || set("KQ_TWO_DECK") {
        "TwoDeck.qml"
    } else {
        install_dj();
        "Main.qml"
    };
    let url = match std::env::var("KQ_QML_DIR") {
        Ok(dir) if !dir.is_empty() => format!("file://{dir}/{screen}"),
        _ => format!("qrc:/qt/qml/org/kinora/spike/qml/{screen}"),
    };

    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(&QString::from(url.as_str())));
    }
    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
