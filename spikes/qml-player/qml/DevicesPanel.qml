import QtQuick

// Kinora Connect: the account's devices, this computer first, each with what
// it plays. A click moves the music there ("Play here" on this one); the
// device that has the music gets its volume. Opened from the devices button
// of the player and of the bar under the library; a click outside closes it.
Item {
    id: panel

    required property var connect
    required property var dj
    property bool open: false
    // How far its bottom edge is from the window's (the bar under the library).
    property real lift: 16

    function icon(kind) {
        return kind === "phone" ? "phone" : (kind === "tablet" ? "tablet" : "laptop");
    }

    // The rows are kept (a row that stays is never rebuilt), so a volume
    // slider in the hand is not taken away by the next report.
    function sync() {
        let wanted = [];
        try {
            wanted = JSON.parse(connect.devicesJson);
        } catch (e) {
            wanted = [];
        }
        let same = rows.count === wanted.length;
        for (let i = 0; same && i < wanted.length; ++i)
            same = rows.get(i).did === wanted[i].id;
        const row = d => ({ did: d.id, name: d.name, kind: d.kind, me: d.me, online: d.online, play: d.play, playing: d.playing,
                            title: d.title, artist: d.artist, volume: d.volume, source: d.source });
        if (!same) {
            rows.clear();
            for (const d of wanted)
                rows.append(row(d));
            return;
        }
        for (let i = 0; i < wanted.length; ++i) {
            const next = row(wanted[i]), now = rows.get(i);
            for (const key in next) {
                if (now[key] !== next[key])
                    rows.setProperty(i, key, next[key]);
            }
        }
    }

    visible: card.opacity > 0
    enabled: open
    onOpenChanged: if (open) sync()
    Component.onCompleted: sync()

    ListModel { id: rows }
    Connections {
        target: panel.connect
        function onDevicesJsonChanged() { panel.sync(); }
    }

    MouseArea { anchors.fill: parent; onClicked: panel.open = false }

    Rectangle {
        id: card
        anchors { right: parent.right; rightMargin: 16; bottom: parent.bottom; bottomMargin: panel.lift + (panel.open ? 0 : -8) }
        width: Math.min(360, parent.width - 32)
        height: list.height + 20
        radius: 18
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line
        opacity: panel.open ? 1 : 0

        Behavior on opacity { NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }
        Behavior on anchors.bottomMargin { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

        // Clicks on the card stay on it.
        MouseArea { anchors.fill: parent }

        Column {
            id: list
            x: 10
            y: 10
            width: parent.width - 20
            spacing: 2

            Item {
                width: parent.width
                height: 34
                Text {
                    x: 8
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Devices"
                    color: Theme.text
                    font.pixelSize: 15
                    font.weight: Font.Bold
                }
                Text {
                    anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
                    text: panel.connect.live ? "Kinora Connect" : "Connecting…"
                    color: Theme.textFaint
                    font.pixelSize: 12
                }
            }

            Repeater {
                model: rows
                delegate: Rectangle {
                    id: row

                    required property string did
                    required property string name
                    required property string kind
                    required property bool me
                    required property bool online
                    required property bool play
                    required property bool playing
                    required property string title
                    required property string artist
                    required property real volume
                    required property bool source

                    readonly property bool moving: panel.connect.moving === did
                    // What a click does: nothing where the music already is and plays.
                    readonly property string action: !online ? (title.length > 0 ? "Continue here" : "")
                        : (source ? (playing ? "" : (me ? "" : "Play")) : (me ? "Play here" : (play ? "Play there" : "")))
                    readonly property bool leveled: source && online && (me || volume >= 0)

                    width: list.width
                    height: leveled ? 92 : 58
                    radius: 12
                    color: source ? Theme.alpha(Theme.accent, area.containsMouse && action.length > 0 ? 0.16 : 0.1)
                         : (area.containsMouse && action.length > 0 ? Theme.glassHover : "transparent")
                    opacity: online ? 1 : 0.62

                    Behavior on color { ColorAnimation { duration: Theme.fast } }
                    Behavior on height { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

                    MouseArea {
                        id: area
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: row.action.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: {
                            if (row.action.length === 0 || row.moving)
                                return;
                            if (row.online)
                                panel.connect.playOn(row.did);
                            else
                                panel.connect.resumeFrom(row.did);
                            if (row.me || !row.online)
                                panel.open = false;
                        }
                    }

                    LibraryIcon {
                        id: glyph
                        x: 12
                        y: 17
                        name: panel.icon(row.kind)
                        size: 24
                        color: row.source ? Theme.accent : Theme.textDim
                    }

                    Column {
                        anchors { left: glyph.right; leftMargin: 12; right: tail.left; rightMargin: 8 }
                        y: 10
                        spacing: 2
                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            text: row.me ? "This computer" : row.name
                            color: row.source ? Theme.accent : Theme.text
                            font.pixelSize: 14
                            font.weight: Font.DemiBold
                        }
                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            text: !row.online ? (row.title.length > 0 ? "Off · was playing " + row.title : "Off")
                                : (row.title.length > 0 ? (row.playing ? "" : "Paused · ") + row.title + (row.artist.length > 0 ? " · " + row.artist : "")
                                : (row.me ? row.name : (row.play ? "Ready" : "Remote only")))
                            color: row.source && row.playing ? Theme.alpha(Theme.accent, 0.85) : Theme.textFaint
                            font.pixelSize: 12
                        }
                    }

                    Item {
                        id: tail
                        anchors { right: parent.right; rightMargin: 10 }
                        y: 0
                        height: 58
                        width: Math.max(hint.visible ? hint.implicitWidth : 0, busy.visible ? 18 : 0)

                        Spinner { id: busy; anchors.centerIn: parent; size: 18; visible: row.moving }
                        Text {
                            id: hint
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !row.moving && row.action.length > 0 && (area.containsMouse || !row.online)
                            text: row.action
                            color: Theme.accent
                            font.pixelSize: 12
                            font.weight: Font.DemiBold
                        }
                    }

                    // The volume of the device that has the music.
                    Row {
                        x: 12
                        y: 56
                        visible: row.leveled
                        spacing: 10
                        LibraryIcon { anchors.verticalCenter: parent.verticalCenter; name: "volume"; size: 18; color: Theme.textDim }
                        TinySlider {
                            anchors.verticalCenter: parent.verticalCenter
                            width: row.width - 24 - 28
                            tone: Theme.accent
                            value: row.me ? Math.cbrt(panel.dj.master) : Math.max(0, row.volume)
                            Accessible.name: "Volume of " + row.name
                            onMoved: value => panel.connect.setVolume(row.did, value)
                        }
                    }
                }
            }
        }
    }
}
