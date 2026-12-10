import QtQuick

// Settings' part for the Kinora account (not YouTube's): signed out, how to
// pair this computer with the phone and where the code goes; signed in, who
// it is, this device's name (which the other devices show) and the way out.
Column {
    id: account

    required property var connect
    // The sheet is open: the field is ready, and an old error is gone.
    property bool active: false
    readonly property bool typing: code.activeFocus || rename.activeFocus
    property bool renaming: false

    function submit() {
        if (code.text.length === 6 && !connect.pairing)
            connect.pair(code.text);
    }

    spacing: 0
    visible: connect.available
    onActiveChanged: {
        if (!active) {
            renaming = false;
            connect.clearPairError();
        }
    }

    Connections {
        target: account.connect
        function onSignedInChanged() { code.text = ""; account.renaming = false; }
    }

    Rectangle {
        width: parent.width
        height: inside.height + 28
        radius: 14
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line

        Column {
            id: inside
            x: 14
            y: 14
            width: parent.width - 28
            spacing: 12

            // ------------------------------------------------ signed in
            Row {
                visible: account.connect.signedIn
                spacing: 12
                Rectangle {
                    width: 38
                    height: 38
                    radius: 19
                    color: Theme.alpha(Theme.accent, 0.2)
                    Text {
                        anchors.centerIn: parent
                        text: account.connect.userName.charAt(0).toUpperCase()
                        color: Theme.accent
                        font.pixelSize: 17
                        font.weight: Font.Bold
                    }
                }
                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: inside.width - 50
                    spacing: 2
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: account.connect.userName
                        color: Theme.text
                        font.pixelSize: 15
                        font.weight: Font.DemiBold
                    }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: account.connect.live ? "Connected: your devices see this computer" : "Signed in · connecting…"
                        color: Theme.textFaint
                        font.pixelSize: 12
                    }
                }
            }

            // This device's name, and its pencil.
            Rectangle {
                visible: account.connect.signedIn
                width: parent.width
                height: 44
                radius: 12
                color: Theme.glass
                border.width: rename.activeFocus ? 2 : 0
                border.color: Theme.accent

                LibraryIcon { id: computer; x: 12; anchors.verticalCenter: parent.verticalCenter; name: "laptop"; size: 20; color: Theme.textDim }
                Text {
                    anchors { left: computer.right; leftMargin: 10; right: pencil.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                    visible: !account.renaming
                    elide: Text.ElideRight
                    text: account.connect.deviceName
                    color: Theme.text
                    font.pixelSize: 14
                }
                TextInput {
                    id: rename
                    anchors { left: computer.right; leftMargin: 10; right: pencil.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                    visible: account.renaming
                    color: Theme.text
                    selectionColor: Theme.alpha(Theme.accent, 0.45)
                    selectedTextColor: Theme.text
                    clip: true
                    selectByMouse: true
                    maximumLength: 40
                    font.pixelSize: 14
                    Accessible.name: "This device's name"
                    function done() {
                        const name = text.trim();
                        if (name.length > 0 && name !== account.connect.deviceName)
                            account.connect.rename(name);
                        account.renaming = false;
                    }
                    Keys.onReturnPressed: done()
                    Keys.onEnterPressed: done()
                    Keys.onEscapePressed: event => { account.renaming = false; event.accepted = true; }
                }
                LibraryButton {
                    id: pencil
                    anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
                    icon: account.renaming ? "check" : "edit"
                    hint: account.renaming ? "Save the name" : "Rename this device"
                    size: 32
                    iconSize: 16
                    quiet: true
                    onActivated: {
                        if (account.renaming) {
                            rename.done();
                        } else {
                            rename.text = account.connect.deviceName;
                            account.renaming = true;
                            rename.forceActiveFocus();
                            rename.selectAll();
                        }
                    }
                }
            }

            LibraryButton {
                visible: account.connect.signedIn
                icon: "close"
                label: "Sign out"
                size: 32
                iconSize: 15
                onActivated: account.connect.signOut()
            }

            // ----------------------------------------------- signed out
            Text {
                visible: !account.connect.signedIn
                width: parent.width
                text: "Pair with your phone"
                color: Theme.text
                font.pixelSize: 15
                font.weight: Font.DemiBold
            }
            Text {
                visible: !account.connect.signedIn
                width: parent.width
                wrapMode: Text.WordWrap
                lineHeight: 1.2
                text: "In Kinora on your iPhone, open Settings › Accounts and add a device: it shows a 6-character code. Type it here. This computer then joins your devices: each sees what the others play, controls them, and the music moves between them."
                color: Theme.textFaint
                font.pixelSize: 12
            }

            Row {
                visible: !account.connect.signedIn
                spacing: 8

                Rectangle {
                    width: inside.width - pairButton.width - 8
                    height: 44
                    radius: 12
                    color: Theme.glass
                    border.width: code.activeFocus ? 2 : 1
                    border.color: code.activeFocus ? Theme.accent : Theme.line
                    Behavior on border.color { ColorAnimation { duration: Theme.fast } }

                    TextInput {
                        id: code
                        anchors { fill: parent; leftMargin: 14; rightMargin: 14 }
                        verticalAlignment: TextInput.AlignVCenter
                        color: Theme.text
                        selectionColor: Theme.alpha(Theme.accent, 0.45)
                        selectedTextColor: Theme.text
                        selectByMouse: true
                        maximumLength: 6
                        validator: RegularExpressionValidator { regularExpression: /[A-Za-z0-9]{0,6}/ }
                        inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhUppercaseOnly
                        font.pixelSize: 18
                        font.weight: Font.DemiBold
                        font.capitalization: Font.AllUppercase
                        font.letterSpacing: 5
                        font.family: "monospace"
                        enabled: !account.connect.pairing
                        Accessible.name: "Pairing code"
                        onTextEdited: account.connect.clearPairError()
                        Keys.onReturnPressed: account.submit()
                        Keys.onEnterPressed: account.submit()

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: code.text.length === 0 && code.preeditText.length === 0
                            text: "Code"
                            color: Theme.textFaint
                            font.pixelSize: 14
                        }
                    }
                }

                TextButton {
                    id: pairButton
                    implicitHeight: 44
                    primary: true
                    label: account.connect.pairing ? "Pairing…" : "Pair"
                    enabled: code.text.length === 6 && !account.connect.pairing
                    onActivated: account.submit()
                }
            }

            Text {
                visible: !account.connect.signedIn && account.connect.pairError.length > 0
                width: parent.width
                wrapMode: Text.WordWrap
                text: account.connect.pairError
                color: Theme.danger
                font.pixelSize: 12
            }
        }
    }
}
