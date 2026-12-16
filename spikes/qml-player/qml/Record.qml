import QtQuick

// The record: its label is the artwork and turns while music plays (a calm
// turn every five seconds). The grooves and the light on them stay put, as
// they do on a real one, so a turning record costs one small transform.
Item {
    id: record

    property string sourceA
    property string sourceB
    property real blend: 0
    property color tone: Theme.accent
    // Turn: music plays and someone can see it. (Light: it never turns.)
    property bool spinning: false
    readonly property bool turning: spinning && !Theme.lite

    readonly property real labelPart: 0.4

    onTurningChanged: {
        ramp.stop();
        coast.stop();
        if (turning) {
            ramp.to = coaster.rotation + 18;
            ramp.start();
        } else {
            spin.pause();
            coast.to = coaster.rotation + 18;
            coast.start();
        }
    }

    Shadow {
        anchors.fill: parent
        still: true
        radius: width / 2
        spread: record.width * 0.07
        drop: record.width * 0.025
        color: Qt.rgba(0, 0, 0, 0.6)
    }

    ShaderEffect {
        readonly property real label: record.labelPart
        readonly property real sheen: 1
        readonly property size size: Qt.size(width, height)
        readonly property color tint: record.tone

        anchors.fill: parent
        fragmentShader: Theme.shader("vinyl")
        // Light: the grooves are drawn once and kept.
        layer.enabled: Theme.lite
    }

    // Slowing down and getting up to speed take half a second; in between
    // the turn itself runs on the render thread.
    Item {
        id: coaster
        anchors.centerIn: parent
        width: record.width * record.labelPart
        height: width

        NumberAnimation { id: ramp; target: coaster; property: "rotation"; duration: 500; easing.type: Easing.InQuad
            onFinished: if (record.turning) { if (spin.paused) spin.resume(); else if (!spin.running) spin.start(); }
        }
        NumberAnimation { id: coast; target: coaster; property: "rotation"; duration: 500; easing.type: Easing.OutQuad }

        Item {
            id: turning
            anchors.fill: parent

            RotationAnimator {
                id: spin
                target: turning
                from: 0
                to: 360
                duration: 5000
                loops: Animation.Infinite
            }

            Art {
                anchors.fill: parent
                sourceA: record.sourceA
                sourceB: record.sourceB
                blend: record.blend
                radius: width / 2
                decode: 256
                still: true
                empty: Theme.surface3
            }
        }
    }

    // The spindle.
    Rectangle {
        anchors.centerIn: parent
        width: Math.max(6, record.width * 0.028)
        height: width
        radius: width / 2
        color: "#0b0c0f"
        border.color: Qt.rgba(1, 1, 1, 0.25)
        border.width: 1
    }
}
