import QtQuick

// A few things to do, in a small menu by the button that opened it. Fills
// its parent, so a click anywhere else closes it.
Item {
    id: menu

    property bool open: false
    // { icon, label, act: function, grave: bool } each.
    property var entries: []

    function openFor(anchor, entries) {
        menu.entries = entries;
        const at = anchor.mapToItem(menu, anchor.width, anchor.height);
        card.x = Math.max(8, Math.min(menu.width - card.width - 8, at.x - card.width));
        card.y = Math.max(8, Math.min(menu.height - (entries.length * 40 + 12) - 8, at.y + 4));
        open = true;
        card.forceActiveFocus();
    }

    function close() {
        open = false;
    }

    anchors.fill: parent
    visible: card.opacity > 0
    enabled: open

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        onPressed: menu.close()
        onWheel: wheel => { menu.close(); wheel.accepted = false; }
    }

    Rectangle {
        id: card
        width: 230
        height: items.height + 12
        radius: 14
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line
        opacity: menu.open ? 1 : 0
        scale: menu.open ? 1 : 0.97
        transformOrigin: Item.TopRight

        Behavior on opacity { NumberAnimation { duration: 110 } }
        Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }

        Keys.onEscapePressed: menu.close()
        MouseArea { anchors.fill: parent; hoverEnabled: true }

        Column {
            id: items
            x: 6
            y: 6
            width: parent.width - 12

            Repeater {
                model: menu.entries
                delegate: Rectangle {
                    id: entry
                    required property var modelData
                    required property int index
                    width: items.width
                    height: 40
                    radius: 9
                    color: area.containsMouse ? Theme.glassHover : "transparent"

                    Accessible.role: Accessible.MenuItem
                    Accessible.name: modelData.label

                    LibraryIcon { id: glyph; x: 10; anchors.verticalCenter: parent.verticalCenter; name: entry.modelData.icon; size: 18; color: entry.modelData.grave ? Theme.danger : Theme.textDim }
                    Text {
                        anchors { left: glyph.right; leftMargin: 12; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                        elide: Text.ElideRight
                        text: entry.modelData.label
                        color: entry.modelData.grave ? Theme.danger : Theme.text
                        font.pixelSize: 14
                        font.weight: Font.Medium
                    }
                    MouseArea {
                        id: area
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            // (From the list itself: a model's copy of an entry does not carry its function.)
                            const act = menu.entries[entry.index].act;
                            menu.close();
                            act();
                        }
                    }
                }
            }
        }
    }
}
