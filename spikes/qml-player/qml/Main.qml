import QtQuick
import QtQuick.Window
import org.kinora.spike

Window {
    id: root

    property real mix: 0
    property real master: 40
    property string statusA: ""
    property string statusB: ""
    readonly property var testIds: core.env("KQ_TEST").split(",").filter(id => id.length > 0)
    readonly property bool testing: testIds.length === 2
    readonly property bool audioMode: core.env("KQ_AUDIO_MODE").length > 0
    readonly property int fadeMs: testing ? 3000 : 6000
    readonly property var activeDeck: mix < 0.5 ? deckA : deckB
    property string titleA: ""
    property string titleB: ""
    property string coverA: ""
    property string coverB: ""

    width: 1280
    height: 720
    visible: true
    color: "#0b0b0f"
    title: "Kinora QML spike"

    function clock(seconds) {
        const s = Math.max(0, Math.floor(seconds));
        return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
    }

    function setStatus(deck, text) {
        console.info("KQ_STATUS " + (deck === 0 ? "A " : "B ") + text);
        if (deck === 0)
            statusA = text;
        else
            statusB = text;
    }

    // A YouTube ID from a link or a bare ID; local absolute paths pass through.
    function videoId(text) {
        const value = text.trim();
        if (value.startsWith("/"))
            return value;
        const link = value.match(/(?:v=|youtu\.be\/|shorts\/|embed\/|live\/)([\w-]{11})/);
        const id = link ? link[1] : value;
        return /^[\w-]{11}$/.test(id) ? id : "";
    }

    function load(deck, text) {
        const id = videoId(text);
        if (id.length === 0) {
            setStatus(deck, "Not a YouTube link");
            return;
        }
        setStatus(deck, "Preparing…");
        fetchInfo(deck, id);
        core.prepare(deck, id);
    }

    // The song's title and cover, for the audio view.
    function fetchInfo(deck, id) {
        if (id.startsWith("/"))
            return;
        const cover = "https://i.ytimg.com/vi/" + id + "/hqdefault.jpg";
        if (deck === 0) {
            coverA = cover;
            titleA = "";
        } else {
            coverB = cover;
            titleB = "";
        }
        const request = new XMLHttpRequest();
        request.onreadystatechange = () => {
            if (request.readyState !== XMLHttpRequest.DONE || request.status !== 200)
                return;
            const title = JSON.parse(request.responseText).title || "";
            if (deck === 0)
                titleA = title;
            else
                titleB = title;
        };
        request.open("GET", "https://www.youtube.com/oembed?format=json&url="
                     + encodeURIComponent("https://www.youtube.com/watch?v=" + id));
        request.send();
    }

    function crossfade() {
        if (fade.running)
            return;
        const toB = mix < 0.5;
        const target = toB ? deckB : deckA;
        if (target.source.length === 0)
            return;
        target.paused = false;
        fade.to = toB ? 1 : 0;
        fade.restart();
    }

    Component.onCompleted: {
        if (!testing) {
            if (fieldA.text.length > 0)
                load(0, fieldA.text);
            if (fieldB.text.length > 0)
                load(1, fieldB.text);
        }
    }

    Shortcut { sequence: "Space"; onActivated: root.activeDeck.paused = !root.activeDeck.paused }
    Shortcut { sequence: "X"; onActivated: root.crossfade() }

    KCore {
        id: core
        onPrepared: (deck, uri, error) => {
            if (error.length > 0) {
                root.setStatus(deck, "Failed");
                test.fail("deck " + deck + " prepare: " + error);
                return;
            }
            test.preparedAt[deck] = test.now();
            root.setStatus(deck, "Loading…");
            (deck === 0 ? deckA : deckB).source = uri;
        }
    }

    NumberAnimation {
        id: fade
        target: root
        property: "mix"
        duration: root.fadeMs
        easing.type: Easing.InOutSine
        onFinished: (root.mix > 0.5 ? deckA : deckB).paused = true
    }

    MpvItem {
        id: deckA
        anchors.fill: parent
        paused: !root.testing
        volume: root.master * Math.cos(root.mix * Math.PI / 2)
        onLoaded: { test.loadedAt[0] = test.now(); root.setStatus(0, "Ready"); }
        onPlaybackRestarted: test.restarted(0)
        onFailed: message => { root.setStatus(0, "Failed"); test.fail("deck A: " + message); }
    }

    MpvItem {
        id: deckB
        anchors.fill: parent
        paused: true
        opacity: root.mix
        volume: root.master * Math.sin(root.mix * Math.PI / 2)
        onLoaded: { test.loadedAt[1] = test.now(); root.setStatus(1, "Ready"); }
        onPlaybackRestarted: test.restarted(1)
        onFailed: message => { root.setStatus(1, "Failed"); test.fail("deck B: " + message); }
    }

    component SongCard: Item {
        id: card

        property string cover
        property string title
        readonly property real side: Math.min(parent.width * 0.6, parent.height - 300)

        anchors.fill: parent

        Image {
            id: art
            anchors { horizontalCenter: parent.horizontalCenter; verticalCenter: parent.verticalCenter; verticalCenterOffset: -24 }
            width: card.side
            height: card.side
            source: card.cover
            sourceSize: Qt.size(480, 360)
            fillMode: Image.PreserveAspectCrop
            asynchronous: true
            smooth: true
        }

        Text {
            anchors { top: art.bottom; topMargin: 18; horizontalCenter: parent.horizontalCenter }
            width: Math.min(parent.width - 60, 720)
            horizontalAlignment: Text.AlignHCenter
            text: card.title
            color: "white"
            font.pixelSize: 20
            font.weight: Font.DemiBold
            elide: Text.ElideRight
            maximumLineCount: 2
            wrapMode: Text.WordWrap
        }
    }

    Item {
        anchors.fill: parent
        visible: root.audioMode

        Rectangle { anchors.fill: parent; color: root.color }
        SongCard { cover: root.coverA; title: root.titleA; opacity: 1 - root.mix }
        SongCard { cover: root.coverB; title: root.titleB; opacity: root.mix }
    }

    component DeckField: Rectangle {
        id: field

        property string label
        property string status
        property alias text: input.text
        signal submitted(string value)

        height: 44
        radius: 12
        color: "#c7101014"
        border.color: input.activeFocus ? "#f5a623" : "#33ffffff"

        Text {
            id: tag
            anchors { left: parent.left; leftMargin: 14; verticalCenter: parent.verticalCenter }
            text: field.label
            color: "#f5a623"
            font.bold: true
        }

        Text {
            id: note
            anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
            text: field.status
            color: field.status === "Failed" || field.status.startsWith("Not") ? "#ff7b72" : "#b8b8c0"
            font.pixelSize: 13
        }

        TextInput {
            id: input
            anchors { left: tag.right; right: note.left; leftMargin: 12; rightMargin: 12; verticalCenter: parent.verticalCenter }
            color: "white"
            clip: true
            selectByMouse: true
            font.pixelSize: 14
            onAccepted: {
                field.submitted(text);
                focus = false;
            }
        }
    }

    component PillButton: Rectangle {
        id: button

        property alias label: caption.text
        signal activated()

        width: caption.implicitWidth + 32
        height: 40
        radius: 12
        color: area.containsMouse ? "#f7b84b" : "#f5a623"

        Text { id: caption; anchors.centerIn: parent; color: "#17120a"; font.bold: true }
        MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; onClicked: button.activated() }
    }

    Row {
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 20 }
        spacing: 12

        DeckField {
            id: fieldA
            width: (parent.width - parent.spacing) / 2
            label: "A"
            status: root.statusA
            text: core.env("KQ_A")
            onSubmitted: value => root.load(0, value)
        }

        DeckField {
            id: fieldB
            width: (parent.width - parent.spacing) / 2
            label: "B"
            status: root.statusB
            text: core.env("KQ_B")
            onSubmitted: value => root.load(1, value)
        }
    }

    Rectangle {
        id: bar
        readonly property var deck: root.activeDeck

        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: 20 }
        height: 64
        radius: 16
        color: "#c7101014"

        PillButton {
            id: playButton
            anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
            width: 84
            label: bar.deck.paused ? "Play" : "Pause"
            onActivated: bar.deck.paused = !bar.deck.paused
        }

        Text {
            id: time
            anchors { left: playButton.right; leftMargin: 16; verticalCenter: parent.verticalCenter }
            color: "white"
            font.pixelSize: 15
            text: root.clock(bar.deck.position) + " / " + root.clock(bar.deck.duration)
        }

        Rectangle {
            id: track
            anchors { left: time.right; right: volumeTrack.left; leftMargin: 18; rightMargin: 18; verticalCenter: parent.verticalCenter }
            height: 6
            radius: 3
            color: "#33ffffff"

            Rectangle {
                height: parent.height
                radius: 3
                color: "#f5a623"
                width: bar.deck.duration > 0 ? parent.width * bar.deck.position / bar.deck.duration : 0
            }

            MouseArea {
                anchors { fill: parent; topMargin: -14; bottomMargin: -14 }
                onClicked: mouse => {
                    if (bar.deck.duration > 0)
                        bar.deck.seek(bar.deck.duration * mouse.x / track.width);
                }
            }
        }

        Rectangle {
            id: volumeTrack
            anchors { right: fadeButton.left; rightMargin: 18; verticalCenter: parent.verticalCenter }
            width: 110
            height: 6
            radius: 3
            color: "#33ffffff"

            Rectangle {
                height: parent.height
                radius: 3
                color: "white"
                width: parent.width * root.master / 100
            }

            MouseArea {
                function apply(x) { root.master = Math.round(Math.max(0, Math.min(1, x / volumeTrack.width)) * 100); }
                anchors { fill: parent; topMargin: -14; bottomMargin: -14 }
                onPressed: mouse => apply(mouse.x)
                onPositionChanged: mouse => apply(mouse.x)
            }
        }

        PillButton {
            id: fadeButton
            anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
            label: root.mix < 0.5 ? "Crossfade to B" : "Crossfade to A"
            onActivated: root.crossfade()
        }
    }

    // Scripted run: KQ_TEST=A,B prepares both, plays A, seeks, crossfades to B, prints one JSON line.
    QtObject {
        id: test

        property double started: Date.now()
        property var preparedAt: ({})
        property var loadedAt: ({})
        property var firstFrameAt: ({})
        property double seekAt: 0
        property double seekMs: -1
        property double fadeAt: 0
        property int step: 0
        property int tick: 0
        property bool afterFade: false
        property var errors: []

        function now() { return Date.now() - started; }

        function restarted(deck) {
            if (firstFrameAt[deck] === undefined)
                firstFrameAt[deck] = now();
            if (deck === 0 && seekAt > 0 && seekMs < 0)
                seekMs = Date.now() - seekAt;
        }

        function fail(message) {
            errors.push(message);
            console.warn("KQ_ERROR " + message);
        }

        function finish() {
            const deckInfo = deck => ({
                position: deck.position, duration: deck.duration, height: deck.videoHeight,
                hwdec: deck.hwdec, dropped: deck.droppedFrames, volume: deck.volume, paused: deck.paused,
            });
            console.info("KQ_RESULT " + JSON.stringify({
                preparedMs: preparedAt, loadedMs: loadedAt, firstFrameMs: firstFrameAt, seekMs: seekMs,
                mix: root.mix, a: deckInfo(deckA), b: deckInfo(deckB), errors: errors,
            }));
            Qt.quit();
        }
    }

    Timer {
        running: root.testing
        interval: 100
        repeat: true
        onTriggered: {
            const t = test.now();
            if (test.tick++ % 10 === 0)
                console.info("KQ_DROPS " + (t / 1000).toFixed(0) + " " + deckA.droppedFrames + " " + deckB.droppedFrames);
            if (test.step === 0) {
                core.prepare(0, root.testIds[0]);
                core.prepare(1, root.testIds[1]);
                test.step = 1;
            } else if (test.step === 1 && test.firstFrameAt[0] !== undefined && test.loadedAt[1] !== undefined) {
                console.info("KQ_PHASE play");
                test.step = 2;
            } else if (test.step === 2 && t - test.firstFrameAt[0] > 6000) {
                console.info("KQ_PHASE seek");
                test.seekAt = Date.now();
                deckA.seek(Math.min(30, deckA.duration / 2));
                test.step = 3;
            } else if (test.step === 3 && test.seekMs >= 0 && Date.now() - test.seekAt > 5000) {
                console.info("KQ_PHASE fade");
                test.fadeAt = t;
                root.crossfade();
                test.step = 4;
            } else if (test.step === 4 && t - test.fadeAt > root.fadeMs && !test.afterFade) {
                console.info("KQ_PHASE after");
                test.afterFade = true;
            } else if (test.step === 4 && t - test.fadeAt > root.fadeMs + 5000) {
                test.finish();
            } else if (t > 120000 || test.errors.length > 0) {
                test.fail("stopped at step " + test.step);
                test.finish();
            }
        }
    }
}
