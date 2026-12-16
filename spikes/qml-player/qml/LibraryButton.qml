import QtQuick

// A round button with one icon and, when asked, a word beside it. `solid`
// sits on a picture (a dark disc), `primary` is the accent.
Rectangle {
    id: button

    property string icon
    property string label
    property string hint
    property real size: 36
    property real iconSize: Math.round(size * 0.5)
    property bool primary: false
    property bool solid: false
    property bool quiet: false
    // Drawn in the accent: something is on (this device is a remote).
    property bool lit: false
    signal activated()

    readonly property color ink: primary ? Theme.accentInk : (lit ? Theme.accent : Theme.text)

    implicitWidth: label.length > 0 ? row.implicitWidth + size * 0.75 : size
    implicitHeight: size
    radius: height / 2
    color: primary ? (area.containsMouse ? Qt.lighter(Theme.accent, 1.08) : Theme.accent)
         : solid ? (area.containsMouse ? Qt.rgba(0.16, 0.17, 0.2, 0.96) : Qt.rgba(0.05, 0.05, 0.07, 0.82))
         : (area.containsMouse && enabled ? Theme.glassHover : (quiet ? "transparent" : Theme.glass))
    opacity: enabled ? 1 : 0.35
    scale: area.pressed ? 0.94 : 1
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: primary ? Theme.text : Theme.accent

    Accessible.role: Accessible.Button
    Accessible.name: label.length > 0 ? label : hint
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    Behavior on color { ColorAnimation { duration: Theme.fast } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 90 } }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 6

        LibraryIcon { anchors.verticalCenter: parent.verticalCenter; name: button.icon; size: button.iconSize; color: button.ink }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: button.label.length > 0
            text: button.label
            color: button.ink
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

    // What the icon does, said after a moment on it.
    Loader {
        active: button.hint.length > 0 && button.label.length === 0 && area.containsMouse
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.top; bottomMargin: 6 }
        sourceComponent: Rectangle {
            id: tip
            width: tipText.implicitWidth + 16
            height: 26
            radius: 8
            color: Theme.surface3
            border.width: 1
            border.color: Theme.line
            opacity: 0
            Text { id: tipText; anchors.centerIn: parent; text: button.hint; color: Theme.text; font.pixelSize: 12; font.weight: Font.DemiBold }
            SequentialAnimation on opacity {
                PauseAnimation { duration: 450 }
                NumberAnimation { to: 1; duration: Theme.fast }
            }
        }
    }
}
