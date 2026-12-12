import QtQuick

// What plays, in one line at the bottom of the library: its cover, its name,
// the three buttons. A click anywhere else on it opens the player.
Item {
    id: bar

    required property var dj
    required property var connect
    signal opened()
    signal devicesRequested()
    // The track that is heard is one of the liked songs.
    property bool liked: false
    property bool canLike: false
    signal likeRequested()

    // Another device of the account has the music (Kinora Connect).
    readonly property bool remote: dj.remoteName.length > 0

    readonly property bool narrow: width < 560
    readonly property bool starting: !dj.hasTrack && dj.phase !== "error"
    readonly property bool failed: dj.phase === "error"

    implicitHeight: 72

    Rectangle {
        anchors.fill: parent
        color: Theme.alpha(Theme.surface1, 0.97)
    }
    Rectangle { width: parent.width; height: 1; color: Theme.line }

    // How far the track is, along the top edge.
    Rectangle {
        height: 2
        width: bar.dj.duration > 0 ? Math.round(parent.width * Math.max(0, Math.min(1, bar.dj.position / bar.dj.duration))) : 0
        color: Theme.accent
        visible: bar.dj.hasTrack && !bar.failed
    }

    MouseArea {
        id: whole
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: bar.opened()
    }

    Item {
        id: picture
        x: bar.narrow ? 12 : 20
        anchors.verticalCenter: parent.verticalCenter
        width: 48
        height: 48

        Art {
            anchors.fill: parent
            visible: bar.dj.hasTrack && !bar.failed
            radius: 8
            decode: 128
            sourceA: bar.dj.coverA
            sourceB: bar.dj.coverB
            blend: bar.dj.blend
        }
        Rectangle {
            anchors.fill: parent
            radius: 8
            color: Theme.surface3
            visible: bar.starting || bar.failed
            Spinner { anchors.centerIn: parent; size: 20; visible: bar.starting }
            LibraryIcon { anchors.centerIn: parent; name: "alert"; size: 22; color: Theme.danger; visible: bar.failed }
        }
        // It opens: said by an arrow on the cover while the pointer is here.
        Rectangle {
            anchors.fill: parent
            radius: 8
            color: Qt.rgba(0, 0, 0, 0.55)
            opacity: whole.containsMouse && bar.dj.hasTrack && !bar.failed ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            LibraryIcon { anchors.centerIn: parent; name: "up"; size: 26 }
        }
    }

    Column {
        anchors { left: picture.right; leftMargin: 14; right: controls.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
        spacing: 2

        Text {
            width: parent.width
            text: bar.failed ? "The music stopped" : (bar.starting ? "Getting the first song ready" : bar.dj.title)
            color: Theme.text
            elide: Text.ElideRight
            font.pixelSize: 15
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            text: bar.failed ? bar.dj.error
                : (bar.starting ? bar.dj.seedLabel
                : (bar.remote ? "Playing on " + bar.dj.remoteName + " · " + bar.dj.artist
                : (bar.dj.mixing ? "Mixing in the next one · " + bar.dj.artist : bar.dj.artist)))
            color: (bar.dj.mixing || bar.remote) && !bar.failed && !bar.starting ? Theme.accent : Theme.textDim
            elide: Text.ElideRight
            font.pixelSize: 13
        }
    }

    Row {
        id: controls
        anchors { right: parent.right; rightMargin: bar.narrow ? 10 : 20; verticalCenter: parent.verticalCenter }
        spacing: bar.narrow ? 4 : 8

        TextButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: bar.failed
            implicitHeight: 38
            label: "Try Again"
            onActivated: bar.dj.retry()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: bar.canLike && !bar.failed && bar.width >= 460
            icon: bar.liked ? "heart" : "heart-line"
            hint: bar.liked ? "Remove from Liked songs" : "Like"
            size: 38
            iconSize: 18
            quiet: true
            lit: bar.liked
            onActivated: bar.likeRequested()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: !bar.narrow && !bar.failed
            icon: "previous"
            hint: "Previous"
            size: 38
            quiet: true
            enabled: bar.dj.hasTrack && bar.dj.canGoBack
            onActivated: bar.dj.previous()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: !bar.failed
            icon: bar.dj.playing ? "pause" : "play"
            hint: bar.dj.playing ? "Pause" : "Play"
            size: 44
            iconSize: 24
            primary: true
            enabled: bar.dj.hasTrack
            onActivated: bar.dj.togglePlay()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: !bar.failed
            icon: "next"
            hint: "Next"
            size: 38
            quiet: true
            enabled: bar.dj.hasTrack
            onActivated: bar.dj.next()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: bar.connect.hasOthers
            icon: "devices"
            hint: bar.remote ? "Playing on " + bar.dj.remoteName : "Devices"
            size: 36
            iconSize: 19
            quiet: true
            lit: bar.remote
            onActivated: bar.devicesRequested()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: !bar.narrow
            icon: "up"
            label: "Open"
            size: 36
            iconSize: 20
            onActivated: bar.opened()
        }
    }
}
