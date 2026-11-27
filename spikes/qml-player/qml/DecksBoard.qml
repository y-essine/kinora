import QtQuick
import org.kinora.spike as Kinora

// The Decks view itself: deck A above, deck B below, and between them how
// the two meet. It exists only while the view is open.
Rectangle {
    id: board

    required property var dj
    // Shown, in a window that is seen: only then anything here runs.
    property bool active: false
    signal closed()

    readonly property bool compact: width < 900
    readonly property real pad: width < 720 ? 12 : 22
    readonly property color toneA: Theme.accent
    readonly property color toneB: "#5cccff"

    // The lanes: one scale of heard time for both, the playhead in the middle.
    property real zoom: 1
    readonly property real laneWidth: width - pad * 2
    readonly property real playhead: Math.round(laneWidth / 2)
    readonly property real perSecond: Math.max(48, Math.min(120, laneWidth / 11)) * zoom

    function parsed(text) {
        try {
            return JSON.parse(text);
        } catch (e) {
            return {};
        }
    }
    readonly property var infoA: parsed(decks.infoA)
    readonly property var infoB: parsed(decks.infoB)
    readonly property var status: parsed(decks.status)

    function refresh() {
        decks.frame(laneWidth, playhead, perSecond);
    }
    function share(gain) {
        return dj.master > 0.0001 ? Math.max(0, Math.min(1, gain / dj.master)) : 0;
    }

    // Marking by ear (bar 1, the first drop, the outro), at the playhead of
    // the deck that is heard; with Shift, of the one that is cued.
    readonly property int heardDeck: status.from === 1 ? 1 : 0
    readonly property int cuedDeck: status.into === 0 || status.into === 1 ? status.into : 1 - heardDeck
    function say(words) {
        if (words === "")
            return;
        notice.words = words;
        notice.shown = true;
        noticeOff.restart();
    }
    function mark(deck, what) {
        say(decks.mark(deck, what));
        refresh();
    }
    function unmark(deck) {
        say(decks.clearMarks(deck));
        refresh();
    }

    color: Theme.bg
    onActiveChanged: {
        decks.setActive(active);
        if (active)
            refresh();
    }
    onLaneWidthChanged: if (active) refresh()
    onPerSecondChanged: if (active) refresh()
    Component.onCompleted: {
        decks.setActive(active);
        if (active)
            refresh();
    }
    Component.onDestruction: decks.setActive(false)

    Kinora.DecksController { id: decks }

    // (The digits too: "1" for bar 1 is what a hand finds first.)
    Shortcut { sequences: ["B", "1"]; enabled: board.active; onActivated: board.mark(board.heardDeck, "bar1") }
    Shortcut { sequences: ["F", "2"]; enabled: board.active; onActivated: board.mark(board.heardDeck, "drop") }
    Shortcut { sequences: ["O", "3"]; enabled: board.active; onActivated: board.mark(board.heardDeck, "outro") }
    Shortcut { sequence: "Shift+B"; enabled: board.active; onActivated: board.mark(board.cuedDeck, "bar1") }
    Shortcut { sequence: "Shift+F"; enabled: board.active; onActivated: board.mark(board.cuedDeck, "drop") }
    Shortcut { sequence: "Shift+O"; enabled: board.active; onActivated: board.mark(board.cuedDeck, "outro") }

    // While music moves, every frame; otherwise a few times a second is plenty.
    FrameAnimation {
        running: board.active && board.dj.playing
        onTriggered: board.refresh()
    }
    Timer {
        interval: 125
        repeat: true
        running: board.active && !board.dj.playing
        onTriggered: board.refresh()
    }

    // ------------------------------------------------------------- the top
    Item {
        id: bar
        x: board.pad
        y: board.compact ? 6 : 12
        width: board.laneWidth
        height: 36

        Row {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 10

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "DECKS"
                color: Theme.accent
                font.pixelSize: 12
                font.weight: Font.Bold
                font.letterSpacing: 1.6
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: bar.width > 560
                text: !decks.available ? "Waiting for the decks"
                    : (decks.metered ? "Metered connection: waveforms are not downloaded"
                                     : "Kick, body and air by colour · scroll to zoom · B, F, O mark bar 1, drop, outro")
                color: decks.metered ? Theme.accent : Theme.textFaint
                font.pixelSize: 12
            }
            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: 5
                visible: bar.width > 760 && !decks.metered

                Repeater {
                    model: [{ name: "kick", tone: "#ff5a36" }, { name: "body", tone: "#ffb454" }, { name: "air", tone: "#eef5ff" }]
                    Rectangle {
                        required property var modelData
                        anchors.verticalCenter: parent.verticalCenter
                        width: 8
                        height: 8
                        radius: 2
                        color: modelData.tone
                    }
                }
            }
        }

        IconButton {
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            icon: "close"
            label: bar.width > 420 ? "Close" : ""
            hint: "Close the decks (D)"
            size: 34
            iconSize: 17
            onActivated: board.closed()
        }
    }

    // What a mark just did, for a moment.
    Rectangle {
        id: notice

        property string words
        property bool shown: false

        anchors.horizontalCenter: parent.horizontalCenter
        y: bar.y + Math.round((bar.height - height) / 2)
        z: 2
        width: Math.min(noticeText.implicitWidth + 26, board.laneWidth)
        height: 28
        radius: 14
        color: Theme.surface3
        border.width: 1
        border.color: Theme.alpha(Theme.accent, 0.45)
        opacity: shown ? 1 : 0
        visible: opacity > 0

        Accessible.role: Accessible.AlertMessage
        Accessible.name: words

        Behavior on opacity { NumberAnimation { duration: Theme.normal } }

        Text {
            id: noticeText
            anchors { left: parent.left; right: parent.right; margins: 13; verticalCenter: parent.verticalCenter }
            horizontalAlignment: Text.AlignHCenter
            elide: Text.ElideRight
            text: notice.words
            color: Theme.text
            font.pixelSize: 12
            font.weight: Font.DemiBold
            font.features: { "tnum": 1 }
        }
        Timer {
            id: noticeOff
            interval: 2600
            onTriggered: notice.shown = false
        }
    }

    // ------------------------------------------------------------ the decks
    Item {
        id: stage

        readonly property real headerHeight: board.compact ? 50 : 60
        readonly property real mixHeight: board.compact ? 26 + 8 + 50 + 6 + 92 : 26 + 8 + 98
        readonly property real gap: board.compact ? 8 : 12
        readonly property real laneHeight: Math.max(64, Math.floor((height - headerHeight * 2 - mixHeight - gap * 6) / 2))

        x: board.pad
        y: bar.y + bar.height + (board.compact ? 4 : 10)
        width: board.laneWidth
        height: controls.y - y - (board.compact ? 8 : 14)

        DecksHeader {
            id: headerA
            y: 0
            width: parent.width
            height: stage.headerHeight
            decks: decks
            dj: board.dj
            info: board.infoA
            tint: board.toneA
            compact: board.compact
        }
        DecksLane {
            id: laneA
            perSecond: board.perSecond
            y: headerA.y + headerA.height + stage.gap
            width: parent.width
            height: stage.laneHeight
            decks: decks
            dj: board.dj
            info: board.infoA
            tint: board.toneA
            playhead: board.playhead
            level: board.share(decks.gainA)
            onZoomed: by => board.zoom = Math.max(0.5, Math.min(4, board.zoom * by))
            onMarked: what => board.mark(0, what)
            onUnmarked: board.unmark(0)
        }
        DecksMix {
            id: between
            y: laneA.y + laneA.height + stage.gap
            width: parent.width
            height: stage.mixHeight
            decks: decks
            dj: board.dj
            status: board.status
            toneA: board.toneA
            toneB: board.toneB
            playhead: board.playhead
            compact: board.compact
        }
        DecksLane {
            id: laneB
            perSecond: board.perSecond
            y: between.y + between.height + stage.gap
            width: parent.width
            height: stage.laneHeight
            decks: decks
            dj: board.dj
            second: true
            info: board.infoB
            tint: board.toneB
            playhead: board.playhead
            level: board.share(decks.gainB)
            onZoomed: by => board.zoom = Math.max(0.5, Math.min(4, board.zoom * by))
            onMarked: what => board.mark(1, what)
            onUnmarked: board.unmark(1)
        }
        DecksHeader {
            id: headerB
            y: laneB.y + laneB.height + stage.gap
            width: parent.width
            height: stage.headerHeight
            decks: decks
            dj: board.dj
            second: true
            info: board.infoB
            tint: board.toneB
            compact: board.compact
        }

        // Now: one line through both lanes and the beats between them.
        Rectangle {
            x: board.playhead - 2
            y: laneA.y + laneA.stripHeight + 3
            width: 4
            height: laneB.y + laneB.height - laneB.stripHeight - 3 - y
            radius: 2
            color: Qt.rgba(0, 0, 0, 0.45)
        }
        Rectangle {
            x: board.playhead - 1
            y: laneA.y + laneA.stripHeight + 3
            width: 2
            height: between.y + 26 - y
            color: Theme.text
        }
        Rectangle {
            x: board.playhead - 1
            y: laneB.y
            width: 2
            height: laneB.height - laneB.stripHeight - 3
            color: Theme.text
        }
    }

    // --------------------------------------------------------- the controls
    Flow {
        id: controls

        readonly property bool oneLine: transport.width + fade.width + ways.width + spacing * 2 <= board.laneWidth

        x: board.pad + Math.round((board.laneWidth - width) / 2)
        y: board.height - height - (board.compact ? 8 : 16)
        width: oneLine ? transport.width + fade.width + ways.width + spacing * 2 : Math.max(transport.width, fade.width + ways.width + spacing)
        spacing: board.compact ? 12 : 26

        Item {
            id: transport
            // Alone on its line when the rest does not fit beside it.
            width: controls.oneLine ? row.width : controls.width
            height: 46

            Row {
                id: row
                anchors.horizontalCenter: parent.horizontalCenter
                spacing: 14

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    icon: "previous"
                    hint: "Previous"
                    size: 40
                    iconSize: 22
                    enabled: board.dj.canGoBack
                    onActivated: board.dj.previous()
                }
                PlayButton {
                    anchors.verticalCenter: parent.verticalCenter
                    size: 46
                    playing: board.dj.playing
                    tone: Theme.accent
                    onActivated: board.dj.togglePlay()
                }
                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    icon: "next"
                    hint: "Next: mix into the next track now"
                    size: 40
                    iconSize: 22
                    enabled: board.dj.queueCount > 0
                    onActivated: board.dj.next()
                }
            }
        }

        Row {
            id: fade
            height: 46
            spacing: 8

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "Mix"
                color: Theme.textDim
                font.pixelSize: 13
            }
            TinySlider {
                anchors.verticalCenter: parent.verticalCenter
                width: board.compact ? 84 : 110
                // Cut, 4, 8 or 16 bars.
                steps: 3
                value: [0, 4, 8, 16].indexOf(board.dj.fadeBars) / 3
                Accessible.name: "Mix length in bars"
                onMoved: value => board.dj.setFadeBarsTo([0, 4, 8, 16][Math.round(value * 3)])
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: 52
                text: board.dj.fadeBars === 0 ? "Cut" : board.dj.fadeBars + " bars"
                color: Theme.text
                font.pixelSize: 13
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
            }
        }

        Row {
            id: ways
            height: 46
            spacing: 8

            ToggleChip {
                anchors.verticalCenter: parent.verticalCenter
                label: "Match Beats"
                compact: board.compact
                checked: board.dj.matchBeats
                onToggled: on => board.dj.setMatch(on)
            }
            ToggleChip {
                anchors.verticalCenter: parent.verticalCenter
                label: "Start on the Beat"
                compact: board.compact
                checked: board.dj.startOnBeat
                onToggled: on => board.dj.setOnBeat(on)
            }
        }
    }

    // Nothing behind the view takes a click or a scroll meant for it.
    MouseArea {
        anchors.fill: parent
        z: -1
        hoverEnabled: true
        onWheel: wheel => wheel.accepted = true
    }
}
