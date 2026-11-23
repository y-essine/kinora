import QtQuick

// What the stage shows instead of music: getting ready, or what went wrong.
Column {
    id: card

    // "loading", "error" or "offline".
    property string kind: "loading"
    property string title
    property string message
    property string primary
    property string secondary
    signal primaryActivated()
    signal secondaryActivated()

    width: Math.min(420, parent ? parent.width - 48 : 420)
    spacing: 14

    Item {
        anchors.horizontalCenter: parent.horizontalCenter
        width: 64
        height: 64

        Spinner { anchors.centerIn: parent; size: 40; visible: card.kind === "loading" }

        Rectangle {
            anchors.fill: parent
            radius: 32
            visible: card.kind !== "loading"
            color: Theme.alpha(card.kind === "error" ? Theme.danger : Theme.accent, 0.14)
            Glyph {
                anchors.centerIn: parent
                name: card.kind === "error" ? "alert" : "note"
                size: 30
                color: card.kind === "error" ? Theme.danger : Theme.accent
            }
        }
    }

    Text {
        width: parent.width
        horizontalAlignment: Text.AlignHCenter
        text: card.title
        color: Theme.text
        wrapMode: Text.WordWrap
        font.pixelSize: 22
        font.weight: Font.ExtraBold
        font.letterSpacing: -0.3
    }

    Text {
        width: parent.width
        horizontalAlignment: Text.AlignHCenter
        visible: text.length > 0
        text: card.message
        color: Theme.textDim
        wrapMode: Text.WordWrap
        lineHeight: 1.25
        font.pixelSize: 14
    }

    Item { width: 1; height: 4; visible: buttons.visible }

    Row {
        id: buttons
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: 10
        visible: card.primary.length > 0 || card.secondary.length > 0

        TextButton { visible: card.primary.length > 0; primary: true; label: card.primary; onActivated: card.primaryActivated() }
        TextButton { visible: card.secondary.length > 0; label: card.secondary; onActivated: card.secondaryActivated() }
    }
}
