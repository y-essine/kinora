//! Kinora's DJ for iOS: the Qt spike's engine, analysis and YouTube lookups
//! (shared as source with `spikes/qml-player`), driven over a small C API
//! that the Expo app calls from Swift.
#![allow(dead_code)]

#[path = "../../../qml-player/src/account.rs"]
mod account;
#[path = "../../../qml-player/src/analysis.rs"]
mod analysis;
#[path = "../../../qml-player/src/audio_cache.rs"]
mod audio_cache;
#[path = "../../../qml-player/src/devlog.rs"]
mod devlog;
#[path = "../../../qml-player/src/engine/mod.rs"]
mod engine;
#[path = "../../../qml-player/src/key.rs"]
mod key;
#[path = "../../../qml-player/src/library.rs"]
mod library;
#[path = "../../../qml-player/src/marks.rs"]
mod marks;
#[path = "../../../qml-player/src/resolver.rs"]
mod resolver;
#[path = "../../../qml-player/src/services.rs"]
mod services;
#[path = "../../../qml-player/src/settings.rs"]
mod settings;
#[path = "../../../qml-player/src/sources.rs"]
mod sources;
#[path = "../../../qml-player/src/structure.rs"]
mod structure;
#[path = "../../../qml-player/src/timing.rs"]
mod timing;
#[path = "../../../qml-player/src/tracks.rs"]
mod tracks;
#[path = "../../../qml-player/src/vocal.rs"]
mod vocal;
#[path = "../../../qml-player/src/waveform.rs"]
mod waveform;

/// The library's demo catalogue lives with the Qt screens; there is none here.
mod dj_bridge {
    pub fn demo_catalogue() -> Vec<crate::engine::api::TrackView> {
        Vec::new()
    }
}

mod decks;
mod ffi;
mod lyrics;
