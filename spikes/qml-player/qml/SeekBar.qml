import QtQuick

// The line of the track: a wave as far as it has played (drifting while
// music plays, flat when it does not), a handle, the rest, and the times.
Item {
    id: bar

    property real position: 0
    property real duration: 0
    // Music plays and the bar is seen: the wave drifts.
    property bool live: false
    property color tone: Theme.accent
    signal seek(real seconds)

    readonly property bool held: area.pressed
    readonly property real played: held ? area.fraction : (duration > 0 ? Math.min(1, position / duration) : 0)
    // In whole pixels, so the window is only drawn again when the handle
    // visibly moves (a few times a second), not at every tick of the clock.
    readonly property real shown: width > 6 && !held ? Math.round(played * (width - 6)) / (width - 6) : played

    implicitHeight: 46
    opacity: enabled ? 1 : 0.4

    ShaderEffect {
        id: line

        readonly property real progress: bar.shown
        property real phase: 0
        // (Light: a flat line that never drifts.)
        property real amp: bar.live && !bar.held && !Theme.lite ? 3.2 : 0
        readonly property real thickness: 4
        readonly property real wavelength: 34
        readonly property real gap: 7
        readonly property size size: Qt.size(width, height)
        readonly property color tint: bar.tone
        readonly property color rest: Qt.rgba(1, 1, 1, 0.16)

        anchors { left: parent.left; right: parent.right; top: parent.top }
        height: 26
        fragmentShader: Theme.shader("wave")

        Behavior on amp { enabled: !Theme.lite; NumberAnimation { duration: Theme.fast } }

        // 17 px a second towards the handle.
        UniformAnimator on phase {
            from: 0
            to: Math.PI * 2
            duration: 2000
            loops: Animation.Infinite
            running: bar.live && !Theme.lite
        }

        Rectangle {
            x: 3 + (line.width - 6) * bar.shown - width / 2
            anchors.verticalCenter: parent.verticalCenter
            width: bar.held ? 2 : 4
            height: bar.held ? 24 : 20
            radius: width / 2
            color: bar.tone

            Behavior on width { enabled: Theme.motion; NumberAnimation { duration: 120 } }
            Behavior on height { enabled: Theme.motion; NumberAnimation { duration: 120 } }
        }

        MouseArea {
            id: area

            property real fraction: 0

            function at(x) { return Math.max(0, Math.min(1, (x - 3) / (line.width - 6))); }

            anchors { fill: parent; topMargin: -8; bottomMargin: -6 }
            enabled: bar.duration > 0
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onPressed: mouse => fraction = at(mouse.x)
            onPositionChanged: mouse => { if (pressed) fraction = at(mouse.x); }
            onReleased: bar.seek(fraction * bar.duration)
            onWheel: wheel => bar.seek(Math.max(0, Math.min(bar.duration - 1, bar.position + (wheel.angleDelta.y > 0 ? 5 : -5))))
        }
    }

    Text {
        anchors { left: parent.left; top: line.bottom; topMargin: 1 }
        text: Theme.clock(bar.held ? area.fraction * bar.duration : bar.position)
        color: Theme.textDim
        font.pixelSize: 12
        font.features: { "tnum": 1 }
    }

    Text {
        anchors { right: parent.right; top: line.bottom; topMargin: 1 }
        text: bar.duration > 0 ? Theme.clock(bar.duration) : "–:––"
        color: Theme.textFaint
        font.pixelSize: 12
        font.features: { "tnum": 1 }
    }
}
