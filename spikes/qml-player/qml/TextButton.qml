import QtQuick

// A button with words: filled with the accent, or quiet glass.
Rectangle {
    id: button

    property string label
    property string icon
    property bool primary: false
    signal activated()

    implicitWidth: row.implicitWidth + 36
    implicitHeight: 44
    radius: 14
    color: primary ? (area.containsMouse ? Qt.lighter(Theme.accent, 1.08) : Theme.accent)
                   : (area.containsMouse ? Theme.glassHover : Theme.glass)
    opacity: enabled ? 1 : 0.4
    scale: area.pressed ? 0.97 : 1
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: primary ? Theme.text : Theme.accent

    Accessible.role: Accessible.Button
    Accessible.name: label
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    Behavior on color { ColorAnimation { duration: Theme.fast } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 90 } }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 8

        Glyph {
            anchors.verticalCenter: parent.verticalCenter
            visible: button.icon.length > 0
            name: button.icon
            size: 18
            color: button.primary ? Theme.accentInk : Theme.text
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: button.label
            color: button.primary ? Theme.accentInk : Theme.text
            font.pixelSize: 14
            font.weight: Font.Bold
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
