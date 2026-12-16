import QtQuick

// On or off.
Rectangle {
    id: toggle

    property bool on: false
    property string name
    signal flipped(bool on)

    implicitWidth: 44
    implicitHeight: 26
    radius: 13
    color: on ? Theme.accent : Theme.surface3
    border.width: activeFocus ? 2 : (on ? 0 : 1)
    border.color: activeFocus ? Theme.text : Theme.line
    opacity: enabled ? 1 : 0.4
    activeFocusOnTab: true

    Accessible.role: Accessible.CheckBox
    Accessible.name: name
    Accessible.checked: on
    Keys.onSpacePressed: flipped(!on)
    Keys.onReturnPressed: flipped(!on)

    Behavior on color { ColorAnimation { duration: Theme.fast } }

    Rectangle {
        x: toggle.on ? toggle.width - width - 3 : 3
        anchors.verticalCenter: parent.verticalCenter
        width: 20
        height: 20
        radius: 10
        color: toggle.on ? Theme.accentInk : Theme.textDim
        Behavior on x { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }
        Behavior on color { ColorAnimation { duration: Theme.fast } }
    }

    MouseArea {
        anchors { fill: parent; margins: -6 }
        cursorShape: Qt.PointingHandCursor
        onClicked: toggle.flipped(!toggle.on)
    }
}
