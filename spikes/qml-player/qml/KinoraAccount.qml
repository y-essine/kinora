import QtQuick

// Settings' part for the Kinora account (not YouTube's): signed out, how to
// pair this computer with the phone and where the code goes, or, with no
// other device at hand, the account's email and the code mailed to it;
// signed in, who it is, this device's name (which the other devices show),
// the email that gets back in, and the way out.
Column {
    id: account

    required property var connect
    // The sheet is open: the field is ready, and an old error is gone.
    property bool active: false
    readonly property bool typing: code.activeFocus || rename.activeFocus || finding.typing || adding.typing
    property bool renaming: false
    // Signed out: the email's two steps are shown, not the pairing code.
    property bool byEmail: false
    // Signed in: the email's row is open.
    property bool emailing: false

    function submit() {
        if (code.text.length === 6 && !connect.pairing)
            connect.pair(code.text);
    }

    spacing: 0
    visible: connect.available
    onActiveChanged: {
        if (!active) {
            renaming = false;
            emailing = false;
            connect.clearPairError();
            if (!connect.mailBusy && connect.mailSent.length === 0)
                connect.mailReset();
        }
    }

    Connections {
        target: account.connect
        function onSignedInChanged() {
            code.text = "";
            account.renaming = false;
            account.byEmail = false;
            account.emailing = false;
            finding.reset();
            adding.reset();
        }
        // (Added: the row closes on the new address.)
        function onEmailChanged() { account.emailing = false; adding.reset(); }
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

            // The email that finds the account again, and the way to add or change it.
            Rectangle {
                visible: account.connect.signedIn
                width: parent.width
                height: 52
                radius: 12
                color: emailArea.containsMouse ? Theme.glassHover : Theme.glass
                Behavior on color { ColorAnimation { duration: Theme.fast } }

                LibraryIcon { id: envelope; x: 12; anchors.verticalCenter: parent.verticalCenter; name: "mail"; size: 20; color: Theme.textDim }
                Column {
                    anchors { left: envelope.right; leftMargin: 10; right: chevron.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                    spacing: 2
                    Text {
                        width: parent.width
                        elide: Text.ElideMiddle
                        text: account.connect.email.length > 0 ? account.connect.email : "Add your email"
                        color: Theme.text
                        font.pixelSize: 14
                    }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: account.connect.email.length > 0 ? "Gets you back in. Click to change it." : "Gets you back in if your devices sign out."
                        color: Theme.textFaint
                        font.pixelSize: 11
                    }
                }
                LibraryIcon {
                    id: chevron
                    anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
                    name: "forward"
                    size: 18
                    color: Theme.textFaint
                    rotation: account.emailing ? 90 : 0
                    Behavior on rotation { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }
                }
                MouseArea {
                    id: emailArea
                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        account.emailing = !account.emailing;
                        if (account.emailing)
                            adding.take();
                        else
                            adding.reset();
                    }
                }
            }
            EmailSteps {
                id: adding
                visible: account.connect.signedIn && account.emailing
                width: parent.width
                connect: account.connect
                note: "We’ll send it a code to check it’s yours."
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
                text: account.byEmail ? "Find your account" : "Pair with your phone"
                color: Theme.text
                font.pixelSize: 15
                font.weight: Font.DemiBold
            }
            Text {
                visible: !account.connect.signedIn
                width: parent.width
                wrapMode: Text.WordWrap
                lineHeight: 1.2
                text: account.byEmail
                    ? "Type the email you added to your account. We’ll send it a code, and this computer joins your devices."
                    : "In Kinora on your iPhone, open Settings › Accounts and add a device: it shows a 6-character code. Type it here. This computer then joins your devices: each sees what the others play, controls them, and the music moves between them."
                color: Theme.textFaint
                font.pixelSize: 12
            }

            Row {
                visible: !account.connect.signedIn && !account.byEmail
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

            EmailSteps {
                id: finding
                visible: !account.connect.signedIn && account.byEmail
                width: parent.width
                connect: account.connect
                confirm: "Sign in"
            }

            Text {
                visible: !account.connect.signedIn && !account.byEmail && account.connect.pairError.length > 0
                width: parent.width
                wrapMode: Text.WordWrap
                text: account.connect.pairError
                color: Theme.danger
                font.pixelSize: 12
            }

            // The other way in.
            Text {
                visible: !account.connect.signedIn && !account.connect.mailBusy && !account.connect.pairing
                text: account.byEmail ? "Use a code from another device" : "No other device? Use your email"
                color: otherArea.containsMouse ? Theme.text : Theme.textDim
                font.pixelSize: 12
                font.weight: Font.DemiBold
                MouseArea {
                    id: otherArea
                    anchors { fill: parent; margins: -6 }
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        account.byEmail = !account.byEmail;
                        account.connect.clearPairError();
                        finding.reset();
                        if (account.byEmail)
                            finding.take();
                        else
                            code.forceActiveFocus();
                    }
                }
            }
        }
    }
}
