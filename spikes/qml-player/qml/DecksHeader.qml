import QtQuick

// What is on a deck: its cover and names, what it is doing, its tempo (its
// own, and as it is heard), where it is, and how loud.
Item {
    id: header

    required property var decks
    required property var dj
    property bool second: false
    property var info: ({})
    property color tint: Theme.accent
    property bool compact: false

    readonly property bool loaded: (info.id || "") !== ""
    readonly property real position: second ? decks.positionB : decks.positionA
    readonly property real rate: second ? decks.rateB : decks.rateA
    readonly property real gain: second ? decks.gainB : decks.gainA
    readonly property real duration: info.duration || 0
    // The gain on the deck over the master: what the fade alone does.
    readonly property real share: dj.master > 0.0001 ? Math.min(1, gain / dj.master) : 0
    readonly property bool hasBpm: info.bpm > 0
    readonly property real stretch: (rate - 1) * 100

    readonly property string doing: {
        if (!loaded)
            return "EMPTY";
        switch (info.role) {
        case "outgoing":
            return "FADING OUT";
        case "incoming":
            return info.state === "playing" ? "FADING IN" : "WAITING FOR THE BEAT";
        case "next":
            if (info.ready)
                return "READY";
            return info.state === "paused" ? "CUEING" : "LOADING";
        case "live":
            return info.state === "playing" ? "PLAYING" : (info.state === "paused" ? "PAUSED" : (info.state === "loading" ? "LOADING" : info.state === "ended" ? "ENDED" : "STOPPED"));
        }
        return "IDLE";
    }
    readonly property bool lit: info.role === "live" || info.role === "outgoing" || (info.role === "incoming" && info.state === "playing")

    implicitHeight: compact ? 50 : 60

    Art {
        id: cover
        anchors.verticalCenter: parent.verticalCenter
        width: header.compact ? 44 : 54
        height: width
        radius: 8
        decode: 128
        sourceA: header.info.cover || ""
        opacity: header.loaded ? 1 : 0.4
    }

    Column {
        anchors { left: cover.right; leftMargin: 12; right: numbers.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
        spacing: 3

        Row {
            width: parent.width
            spacing: 8

            Rectangle {
                id: chip
                anchors.verticalCenter: parent.verticalCenter
                width: chipText.implicitWidth + 14
                height: 18
                radius: 9
                color: header.lit ? header.tint : Theme.alpha(header.tint, 0.14)
                border.width: header.lit ? 0 : 1
                border.color: Theme.alpha(header.tint, 0.45)

                Text {
                    id: chipText
                    anchors.centerIn: parent
                    text: (header.second ? "B · " : "A · ") + header.doing
                    color: header.lit ? Theme.accentInk : header.tint
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    font.letterSpacing: 0.7
                }
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - chip.width - 8
                elide: Text.ElideRight
                text: header.loaded ? (header.info.artist || "") : ""
                color: Theme.textFaint
                font.pixelSize: 12
            }
        }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: header.loaded ? header.info.title : "Nothing on this deck"
            color: header.loaded ? Theme.text : Theme.textFaint
            font.pixelSize: header.compact ? 15 : 17
            font.weight: Font.DemiBold
        }
    }

    Row {
        id: numbers
        anchors { right: parent.right; verticalCenter: parent.verticalCenter }
        spacing: header.compact ? 12 : 22

        // The tempo: as it is heard, large; the track's own and the stretch under it.
        Column {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 1

            Row {
                anchors.right: parent.right
                spacing: 4

                Text {
                    anchors.baseline: unit.baseline
                    text: header.hasBpm ? (header.info.bpm * header.rate).toFixed(1) : "–"
                    color: header.hasBpm && header.info.usable ? Theme.text : Theme.textFaint
                    font.pixelSize: header.compact ? 20 : 24
                    font.weight: Font.Bold
                    font.features: { "tnum": 1 }
                }
                Text {
                    id: unit
                    text: "BPM"
                    color: Theme.textFaint
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    font.letterSpacing: 0.6
                }
            }
            Text {
                anchors.right: parent.right
                color: Math.abs(header.stretch) >= 0.05 ? header.tint : Theme.textFaint
                font.pixelSize: 11
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
                text: {
                    if (!header.loaded)
                        return "";
                    if (!header.hasBpm)
                        return header.info.beats_pending ? "reading the beats" : "no beat grid yet";
                    const from = header.info.grid_from === "waveform" ? "read here" : (header.info.usable ? "" : "no clear beat");
                    if (Math.abs(header.stretch) < 0.05)
                        return from !== "" ? from : "own tempo";
                    const by = (header.stretch > 0 ? "+" : "−") + Math.abs(header.stretch).toFixed(1) + " %";
                    return header.info.bpm.toFixed(1) + " " + by;
                }
            }
        }

        // Where it is, and what is left.
        Column {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 1

            Text {
                anchors.right: parent.right
                text: header.loaded ? Theme.clock(header.position) : "–:––"
                color: Theme.text
                font.pixelSize: header.compact ? 16 : 18
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
            }
            Text {
                anchors.right: parent.right
                text: header.loaded && header.duration > 0 ? "−" + Theme.clock(Math.max(0, header.duration - header.position) / Math.max(0.05, header.rate)) : ""
                color: Theme.textFaint
                font.pixelSize: 11
                font.features: { "tnum": 1 }
            }
        }

        // How loud the fade has it: the gain on the deck over the master.
        Column {
            anchors.verticalCenter: parent.verticalCenter
            spacing: 5

            Text {
                anchors.right: parent.right
                text: !header.loaded ? "" : (header.share <= 0.0005 ? "−∞ dB" : (header.share >= 0.9995 ? "0.0 dB" : "−" + Math.abs(20 * Math.log(header.share) / Math.LN10).toFixed(1) + " dB"))
                color: header.share > 0.0005 ? Theme.textDim : Theme.textFaint
                font.pixelSize: 11
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
            }
            Rectangle {
                width: header.compact ? 46 : 64
                height: 5
                radius: 2.5
                color: Qt.rgba(1, 1, 1, 0.12)

                Rectangle {
                    width: Math.max(header.share > 0.0005 ? height : 0, parent.width * header.share)
                    height: parent.height
                    radius: 2.5
                    color: header.tint
                }
            }
            Text {
                anchors.right: parent.right
                text: "GAIN"
                color: Theme.textFaint
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.8
            }
        }
    }
}
