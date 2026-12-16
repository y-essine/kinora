import QtQuick

// What plays: the sleeve with its record half out and turning, the title and
// artist, and the line of the track. Everything here has two sides and shows
// `blend` between them, which is what a crossfade looks like.
Column {
    id: stage

    required property var dj
    property real blend: 0
    property color tone: Theme.accent
    property color toneA: Theme.accent
    property color toneB: Theme.accent
    property real artSide: 320
    property bool compact: false
    // Music plays and the window is seen.
    property bool live: false

    readonly property real recordSide: Math.round(artSide * 0.94)
    readonly property real out: Math.round(recordSide * 0.43)

    spacing: compact ? 12 : 22

    Item {
        id: deck
        anchors.horizontalCenter: parent.horizontalCenter
        width: stage.artSide + stage.out
        height: stage.artSide

        Record {
            id: record
            // Half out of its sleeve while it plays, nearly home when it rests.
            x: stage.artSide - width + (stage.dj.playing ? stage.out : Math.round(width * 0.17))
            anchors.verticalCenter: parent.verticalCenter
            width: stage.recordSide
            height: width
            sourceA: stage.dj.coverA
            sourceB: stage.dj.coverB
            blend: stage.blend
            tone: stage.tone
            spinning: stage.live

            Behavior on x { enabled: Theme.motion; NumberAnimation { duration: 520; easing.type: Easing.BezierSpline; easing.bezierCurve: Theme.ease } }
        }

        Shadow {
            x: 0
            still: true
            width: stage.artSide
            height: stage.artSide
            radius: sleeve.radius
            spread: stage.artSide * 0.11
            drop: stage.artSide * 0.045
            color: Qt.rgba(0, 0, 0, 0.62)
        }

        Art {
            id: sleeve
            width: stage.artSide
            height: stage.artSide
            radius: Math.max(10, stage.artSide * 0.045)
            sourceA: stage.dj.coverA
            sourceB: stage.dj.coverB
            blend: stage.blend
            wipe: true
            decode: 720
            still: true
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: stage.dj.togglePlay()
        }

        BeatSync {
            anchors { horizontalCenter: stage.compact ? parent.horizontalCenter : sleeve.horizontalCenter; bottom: parent.bottom; bottomMargin: Math.max(8, stage.artSide * 0.04) }
            dj: stage.dj
            toneOut: stage.blend < 0.5 ? stage.toneA : stage.toneB
            toneIn: stage.blend < 0.5 ? stage.toneB : stage.toneA
            live: stage.live
            compact: stage.artSide < 300
        }
    }

    Item {
        id: words
        anchors.horizontalCenter: parent.horizontalCenter
        width: parent.width
        height: stage.compact ? 50 : 70

        component Side: Column {
            property string title
            property string artist
            property real share: 1

            width: parent.width
            opacity: share
            visible: share > 0.01
            spacing: stage.compact ? 2 : 6

            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: parent.title
                color: Theme.text
                elide: Text.ElideRight
                font.pixelSize: stage.compact ? 21 : 30
                font.weight: Font.ExtraBold
                font.letterSpacing: stage.compact ? -0.3 : -0.6
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: parent.artist
                color: Theme.textDim
                elide: Text.ElideRight
                font.pixelSize: stage.compact ? 14 : 17
            }
        }

        // The outgoing words rise and thin out; the incoming ones come up under them.
        // (Each has the line to itself for most of the way: two titles on top
        // of each other read as neither.)
        function share(t) {
            const u = Math.max(0, Math.min(1, (t - 0.5) / 0.2));
            return u * u * (3 - 2 * u);
        }
        Side { title: stage.dj.titleA; artist: stage.dj.artistA; share: words.share(1 - stage.blend); y: -16 * stage.blend }
        Side { title: stage.dj.titleB; artist: stage.dj.artistB; share: words.share(stage.blend); y: 16 * (1 - stage.blend) }
    }

    SeekBar {
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(parent.width, 680)
        position: stage.dj.position
        duration: stage.dj.duration
        live: stage.live
        tone: stage.tone
        enabled: stage.dj.hasTrack && !stage.dj.mixing
        onSeek: seconds => stage.dj.seek(seconds)
    }
}
