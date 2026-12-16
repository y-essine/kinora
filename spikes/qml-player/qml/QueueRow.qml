import QtQuick

// One queued track. Click it to mix into it now; drag it to move it; with
// the pointer on it, Play next and Remove take the length's place.
Item {
    id: row

    required property int index
    required property string tid
    required property string title
    required property string artist
    required property string cover
    required property real seconds
    // The QueuePanel this row is in.
    property var queue

    readonly property ListView list: ListView.view
    property bool held: false
    readonly property bool hot: hover.hovered && !queue.dragging

    width: list ? list.width : 0
    height: queue.rowHeight
    z: held ? 50 : 1

    HoverHandler { id: hover }

    MouseArea {
        id: grab

        property real startY: 0
        property real inside: 0

        anchors.fill: parent
        cursorShape: row.held ? Qt.ClosedHandCursor : Qt.PointingHandCursor
        preventStealing: true
        onPressed: mouse => { startY = mouse.y; inside = mouse.y; }
        onPositionChanged: mouse => {
            if (!pressed)
                return;
            if (!row.held && Math.abs(mouse.y - startY) > 6) {
                row.held = true;
                row.queue.dragging = true;
            }
            if (row.held)
                row.queue.dragTo(row, content, mapToItem(row.list, mouse.x, mouse.y).y - inside);
        }
        onReleased: {
            if (row.held) {
                row.held = false;
                row.queue.drop(row.tid, row.index);
            } else {
                row.queue.dj.playNow(row.tid);
            }
        }
        onCanceled: {
            if (row.held) {
                row.held = false;
                row.queue.drop(row.tid, row.index);
            }
        }
    }

    Rectangle {
        id: content

        width: row.width
        height: row.height
        radius: 12
        color: row.held ? Theme.surface3 : (row.hot ? Theme.glass : "transparent")
        border.width: row.held ? 1 : 0
        border.color: Theme.alpha(Theme.accent, 0.55)
        scale: row.held ? 1.015 : 1

        Behavior on color { ColorAnimation { duration: 120 } }
        Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 120 } }

        states: State {
            when: row.held
            ParentChange { target: content; parent: row.list.contentItem }
            PropertyChanges { content.z: 1000 }
        }
        transitions: Transition {
            to: ""
            ParentAnimation { NumberAnimation { properties: "x,y"; duration: 180; easing.type: Easing.OutCubic } }
        }

        Art {
            id: thumb
            anchors { left: parent.left; leftMargin: 8; verticalCenter: parent.verticalCenter }
            width: row.height - 14
            height: width
            radius: 8
            decode: 96
            sourceA: row.cover
        }

        Column {
            anchors { left: thumb.right; leftMargin: 12; right: tail.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 2

            Text {
                width: parent.width
                text: row.title
                color: Theme.text
                elide: Text.ElideRight
                font.pixelSize: 14
                font.weight: Font.DemiBold
            }
            Text {
                width: parent.width
                text: row.artist
                color: Theme.textDim
                elide: Text.ElideRight
                font.pixelSize: 13
            }
        }

        Item {
            id: tail
            anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            width: 76
            height: 34

            Text {
                anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
                text: row.seconds > 0 ? Theme.clock(row.seconds) : ""
                color: Theme.textFaint
                font.pixelSize: 13
                font.features: { "tnum": 1 }
                opacity: row.hot || row.held ? 0 : 1
                Behavior on opacity { NumberAnimation { duration: 120 } }
            }

            Row {
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                spacing: 4
                opacity: row.hot ? 1 : 0
                visible: opacity > 0
                Behavior on opacity { NumberAnimation { duration: 120 } }

                IconButton {
                    icon: "top"
                    hint: "Play next"
                    size: 34
                    iconSize: 18
                    quiet: true
                    visible: row.index > 0
                    onActivated: row.queue.dj.playNext(row.tid)
                }
                IconButton {
                    icon: "close"
                    hint: "Remove"
                    size: 34
                    iconSize: 18
                    quiet: true
                    onActivated: row.queue.dj.remove(row.tid)
                }
            }
        }
    }
}
