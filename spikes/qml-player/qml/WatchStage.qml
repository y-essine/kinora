import QtQuick
import org.kinora.spike as Kinora

// The video and everything laid over it: the controls that come and go with
// the pointer, the menus, the card that counts down to the next video. It
// is the same thing on the player's page, in the corner while browsing
// (`layout: "mini"`) and across the whole window (`"full"`); only what lies
// over the picture changes.
//
// It also owns how the video plays: loading it where it was left, the volume
// and speed, captions, what is told to the system (media keys, a screen that
// stays awake) and what is remembered (how far it was watched).
Item {
    id: stage

    required property var view
    required property var watch
    // "page", "mini" or "full".
    property string layout: "page"
    readonly property bool mini: layout === "mini"

    readonly property var mpv: deck.item
    // The file is open and shows.
    property bool ready: false
    // The sharp picture that takes over from the one it starts on.
    property string sharper: ""
    // When the video was asked for (its first frame is timed from there).
    property real asked: 0
    // The video after this one was looked up ahead (once, near the end).
    property string warmedNext: ""
    // What went wrong, said plainly; empty when nothing did.
    property string failure
    // The user wants it to play (it may still be loading).
    property bool wanted: true
    readonly property bool ended: mpv !== null && ready && mpv.ended
    readonly property bool playing: mpv !== null && ready && wanted && !mpv.ended
    readonly property bool busy: failure.length === 0 && (!ready || (mpv !== null && (mpv.buffering || mpv.seeking) && wanted && !mpv.ended))
    readonly property real position: mpv !== null && ready ? mpv.position : resumeAt
    readonly property real duration: mpv !== null && ready && mpv.duration > 0 ? mpv.duration : (view.current ? view.current.seconds : 0)
    readonly property bool live: view.play.live === true
    property real speed: 1
    readonly property var speeds: [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2]
    // Which of the video's caption tracks shows; -1 for none.
    property int caption: -1
    readonly property var captions: view.play.captions || []
    // Where the file is to start (a change of quality goes on where it was).
    property real resumeAt: 0
    property real carryOn: -1
    property int tries: 0
    // The video has the system's media controls (the music does not).
    property bool owns: false
    // The countdown to the next video was called off for this one.
    property bool stay: false

    // The controls show: the pointer moved lately, or something is open.
    property bool awake: false
    // (Held open by a scene, for a picture.)
    property bool pin: false
    readonly property bool menuOpen: menu.pane.length > 0
    readonly property bool shown: !mini && (pin || awake || menuOpen || controls.held || !playing || busy)

    // ---------------------------------------------------------- the video
    // A new video is on its way: the old one is let go.
    // What comes next is looked up while this one ends, so it starts at once.
    readonly property bool nearEnd: ready && !live && mpv !== null && mpv.duration > 0 && mpv.duration - mpv.position < 20
    onNearEndChanged: {
        const coming = nearEnd && (view.saved.autoplay || view.queueAt >= 0) ? view.nextClip : null;
        if (coming && coming.vid !== warmedNext) {
            warmedNext = coming.vid;
            watch.warm(coming.vid);
        }
    }

    function begin() {
        ready = false;
        sharper = "";
        asked = Date.now();
        failure = "";
        wanted = true;
        stay = false;
        carryOn = -1;
        tries = 0;
        caption = -1;
        resumeAt = view.current ? watch.resumeAt(view.current.vid) : 0;
        menu.pane = "";
        if (mpv !== null)
            mpv.stop();
        wake();
    }

    // Its streams are known: play them.
    function start() {
        if (mpv === null || !view.play.video)
            return;
        const p = view.play;
        failure = "";
        ready = false;
        if (p.user_agent)
            mpv.setOption("user-agent", p.user_agent);
        // On a connection that counts its data: no more read ahead than
        // needed, and a stream that picks its own quality (live) stays low.
        mpv.setOption("cache-secs", p.metered ? "20" : "60");
        mpv.setOption("hls-bitrate", p.metered ? "1500000" : "max");
        const at = carryOn >= 0 ? carryOn : watch.resumeAt(p.id);
        carryOn = -1;
        resumeAt = at;
        mpv.paused = !wanted;
        // Left to pick its quality, it starts on a light picture (its first
        // frame comes sooner) and the sharp one takes over once it plays.
        sharper = p.start ? p.video : "";
        mpv.load(p.start || p.video, p.audio || "", at);
        if (wanted)
            take();
        if (p.capped)
            view.say("Metered connection: playing at " + p.height + "p");
    }

    function fail(message) {
        ready = false;
        failure = message;
        wake();
    }

    // Asks for the streams again: another quality, or links that stopped working.
    function reload(height, chosen, fresh) {
        if (view.current === null)
            return;
        if (ready && mpv !== null)
            carryOn = mpv.ended ? 0 : mpv.position;
        const c = view.current;
        ready = false;
        failure = "";
        watch.play(JSON.stringify({ id: c.vid, title: c.title, channel: c.channel, channel_id: c.channelId, thumb: c.thumb, seconds: c.seconds,
                                    views: c.views >= 0 ? c.views : null, age: c.age, live: c.live }), height, chosen, fresh);
    }

    function retry() {
        tries = 0;
        reload(view.saved.quality, false, true);
    }

    // Nothing plays any more.
    function end() {
        owns = false;
        ready = false;
        failure = "";
        if (mpv !== null)
            mpv.stop();
    }

    // ------------------------------------------------------------ steering
    function setPlaying(on) {
        wanted = on;
        if (mpv === null)
            return;
        if (on && mpv.ended) {
            stay = false;
            mpv.seek(0);
        }
        mpv.paused = !on;
        if (on)
            take();
        else
            remember(true);
        tell();
    }

    function toggle() {
        if (failure.length > 0)
            return;
        setPlaying(!(wanted && !ended));
        flash.show(wanted ? "play" : "pause");
        wake();
    }

    function seekTo(seconds) {
        if (mpv === null || !ready || live)
            return;
        mpv.seek(Math.max(0, Math.min(duration > 0 ? duration - 0.2 : seconds, seconds)));
        wake();
        tellSoon.restart();
    }

    function jump(seconds) {
        if (mpv === null || !ready || live)
            return;
        if (mpv.ended && seconds > 0)
            return;
        mpv.seekBy(seconds);
        osd.say((seconds > 0 ? "+" : "−") + Math.abs(seconds) + " s");
        wake();
        tellSoon.restart();
    }

    function stepFrame(back) {
        if (mpv === null || !ready || playing)
            return;
        mpv.frameStep(back);
        wake();
    }

    function setVolume(value) {
        view.saved.volume = Math.max(0, Math.min(100, Math.round(value)));
        if (view.saved.volume > 0)
            view.saved.muted = false;
        tellSoon.restart();
    }

    function volumeBy(step) {
        setVolume(view.saved.volume + step);
        osd.say("Volume " + view.saved.volume + " %");
        wake();
    }

    function toggleMute() {
        view.saved.muted = !view.saved.muted;
        osd.say(view.saved.muted ? "Muted" : "Volume " + view.saved.volume + " %");
        wake();
    }

    function setSpeed(value) {
        speed = value;
        osd.say(value === 1 ? "Normal speed" : value + "×");
        tellSoon.restart();
    }

    function speedBy(steps) {
        const at = Math.max(0, speeds.indexOf(speed));
        setSpeed(speeds[Math.max(0, Math.min(speeds.length - 1, at + steps))]);
        wake();
    }

    // Shows the caption track at `index` of the video's own; -1 shows none.
    function setCaption(index) {
        if (mpv === null)
            return;
        if (index < 0 || index >= captions.length) {
            caption = -1;
            mpv.subtitle = 0;
            view.saved.captions = false;
            return;
        }
        const track = captions[index];
        caption = index;
        view.saved.captions = true;
        view.saved.captionLang = track.lang;
        // Fetched the first time it is asked for, found again after that.
        const known = mpv.subtitles.find(sub => sub.title === track.name);
        if (known)
            mpv.subtitle = known.id;
        else
            mpv.addSubtitle(track.url, track.name, track.lang);
    }

    function toggleCaptions() {
        if (captions.length === 0) {
            osd.say("No captions for this video");
        } else if (caption >= 0) {
            setCaption(-1);
            osd.say("Captions off");
        } else {
            const mine = captions.findIndex(track => track.lang === view.saved.captionLang);
            setCaption(Math.max(0, mine));
            osd.say("Captions: " + captions[caption].name);
        }
        wake();
    }

    function openMenu(pane) {
        menu.pane = pane || "main";
        wake();
    }

    function closeMenu() {
        menu.pane = "";
    }

    function wake() {
        awake = true;
        sleep.restart();
    }

    // ----------------------------------------------------- told and kept
    // The video sounds: the music stops, the media keys are the video's.
    function take() {
        owns = true;
        view.soundTaken();
        tell();
    }

    // The music sounds (or the mode is left): the video waits.
    function yield_() {
        if (mpv !== null && wanted) {
            wanted = false;
            mpv.paused = true;
        }
        remember(true);
        owns = false;
        watch.sessionEnd();
    }

    function tell() {
        if (!owns || view.current === null)
            return;
        watch.session(position, live ? 0 : duration, playing, view.saved.muted ? 0 : view.saved.volume / 100, speed, view.canGoBack);
    }

    // How far it was watched, for the next time.
    function remember(publish) {
        if (mpv === null || !ready || live || duration <= 0)
            return;
        watch.note(mpv.ended ? duration : mpv.position, duration, publish);
    }

    // The system's media controls ask for something.
    function steer(what, value) {
        if (view.current === null)
            return;
        if (what === "play")
            setPlaying(true);
        else if (what === "pause")
            setPlaying(false);
        else if (what === "toggle")
            setPlaying(!(wanted && !ended));
        else if (what === "next")
            view.next();
        else if (what === "previous")
            view.previous();
        else if (what === "seek")
            seekTo(value);
        else if (what === "volume")
            setVolume(value * 100);
    }

    onPlayingChanged: {
        watch.keepAwake(playing);
        tell();
        if (playing)
            wake();
    }
    onEndedChanged: {
        if (ended) {
            remember(true);
            tell();
        }
    }
    // Captions stand clear of the controls while those show.
    onShownChanged: if (mpv !== null) mpv.setOption("sub-margin-y", shown ? "118" : "40")
    onLayoutChanged: {
        menu.pane = "";
        wake();
    }
    Component.onDestruction: watch.keepAwake(false)

    Timer { id: sleep; interval: 2600; onTriggered: stage.awake = false }
    // While it plays: where it is, kept every few seconds and told to the
    // media controls now and then (they count on by themselves in between).
    Timer { interval: 5000; repeat: true; running: stage.playing; onTriggered: stage.remember(false) }
    Timer { interval: 15000; repeat: true; running: stage.playing && stage.owns; onTriggered: stage.tell() }
    Timer { id: tellSoon; interval: 250; onTriggered: stage.tell() }

    // ----------------------------------------------------------- the picture
    Rectangle {
        id: frame
        anchors { fill: parent; bottomMargin: stage.mini ? 52 : 0 }
        color: "black"
        clip: true

        // The player exists only while there is a video: closing it gives its memory back.
        Loader {
            id: deck
            anchors.fill: parent
            active: stage.view.hasVideo
            sourceComponent: Kinora.MpvItem {
                video: true
                volume: stage.view.saved.volume
                muted: stage.view.saved.muted
                speed: stage.speed
                Component.onCompleted: {
                    // The end of a video is a still picture, not a pause of its own.
                    setOption("keep-open-pause", "no");
                    setOption("sub-font-size", "44");
                    setOption("sub-border-size", "2.4");
                    setOption("sub-margin-y", stage.shown ? "118" : "40");
                }
                // Its first picture is there.
                onPlaybackRestarted: {
                    if (stage.asked > 0 && stage.ready) {
                        watch.firstFrame(Date.now() - stage.asked, stage.view.play.lookup_ms || 0, stage.view.play.warm === true);
                        stage.asked = 0;
                    }
                    if (stage.sharper.length > 0 && stage.ready) {
                        sharpen(stage.sharper);
                        stage.sharper = "";
                    }
                }
                onLoaded: {
                    stage.ready = true;
                    stage.tries = 0;
                    stage.tell();
                    if (stage.view.saved.captions && stage.captions.length > 0) {
                        const mine = stage.captions.findIndex(track => track.lang === stage.view.saved.captionLang);
                        stage.setCaption(Math.max(0, mine));
                    }
                }
                onFailed: message => {
                    // Links run out: asked for once more, where it was.
                    if (stage.tries === 0) {
                        stage.tries = 1;
                        stage.reload(stage.view.saved.quality, false, true);
                    } else {
                        stage.fail("This video stopped loading. Check the connection and try again.");
                    }
                }
            }
        }

        // Until the first frame is there, and once the last one is gone: black, with the video's own picture.
        // (The player under it stays in the scene, so it has something to draw into.)
        Rectangle {
            anchors.fill: parent
            color: "black"
            // (And at the end, under the card of what comes next.)
            visible: !stage.ready || stage.ended

            Image {
                anchors.fill: parent
                visible: stage.view.current !== null && stage.view.current.thumb.length > 0
                source: visible ? stage.view.current.thumb : ""
                sourceSize: Qt.size(960, 540)
                fillMode: Image.PreserveAspectCrop
                asynchronous: true
                opacity: 0.45
            }
        }

        // A click plays or pauses, two fill the screen; a pointer that rests
        // goes away with the controls.
        MouseArea {
            id: touch
            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton
            cursorShape: stage.mini ? Qt.PointingHandCursor : (stage.shown ? Qt.ArrowCursor : Qt.BlankCursor)
            onPositionChanged: stage.wake()
            onPressed: stage.view.forceActiveFocus()
            onClicked: {
                if (stage.mini)
                    stage.view.expand();
                else if (stage.menuOpen)
                    stage.closeMenu();
                else
                    stage.toggle();
            }
            onDoubleClicked: {
                if (stage.mini)
                    return;
                // (The first click paused or played: put that back.)
                stage.setPlaying(!(stage.wanted && !stage.ended));
                stage.view.toggleFullscreen();
            }
            // The wheel scrolls the page; it never changes the volume (the user).
            onWheel: wheel => wheel.accepted = false
        }

        Spinner {
            anchors.centerIn: parent
            size: stage.mini ? 28 : 44
            color: "white"
            visible: stage.busy
        }

        // Played or paused: said once, in the middle.
        Rectangle {
            id: flash
            function show(icon) {
                glyph.name = icon;
                fade.restart();
            }
            anchors.centerIn: parent
            width: 76
            height: 76
            radius: 38
            color: Qt.rgba(0, 0, 0, 0.55)
            opacity: 0
            visible: opacity > 0 && !stage.mini
            LibraryIcon { id: glyph; anchors.centerIn: parent; size: 36; color: "white" }
            ParallelAnimation {
                id: fade
                NumberAnimation { target: flash; property: "opacity"; from: 0.95; to: 0; duration: 420; easing.type: Easing.OutCubic }
                NumberAnimation { target: flash; property: "scale"; from: 0.9; to: 1.15; duration: 420; easing.type: Easing.OutCubic }
            }
        }

        // What a key just did ("+10 s", "Volume 55 %", "1.5×").
        Rectangle {
            id: osd
            function say(text) {
                word.text = text;
                opacity = 1;
                gone.restart();
            }
            anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: stage.layout === "full" ? 72 : 22 }
            width: word.implicitWidth + 28
            height: 36
            radius: 18
            color: Qt.rgba(0, 0, 0, 0.62)
            opacity: 0
            visible: opacity > 0 && !stage.mini
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            Text { id: word; anchors.centerIn: parent; color: "white"; font.pixelSize: 14; font.weight: Font.DemiBold; font.features: { "tnum": 1 } }
            Timer { id: gone; interval: 900; onTriggered: osd.opacity = 0 }
        }

        // It could not be played.
        Column {
            anchors.centerIn: parent
            width: Math.min(parent.width - 48, 460)
            spacing: 14
            visible: stage.failure.length > 0 && !stage.mini

            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "alert"; size: 34; color: Theme.textDim }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: stage.failure
                color: Theme.text
                lineHeight: 1.25
                font.pixelSize: 15
                font.weight: Font.DemiBold
            }
            Row {
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 10
                TextButton { label: "Try again"; primary: true; onActivated: stage.retry() }
                TextButton { visible: stage.view.nextClip !== null; label: "Play the next one"; onActivated: stage.view.next() }
            }
        }

        // The title, over the picture, where the page around it is gone.
        Rectangle {
            anchors { left: parent.left; right: parent.right; top: parent.top }
            height: 96
            visible: opacity > 0
            opacity: stage.layout === "full" && stage.shown ? 1 : 0
            gradient: Gradient {
                GradientStop { position: 0; color: Qt.rgba(0, 0, 0, 0.7) }
                GradientStop { position: 1; color: "transparent" }
            }
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            Column {
                anchors { left: parent.left; right: parent.right; top: parent.top; margins: 22 }
                spacing: 3
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: stage.view.current ? stage.view.current.title : ""
                    color: "white"
                    font.pixelSize: 19
                    font.weight: Font.Bold
                }
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: stage.view.current ? stage.view.current.channel : ""
                    color: Qt.rgba(1, 1, 1, 0.75)
                    font.pixelSize: 13
                }
            }
        }

        WatchControls {
            id: controls
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            stage: stage
            view: stage.view
            visible: opacity > 0
            opacity: stage.shown ? 1 : 0
            enabled: stage.shown
            Behavior on opacity { NumberAnimation { duration: stage.shown ? 120 : Theme.slow; easing.type: Easing.OutCubic } }
        }

        WatchMenu {
            id: menu
            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 14; bottomMargin: controls.height - 2 }
            stage: stage
            view: stage.view
        }

        WatchNextCard {
            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 18; bottomMargin: controls.height + 8 }
            stage: stage
            view: stage.view
            // At the end: what comes next, counted down to when autoplay is on.
            open: stage.ended && !stage.mini && stage.failure.length === 0
        }

        // In the corner: how far it is, along the bottom edge.
        Rectangle {
            visible: stage.mini
            anchors.bottom: parent.bottom
            height: 3
            width: stage.duration > 0 ? parent.width * Math.max(0, Math.min(1, stage.position / stage.duration)) : 0
            color: Theme.accent
        }

        // In the corner, with the pointer on it: pause, and put it away.
        Rectangle {
            anchors.fill: parent
            visible: opacity > 0
            opacity: stage.mini && (touch.containsMouse || miniPlay.hovered || miniClose.hovered) ? 1 : 0
            color: Qt.rgba(0, 0, 0, 0.42)
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            LibraryButton {
                id: miniPlay
                readonly property bool hovered: hoverPlay.hovered
                anchors.centerIn: parent
                size: 52
                iconSize: 28
                solid: true
                icon: stage.ended ? "replay" : (stage.wanted ? "pause" : "play")
                hint: ""
                onActivated: stage.setPlaying(!(stage.wanted && !stage.ended))
                HoverHandler { id: hoverPlay }
            }
            LibraryButton {
                id: miniClose
                readonly property bool hovered: hoverClose.hovered
                anchors { right: parent.right; top: parent.top; margins: 8 }
                size: 32
                solid: true
                icon: "close"
                hint: ""
                onActivated: stage.view.close()
                HoverHandler { id: hoverClose }
            }
        }
    }

    // In the corner, under the picture: what it is.
    Rectangle {
        visible: stage.mini
        anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
        height: 52 + 14
        radius: 14
        z: -1
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line

        Column {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 14; rightMargin: 14; bottomMargin: 9 }
            spacing: 1
            Text {
                width: parent.width
                elide: Text.ElideRight
                text: stage.view.current ? stage.view.current.title : ""
                color: Theme.text
                font.pixelSize: 13
                font.weight: Font.DemiBold
            }
            Text {
                width: parent.width
                elide: Text.ElideRight
                text: stage.view.current ? stage.view.current.channel : ""
                color: Theme.textFaint
                font.pixelSize: 12
            }
        }
    }

    // A shadow under the card in the corner, so it lies over the page.
    Rectangle {
        visible: stage.mini
        anchors { fill: parent; margins: -1 }
        z: -2
        radius: 15
        color: "transparent"
        border.width: 1
        border.color: Qt.rgba(0, 0, 0, 0.5)
    }
}
