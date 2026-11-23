import QtQuick
import QtQuick.Window
import org.kinora.spike as Kinora

// Kinora's DJ: what plays (large, with its record), the controls, the queue.
// One column in a narrow window; the queue moves beside it in a wide one.
Window {
    id: root

    readonly property bool wide: width >= 1000
    readonly property real gutter: width < 720 ? 16 : 24
    readonly property bool seen: visible && visibility !== Window.Minimized
    // Music plays and someone can see it: the only time anything loops.
    readonly property bool live: dj.playing && seen && view === "player" && !decksView.covering

    // The link field was asked for while a session exists.
    property bool picking: false
    // The two decks and their waveforms, over the player.
    property bool decks: false
    readonly property string view: {
        if (!dj.connected)
            return "offline";
        if (dj.phase === "idle")
            return "start";
        if (dj.phase === "error")
            return picking ? "start" : "error";
        return dj.hasTrack ? "player" : "loading";
    }
    readonly property bool sheetOpen: picking && view === "player"
    readonly property bool typing: startView.typing || sheetStart.typing
    readonly property bool keys: view === "player" && !sheetOpen && !typing

    // How far the picture is from side A (0) to side B (1). It follows the
    // crossfade exactly; a cut is softened into a short fade.
    property real shown: dj.blend
    Behavior on shown {
        enabled: !dj.mixing
        NumberAnimation { duration: 450; easing.type: Easing.InOutSine }
    }
    readonly property color tone: Theme.tone(probeA.tone, probeB.tone, shown)
    property bool incomingIsB: false

    // Where things are.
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

    function pick() {
        if (view === "start") {
            startView.focusField();
        } else if (view === "player" || view === "error") {
            picking = true;
            (view === "player" ? sheetStart : startView).focusField();
        }
    }

    width: 1280
    height: 800
    minimumWidth: 400
    minimumHeight: 560
    visible: true
    color: Theme.bg
    title: dj.hasTrack ? dj.title + " · " + dj.artist + " – Kinora" : "Kinora DJ"

    Kinora.DjController {
        id: dj
        onMixingChanged: if (mixing) root.incomingIsB = blend < 0.5
    }

    ToneProbe { id: probeA; source: dj.coverA }
    ToneProbe { id: probeB; source: dj.coverB }

    Shortcut { sequence: "Space"; enabled: root.keys; onActivated: dj.togglePlay() }
    Shortcut { sequence: "N"; enabled: root.keys; onActivated: dj.next() }
    Shortcut { sequence: "P"; enabled: root.keys; onActivated: dj.previous() }
    Shortcut { sequence: "Right"; enabled: root.keys && !dj.mixing; onActivated: dj.seek(Math.min(dj.duration - 1, dj.position + 5)) }
    Shortcut { sequence: "Left"; enabled: root.keys && !dj.mixing; onActivated: dj.seek(Math.max(0, dj.position - 5)) }
    Shortcut { sequence: "Up"; enabled: root.keys; onActivated: dj.setVolume(Math.pow(Math.min(1, Math.cbrt(dj.master) + 0.05), 3)) }
    Shortcut { sequence: "Down"; enabled: root.keys; onActivated: dj.setVolume(Math.pow(Math.max(0, Math.cbrt(dj.master) - 0.05), 3)) }
    Shortcut { sequence: "/"; enabled: !root.typing; onActivated: root.pick() }
    Shortcut { sequence: "D"; enabled: root.keys; onActivated: root.decks = !root.decks }
    Shortcut {
        sequence: "Escape"
        enabled: root.picking || root.typing
        onActivated: {
            root.picking = false;
            root.contentItem.forceActiveFocus();
        }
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

        Behavior on strength { NumberAnimation { duration: 400 } }
    }

    // ------------------------------------------------------------ the player
    Item {
        id: player

        anchors.fill: parent
        opacity: root.view === "player" ? 1 : 0
        visible: opacity > 0
        enabled: root.view === "player" && !root.sheetOpen

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }

        Item {
            id: bar
            x: root.gutter
            y: root.barY
            width: root.stageWidth
            height: root.barHeight

            Row {
                anchors { left: parent.left; leftMargin: 4; verticalCenter: parent.verticalCenter }
                spacing: 9

                Rectangle { anchors.verticalCenter: parent.verticalCenter; width: 8; height: 8; radius: 4; color: Theme.accent }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "DJ ON"
                    color: Theme.accent
                    font.pixelSize: 11
                    font.weight: Font.Bold
                    font.letterSpacing: 1.4
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, bar.width - 230)
                    elide: Text.ElideRight
                    text: dj.mixing ? "Mixing into " + (root.incomingIsB ? dj.titleB : dj.titleA)
                                    : (dj.phase === "paused" ? "Paused" : dj.seedLabel)
                    color: Theme.textFaint
                    font.pixelSize: 13
                }
                Spinner { anchors.verticalCenter: parent.verticalCenter; size: 16; visible: dj.busy }
            }

            IconButton {
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                icon: "add"
                label: bar.width > 420 ? "New mix" : ""
                hint: "New mix"
                size: 36
                iconSize: 18
                onActivated: root.pick()
            }
        }

        Column {
            id: column
            x: root.gutter + Math.round((root.stageWidth - width) / 2)
            y: root.columnY
            width: Math.min(root.stageWidth, 760)
            spacing: root.wide ? 26 : 10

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
                onDecksRequested: root.decks = true
            }
        }

        QueuePanel {
            dj: dj
            framed: root.wide
            x: root.wide ? root.width - root.queueWidth - root.gutter : root.gutter
            y: root.wide ? root.gutter : column.y + column.height + 12
            width: root.wide ? root.queueWidth : root.stageWidth
            height: root.height - y - (root.wide ? root.gutter : 10)
        }
    }

    DecksView {
        id: decksView
        anchors.fill: parent
        dj: dj
        open: root.decks && root.view === "player"
        seen: root.seen
        onCloseRequested: root.decks = false
        Component.onCompleted: root.decks = dj.env("KQ_DECKS") !== ""
    }

    // ----------------------------------------------- start, loading, trouble
    StartView {
        id: startView
        anchors.fill: parent
        dj: dj
        opacity: root.view === "start" ? 1 : 0
        visible: opacity > 0
        enabled: root.view === "start"
        onStarted: root.picking = false
        onDismissed: root.picking = false

        Behavior on opacity { NumberAnimation { duration: Theme.slow } }
    }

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
            secondary: last === "error" ? "Start Something Else" : ""
            onPrimaryActivated: dj.retry()
            onSecondaryActivated: root.pick()
            Component.onCompleted: if (now !== "player" && now !== "start") last = now
        }
    }

    // --------------------------------------- the link field, over the music
    Item {
        id: sheet

        anchors.fill: parent
        opacity: root.sheetOpen ? 1 : 0
        visible: opacity > 0
        enabled: root.sheetOpen

        Behavior on opacity { NumberAnimation { duration: Theme.normal } }

        Rectangle {
            anchors.fill: parent
            color: Qt.rgba(0.02, 0.02, 0.03, 0.72)
            MouseArea { anchors.fill: parent; hoverEnabled: true; onClicked: root.picking = false; onWheel: wheel => wheel.accepted = true }
        }

        Shadow { anchors.fill: card; radius: card.radius; spread: 50; drop: 18; color: Qt.rgba(0, 0, 0, 0.6) }

        Rectangle {
            id: card
            anchors.centerIn: parent
            width: Math.min(580, parent.width - 32)
            height: sheetStart.implicitHeight + 64
            radius: 22
            color: Theme.surface1
            border.width: 1
            border.color: Theme.line
            scale: root.sheetOpen ? 1 : 0.97

            Behavior on scale { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

            MouseArea { anchors.fill: parent }

            StartView {
                id: sheetStart
                anchors { fill: parent; margins: 30; topMargin: 34 }
                dj: dj
                sheet: true
                onStarted: root.picking = false
                onDismissed: root.picking = false
            }

            IconButton {
                anchors { right: parent.right; top: parent.top; margins: 12 }
                icon: "close"
                hint: "Close"
                size: 34
                iconSize: 18
                quiet: true
                onActivated: root.picking = false
            }
        }
    }
}
