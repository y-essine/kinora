import QtQuick

// A titled row of videos that scrolls sideways, from one edge of the page to
// the other. Only the cards on screen exist. Arrows page through it.
Item {
    id: shelf

    required property var view
    property string title
    // A few quiet words after the title ("3 videos").
    property string note
    // What the button beside the arrows says; empty shows none.
    property string action
    property alias model: list.model
    property real side: 280
    property bool removable: false
    signal actionPicked()
    signal removed(string id)

    readonly property real gap: view.gap
    readonly property real gutter: view.gutter
    readonly property real cardHeight: Math.round(side * 9 / 16) + 10 + 40 + 4 + 18 + 18

    height: 44 + 10 + cardHeight

    function page(direction) {
        const step = Math.max(side + gap, Math.floor((list.width - gutter * 2) / (side + gap)) * (side + gap));
        const most = Math.max(list.originX - list.leftMargin, list.originX + list.contentWidth + list.rightMargin - list.width);
        slide.to = Math.max(list.originX - list.leftMargin, Math.min(most, list.contentX + direction * step));
        slide.restart();
    }

    NumberAnimation { id: slide; target: list; property: "contentX"; duration: Theme.slow; easing.type: Easing.OutCubic }

    Row {
        x: shelf.gutter
        height: 44
        spacing: 10
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: shelf.title
            color: Theme.text
            font.pixelSize: 19
            font.weight: Font.Bold
            font.letterSpacing: -0.2
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: 2
            visible: shelf.note.length > 0
            text: shelf.note
            color: Theme.textFaint
            font.pixelSize: 13
        }
    }

    Row {
        anchors { right: parent.right; rightMargin: shelf.gutter }
        height: 44
        spacing: 6
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: shelf.action.length > 0
            label: shelf.action
            icon: "forward"
            size: 30
            iconSize: 18
            onActivated: shelf.actionPicked()
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: list.contentWidth > list.width - shelf.gutter * 2
            icon: "back"; hint: "Back"; size: 30; iconSize: 20
            enabled: !list.atXBeginning
            onActivated: shelf.page(-1)
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: list.contentWidth > list.width - shelf.gutter * 2
            icon: "forward"; hint: "More"; size: 30; iconSize: 20
            enabled: !list.atXEnd
            onActivated: shelf.page(1)
        }
    }

    ListView {
        SmoothScroll {}
        id: list
        y: 44
        width: parent.width
        height: 10 + shelf.cardHeight
        topMargin: 10
        leftMargin: shelf.gutter
        rightMargin: shelf.gutter
        orientation: ListView.Horizontal
        spacing: shelf.gap
        boundsBehavior: Flickable.StopAtBounds
        cacheBuffer: Math.max(0, shelf.side * 2)
        delegate: WatchCard {
            required property var model
            view: shelf.view
            video: model
            side: shelf.side
            removable: shelf.removable
            onActivated: shelf.view.open(pick())
            onRemoved: shelf.removed(model.vid)
        }
    }
}
