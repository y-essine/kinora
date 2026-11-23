import QtQuick

// A switch in the shape of a word.
Rectangle {
    id: chip

    property string label
    property bool checked: false
    property bool compact: false
    signal toggled(bool checked)

    implicitWidth: row.implicitWidth + (compact ? 22 : 28)
    implicitHeight: compact ? 30 : 34
    radius: height / 2
    color: checked ? Theme.alpha(Theme.accent, area.containsMouse ? 0.26 : 0.18) : (area.containsMouse ? Theme.glassHover : Theme.glass)
    border.width: activeFocus ? 2 : 1
    border.color: activeFocus ? Theme.accent : (checked ? Theme.alpha(Theme.accent, 0.4) : "transparent")
    activeFocusOnTab: true

    Accessible.role: Accessible.CheckBox
    Accessible.name: label
    Accessible.checked: checked
    Keys.onSpacePressed: toggled(!checked)
    Keys.onReturnPressed: toggled(!checked)

    Behavior on color { ColorAnimation { duration: Theme.fast } }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 7

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: 7
            height: 7
            radius: 4
            color: chip.checked ? Theme.accent : Qt.rgba(1, 1, 1, 0.28)
            Behavior on color { ColorAnimation { duration: Theme.fast } }
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: chip.label
            color: chip.checked ? Theme.accent : Theme.textDim
            font.pixelSize: chip.compact ? 12 : 13
            font.weight: Font.DemiBold
            Behavior on color { ColorAnimation { duration: Theme.fast } }
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.toggled(!chip.checked)
    }
}
