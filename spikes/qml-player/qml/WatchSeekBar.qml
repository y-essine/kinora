import QtQuick

// The line of the video: its chapters as pieces with their names, what is
// loaded ahead, what was played. The pointer on it says the time and the
// chapter there; a drag follows the picture and lands exactly on release.
Item {
    id: bar

    property real position: 0
    property real duration: 0
    // Seconds loaded ahead of the position.
    property real ahead: 0
    // { name, start } each, in order; none for a video without chapters.
    property var chapters: []
    // The parts that are not the video (SponsorBlock): { start, end, category } each, tinted on the line.
    property var segments: []
    property color tone: Theme.accent

    function tint(category) {
        return ({ sponsor: "#00d400", selfpromo: "#ffe100", interaction: "#cc5cff", intro: "#00e5ff", outro: "#3d6bff", preview: "#2aa8e8" })[category] || "#00d400";
    }
    // The hand moves along it: to the nearest keyframe, fast.
    signal scrub(real seconds)
    // Let go: exactly there.
    signal seek(real seconds)

    readonly property bool held: area.pressed
    readonly property bool hot: area.containsMouse || area.pressed
    readonly property real at: held ? area.fraction : (duration > 0 ? Math.max(0, Math.min(1, position / duration)) : 0)
    // The pieces: one for a video without chapters.
    readonly property var pieces: {
        if (duration <= 0 || chapters.length < 2)
            return [{ name: "", from: 0, to: 1 }];
        const list = [];
        for (let i = 0; i < chapters.length; i++) {
            const from = Math.min(1, chapters[i].start / duration);
            const to = i + 1 < chapters.length ? Math.min(1, chapters[i + 1].start / duration) : 1;
            if (to > from)
                list.push({ name: chapters[i].name, from: from, to: to });
        }
        return list.length > 0 ? list : [{ name: "", from: 0, to: 1 }];
    }

    function chapterAt(fraction) {
        for (let i = pieces.length - 1; i >= 0; i--) {
            if (fraction >= pieces[i].from)
                return pieces[i].name;
        }
        return "";
    }

    implicitHeight: 20
    opacity: enabled ? 1 : 0.5

    Item {
        id: track
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter }
        height: bar.hot ? 6 : 4
        Behavior on height { enabled: Theme.motion; NumberAnimation { duration: 100; easing.type: Easing.OutCubic } }

        Repeater {
            model: bar.pieces
            delegate: Item {
                id: piece
                required property var modelData
                // (Two pixels between chapters.)
                readonly property real gap: bar.pieces.length > 1 && modelData.to < 1 ? 2 : 0
                x: Math.round(track.width * modelData.from)
                width: Math.max(1, Math.round(track.width * modelData.to) - x - gap)
                height: track.height
                readonly property real span: modelData.to - modelData.from
                function part(fraction) {
                    return span > 0 ? Math.max(0, Math.min(1, (fraction - modelData.from) / span)) : 0;
                }

                Rectangle { anchors.fill: parent; radius: height / 2; color: Qt.rgba(1, 1, 1, 0.22) }
                // Loaded ahead.
                Rectangle {
                    width: parent.width * piece.part(bar.duration > 0 ? (bar.position + bar.ahead) / bar.duration : 0)
                    height: parent.height
                    radius: height / 2
                    color: Qt.rgba(1, 1, 1, 0.3)
                    visible: width > 0 && !bar.held
                }
                // Where the pointer is.
                Rectangle {
                    width: parent.width * piece.part(area.hover)
                    height: parent.height
                    radius: height / 2
                    color: Qt.rgba(1, 1, 1, 0.28)
                    visible: width > 0 && area.containsMouse && !bar.held
                }
                Rectangle {
                    width: parent.width * piece.part(bar.at)
                    height: parent.height
                    radius: height / 2
                    color: bar.tone
                    visible: width > 0
                }
            }
        }

        // The parts that are not the video, over what was played too.
        Repeater {
            model: bar.duration > 0 ? bar.segments : []
            delegate: Rectangle {
                required property var modelData
                x: Math.round(track.width * Math.max(0, Math.min(1, modelData.start / bar.duration)))
                width: Math.max(3, Math.round(track.width * Math.max(0, Math.min(1, modelData.end / bar.duration))) - x)
                height: track.height
                radius: height / 2
                color: bar.tint(modelData.category)
                opacity: 0.85
            }
        }

        Rectangle {
            x: Math.round(track.width * bar.at - width / 2)
            anchors.verticalCenter: parent.verticalCenter
            width: bar.hot ? 14 : 0
            height: width
            radius: width / 2
            color: bar.tone
            Behavior on width { enabled: Theme.motion; NumberAnimation { duration: 100; easing.type: Easing.OutCubic } }
        }
    }

    // The time under the pointer, and the chapter it is in.
    Rectangle {
        id: tip
        readonly property string chapter: {
            const at = (bar.held ? area.fraction : area.hover) * bar.duration;
            for (const s of bar.segments) {
                if (at >= s.start && at < s.end)
                    return ({ sponsor: "Sponsor", selfpromo: "Self-promotion", interaction: "Reminder", intro: "Intro", outro: "Outro", preview: "Preview" })[s.category] || "";
            }
            return bar.chapterAt(bar.held ? area.fraction : area.hover);
        }
        visible: bar.hot && bar.duration > 0
        x: Math.max(0, Math.min(bar.width - width, track.width * (bar.held ? area.fraction : area.hover) - width / 2))
        anchors { bottom: track.top; bottomMargin: 12 }
        width: Math.max(tipTime.implicitWidth, tipName.visible ? Math.min(260, tipName.implicitWidth) : 0) + 20
        height: tipName.visible ? 46 : 28
        radius: 9
        color: Qt.rgba(0.05, 0.05, 0.07, 0.92)
        border.width: 1
        border.color: Theme.line

        Column {
            anchors.centerIn: parent
            spacing: 1
            Text {
                id: tipName
                anchors.horizontalCenter: parent.horizontalCenter
                visible: tip.chapter.length > 0
                width: Math.min(260, implicitWidth)
                elide: Text.ElideRight
                text: tip.chapter
                color: Theme.text
                font.pixelSize: 12
                font.weight: Font.DemiBold
            }
            Text {
                id: tipTime
                anchors.horizontalCenter: parent.horizontalCenter
                text: Theme.clock((bar.held ? area.fraction : area.hover) * bar.duration)
                color: tipName.visible ? Theme.textDim : Theme.text
                font.pixelSize: 12
                font.weight: Font.DemiBold
                font.features: { "tnum": 1 }
            }
        }
    }

    MouseArea {
        id: area

        property real fraction: 0
        property real hover: 0

        function at(x) { return Math.max(0, Math.min(1, x / Math.max(1, bar.width))); }

        anchors { fill: parent; topMargin: -6; bottomMargin: -4 }
        enabled: bar.duration > 0
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPressed: mouse => { fraction = at(mouse.x); bar.scrub(fraction * bar.duration); }
        onPositionChanged: mouse => {
            hover = at(mouse.x);
            if (pressed) {
                fraction = hover;
                follow.restart();
            }
        }
        onReleased: { follow.stop(); bar.seek(fraction * bar.duration); }
    }

    // The picture follows a drag a few times a second, not every pixel.
    Timer { id: follow; interval: 90; onTriggered: bar.scrub(area.fraction * bar.duration) }
}
