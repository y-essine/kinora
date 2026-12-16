import QtQuick

// One choice of a row of them: filled with the accent when it is the one.
Rectangle {
    id: chip

    property string label
    property bool chosen: false
    signal activated()

    implicitWidth: text.implicitWidth + 28
    implicitHeight: 34
    radius: height / 2
    color: chosen ? Theme.accent : (area.containsMouse ? Theme.glassHover : Theme.glass)
    scale: area.pressed ? 0.96 : 1
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: chosen ? Theme.text : Theme.accent

    Accessible.role: Accessible.RadioButton
    Accessible.name: label
    Accessible.checked: chosen
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    Behavior on color { ColorAnimation { duration: Theme.fast } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 90 } }

    Text {
        id: text
        anchors.centerIn: parent
        text: chip.label
        color: chip.chosen ? Theme.accentInk : Theme.text
        font.pixelSize: 13
        font.weight: chip.chosen ? Font.Bold : Font.DemiBold
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.activated()
    }
}
