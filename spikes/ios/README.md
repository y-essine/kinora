# Kinora on the iPhone

The Qt spike's DJ (engine, analysis, YouTube lookups) as a Rust static library, with libmpv, under an
Expo (React Native) app. Builds on a Mac with Xcode, or on Linux with omarchy-apple-dev.

- `core/`: crate `kinora-ios-core`, the spike's modules included by path (no copy) + `src/ffi.rs`, a JSON C API.
- `scripts/fetch-mpvkit.sh`: MPVKit's prebuilt libmpv and its libraries, and the FFmpeg source.
- `scripts/build-ffmpeg.sh`: FFmpeg 8.1 for iOS with every audio filter (MPVKit's lacks the mixer's).
- `scripts/build-core.sh`: the core + MPVKit's libraries + that FFmpeg into `~/.local/share/kinora-ios/lib`.
- `app/`: the Expo app; `modules/kinora` is the native module (engine bridge, audio session, lock screen).

## Build on a Mac (Apple silicon)

Needs Xcode (from the App Store; open it once and accept the license, then Settings > Components:
the iOS platform), Homebrew, and an iPhone with Developer Mode on (Settings > Privacy & Security).

    brew install node cocoapods llvm
    curl https://sh.rustup.rs -sSf | sh && rustup target add aarch64-apple-ios
    cd spikes/ios
    scripts/fetch-mpvkit.sh                       # libmpv and its libraries, the FFmpeg source (~130 MB)
    scripts/build-ffmpeg.sh && scripts/build-core.sh   # FFmpeg with every audio filter, then the Rust core
    cd app && npm install && npx expo prebuild -p ios --no-install && (cd ios && pod install)
    open ios/Kinora.xcworkspace

In Xcode: target Kinora > Signing & Capabilities: pick your team (a free Apple ID works) and change the
bundle identifier to one of your own (`dev.yessine.kinora` belongs to another account). Then
Product > Scheme > Edit Scheme > Run > Build Configuration: **Release** (Debug is slow and needs Metro),
pick the iPhone and Run. The first build takes a while; the core and FFmpeg are only rebuilt when they change.
A free Apple ID's apps stop opening after 7 days: Run again from Xcode.

## Build on Linux (omarchy-apple-dev)

    scripts/fetch-mpvkit.sh && scripts/build-ffmpeg.sh && scripts/build-core.sh
    cd app && npm install && CI=1 npx expo prebuild -p ios --no-install && (cd ios && pod install)
    cd ios && ~/Projects/omarchy-apple-dev/tools/xcbuild.py -workspace Kinora.xcworkspace -scheme Kinora \
      -configuration Release -sdk iphoneos -derivedDataPath build -jobs 8
    npx expo start --lan --port 8091 &   # Metro
    CONFIG=Release VARIANT=dev scripts/ios-install.sh   # as Kinora Dev; VARIANT=main replaces Kinora
