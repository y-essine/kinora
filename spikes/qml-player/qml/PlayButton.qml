import QtQuick

// Says what plays by its shape as well as its icon: round and tonal while
// paused, a filled rounded square while music plays.
Rectangle {
    id: button

    property bool playing: false
    property color tone: Theme.accent
    property real size: 84
    signal activated()

    implicitWidth: Math.round(size * 1.14)
    implicitHeight: size
    radius: area.pressed ? 18 : (playing ? size * 0.31 : size / 2)
    color: playing ? (area.containsMouse ? Qt.lighter(tone, 1.07) : tone) : Theme.alpha(tone, area.containsMouse ? 0.34 : 0.26)
    opacity: enabled ? 1 : 0.4
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: Theme.text

    Accessible.role: Accessible.Button
    Accessible.name: playing ? "Pause" : "Play"
    Keys.onReturnPressed: activated()

    Behavior on radius { NumberAnimation { duration: 300; easing.type: Easing.OutBack; easing.overshoot: 1.6 } }
    Behavior on color { ColorAnimation { duration: Theme.normal } }

    Glyph {
        anchors.centerIn: parent
        name: button.playing ? "pause" : "play"
        size: Math.round(button.size * 0.44)
        color: button.playing ? Theme.accentInk : button.tone
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: button.activated()
    }
}
