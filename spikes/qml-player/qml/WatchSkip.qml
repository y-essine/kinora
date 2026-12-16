import QtQuick

// Over the picture, above the controls, about the parts of a video that are
// not the video (SponsorBlock). On the left, for a few seconds after a jump:
// "Skipped sponsor · Undo". On the right, while an intro, an outro or a
// preview plays (or anything, when skipping asks first): a "Skip intro" pill.
Item {
    id: skip

    required property var stage
    // What the pill says; empty shows none.
    property string offered: ""
    signal skipRequested()
    // Back to where the jump was made from.
    signal undone(real from)

    property real from: 0
    // (Keeps its words while it goes.)
    property string lastOffer: ""
    onOfferedChanged: if (offered.length > 0) lastOffer = offered

    function say(text, from) {
        skip.from = from;
        word.text = text;
        toast.shown = true;
        // (Held open by a scene, for a picture.)
        if (!stage.pin)
            gone.restart();
    }

    function clear() {
        toast.shown = false;
        gone.stop();
    }

    height: 40

    Timer { id: gone; interval: 4000; onTriggered: toast.shown = false }

    Rectangle {
        id: toast
        property bool shown: false
        anchors { left: parent.left; bottom: parent.bottom }
        width: said.width + 32
        height: 40
        radius: 20
        color: Qt.rgba(0.05, 0.05, 0.07, 0.86)
        border.width: 1
        border.color: Qt.rgba(1, 1, 1, 0.14)
        opacity: shown ? 1 : 0
        visible: opacity > 0
        enabled: shown
        transform: Translate { y: toast.shown ? 0 : 6; Behavior on y { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } } }
        Behavior on opacity { NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

        // (A click on it is not a click on the video.)
        MouseArea { anchors.fill: parent }

        Row {
            id: said
            anchors.centerIn: parent
            spacing: 10
            Text { id: word; anchors.verticalCenter: parent.verticalCenter; color: "white"; font.pixelSize: 13; font.weight: Font.DemiBold }
            Text { anchors.verticalCenter: parent.verticalCenter; text: "·"; color: Qt.rgba(1, 1, 1, 0.5); font.pixelSize: 13 }
            Text {
                id: undo
                anchors.verticalCenter: parent.verticalCenter
                text: "Undo"
                color: undoArea.containsMouse ? Qt.lighter(Theme.accent, 1.15) : Theme.accent
                font.pixelSize: 13
                font.weight: Font.Bold
                Accessible.role: Accessible.Button
                Accessible.name: "Undo the skip"
                MouseArea {
                    id: undoArea
                    anchors { fill: parent; margins: -10 }
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: skip.undone(skip.from)
                }
            }
        }
    }

    Rectangle {
        id: pill
        readonly property bool shown: skip.offered.length > 0
        anchors { right: parent.right; bottom: parent.bottom }
        width: offer.width + 34
        height: 40
        radius: 20
        color: pillArea.containsMouse ? Qt.rgba(0.95, 0.95, 0.96, 0.96) : Qt.rgba(0.05, 0.05, 0.07, 0.86)
        border.width: 1
        border.color: Qt.rgba(1, 1, 1, 0.4)
        opacity: shown ? 1 : 0
        visible: opacity > 0
        enabled: shown
        activeFocusOnTab: shown
        Accessible.role: Accessible.Button
        Accessible.name: skip.lastOffer
        Keys.onReturnPressed: skip.skipRequested()
        Behavior on opacity { NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }
        Behavior on color { ColorAnimation { duration: 100 } }

        Row {
            id: offer
            anchors.centerIn: parent
            spacing: 6
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: skip.lastOffer
                color: pillArea.containsMouse ? "#111216" : "white"
                font.pixelSize: 13
                font.weight: Font.Bold
            }
            LibraryIcon { anchors.verticalCenter: parent.verticalCenter; name: "next"; size: 18; color: pillArea.containsMouse ? "#111216" : "white" }
        }
        MouseArea {
            id: pillArea
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: skip.skipRequested()
        }
    }
}
