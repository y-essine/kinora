import QtQuick

// The listener's own music: the liked songs and the playlists on one side,
// the songs of the chosen one on the other. In a narrow window, one or the
// other.
Item {
    id: music

    required property var mine
    // Who plays: `playSongs(songs, from, shuffle)`, `openMenu(song, anchor, playlistId)`, `playingId`.
    required property var view
    // The window's one question sheet.
    required property var ask
    // On screen: the account is asked for the other devices' changes.
    property bool active: false

    // "likes", or a playlist's id.
    property string chosen: "likes"
    // In a narrow window: the songs are in front (else the lists).
    property bool inside: false
    readonly property bool split: width >= 760
    readonly property var playlist: chosen === "likes" ? null : (mine.playlists.find(p => p.id === chosen) || null)
    readonly property var songs: {
        mine.revision;
        return chosen === "likes" ? mine.likes : mine.tracksOf(chosen);
    }

    function choose(key) {
        chosen = key;
        inside = true;
        list.positionViewAtBeginning();
    }

    function create(first) {
        ask.prompt("New playlist", "Its name", "", "Create", name => {
            chosen = mine.newPlaylist(name, first ? [first] : []);
            inside = true;
        }, 80);
    }

    onActiveChanged: {
        mine.watchers += active ? 1 : -1;
        if (active)
            mine.syncNow();
    }
    Component.onCompleted: if (active) { mine.watchers += 1; mine.syncNow(); }
    Component.onDestruction: if (active) mine.watchers -= 1
    // (A playlist deleted on another device: back to the likes.)
    onPlaylistChanged: if (chosen !== "likes" && playlist === null) { chosen = "likes"; inside = false; }

    // ------------------------------------------------------------ the lists
    Item {
        id: lists
        width: music.split ? 300 : parent.width
        height: parent.height
        visible: music.split || !music.inside

        Flickable {
            SmoothScroll {}
            anchors.fill: parent
            contentHeight: side.height + 24
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: side
                x: music.view.gutter
                width: parent.width - music.view.gutter - (music.split ? 12 : music.view.gutter)
                spacing: 4

                Text {
                    topPadding: 6
                    bottomPadding: 10
                    text: "Your music"
                    color: Theme.text
                    font.pixelSize: 22
                    font.weight: Font.ExtraBold
                    font.letterSpacing: -0.4
                }

                Shelf {
                    on: music.chosen === "likes"
                    icon: "heart"
                    name: "Liked songs"
                    note: {
                        const count = music.mine.likes.length;
                        const have = music.mine.downloadedCount;
                        const songs = count === 1 ? "1 song" : count + " songs";
                        return have > 0 && music.mine.downloadLikes ? songs + " · " + have + " downloaded" : songs;
                    }
                    onPicked: music.choose("likes")
                }

                Item {
                    width: parent.width
                    height: 46
                    Text {
                        anchors { left: parent.left; leftMargin: 4; bottom: parent.bottom; bottomMargin: 8 }
                        text: "PLAYLISTS"
                        color: Theme.textDim
                        font.pixelSize: 11
                        font.weight: Font.Bold
                        font.letterSpacing: 1.3
                    }
                    LibraryButton {
                        anchors { right: parent.right; bottom: parent.bottom; bottomMargin: 2 }
                        icon: "plus"
                        hint: "New playlist"
                        size: 30
                        iconSize: 16
                        quiet: true
                        onActivated: music.create(null)
                    }
                }

                Text {
                    width: parent.width
                    visible: music.mine.playlists.length === 0
                    leftPadding: 4
                    wrapMode: Text.WordWrap
                    lineHeight: 1.2
                    text: "None yet. Make one here, or from a song's menu."
                    color: Theme.textFaint
                    font.pixelSize: 13
                }

                Repeater {
                    model: music.mine.playlists
                    delegate: Shelf {
                        required property var modelData
                        on: music.chosen === modelData.id
                        cover: modelData.cover
                        icon: "list"
                        name: modelData.name
                        note: modelData.count === 1 ? "1 song" : modelData.count + " songs"
                        onPicked: music.choose(modelData.id)
                    }
                }
            }
        }
        Rectangle { visible: music.split; anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }
    }

    // ------------------------------------------------------------ the songs
    Item {
        id: songsPane
        x: music.split ? lists.width : 0
        width: parent.width - x
        height: parent.height
        visible: music.split || music.inside

        Item {
            id: head
            x: music.view.gutter
            width: parent.width - music.view.gutter * 2
            height: 104

            LibraryButton {
                id: back
                visible: !music.split
                y: 8
                icon: "back"
                hint: "Your music"
                size: 34
                quiet: true
                onActivated: music.inside = false
            }

            Rectangle {
                id: badge
                x: back.visible ? back.width + 8 : 0
                y: 8
                width: 72
                height: 72
                radius: 14
                color: music.chosen === "likes" ? Theme.alpha(Theme.accent, 0.16) : Theme.surface2
                Art {
                    anchors.fill: parent
                    visible: music.playlist !== null && (music.playlist.cover || "").length > 0
                    radius: 14
                    decode: 160
                    sourceA: music.playlist !== null ? music.playlist.cover || "" : ""
                }
                LibraryIcon {
                    anchors.centerIn: parent
                    visible: music.playlist === null || (music.playlist.cover || "").length === 0
                    name: music.chosen === "likes" ? "heart" : "list"
                    size: 30
                    color: music.chosen === "likes" ? Theme.accent : Theme.textFaint
                }
            }

            Column {
                anchors { left: badge.right; leftMargin: 16; right: acts.left; rightMargin: 12; verticalCenter: badge.verticalCenter }
                spacing: 3
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: music.playlist !== null ? music.playlist.name : "Liked songs"
                    color: Theme.text
                    font.pixelSize: 24
                    font.weight: Font.ExtraBold
                    font.letterSpacing: -0.4
                }
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: {
                        const count = music.songs.length;
                        const songs = count === 1 ? "1 song" : count + " songs";
                        if (music.chosen !== "likes")
                            return songs;
                        return music.mine.offlineSupported && count > 0 ? music.mine.offlineLine : songs;
                    }
                    color: Theme.textDim
                    font.pixelSize: 13
                }
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: music.mine.syncState === "off" ? "Only on this computer. Sign in to Kinora in Settings to have it on your phone too."
                        : music.mine.syncState === "offline" ? "Can’t reach Kinora: changes go up when it is back."
                        : music.mine.syncState === "syncing" ? "Syncing with your Kinora account…" : "In step with your Kinora account"
                    color: Theme.textFaint
                    font.pixelSize: 12
                }
            }

            Row {
                id: acts
                anchors { right: parent.right; verticalCenter: badge.verticalCenter }
                spacing: 8

                LibraryButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: music.playlist !== null
                    icon: "edit"
                    hint: "Rename"
                    size: 36
                    iconSize: 17
                    quiet: true
                    onActivated: music.ask.prompt("Rename the playlist", "Its name", music.playlist.name, "Rename", name => music.mine.renamePlaylist(music.chosen, name), 80)
                }
                LibraryButton {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: music.playlist !== null
                    icon: "trash"
                    hint: "Delete the playlist"
                    size: 36
                    iconSize: 17
                    quiet: true
                    onActivated: {
                        const gone = music.playlist;
                        music.ask.confirm("Delete " + gone.name + "?", "It goes from every device of your account. The songs stay where else they are.", "Delete", () => {
                            music.mine.deletePlaylist(gone.id);
                            music.mine.said("Deleted " + gone.name);
                        }, true);
                    }
                }
                LibraryButton {
                    anchors.verticalCenter: parent.verticalCenter
                    icon: "shuffle"
                    hint: "Shuffle"
                    size: 40
                    iconSize: 19
                    enabled: music.songs.length > 1
                    onActivated: music.view.playSongs(music.songs, 0, true)
                }
                LibraryButton {
                    anchors.verticalCenter: parent.verticalCenter
                    icon: "play"
                    label: songsPane.width > 560 ? "Play" : ""
                    hint: "Play"
                    size: 40
                    iconSize: 20
                    primary: true
                    enabled: music.songs.length > 0
                    onActivated: music.view.playSongs(music.songs, 0, false)
                }
            }
        }

        ListView {
            SmoothScroll {}
            id: list
            anchors { top: head.bottom; bottom: parent.bottom }
            x: music.view.gutter - 8
            width: parent.width - x * 2
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            bottomMargin: 16
            model: music.songs
            reuseItems: true
            delegate: SongRow {
                required property var modelData
                required property int index
                width: list.width
                song: modelData
                mine: music.mine
                playingId: music.view.playingId
                kept: music.mine.downloaded[modelData.id] === true
                onPlayed: music.view.playSongs(music.songs, index, false)
                onMenuRequested: anchor => music.view.openMenu(modelData, anchor, music.chosen === "likes" ? "" : music.chosen)
            }
        }

        Column {
            anchors.centerIn: list
            width: Math.min(360, list.width - 32)
            visible: music.songs.length === 0
            spacing: 8
            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: music.chosen === "likes" ? "heart-line" : "list"; size: 40; color: Theme.textFaint }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: music.chosen === "likes" ? "No liked songs yet" : "Nothing in it yet"
                color: Theme.text
                font.pixelSize: 17
                font.weight: Font.Bold
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                lineHeight: 1.2
                text: music.chosen === "likes" ? "The heart on a song keeps it here, on your phone too, and downloads it to play without a connection."
                                                : "Add songs from their menu: the three dots on a song, or a right click."
                color: Theme.textFaint
                font.pixelSize: 13
            }
        }
    }

    // One of the lists on the left.
    component Shelf: Rectangle {
        id: shelf
        property bool on: false
        property string icon
        property string cover
        property string name
        property string note
        signal picked()

        width: parent ? parent.width : 0
        height: 60
        radius: 12
        color: on ? Theme.alpha(Theme.accent, 0.14) : (shelfArea.containsMouse ? Theme.glass : "transparent")
        activeFocusOnTab: true
        border.width: activeFocus ? 2 : 0
        border.color: Theme.accent
        Keys.onReturnPressed: picked()

        Accessible.role: Accessible.ListItem
        Accessible.name: name + ", " + note

        Behavior on color { ColorAnimation { duration: Theme.fast } }

        Rectangle {
            id: tile
            x: 8
            anchors.verticalCenter: parent.verticalCenter
            width: 44
            height: 44
            radius: 9
            color: shelf.icon === "heart" ? Theme.alpha(Theme.accent, 0.18) : Theme.surface2
            Art { anchors.fill: parent; visible: shelf.cover.length > 0; radius: 9; decode: 128; sourceA: shelf.cover }
            LibraryIcon { anchors.centerIn: parent; visible: shelf.cover.length === 0; name: shelf.icon; size: 20; color: shelf.icon === "heart" ? Theme.accent : Theme.textFaint }
        }
        Column {
            anchors { left: tile.right; leftMargin: 12; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
            spacing: 2
            Text { width: parent.width; elide: Text.ElideRight; text: shelf.name; color: shelf.on ? Theme.accent : Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
            Text { width: parent.width; elide: Text.ElideRight; text: shelf.note; color: Theme.textDim; font.pixelSize: 12 }
        }
        MouseArea { id: shelfArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: shelf.picked() }
    }
}
