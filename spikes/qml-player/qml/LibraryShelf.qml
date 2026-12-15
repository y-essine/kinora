import QtQuick

// A titled row of cards that scrolls sideways, from one edge of the window
// to the other. Only the cards on screen exist. Arrows page through it.
Item {
    id: shelf

    property string title
    property var view
    property alias model: list.model
    property real side: 200
    property real gap: 16
    property real gutter: 24
    property bool square: false
    property int titleLines: 1
    readonly property real cardHeight: (square ? side : Math.round(side * 9 / 16)) + 10 + 19 * titleLines + 3 + 18

    height: 40 + 12 + cardHeight

    function page(direction) {
        const step = Math.max(side + gap, Math.floor((list.width - gutter * 2) / (side + gap)) * (side + gap));
        const most = Math.max(list.originX - list.leftMargin, list.originX + list.contentWidth + list.rightMargin - list.width);
        slide.to = Math.max(list.originX - list.leftMargin, Math.min(most, list.contentX + direction * step));
        slide.restart();
    }

    NumberAnimation { id: slide; target: list; property: "contentX"; duration: Theme.slow; easing.type: Easing.OutCubic }

    Text {
        x: shelf.gutter
        height: 40
        verticalAlignment: Text.AlignVCenter
        text: shelf.title
        color: Theme.text
        font.pixelSize: 19
        font.weight: Font.Bold
        font.letterSpacing: -0.2
    }

    Row {
        anchors { right: parent.right; rightMargin: shelf.gutter }
        height: 40
        spacing: 6
        visible: list.contentWidth > list.width - shelf.gutter * 2
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            icon: "back"; hint: "Back"; size: 30; iconSize: 20
            enabled: !list.atXBeginning
            onActivated: shelf.page(-1)
        }
        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            icon: "forward"; hint: "More"; size: 30; iconSize: 20
            enabled: !list.atXEnd
            onActivated: shelf.page(1)
        }
    }

    ListView {
        SmoothScroll {}
        id: list
        y: 40
        width: parent.width
        height: 12 + shelf.cardHeight
        topMargin: 12
        leftMargin: shelf.gutter
        rightMargin: shelf.gutter
        orientation: ListView.Horizontal
        spacing: shelf.gap
        boundsBehavior: Flickable.StopAtBounds
        reuseItems: true
        cacheBuffer: Math.max(0, shelf.side * 2)
        delegate: LibraryCard {
            view: shelf.view
            side: shelf.side
            square: shelf.square
            titleLines: shelf.titleLines
        }
    }
}
