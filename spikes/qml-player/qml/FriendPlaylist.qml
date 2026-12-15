import QtQuick

// One of a friend's playlists: its songs, to play, and to keep as a
// playlist of the listener's own.
Item {
    id: pane

    required property var social
    required property var mine
    required property var view
    property string owner
    property string playlistId
    property string title
    property var tracks: []
    // "loading", "ready", "gone"
    property string phase: "loading"
    property int asked: 0

    function load() {
        const ticket = ++asked;
        if (playlistId.length === 0)
            return;
        phase = "loading";
        social.get(social.user(owner) + "/playlists/" + encodeURIComponent(playlistId), (ok, data) => {
            if (ticket !== asked)
                return;
            tracks = ok ? data.tracks : [];
            if (ok && data.name)
                title = data.name;
            phase = ok ? "ready" : "gone";
        });
    }

    onPlaylistIdChanged: load()
    Component.onCompleted: load()

    Item {
        id: head
        x: pane.view.gutter + 44
        y: 6
        width: parent.width - x - pane.view.gutter
        height: 84

        Rectangle {
            id: badge
            y: 4
            width: 72
            height: 72
            radius: 14
            color: Theme.surface2
            readonly property string cover: {
                for (const track of pane.tracks)
                    if (track.cover)
                        return track.cover;
                return "";
            }
            Art { anchors.fill: parent; visible: badge.cover.length > 0; radius: 14; decode: 160; sourceA: badge.cover }
            LibraryIcon { anchors.centerIn: parent; visible: badge.cover.length === 0; name: "list"; size: 28; color: Theme.textFaint }
        }
        Column {
            anchors { left: badge.right; leftMargin: 16; right: acts.left; rightMargin: 12; verticalCenter: badge.verticalCenter }
            spacing: 3
            Text { width: parent.width; elide: Text.ElideRight; text: pane.title; color: Theme.text; font.pixelSize: 24; font.weight: Font.ExtraBold; font.letterSpacing: -0.4 }
            Text {
                width: parent.width
                elide: Text.ElideRight
                text: "By " + pane.owner + (pane.phase === "ready" ? " · " + (pane.tracks.length === 1 ? "1 song" : pane.tracks.length + " songs") : "")
                color: Theme.textDim
                font.pixelSize: 13
            }
        }
        Row {
            id: acts
            anchors { right: parent.right; verticalCenter: badge.verticalCenter }
            spacing: 8
            LibraryButton {
                anchors.verticalCenter: parent.verticalCenter
                icon: "plus"
                hint: "Save as a playlist of yours"
                size: 40
                iconSize: 19
                enabled: pane.tracks.length > 0
                onActivated: pane.mine.newPlaylist(pane.title, pane.tracks)
            }
            LibraryButton {
                anchors.verticalCenter: parent.verticalCenter
                icon: "shuffle"
                hint: "Shuffle"
                size: 40
                iconSize: 19
                enabled: pane.tracks.length > 1
                onActivated: pane.view.playSongs(pane.tracks, 0, true)
            }
            LibraryButton {
                anchors.verticalCenter: parent.verticalCenter
                icon: "play"
                label: head.width > 520 ? "Play" : ""
                hint: "Play"
                size: 40
                iconSize: 20
                primary: true
                enabled: pane.tracks.length > 0
                onActivated: pane.view.playSongs(pane.tracks, 0, false)
            }
        }
    }

    ListView {
        SmoothScroll {}
        id: rows
        anchors { top: head.bottom; topMargin: 8; bottom: parent.bottom }
        x: pane.view.gutter - 8
        width: parent.width - x * 2
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        bottomMargin: 16
        model: pane.tracks
        delegate: SongRow {
            required property var modelData
            required property int index
            width: rows.width
            song: modelData
            mine: pane.mine
            playingId: pane.view.playingId
            onPlayed: pane.view.playSongs(pane.tracks, index, false)
            onMenuRequested: anchor => pane.view.openMenu(modelData, anchor, "")
        }
    }

    Spinner { anchors.centerIn: rows; size: 24; visible: pane.phase === "loading" }
    Column {
        anchors.centerIn: rows
        width: Math.min(340, parent.width - 48)
        visible: pane.phase === "gone" || (pane.phase === "ready" && pane.tracks.length === 0)
        spacing: 8
        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; visible: pane.phase === "gone"; name: "lock"; size: 38; color: Theme.textFaint }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: pane.phase === "gone" ? "This playlist isn’t available" : "Nothing in this playlist yet."
            color: pane.phase === "gone" ? Theme.text : Theme.textFaint
            font.pixelSize: pane.phase === "gone" ? 17 : 13
            font.weight: pane.phase === "gone" ? Font.Bold : Font.Normal
        }
        Text {
            width: parent.width
            visible: pane.phase === "gone"
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: "It may be gone, or " + pane.owner + "’s profile is private now."
            color: Theme.textFaint
            font.pixelSize: 13
        }
    }
}
