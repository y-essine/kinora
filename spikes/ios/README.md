# Kinora on the iPhone

The Qt spike's DJ (engine, analysis, YouTube lookups) as a Rust static library, with libmpv, under an
Expo (React Native) app. Built on Linux with omarchy-apple-dev; see the user's notes for the toolchain.

- `core/`: crate `kinora-ios-core`, the spike's modules included by path (no copy) + `src/ffi.rs`, a JSON C API.
- `scripts/build-ffmpeg.sh`: FFmpeg 8.1 for iOS with every audio filter (MPVKit's lacks the mixer's).
- `scripts/build-core.sh`: the core + MPVKit's libraries + that FFmpeg into `~/.local/share/kinora-ios/lib`.
- `app/`: the Expo app; `modules/kinora` is the native module (engine bridge, audio session, lock screen).

Build:

    scripts/build-ffmpeg.sh && scripts/build-core.sh
    cd app && npm install && CI=1 npx expo prebuild -p ios --no-install && (cd ios && pod install)
    cd ios && ~/Projects/omarchy-apple-dev/tools/xcbuild.py -workspace Kinora.xcworkspace -scheme Kinora \
      -configuration Release -sdk iphoneos -derivedDataPath build -jobs 8
    npx expo start --lan --port 8091 &   # Metro
    CONFIG=Release VARIANT=dev scripts/ios-install.sh   # as Kinora Dev; VARIANT=main replaces Kinora
