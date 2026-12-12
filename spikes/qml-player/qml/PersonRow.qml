import QtQuick

// Someone in a list: their record, their name, a line about them, and on the
// right whatever the list does with people (a Follow button, Confirm and
// Delete, Unblock).
Item {
    id: row

    // A UserCard.
    required property var user
    // The line under the name; their account name when empty.
    property string note
    // It is the one that is open.
    property bool on: false
    default property alias actions: tail.data
    signal picked()

    readonly property string name: user.display && user.display.length > 0 ? user.display : user.name

    height: 60
    activeFocusOnTab: true
    Keys.onReturnPressed: picked()

    Accessible.role: Accessible.ListItem
    Accessible.name: name

    Rectangle {
        anchors { fill: parent; topMargin: 1; bottomMargin: 1 }
        radius: 12
        color: row.on ? Theme.alpha(Theme.accent, 0.14) : (area.containsMouse ? Theme.glass : "transparent")
        border.width: row.activeFocus ? 2 : 0
        border.color: Theme.accent
        Behavior on color { ColorAnimation { duration: 120 } }
    }
    MouseArea { id: area; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: row.picked() }

    Avatar { id: face; x: 8; anchors.verticalCenter: parent.verticalCenter; user: row.user; size: 44 }

    Column {
        anchors { left: face.right; leftMargin: 12; right: tail.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
        spacing: 2
        Row {
            width: parent.width
            spacing: 6
            Text {
                width: Math.min(implicitWidth, parent.width - (lock.visible ? 20 : 0))
                elide: Text.ElideRight
                text: row.name
                color: row.on ? Theme.accent : Theme.text
                font.pixelSize: 15
                font.weight: Font.DemiBold
            }
            LibraryIcon { id: lock; anchors.verticalCenter: parent.verticalCenter; visible: row.user.public === false; name: "lock"; size: 12; color: Theme.textFaint }
        }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: row.note.length > 0 ? row.note : "@" + row.user.name
            color: Theme.textDim
            font.pixelSize: 12
        }
    }

    Row {
        id: tail
        anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
        spacing: 6
    }
}
