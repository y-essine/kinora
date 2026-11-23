import QtQuick
import QtQuick.Shapes

// Between the lanes: the two decks' beats facing each other, how far apart
// they are in milliseconds, what the DJ makes of the two tempos, the
// crossfader where the real gains have it, and the fade's two curves.
Item {
    id: mix

    required property var decks
    required property var dj
    property var status: ({})
    property color toneA: Theme.accent
    property color toneB: "#5cccff"
    property real playhead: width / 2
    property bool compact: false

    readonly property var sync: status.sync || ({ kind: "none" })
    readonly property int into: status.into === undefined || status.into === null ? -1 : status.into
    readonly property int from: status.from === undefined || status.from === null ? -1 : status.from
    readonly property string inName: into === 1 ? "B" : "A"
    readonly property string outName: from === 1 ? "B" : "A"
    readonly property color toneIn: into === 1 ? toneB : toneA
    readonly property color toneOut: from === 1 ? toneB : toneA
    readonly property bool fading: status.phase === "mixing"
    readonly property bool matched: sync.kind === "matched"
    // The distance the engine reads between the beats: positive, the incoming ones come early.
    readonly property bool reading: decks.hasError
    readonly property real miss: decks.errorMs
    readonly property real fadeSeconds: status.fade || 0

    function percent(share) {
        const p = share * 100;
        return (p >= 0.05 ? "+" : (p <= -0.05 ? "−" : "±")) + Math.abs(p).toFixed(1) + " %";
    }
    function bpm(value) {
        return value > 0 ? value.toFixed(1) : "–";
    }

    // What the DJ makes of the two tempos, in plain words.
    readonly property string verdict: {
        switch (sync.kind) {
        case "matched":
            if (sync.forecast)
                return "Will match";
            return status.held ? "Matched: waiting for the beat" : "Beats matched";
        case "too-far": return "Too far apart";
        case "out-of-range": return "Tempo out of range";
        case "no-beat-in": return "No clear beat in " + inName;
        case "no-beat-out": return "No clear beat in " + outName;
        case "off": return "Match Beats is off";
        case "cut": return "Cut, no crossfade";
        case "pending": return fading || status.held ? "Waiting for the beats" : "Reading the beats";
        case "late": return "The beats came too late";
        case "out-gone": return outName + " ended first";
        }
        return from < 0 ? "Nothing is playing" : "No next track yet";
    }
    readonly property string detail: {
        const out = status.bpm_out, inc = status.bpm_in;
        switch (sync.kind) {
        case "matched": {
            const times = sync.multiple === 2 ? ", counted double" : (sync.multiple === 0.5 ? ", counted at half" : "");
            return inName + " " + (sync.forecast ? "will play " : "plays ") + percent(sync.rate - 1) + ": " + bpm(inc) + " to " + bpm(out) + " BPM" + times;
        }
        case "too-far":
            return bpm(out) + " and " + bpm(inc) + " BPM are " + Math.abs(sync.stretch * 100).toFixed(0) + " % apart; up to " + Math.round((status.max_stretch || 0.08) * 100) + " % is stretched. Plain crossfade.";
        case "out-of-range":
            return bpm(sync.bpm) + " BPM cannot be matched. Plain crossfade.";
        case "no-beat-in":
        case "no-beat-out":
            return "Nothing steady to line up. Plain crossfade.";
        case "off":
            return "Plain crossfade, each track at its own tempo.";
        case "cut":
            return inName + " starts when " + outName + " ends.";
        case "pending":
            return fading || status.held ? "" : (inc > 0 ? outName + "'s last bars are read shortly before the mix." : "");
        case "late":
        case "out-gone":
            return "Plain crossfade.";
        }
        return "";
    }
    readonly property color verdictTone: matched ? "#57db9f" : (sync.kind === "pending" || sync.kind === "none" ? Theme.textDim : Theme.accent)

    // ------------------------------------------------ the beats, facing
    ShaderEffect {
        id: facing

        readonly property real kind: 2
        readonly property real radius: 5
        readonly property real level: 1
        readonly property real ready: 0
        readonly property real played: 0
        readonly property size size: Qt.size(width, height)
        readonly property size sheet: Qt.size(1024, 4)
        readonly property vector4d lane: Qt.vector4d(mix.decks.beatA.x, mix.decks.beatA.y, mix.decks.laneA.w > 0 ? 1 : 0, 0)
        readonly property vector4d beat: Qt.vector4d(mix.decks.beatB.x, mix.decks.beatB.y, mix.decks.laneB.w > 0 ? 1 : 0, 0)
        readonly property vector4d marks: Qt.vector4d(0, 0, 0, mix.playhead)
        readonly property color kick: mix.toneA
        readonly property color body: mix.toneA
        readonly property color air: mix.toneA
        readonly property color tint: mix.toneA
        readonly property color other: mix.toneB

        width: parent.width
        height: 26
        fragmentShader: Theme.shader("waveform")
    }

    // ------------------------------------------------- the three readouts
    Item {
        id: panel
        anchors { left: parent.left; right: parent.right; top: facing.bottom; topMargin: 8; bottom: parent.bottom }

        readonly property real side: mix.compact ? Math.round((width - 12) / 2) : Math.round(Math.min(360, width * 0.27))

        // ---- how far apart the beats are ----
        Item {
            id: meter

            readonly property real range: 60
            readonly property real reach: width / 2 - 12
            function at(ms) { return width / 2 - Math.max(-1, Math.min(1, ms / range)) * reach; }

            x: mix.compact ? 0 : panel.side + 16
            y: 0
            width: mix.compact ? panel.width : panel.width - (panel.side + 16) * 2
            height: mix.compact ? 50 : panel.height

            Text {
                id: readout
                anchors.horizontalCenter: parent.horizontalCenter
                y: 0
                text: mix.reading ? (Math.abs(mix.miss) < 0.5 ? "0 ms" : (mix.miss > 0 ? "+" : "−") + Math.abs(mix.miss).toFixed(0) + " ms") : "– ms"
                color: mix.reading ? (Math.abs(mix.miss) <= 12 ? "#57db9f" : (Math.abs(mix.miss) <= 30 ? Theme.accent : Theme.danger)) : Theme.textFaint
                font.pixelSize: mix.compact ? 18 : 24
                font.weight: Font.Bold
                font.features: { "tnum": 1 }
            }
            Text {
                anchors { left: readout.right; leftMargin: 8; baseline: readout.baseline }
                visible: meter.width > 300
                text: !mix.reading ? "" : (Math.abs(mix.miss) < 3 ? "on the beat" : mix.inName + (mix.miss > 0 ? " is early" : " is late"))
                color: Theme.textDim
                font.pixelSize: 12
            }

            Item {
                id: ruler
                anchors { left: parent.left; right: parent.right; top: readout.bottom; topMargin: 4 }
                height: 20

                // Within 12 ms the DJ leaves the beats alone.
                Rectangle {
                    x: meter.at(12)
                    width: meter.at(-12) - x
                    y: 4
                    height: 12
                    radius: 3
                    color: Qt.rgba(0.34, 0.86, 0.62, 0.16)
                }
                Rectangle { anchors.verticalCenter: parent.verticalCenter; x: 12; width: parent.width - 24; height: 2; radius: 1; color: Qt.rgba(1, 1, 1, 0.14) }
                Repeater {
                    model: [-60, -40, -20, 0, 20, 40, 60]
                    Rectangle {
                        required property int modelData
                        x: Math.round(meter.at(modelData)) - (modelData === 0 ? 1 : 0)
                        y: modelData === 0 ? 1 : 6
                        width: modelData === 0 ? 2 : 1
                        height: modelData === 0 ? 18 : 8
                        color: Qt.rgba(1, 1, 1, modelData === 0 ? 0.5 : 0.22)
                    }
                }
                Rectangle {
                    id: needle
                    x: meter.at(mix.reading ? mix.miss : 0) - width / 2
                    anchors.verticalCenter: parent.verticalCenter
                    width: 8
                    height: 18
                    radius: 4
                    color: readout.color
                    visible: mix.reading
                    Behavior on x { SmoothedAnimation { velocity: 400; duration: 90 } }
                }
            }
            Text {
                anchors { left: parent.left; leftMargin: 12; top: ruler.bottom; topMargin: 1 }
                visible: !mix.compact
                text: "EARLY  +60"
                color: Theme.textFaint
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.6
            }
            Text {
                anchors { right: parent.right; rightMargin: 12; top: ruler.bottom; topMargin: 1 }
                visible: !mix.compact
                text: "−60  LATE"
                color: Theme.textFaint
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.6
            }
            Text {
                anchors { horizontalCenter: parent.horizontalCenter; top: ruler.bottom; topMargin: 1 }
                visible: !mix.compact
                text: "BEATS APART"
                color: Theme.textFaint
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.6
            }
        }

        // ---- the crossfader and the curves ----
        Item {
            id: fader

            readonly property real knob: Math.max(0, Math.min(1, mix.decks.fader))
            // The fade runs from the deck that plays to the other one.
            readonly property bool reversed: mix.from === 1

            x: 0
            y: mix.compact ? meter.height + 6 : 0
            width: panel.side
            height: parent.height - y

            Text { id: letterA; x: 0; y: 1; text: "A"; color: mix.toneA; font.pixelSize: 13; font.weight: Font.Bold }
            Text { id: letterB; anchors.right: parent.right; y: 1; text: "B"; color: mix.toneB; font.pixelSize: 13; font.weight: Font.Bold }
            Item {
                id: rail
                anchors { left: letterA.right; leftMargin: 8; right: letterB.left; rightMargin: 8 }
                y: 0
                height: 20

                Rectangle { anchors.verticalCenter: parent.verticalCenter; width: parent.width; height: 4; radius: 2; color: Qt.rgba(1, 1, 1, 0.14) }
                Rectangle {
                    x: (rail.width - width) * fader.knob
                    anchors.verticalCenter: parent.verticalCenter
                    width: 14
                    height: 20
                    radius: 4
                    color: Theme.blend(mix.toneA, mix.toneB, fader.knob)
                    border.width: 1
                    border.color: Qt.rgba(0, 0, 0, 0.35)
                }
            }

            // Equal power: the outgoing gain falls as a cosine, the incoming one rises as a sine.
            Item {
                id: curves
                anchors { left: parent.left; right: parent.right; top: rail.bottom; topMargin: 8; bottom: parent.bottom; bottomMargin: 14 }
                visible: height >= 16

                readonly property real done: mix.fading ? Math.max(0, Math.min(1, mix.decks.mix)) : 0
                function points(rising) {
                    const out = [];
                    for (let step = 0; step <= 32; ++step) {
                        const p = step / 32;
                        const gain = rising ? Math.sin(p * Math.PI / 2) : Math.cos(p * Math.PI / 2);
                        out.push(Qt.point(p * width, (1 - gain) * (height - 2) + 1));
                    }
                    return out;
                }

                Rectangle { width: parent.width; height: parent.height; radius: 4; color: Qt.rgba(1, 1, 1, 0.035) }
                Shape {
                    anchors.fill: parent
                    preferredRendererType: Shape.CurveRenderer
                    ShapePath {
                        strokeWidth: 2
                        strokeColor: mix.from < 0 ? Theme.textFaint : mix.toneOut
                        fillColor: "transparent"
                        capStyle: ShapePath.RoundCap
                        PathPolyline { path: curves.points(false) }
                    }
                    ShapePath {
                        strokeWidth: 2
                        strokeColor: mix.into < 0 ? Theme.textFaint : mix.toneIn
                        fillColor: "transparent"
                        capStyle: ShapePath.RoundCap
                        PathPolyline { path: curves.points(true) }
                    }
                }
                Rectangle {
                    visible: mix.fading
                    x: Math.round(curves.done * curves.width)
                    width: 1
                    height: parent.height
                    color: Qt.rgba(1, 1, 1, 0.6)
                }
                Rectangle {
                    visible: mix.fading
                    x: curves.done * curves.width - 4
                    y: (1 - Math.cos(curves.done * Math.PI / 2)) * (curves.height - 2) + 1 - 4
                    width: 8; height: 8; radius: 4
                    color: mix.toneOut
                }
                Rectangle {
                    visible: mix.fading
                    x: curves.done * curves.width - 4
                    y: (1 - Math.sin(curves.done * Math.PI / 2)) * (curves.height - 2) + 1 - 4
                    width: 8; height: 8; radius: 4
                    color: mix.toneIn
                }
            }
            Text {
                anchors { left: parent.left; bottom: parent.bottom }
                visible: curves.visible
                text: mix.from < 0 ? "" : mix.outName + " OUT"
                color: mix.toneOut
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.6
            }
            Text {
                anchors { right: parent.right; bottom: parent.bottom }
                visible: curves.visible
                text: mix.into < 0 ? "" : mix.inName + " IN"
                color: mix.toneIn
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.6
            }
            Text {
                anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom }
                visible: curves.visible
                text: mix.fading ? (mix.decks.mix * mix.fadeSeconds).toFixed(1) + " / " + mix.fadeSeconds.toFixed(1) + " s"
                                 : (mix.fadeSeconds > 0 ? mix.fadeSeconds.toFixed(0) + " s fade" : "")
                color: Theme.textFaint
                font.pixelSize: 9
                font.weight: Font.Bold
                font.features: { "tnum": 1 }
            }
        }

        // ---- what the DJ makes of it, and when ----
        Column {
            x: parent.width - panel.side
            y: mix.compact ? meter.height + 6 : 0
            width: panel.side
            spacing: 3

            Text {
                width: parent.width
                horizontalAlignment: Text.AlignRight
                font.pixelSize: 10
                font.weight: Font.Bold
                font.letterSpacing: 0.9
                font.features: { "tnum": 1 }
                color: mix.fading ? Theme.accent : Theme.textFaint
                text: {
                    if (mix.fading)
                        return "MIXING INTO " + mix.inName;
                    if (mix.status.held)
                        return mix.inName + " COMES IN ON THE NEXT BEAT";
                    if (mix.decks.untilMix >= 0)
                        return "NEXT MIX IN " + Theme.clock(mix.decks.untilMix);
                    return mix.status.phase === "paused" ? "PAUSED" : "NO MIX PLANNED";
                }
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignRight
                elide: Text.ElideLeft
                text: mix.verdict
                color: mix.verdictTone
                font.pixelSize: mix.compact ? 15 : 17
                font.weight: Font.Bold
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignRight
                wrapMode: Text.WordWrap
                maximumLineCount: 3
                elide: Text.ElideRight
                text: mix.detail
                color: Theme.textDim
                font.pixelSize: 12
                font.features: { "tnum": 1 }
            }
        }
    }
}
