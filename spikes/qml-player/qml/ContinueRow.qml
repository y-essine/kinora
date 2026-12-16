import QtQuick

// "Continue from <device>": the song another of the account's devices had
// last, when nothing plays here. One click plays it here from where it was.
Item {
    id: row

    required property var connect
    // The offer that was closed (device, song and when): the next one shows again.
    property string dismissed: ""

    readonly property var offer: {
        try {
            return connect && connect.resumeJson.length > 0 ? JSON.parse(connect.resumeJson) : null;
        } catch (e) {
            return null;
        }
    }
    readonly property bool shown: offer !== null && offer.key !== dismissed
    // Keeps its words while it closes.
    property var last: ({ id: "", name: "", kind: "", title: "", artist: "", cover: "", key: "" })
    onOfferChanged: if (offer) last = offer

    function icon(kind) {
        return kind === "phone" ? "phone" : (kind === "tablet" ? "tablet" : "laptop");
    }

    height: shown ? 76 : 0
    visible: height > 0
    clip: true

    Behavior on height { enabled: Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

    Rectangle {
        y: 8
        width: Math.min(parent.width, 560)
        height: 60
        radius: 14
        color: area.containsMouse ? Theme.glassHover : Theme.glass
        border.width: activeFocus ? 2 : 0
        border.color: Theme.accent
        activeFocusOnTab: row.shown

        Accessible.role: Accessible.Button
        Accessible.name: "Continue from " + row.last.name
        Keys.onReturnPressed: row.connect.resumeFrom(row.last.id)

        Behavior on color { ColorAnimation { duration: Theme.fast } }

        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: row.connect.resumeFrom(row.last.id)
        }

        Art {
            id: picture
            x: 8
            anchors.verticalCenter: parent.verticalCenter
            width: 44
            height: 44
            radius: 8
            decode: 128
            sourceA: row.last.cover
            empty: Theme.surface3
        }

        Column {
            anchors { left: picture.right; leftMargin: 12; right: go.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
            spacing: 3
            Row {
                spacing: 6
                LibraryIcon { anchors.verticalCenter: parent.verticalCenter; name: row.icon(row.last.kind); size: 14; color: Theme.accent }
                Text {
                    text: "Continue from " + row.last.name
                    color: Theme.accent
                    font.pixelSize: 12
                    font.weight: Font.DemiBold
                }
            }
            Text {
                width: parent.width
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: row.last.title + (row.last.artist.length > 0 ? " · " + row.last.artist : "")
                color: Theme.text
                font.pixelSize: 14
                font.weight: Font.DemiBold
            }
        }

        Rectangle {
            id: go
            anchors { right: close.left; rightMargin: 6; verticalCenter: parent.verticalCenter }
            width: 32
            height: 32
            radius: 16
            color: Theme.accent
            LibraryIcon { anchors.centerIn: parent; name: "play"; size: 18; color: Theme.accentInk }
        }

        LibraryButton {
            id: close
            anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            icon: "close"
            hint: "Hide"
            size: 30
            iconSize: 14
            quiet: true
            onActivated: row.dismissed = row.last.key
        }
    }
}
