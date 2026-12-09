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

## Dev loop (`scripts/kdev`, no phone needed for UI work)

`scripts/kdev help` lists everything. State (shots, logs, pids) lives in `~/.cache/kdev`.

**Web preview**: the app on react-native-web in headless Chromium (iPhone 16 Pro: 402x874 CSS px at 3x, dark,
safe area emulated), with the native engine replaced by a JS mock with fixtures (`app/src/dev/mock`;
`app/modules/kinora/index.web.ts`). No window, no network, no YouTube.

    scripts/kdev web-shot player -o out.png            # a screen: home | search | player | decks | mini
    scripts/kdev web-shot search q=house --fixture empty
    scripts/kdev web-shot player --fixture mixing      # fixtures: playing (default) paused mixing empty signedout error
    scripts/kdev web-shots                             # a default set + contact.png (one image, all screens)
    scripts/kdev stop                                  # stops the web dev server it started (:8092) and the bridge

The first shot starts `expo start --web` on :8092 and leaves it running (reloads in a second or two); clocks are
frozen unless `--live`. The same URL works in any browser: `http://localhost:8092/?screen=decks&fixture=mixing`.
New screens: register them with `useDevScreens({ name: () => ... })` (`src/dev/devNav.ts`), e.g. a `router.push`.
Web only: `modules/kinora/index.web.ts` must keep the native API (the compiler checks it), `expo-symbols` is
swapped for SVG stand-ins (`src/dev/web/expo-symbols.web.tsx`, via `scripts/kdev/metro-web.js`).

**Device bridge**: `kdev serve` (Node, :8093) and the app (Kinora Dev builds: bundle id ending `.dev`, or `__DEV__`)
connect by WebSocket to the host in the app's `ip.txt`. It cannot run code, only open a named screen and report state.

    scripts/kdev serve                                 # once; prints the ufw rule the phone needs
    sudo ufw allow from 172.20.10.0/28 to any port 8093 proto tcp
    scripts/kdev nav player | nav decks | nav search q=house
    scripts/kdev state | logs -f | shot -o out.png | reload

`shot` is `pymobiledevice3 developer dvt screenshot` shrunk to 1/3; `reload` asks Metro (:8091) to reload the JS
without stopping audio. The bridge needs a native build made after `devInfo` was added to `KinoraModule.swift`
(older binaries connect only in `__DEV__`). Try it without the phone: open `http://localhost:8092/?bridge=1` in
a browser, then `scripts/kdev nav decks --to web`.

## Updates over the air (`scripts/kinora-publish`)

A release build ("Kinora", not Kinora Dev) takes new JavaScript from kinora-server without a cable. Native
changes still need an install.

    scripts/kinora-publish --note "what changed"   # bundle this checkout's JS, sign it, upload it
    scripts/kinora-publish --list                  # what the server has; * is what phones get
    scripts/kinora-publish --rollback              # publish again what the update before the newest had
    scripts/kinora-publish --rollback builtin      # send phones back to the JS built into the app

- **When phones get it**: the app asks the server 3 s after it opens and when it comes back to the front (at
  most hourly), downloads in the background, and runs the update from the next cold launch. Settings > About
  shows what runs ("Built in" or "Update 2026-12-09 14:32", then the native build's id); tapping that line
  checks now.
- **Runtime**: an update is made for exactly one native build. Its id is a hash of the linker UUIDs of the
  app's executable and frameworks (`app/scripts/ota/runtime.mjs`, the same in `Ota.swift`), so any native
  change gives a new one with nothing to bump. `scripts/ios-install.sh` records the build it installs in
  `~/.config/kinora/ota-installs.tsv`; `kinora-publish` publishes for the last one installed as Kinora and
  refuses when `ios/build` has moved on since, until `--runtime installed` or `--runtime built` says which.
- **Signing**: the manifest (every file with its SHA-256) is signed with the Ed25519 key in
  `~/.config/kinora/ota-key` (`kinora-publish --init` makes it; never in git; back it up: a phone only takes
  updates signed with the key its build has in `modules/kinora/ios/OtaKey.swift`). The server takes uploads
  signed with the same key (`KINORA_OTA_PUBKEY`), and the phone checks the signature and every file again.
- **Never stuck**: an installed update is on trial until the JS reports it came up (3 s after the first
  screen). Opened twice without that, it is dropped for the update before it, or the built-in JS, and not
  installed again. A phone never goes to an update older than what it has, so a rollback is a new, newer
  update with the older files (nothing is uploaded again). Installing a build over the cable drops whatever
  was downloaded before.
- Try it without a phone: `kinora-publish --dry-run --out /tmp/ota` (bundle + signed manifest, no upload), or
  `--base http://127.0.0.1:PORT` against a local kinora-server started with `KINORA_OTA_PUBKEY`.
