import QtQuick

// A thin slider. While it is held it shows the hand, not what comes back.
Item {
    id: slider

    property real value: 0      // 0..1, as given
    property int steps: 0       // 0: smooth
    property color tone: Theme.text
    signal moved(real value)

    readonly property real shown: area.pressed ? area.held : value

    implicitWidth: 96
    implicitHeight: 28
    activeFocusOnTab: true

    Accessible.role: Accessible.Slider
    Keys.onLeftPressed: moved(Math.max(0, value - (steps > 0 ? 1 / steps : 0.05)))
    Keys.onRightPressed: moved(Math.min(1, value + (steps > 0 ? 1 / steps : 0.05)))

    Rectangle {
        id: track
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter }
        height: 4
        radius: 2
        color: Qt.rgba(1, 1, 1, 0.16)

        Rectangle {
            width: Math.max(height, parent.width * slider.shown)
            height: parent.height
            radius: 2
            color: slider.tone
            visible: slider.shown > 0
        }
    }

    Rectangle {
        x: (track.width - width) * slider.shown
        anchors.verticalCenter: parent.verticalCenter
        width: 12
        height: 12
        radius: 6
        color: Theme.text
        scale: area.containsMouse || area.pressed || slider.activeFocus ? 1 : 0
        Behavior on scale { NumberAnimation { duration: 120 } }
    }

    MouseArea {
        id: area

        property real held: 0

        function at(x) {
            const raw = Math.max(0, Math.min(1, (x - 6) / (width - 12)));
            return slider.steps > 0 ? Math.round(raw * slider.steps) / slider.steps : raw;
        }
        function take(x) {
            const next = at(x);
            if (next !== held || !pressed) {
                held = next;
                slider.moved(next);
            }
        }

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPressed: mouse => { held = -1; take(mouse.x); }
        onPositionChanged: mouse => { if (pressed) take(mouse.x); }
        onWheel: wheel => {
            const step = slider.steps > 0 ? 1 / slider.steps : 0.05;
            slider.moved(Math.max(0, Math.min(1, slider.value + (wheel.angleDelta.y > 0 ? step : -step))));
        }
    }
}
