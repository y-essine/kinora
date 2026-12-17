import QtQuick
import QtCore
import QtQuick.Window
import org.kinora.spike as Kinora

// Kinora: the library (Home and search) and the DJ's player, one over the
// other. The player is always there once music plays, so going between the
// two changes nothing about the music.
// The player: what plays (large, with its record), the controls, the queue;
// one column in a narrow window, the queue beside it in a wide one.
Window {
    id: root

    readonly property bool wide: width >= 1000
    readonly property real gutter: width < 720 ? 16 : 24
    // Whether the compositor shows the window (not on another workspace, not minimised).
    readonly property bool seen: visible && visibility !== Window.Minimized && exposure.exposed
    // Music plays and someone can see it: the only time anything loops.
    readonly property bool live: dj.playing && seen && view === "player" && !decksView.covering

    // Which of the two is in front: "library" or "player".
    property string page: "library"
    // The two decks and their waveforms, over the player.
    property bool decks: false
    // "music" or "watch": which of the app's two halves is in front. Kept
    // across restarts.
    readonly property string mode: Theme.saved.mode === "watch" ? "watch" : "music"
    // Watch mode, once it was opened (it is not built before).
    readonly property var watch: watchLoader.item
    readonly property string view: {
        if (mode === "watch")
            return "watch";
        if (!dj.connected)
            return "offline";
        if (page === "library" || dj.phase === "idle")
            return "library";
        if (dj.phase === "error")
            return "error";
        return dj.hasTrack ? "player" : "loading";
    }
    readonly property bool typing: library.typing || settings.typing || ask.typing || (watch !== null && watch.typing)
    // Kinora Connect: another device of the account has the music, and this
    // window shows and steers it.
    readonly property bool remote: dj.remoteName.length > 0
    readonly property bool keys: view === "player"
    // The keys that only steer the music also work while browsing.
    readonly property bool musicKeys: (view === "player" || (view === "library" && dj.hasTrack)) && !typing

    // How far the picture is from side A (0) to side B (1). It follows the
    // crossfade exactly; a cut is softened into a short fade.
    // (Light: in steps of 2 %, so a mix redraws the window a few times a
    // second instead of at every tick.)
    property real shown: Theme.lite ? Math.round(dj.blend * 50) / 50 : dj.blend
    Behavior on shown {
        enabled: !dj.mixing
        NumberAnimation { duration: Theme.lite ? 250 : 450; easing.type: Easing.InOutSine }
    }
    readonly property color tone: Theme.tone(probeA.tone, probeB.tone, shown)
    property bool incomingIsB: false

    // Where things are.
    // Narrow window: how far the player is folded into a bar at the top
    // (0 open, 1 folded), so the queue below it gets the height. The wheel
    // folds it first, then scrolls the queue; back at the queue's top, it opens.
    // `foldGoal` is where the wheel took it, `fold` follows it smoothly.
    property real foldGoal: 0
    property real fold: foldGoal
    readonly property bool folds: !wide && view === "player"
    readonly property real foldTravel: Math.max(120, Math.min(280, column.height - 72))
    Behavior on fold { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
    onFoldsChanged: if (!folds) foldGoal = 0
    function foldBy(pixels) {
        foldGoal = Math.max(0, Math.min(1, foldGoal + pixels / foldTravel));
    }
    readonly property real queueWidth: wide ? Math.round(Math.max(340, Math.min(460, width * 0.28))) : 0
    readonly property real stageWidth: wide ? width - queueWidth - gutter * 3 : width - gutter * 2
    readonly property real barHeight: 44
    readonly property real barY: wide ? gutter - 6 : 8
    readonly property real artSide: wide
        ? Math.round(Math.max(160, Math.min(520, stageWidth * 0.42, height - barHeight - gutter * 2 - 336)))
        : Math.round(Math.max(120, Math.min(400, stageWidth / 1.5, height - 496)))
    readonly property real columnY: wide
        ? Math.round(barY + barHeight + Math.max(8, (height - barY - barHeight - gutter - column.height) / 2 - 6))
        : barY + barHeight + 6

    function setMode(next) {
        if (next === mode)
            return;
        // The video waits while the music is in front.
        if (next === "music" && watch !== null)
            watch.leave();
        decks = false;
        settings.open = false;
        Theme.saved.mode = next;
    }

    // To the library, with the search field ready when asked.
    function browse(search) {
        decks = false;
        page = "library";
        if (search)
            library.focusSearch();
    }

    Component.onCompleted: {
        // Started with something to play: straight to the player.
        if (dj.phase !== "idle" || dj.env("KQ_DJ_SEED").length > 0)
            page = "player";
    }

    width: 1280
    height: 800
    minimumWidth: 400
    minimumHeight: 560
    visible: true
    color: Theme.bgGlass
    title: view === "watch" ? (watch !== null && watch.hasVideo && watch.current.title.length > 0 ? watch.current.title + " – Kinora" : "Kinora Watch")
                            : (dj.hasTrack ? dj.title + " · " + dj.artist + " – Kinora" : "Kinora DJ")

    Kinora.WindowExposure {
        id: exposure
        window: root
        // A video plays: the screen does not dim or lock under it.
        keepAwake: root.watch !== null && root.watch.deck.playing
    }
    onSeenChanged: {
        dj.windowSeen(seen);
        // (Off screen, the library is not synced on a timer.)
        mine.setOnScreen(seen);
    }

    Kinora.DjController {
        id: dj
        onMixingChanged: if (mixing) root.incomingIsB = blend < 0.5
        // Never two things sounding: music that starts here stops the video.
        onPlayingChanged: if (playing && !root.remote && root.watch !== null) root.watch.yieldSound()
    }

    // The Kinora account and its devices (Kinora Connect).
    Kinora.ConnectController {
        id: connect
        onNotice: text => toast.say(text)
        onHasOthersChanged: if (!hasOthers) devices.open = false
    }

    // The listener's own library: likes and playlists, synced with the Kinora account.
    Mine {
        id: mine
        onSaid: text => { if (root.view !== "library") toast.say(text); }
    }
    // The track that is heard, as the library keeps one.
    readonly property var heard: {
        const a = dj.blend < 0.5;
        return { id: dj.hasTrack ? (a ? dj.idA : dj.idB) : "", title: a ? dj.titleA : dj.titleB, artist: a ? dj.artistA : dj.artistB,
                 cover: a ? dj.coverA : dj.coverB, duration: dj.duration };
    }
    // The friends and messages of the Kinora account.
    Social {
        id: social
        connect: connect
        on: mine.socialOn
        seen: root.seen
        onSaid: text => { if (root.view !== "library") toast.say(text); }
    }
    Chats {
        id: chats
        social: social
    }
    // What plays here is told to the friends who may see it: on a new song,
    // on play and pause, and again now and then (the server forgets after 15 minutes).
    readonly property string nowKey: remote || heard.id.length === 0 || dj.phase === "idle" ? "" : heard.id + (dj.phase === "paused" ? "-" : "+")
    onNowKeyChanged: if (social.signedIn) nowSoon.restart()
    Timer {
        id: nowSoon
        interval: 2000
        onTriggered: {
            if (root.nowKey.length > 0)
                social.tellNow(root.heard, dj.phase !== "paused");
            else if (!root.remote)
                social.tellNow(null, false);
        }
    }
    Timer { interval: 600000; repeat: true; running: root.nowKey.endsWith("+") && social.signedIn; onTriggered: social.tellNow(root.heard, true) }
    Connections {
        target: social
        function onLoadedChanged() { if (social.loaded) nowSoon.restart(); }
    }
    readonly property bool heardLiked: heard.id.length > 0 && mine.liked[heard.id] === true

    ToneProbe { id: probeA; source: dj.coverA }
    ToneProbe { id: probeB; source: dj.coverB }

    Shortcut { sequence: "Space"; enabled: root.musicKeys; onActivated: dj.togglePlay() }
    Shortcut { sequence: "N"; enabled: root.musicKeys; onActivated: dj.next() }
    // "That transition sounded wrong": the moment goes into the dev log.
    Shortcut { sequence: "Ctrl+M"; enabled: dj.connected; onActivated: dj.flag("flagged with Ctrl+M") }
    Shortcut { sequence: "P"; enabled: root.musicKeys; onActivated: dj.previous() }
    Shortcut { sequence: "L"; enabled: root.musicKeys && root.heard.id.length > 0 && !root.remote; onActivated: mine.toggle(root.heard) }
    Shortcut { sequence: "Right"; enabled: root.keys && !dj.mixing; onActivated: dj.seek(Math.min(dj.duration - 1, dj.position + 5)) }
    Shortcut { sequence: "Left"; enabled: root.keys && !dj.mixing; onActivated: dj.seek(Math.max(0, dj.position - 5)) }
    Shortcut { sequence: "Up"; enabled: root.keys; onActivated: dj.setVolume(Math.pow(Math.min(1, Math.cbrt(dj.master) + 0.05), 3)) }
    Shortcut { sequence: "Down"; enabled: root.keys; onActivated: dj.setVolume(Math.pow(Math.max(0, Math.cbrt(dj.master) - 0.05), 3)) }
    Shortcut { sequence: "/"; enabled: !root.typing && dj.connected && root.view !== "watch"; onActivated: root.browse(true) }
    Shortcut { sequence: "Ctrl+K"; enabled: dj.connected && root.view !== "watch"; onActivated: root.browse(true) }
    Shortcut { sequence: "/"; enabled: !root.typing && root.view === "watch" && root.watch !== null && !settings.open; onActivated: root.watch.focusSearch() }
    Shortcut { sequence: "Ctrl+K"; enabled: root.view === "watch" && root.watch !== null && !settings.open; onActivated: root.watch.focusSearch() }
    // The two modes: Ctrl+1 the music, Ctrl+2 the videos, Ctrl+Tab the other one.
    // (Watch mode's tabs keep clear of these: Ctrl+PgUp/PgDn and Alt+1..3, see WatchView.)
    Shortcut { sequence: "Ctrl+1"; onActivated: root.setMode("music") }
    Shortcut { sequence: "Ctrl+2"; onActivated: root.setMode("watch") }
    Shortcut { sequence: "Ctrl+Tab"; onActivated: root.setMode(root.mode === "watch" ? "music" : "watch") }
    Shortcut {
        sequence: "Escape"
        enabled: root.view === "watch" && root.watch !== null && !root.typing && !settings.open && !devices.open
        onActivated: root.watch.stepBack()
    }
    Shortcut { sequence: "Ctrl+,"; onActivated: settings.open = !settings.open }
    Shortcut { sequence: "Escape"; enabled: devices.open; onActivated: devices.open = false }
    // Escape leaves the player for the library; in the library, with music
    // on and nothing being typed, it goes back to the player.
    Shortcut {
        sequence: "D"
        enabled: root.musicKeys
        onActivated: {
            if (root.view === "library") {
                root.page = "player";
                root.decks = true;
            } else {
                root.decks = !root.decks;
            }
        }
    }
    Shortcut {
        sequence: "Escape"
        enabled: !root.typing && !root.decks && !settings.open && !devices.open && dj.connected && dj.phase !== "idle" && root.view !== "watch"
        onActivated: root.page = root.page === "library" ? "player" : "library"
    }

    Ambient {
        id: ambient

        readonly property bool onStage: root.view === "player"

        anchors.fill: parent
        sourceA: dj.coverA
        sourceB: dj.coverB
        blend: root.shown
        toneA: probeA.tone
        toneB: probeB.tone
        lamp: onStage ? Qt.point(root.gutter + root.stageWidth / 2, root.columnY + root.artSide * 0.5) : Qt.point(width / 2, height * 0.34)
        reach: onStage ? Math.max(260, root.artSide * 1.35) : Math.min(width, height) * 0.6
        strength: onStage ? 1 : 0.5
        live: root.live
        // Light: Watch mode has the plain background (copying the light over
        // the whole window at every video frame is a cost a weak machine feels).
        visible: !(Theme.lite && root.view === "watch")

        Behavior on strength { NumberAnimation { duration: 400 } }
    }

    // ------------------------------------------------------------ the player
    Item {
        id: player

        anchors.fill: parent
        opacity: root.view === "player" ? 1 : 0
        // Under the Decks view only its frozen, blurred picture is shown.
        visible: opacity > 0 && !decksView.covering
        enabled: root.view === "player"

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }

        Item {
            id: bar
            x: root.gutter
            y: root.barY
            width: root.stageWidth
            height: root.barHeight

            LibraryButton {
                id: back
                anchors { left: parent.left; verticalCenter: parent.verticalCenter }
                icon: "back"
                label: bar.width > 520 ? "Library" : ""
                hint: "Library"
                size: 36
                iconSize: 22
                onActivated: root.browse(false)
            }

            Row {
                anchors { left: back.right; leftMargin: 14; verticalCenter: parent.verticalCenter }
                spacing: 9

                Rectangle { anchors.verticalCenter: parent.verticalCenter; width: 8; height: 8; radius: 4; color: Theme.accent; visible: !root.remote }
                LibraryIcon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: root.remote
                    name: connect.remoteKind === "phone" ? "phone" : (connect.remoteKind === "tablet" ? "tablet" : "laptop")
                    size: 16
                    color: Theme.accent
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, bar.width - back.width - (root.remote ? 250 : 220))
                    elide: Text.ElideRight
                    // (Another device's music: said where it plays, in the accent.)
                    text: root.remote ? "PLAYING ON " + dj.remoteName.toUpperCase() : "DJ ON"
                    color: Theme.accent
                    font.pixelSize: 11
                    font.weight: Font.Bold
                    font.letterSpacing: 1.4
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, bar.width - back.width - 220)
                    visible: !root.remote || dj.phase === "paused"
                    elide: Text.ElideRight
                    text: dj.mixing ? "Mixing into " + (root.incomingIsB ? dj.titleB : dj.titleA)
                                    : (dj.phase === "paused" ? "Paused" : dj.seedLabel)
                    color: Theme.textFaint
                    font.pixelSize: 13
                }
                Spinner { anchors.verticalCenter: parent.verticalCenter; size: 16; visible: dj.busy }
            }

            LibraryButton {
                id: gear
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                icon: "settings"
                hint: "Settings (Ctrl+,)"
                size: 36
                iconSize: 19
                onActivated: settings.open = true
            }

            LibraryButton {
                id: find
                anchors { right: gear.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                icon: "search"
                label: bar.width > 420 ? "Search" : ""
                hint: "Search"
                size: 36
                iconSize: 18
                onActivated: root.browse(true)
            }

            LibraryButton {
                id: heart
                anchors { right: find.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                visible: root.heard.id.length > 0
                icon: root.heardLiked ? "heart" : "heart-line"
                hint: root.heardLiked ? "Remove from Liked songs (L)" : "Like (L)"
                size: 36
                iconSize: 18
                lit: root.heardLiked
                onActivated: mine.toggle(root.heard)
            }

            // The account's devices: only while another one is there.
            LibraryButton {
                anchors { right: heart.visible ? heart.left : find.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                visible: connect.hasOthers
                icon: "devices"
                hint: root.remote ? "Playing on " + dj.remoteName : "Devices"
                size: 36
                iconSize: 19
                lit: root.remote
                onActivated: devices.open = !devices.open
            }
        }

        Column {
            id: column
            x: root.gutter + Math.round((root.stageWidth - width) / 2)
            y: root.columnY - Math.round(queue.shift)
            width: Math.min(root.stageWidth, 760)
            spacing: root.wide ? 26 : 10
            opacity: Math.max(0, 1 - root.fold * 1.6)
            scale: 1 - root.fold * 0.06
            transformOrigin: Item.Top
            visible: opacity > 0

            NowPlaying {
                width: parent.width
                dj: dj
                blend: root.shown
                tone: root.tone
                toneA: probeA.tone
                toneB: probeB.tone
                artSide: root.artSide
                compact: !root.wide
                live: root.live
            }

            Controls {
                width: parent.width
                dj: dj
                tone: root.tone
                compact: !root.wide
                remote: root.remote
                onDecksRequested: root.decks = true
                onDevicesRequested: devices.open = true
            }
        }

        // The folded player: the line the library shows at its bottom, pinned
        // under the top bar. A click on it opens the player again.
        MiniPlayer {
            id: foldBar
            x: root.gutter
            y: Math.round(bar.y + bar.height + 6 + (1 - root.fold) * 16)
            width: root.stageWidth
            dj: dj
            connect: connect
            liked: root.heardLiked
            canLike: root.heard.id.length > 0
            onLikeRequested: mine.toggle(root.heard)
            onOpened: root.foldGoal = 0
            onDevicesRequested: devices.open = !devices.open
            opacity: Math.max(0, root.fold * 2 - 1)
            visible: root.folds && opacity > 0
            enabled: root.foldGoal >= 1
        }

        QueuePanel {
            id: queue
            dj: dj
            framed: root.wide
            x: root.wide ? root.width - root.queueWidth - root.gutter : root.gutter
            // Folding moves the column and the queue up together, as a page
            // scrolls; the folded bar settles in over them.
            readonly property real openY: root.columnY + column.height + 12
            readonly property real foldedY: bar.y + bar.height + 6 + foldBar.height + 10
            readonly property real shift: root.wide ? 0 : Math.max(0, openY - foldedY) * root.fold
            y: root.wide ? root.gutter : Math.round(openY - shift)
            width: root.wide ? root.queueWidth : root.stageWidth
            height: root.height - y - (root.wide ? root.gutter : 10)
            // Until the player is folded, the wheel folds it (handled below).
            view.interactive: root.wide || root.foldGoal >= 1
        }

        // Narrow window: the wheel folds the player before the queue scrolls,
        // and opens it again from the queue's top.
        WheelHandler {
            enabled: root.folds
            acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
            onWheel: event => {
                // A wheel's notches (multiples of 120) fold a good third each;
                // a touchpad's pixels fold as far as the fingers go.
                const a = event.angleDelta.y;
                const notch = a !== 0 && a % 120 === 0;
                const d = notch || event.pixelDelta.y === 0 ? a / 120 * 100 : event.pixelDelta.y;
                const list = queue.view;
                if (d < 0 && root.foldGoal < 1)
                    root.foldBy(-d);
                else if (d > 0 && root.foldGoal > 0 && list.atYBeginning)
                    root.foldBy(-d);
                else if (root.foldGoal >= 1)
                    list.contentY = Math.max(0, Math.min(list.contentHeight - list.height, list.contentY - d));
            }
        }
    }

    // ------------------------------------------------------------- the decks
    DecksView {
        id: decksView
        anchors.fill: parent
        dj: dj
        backdrop: player
        open: root.decks && root.view === "player"
        seen: root.seen
        onCloseRequested: root.decks = false
        Component.onCompleted: root.decks = dj.env("KQ_DECKS") !== ""
    }

    // ------------------------------------------------------------ the library
    LibraryView {
        id: library
        anchors { fill: parent; bottomMargin: mini.shown ? mini.height : 0 }
        dj: dj
        connect: connect
        mine: mine
        ask: ask
        social: social
        chats: chats
        heard: root.heard
        onSettingsRequested: settings.open = true
        onModeRequested: mode => root.setMode(mode)
        active: root.view === "library"
        opacity: root.view === "library" ? 1 : 0
        visible: opacity > 0
        enabled: root.view === "library"

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }
    }

    MiniPlayer {
        id: mini

        readonly property bool shown: root.view === "library" && dj.phase !== "idle"

        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        dj: dj
        connect: connect
        liked: root.heardLiked
        canLike: root.heard.id.length > 0
        onLikeRequested: mine.toggle(root.heard)
        opacity: shown ? 1 : 0
        visible: opacity > 0
        enabled: shown
        onOpened: root.page = "player"
        onDevicesRequested: devices.open = !devices.open

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }
    }

    // What Settings › Watch keeps (beside what Watch mode keeps of its own, in the same file).
    Settings {
        id: watchOptions
        location: StandardPaths.writableLocation(StandardPaths.GenericConfigLocation) + "/kinora-qml/window.ini"
        category: "watch"
        // Sponsors, self-promotion and "subscribe!" are jumped over (SponsorBlock).
        property bool sponsorSkip: true
        // ...only after a click on "Skip".
        property bool sponsorAsk: false
        // Shorts are left out of every list (on unless turned off here).
        property bool hideShorts: true
        // Videos watched to the end leave Home, Subscriptions and search.
        property bool hideWatched: false
        // DeArrow's titles in place of YouTube's.
        property bool dearrow: false
        // Offline videos: the height they are saved at (0: Auto), and the room
        // they may take in GB (0: no limit).
        property int offlineQuality: 0
        property int offlineLimit: 0
    }

    // ---------------------------------------------------------- watch mode
    // Built the first time the mode is opened, and kept after that (a video
    // may wait in it); a session that only plays music never pays for it.
    Loader {
        id: watchLoader

        property bool once: root.mode === "watch"
        // Fullscreen goes back to what the window was (maximised, or not).
        property int before: Window.Windowed
        // (Inside the view, `dj` is its own property.)
        readonly property var music: dj
        // What a live reload puts back: where the view was, and its video.
        property var kept: null

        function build() {
            if (once && status === Loader.Null)
                setSource(Qt.resolvedUrl("WatchView.qml"), { dj: music, connect: connect, options: watchOptions });
        }

        // Development (KQ_LIVE): a QML file was saved. The view is let go,
        // read again from the files and put back where it was.
        function reload() {
            // (Never opened: only forgotten, to be read when it is.)
            if (!once) {
                live.clear();
                live.finished("");
                return;
            }
            // (After a reload that failed there is no view, and what it was is still kept.)
            if (item !== null)
                kept = item.snapshot();
            source = "";
            live.busy = true;
            Qt.callLater(() => {
                live.clear();
                build();
                if (status === Loader.Error)
                    live.finished("Watch mode did not load (the lines above say why); save again to retry");
            });
        }

        anchors.fill: parent
        opacity: root.view === "watch" ? 1 : 0
        visible: opacity > 0
        enabled: root.view === "watch"
        Behavior on opacity { NumberAnimation { duration: Theme.slow } }

        onOnceChanged: build()
        Component.onCompleted: build()
        onLoaded: {
            if (kept !== null) {
                item.restore(kept);
                kept = null;
            }
            if (live.enabled && live.busy) {
                live.busy = false;
                live.finished("");
            }
        }

        Connections {
            target: root
            function onModeChanged() { if (root.mode === "watch") watchLoader.once = true; }
        }

        Binding { target: watchLoader.item; property: "active"; value: root.view === "watch"; when: watchLoader.item !== null }
        Binding { target: watchLoader.item; property: "blocked"; value: settings.open || devices.open || ask.open; when: watchLoader.item !== null }
        Binding { target: watchLoader.item; property: "fullscreen"; value: root.visibility === Window.FullScreen; when: watchLoader.item !== null }

        Connections {
            target: watchLoader.item
            function onModeRequested(mode) { root.setMode(mode); }
            function onSettingsRequested() { settings.open = true; }
            // Never two things sounding: a video that starts stops the music.
            function onSoundTaken() { if (dj.playing && !root.remote) dj.pause(); }
            function onFullscreenRequested(on) {
                if (on && root.visibility !== Window.FullScreen) {
                    watchLoader.before = root.visibility;
                    root.visibility = Window.FullScreen;
                } else if (!on && root.visibility === Window.FullScreen) {
                    root.visibility = watchLoader.before === Window.Maximized ? Window.Maximized : Window.Windowed;
                }
            }
        }
    }

    // Development: with KQ_LIVE, saved QML shows without a restart (Watch mode's screens).
    Kinora.LiveReload {
        id: live
        // A reload is on its way (its end is said once).
        property bool busy: false
        onChanged: watchLoader.reload()
    }

    // ---------------------------------------------------- loading, trouble
    Item {
        anchors.fill: parent
        opacity: root.view === "loading" || root.view === "error" || root.view === "offline" ? 1 : 0
        visible: opacity > 0

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }

        StatusCard {
            // Keeps its words while it fades out.
            property string last: "loading"
            readonly property string now: root.view
            onNowChanged: if (now === "loading" || now === "error" || now === "offline") last = now

            anchors.centerIn: parent
            anchors.verticalCenterOffset: -20
            kind: last
            title: last === "error" ? "The music stopped" : (last === "offline" ? "No DJ here yet" : "Getting the first song ready")
            message: last === "error" ? dj.error
                   : (last === "offline" ? "This build has no audio engine connected. Run it with KQ_DJ_DEMO=1 to try the DJ on made-up music."
                                         : dj.seedLabel)
            primary: last === "error" ? "Try Again" : ""
            secondary: last === "offline" ? "" : "Back to the Library"
            onPrimaryActivated: dj.retry()
            onSecondaryActivated: root.browse(false)
            Component.onCompleted: if (now !== "player" && now !== "library") last = now
        }
    }

    // ------------------------------------------------------------- settings
    // -------------------------------------------------------------- devices
    DevicesPanel {
        id: devices
        anchors.fill: parent
        connect: connect
        dj: dj
        lift: mini.shown ? mini.height + 12 : 16
    }

    // One line from Kinora Connect ("<device> isn't answering").
    LibraryNotice {
        id: toast
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: (mini.shown ? mini.height : 0) + 16 }
    }

    SettingsPanel {
        id: settings
        anchors.fill: parent
        dj: dj
        library: library.controller
        connect: connect
        mine: mine
        ask: ask
        watchOptions: watchOptions
        watchView: root.watch
        // (An account added or removed there changes what Watch mode's Home can show.)
        onOpenChanged: if (!open && root.watch !== null && root.view === "watch") root.watch.controller.open()
    }

    // One question at a time, over everything ("Remove downloads?", a playlist's name).
    Sheet { id: ask }
}
