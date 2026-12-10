---
name: kinora-ios
description: Work on Kinora for iPhone (Expo app in spikes/ios/app, Rust core + libmpv, branch spike/ios) fast - the live dev loop (JS from the laptop's Metro, no rebuild), driving and seeing the phone from the terminal (kdev press/type/eval/nav/shot/perf/syslog), web previews and demo states, native rebuild and install gotchas, and the app's architecture and pitfalls. Use for any UI change, bug, "looks off", slowness or crash report on the Kinora iOS app.
---

# Kinora iOS dev loop

Code: `~/Projects/kinora/.claude/worktrees/ios` (worktree, branch `spike/ios`), app in `spikes/ios/app`,
README `spikes/ios/README.md`. Commits: `git -c user.name=y-essine -c user.email=60329454+y-essine@users.noreply.github.com commit`,
no AI attribution. The backend has its own skill: `kinora-backend`.

## The phone app "Kinora Dev"

- Bundle `dev.yessine.kinora.dev` (xtool prefixes `XTL-HQH877F4J9.`), a Release build that, at launch,
  loads its JS from the laptop's Metro when it answers (`app/plugins/with-dev-bundle.js`), else the
  bundled JS. So **JS changes need no rebuild**: `scripts/kdev reload`.
- It keeps the screen awake while open (KinoraModule.swift, `.dev` bundles only).
- Metro: `scripts/kdev metro` (port 8091; never with `CI=1`). The phone reaches the laptop over the
  iPhone hotspot (`172.20.10.x`); ufw rules for 8091 and 8093 from 172.20.10.0/28 exist.

## Seeing and driving the phone (scripts/kdev, from spikes/ios)

| Command | What |
|---|---|
| `kdev status` | Metro, bridge (:8093) and whether the app is connected (`app: ios from …`) |
| `kdev reload` | reload JS over the bridge (keeps audio); without the bridge restarts the app over USB |
| `kdev shot -o F.png` | phone screenshot (pymobiledevice3 dvt), then Read it |
| `kdev nav SCREEN` | open home, search, library, session, player, lyrics, decks, liked, list, add, settings, close |
| `kdev press TEXT [--nth N]` | press a `Press` by its text or accessibilityLabel (`kdev tree` lists them) |
| `kdev type FIELD TEXT [--submit]` | type into a `Field` by name/placeholder |
| `kdev eval 'return Kinora.snapshot()'` | run JS in the app (`Kinora`, `Platform` in scope; `await` works) |
| `kdev perf [clear\|report]` | slowest native calls, API requests (+ server time), JS stalls > 50 ms |
| `kdev syslog [-f] PATTERN` | phone log lines (e.g. `'Kinora sign-in'`, `Kinora`) |
| `kdev web-shot SCREEN [k=v] -o F.png` | headless web preview with a mock engine: no phone needed |

- Gestures (swipe, drag) can't be sent: say so and have the user try them.
- New tappable things: use `ui/Press.tsx` (registers with the bridge) and `ui/Field.tsx` for inputs.
- Session demo states for previews: `web-shot session demo=signedout|code|lobby|pair|live|party|guest|catchup|empty [chat=1]`.
- Measure before optimising: `kdev perf clear`, do the slow thing (or `kdev nav` around), `kdev perf`.

## Native rebuild and install (only when Swift/Rust/native modules change)

1. Rust core: `scripts/build-core.sh`.
2. App: `cd app/ios && ~/Projects/omarchy-apple-dev/tools/xcbuild.py -workspace Kinora.xcworkspace -scheme Kinora -configuration Release -sdk iphoneos -derivedDataPath build -jobs 8`.
   - **Gotcha:** after a change in a pod (e.g. `modules/kinora/ios/*.swift`) the build can succeed without
     relinking the app. Delete `build/Build/Products/Release-iphoneos/Kinora.app/Kinora` first, and check
     with `grep -c <new string> …/Kinora.app/Kinora`.
3. Install: **close Kinora Dev on the phone first** (an open app makes xtool hang at 0 CPU):
   kill it with `~/pymobile3-venv/bin/pymobiledevice3 developer dvt process-id-for-bundle-id XTL-HQH877F4J9.dev.yessine.kinora.dev`
   then `… developer dvt kill PID`; then `cd app && CONFIG=Release VARIANT=dev scripts/ios-install.sh`.
4. If the phone vanished (install hangs, `kdev shot` fails) after the laptop locked: usbmuxd dropped it;
   the user runs `sudo systemctl restart usbmuxd` (sudo can't run from here).

## Updates over the air (JS only, release builds; README "Updates over the air")

- `scripts/kinora-publish --everyone --note TEXT` publishes for every native build that asked in 30 days (yours and Mariem's, built on her laptop: runtime 1f56d3b4…); `bin/kinora seen` shows who runs what.
- `scripts/kinora-publish [--note TEXT]` bundles this checkout's JS (export:embed + hermesc), signs the manifest
  (Ed25519, `~/.config/kinora/ota-key`: never print or commit it) and uploads it to kinora-server; `--list`,
  `--rollback [ID|builtin]`, `--runtime-id`, `--dry-run --out DIR`, `--base URL`.
- An update fits one native build ("runtime": hash of the Mach-O UUIDs of the app and its frameworks,
  `app/scripts/ota/runtime.mjs` = `Ota.swift`). `ios-install.sh` records what it installs; publish targets the
  last `main` install and refuses when `ios/build` differs, until `--runtime installed|built`.
- Phone side: `modules/kinora/ios/Ota.swift` (verify, install, trial of 2 launches, fall back), started from the
  AppDelegate by `plugins/with-dev-bundle.js`; JS in `src/data/ota.ts` (check 3 s after launch and on return to
  the app, hourly at most; `otaMarkGood`). Used from the next cold launch. Kinora Dev and Debug never use it.
- Phones run update JS on the binary they have: new native functions must stay optional in JS
  (`native?.fn?.()`), or publish only for builds that have them.

## Architecture worth knowing

- Engine state: `useSnap()` (state/dj.tsx). React gets a snapshot only when more than the position
  changed (useDj.ts); positions stream via `onPosition` into animated hooks (`state/position.ts`,
  `state/handover.ts`). Don't put the position in React state.
- Mid-mix handover: screens show the incoming song from the middle of a mix (`shownTrack`, `useShownPosition`).
- Player = in-app sheet (`ui/PlayerSheet.tsx`, `state/sheet.ts` `sheetProgress` 0..1), not a route:
  `openPlayer(page)` / `closePlayer()`. Its pager and page scroll views are gesture-handler ScrollViews
  `simultaneousWith` the sheet's pan; pages report their scroll offset so the sheet closes only from the top.
- Cover colours: `ui/usePalette.ts`; native picks hues, `modules/kinora/tame.ts` sets OKLCH lightness and
  caps chroma per role (contrast ~10:1 for any cover). Don't tune colours in HSB.
- Library (likes, own playlists): `data/library.ts`, local first, synced to the backend library.
- YouTube sign-in state: `data/youtube.ts` (shared, live). Sign-in web view: `modules/kinora/ios/SignIn.swift`
  goes through `youtube.com/signin?action_handle_signin=true` (sets LOGIN_INFO; without it the account's
  playlists fail while Home still works).
- Listen-together sync: `sync/` (follow.ts, playbackSync.ts; `node --experimental-strip-types src/sync/follow.sim.mjs -v`).

## Pitfalls already paid for

- React 19: `ref` is a plain prop (forwardRef broke types). Skia 2.14: SkPath is immutable
  (`Skia.PathBuilder.Make()…detach()`, `Skia.Path.Circle`). RNGH 3.3 hooks API (`usePanGesture`,
  `GestureDetector`, relations via `simultaneousWith`), `scheduleOnRN` from react-native-worklets.
- Native headers/keyboards follow the navigation theme: the root sets a dark `ThemeProvider`.
- Safe area: screens with `contentInsetAdjustmentBehavior="automatic"` must not add `insets.top` again.
- Buttons in scroll views: `Press` waits 110 ms before shrinking; plain Pressables use `unstable_pressDelay`.
- Animations: short ease-out (`motion`, `ease` in ui/tokens.ts), never bouncy springs.
- Never call YouTube from scripts or tests; never print cookies.txt contents (names only).
