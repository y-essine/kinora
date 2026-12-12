import QtQuick

// A song in a list of results. Click (or Enter on the chosen one) plays it
// now; with the pointer on it, or when it is the chosen one, Play next and
// Add to queue take the length's place.
Item {
    id: row

    required property int index
    required property string kind
    required property string iid
    required property string title
    required property string subtitle
    required property string cover
    required property string thumb
    required property real seconds
    required property string badge
    required property bool wide

    property var view
    // The one the arrow keys are on.
    property bool chosen: false
    readonly property bool hot: hover.hovered
    readonly property bool current: iid.length > 0 && view && view.playingId === iid

    function pick() {
        return { kind: kind, iid: iid, title: title, subtitle: subtitle, cover: cover, thumb: thumb, seconds: seconds, badge: badge, wide: wide };
    }

    height: 62

    Accessible.role: Accessible.ListItem
    Accessible.name: title + ", " + subtitle

    HoverHandler { id: hover }

    Rectangle {
        anchors { fill: parent; topMargin: 1; bottomMargin: 1 }
        radius: 12
        color: row.chosen ? Theme.glassHover : (row.hot ? Theme.glass : "transparent")
        border.width: row.chosen ? 1 : 0
        border.color: Theme.alpha(Theme.accent, 0.5)
        Behavior on color { ColorAnimation { duration: 120 } }
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.RightButton)
                row.view.openMenu(row.pick(), tail);
            else
                row.view.play(row.pick());
        }
    }

    Art {
        id: picture
        x: 8
        anchors.verticalCenter: parent.verticalCenter
        width: 46
        height: 46
        radius: 8
        decode: 128
        sourceA: row.thumb.length > 0 ? row.thumb : row.cover
        empty: Theme.surface2
    }

    Loader {
        anchors.centerIn: picture
        active: row.hot || row.chosen
        sourceComponent: Rectangle {
            width: 46
            height: 46
            radius: 8
            color: Qt.rgba(0, 0, 0, 0.5)
            LibraryIcon { anchors.centerIn: parent; name: "play"; size: 22; color: Theme.text }
        }
    }

    Column {
        anchors { left: picture.right; leftMargin: 14; right: tail.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
        spacing: 2

        Text {
            width: parent.width
            text: row.title
            color: row.current ? Theme.accent : Theme.text
            elide: Text.ElideRight
            font.pixelSize: 15
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            text: (row.current ? "Playing now · " : (row.kind === "video" ? "Video · " : "")) + row.subtitle
            color: row.current ? Theme.accent : Theme.textDim
            elide: Text.ElideRight
            font.pixelSize: 13
        }
    }

    // Liked: said by a small heart, which the buttons replace under the pointer.
    readonly property bool isLiked: view && view.mine.liked[iid] === true

    Item {
        id: tail
        anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
        width: actions.active ? 148 : 76
        height: 36

        LibraryIcon {
            anchors { right: parent.right; rightMargin: 52; verticalCenter: parent.verticalCenter }
            visible: row.isLiked && !actions.active
            name: "heart"
            size: 14
            color: Theme.accent
        }

        Text {
            anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
            text: row.seconds > 0 ? Theme.clock(row.seconds) : ""
            color: Theme.textFaint
            font.pixelSize: 13
            font.features: { "tnum": 1 }
            visible: !actions.active
        }

        Loader {
            id: actions
            anchors { right: parent.right; verticalCenter: parent.verticalCenter }
            active: row.hot || row.chosen
            sourceComponent: Row {
                spacing: 4
                LibraryButton {
                    icon: row.isLiked ? "heart" : "heart-line"
                    hint: row.isLiked ? "Remove from Liked songs" : "Like"
                    size: 34
                    iconSize: 17
                    quiet: true
                    lit: row.isLiked
                    onActivated: row.view.like(row.pick())
                }
                LibraryButton { icon: "play-next"; hint: "Play next"; size: 34; quiet: true; onActivated: row.view.playNext(row.pick()) }
                LibraryButton { icon: "queue-add"; hint: "Add to queue"; size: 34; quiet: true; onActivated: row.view.enqueue(row.pick()) }
                LibraryButton { id: more; icon: "more"; hint: "More"; size: 34; iconSize: 18; quiet: true; onActivated: row.view.openMenu(row.pick(), more) }
            }
        }
    }
}
