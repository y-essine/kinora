import QtQuick

// A small question over everything: something to confirm ("Remove
// downloads?") or one line to type (a playlist's name). One of them serves
// the whole window: `confirm` and `prompt` open it, and the answer goes to
// the function they were given.
Item {
    id: sheet

    property bool open: false
    property string title
    property string message
    property string action: "OK"
    // The action deletes something: its button is not the accent's.
    property bool grave: false
    property bool asking: false
    property string placeholder
    property int most: 80
    property var done: null
    readonly property bool typing: open && asking

    function confirm(title, message, action, done, grave) {
        sheet.title = title;
        sheet.message = message;
        sheet.action = action;
        sheet.grave = grave === true;
        sheet.asking = false;
        sheet.done = done;
        open = true;
        card.forceActiveFocus();
    }

    function prompt(title, placeholder, initial, action, done, most) {
        sheet.title = title;
        sheet.message = "";
        sheet.action = action;
        sheet.grave = false;
        sheet.asking = true;
        sheet.placeholder = placeholder;
        sheet.most = most || 80;
        sheet.done = done;
        input.text = initial || "";
        open = true;
        input.forceActiveFocus();
        input.selectAll();
    }

    function accept() {
        if (asking && input.text.trim().length === 0)
            return;
        const call = done;
        const text = input.text.trim();
        close();
        if (call)
            call(text);
    }

    function close() {
        open = false;
        done = null;
    }

    anchors.fill: parent
    visible: scrim.opacity > 0
    enabled: open

    Rectangle {
        id: scrim
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, 0.5)
        opacity: sheet.open ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        MouseArea { anchors.fill: parent; hoverEnabled: true; onClicked: sheet.close(); onWheel: wheel => wheel.accepted = true }
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        anchors.verticalCenterOffset: sheet.open ? 0 : 8
        width: Math.min(400, sheet.width - 32)
        height: inside.height + 44
        radius: 18
        color: Theme.surface1
        border.width: 1
        border.color: Theme.line
        opacity: scrim.opacity

        Behavior on anchors.verticalCenterOffset { enabled: Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }

        Keys.onEscapePressed: sheet.close()
        Keys.onReturnPressed: sheet.accept()
        Keys.onEnterPressed: sheet.accept()
        MouseArea { anchors.fill: parent }

        Column {
            id: inside
            x: 22
            y: 22
            width: parent.width - 44
            spacing: 12

            Text {
                width: parent.width
                wrapMode: Text.WordWrap
                text: sheet.title
                color: Theme.text
                font.pixelSize: 18
                font.weight: Font.ExtraBold
                font.letterSpacing: -0.2
            }
            Text {
                width: parent.width
                visible: sheet.message.length > 0
                wrapMode: Text.WordWrap
                lineHeight: 1.2
                text: sheet.message
                color: Theme.textDim
                font.pixelSize: 13
            }
            Rectangle {
                width: parent.width
                height: 44
                visible: sheet.asking
                radius: 12
                color: Theme.glass
                border.width: input.activeFocus ? 2 : 1
                border.color: input.activeFocus ? Theme.accent : Theme.line

                TextInput {
                    id: input
                    anchors { fill: parent; leftMargin: 14; rightMargin: 14 }
                    verticalAlignment: TextInput.AlignVCenter
                    color: Theme.text
                    selectionColor: Theme.alpha(Theme.accent, 0.45)
                    selectedTextColor: Theme.text
                    selectByMouse: true
                    clip: true
                    maximumLength: sheet.most
                    font.pixelSize: 15
                    Accessible.name: sheet.title
                    Keys.onReturnPressed: sheet.accept()
                    Keys.onEnterPressed: sheet.accept()
                    Keys.onEscapePressed: sheet.close()

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: input.text.length === 0 && input.preeditText.length === 0
                        text: sheet.placeholder
                        color: Theme.textFaint
                        font.pixelSize: 15
                    }
                }
            }
            Row {
                anchors.right: parent.right
                spacing: 8
                topPadding: 4

                TextButton { implicitHeight: 40; label: "Cancel"; onActivated: sheet.close() }
                TextButton {
                    implicitHeight: 40
                    primary: !sheet.grave
                    label: sheet.action
                    enabled: !sheet.asking || input.text.trim().length > 0
                    onActivated: sheet.accept()

                    Rectangle {
                        anchors.fill: parent
                        visible: sheet.grave
                        radius: parent.radius
                        color: "transparent"
                        border.width: 1
                        border.color: Theme.alpha(Theme.danger, 0.6)
                    }
                }
            }
        }
    }
}
