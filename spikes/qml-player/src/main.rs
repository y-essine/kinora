//! Spike: Kinora's DJ in Qt Quick, on libmpv and `kinora-core`.
//!
//! `KQ_DJ_SEED` starts the DJ from a video or playlist link; `KQ_DJ_DEMO[=scene]`
//! runs the DJ screen on made-up data (no sound, no network); `KQ_TEST=A,B` or
//! `KQ_TWO_DECK` opens the earlier two-deck test screen; `KQ_QML_DIR` loads the
//! QML from that folder instead of the binary.

mod account;
mod analysis;
mod audio_cache;
mod bridge;
#[allow(dead_code)]
mod connect;
#[allow(dead_code)]
mod connect_bridge;
#[allow(dead_code)]
mod decks_bridge;
mod devlog;
#[allow(dead_code)]
mod idle;
#[allow(dead_code)]
mod dj_bridge;
mod key;
#[allow(dead_code)]
mod engine;
mod local_services;
#[allow(dead_code)]
mod fixture_dj;
#[allow(dead_code)]
mod library;
#[allow(dead_code)]
mod library_bridge;
#[allow(dead_code)]
mod media_session;
#[allow(dead_code)]
mod mylib;
#[allow(dead_code)]
mod mylib_bridge;
#[allow(dead_code)]
mod mylib_sync;
mod resolver;
#[allow(dead_code)]
mod services;
#[allow(dead_code)]
mod social_bridge;
mod sources;
mod timing;
mod tracks;
#[allow(dead_code)]
mod waveform;
#[allow(dead_code)]
mod settings;
#[allow(dead_code)]
mod marks;
mod perf;
#[allow(dead_code)]
mod perf_bridge;
#[allow(dead_code)]
mod structure;
mod vocal;
#[allow(dead_code)]
mod sponsor;
#[allow(dead_code)]
mod dearrow;
#[allow(dead_code)]
mod offline;
#[allow(dead_code)]
mod watch;
#[allow(dead_code)]
mod watch_bridge;

use std::path::PathBuf;
use std::sync::Arc;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QString, QUrl};
use engine::api::{Command, DjDriver};
use engine::decode::MpvDecoder;
use engine::dj::DjEngine;
use engine::mpv_deck::MpvDeck;
use media_session::MediaSession;
use services::CoreServices;

/// Linear amplitude: 40 % on the loudness slider.
const START_VOLUME: f64 = 0.064;
/// The mix length (bars) until one is set.
const START_FADE_BARS: u32 = 8;

unsafe extern "C" {
    /// Selects OpenGL for Qt Quick; must run before the application exists.
    fn kq_setup();
    /// Brings the window up, from any thread.
    fn kq_raise();
    /// Quits the application, from any thread.
    fn kq_quit();
}

fn cache_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KQ_CACHE") {
        return dir.into();
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("kinora-qml")
}

fn real_engine() -> Result<Box<dyn DjDriver>, String> {
    if let Some(engine) = fixture_dj::from_env() {
        return engine;
    }
    let services = CoreServices::new(cache_dir(), account::Account::shared(), Arc::new(MpvDecoder))?;
    let services: Arc<dyn engine::api::Services> = match std::env::var_os("KQ_LOCAL_TRACKS") {
        Some(folder) => Arc::new(local_services::LocalServices { folder: folder.into(), real: services }),
        None => {
            // Python and yt-dlp load in the background; the Decks view finds
            // a song's whole file when there is one.
            services.warm_up();
            decks_bridge::set_streams(services.streams());
            let services = Arc::new(services);
            // The liked songs are kept in its audio cache, to play without a connection.
            mylib_sync::install_engine(services.clone());
            services
        }
    };
    let mut engine = DjEngine::new(MpvDeck::new()?, MpvDeck::new()?, services);
    // What the user set last time; the first launch starts at a calm volume.
    let path = settings::default_path();
    let saved = settings::Settings::load(&path);
    engine.command(Command::SetMaster(saved.volume.unwrap_or(START_VOLUME)));
    if let Some(bars) = saved.fade_bars {
        engine.command(Command::SetFadeBars(bars));
    } else if let Some(seconds) = saved.crossfade {
        engine.command(Command::SetCrossfade(seconds));
    } else {
        // (Eight bars unless set otherwise: four were heard as sudden.)
        engine.command(Command::SetFadeBars(START_FADE_BARS));
    }
    if let Some(on) = saved.match_beats {
        engine.command(Command::SetMatchBeats(on));
    }
    if let Some(on) = saved.start_on_beat {
        engine.command(Command::SetStartOnBeat(on));
    }
    if let Some(transition) = saved.transition {
        engine.command(Command::SetTransition(transition));
    }
    if let Some(energy) = saved.energy {
        engine.command(Command::SetEnergy(energy));
    }
    // (The dev log is on unless turned off: a mix heard wrong can be looked up.)
    engine.command(Command::SetDevLog(saved.dev_log.unwrap_or_default()));
    // (Which build: the installed one keeps a VERSION file beside bin/.)
    let version = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(exe.parent()?.parent()?.join("VERSION")).ok())
        .unwrap_or_else(|| "(a dev build)".to_owned());
    devlog::line("app", &format!("start {} | settings {saved:?}", version.trim()));
    // From here on, only what differs from this is written.
    dj_bridge::keep_settings_with(settings::Saver::spawn(path, settings::Settings::of(&engine.snapshot())));
    Ok(Box::new(engine))
}

/// Starts the DJ the screen drives, and the system's media controls on it.
/// The returned session has to outlive the application.
fn install_dj() -> Option<MediaSession> {
    let driver: Box<dyn DjDriver> = match std::env::var("KQ_DJ_DEMO") {
        Ok(scene) => Box::new(dj_bridge::DemoDriver::from_env(&scene)),
        Err(_) => match real_engine() {
            Ok(engine) => engine,
            Err(e) => {
                eprintln!("DJ: could not start the audio engine: {e}");
                return None;
            }
        },
    };
    // Kinora Connect in front of it: the account's other devices see this
    // one, steer it, and are shown and steered from here when they play.
    let host = dj_bridge::DjHost::spawn(connect::wrap(driver));
    connect::woken_by(host.commands.clone());
    if let Ok(text) = std::env::var("KQ_DJ_SEED")
        && let Some(seed) = dj_bridge::seed_from_text(&text)
    {
        let _ = host.commands.send(Command::Start(seed));
    }
    dj_bridge::install_host(host.clone());
    MediaSession::spawn(
        host.commands,
        host.latest,
        // SAFETY: both only post to the Qt thread, and check the application exists.
        Box::new(|| unsafe { kq_raise() }),
        Box::new(|| unsafe { kq_quit() }),
    )
    .map_err(|e| eprintln!("MPRIS: {e}"))
    .ok()
}

fn main() {
    timing::begin();
    // Full or Light, before anything that reads it starts (downloads, analysis).
    perf::start();
    // SAFETY: takes no arguments and runs once, before any Qt object is created.
    unsafe { kq_setup() };

    let set = |name| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let mut media_session = None;
    let screen = if set("KQ_TEST") || set("KQ_TWO_DECK") {
        "TwoDeck.qml"
    } else {
        media_session = install_dj();
        "Main.qml"
    };
    let url = match std::env::var("KQ_QML_DIR") {
        Ok(dir) if !dir.is_empty() => format!("file://{dir}/{screen}"),
        _ => format!("qrc:/qt/qml/org/kinora/spike/qml/{screen}"),
    };

    timing::app("engine_ready");
    // Settings > Window > Terminal reads the desktop's terminal colour and opacity (Theme.qml) with a
    // file:// XMLHttpRequest, which Qt refuses unless this is set. Set before any thread reads the env.
    if std::env::var_os("QML_XHR_ALLOW_FILE_READ").is_none() {
        // SAFETY: still single-threaded for Qt; nothing else reads or writes this variable.
        unsafe { std::env::set_var("QML_XHR_ALLOW_FILE_READ", "1") };
    }
    let mut app = QGuiApplication::new();
    timing::app("qt_app");
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from(&QString::from(url.as_str())));
    }
    timing::app("qml_loaded");
    if let Some(app) = app.as_mut() {
        app.exec();
    }
    drop(media_session);
    dj_bridge::flush_settings();
}
