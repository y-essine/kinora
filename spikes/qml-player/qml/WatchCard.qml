import QtQuick
import QtQuick.Shapes

// A video as Watch mode lists it: its picture with its length in the corner
// and, along the bottom edge, how much of it was watched; its title, who
// made it, how often it was seen and when it came out. A click plays it;
// with Ctrl, or with the middle button, it opens in a new tab; the right
// button has its menu. With the pointer on it, "Open in new tab" and "Play
// next" appear on the picture.
Item {
    id: card

    // The WatchView it acts through, and the video: see `WatchView.norm`.
    required property var view
    required property var video
    property real side: 280
    // Shown without who made it (a channel's own page).
    property bool bare: false
    // Has a cross that takes it off its list (Continue watching, History).
    property bool removable: false
    signal activated()
    signal removed()

    readonly property real pictureHeight: Math.round(side * 9 / 16)
    readonly property real seen: view.progress[video.vid] || 0
    readonly property bool current: view.current !== null && view.current.vid === video.vid
    readonly property bool hot: hover.hovered || activeFocus
    // Saved to this computer, or on its way: "queued", "downloading", "done", "failed"; "" when not.
    readonly property var saved: view.offline[video.vid]
    readonly property string savedState: saved ? saved.state : ""
    // Its last line says where its download stands (the list of saved videos).
    property bool savedLine: false
    // (DeArrow's title, when that is on and there is one.)
    readonly property string shownTitle: view.titleOf(video)

    // The card shows: its DeArrow title is asked for, once (never while that is off).
    Component.onCompleted: if (view.dearrow) view.controller.wantTitle(video.vid)
    Connections {
        target: card.view
        function onDearrowChanged() { if (card.view.dearrow) card.view.controller.wantTitle(card.video.vid); }
    }

    // A plain copy: the list may let go of its row while the video plays.
    function pick() {
        return { vid: video.vid, title: video.title, channel: video.channel, channelId: video.channelId, thumb: video.thumb, seconds: video.seconds,
                 views: video.views, age: video.age, live: video.live };
    }

    // A click on it: plays it; in a new tab with Ctrl or the middle button; its menu with the right one.
    function clicked(mouse, from) {
        if (mouse.button === Qt.RightButton)
            view.menuFor(from, mouse.x, mouse.y, pick());
        else if (mouse.button === Qt.MiddleButton || (mouse.modifiers & Qt.ControlModifier))
            view.openInTab(pick());
        else
            activated();
    }

    width: side
    height: pictureHeight + 10 + 40 + 4 + (bare ? 0 : 18) + 18
    activeFocusOnTab: true

    Accessible.role: Accessible.Button
    Accessible.name: shownTitle + ", " + video.channel + (savedState === "done" ? ", saved offline" : "")
    Keys.onReturnPressed: activated()
    Keys.onSpacePressed: activated()

    HoverHandler { id: hover }
    // The pointer rests on it (or the keys are on it): its streams are looked
    // up ahead, so a click plays at once. Only this one, and only once.
    Timer {
        interval: 250
        running: (hover.hovered || card.activeFocus) && !card.video.live
        onTriggered: card.view.controller.warm(card.video.vid)
    }

    Rectangle {
        id: frame
        width: card.side
        height: card.pictureHeight
        radius: 12
        color: Theme.surface2

        LibraryIcon {
            anchors.centerIn: parent
            visible: !picture.ready
            name: "watch"
            size: 34
            color: Theme.textFaint
        }
        Art {
            id: picture
            anchors.fill: parent
            radius: 12
            sourceA: card.video.thumb
            decode: 480
            empty: "transparent"
        }
        Rectangle {
            anchors.fill: parent
            radius: 12
            color: Qt.rgba(1, 1, 1, card.hot ? 0.07 : 0)
            border.width: card.activeFocus ? 2 : 1
            border.color: card.activeFocus ? Theme.accent : Qt.rgba(1, 1, 1, card.hot ? 0.3 : 0.07)
            Behavior on color { ColorAnimation { duration: Theme.fast } }
            Behavior on border.color { ColorAnimation { duration: Theme.fast } }
        }

        // Its length, or that it is live, or that it plays.
        Rectangle {
            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 7; bottomMargin: card.seen > 0 ? 16 : 7 }
            visible: card.video.live || card.video.seconds > 0 || card.current
            width: badge.implicitWidth + 12
            height: 22
            radius: 6
            color: card.current ? Theme.accent : (card.video.live ? Theme.seen : Qt.rgba(0, 0, 0, 0.82))
            Text {
                id: badge
                anchors.centerIn: parent
                text: card.current ? "PLAYING" : (card.video.live ? "LIVE" : Theme.clock(card.video.seconds))
                color: card.current ? Theme.accentInk : "white"
                font.pixelSize: card.current || card.video.live ? 10 : 12
                font.weight: Font.Bold
                font.letterSpacing: card.current || card.video.live ? 0.8 : 0
                font.features: { "tnum": 1 }
            }
        }

        // Saved offline: a thin ring while it comes (empty while it waits
        // its turn), a quiet tick once it is here, a dim "!" when it failed.
        Rectangle {
            visible: card.savedState.length > 0
            x: 7
            y: 7
            width: 22
            height: 22
            radius: 11
            color: Qt.rgba(0, 0, 0, 0.62)

            Shape {
                id: ring
                readonly property real progress: card.saved ? Math.max(0, Math.min(1, card.saved.progress || 0)) : 0
                anchors.centerIn: parent
                width: 16
                height: 16
                visible: card.savedState === "queued" || card.savedState === "downloading"
                preferredRendererType: Shape.CurveRenderer

                ShapePath {
                    strokeColor: Qt.rgba(1, 1, 1, 0.28)
                    strokeWidth: 2
                    fillColor: "transparent"
                    PathAngleArc { centerX: 8; centerY: 8; radiusX: 6; radiusY: 6; startAngle: 0; sweepAngle: 360 }
                }
                ShapePath {
                    strokeColor: card.savedState === "downloading" && ring.progress > 0 ? "white" : "transparent"
                    strokeWidth: 2
                    fillColor: "transparent"
                    capStyle: ShapePath.RoundCap
                    PathAngleArc { centerX: 8; centerY: 8; radiusX: 6; radiusY: 6; startAngle: -90; sweepAngle: Math.max(1, 360 * ring.progress) }
                }
            }
            LibraryIcon { anchors.centerIn: parent; visible: card.savedState === "done"; name: "check"; size: 14; color: Qt.rgba(1, 1, 1, 0.9) }
            Text {
                anchors.centerIn: parent
                visible: card.savedState === "failed"
                text: "!"
                color: Qt.rgba(1, 1, 1, 0.6)
                font.pixelSize: 13
                font.weight: Font.Bold
            }
        }

        // How much of it was watched.
        Rectangle {
            visible: card.seen > 0
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 8; rightMargin: 8; bottomMargin: 7 }
            height: 4
            radius: 2
            color: Qt.rgba(0.2, 0.2, 0.2, 0.85)
            Rectangle { width: Math.max(4, parent.width * card.seen); height: parent.height; radius: 2; color: Theme.seen }
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
            onClicked: mouse => card.clicked(mouse, this)
        }

        Row {
            anchors { right: parent.right; top: parent.top; margins: 7 }
            spacing: 6
            visible: opacity > 0
            opacity: card.hot ? 1 : 0
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }

            LibraryButton {
                visible: !card.current && card.view.hasVideo
                solid: true
                size: 32
                icon: "tab-add"
                hint: "Open in new tab (Ctrl+click)"
                onActivated: card.view.openInTab(card.pick())
            }
            LibraryButton {
                visible: !card.current
                solid: true
                size: 32
                icon: "play-next"
                hint: "Play next"
                onActivated: card.view.playNext(card.pick())
            }
            LibraryButton {
                visible: card.removable
                solid: true
                size: 32
                icon: "close"
                hint: "Remove"
                onActivated: card.removed()
            }
        }
    }

    Text {
        id: title
        y: card.pictureHeight + 10
        width: card.side
        text: card.shownTitle
        color: Theme.text
        wrapMode: Text.WordWrap
        maximumLineCount: 2
        elide: Text.ElideRight
        lineHeight: 1.1
        font.pixelSize: 15
        font.weight: Font.DemiBold

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
            onClicked: mouse => card.clicked(mouse, this)
        }
    }
    Text {
        id: by
        visible: !card.bare
        y: title.y + title.height + 5
        width: Math.min(implicitWidth, card.side)
        elide: Text.ElideRight
        text: card.video.channel
        color: byArea.containsMouse ? Theme.text : Theme.textDim
        font.pixelSize: 13

        MouseArea {
            id: byArea
            anchors.fill: parent
            enabled: card.video.channelId.length > 0
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: card.view.openChannel(card.video.channelId)
        }
    }
    Text {
        y: title.y + title.height + 5 + (card.bare ? 0 : 18)
        width: card.side
        elide: Text.ElideRight
        text: card.savedLine && card.saved ? card.saved.line : card.view.about(card.video)
        color: Theme.textFaint
        font.pixelSize: 13
    }
}
