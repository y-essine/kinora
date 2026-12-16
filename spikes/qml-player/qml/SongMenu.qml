import QtQuick

// What can be done with a song, in a small menu by the pointer: like it,
// queue it, put it in a playlist (a second page lists them), send it to a
// friend. Fills its parent, so a click anywhere else closes it.
Item {
    id: menu

    // The listener's library (Mine).
    required property var mine
    // Who plays and queues: `playNext(song)`, `enqueue(song)`.
    required property var view
    // Friends to send a song to; null until there is a Kinora account with messages.
    property var social: null

    property bool open: false
    property var song: ({})
    // The playlist the song is listed in, when it is ("" otherwise): it can be removed from it.
    property string playlistId
    property string page: "main"
    signal sendRequested(var song)
    signal playlistRequested(var song)

    function openFor(song, anchor, playlistId) {
        menu.song = song;
        menu.playlistId = playlistId || "";
        page = "main";
        const at = anchor.mapToItem(menu, anchor.width, anchor.height);
        card.x = Math.max(8, Math.min(menu.width - card.width - 8, at.x - card.width));
        card.y = at.y + 4;
        open = true;
        card.forceActiveFocus();
    }

    function close() {
        open = false;
    }

    anchors.fill: parent
    visible: card.opacity > 0
    enabled: open

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        onPressed: menu.close()
        onWheel: wheel => { menu.close(); wheel.accepted = false; }
    }

    Rectangle {
        id: card
        // (Kept on screen whatever its height turns out to be.)
        readonly property real room: menu.height - height - 8
        width: 250
        height: Math.min(items.height + 12, menu.height - 16)
        radius: 14
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line
        opacity: menu.open ? 1 : 0
        scale: menu.open ? 1 : 0.97
        transformOrigin: Item.TopRight
        transform: Translate { y: Math.min(0, card.room - card.y) }

        Behavior on opacity { NumberAnimation { duration: 110 } }
        Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }

        Keys.onEscapePressed: menu.close()
        MouseArea { anchors.fill: parent; hoverEnabled: true }

        Flickable {
            SmoothScroll {}
            anchors { fill: parent; margins: 6 }
            contentHeight: items.height
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: items
                width: parent.width

                // ------------------------------------------------ the song
                Entry {
                    visible: menu.page === "main"
                    icon: menu.mine.liked[menu.song.id] === true ? "heart" : "heart-line"
                    label: menu.mine.liked[menu.song.id] === true ? "Remove from Liked songs" : "Like"
                    lit: menu.mine.liked[menu.song.id] === true
                    onPicked: { menu.mine.toggle(menu.song); menu.close(); }
                }
                Entry {
                    visible: menu.page === "main"
                    icon: "play-next"
                    label: "Play next"
                    onPicked: { menu.view.playNext(menu.song); menu.close(); }
                }
                Entry {
                    visible: menu.page === "main"
                    icon: "queue-add"
                    label: "Add to queue"
                    onPicked: { menu.view.enqueue(menu.song); menu.close(); }
                }
                Entry {
                    visible: menu.page === "main"
                    icon: "list"
                    label: "Add to playlist"
                    more: true
                    onPicked: menu.page = "playlists"
                }
                Entry {
                    visible: menu.page === "main" && menu.social !== null && menu.social.signedIn
                    icon: "send"
                    label: "Send to a friend"
                    onPicked: { menu.close(); menu.sendRequested(menu.song); }
                }
                Entry {
                    visible: menu.page === "main" && menu.playlistId.length > 0
                    icon: "close"
                    label: "Remove from this playlist"
                    onPicked: { menu.mine.removeFromPlaylist(menu.playlistId, menu.song.id); menu.close(); }
                }

                // ------------------------------------------- its playlists
                Entry {
                    visible: menu.page === "playlists"
                    icon: "back"
                    label: "Add to playlist"
                    quiet: true
                    onPicked: menu.page = "main"
                }
                Entry {
                    visible: menu.page === "playlists"
                    icon: "plus"
                    label: "New playlist…"
                    onPicked: { menu.close(); menu.playlistRequested(menu.song); }
                }
                Repeater {
                    model: menu.page === "playlists" ? menu.mine.playlists : []
                    delegate: Entry {
                        required property var modelData
                        icon: "list"
                        label: modelData.name
                        note: modelData.count === 1 ? "1 song" : modelData.count + " songs"
                        onPicked: { menu.mine.addTo(modelData, menu.song); menu.close(); }
                    }
                }
            }
        }
    }

    component Entry: Rectangle {
        id: entry
        property string icon
        property string label
        property string note
        property bool more: false
        property bool lit: false
        property bool quiet: false
        signal picked()

        width: parent ? parent.width : 0
        height: visible ? 40 : 0
        radius: 9
        color: area.containsMouse ? Theme.glassHover : "transparent"

        Accessible.role: Accessible.MenuItem
        Accessible.name: label

        LibraryIcon { id: glyph; x: 10; anchors.verticalCenter: parent.verticalCenter; name: entry.icon; size: 18; color: entry.lit ? Theme.accent : (entry.quiet ? Theme.textFaint : Theme.textDim) }
        Text {
            anchors { left: glyph.right; leftMargin: 12; right: tail.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
            elide: Text.ElideRight
            text: entry.label
            color: entry.quiet ? Theme.textFaint : Theme.text
            font.pixelSize: 14
            font.weight: entry.quiet ? Font.Bold : Font.Medium
        }
        Item {
            id: tail
            anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            width: entry.more ? 18 : noteText.implicitWidth
            height: 18
            LibraryIcon { visible: entry.more; name: "forward"; size: 18; color: Theme.textFaint }
            Text { id: noteText; visible: !entry.more; anchors.verticalCenter: parent.verticalCenter; text: entry.note; color: Theme.textFaint; font.pixelSize: 12 }
        }
        MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: entry.picked() }
    }
}
