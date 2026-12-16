import QtQuick

// A round button holding one icon, optionally with a word beside it.
Rectangle {
    id: button

    property string icon
    property string label
    property real size: 40
    property real iconSize: Math.round(size * 0.5)
    property color tint: Theme.text
    property bool quiet: false
    property string hint
    signal activated()

    implicitWidth: label.length > 0 ? row.implicitWidth + size * 0.7 : size
    implicitHeight: size
    radius: height / 2
    color: area.containsMouse && enabled ? Theme.glassHover : (quiet ? "transparent" : Theme.glass)
    opacity: enabled ? 1 : 0.35
    scale: area.pressed ? 0.94 : 1
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: Theme.accent

    Accessible.role: Accessible.Button
    Accessible.name: label.length > 0 ? label : hint
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    Behavior on color { ColorAnimation { duration: Theme.fast } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 90 } }
    Behavior on opacity { NumberAnimation { duration: Theme.fast } }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 7

        Glyph { anchors.verticalCenter: parent.verticalCenter; name: button.icon; size: button.iconSize; color: button.tint }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: button.label.length > 0
            text: button.label
            color: button.tint
            font.pixelSize: 13
            font.weight: Font.DemiBold
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: button.activated()
    }
}
