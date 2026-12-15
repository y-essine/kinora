import QtQuick
import QtCore
import org.kinora.spike as Kinora

// Watch mode: YouTube's videos, with a Home of their own (what was left
// unfinished, the subscriptions, what is recommended), a search, and a
// player made for watching. It is built the first time the mode is opened;
// a session that only plays music never makes it.
//
// Two pages: browsing (the rail, Home, search, a channel or a playlist) and
// the player. The video itself is one thing that moves between them: large
// on the player's page, a small card in the corner while browsing, the whole
// window in fullscreen.
Item {
    id: view

    required property var dj
    // On screen: the mode is Watch and the window is seen.
    property bool active: true
    // A sheet lies over the window (Settings): the keys are not ours.
    property bool blocked: false
    // The window fills the screen.
    property bool fullscreen: false
    signal modeRequested(string mode)
    signal settingsRequested()
    signal fullscreenRequested(bool on)
    // A video starts to sound: the music has to stop.
    signal soundTaken()

    // "home", "subs" or "history".
    property string section: "home"
    // "browse" or "player".
    property string page: "browse"
    // The video in the player: { vid, title, channel, channelId, thumb, seconds, views, age, live }.
    property var current: null
    readonly property bool hasVideo: current !== null
    // A playlist that plays as a queue, and where it is.
    property var queue: []
    property int queueAt: -1
    property string queueTitle
    // What played before in this session, to go back to.
    property var played: []
    // What the player loads, and the video's page, once they are there.
    property var play: ({})
    property var details: ({})
    readonly property var chapters: (details.chapters && details.chapters.length > 0) ? details.chapters : (play.chapters || [])
    readonly property var upNext: details.next ? details.next.map(norm) : []
    readonly property string description: details.description || play.description || ""

    // The video fills the window's width (T), or the whole view (fullscreen).
    property bool theater: prefs.theater
    property bool fakeFull: false
    readonly property bool immersive: (fullscreen || fakeFull) && page === "player" && hasVideo
    readonly property bool watching: page === "player" && hasVideo

    readonly property bool typing: field.typing
    readonly property bool keysOn: active && !blocked && !typing
    // A channel or a playlist is open over the section.
    readonly property bool paging: watch.pageState !== "idle"
    property string query: ""
    readonly property bool searching: query.length >= 2 && !paging

    readonly property bool railWide: width >= 1180
    readonly property real railWidth: page === "browse" ? rail.implicitWidth : 0
    readonly property real stageWidth: width - railWidth
    readonly property real gutter: stageWidth < 720 ? 16 : 24
    readonly property real gap: stageWidth < 720 ? 12 : 16
    readonly property real barHeight: stageWidth < 720 ? 62 : 72
    // Cards are at least 260 wide: a video's picture wants the room.
    readonly property int columns: Math.max(1, Math.floor((stageWidth - gutter * 2 + gap) / (260 + gap)))
    readonly property real side: Math.floor((stageWidth - gutter * 2 - (columns - 1) * gap) / columns)
    readonly property real cardHeight: Math.round(side * 9 / 16) + 10 + 40 + 4 + 18 + 18
    // How much of each watched video was seen: { id: 0..1 }.
    property var progress: ({})
    readonly property alias controller: watch
    // The video and what is remembered of how it is watched.
    readonly property alias deck: stage
    readonly property alias saved: prefs

    // ------------------------------------------------------------- helpers
    function rows(json) {
        try {
            const parsed = JSON.parse(json);
            return Array.isArray(parsed) ? parsed : [];
        } catch (e) {
            return [];
        }
    }

    function thing(json) {
        try {
            const parsed = JSON.parse(json);
            return parsed && typeof parsed === "object" ? parsed : {};
        } catch (e) {
            return {};
        }
    }

    // A clip as the lists keep it (a list model takes no null and no "id").
    function norm(c) {
        return { vid: c.id || c.vid || "", title: c.title || "", channel: c.channel || "", channelId: c.channel_id || c.channelId || "", thumb: c.thumb || "",
                 seconds: c.seconds || 0, views: c.views === null || c.views === undefined ? -1 : c.views, age: c.age || "", live: c.live === true,
                 position: c.position || 0 };
    }

    function fill(model, list) {
        model.clear();
        if (list.length > 0)
            model.append(list.map(norm));
    }

    function count(n) {
        if (n >= 1e9)
            return (n / 1e9).toFixed(n >= 1e10 ? 0 : 1).replace(/\.0$/, "") + "B";
        if (n >= 1e6)
            return (n / 1e6).toFixed(n >= 1e7 ? 0 : 1).replace(/\.0$/, "") + "M";
        if (n >= 1e3)
            return (n / 1e3).toFixed(n >= 1e4 ? 0 : 1).replace(/\.0$/, "") + "K";
        return String(n);
    }

    // "1.2M views · 3 days ago".
    function about(c) {
        const parts = [];
        if (c.live)
            parts.push("Live now");
        if (c.views >= 0)
            parts.push(count(c.views) + (c.live ? " watching" : (c.views === 1 ? " view" : " views")));
        if (c.age && !c.live)
            parts.push(c.age);
        return parts.join(" · ");
    }

    function say(text) {
        notice.say(text);
    }

    // ---------------------------------------------------------- navigation
    function go(key) {
        if (paging)
            watch.closePage();
        if (searching || query.length > 0)
            field.clear();
        section = key;
        page = "browse";
    }

    function focusSearch() {
        if (immersive)
            leaveFullscreen();
        page = "browse";
        field.take();
    }

    function submit() {
        const link = watch.linkOf(field.text);
        if (link.startsWith("video:")) {
            field.clear();
            open({ vid: link.slice(6), title: "", channel: "", channelId: "", thumb: "", seconds: 0, views: -1, age: "", live: false });
        } else if (link.startsWith("list:")) {
            field.clear();
            openList(link.slice(5));
        } else if (query.length >= 2) {
            wait.stop();
            if (paging)
                watch.closePage();
            watch.search(query);
        }
    }

    function openChannel(id) {
        if (!id)
            return;
        if (immersive)
            leaveFullscreen();
        page = "browse";
        watch.openChannel(id);
    }

    function openList(id) {
        page = "browse";
        watch.openPlaylist(id);
    }

    // ------------------------------------------------------------ playing
    // Plays a clip now. `keep`: the queue it belongs to goes on after it.
    function open(c, keep) {
        if (!c || !c.vid)
            return;
        if (current !== null) {
            stage.remember(true);
            if (current.vid !== c.vid)
                played = played.concat([current]).slice(-50);
        }
        if (!keep) {
            queue = [];
            queueAt = -1;
            queueTitle = "";
        }
        // (The keys are the player's from here on, not the search field's.)
        view.forceActiveFocus();
        current = c;
        play = ({});
        details = ({});
        page = "player";
        stage.begin();
        watch.play(JSON.stringify({ id: c.vid, title: c.title, channel: c.channel, channel_id: c.channelId, thumb: c.thumb, seconds: c.seconds,
                                    views: c.views >= 0 ? c.views : null, age: c.age, live: c.live }), prefs.quality, false, false);
        // (The media controls say the new title while it loads.)
        stage.tell();
    }

    // Plays a list of clips as a queue, from one of them.
    function openQueue(clips, from, title) {
        if (clips.length === 0)
            return;
        queue = clips;
        queueAt = Math.max(0, Math.min(clips.length - 1, from));
        queueTitle = title;
        open(clips[queueAt], true);
    }

    function playNext(c) {
        const base = queue.length > 0 ? queue.slice() : (current !== null ? [current] : []);
        const at = queue.length > 0 ? queueAt : 0;
        base.splice(at + 1, 0, c);
        queue = base;
        queueAt = current !== null ? at : -1;
        if (queueTitle.length === 0)
            queueTitle = "Queue";
        if (current === null)
            openQueue(base, 0, queueTitle);
        else
            say("Plays next: " + c.title);
    }

    // What comes after the video that plays: the queue's next, else YouTube's
    // first suggestion that was not just watched.
    readonly property var nextClip: {
        if (queueAt >= 0 && queueAt + 1 < queue.length)
            return queue[queueAt + 1];
        const seen = played.map(c => c.vid);
        for (const c of upNext) {
            if (current && c.vid !== current.vid && seen.indexOf(c.vid) < 0)
                return c;
        }
        return upNext.length > 0 ? upNext[0] : null;
    }
    readonly property bool canGoBack: (queueAt > 0) || played.length > 0

    function next() {
        const c = nextClip;
        if (!c)
            return;
        if (queueAt >= 0 && queueAt + 1 < queue.length) {
            queueAt += 1;
            open(c, true);
        } else {
            open(c, false);
        }
    }

    function previous() {
        // Like every player: back to the start first, then to what was before.
        if (stage.position > 5) {
            stage.seekTo(0);
            return;
        }
        // (Going back is not something to go back to.)
        if (queueAt > 0) {
            queueAt -= 1;
            open(queue[queueAt], true);
            played = played.slice(0, -1);
        } else if (played.length > 0) {
            const before = played.slice();
            const c = before.pop();
            played = before;
            open(c, false);
            played = played.slice(0, -1);
        }
    }

    // Closes the player: nothing plays, nothing is fetched.
    function close() {
        if (current === null)
            return;
        stage.remember(true);
        leaveFullscreen();
        stage.end();
        watch.stop();
        current = null;
        play = ({});
        details = ({});
        queue = [];
        queueAt = -1;
        page = "browse";
    }

    function minimize() {
        leaveFullscreen();
        page = "browse";
    }

    function expand() {
        if (hasVideo)
            page = "player";
    }

    function toggleFullscreen() {
        if (!watching)
            return;
        fullscreenRequested(!fullscreen);
    }

    function leaveFullscreen() {
        fakeFull = false;
        if (fullscreen)
            fullscreenRequested(false);
    }

    function toggleTheater() {
        prefs.theater = !prefs.theater;
    }

    // The music starts: the video stops and gives the media keys back.
    function yieldSound() {
        stage.yield_();
    }

    // The mode is left for Music: the video waits where it is.
    function leave() {
        leaveFullscreen();
        stage.yield_();
    }

    // Development (live reload): where the view is, to be built again there.
    function snapshot() {
        stage.remember(true);
        return { section: section, page: page, current: current, queue: queue, queueAt: queueAt, queueTitle: queueTitle, played: played,
                 playing: stage.wanted, pageJson: watch.pageJson, paging: paging, query: query };
    }

    function restore(was) {
        section = was.section;
        played = was.played;
        if (was.paging) {
            const shown = thing(was.pageJson);
            if (shown.kind === "list" && shown.list)
                watch.openPlaylist(shown.list.id);
            else if (shown.channel)
                watch.openChannel(shown.channel.id);
        } else if (was.query.length >= 2) {
            field.text = was.query;
            query = was.query;
            watch.search(was.query);
        }
        if (was.current !== null) {
            queue = was.queue;
            queueAt = was.queueAt;
            queueTitle = was.queueTitle;
            open(was.current, true);
            if (!was.playing)
                stage.setPlaying(false);
            if (was.page === "browse")
                page = "browse";
        }
    }

    // Escape, one step at a time.
    function stepBack() {
        if (stage.menuOpen)
            stage.closeMenu();
        else if (immersive)
            leaveFullscreen();
        else if (page === "player")
            minimize();
        else if (paging)
            watch.closePage();
        else if (query.length > 0)
            field.clear();
        else if (hasVideo)
            expand();
    }

    onActiveChanged: if (active) watch.open()
    // (The view goes, in development on a live reload: the media controls are not its any more.)
    Component.onDestruction: watch.sessionEnd()
    Component.onCompleted: {
        if (active)
            watch.open();
        progress = thing(watch.progressJson);
        const scene = dj.env("KQ_WATCH_SCENE");
        if (scene.length > 0)
            script.run(scene.split(","));
    }

    Settings {
        id: prefs
        location: StandardPaths.writableLocation(StandardPaths.GenericConfigLocation) + "/kinora-qml/window.ini"
        category: "watch"
        // 0..100, as the slider shows it.
        property real volume: 70
        property bool muted: false
        property bool autoplay: true
        // The height to play at most; 0 is Auto.
        property int quality: 0
        property bool captions: false
        property string captionLang: ""
        property bool theater: false
    }

    Kinora.WatchController {
        id: watch
        onNotice: text => notice.say(text)
        onProgressJsonChanged: view.progress = view.thing(progressJson)
        onPlayStateChanged: {
            if (playState === "ready") {
                view.play = view.thing(playJson);
                // (A pasted link knew only its id.)
                if (view.current !== null && view.current.title.length === 0)
                    view.current = Object.assign({}, view.current, { title: view.play.title || "", channel: view.play.channel || "", channelId: view.play.channel_id || "",
                                                               seconds: view.play.seconds || 0 });
                stage.start();
            } else if (playState === "error") {
                stage.fail(playError);
            }
        }
        onDetailsJsonChanged: {
            view.details = view.thing(detailsJson);
            const known = view.details.clip;
            if (view.current !== null && known && view.current.thumb.length === 0 && known.thumb)
                view.current = Object.assign({}, view.current, { thumb: known.thumb });
        }
        onMedia: (what, value) => stage.steer(what, value)
    }

    // Typing waits a moment before asking, so a word is one question.
    Timer { id: wait; interval: 320; onTriggered: watch.search(view.query) }

    // ------------------------------------------------------------ the keys
    // YouTube's, as far as they go. Letters and digits only while nothing is typed.
    Shortcut { sequences: ["K", "Space"]; enabled: view.keysOn && view.hasVideo; onActivated: stage.toggle() }
    Shortcut { sequence: "J"; enabled: view.keysOn && view.hasVideo; onActivated: stage.jump(-10) }
    Shortcut { sequence: "L"; enabled: view.keysOn && view.hasVideo; onActivated: stage.jump(10) }
    Shortcut { sequence: "Left"; enabled: view.keysOn && view.watching; onActivated: stage.jump(-5) }
    Shortcut { sequence: "Right"; enabled: view.keysOn && view.watching; onActivated: stage.jump(5) }
    Shortcut { sequence: "Up"; enabled: view.keysOn && view.watching; onActivated: stage.volumeBy(5) }
    Shortcut { sequence: "Down"; enabled: view.keysOn && view.watching; onActivated: stage.volumeBy(-5) }
    Shortcut { sequence: "M"; enabled: view.keysOn && view.hasVideo; onActivated: stage.toggleMute() }
    Shortcut { sequence: "C"; enabled: view.keysOn && view.hasVideo; onActivated: stage.toggleCaptions() }
    Shortcut { sequence: "F"; enabled: view.keysOn && view.watching; onActivated: view.toggleFullscreen() }
    Shortcut { sequence: "T"; enabled: view.keysOn && view.watching && !view.immersive; onActivated: view.toggleTheater() }
    Shortcut { sequence: "I"; enabled: view.keysOn && view.hasVideo; onActivated: view.page === "player" ? view.minimize() : view.expand() }
    Shortcut { sequences: [">", "Shift+."]; enabled: view.keysOn && view.hasVideo; onActivated: stage.speedBy(1) }
    Shortcut { sequences: ["<", "Shift+,"]; enabled: view.keysOn && view.hasVideo; onActivated: stage.speedBy(-1) }
    Shortcut { sequence: "."; enabled: view.keysOn && view.watching; onActivated: stage.stepFrame(false) }
    Shortcut { sequence: ","; enabled: view.keysOn && view.watching; onActivated: stage.stepFrame(true) }
    Shortcut { sequences: ["N", "Shift+N"]; enabled: view.keysOn && view.hasVideo; onActivated: view.next() }
    Shortcut { sequences: ["P", "Shift+P"]; enabled: view.keysOn && view.hasVideo; onActivated: view.previous() }
    Shortcut { sequence: "Home"; enabled: view.keysOn && view.watching; onActivated: stage.seekTo(0) }
    Shortcut { sequence: "End"; enabled: view.keysOn && view.watching; onActivated: stage.seekTo(Math.max(0, stage.duration - 1)) }
    Repeater {
        model: 10
        Item {
            id: digit
            required property int index
            Shortcut { sequence: String(digit.index); enabled: view.keysOn && view.watching; onActivated: stage.seekTo(stage.duration * digit.index / 10) }
        }
    }

    // ------------------------------------------------------------ browsing
    SideRail {
        id: rail
        height: parent.height
        expanded: view.railWide
        visible: view.page === "browse"
        mode: "watch"
        items: [
            { key: "home", icon: "home", label: "Home", badge: 0 },
            { key: "subs", icon: "subscriptions", label: "Subscriptions", badge: 0 },
            { key: "history", icon: "history", label: "History", badge: 0 }
        ]
        current: view.paging || view.searching ? "" : view.section
        foot: watch.demo ? "Made-up videos" : (watch.signedIn ? "YouTube account" : "No YouTube account")
        footNote: watch.demo ? "Nothing is asked of YouTube" : (watch.signedIn ? "Feeds only. Playback is anonymous" : "Search works without one")
        onPicked: key => view.go(key)
        onFootPicked: view.settingsRequested()
        onModePicked: mode => view.modeRequested(mode)
    }

    Item {
        id: body
        x: view.railWidth
        width: view.stageWidth
        height: parent.height

        // ------------------------------------------------------------- the top
        Item {
            id: bar
            width: parent.width
            height: view.barHeight
            visible: !view.immersive
            z: 2

            LibraryButton {
                id: back
                visible: view.page === "player" || view.paging
                anchors { left: parent.left; leftMargin: view.gutter; verticalCenter: parent.verticalCenter }
                icon: "back"
                label: bar.width > 900 ? (view.page === "player" ? "Browse" : "Back") : ""
                hint: view.page === "player" ? "Keep watching in the corner (Esc)" : "Back"
                size: 38
                iconSize: 22
                onActivated: view.page === "player" ? view.minimize() : watch.closePage()
            }

            LibraryField {
                id: field
                readonly property real leftEdge: back.visible ? back.x + back.width + 12 : view.gutter
                readonly property real room: bar.width - leftEdge - view.gutter - barTools.width - 12
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(640, room)
                x: Math.max(leftEdge, Math.min(Math.round((bar.width - width) / 2), bar.width - view.gutter - barTools.width - 12 - width))
                placeholder: "Search videos and channels, or paste a link"
                busy: watch.searchState === "loading" && view.searching
                onEdited: text => {
                    view.query = text.trim();
                    if (view.query.length < 2 || watch.linkOf(text).length > 0) {
                        wait.stop();
                        watch.search("");
                    } else {
                        if (view.page === "player")
                            view.minimize();
                        if (view.paging)
                            watch.closePage();
                        wait.restart();
                    }
                }
                onAccepted: view.submit()
                onBlurred: view.forceActiveFocus()
            }

            Row {
                id: barTools
                anchors { right: parent.right; rightMargin: view.gutter; verticalCenter: parent.verticalCenter }
                spacing: 8

                LibraryButton {
                    visible: watch.signedIn && view.page === "browse"
                    icon: "refresh"
                    hint: "Refresh"
                    size: 38
                    enabled: !watch.refreshing
                    onActivated: watch.refresh()
                }
                LibraryButton {
                    icon: "settings"
                    hint: "Settings (Ctrl+,)"
                    size: 38
                    iconSize: 19
                    onActivated: view.settingsRequested()
                }
            }
        }

        // ------------------------------------------------------------ the pages
        Item {
            id: pages
            y: bar.height
            width: parent.width
            height: parent.height - bar.height
            clip: true
            visible: opacity > 0
            opacity: view.page === "browse" ? 1 : 0
            enabled: view.page === "browse"
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            WatchHome {
                readonly property bool shown: !view.searching && !view.paging
                anchors.fill: parent
                view: view
                watch: watch
                opacity: shown ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            WatchSearch {
                anchors.fill: parent
                view: view
                watch: watch
                opacity: view.searching ? 1 : 0
                visible: opacity > 0
                enabled: view.searching
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            WatchPage {
                anchors.fill: parent
                view: view
                watch: watch
                opacity: view.paging ? 1 : 0
                visible: opacity > 0
                enabled: view.paging
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }
        }

        // ----------------------------------------------------------- the player
        WatchPlayer {
            id: playerPage
            y: bar.height
            width: parent.width
            height: parent.height - bar.height
            view: view
            watch: watch
            visible: opacity > 0
            opacity: view.page === "player" ? 1 : 0
            enabled: view.page === "player"
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        }
    }

    // While browsing, the video is a card in the corner.
    Item {
        id: miniSlot
        readonly property real wide: Math.round(Math.max(280, Math.min(420, view.stageWidth * 0.3)))
        anchors { right: parent.right; bottom: parent.bottom; rightMargin: view.gutter; bottomMargin: view.gutter }
        width: wide
        height: Math.round(wide * 9 / 16) + 52
        visible: view.hasVideo && view.page === "browse"
    }

    // In fullscreen, the whole view.
    Item { id: fullSlot; anchors.fill: parent }

    // The video: one thing, moved between the page, the corner and the whole window.
    WatchStage {
        id: stage
        parent: view.immersive ? fullSlot : (view.page === "player" ? playerPage.slot : miniSlot)
        anchors.fill: parent
        view: view
        watch: watch
        layout: view.immersive ? "full" : (view.page === "player" ? "page" : "mini")
        visible: view.hasVideo
    }

    LibraryNotice {
        id: notice
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 20 }
        z: 5
    }

    // KQ_WATCH_SCENE: steps for looking at the screens without a hand on them
    // (dev/watch.sh), a comma apart: `wait:SECONDS`, `play:ID`, `seek:SECONDS`,
    // `pause`, `theater`, `full`, `mini`, `expand`, `menu:PANE`, `controls`,
    // `captions`, `end`, `search:WORDS`, `channel:ID`, `list:ID`, `section:KEY`,
    // `queue:ID` (a playlist, played from its first video), `speed:STEPS`, `next`,
    // `more` (the whole description).
    Timer {
        id: script
        property var steps: []
        function run(list) {
            steps = list;
            interval = 900;
            start();
        }
        onTriggered: {
            if (steps.length === 0)
                return;
            const step = steps.shift();
            const at = step.indexOf(":");
            const what = at < 0 ? step : step.slice(0, at), arg = at < 0 ? "" : step.slice(at + 1);
            interval = 350;
            if (what === "wait")
                interval = Math.round(Number(arg) * 1000);
            else if (what === "play")
                view.open({ vid: arg, title: "", channel: "", channelId: "", thumb: "", seconds: 0, views: -1, age: "", live: false });
            else if (what === "warm")
                watch.warm(arg);
            else if (what === "seek")
                stage.seekTo(Number(arg));
            else if (what === "pause")
                stage.setPlaying(false);
            else if (what === "theater")
                view.toggleTheater();
            else if (what === "full")
                view.fakeFull = !view.fakeFull;
            else if (what === "mini")
                view.minimize();
            else if (what === "expand")
                view.expand();
            else if (what === "menu")
                stage.openMenu(arg);
            else if (what === "controls")
                stage.pin = true;
            else if (what === "captions")
                stage.toggleCaptions();
            else if (what === "end")
                stage.seekTo(Math.max(0, stage.duration - 1.5));
            else if (what === "search") {
                field.text = arg;
                view.query = arg;
                watch.search(arg);
            } else if (what === "channel")
                view.openChannel(arg);
            else if (what === "list")
                view.openList(arg);
            else if (what === "queue") {
                pendingQueue.listId = arg;
                view.openList(arg);
            } else if (what === "section")
                view.go(arg);
            else if (what === "speed")
                stage.speedBy(Number(arg));
            else if (what === "next")
                view.next();
            else if (what === "more")
                playerPage.showMore();
            if (steps.length > 0)
                start();
        }
    }
    QtObject { id: pendingQueue; property string listId }
    Connections {
        target: watch
        function onPageStateChanged() {
            if (watch.pageState !== "ready" || pendingQueue.listId.length === 0)
                return;
            const page = view.thing(watch.pageJson);
            if (page.kind === "list" && page.list && page.list.id === pendingQueue.listId) {
                pendingQueue.listId = "";
                view.openQueue((page.clips || []).map(view.norm), 0, page.list.title);
            }
        }
    }
}
