# Kinora Spike: what to fix, improve and add (2026-12-03)

From four audits (analysis, mixing engine, app/UX/platform, outside research), with the
key claims checked by hand. [checked] = verified in code or data; [likely] = read in code, not run.

## Progress (2026-12-03, uncommitted until the VPS tests pass)

- **Found:** the saved settings had `fade_bars: 4`, which forced every blend to 4 bars. Smooth now
  takes at least 8 bars (`SMOOTH_BARS`) and plain crossfades at least 12 s (`SMOOTH_PLAIN`).
- **Rule zero, first cut:**
  - The analysis stores per-bar loudness (`Structure::levels`, VERSION 10, so every song is re-analysed).
  - The mixer gets them as `Shape::levels`.
  - `step_level`: the outgoing curves (volume, EQ, bass swap) wait while the mix would fall more
    than 4 dB under its line, and catch up by the end. In Smooth the incoming volume is held when it
    would go 3 dB over.
  - Smooth no longer shortens the blend for a short outro; the drop lands as A leaves.
  - Key clash: 8 bars with the outgoing mids out early (was 4 bars).
- **Fixed:**
  - Cut/cancel/fail go on from the gains actually heard.
  - A cut resets the new deck's EQ, filter and echo.
  - `amix duration=first`.
- **Cookies:**
  - The export keeps youtube.com/google.com only.
  - Other accounts' files are deleted on switch or sign-out.
  - Library calls retry once with freshly read cookies on "not logged in".
- **Not a bug:** echo beat vs live rate. A deck always eases home to rate 1 before it is the outgoing one.

### 2026-12-17: Watch mode: offline videos, and a few quiet extras

Nothing new on the main screens: every addition is in a card's right-click menu, the player's
menu, a key or a hold, Settings › Watch, or a shelf that only shows when it has something.

- **Offline videos** (`src/offline.rs`, separate from Watch later):
  - *Save offline* in a card's menu and in the player's menu; then *Cancel download* / *Remove
    download* / *Retry download* with where it stands under the label. On the thumbnail: an empty
    ring while it waits, a ring that fills while it comes, a small tick when it is here, a dim "!"
    when it failed.
  - Home has an **Offline** shelf (total size, *See all*) only when something is saved. With no
    connection (`waveform::connection_is_up`, NetworkManager's state) Home is the saved videos
    alone, or "You're offline". No lookups are made and no error shows.
  - A saved video plays from its files before any lookup (`WatchController::play` and `look`, so
    tabs, split view and Continue from another device too), with its resume point, chapters, one
    caption track, SponsorBlock segments and thumbnail, all kept beside it.
  - **A pair, not a mux:** the picture (`v/<id>.<ext>`) and the sound (`a/<id>.<ext>`) stay two
    files and mpv plays them as it plays the two links today. No ffmpeg step, no second copy on
    disk, and each file resumes by itself. Both come through `AudioCache` (1 MiB ranges, `.part`
    and `.part.map`, renamed when whole, resumed after a restart).
  - Files: `$XDG_DATA_HOME/kinora-qml/offline/` (`index.json`, `v/`, `a/`, `thumb/`, `subs/`,
    `meta/`). The index never holds a link or a cookie (tested).
  - **The account's safety:** the lookup is the player's own anonymous one (`CoreBackend::offline`
    calls the same `look()`, no other client); never on a metered connection, and a download
    under way stops when the connection becomes metered, to resume later without counting a try;
    one video at a time, 20 to 45 s between two; two retries (30 s, 2 min), then *Retry*; a bot
    check (or a 429) stops the whole queue for 6 h, or until *Retry* is pressed; that pause is
    kept on the disk (`held`), so a restart is no way around it. No playlists.
  - Settings › Watch › Offline videos: quality (Auto is 1080p, 720p in Light mode), storage and
    *Open folder*, a limit that blocks new saves and deletes nothing, *Remove watched downloads*.
- **Hold for 2×:** hold the picture, or hold Space; a "2×" pill shows; letting go brings the speed
  back. A short Space still plays or pauses (now on release), K is as before, double-click too.
- **Speed by channel:** a speed picked by hand is kept for that channel (`prefs.channelSpeeds`).
- **Sleep timer** in the player's menu: Off / End of video / 15 / 30 / 60 min; the last 6 s fade.
- **Copy link** is at this moment (`?t=123s`) once past 10 s; *Copy link from start* in the menu.
- **Save this frame:** the menu; a PNG in Pictures, said in a toast. mpv's own screenshot
  (`MpvItem::saveFrame`, the video's size) first; where mpv refuses, the picture as it is drawn
  (`grabToImage`, the player's size). On this laptop mpv refuses ("error running command" with
  `vo=libmpv`), so for now the PNG is the player's size. To do: find out why, for the full size.
- **Hide Shorts** (on, also when never written) and **Hide watched** (off) in Settings › Watch:
  `kinora-core` now marks Shorts (`Clip.short`, from the iPhone branch) and the lists are
  filtered here (`watch::listed`).
- **Honest titles** (DeArrow, off by default, `src/dearrow.rs`): asked by hash prefix, kept a
  week, never in the way of the UI; *Show original title* in both menus. Titles only.
- **Why every build started again:** `build.rs` wrote `kq_extras.qrc` and the baked shaders on
  every run, and cxx-qt lists them as `rerun-if-changed`: always newer than the run, so the app
  was built anew each time. They are now written only when they differ (`keep`). A second
  cause showed once that one was gone: cxx-qt walks the whole crate for headers and lists every
  folder, `target/dev` included, where the tests and fixtures make folders, so any test run made
  the next build start again. It now looks in `cpp/` only (`crate_include_root`).
- Scenes: `save:ID`, `unsave:ID`, `retry:ID`, `section:offline`, `hold`, `space:MS`, `sleep:end`,
  `frame`, `copy`; `KQ_ONLINE=no`, `KQ_OFFLINE_SLOW=MS`, `KQ_WATCH_INI="dearrow=true"`.
- **Not tried:** a real download from YouTube (the user tries the first one).

### 2026-12-16: Light mode (low-spec), detected by itself

- **Tiers.** `src/perf.rs`: Full or Light. Automatic (the default) is Light when the window is drawn by the CPU
  (`GL_RENDERER` llvmpipe/softpipe/swrast, read once on the render thread by `WindowExposure` in
  `cpp/mpv_item.cpp`; or `LIBGL_ALWAYS_SOFTWARE`), fewer than 4 cores or cores × top GHz under 6, 4 GB of memory or
  less, no hardware video decoding (no render node or a virtual GPU; mpv's `hwdec-current` "no" for a video that
  played wins over the guess), power-profiles-daemon's "power-saver" (or the firmware's low-power profile), or a
  battery at 20 % or less running down. Profile and battery are looked at every 10 s, so Light comes and goes with
  them. Settings › Performance: Automatic / Full / Light, and under it why Automatic is what it is (or what it saw
  of the machine). Kept in `window.ini` (`[window] performance=`), read by Rust at start. `KQ_TIER=light|full`
  wins over both; `KQ_HWDEC=no`, `KQ_POWER_PROFILE=power-saver`, `KQ_BATTERY=15` fake the facts. QML:
  `Theme.lite` (`Theme.perf` is the `PerfController`, `src/perf_bridge.rs`), `Theme.motion`, `Theme.decodeSide()`.
- **What Light changes.** Music: the Ambient light does not drift and is drawn once into a half-size layer; the
  record does not turn; vinyl grooves, the sleeve, the label and their shadows are drawn once and kept (layers);
  the seek line is flat; the beat dots are steady; the blend of a mix moves in 2 % steps; the Decks view has a
  solid tint instead of the frosted blur (no MultiEffect at all) and redraws at 30 fps. Pictures decode at 0.6 of
  their side. Theme durations are shorter (100/120/150 ms) and movement (slides, scale pops, sliding panels)
  becomes a fade. Watch: no Ambient behind it, Auto plays 720p at most (480p when videos are decoded on the CPU;
  a height picked for the video goes above, as with the metered cap; the menu says "720p at most · Light"), mpv
  draws no more pixels than the picture has (`MpvItem.renderLimit`), a smaller demuxer cache (24 MiB ahead, 8 back,
  30 s), `vd-lavc-skiploopfilter=nonref` and `vd-lavc-fast` for a CPU decoder, no split view (it ends if Light
  turns on; asking says why), frozen tabs at 270p. Rust: half the download requests at once (3/1/1), the next
  tracks fetched one at a time, analysis on one worker under `SCHED_IDLE`, and the clock told to QML 4 times a
  second (10 while mixing).
- **Measured** (`QT_LOGGING_RULES=qt.scenegraph.time.renderloop` frames, `/proc` CPU, a private headless sway at
  1280×800@60; this laptop: 12 cores, Radeon; "weak": `taskset -c 0,1` + `LIBGL_ALWAYS_SOFTWARE=1`, which
  Automatic turns Light by itself):

  | state | before | Full now | Light |
  |---|---|---|---|
  | idle (library, nothing plays) | 0.1 %, 0 fps | 0.1 %, 0 fps | 0.1 %, 0 fps |
  | music plays, player shown (demo) | 9.4 %, 62 fps | 9.4 %, 62 fps | 1.1 %, 4 fps |
  | music plays (real engine, local tracks) | 11.7 % | 13.0 % | 3.8 % |
  | a mix | 10.0 %, 62 fps | 9.9 % | 0.8 % |
  | Decks open, playing | 8.6 % | 9.2 % | 1.0 % |
  | a 720p video | 7.7 to 8.2 % | 8.8 % | 8.2 % |
  | weak: music plays (demo) | 192 %, 22 fps | | 17 %, 4 fps |
  | weak: music plays (real engine) | 194 % | | 17.5 % |
  | weak: Decks playing / a mix | 193 % / 192 % | | 4.7 % / 0.4 % |
  | weak: a 720p video | 168 % | | 103 % |

  Hidden window: music 0.2 %, a video 1.9 % (mpv stops decoding when nothing draws). RSS: music ~240 MB, a video
  333 MB before, 313 MB Light. First frame 0.6 to 0.9 s after launch (QML load ~250 ms of it); the power profile
  and the battery are read off the start path (the system bus and `/sys/class/power_supply` cost ~45 ms there).
- **Not done / open:** a weak machine still pays ~100 % of two software-rendered cores for a video (Qt redraws the
  whole window at every frame; theater or fullscreen is cheaper); a real low-end GPU, a battery and
  power-profiles-daemon switching live were not tried here; a phone build would read the same `perf` facts.

### 2026-12-16: Watch mode: sponsor skip, continue from another device, tabs, split view, captions list

- **Sponsor skip.** `src/sponsor.rs`: SponsorBlock's privacy lookup (`/api/skipSegments/<first 4 hex of
  sha256(id)>`, the video picked out of the answers; the hash is written here, no new crate), once per video,
  kept a day in `cache/sponsor/<id>.json`, 6 s timeout, in the background after the video started; any error is
  "no segments". `Backend::segments`; the fixtures carry segments (`dev/watch-fixtures.sh`), no test or script
  calls the service. Sponsor / self-promotion / interaction reminders are jumped over with a toast
  "Skipped sponsor · Undo" (4 s; Undo goes back and stops skipping for that video); a seek into a segment plays
  it. Intro / outro / preview are offered as a "Skip intro" pill. Segments are tinted on the seek bar.
  Settings › Watch: "Skip sponsors" and "Ask before skipping" (then everything is a pill).
  `KQ_WATCH_SPONSOR=off|ask|on` overrides the setting (dev). It is also asked on a metered connection (one small
  JSON per video played).
- **Continue from another device (Kinora Connect).** A device's state may carry `video` (`proto::Video`: id,
  title, channel, thumb, position, duration, paused; the server stamps `at`) beside `track: null` while a video
  is open in Watch mode (music that plays keeps its track). Told on open, pause/play, seek, every 15 s while
  playing, and dropped on close (`WatchController::share`, `connect::share_video`, `Event::Video`). The other
  way: `View.watch` (`WatchOffer`) is the newest video another device has, or had when it left less than 12 h
  ago; Watch Home shows "Continue from <device>" (`WatchContinue.qml`) with its picture, title and progress; a
  click opens it at `position + (paused ? 0 : now - at)`, the cross hides it for that video.
  `KQ_CONNECT_DEMO=watch[:ID]` is the fixture.
- **Tabs.** Up to 3 open videos in a strip above the player (`WatchTabs.qml`; shown from the second one).
  Ctrl+click, middle click, the card's right-click menu or its hover button open in a new tab; middle click on
  a tab closes it. One decoder: a tab in the background is its last frame (`grabToImage`) and its state
  (second, quality, speed), opened again where it was when it is picked.
- **Split view.** Two tabs side by side: drag a tab to the right edge, "Split" in the strip, or "Split with…"
  in a tab's menu. The second player is a second `WatchStage` (`side: true`) with its own mpv and its own
  lookup (`WatchController::look`, so the main player's state is not touched); the stream is warmed as split
  turns on. Draggable divider (kept), swap (a visual flip, nothing reloads), the sound follows the pointer or
  is locked to a side, compact controls on each side, keys go to the focused side (outlined), fullscreen
  shows both. Esc or closing a side goes back to one video.
- **Captions menu.** Off, then at most 4 that matter (the video's own language, the one picked last, the
  system's languages, French, English; a machine-written track only where nobody wrote one, marked "(auto)"),
  then "More languages (N)" which opens in place with a filter field. The language picked by hand is remembered
  and shown again on the next video that has it.
- **Keys added:** Ctrl+W close tab, Ctrl+T / Ctrl+Shift+T reopen the last closed, Ctrl+PgDn / Ctrl+PgUp next /
  previous tab, Alt+1..3 a tab, S split on/off, X swap sides, A lock the sound to this side, Tab the other
  side, Esc ends split. (Ctrl+Tab and Ctrl+1/2 stay Music / Watch.)
- **Scene steps added** (`KQ_WATCH_SCENE`): `tab:ID`, `switch:N`, `closetab`, `reopen`, `split[:N]`, `unsplit`,
  `swap`, `ratio:R`, `side:main|side`, `lock`, `key:toggle|jump=N|seek=N`, `undo`, `skip`, `continue`,
  `menu-card:ID`, `drag:N`, `morelangs[:FILTER]`, `settings`.
- **Not tested against the real services** (by rule): SponsorBlock's answer for a real video, which caption
  track YouTube marks as machine-written when it also offers translations, two real YouTube streams decoding at
  once in split, and a real second device (see the report of the day).
- **Known limits:** the page under a split (title, description, Up next) is the main tab's, whichever side has
  the keys; a background tab keeps no decoder, so switching to it is a fresh start at its second.

### 2026-12-15: Watch mode

A second mode beside Music, for watching YouTube videos. The rail has a Music | Watch switch (Ctrl+1, Ctrl+2,
Ctrl+Tab; kept in `window.ini`). Watch mode is one lazy `Loader` in `Main.qml`: a session that only plays music
never builds it, its controller or its mpv. Never two things sounding: a video that starts pauses the DJ, music
that starts pauses the video (and takes the media keys back).

- **Data.** `kinora-core/src/watch.rs` (rustypipe: search, a video's page with likes, chapters and "up next",
  a channel, a playlist, the subscriptions feed; `chapters_in` reads chapters from a description).
  `kstream` hands the player response's captions (`Caption`, WebVTT links), author, description and views, and
  picks a picture by height (`Playback::heights`, `video_at`: avc1 up to 1080p first, because it is what
  hardware decodes everywhere). The account only reads feeds; playback is anonymous as before.
- **Playback.** Not a DASH manifest: the picture's link is mpv's file and the sound is `audio-files`, the same
  path for the local fixtures and for YouTube; a live stream is its HLS link. Another quality is the other link
  at the same second. `MpvItem` grew what a video needs (speed, mute, captions, chapters, frame step, scrub,
  `ended`). A file opened before the item was drawn once had no picture (mpv: "No render context set"), so
  `load` waits for the renderer's first frame.
- **Fast start.** Left on Auto at 720p or more, a video starts on its 360p picture (`Play.start`) and the sharp
  one takes over once the first frame shows (`MpvItem::sharpen`: mpv's `video-add … select`, the sound never
  stops); a quality the user picked plays from its first frame, and so does 480p and below (metered). A DASH
  manifest was tried for this and dropped: mpv's reader (ffmpeg) opens every rendition before the first frame
  and then keeps one, it does not adapt (seen with a local manifest of the fixtures). The streams are looked up
  ahead (`Backend::warm`) when the pointer rests 250 ms on a card or the keys are on it, and for the next
  video when 20 s are left: once per video an hour, never metered, never for a whole screen of cards; a click
  during a lookup waits for it instead of asking twice. mpv plays at its first frame (`cache-pause-initial=no`).
  Each start is timed: `Watch: first frame in N ms (lookup M ms, warm yes/no)` on stderr and in the dev log.
- **`src/watch.rs`, `src/watch_bridge.rs`.** `Backend` is YouTube (`CoreBackend`) or the fixtures
  (`DemoBackend`, `KQ_WATCH_DEMO`). What was watched and how far is local (`cache/watch/seen.json`: Continue
  watching, History, every card's red bar, resume); Home's feed is kept 15 min. `WatchController` is QML's side.
- **Screens** (`qml/Watch*.qml`): Home (Continue watching, Subscriptions, Watch later, Recommended), Subscriptions,
  History, search (channels, playlists, videos; a pasted link plays), a channel, a playlist played as a queue,
  and the player: auto-hiding controls and pointer, chapters on the seek bar and under the description (whose
  timestamps and links can be clicked), menu for quality / speed / captions / autoplay, theater, fullscreen,
  a countdown card to the next video, and the video kept in a corner card while browsing.
- **System.** MPRIS: the one player shows the video while it has the controls (`media_session::video`).
  The screen stays awake while a video plays, asked twice because desktops differ: Wayland's idle-inhibit on the
  window's surface (`WindowExposure.keepAwake` in `cpp/mpv_item.cpp`; what Hyprland and the shell's idle monitor
  honour, and nothing owns `org.freedesktop.ScreenSaver` here) and D-Bus (`src/idle.rs`: ScreenSaver's `Inhibit`,
  else the portal's). `KQ_NO_INHIBIT` turns both off. On a metered connection Auto is 480p with a note in the controls (`waveform::connection_is_metered`;
  `run.sh` and the installed launcher still force `KQ_METERED=no`).
- **Live reload (dev).** With `KQ_LIVE=1` and `KQ_QML_DIR` (what `dev/watch.sh` sets), `LiveReload`
  (`cpp/mpv_item.cpp`) watches the QML folder; 150 ms after a save Watch mode's view is let go, the component
  cache cleared and the view built again where it was (section, page, search, queue, the open video at its
  second), and stderr says `qml reloaded in N ms` or the error (save again to retry). Music mode's screens and
  `Main.qml` itself still need a restart. For Rust, `vps-quick.sh` builds without the tests. A `[profile.fast]`
  (this crate at O1, incremental, 256 units; what it depends on at O3) was measured and left out: after a
  one-line change it took 624 s against 460 s for release (VPS under load both times), and its first build 27 min.
- **Keys:** K/Space, J/L 10 s, Left/Right 5 s, Up/Down volume (the wheel scrolls, it never changes the volume), M, C, F, T (theater), I (corner), `<` `>` speed,
  `,` `.` one frame when paused, 0-9, Home/End, N/P next/previous, `/` search, Esc one step back.
- **Offline dev path:** `dev/watch-fixtures.sh` makes the videos (ffmpeg `testsrc2`/`sine`, chapters, captions)
  and a made-up feed; `dev/watch.sh [SCENE]` runs the app on them with its own XDG dirs, no sound, no inhibit,
  its own MPRIS name; `KQ_WATCH_SCENE` scripts the screens for pictures (steps in `WatchView.qml`).
- **Not tested against YouTube** (by rule, only fixtures): the VisionOs links as mpv's file + `audio-files`,
  caption links, rustypipe's search / channel / playlist / details / subscriptions / Watch later, live HLS,
  the 360p start with the sharp picture taking over, and what the lookups ahead save.
- **Tests.** 399 passed on the builds of the morning; the last full run (VPS load 16) failed two that time
  themselves and that this work does not touch: `tracks::tracks_further_ahead_are_fetched_too…` (passed alone
  afterwards: a load flake) and `analysis::one_pass_gives_the_waveform…` (its 4 s budget: 4.8 s, then 7.1 s
  alone at load 9; it wants a quiet machine, or a wider budget there).
- **Later:** send a video to a friend
  (the chat's song message with a video id: cheap), storyboard previews on the seek bar, a pop-out PiP window,
  marking videos watched on the account (not done on purpose: the account only reads).

### 2026-12-12: the account's features from the iPhone app

Ported in four steps, one commit each. Server contracts (branch `spike/ios`): `spikes/backend/src/library.rs`,
`spikes/backend/docs/social.md`. Every call goes through the account's one HTTP client
(`connect::auth::Store::call`: one refresh at a time, a refresh token is never sent twice).

- **1. Likes and playlists, synced; offline likes.**
  - `src/mylib.rs` is the library and the sync's steps, with no I/O (same documents as the phone's
    `data/library.ts`: kinds `like` and `playlist`, `/v1/library/batch` with `if_version`, `/v1/library?since=`).
    Kept in `kinora-library.json` beside the settings. Signed out, it is a local library; the first sync with
    an account is a union (nothing local is lost, a song is listed once). `src/mylib_sync.rs` runs it (push
    what changed, then pull; again 0.4 s after a change, every 60 s, with backoff); `src/mylib_bridge.rs`
    is QML's `MyLibrary`.
  - Offline: the engine changes of `spike/ios` b72b9bc and 590c867 (`audio_cache.rs`, `tracks.rs`,
    `services.rs`): the liked songs are pinned, downloaded in the background, never dropped and not counted
    in the 2 GB limit. The download queue is gentle on YouTube, because the installed app has the user's
    account and home address: one song at a time, 20 to 60 s (random) between two (`Pace::gap..gap_most`),
    never with the account's cookies and no other lookup than the one that plays (`tracks.rs`, `PinsOf`); the
    first bot check, sign-in check or 429 stops the whole queue for 6 hours, kept in `.pinned.json` over a
    restart (`Error::Blocked`, `Held::Blocked`); never on a connection that counts its data
    (`waveform::connection_is_metered`: NetworkManager's `Metered` over D-Bus, and any connection named
    "iPhone" or tethered over Bluetooth or a modem); at most 4 GB (`mylib_sync::PINNED_CAP`, `capped`): over
    it the newest likes are kept and the row in Settings says so.
  - Screens: a rail of sections on the left of the library (`SideRail.qml`; icons only under 1180 px),
    "Your music" (`MyMusic.qml`: Liked songs and playlists, two panes), a heart and a menu on every song
    (`SongRow.qml`, `SongMenu.qml`, the search rows, the player bar and the mini bar; key L), Settings >
    Storage (Download liked songs, Remove downloads, Cached songs + Clear).
  - Tests: `cargo test mylib` (merge, conflicts, chunks, another account, a damaged file), the pinned cache
    in `audio_cache.rs`. Checked against a local kinora-server both ways with a made-up second device.
- **2. Friends.**
  - `src/social_bridge.rs` is QML's `KinoraApi`: `request(method, path, body)` answers in `answered(ticket,
    status, json)` through the account's one client, and `pushed(json)` hands on what the socket says about
    people (`message`, `read`, `follow`, `accepted`, `now`, `unread`; `socket::social_of`). Only `/v1/` paths
    outside `/v1/auth/` are let through. `qml/Social.qml` wraps it for the screens: the listener's own card,
    the follow requests, what friends play, the suggestions, the unread counts, and every action.
  - Screens: the rail's "Friends" (badge: follow requests). Left: people search, Follow requests, Friends
    listening (live, with a play button), Suggested. Right: a profile (`ProfilePane.qml`: follow / unfollow /
    requested, followers and following lists, remove a follower, block, report, what they play, profile song,
    playlists and liked songs, all playable), a friend's playlist (`FriendPlaylist.qml`: play, shuffle, save
    as one's own), the listener's own profile with Edit profile (`ProfileEdit.qml`: name, bio, profile song
    from what plays, Public profile, Share what I listen to, Blocked accounts). One pane under 820 px.
  - What plays here is told to friends (`/v1/me/now`: on a new song, play and pause, every 10 min; not while
    this computer is a remote for another device, not with "Share what I listen to" off).
  - Tests: `social_calls_go_out_as_the_account_with_one_refresh_between_them`,
    `what_the_socket_says_about_people_reaches_the_screen`, `only_what_is_about_people_is_handed_on`
    (`connect/socket.rs`), `social_bridge::tests`.
- **3. Messages and sending songs.**
  - `qml/Chats.qml` keeps the inbox and the requests (kept in step by the socket's `message` and `read`), and
    sends. Screens: the rail's "Messages" (badge: unread messages + message requests), `MessagesView.qml`
    (conversations, Requests, New message) with `ChatPane.qml` beside it (bubbles, a sent song as a card that
    plays it, "Seen", older messages on scrolling up, a failed message is tried again with a click, Accept or
    Delete for a request, View profile and Delete conversation). "Send to a friend" in every song's menu
    opens `SendSheet.qml` (the people already written to, then the ones followed, or a search). The note
    button in the message field sends what plays. A message that comes in elsewhere is said in a line.
- **4. Email.**
  - Signed out, under the pairing code: "No other device? Use your email" (`/v1/auth/code` with
    `existing: true`, then `/v1/auth/verify`). Signed in, Settings > Kinora account has the email's row: add or
    change it (`/v1/me/email`, `/v1/me/email/verify`). `EmailSteps.qml` is the two steps for both;
    `connect::mail_send/mail_confirm/mail_reset` run them and `connect::mail_why` says what went wrong in the
    phone's words ("No Kinora account has that email.", "That code is wrong or expired.", "Another account
    already has that email."). Adding an email keeps the sign-in (same tokens, the socket is not restarted).
  - Tests: `an_email_code_signs_in_and_an_email_is_added_without_signing_out` (`connect/socket.rs`),
    `what_went_wrong_with_an_email_is_said_as_on_the_phone`, `an_email_is_told_from_something_else`.
- **What it costs when unused** (measured: see the end of this entry).
  - Friends, Messages and "Send to a friend" are Loaders in `LibraryView.qml` (asynchronous), made the first
    time they are opened; the chat pane the first time a conversation is. At startup only the listener's
    card and the unread counts are asked for (two calls); the lists come with the section (`Social.want`,
    `Chats.want`).
  - Nothing is polled: unread counts and what friends play come over the Connect socket (`unread`, `now`).
    The one timer of Friends (60 s, what friends play) runs only while that section is in front and the
    window on screen. The library sync's 60 s turn runs only while signed in and on screen
    (`mylib_sync::set_visible`); a change made here still goes up at once. Signed out, no timer runs.
  - Avatars are decoded at the size they are drawn (`Avatar.qml`), covers at 128 to 160 px, through the
    disk cache of `cpp/net_cache.cpp`.
  - Settings > Friends > "Friends and messages" (on by default, kept in `kinora-library.json`, never
    synced): off, `Social.send` refuses every call, the socket's news about people is dropped, the screens
    are unloaded and the rail shows Home and Your music only.
- **Not ported:** live sessions and the Spotify import (out of scope); picking a profile song from a search
  (it is set from what plays); push notifications (the phone has none either).
- **Checking it:** a local kinora-server on a throwaway database (`KINORA_LOG_CODES=1`), the app with
  `KQ_KINORA_API=http://127.0.0.1:<port>`, `KQ_LIB_DEMO=1` and its own `XDG_CONFIG_HOME`, driven by
  `dev/shots.sh`; other people are made-up accounts driven with curl. Nothing touches the real API.

### 2026-12-10: Kinora account and Kinora Connect

- **What:** the desktop app signs in to the Kinora account by pairing with the phone, and is a full Connect
  device (kind `desktop`, app `kinora-desktop`): it reports what it plays, obeys the other devices, and is a
  remote for them. Server contract: `spikes/backend/docs/connect.md` (branch `spike/ios`).
- **How:** `src/connect/`. `ConnectDriver` wraps the engine as a `DjDriver`, so QML's `DjController` and MPRIS
  are unchanged: while another device has the music, `snapshot()` is that device's song (position worked out
  from the server's time stamp, no per-frame timer; the host ticks at 100 ms) and play/pause/seek/next/
  previous/volume/queue go to it as commands. `auth.rs` keeps the tokens (`kinora-account.json`, 0600, in the
  config dir) and refreshes them (one refresh at a time; a refused refresh signs out). `socket.rs` is the
  socket (tokio, one worker thread, backoff 1 to 30 s, ping every 25 s). `connect_bridge.rs` is QML's
  `ConnectController`.
- **Screens:** Settings > Kinora account (`KinoraAccount.qml`), the devices panel (`DevicesPanel.qml`, button
  in the player and the mini bar while another device is online), "Continue from <device>" on Home
  (`ContinueRow.qml`), "PLAYING ON <DEVICE>" in the player and the mini bar.
- **Knobs:** `KQ_CONNECT=off`, `KQ_KINORA_API=<url>`, `KQ_CONNECT_DEMO=remote|idle|<other>` (made-up devices
  for `dev/shots.sh`). `KQ_LIB_DEMO` alone now gives the made-up library with the real engine.
- **Tests:** 39 unit tests (`cargo test connect`: the driver on a fake engine, the socket and auth against an
  in-process server). Live: `dev/connect.sh [BINARY]` pairs the real app (headless, silent, synthetic tracks)
  with the backend's `device.mjs` on a throwaway account and checks 44 things both ways, MPRIS included; it
  deletes the account at the end.
- **Known gaps:** in remote mode the queue panel cannot reorder or remove (the protocol has no such command)
  and the Decks view is empty; `stop` pauses (the engine has no unload); the name defaults to the hostname
  when the system has no real name for the user.

### 2026-12-04: echo outs, dev log

- **User report:** Auto, 8 bars. Some transitions were sudden, the outgoing song's last part much louder, and the
  echo short and off the next song's tempo.
- **Causes found:**
  - `aecho=1:1` also passed the sent beat straight through, so that beat was heard twice as loud.
  - Only 3 repeats, on the outgoing beat.
  - The mix ended after 4 beats (about 2 s), and that cut the tail.
  - The incoming track came in on an equal-power curve over those 2 s, with a bass swap halfway.
- **Now:**
  - The echo is 8 wet-only `adelay` taps (each 0.74 of the one before, high-passed at 300 Hz), on the
    incoming track's beat. The delay is changed live through `af-command`, which works only with one value per
    channel.
  - The send opens on the outgoing track's 4th beat of a bar (the next beat when the track was skipped to by
    hand). The incoming bar one lands one incoming beat later, as the dry signal is cut, so every repeat is on an
    incoming beat (`Stage::Due` holds the incoming track until then).
  - The incoming track starts at 0.55 and reaches full over 2 beats. There is no bass swap.
  - **Where:** at the outgoing track's exit, else its last four-bar line, backed off by four bars while the bar
    before is more than 6 dB under its loud bars. It used to go at the track's end minus the crossfade, which is
    often after the song has faded. A render (122 -> 87 -> 123 BPM) showed both echoes repeating silence: a 2 to
    8 s hole.
- **Dev log:**
  - `~/.local/state/kinora-spike/dev.log`, levels Off / Mixes / All in Settings > Developer.
  - One summary line per transition, plus the app start with its version and settings.
  - Ctrl+M flags "that one sounded wrong".
- **Tools:**
  - `dev/loudness.py` scores renders (HOLE / SLAM).
  - Skill `kinora-dev` (`~/.claude-personal/skills/kinora-dev`).

## Rule zero: no holes, no slams (user, 2026-12-03)

"Sometimes transitions are so sudden and go into loud parts of the next song... avoid this as much as
possible."

**Measured on the 2026-12-03 renders** (EBU R128 momentary loudness, from 2 s before the mix starts
to 30 s after):
- In 8 of 15 transitions, loudness falls 10-20 dB below A, then rises 11-25 dB within 2 s.
- Worst: 14 Smooth, -20.9 → -34.5 → -9.8 LUFS. Also 01, 03, 06, 08, 09, 15 and 02, in both modes.

**Cause:**
- A leaves (fades out, is filtered out, or its outro thins) before B has any energy.
- B's thin intro (EQ'd down too) can't fill the gap, so it drops into a hole.
- Then B's drop lands right at the fade's end.
- Fades of 4 bars make it worse. Smooth's "A gone before the drop" makes it worse still.

**Rules:**
1. **Loudness stays continuous through a mix.** Short-term loudness never more than ~4-6 dB under
   A's level, and never rising more than ~6 dB in 2 s.
   - Gains follow the two songs' per-bar loudness (already analysed): A leaves only as fast as B's level builds.
   - A's last part leaves *on* B's drop downbeat (bass swapped there), not before it.
2. **B never enters in a loud part.** Its entry is its quietest proper intro region in the first
   30 %. A song that starts in full is brought in with a filter (high-pass sweeping down) and lower
   gain over at least 8 bars.
3. **B's drop never follows a hole.** If B's intro is much quieter than its drop (more than ~8 dB),
   A stays under (filtered) until the drop, or B comes in earlier so its build plays over A.
4. **The fallback (no plan or no beat match)** is a long equal-loudness crossfade (at least 12 s) with
   B filtered in from its first quiet bars. Never a 6 s fade into a full part.
5. **It's measured:** the render score's first numbers are the biggest 2 s rise and the deepest dip
   against A. A golden set of transitions must pass it on every change.

## Must-do

1. **Sign-in saves every site's cookies** [checked]. `extras/kinora-account` `save()` writes the
   whole browser jar: `~/.cache/kinora/cookies-chrome-Default.txt` holds 130 sites,
   `cookies-chromium-Profile_3.txt` 102. Keep only google/youtube domains; delete the file on
   sign-out and on account switch (`src/account.rs` `choose`).
2. **Most mixes are 4 bars, not 8** [checked: the "7.5 s" fades at ~127 BPM are 4 bars].
   - `key_bars` (dj.rs ~395) gives 4 for any key pair under 0.4 fit, which is most random pairs.
   - When B has no drop, `lead_fade` falls back to `fade_by_bars`, which picks the bars nearest the
     6 s crossfade: 4.
   - `advance_cue` reasons in `MIX_IN_BARS` = 8 while the fade doesn't.
3. **Next during a mix leaves the new track's EQ stuck** [checked].
   - `cut_mix_short` resets only the bass, so mids stay at -10 dB and highs at -12 until the next load.
   - Gains also jump at a cut or cancel: these use `equal_power` but the mix ran on `blend_in`/`blend_out`.
4. **End of track is reported ~1.5 s late** [likely, fits the numbers exactly]. The echo branch
   (`aecho` up to 3 beats) and `amix` default `duration=longest` keep the chain going after EOF.
   This is the failing mpv test, and a gap on hard cuts. Fix: `amix=...:duration=first`.
5. **Echo beat ignores the live rate** (set once at cue time): taps are off by the stretch, ~25 ms at 5 %.
6. **Metered rules** [likely]:
   - `services.rs` `track_beats`/`grid_of` decode from the remote URL without the metered check.
   - The check fails open when `nmcli` is missing (always on Windows/macOS).
   - The launcher hard-codes `KQ_METERED=no`; make it a visible toggle instead.
7. **No headroom when two tracks overlap**: both near 1.0 at mid-fade, no limiter. Add `alimiter`
   at the end of the chain or -3 dB during overlap.
8. **Analysis bugs** [likely, partly ported to Python on cached waveforms and reproduced]:
   - A bass line that alternates 100/57 % bar to bar fails the drop test (0513J4UejOQ: no drop, while the sections say Drop at 92 s).
   - `last_fall` never tests the last 4 bars (PoQ9rlm2bpM).
   - `first_drop` accepts the drums entry as a drop (ElzG6wIH24g: drop 17 s, real one 128 s).
   - `exit` and `outro` are two detectors that disagree; `Shape.outro` is unused.
   - Even when found, exits sit at 89-96 % of the track, leaving 4-6 bars.
9. **A plan can be lost**: the trigger window is ~0.9 s. If the cue is re-sought (its shape arrived late)
   inside it, the mix falls to the plain last-6 s crossfade. Log a fallback reason per transition.
10. **UI**:
    - If the engine fails to start, the UI says "No DJ here yet, run with KQ_DJ_DEMO" instead of the error.
    - `gsettings` runs on the UI thread (startup and account switch hitch).
11. **Test gaps**:
    - The Transition modes (Blend/Filter/Echo) have zero tests.
    - Untested: Next/seek during a matched fade, half-time pairs, 30-60 s tracks, a late shape inside the trigger window.

## Improvements (mixing quality)

- **Mixable regions, not points.**
  - Analysis gives A's outro as start..end and B's intro as start..end: drums on, no vocals, energy down.
  - Smooth then fills it: 8/16/32 bars (DJs' blends peak at 32-beat multiples, Kim et al. 2020), with B starting at its intro start.
  - This also removes A's outro playing alone for up to 16 bars.
- **Exit rule**: keep the 70 % floor as the default, but allow long outros with at least 16 bars before the end.
  - A 9-min track with a 3-min outro starts it at 67 %.
- **Bass swap on a phrase line** (B's bar 1 of a phrase) instead of at x = 0.5. Use monotonic EQ curves
  (outgoing only falls, incoming only rises: Kim, Yang, Nam, DAFx 2022, from 5,040 real mixes).
- **Tempo ramps**: cap near 5 % (86 % of real DJ tempo changes are under 5 %) and spread the ramp over
  the blend instead of 25-30 s of A alone. Past that, echo out.
- **Order by energy arc**, not loudness (loudness is trimmed to -9 LUFS anyway): low-band energy +
  onset density, small tempo drift, a target curve over the set.
- **Better analysis**:
  - Smooth bass over 2 bars in the drop/exit tests, and search drops to 60 %.
  - Use a novelty curve (checkerboard kernel on per-bar self-similarity) instead of greedy thresholds.
  - Pick the cue phase by the Zehren et al. rule (cue on a 4-bar-period downbeat at high novelty, and the next 4 bars stand on their own).
- **Beat This!** (MIT; a Rust crate `beat-this` exists with an rten backend, the runtime we already use):
  downbeats as a second opinion on unsure tracks (`steady` < 0.15 or bars unsure).
- **Time-stretch**: try Rubber Band (in mpv here, v4.0, R3 "finer" engine, GPL like Kinora).
  Plain resample under 2 % (34 cents, inaudible), Rubber Band above. Measure latency per setting.
- **Performance while playing (11 % → 6 % of a core)**:
  - Render the Ambient shader at ~5 fps and cap the render loop to 30 fps.
  - Stop cloning the queue into a snapshot every 20 ms; have MPRIS wait for changes instead of polling every 200 ms.
  - Release profile: thin LTO, `codegen-units=1`, strip.
  - Spawn `kinora-prepare --serve` lazily.
- **Ground truth**: zero hand marks exist (`~/.cache/kinora-qml/marks/` is empty). 30-40 marked songs
  (bar 1, drop, outro start: three keys in Decks) would turn tuning from guesswork into numbers.

## Cool to have (wow per effort)

1. **Double drop**: B's drop on A's drop, the bass on one deck only. Gate it on key and vocals.
2. **Record the set** to a file with a cue sheet (track list with times).
3. **"Mix this into that now" / jump to the drop**: the nearest good cue pair, chosen by rule.
4. **Energy arc**: plan the set's rise and fall over the next 8-16 tracks.
5. **Key shift ±1 semitone** via Rubber Band `pitch-scale` to rescue key clashes. DJs transpose rarely
   (2.5 %), almost always by one semitone.
6. **Loop rolls and build-ups** (halving loops plus a filter sweep into the drop), and a **riser** transition.
7. **Stem transitions** (djay's Neural Mix idea):
   - HT-Demucs ONNX, ~21 s of CPU per minute of audio, run only on the transition windows (~20-40 s in the background per track).
   - Uses: vocal-free blends, a drums-only intro under A's outro, the bass swap by stem.
   - The biggest wow and the biggest effort.
8. **Editable transitions remembered per pair** (Spotify Mix idea).
9. **Small extras**:
   - Lyrics via LRCLIB; Discord presence.
   - A phone remote (local HTTP/WebSocket); an OBS now-playing text file.
   - Beat-synced visuals.

## Platform (Windows/macOS blockers)

- `decode.rs` uses memfd and `/proc`; `std::os::unix` in `resolver.rs` and `audio_cache.rs`.
- `/proc/<pid>` liveness check in `waveform.rs`; `setpriority` in `analysis.rs`.
- No MPRIS equivalent (use `souvlaki` for SMTC and MPNowPlaying).
- Accounts:
  - `gsettings` is used directly.
  - `kinora-account` is run without the helper wrapper, and its quoting is POSIX-only.
  - Browser names are Linux-only.
  - Chrome/Edge app-bound encryption on Windows.
- `HOME`/`XDG` paths only; a hand-built `file://` URL.
- The whole window is forced onto OpenGL.

## VPS jobs (CPU-heavy, in order)

0. Upload the audio (on wi-fi, not the hotspot): the 16-song session (112 MB), then the cache (1.2 GB, 256 songs).
1. **Analysis census**: the current detectors (structure VERSION 9) over all 256 songs.
   - Shares with exit/drop/steady/bars sure; exit position %; outro length; phrase histogram; time per song.
   - This is the baseline for everything else.
2. **Beat This! census**: downbeats and tempo for all 256; agreement with ours; seconds per song.
3. **Time-stretch shootout**: the same 3 % and 8 % ramps through scaletempo2, Rubber Band R2/R3/R3-short
   and plain resample.
   - Measure CPU, latency, kick smearing, pitch.
   - Produce listening files for each.
4. **Stems speed**: HT-Demucs ONNX (4 stems and vocals-only) on 64-bar windows; seconds per window;
   listening files.
5. **Offline mix renderer + score** (the big one).
   - The engine on a virtual clock (it already takes `with_clock`), so renders run faster than real time.
   - Scores per transition:
     - beat error;
     - 3 s loudness dips and peaks, and true peak;
     - per-band clash (bass/mids/highs);
     - bars where both sing;
     - seconds of A or B alone;
     - fallback reason.
   - Then sweep blend length / swap position / exit rule / ramp cap over ~200 pairs, and keep a
     30-pair golden set as a regression gate per commit.
6. **Flaky test loop**: the full suite 20 times.
