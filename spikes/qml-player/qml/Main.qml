import QtQuick
import QtQuick.Window
import org.kinora.spike

Window {
    id: root

    property real mix: 0
    readonly property var testIds: core.env("KQ_TEST").split(",").filter(id => id.length > 0)
    readonly property int fadeMs: 3000

    width: 1280
    height: 720
    visible: true
    color: "#0b0b0f"
    title: "Kinora QML spike"

    function clock(seconds) {
        const s = Math.max(0, Math.floor(seconds));
        return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
    }

    function crossfade() {
        const toB = mix < 0.5;
        (toB ? deckB : deckA).paused = false;
        fade.to = toB ? 1 : 0;
        fade.restart();
    }

    KCore {
        id: core
        onPrepared: (deck, uri, error) => {
            if (error.length > 0) {
                test.fail("deck " + deck + " prepare: " + error);
                return;
            }
            test.preparedAt[deck] = test.now();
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
        volume: 100 * Math.cos(root.mix * Math.PI / 2)
        onLoaded: test.loadedAt[0] = test.now()
        onPlaybackRestarted: test.restarted(0)
        onFailed: message => test.fail("deck A: " + message)
    }

    MpvItem {
        id: deckB
        anchors.fill: parent
        paused: true
        opacity: root.mix
        volume: 100 * Math.sin(root.mix * Math.PI / 2)
        onLoaded: test.loadedAt[1] = test.now()
        onPlaybackRestarted: test.restarted(1)
        onFailed: message => test.fail("deck B: " + message)
    }

    Rectangle {
        id: bar
        readonly property var deck: root.mix < 0.5 ? deckA : deckB

        anchors { left: parent.left; right: parent.right; bottom: parent.bottom; margins: 20 }
        height: 64
        radius: 16
        color: "#b3101014"

        Text {
            id: time
            anchors { left: parent.left; leftMargin: 18; verticalCenter: parent.verticalCenter }
            color: "white"
            font.pixelSize: 15
            text: root.clock(bar.deck.position) + " / " + root.clock(bar.deck.duration)
        }

        Rectangle {
            id: track
            anchors { left: time.right; right: fadeButton.left; margins: 18; verticalCenter: parent.verticalCenter }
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
                anchors { fill: parent; margins: -12 }
                onClicked: mouse => bar.deck.seek(bar.deck.duration * (mouse.x - 12) / track.width)
            }
        }

        Rectangle {
            id: fadeButton
            anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
            width: 112
            height: 40
            radius: 12
            color: fadeArea.containsMouse ? "#f7b84b" : "#f5a623"

            Text { anchors.centerIn: parent; text: "Crossfade"; color: "#17120a"; font.bold: true }
            MouseArea { id: fadeArea; anchors.fill: parent; hoverEnabled: true; onClicked: root.crossfade() }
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
        running: root.testIds.length === 2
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
