import QtQuick

// What the DJ does with the two tempos during a mix: both, how much the
// incoming track is stretched, and how close the beats are right now.
Rectangle {
    id: badge

    required property var dj
    property color toneOut: Theme.accent
    property color toneIn: Theme.accent
    property bool live: false
    property bool compact: false

    readonly property bool wanted: dj.mixing && dj.hasBeat
    readonly property real miss: dj.beatErrorMs

    implicitWidth: row.implicitWidth + 28
    implicitHeight: 36
    radius: height / 2
    color: Qt.rgba(0.043, 0.047, 0.059, 0.86)
    border.width: 1
    border.color: Theme.line
    opacity: wanted ? 1 : 0
    visible: opacity > 0
    scale: wanted || !Theme.motion ? 1 : 0.94

    Behavior on opacity { NumberAnimation { duration: Theme.slow } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: Theme.slow; easing.type: Easing.OutCubic } }

    component Tempo: Row {
        id: tempo

        property real bpm: 0
        property color tone: Theme.accent
        spacing: 6

        // Beats at the track's own tempo, and only while it is heard.
        Rectangle {
            id: dot
            anchors.verticalCenter: parent.verticalCenter
            width: 8
            height: 8
            radius: 4
            color: tempo.tone

            SequentialAnimation on opacity {
                // (Light: a steady dot.)
                running: badge.wanted && badge.live && tempo.bpm > 0 && !Theme.lite
                onRunningChanged: if (!running) dot.opacity = 1
                loops: Animation.Infinite
                NumberAnimation { from: 1; to: 0.25; duration: Math.max(120, 60000 / Math.max(40, tempo.bpm) * 0.8); easing.type: Easing.OutCubic }
                NumberAnimation { from: 0.25; to: 1; duration: Math.max(30, 60000 / Math.max(40, tempo.bpm) * 0.2) }
            }
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: tempo.bpm > 0 ? Math.round(tempo.bpm) : "–"
            color: Theme.text
            font.pixelSize: 14
            font.weight: Font.Bold
            font.features: { "tnum": 1 }
        }
    }

    Row {
        id: row
        anchors.centerIn: parent
        spacing: 10

        Tempo { anchors.verticalCenter: parent.verticalCenter; bpm: badge.dj.bpmOut; tone: badge.toneOut }

        // How far apart the beats are: the dot sits in the middle when they land together.
        Item {
            anchors.verticalCenter: parent.verticalCenter
            width: badge.compact ? 44 : 64
            height: 12

            Rectangle { anchors.centerIn: parent; width: parent.width; height: 2; radius: 1; color: Qt.rgba(1, 1, 1, 0.16) }
            Rectangle { anchors.centerIn: parent; width: 2; height: 10; radius: 1; color: Qt.rgba(1, 1, 1, 0.3) }
            Rectangle {
                readonly property real off: badge.dj.beatMatched && badge.miss >= 0 ? Math.min(1, badge.miss / 40) : 1
                x: (parent.width - width) / 2 + off * (parent.width - width) / 2
                anchors.verticalCenter: parent.verticalCenter
                width: 8
                height: 8
                radius: 4
                color: badge.dj.beatMatched ? Theme.blend(badge.toneOut, badge.toneIn, badge.dj.mix) : Theme.textFaint
                Behavior on x { enabled: Theme.motion; NumberAnimation { duration: 120 } }
            }
        }

        Tempo { anchors.verticalCenter: parent.verticalCenter; bpm: badge.dj.bpmIn; tone: badge.toneIn }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: "BPM"
            color: Theme.textFaint
            font.pixelSize: 11
            font.weight: Font.Bold
            font.letterSpacing: 0.6
        }

        Rectangle { anchors.verticalCenter: parent.verticalCenter; width: 1; height: 14; color: Theme.line }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            color: badge.dj.beatMatched ? Theme.text : Theme.textDim
            font.pixelSize: 12
            font.weight: Font.DemiBold
            font.features: { "tnum": 1 }
            text: {
                if (!badge.dj.beatMatched)
                    return badge.dj.matchBeats ? "Too far apart: plain fade" : "Plain fade";
                const stretch = badge.dj.stretchPercent;
                const sign = stretch >= 0.05 ? "+" : (stretch <= -0.05 ? "−" : "±");
                const by = sign + Math.abs(stretch).toFixed(1) + " %";
                if (badge.compact)
                    return "Matched " + by;
                return "On the beat · " + by + (badge.miss >= 0 ? " · " + Math.round(badge.miss) + " ms" : "");
            }
        }
    }
}
