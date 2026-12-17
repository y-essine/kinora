import QtQuick

// The video is over: what comes next, with a few seconds to say no. Without
// autoplay (or once the countdown was called off) it only offers.
Rectangle {
    id: card

    required property var stage
    required property var view
    property bool open: false

    readonly property var next: view.nextClip
    readonly property bool counting: open && next !== null && view.saved.autoplay && !stage.stay
    readonly property int seconds: 6
    property real remaining: seconds

    onCountingChanged: {
        remaining = seconds;
        if (counting)
            run.restart();
        else
            run.stop();
    }

    width: Math.min(420, parent.width - 36)
    height: 150
    radius: 14
    color: Qt.rgba(0.07, 0.075, 0.09, 0.96)
    border.width: 1
    border.color: Theme.line
    visible: opacity > 0
    opacity: open && next !== null ? 1 : 0
    enabled: open && next !== null

    Behavior on opacity { NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

    NumberAnimation {
        id: run
        target: card
        property: "remaining"
        from: card.seconds
        to: 0
        duration: card.seconds * 1000
        onFinished: {
            if (card.counting)
                card.view.next();
        }
    }

    // (A click on the card is not a click on the video.)
    MouseArea { anchors.fill: parent }

    Text {
        x: 16
        y: 12
        text: card.counting ? "Up next in " + Math.ceil(card.remaining) : "Up next"
        color: Theme.textDim
        font.pixelSize: 12
        font.weight: Font.Bold
        font.letterSpacing: 0.6
        font.features: { "tnum": 1 }
    }

    Rectangle {
        id: picture
        x: 16
        y: 36
        width: 128
        height: 72
        radius: 8
        color: Theme.surface3
        Art { anchors.fill: parent; radius: 8; sourceA: card.next ? card.next.thumb : ""; decode: 256; empty: "transparent" }
    }
    Column {
        anchors { left: picture.right; leftMargin: 12; right: parent.right; rightMargin: 16; top: picture.top }
        spacing: 3
        Text {
            width: parent.width
            text: card.next ? card.view.titleOf(card.next) : ""
            color: Theme.text
            wrapMode: Text.WordWrap
            maximumLineCount: 2
            elide: Text.ElideRight
            font.pixelSize: 14
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: card.next ? card.next.channel : ""
            color: Theme.textFaint
            font.pixelSize: 12
        }
    }

    Row {
        anchors { right: parent.right; rightMargin: 14; bottom: parent.bottom; bottomMargin: 12 }
        spacing: 8
        LibraryButton {
            visible: card.counting
            label: "Cancel"
            icon: "close"
            size: 32
            onActivated: card.stage.stay = true
        }
        LibraryButton {
            label: "Play now"
            icon: "play"
            size: 32
            primary: true
            onActivated: card.view.next()
        }
    }

    // The countdown, along the bottom edge.
    Rectangle {
        visible: card.counting
        anchors { left: parent.left; bottom: parent.bottom; leftMargin: 14; bottomMargin: 4 }
        width: (parent.width - 28) * (1 - card.remaining / card.seconds)
        height: 2
        radius: 1
        color: Theme.accent
    }
}
