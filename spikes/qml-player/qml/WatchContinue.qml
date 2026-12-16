import QtQuick

// "Continue from <device>", at the top of Watch mode's Home: the video
// another device of the Kinora account has open, or had in the last 12
// hours, with how far it is. One click plays it here from there; the cross
// hides the offer for that video.
Item {
    id: row

    required property var view

    readonly property var offer: view.watchOffer
    readonly property bool shown: offer !== null
    // Keeps its words while it closes.
    property var last: ({ key: "", name: "", kind: "", title: "", channel: "", thumb: "", now: 0, duration: 0, paused: true, online: false })
    onOfferChanged: if (offer) last = offer

    function icon(kind) {
        return kind === "phone" ? "phone" : (kind === "tablet" ? "tablet" : "laptop");
    }

    height: shown ? 112 : 0
    visible: height > 0
    clip: true

    Behavior on height { enabled: Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

    Rectangle {
        id: card
        x: row.view.gutter
        y: 8
        width: Math.min(parent.width - row.view.gutter * 2, 640)
        height: 92
        radius: 16
        color: area.containsMouse ? Theme.glassHover : Theme.glass
        border.width: activeFocus ? 2 : 1
        border.color: activeFocus ? Theme.accent : Theme.line
        activeFocusOnTab: row.shown

        Accessible.role: Accessible.Button
        Accessible.name: "Continue from " + row.last.name + ": " + row.last.title
        Keys.onReturnPressed: row.view.continueFrom(row.last.key)

        Behavior on color { ColorAnimation { duration: Theme.fast } }

        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: row.view.continueFrom(row.last.key)
        }

        Rectangle {
            id: picture
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            width: 128
            height: 72
            radius: 10
            color: Theme.surface3
            clip: true

            LibraryIcon { anchors.centerIn: parent; name: "watch"; size: 26; color: Theme.textFaint; visible: !art.ready }
            Art { id: art; anchors.fill: parent; radius: 10; sourceA: row.last.thumb; decode: 320; empty: "transparent" }
            // How far it is.
            Rectangle {
                anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 6; rightMargin: 6; bottomMargin: 5 }
                height: 4
                radius: 2
                color: Qt.rgba(0.2, 0.2, 0.2, 0.85)
                Rectangle {
                    width: Math.max(4, parent.width * (row.last.duration > 0 ? Math.max(0, Math.min(1, row.last.now / row.last.duration)) : 0))
                    height: parent.height
                    radius: 2
                    color: Theme.seen
                }
            }
        }

        Column {
            anchors { left: picture.right; leftMargin: 14; right: go.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
            spacing: 4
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
                text: row.last.title
                color: Theme.text
                font.pixelSize: 15
                font.weight: Font.DemiBold
            }
            Text {
                width: parent.width
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: {
                    const parts = [];
                    if (row.last.channel.length > 0)
                        parts.push(row.last.channel);
                    parts.push(row.last.duration > 0 ? Theme.clock(row.last.now) + " of " + Theme.clock(row.last.duration) : Theme.clock(row.last.now));
                    if (row.last.online && !row.last.paused)
                        parts.push("playing there now");
                    return parts.join(" · ");
                }
                color: Theme.textFaint
                font.pixelSize: 13
                font.features: { "tnum": 1 }
            }
        }

        Rectangle {
            id: go
            anchors { right: close.left; rightMargin: 6; verticalCenter: parent.verticalCenter }
            width: 36
            height: 36
            radius: 18
            color: Theme.accent
            LibraryIcon { anchors.centerIn: parent; name: "play"; size: 20; color: Theme.accentInk }
        }

        LibraryButton {
            id: close
            anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            icon: "close"
            hint: "Hide for this video"
            size: 30
            iconSize: 14
            quiet: true
            onActivated: row.view.hideOffer(row.last.key)
        }
    }
}
