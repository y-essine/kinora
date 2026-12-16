import QtQuick

// Music or Watch: the app's two modes, as two halves of one pill. In a
// narrow rail it is one button that goes to the other mode.
Item {
    id: toggle

    property string mode: "music"
    property bool expanded: true
    signal picked(string mode)

    readonly property var modes: [
        { key: "music", icon: "note", label: "Music" },
        { key: "watch", icon: "watch", label: "Watch" }
    ]
    readonly property int at: mode === "watch" ? 1 : 0

    property bool settled: false
    Component.onCompleted: settled = true

    implicitHeight: 40

    Rectangle {
        anchors.fill: parent
        visible: toggle.expanded
        radius: 12
        color: Qt.rgba(0, 0, 0, 0.28)
        border.width: 1
        border.color: Theme.line

        // The chosen half, sliding under the words.
        Rectangle {
            x: 3 + toggle.at * (width + 0)
            y: 3
            width: (parent.width - 6) / 2
            height: parent.height - 6
            radius: 9
            color: Theme.surface3
            // (Not on the way in: it starts where it is.)
            Behavior on x { enabled: toggle.settled && Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
        }

        Row {
            anchors { fill: parent; margins: 3 }
            Repeater {
                model: toggle.modes
                delegate: Item {
                    id: half
                    required property var modelData
                    readonly property bool on: toggle.mode === modelData.key
                    width: parent.width / 2
                    height: parent.height
                    activeFocusOnTab: true

                    Accessible.role: Accessible.RadioButton
                    Accessible.name: modelData.label + " mode"
                    Accessible.checked: on
                    Keys.onReturnPressed: toggle.picked(modelData.key)
                    Keys.onSpacePressed: toggle.picked(modelData.key)

                    Rectangle {
                        anchors.fill: parent
                        radius: 9
                        color: "transparent"
                        border.width: half.activeFocus ? 2 : 0
                        border.color: Theme.accent
                    }
                    Row {
                        anchors.centerIn: parent
                        spacing: 7
                        LibraryIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: half.modelData.icon
                            size: 16
                            color: half.on ? Theme.accent : (area.containsMouse ? Theme.text : Theme.textDim)
                        }
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: half.modelData.label
                            color: half.on ? Theme.text : (area.containsMouse ? Theme.text : Theme.textDim)
                            font.pixelSize: 13
                            font.weight: half.on ? Font.Bold : Font.DemiBold
                        }
                    }
                    MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: toggle.picked(half.modelData.key) }
                }
            }
        }
    }

    // Only the icons fit: the mode that is on, and a click goes to the other.
    Rectangle {
        id: small
        readonly property var other: toggle.modes[1 - toggle.at]
        visible: !toggle.expanded
        anchors.horizontalCenter: parent.horizontalCenter
        width: 44
        height: parent.height
        radius: 12
        color: smallArea.containsMouse ? Theme.glassHover : Qt.rgba(0, 0, 0, 0.28)
        border.width: activeFocus ? 2 : 1
        border.color: activeFocus ? Theme.accent : Theme.line
        activeFocusOnTab: true

        Accessible.role: Accessible.Button
        Accessible.name: "Switch to " + other.label
        Keys.onReturnPressed: toggle.picked(other.key)
        Keys.onSpacePressed: toggle.picked(other.key)

        Behavior on color { ColorAnimation { duration: Theme.fast } }

        LibraryIcon { anchors.centerIn: parent; name: toggle.modes[toggle.at].icon; size: 18; color: Theme.accent }
        MouseArea { id: smallArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: toggle.picked(small.other.key) }

        Loader {
            active: smallArea.containsMouse
            anchors { left: parent.right; leftMargin: 8; verticalCenter: parent.verticalCenter }
            sourceComponent: Rectangle {
                width: tipText.implicitWidth + 16
                height: 26
                radius: 8
                color: Theme.surface3
                border.width: 1
                border.color: Theme.line
                Text { id: tipText; anchors.centerIn: parent; text: "Switch to " + small.other.label + " (Ctrl+Tab)"; color: Theme.text; font.pixelSize: 12; font.weight: Font.DemiBold }
            }
        }
    }
}
