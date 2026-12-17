use std::path::{Path, PathBuf};
use std::process::Command;

use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

/// The screens and their parts. They find each other as files of one folder
/// (see `qml/qmldir`), so the same files also run straight from disk
/// (`KQ_QML_DIR`).
const QML: &[&str] = &[
    "Main", "TwoDeck", "Ambient", "Art", "BeatSync", "Controls", "Glyph", "IconButton", "NowPlaying", "PlayButton",
    "QueuePanel", "QueueRow", "Record", "SeekBar", "Shadow", "Spinner", "StatusCard", "TextButton", "TinySlider",
    "ToggleChip", "ToneProbe", "SmoothScroll", "DecksView", "DecksBoard", "DecksLane", "DecksHeader", "DecksMix",
    // The library: Home, search, and the bar that says what plays.
    "LibraryView", "LibraryHome", "LibrarySearch", "LibraryCard", "LibraryShelf", "LibraryRow", "LibraryTile",
    "LibraryIcon", "LibraryButton", "LibraryField", "LibraryChip", "LibraryNotice", "MiniPlayer",
    // Settings: the account and how mixes go.
    "SettingsPanel",
    // Kinora Connect: the Kinora account, the account's devices, a song to go on with.
    "KinoraAccount", "DevicesPanel", "ContinueRow",
    // The sections beside Home, and the listener's own library: likes and playlists.
    "Mine", "SideRail", "MyMusic", "SongRow", "SongMenu", "Sheet", "Switch",
    "Social", "Avatar", "PersonRow", "FollowButton", "ActionMenu", "FriendsView", "ProfilePane", "PeoplePane", "FriendPlaylist", "ProfileEdit",
    "Chats", "MessagesView", "ChatPane", "SendSheet", "EmailSteps",
    // Watch mode: videos, with their own Home, search and player.
    "ModeSwitch", "WatchView", "WatchHome", "WatchCard", "WatchShelf", "WatchSearch", "WatchPage", "WatchPlayer", "WatchStage",
    "WatchControls", "WatchSeekBar", "WatchMenu", "WatchNextCard", "WatchRow", "WatchTabs", "WatchSkip", "WatchContinue",
];
const SHADERS: &[&str] = &["ambient", "art", "shadow", "vinyl", "wave", "waveform"];

fn qsb() -> PathBuf {
    let from_qmake = |name: &str| {
        let out = Command::new(name).args(["-query", "QT_HOST_LIBEXECS"]).output().ok()?;
        let dir = PathBuf::from(String::from_utf8(out.stdout).ok()?.trim());
        [dir.join("qsb"), dir.join("../bin/qsb")].into_iter().find(|p| p.exists())
    };
    std::env::var_os("QSB")
        .map(PathBuf::from)
        .or_else(|| from_qmake("qmake6"))
        .or_else(|| from_qmake("qmake"))
        .or_else(|| ["/usr/lib/qt6/bin/qsb", "/usr/lib64/qt6/bin/qsb"].iter().map(PathBuf::from).find(|p| p.exists()))
        .unwrap_or_else(|| PathBuf::from("qsb"))
}

/// Where this Qt keeps `qpa/qplatformnativeinterface.h`.
fn qt_platform_headers() -> Option<PathBuf> {
    let ask = |qmake: &str, what: &str| {
        let out = Command::new(qmake).args(["-query", what]).output().ok()?;
        Some(String::from_utf8(out.stdout).ok()?.trim().to_owned()).filter(|answer| !answer.is_empty())
    };
    let named = std::env::var("QMAKE").ok();
    named.iter().map(String::as_str).chain(["qmake6", "qmake"]).find_map(|qmake| {
        let dir = PathBuf::from(ask(qmake, "QT_INSTALL_HEADERS")?).join("QtGui").join(ask(qmake, "QT_VERSION")?).join("QtGui");
        dir.join("qpa/qplatformnativeinterface.h").exists().then_some(dir)
    })
}

/// Writes `bytes` to `path` unless it holds them already. A file this script
/// lists for Cargo (`rerun-if-changed`, as cxx-qt does for the resource list
/// and what it names) must not be touched without a change: written anew on
/// every run it is always newer than the run itself, and Cargo then builds
/// the whole app again each time, with no source changed.
fn keep(path: &Path, bytes: &[u8]) {
    if std::fs::read(path).is_ok_and(|there| there == bytes) {
        return;
    }
    std::fs::write(path, bytes).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
}

fn main() {
    let module = QmlModule::new("org.kinora.spike")
        .qml_file(QmlFile::from("qml/Theme.qml").singleton(true))
        .qml_files(QML.iter().map(|name| format!("qml/{name}.qml")));

    // Qt Quick only takes baked shaders: bake them next to the build.
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR"));
    let qsb = qsb();
    let mut baked_files = String::new();
    for name in SHADERS {
        let source = format!("qml/shaders/{name}.frag");
        let baked = out.join(format!("{name}.frag.qsb"));
        let fresh = out.join(format!("{name}.frag.qsb.new"));
        let status = Command::new(&qsb)
            .args(["--glsl", "100 es,120,150", "--hlsl", "50", "--msl", "12", "-o"])
            .arg(&fresh)
            .arg(&source)
            .status()
            .unwrap_or_else(|e| panic!("could not run {}: {e} (set QSB to Qt's shader baker)", qsb.display()));
        assert!(status.success(), "{source} did not compile");
        keep(&baked, &std::fs::read(&fresh).expect("the baked shader"));
        let _ = std::fs::remove_file(&fresh);
        println!("cargo:rerun-if-changed={source}");
        baked_files += &format!("<file alias=\"{name}.frag.qsb\">{}</file>\n", baked.display());
    }
    // The folder's own qmldir goes in too, for the theme singleton.
    let qmldir = Path::new(env!("CARGO_MANIFEST_DIR")).join("qml/qmldir");
    let extras = out.join("kq_extras.qrc");
    keep(
        &extras,
        format!(
            "<RCC>\n<qresource prefix=\"/kq/shaders\">\n{baked_files}</qresource>\n\
             <qresource prefix=\"/qt/qml/org/kinora/spike/qml\">\n<file alias=\"qmldir\">{}</file>\n</qresource>\n</RCC>\n",
            qmldir.display()
        )
        .as_bytes(),
    );
    println!("cargo:rerun-if-changed=qml/qmldir");

    let builder = CxxQtBuilder::new_qml_module(module)
        .qt_module("Gui")
        .qt_module("Qml")
        .qt_module("Quick")
        .qt_module("OpenGL")
        .qt_module("Network")
        .file("src/bridge.rs")
        .file("src/dj_bridge.rs")
        .file("src/library_bridge.rs")
        .file("src/decks_bridge.rs")
        .file("src/connect_bridge.rs")
        .file("src/mylib_bridge.rs")
        .file("src/social_bridge.rs")
        .file("src/watch_bridge.rs")
        .file("src/perf_bridge.rs")
        .cpp_file("cpp/mpv_item.h")
        .cpp_file("cpp/mpv_item.cpp")
        .cpp_file("cpp/net_cache.cpp")
        // Only `cpp/` has headers. Left to itself cxx-qt walks the whole crate
        // for them and lists every folder for Cargo, `target/dev` too, where
        // the tests and the fixtures make folders: after any test run the app
        // was built anew.
        .crate_include_root(Some("cpp".to_owned()))
        .qrc(&extras);

    // Keeping the screen awake during a video asks the Wayland compositor on
    // the window's own surface, which Qt only hands out through its platform
    // headers (`qpa/`, in the versioned include folder).
    let platform_headers = cfg!(target_os = "linux").then(qt_platform_headers).flatten();
    // SAFETY: only adds this crate's own header folder and Qt's own to the C++ include path.
    let builder = unsafe {
        builder.cc_builder(|cc| {
            cc.include("cpp");
            if let Some(dir) = &platform_headers {
                cc.include(dir);
            }
        })
    };
    builder.build();

    println!("cargo:rustc-link-lib=mpv");
    if cfg!(target_os = "linux") {
        println!("cargo:rustc-link-lib=wayland-client");
    }
    println!("cargo:rerun-if-changed=cpp/net_cache.h");
    for name in QML.iter().chain(&["Theme"]) {
        println!("cargo:rerun-if-changed={}", Path::new("qml").join(format!("{name}.qml")).display());
    }
}
