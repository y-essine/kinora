import QtQuick

// The sections of the window, down its left side: a narrow rail of icons,
// with their names beside them when there is room.
Item {
    id: rail

    // { key, icon, label, badge } each; a badge of 0 shows nothing.
    property var items: []
    property string current
    // Names beside the icons.
    property bool expanded: true
    // One quiet line at the bottom (the account), and what a click on it does.
    property string footIcon: "person"
    property string foot
    property string footNote
    signal picked(string key)
    signal footPicked()
    // "music" or "watch": the switch between the app's two modes, under the
    // name; empty shows none.
    property string mode
    signal modePicked(string mode)
    readonly property real listY: mode.length > 0 ? 122 : 72

    implicitWidth: expanded ? 196 : 64

    Rectangle {
        anchors.fill: parent
        color: Qt.rgba(1, 1, 1, 0.025)
    }
    Rectangle { anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }

    Row {
        id: brand
        x: rail.expanded ? 22 : Math.round((rail.width - 26) / 2)
        y: 22
        height: 28
        spacing: 10

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: 26
            height: 26
            radius: 13
            color: "#08080a"
            border.width: 1
            border.color: Qt.rgba(1, 1, 1, 0.14)
            Rectangle { anchors.centerIn: parent; width: 10; height: 10; radius: 5; color: Theme.accent }
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            visible: rail.expanded
            text: "Kinora"
            color: Theme.text
            font.pixelSize: 18
            font.weight: Font.ExtraBold
            font.letterSpacing: -0.4
        }
    }

    // The marker of the open section slides between them.
    Rectangle {
        readonly property int at: Math.max(0, rail.items.findIndex(item => item.key === rail.current))
        x: 10
        y: rail.listY + at * 48
        width: rail.width - 20
        height: 44
        radius: 12
        visible: rail.items.some(item => item.key === rail.current)
        color: Theme.alpha(Theme.accent, 0.14)
        Behavior on y { enabled: Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
    }

    ModeSwitch {
        visible: rail.mode.length > 0
        x: 10
        y: 66
        width: rail.width - 20
        mode: rail.mode
        expanded: rail.expanded
        onPicked: mode => rail.modePicked(mode)
    }

    Column {
        id: list
        x: 10
        y: rail.listY
        width: rail.width - 20
        spacing: 4

        Repeater {
            model: rail.items
            delegate: Item {
                id: entry
                required property var modelData
                readonly property bool on: rail.current === modelData.key
                width: list.width
                height: 44
                activeFocusOnTab: true

                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.label
                Keys.onReturnPressed: rail.picked(modelData.key)
                Keys.onSpacePressed: rail.picked(modelData.key)

                Rectangle {
                    anchors.fill: parent
                    radius: 12
                    color: area.containsMouse && !entry.on ? Theme.glass : "transparent"
                    border.width: entry.activeFocus ? 2 : 0
                    border.color: Theme.accent
                    Behavior on color { ColorAnimation { duration: Theme.fast } }
                }
                LibraryIcon {
                    id: glyph
                    x: rail.expanded ? 12 : Math.round((parent.width - width) / 2)
                    anchors.verticalCenter: parent.verticalCenter
                    name: entry.modelData.icon
                    size: 20
                    color: entry.on ? Theme.accent : Theme.textDim
                }
                Text {
                    anchors { left: glyph.right; leftMargin: 12; right: count.left; rightMargin: 6; verticalCenter: parent.verticalCenter }
                    visible: rail.expanded
                    elide: Text.ElideRight
                    text: entry.modelData.label
                    color: entry.on ? Theme.text : Theme.textDim
                    font.pixelSize: 14
                    font.weight: entry.on ? Font.Bold : Font.DemiBold
                }
                // How many wait there (unread messages, requests).
                Rectangle {
                    id: count
                    readonly property int number: entry.modelData.badge || 0
                    visible: number > 0
                    // (On the icon's corner when only the icon shows.)
                    x: rail.expanded ? parent.width - width - 10 : parent.width - width - 1
                    y: rail.expanded ? Math.round((parent.height - height) / 2) : 1
                    width: Math.max(height, countText.implicitWidth + (rail.expanded ? 10 : 8))
                    height: rail.expanded ? 18 : 15
                    radius: height / 2
                    color: Theme.accent
                    border.width: rail.expanded ? 0 : 2
                    border.color: Theme.bg
                    Text { id: countText; anchors.centerIn: parent; text: count.number > 99 ? "99+" : count.number; color: Theme.accentInk; font.pixelSize: rail.expanded ? 11 : 9; font.weight: Font.Bold }
                }
                MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: rail.picked(entry.modelData.key) }

                // Its name, when only the icon shows.
                Loader {
                    active: !rail.expanded && area.containsMouse
                    anchors { left: parent.right; leftMargin: 8; verticalCenter: parent.verticalCenter }
                    sourceComponent: Rectangle {
                        width: tipText.implicitWidth + 16
                        height: 26
                        radius: 8
                        color: Theme.surface3
                        border.width: 1
                        border.color: Theme.line
                        Text { id: tipText; anchors.centerIn: parent; text: entry.modelData.label; color: Theme.text; font.pixelSize: 12; font.weight: Font.DemiBold }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------- the foot
    Item {
        visible: rail.foot.length > 0
        x: 10
        width: rail.width - 20
        height: 48
        anchors { bottom: parent.bottom; bottomMargin: 12 }

        Rectangle {
            anchors.fill: parent
            radius: 12
            color: footArea.containsMouse ? Theme.glass : "transparent"
            Behavior on color { ColorAnimation { duration: Theme.fast } }
        }
        LibraryIcon {
            id: footGlyph
            x: rail.expanded ? 12 : Math.round((parent.width - width) / 2)
            anchors.verticalCenter: parent.verticalCenter
            name: rail.footIcon
            size: 20
            color: Theme.textFaint
        }
        Column {
            anchors { left: footGlyph.right; leftMargin: 12; right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
            visible: rail.expanded
            spacing: 1
            Text { width: parent.width; elide: Text.ElideRight; text: rail.foot; color: Theme.textDim; font.pixelSize: 13; font.weight: Font.DemiBold }
            Text { width: parent.width; visible: rail.footNote.length > 0; elide: Text.ElideRight; text: rail.footNote; color: Theme.textFaint; font.pixelSize: 11 }
        }
        MouseArea { id: footArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: rail.footPicked() }
    }
}
