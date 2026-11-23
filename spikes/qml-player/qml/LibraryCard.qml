import QtQuick

// The one way the library shows something to play: a large picture, a title,
// a line about it. A playlist, album or mix lies on a small stack of sheets;
// a track shows its length. Click to play; with the pointer on a track, Play
// next and Add to queue appear on the picture.
Item {
    id: card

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

    // The LibraryView this card acts through.
    property var view
    property real side: 200
    property bool square: false
    property int titleLines: 2

    readonly property bool isTrack: kind === "song" || kind === "video"
    readonly property bool current: isTrack && iid.length > 0 && view && view.playingId === iid
    readonly property bool hot: hover.hovered || activeFocus
    readonly property real pictureHeight: square ? side : Math.round(side * 9 / 16)
    readonly property string picture: side <= 260 && thumb.length > 0 ? thumb : cover

    function pick() {
        return { kind: kind, iid: iid, title: title, subtitle: subtitle, cover: cover, thumb: thumb, seconds: seconds, badge: badge, wide: wide };
    }

    width: side
    // Always the room of every line, so a row of cards is one height.
    height: pictureHeight + 10 + 19 * titleLines + 3 + 18
    activeFocusOnTab: true

    Accessible.role: Accessible.Button
    Accessible.name: title + (subtitle.length > 0 ? ", " + subtitle : "")
    Keys.onReturnPressed: view.play(pick())
    Keys.onSpacePressed: view.play(pick())

    HoverHandler { id: hover }

    // The stack a list lies on.
    Repeater {
        model: card.isTrack ? 0 : 2
        Rectangle {
            required property int index
            x: Math.round(card.side * (0.05 + index * 0.05))
            y: -5 - index * 5
            width: card.side - x * 2
            height: 12
            radius: 6
            color: Qt.rgba(1, 1, 1, index === 0 ? 0.16 : 0.08)
        }
    }

    Item {
        id: frame
        width: card.side
        height: card.pictureHeight

        // No picture: a quiet tile that says what it is.
        Rectangle {
            anchors.fill: parent
            radius: 12
            visible: card.cover.length === 0
            gradient: Gradient {
                GradientStop { position: 0; color: card.kind === "mymix" ? "#ffc978" : Theme.surface3 }
                GradientStop { position: 1; color: card.kind === "mymix" ? "#e8862b" : Theme.surface1 }
            }
            LibraryIcon {
                anchors.centerIn: parent
                name: card.kind === "mymix" ? "sparkle" : (card.iid === "LL" ? "heart" : (card.iid === "WL" ? "clock" : "list"))
                size: Math.round(Math.min(parent.width, parent.height) * 0.34)
                color: card.kind === "mymix" ? Theme.accentInk : Theme.textDim
            }
        }

        Loader {
            anchors.fill: parent
            active: card.cover.length > 0
            sourceComponent: Art {
                radius: 12
                decode: card.side > 300 ? 640 : 384
                sourceA: card.picture
                empty: Theme.surface1
                opacity: ready ? 1 : 0.6
                Behavior on opacity { NumberAnimation { duration: Theme.slow } }
            }
        }

        // The pointer is on it: the picture dims a little under the buttons.
        Rectangle {
            anchors.fill: parent
            radius: 12
            color: Qt.rgba(0, 0, 0, 0.38)
            opacity: card.hot ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        }

        Rectangle {
            anchors.fill: parent
            radius: 12
            color: "transparent"
            border.width: card.activeFocus ? 2 : 0
            border.color: Theme.accent
        }

        // Length of a track, or how much a list holds.
        Rectangle {
            anchors { right: parent.right; bottom: parent.bottom; margins: 8 }
            visible: label.text.length > 0 && !card.hot
            width: label.implicitWidth + 12
            height: 22
            radius: 6
            color: Qt.rgba(0, 0, 0, 0.72)
            Text {
                id: label
                anchors.centerIn: parent
                text: card.isTrack ? (card.seconds > 0 ? Theme.clock(card.seconds) : "") : (card.badge.length > 0 ? card.badge + " tracks" : "")
                color: Theme.text
                font.pixelSize: 11
                font.weight: Font.Bold
                font.features: { "tnum": 1 }
            }
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: card.view.play(card.pick())
        }

        Loader {
            anchors.fill: parent
            active: card.hot
            sourceComponent: Item {
                Rectangle {
                    anchors.centerIn: parent
                    width: Math.min(48, card.pictureHeight * 0.44)
                    height: width
                    radius: width / 2
                    color: Theme.accent
                    LibraryIcon { anchors.centerIn: parent; name: "play"; size: parent.width * 0.55; color: Theme.accentInk }
                }
                Row {
                    anchors { right: parent.right; top: parent.top; margins: 6 }
                    spacing: 4
                    visible: card.isTrack
                    LibraryButton { icon: "play-next"; hint: "Play next"; size: 30; solid: true; onActivated: card.view.playNext(card.pick()) }
                    LibraryButton { icon: "queue-add"; hint: "Add to queue"; size: 30; solid: true; onActivated: card.view.enqueue(card.pick()) }
                }
            }
        }
    }

    Text {
        id: titleText
        y: card.pictureHeight + 10
        width: card.side
        text: card.title
        color: card.current ? Theme.accent : Theme.text
        wrapMode: Text.Wrap
        maximumLineCount: card.titleLines
        elide: Text.ElideRight
        lineHeightMode: Text.FixedHeight
        lineHeight: 19
        font.pixelSize: 14
        font.weight: Font.DemiBold
    }

    Text {
        y: titleText.y + titleText.height + 3
        width: card.side
        height: 18
        text: card.current ? "Playing now" : card.subtitle
        color: card.current ? Theme.accent : Theme.textDim
        elide: Text.ElideRight
        font.pixelSize: 13
    }
}
