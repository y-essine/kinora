//! Spike: a two-deck Kinora player in Qt Quick, on libmpv and `kinora-core`.

mod bridge;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QUrl};

unsafe extern "C" {
    /// Selects OpenGL for Qt Quick; must run before the application exists.
    fn kq_setup();
}

fn main() {
    // SAFETY: takes no arguments and runs once, before any Qt object is created.
    unsafe { kq_setup() };

    let mut app = QGuiApplication::new();
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/org/kinora/spike/qml/Main.qml"));
    }
    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
