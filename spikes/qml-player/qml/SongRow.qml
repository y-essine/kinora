import QtQuick

// A song of the listener's own lists (liked songs, a playlist, a friend's
// playlist): its cover, its name, a heart, and a menu for the rest. A click
// plays from here.
Item {
    id: row

    // { id, title, artist, cover, duration }
    required property var song
    required property var mine
    // The id of the track that is heard, to mark it.
    property string playingId
    // It is on this computer, to play without a connection.
    property bool kept: false
    // A second line of its own (who sent it, when it was played).
    property string note
    readonly property bool hot: hover.hovered
    readonly property bool current: song.id.length > 0 && playingId === song.id
    readonly property bool isLiked: mine.liked[song.id] === true
    signal played()
    signal menuRequested(Item anchor)

    height: 58

    Accessible.role: Accessible.ListItem
    Accessible.name: song.title + ", " + song.artist

    HoverHandler { id: hover }

    Rectangle {
        anchors { fill: parent; topMargin: 1; bottomMargin: 1 }
        radius: 12
        color: row.hot ? Theme.glass : "transparent"
        Behavior on color { ColorAnimation { duration: 120 } }
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.RightButton)
                row.menuRequested(more);
            else
                row.played();
        }
    }

    Art {
        id: picture
        x: 8
        anchors.verticalCenter: parent.verticalCenter
        width: 42
        height: 42
        radius: 7
        decode: 128
        sourceA: row.song.cover || ""
        empty: Theme.surface2
    }
    LibraryIcon { anchors.centerIn: picture; visible: (row.song.cover || "").length === 0 && !row.hot; name: "note"; size: 18; color: Theme.textFaint }

    Loader {
        anchors.centerIn: picture
        active: row.hot
        sourceComponent: Rectangle {
            width: 42
            height: 42
            radius: 7
            color: Qt.rgba(0, 0, 0, 0.5)
            LibraryIcon { anchors.centerIn: parent; name: "play"; size: 20; color: Theme.text }
        }
    }

    Column {
        anchors { left: picture.right; leftMargin: 14; right: tail.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
        spacing: 2

        Text {
            width: parent.width
            text: row.song.title
            color: row.current ? Theme.accent : Theme.text
            elide: Text.ElideRight
            font.pixelSize: 15
            font.weight: Font.DemiBold
        }
        Row {
            width: parent.width
            spacing: 6
            LibraryIcon {
                id: keptMark
                anchors.verticalCenter: parent.verticalCenter
                visible: row.kept
                name: "download"
                size: 13
                color: Theme.accent
            }
            Text {
                width: parent.width - (keptMark.visible ? keptMark.width + 6 : 0)
                text: (row.current ? "Playing now · " : "") + (row.note.length > 0 ? row.note : row.song.artist)
                color: row.current ? Theme.accent : Theme.textDim
                elide: Text.ElideRight
                font.pixelSize: 13
            }
        }
    }

    Row {
        id: tail
        anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
        spacing: 2

        Text {
            anchors.verticalCenter: parent.verticalCenter
            rightPadding: 8
            text: row.song.duration > 0 ? Theme.clock(row.song.duration) : ""
            color: Theme.textFaint
            font.pixelSize: 13
            font.features: { "tnum": 1 }
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            // A liked song keeps its heart; the others show one under the pointer.
            opacity: row.isLiked || row.hot ? 1 : 0
            icon: row.isLiked ? "heart" : "heart-line"
            hint: row.isLiked ? "Remove from Liked songs" : "Like"
            size: 34
            iconSize: 17
            quiet: true
            lit: row.isLiked
            onActivated: row.mine.toggle(row.song)
        }
        LibraryButton {
            id: more
            anchors.verticalCenter: parent.verticalCenter
            opacity: row.hot ? 1 : 0
            icon: "more"
            hint: "More"
            size: 34
            iconSize: 18
            quiet: true
            onActivated: row.menuRequested(more)
        }
    }
}
