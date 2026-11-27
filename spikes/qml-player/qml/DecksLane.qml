import QtQuick

// One deck's track: its scrolling waveform under the fixed playhead, and the
// whole track in a thin strip on the lane's outer side. Everything that
// moves is placed by `DecksController`; this only draws it.
Item {
    id: strip

    required property var decks
    required property var dj
    // Deck B: the strip of the whole track goes below.
    property bool second: false
    property var info: ({})
    property color tint: Theme.accent
    property real playhead: Math.round(width / 2)
    // How much of this deck is heard, 0..1.
    property real level: 0
    // Pixels per second heard, shared by both lanes.
    property real perSecond: 60
    signal zoomed(real by)
    // The user marks "bar1", "drop" or "outro" at the playhead, or takes
    // every mark of this track away.
    signal marked(string what)
    signal unmarked()

    readonly property bool loaded: (info.id || "") !== ""
    readonly property bool heard: info.role === "live" || info.role === "outgoing"
    readonly property real position: second ? decks.positionB : decks.positionA
    readonly property vector4d span: second ? decks.spanB : decks.spanA
    readonly property vector4d marks: second ? decks.marksB : decks.marksA
    readonly property real duration: span.w
    readonly property real stripHeight: height < 120 ? 14 : 18
    // What the user marked by ear; the rest is the analysis's guess.
    readonly property var marksMade: info.marked || []
    readonly property color dropInk: "#ff5a36"
    readonly property color outroInk: "#b9c4d2"

    function has(seconds) {
        return typeof seconds === "number";
    }

    readonly property real rate: {
        const value = second ? decks.rateB : decks.rateA;
        return value > 0.05 ? value : 1;
    }

    function sectionColor(kind) {
        return ({ intro: "#5cccff", build: "#ffd166", drop: "#ff5a36", break: "#b388ff", outro: "#8b98a8" })[kind] || "transparent";
    }

    readonly property color kick: "#ff5a36"
    readonly property color body: "#ffb454"
    readonly property color air: "#eef5ff"

    Image {
        id: pixels
        visible: false
        cache: false
        smooth: false
        mipmap: false
        source: strip.second ? strip.decks.pictureB : strip.decks.pictureA
    }

    // ------------------------------------------------------------ the lane
    ShaderEffect {
        id: scroll

        readonly property var source: pixels
        readonly property real kind: 0
        readonly property real radius: 10
        property real level: strip.level
        readonly property real ready: pixels.status === Image.Ready ? 1 : 0
        readonly property real played: 0
        readonly property size size: Qt.size(width, height)
        readonly property size sheet: Qt.size(1024, Math.max(4, pixels.implicitHeight))
        readonly property vector4d lane: strip.second ? strip.decks.laneB : strip.decks.laneA
        readonly property vector4d beat: strip.second ? strip.decks.beatB : strip.decks.beatA
        readonly property vector4d marks: Qt.vector4d(strip.marks.x, strip.marks.y, strip.marks.z, strip.playhead)
        readonly property color kick: strip.kick
        readonly property color body: strip.body
        readonly property color air: strip.air
        readonly property color tint: strip.tint
        readonly property color other: strip.tint

        x: 0
        y: strip.second ? 0 : strip.stripHeight + 5
        width: strip.width
        height: strip.height - strip.stripHeight - 5
        fragmentShader: Theme.shader("waveform")

        Behavior on level { NumberAnimation { duration: 160 } }

        // Where the track comes in, and where the fade begins.
        component Tag: Rectangle {
            property real at: -1e6
            property string label
            property color ink: Theme.bg
            property bool below: false

            x: Math.round(at)
            y: below ? parent.height - height : 0
            width: word.implicitWidth + 9
            height: 14
            radius: 3
            visible: at > -width && at < parent.width

            Text {
                id: word
                anchors.centerIn: parent
                text: parent.label
                color: parent.ink
                font.pixelSize: 9
                font.weight: Font.Bold
                font.letterSpacing: 0.5
            }
        }

        Tag { at: strip.marks.x; label: "ENTRY"; color: "#5cccff"; below: strip.second }
        Tag {
            below: strip.second
            at: strip.marks.y
            label: strip.info.role === "next" || strip.info.role === "incoming" ? "MIX IN" : "MIX OUT"
            color: strip.tint
            visible: strip.marks.y > -width && strip.marks.y < parent.width && strip.marks.y !== strip.marks.x
        }

        // The first drop and where the outro starts, and bar 1 when it was
        // marked. Marked by ear: a full line and a filled tag. Guessed by
        // the analysis: a faint line and a hollow tag with a question mark.
        component Place: Item {
            property var seconds
            property string label
            property color ink: Theme.text
            property bool sure: false
            // Bar 1 is often where the drop is: its tag goes a row further in.
            property int row: 0
            readonly property real at: strip.has(seconds) ? strip.playhead + (seconds - strip.position) / strip.rate * strip.perSecond : -1e6

            x: Math.round(at)
            width: 1
            height: parent.height
            visible: at > -90 && at < parent.width + 2

            Rectangle {
                x: parent.sure ? -1 : 0
                width: parent.sure ? 2 : 1
                height: parent.height
                color: parent.ink
                opacity: parent.sure ? 0.95 : 0.4
            }
            Rectangle {
                x: 2
                // On the lane's inner side: the outer one has the entry and the mix.
                y: strip.second ? parent.row * 16 : parent.height - height - parent.row * 16
                width: name.implicitWidth + 9
                height: 14
                radius: 3
                color: parent.sure ? parent.ink : Qt.rgba(0.043, 0.047, 0.059, 0.82)
                border.width: parent.sure ? 0 : 1
                border.color: Theme.alpha(parent.ink, 0.7)

                Text {
                    id: name
                    anchors.centerIn: parent
                    text: parent.parent.sure ? parent.parent.label : parent.parent.label + "?"
                    color: parent.parent.sure ? Theme.bg : parent.parent.ink
                    font.pixelSize: 9
                    font.weight: Font.Bold
                    font.letterSpacing: 0.5
                }
            }
        }

        Item {
            anchors.fill: parent
            clip: true

            Place { seconds: strip.info.bar1; label: "BAR 1"; ink: Theme.text; sure: true; row: 1 }
            Place { seconds: strip.info.drop; label: "DROP"; ink: strip.dropInk; sure: strip.marksMade.indexOf("drop") >= 0 }
            Place { seconds: strip.info.outro; label: "OUTRO"; ink: strip.outroInk; sure: strip.marksMade.indexOf("outro") >= 0 }
        }

        // The track's sections: a band and a name, where each one starts.
        Item {
            anchors.fill: parent
            clip: true

            Repeater {
                model: strip.info.sections || []

                Item {
                    required property var modelData
                    readonly property real from: strip.playhead + (modelData.start - strip.position) / strip.rate * strip.perSecond
                    readonly property real to: strip.playhead + (modelData.end - strip.position) / strip.rate * strip.perSecond
                    readonly property color ink: strip.sectionColor(modelData.kind)

                    x: from
                    width: Math.max(1, to - from)
                    height: parent.height
                    visible: modelData.kind !== "groove" && to > 0 && from < strip.width

                    Rectangle {
                        y: strip.second ? parent.height - height : 0
                        width: parent.width
                        height: 3
                        color: parent.ink
                        opacity: 0.8
                    }
                    Rectangle { width: 1; height: parent.height; color: parent.ink; opacity: 0.5 }
                    Text {
                        x: Math.max(5, 5 - parent.from)
                        y: strip.second ? parent.height - height - 22 : 19
                        visible: x + implicitWidth < parent.width
                        text: parent.modelData.kind.toUpperCase()
                        color: parent.ink
                        font.pixelSize: 10
                        font.weight: Font.Bold
                        font.letterSpacing: 0.8
                    }
                }
            }
        }

        // The letter of the deck, and what there is to say about the picture.
        Rectangle {
            x: 8
            y: strip.second ? 8 : parent.height - height - 8
            width: 22
            height: 22
            radius: 6
            color: Theme.alpha(strip.tint, 0.16)
            border.width: 1
            border.color: Theme.alpha(strip.tint, 0.5)

            Text {
                anchors.centerIn: parent
                text: strip.second ? "B" : "A"
                color: strip.tint
                font.pixelSize: 12
                font.weight: Font.Bold
            }
        }

        Rectangle {
            readonly property string say: {
                if (!strip.loaded)
                    return "";
                const wave = strip.info.wave;
                if (wave === "metered")
                    return "Metered connection: the waveform is not downloaded. The beat grid still shows.";
                if (wave === "decoding" || wave === "waiting")
                    return strip.duration > 0 ? "Reading the waveform · " + Math.min(99, Math.round(100 * (strip.info.wave_seconds || 0) / strip.duration)) + " %" : "Reading the waveform";
                if (wave === "no-stream")
                    return "No waveform: this track's stream is not ready";
                if (wave === "too-long")
                    return "No waveform: the track is too long to read";
                if (wave === "failed")
                    return "The waveform could not be read";
                return "";
            }

            x: 38
            y: strip.second ? 8 : parent.height - height - 8
            width: Math.min(note.implicitWidth + 16, parent.width - 46)
            height: 22
            radius: 6
            color: Qt.rgba(0.043, 0.047, 0.059, 0.82)
            border.width: 1
            border.color: Theme.line
            visible: say !== ""

            Text {
                id: note
                anchors { left: parent.left; right: parent.right; margins: 8; verticalCenter: parent.verticalCenter }
                text: parent.say
                elide: Text.ElideRight
                color: strip.info.wave === "metered" ? Theme.accent : Theme.textDim
                font.pixelSize: 11
                font.weight: Font.DemiBold
            }
        }

        Text {
            anchors.centerIn: parent
            visible: !strip.loaded
            text: strip.second ? "Deck B is empty" : "Deck A is empty"
            color: Theme.textFaint
            font.pixelSize: 13
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.NoButton
            onWheel: wheel => strip.zoomed(wheel.angleDelta.y > 0 ? 1.25 : 0.8)
        }

        // Marking by ear: what is at the playhead now is this track's bar 1,
        // its first drop or the start of its outro. Lit: marked.
        component MarkKey: Rectangle {
            id: key

            property string label
            // The key that does the same on the deck that is heard.
            property string letter
            property color ink: Theme.accent
            property bool lit: false
            signal activated()

            width: words.implicitWidth + 14
            height: 22
            radius: 6
            color: lit ? Theme.alpha(ink, press.containsMouse ? 0.3 : 0.2) : (press.containsMouse ? Qt.rgba(0.16, 0.17, 0.2, 0.92) : Qt.rgba(0.043, 0.047, 0.059, 0.82))
            border.width: 1
            border.color: lit ? Theme.alpha(ink, 0.65) : Theme.line

            Accessible.role: Accessible.Button
            Accessible.name: "Mark " + label + " at the playhead"

            Row {
                id: words
                anchors.centerIn: parent
                spacing: 6

                Text {
                    text: key.label
                    color: key.lit ? key.ink : Theme.textDim
                    font.pixelSize: 10
                    font.weight: Font.Bold
                    font.letterSpacing: 0.6
                }
                Text {
                    visible: key.letter !== ""
                    text: key.letter
                    color: Theme.textFaint
                    font.pixelSize: 10
                    font.weight: Font.DemiBold
                }
            }
            MouseArea {
                id: press
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: key.activated()
            }
        }

        Row {
            anchors { right: parent.right; rightMargin: 8 }
            y: strip.second ? 8 : parent.height - height - 8
            spacing: 4
            visible: strip.loaded && strip.width > 420

            MarkKey { label: "BAR 1"; letter: "B"; ink: Theme.text; lit: strip.marksMade.indexOf("bar1") >= 0; onActivated: strip.marked("bar1") }
            MarkKey { label: "DROP"; letter: "F"; ink: strip.dropInk; lit: strip.marksMade.indexOf("drop") >= 0; onActivated: strip.marked("drop") }
            MarkKey { label: "OUTRO"; letter: "O"; ink: strip.outroInk; lit: strip.marksMade.indexOf("outro") >= 0; onActivated: strip.marked("outro") }
            MarkKey { label: "CLEAR"; visible: strip.marksMade.length > 0; onActivated: strip.unmarked() }
        }
    }

    // ----------------------------------------------------- the whole track
    ShaderEffect {
        id: whole

        readonly property var source: pixels
        readonly property real kind: 1
        readonly property real radius: 4
        readonly property real level: 1
        readonly property real ready: pixels.status === Image.Ready ? 1 : 0
        readonly property real played: strip.duration > 0 ? strip.position / strip.duration : 0
        readonly property size size: Qt.size(width, height)
        readonly property size sheet: Qt.size(1024, Math.max(4, pixels.implicitHeight))
        readonly property vector4d lane: Qt.vector4d(0, 0, 0, 0)
        readonly property vector4d beat: Qt.vector4d(0, 0, 0, 0)
        readonly property vector4d marks: Qt.vector4d(0, 0, 0, 0)
        readonly property color kick: strip.kick
        readonly property color body: strip.body
        readonly property color air: strip.air
        readonly property color tint: strip.tint
        readonly property color other: strip.tint

        function at(seconds) {
            return strip.duration > 0 ? Math.max(0, Math.min(1, seconds / strip.duration)) * width : 0;
        }

        x: 0
        y: strip.second ? strip.height - height : 0
        width: strip.width
        height: strip.stripHeight
        fragmentShader: Theme.shader("waveform")
        visible: strip.loaded

        // The track's sections along the whole of it.
        Repeater {
            model: strip.info.sections || []

            Rectangle {
                required property var modelData
                x: whole.at(modelData.start)
                y: strip.second ? parent.height - height : 0
                width: Math.max(1, whole.at(modelData.end) - x - 1)
                height: 2
                color: strip.sectionColor(modelData.kind)
                visible: modelData.kind !== "groove"
            }
        }

        // The fade, the entry, what the lane shows, and where it is.
        Rectangle {
            visible: strip.span.x >= 0 && strip.span.y > strip.span.x
            x: whole.at(strip.span.x)
            width: Math.max(2, whole.at(strip.span.y) - x)
            height: parent.height
            radius: 2
            color: Theme.alpha(strip.tint, 0.3)
        }
        Rectangle {
            visible: strip.span.z > 0
            x: whole.at(strip.span.z) - 1
            width: 2
            height: parent.height
            color: "#5cccff"
        }
        // The drop and the outro: whole when marked, half when guessed.
        Repeater {
            model: [{ at: strip.info.drop, ink: strip.dropInk, sure: strip.marksMade.indexOf("drop") >= 0 },
                    { at: strip.info.outro, ink: strip.outroInk, sure: strip.marksMade.indexOf("outro") >= 0 }]

            Rectangle {
                required property var modelData
                visible: strip.has(modelData.at) && strip.duration > 0
                x: whole.at(visible ? modelData.at : 0) - 1
                y: modelData.sure ? 0 : (strip.second ? 0 : parent.height / 2)
                width: 2
                height: modelData.sure ? parent.height : parent.height / 2
                color: modelData.ink
                opacity: modelData.sure ? 1 : 0.7
            }
        }
        Rectangle {
            x: whole.at(strip.position) - 1
            y: -2
            width: 2
            height: parent.height + 4
            radius: 1
            color: Theme.text
            visible: strip.duration > 0
        }

        MouseArea {
            anchors { fill: parent; topMargin: -4; bottomMargin: -4 }
            enabled: strip.heard && strip.duration > 0
            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
            onClicked: mouse => strip.dj.seek(Math.max(0, Math.min(1, mouse.x / width)) * strip.duration)
        }
    }
}
