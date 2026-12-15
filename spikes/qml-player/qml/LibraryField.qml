import QtQuick

// The search field. "/" jumps here from anywhere; Escape empties it, then
// leaves it; Down moves into the results and Enter plays the chosen one.
Rectangle {
    id: box

    property alias text: field.text
    property bool busy: false
    // What an empty field says, with room and without.
    property string placeholder: "Search songs, albums and playlists, or paste a link"
    property string shortPlaceholder: "Search or paste a link"
    readonly property bool typing: field.activeFocus
    readonly property bool isLink: field.text.indexOf("youtu") >= 0 || field.text.indexOf("http") === 0
    signal edited(string text)
    signal accepted(bool queue)
    signal moved(int by)
    signal blurred()

    function take() {
        field.forceActiveFocus();
        field.selectAll();
    }

    function clear() {
        field.text = "";
        box.edited("");
    }

    implicitHeight: 46
    radius: 23
    color: field.activeFocus ? Theme.surface2 : Theme.alpha(Theme.surface2, 0.86)
    border.width: field.activeFocus ? 2 : 1
    border.color: field.activeFocus ? Theme.accent : Theme.line

    Behavior on border.color { ColorAnimation { duration: Theme.fast } }

    LibraryIcon {
        id: lens
        anchors { left: parent.left; leftMargin: 16; verticalCenter: parent.verticalCenter }
        name: box.isLink ? "link" : "search"
        size: 20
        color: field.activeFocus ? Theme.accent : Theme.textFaint
    }

    TextInput {
        id: field
        anchors { left: lens.right; leftMargin: 10; right: tail.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
        color: Theme.text
        selectionColor: Theme.alpha(Theme.accent, 0.45)
        selectedTextColor: Theme.text
        clip: true
        selectByMouse: true
        font.pixelSize: 15
        inputMethodHints: Qt.ImhNoPredictiveText
        Accessible.name: "Search for music"
        onTextEdited: box.edited(text)
        Keys.onReturnPressed: event => box.accepted((event.modifiers & Qt.ShiftModifier) !== 0)
        Keys.onEnterPressed: event => box.accepted((event.modifiers & Qt.ShiftModifier) !== 0)
        Keys.onDownPressed: box.moved(1)
        Keys.onUpPressed: box.moved(-1)
        Keys.onEscapePressed: {
            if (text.length > 0) {
                box.clear();
            } else {
                focus = false;
                box.blurred();
            }
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            visible: field.text.length === 0 && field.preeditText.length === 0
            text: parent.width > 330 ? box.placeholder : box.shortPlaceholder
            color: Theme.textFaint
            elide: Text.ElideRight
            font.pixelSize: 15
        }
    }

    Row {
        id: tail
        anchors { right: parent.right; rightMargin: 8; verticalCenter: parent.verticalCenter }
        spacing: 6

        Spinner { anchors.verticalCenter: parent.verticalCenter; size: 18; visible: box.busy }

        // "/" jumps here.
        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            visible: field.text.length === 0 && !field.activeFocus
            width: 24
            height: 24
            radius: 7
            color: "transparent"
            border.width: 1
            border.color: Theme.line
            Text { anchors.centerIn: parent; text: "/"; color: Theme.textFaint; font.pixelSize: 12; font.weight: Font.Bold }
        }

        LibraryButton {
            anchors.verticalCenter: parent.verticalCenter
            visible: field.text.length > 0
            icon: "close"
            hint: "Clear"
            size: 30
            quiet: true
            onActivated: { box.clear(); box.take(); }
        }
    }
}
