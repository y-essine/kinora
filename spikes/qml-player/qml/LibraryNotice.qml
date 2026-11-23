import QtQuick

// One line said for a moment ("Added to the queue"), then gone.
Rectangle {
    id: notice

    function say(text) {
        label.text = text;
        opacity = 1;
        gone.restart();
    }

    width: Math.min(label.implicitWidth + 36, parent ? parent.width - 32 : 400)
    height: 40
    radius: 20
    color: Theme.surface3
    border.width: 1
    border.color: Theme.line
    opacity: 0
    visible: opacity > 0

    Behavior on opacity { NumberAnimation { duration: Theme.normal } }

    Text {
        id: label
        anchors { fill: parent; leftMargin: 18; rightMargin: 18 }
        verticalAlignment: Text.AlignVCenter
        horizontalAlignment: Text.AlignHCenter
        color: Theme.text
        elide: Text.ElideRight
        font.pixelSize: 13
        font.weight: Font.DemiBold
    }

    Timer { id: gone; interval: 2400; onTriggered: notice.opacity = 0 }
}
