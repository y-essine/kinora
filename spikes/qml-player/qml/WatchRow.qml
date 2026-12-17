import QtQuick

// A video in a list beside or under the player: a small picture, its title,
// who made it. The one that plays is marked.
Item {
    id: row

    required property var view
    required property var video
    // Its place in a queue, shown before the picture; 0 shows none.
    property int number: 0
    property bool current: false
    signal activated()

    readonly property real seen: view.progress[video.vid] || 0
    readonly property real pictureWidth: width < 330 ? 120 : 160

    implicitHeight: Math.round(pictureWidth * 9 / 16) + 12
    activeFocusOnTab: true

    Accessible.role: Accessible.Button
    Accessible.name: view.titleOf(video) + ", " + video.channel
    // The row shows: its DeArrow title is asked for, once (never while that is off).
    Component.onCompleted: if (view.dearrow) view.controller.wantTitle(video.vid)
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    Rectangle {
        anchors.fill: parent
        radius: 12
        color: row.current ? Theme.alpha(Theme.accent, 0.12) : (area.containsMouse ? Theme.glass : "transparent")
        border.width: row.activeFocus ? 2 : 0
        border.color: Theme.accent
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }
    // (With Ctrl or the middle button: in a new tab; the right button has its menu.)
    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
        onClicked: mouse => {
            const c = row.view.norm(row.video);
            if (mouse.button === Qt.RightButton)
                row.view.menuFor(area, mouse.x, mouse.y, c);
            else if (mouse.button === Qt.MiddleButton || (mouse.modifiers & Qt.ControlModifier))
                row.view.openInTab(c);
            else
                row.activated();
        }
    }
    // The pointer rests on it (or the keys are on it): its streams are looked
    // up ahead, so a click plays at once. Only this one, and only once.
    Timer {
        interval: 250
        running: (area.containsMouse || row.activeFocus) && !row.video.live
        onTriggered: row.view.controller.warm(row.video.vid)
    }

    Text {
        id: place
        visible: row.number > 0
        x: 4
        width: visible ? 26 : 0
        anchors.verticalCenter: parent.verticalCenter
        horizontalAlignment: Text.AlignHCenter
        text: row.number
        color: row.current ? Theme.accent : Theme.textFaint
        font.pixelSize: 12
        font.weight: Font.DemiBold
        font.features: { "tnum": 1 }
    }

    Rectangle {
        id: frame
        x: place.width + 6
        anchors.verticalCenter: parent.verticalCenter
        width: row.pictureWidth
        height: Math.round(width * 9 / 16)
        radius: 9
        color: Theme.surface2

        Art { anchors.fill: parent; radius: 9; sourceA: row.video.thumb; decode: 320; empty: "transparent" }
        Rectangle {
            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 5; bottomMargin: row.seen > 0 ? 12 : 5 }
            visible: row.video.live || row.video.seconds > 0
            width: length.implicitWidth + 10
            height: 19
            radius: 5
            color: row.video.live ? Theme.seen : Qt.rgba(0, 0, 0, 0.82)
            Text {
                id: length
                anchors.centerIn: parent
                text: row.video.live ? "LIVE" : Theme.clock(row.video.seconds)
                color: "white"
                font.pixelSize: 11
                font.weight: Font.Bold
                font.features: { "tnum": 1 }
            }
        }
        Rectangle {
            visible: row.seen > 0
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 6; rightMargin: 6; bottomMargin: 5 }
            height: 3
            radius: 1.5
            color: Qt.rgba(0.2, 0.2, 0.2, 0.85)
            Rectangle { width: Math.max(3, parent.width * row.seen); height: parent.height; radius: 1.5; color: Theme.seen }
        }
    }

    Column {
        anchors { left: frame.right; leftMargin: 12; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
        spacing: 3

        Text {
            width: parent.width
            text: row.view.titleOf(row.video)
            color: row.current ? Theme.accent : Theme.text
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
            lineHeight: 1.1
            font.pixelSize: 14
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: row.video.channel
            color: Theme.textDim
            font.pixelSize: 12
        }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: row.view.about(row.video)
            color: Theme.textFaint
            font.pixelSize: 12
        }
    }
}
