import QtQuick

// The two steps of an email, for the Kinora account: the address, then the
// 6 digits mailed to it. Signed out, they sign this computer in with the
// account that has the email; signed in, they put the email on the account.
Column {
    id: steps

    required property var connect
    // Under the address, before anything is sent.
    property string note
    // The button of the second step.
    property string confirm: "Confirm"
    readonly property bool typing: address.activeFocus || digits.activeFocus
    readonly property bool sent: connect.mailSent.length > 0
    readonly property bool ready: sent ? digits.text.length === 6 : /^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(address.text.trim())

    function go() {
        if (!ready || connect.mailBusy)
            return;
        if (sent)
            connect.mailConfirm(digits.text);
        else
            connect.mailSend(address.text.trim());
    }
    function take() {
        (sent ? digits : address).forceActiveFocus();
    }
    function reset() {
        address.text = "";
        digits.text = "";
        connect.mailReset();
    }

    spacing: 8
    onSentChanged: {
        digits.text = "";
        if (visible)
            take();
    }

    Row {
        width: parent.width
        spacing: 8

        Rectangle {
            width: parent.width - button.width - 8
            height: 44
            radius: 12
            color: Theme.glass
            border.width: steps.typing ? 2 : 1
            border.color: steps.typing ? Theme.accent : Theme.line
            Behavior on border.color { ColorAnimation { duration: Theme.fast } }

            TextInput {
                id: address
                anchors { fill: parent; leftMargin: 14; rightMargin: 14 }
                visible: !steps.sent
                verticalAlignment: TextInput.AlignVCenter
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                selectByMouse: true
                clip: true
                maximumLength: 254
                inputMethodHints: Qt.ImhEmailCharactersOnly | Qt.ImhNoAutoUppercase | Qt.ImhNoPredictiveText
                font.pixelSize: 14
                enabled: !steps.connect.mailBusy
                Accessible.name: "Email"
                onTextEdited: if (steps.connect.mailError.length > 0) steps.connect.mailReset()
                Keys.onReturnPressed: steps.go()
                Keys.onEnterPressed: steps.go()
                Text { anchors.verticalCenter: parent.verticalCenter; visible: address.text.length === 0 && address.preeditText.length === 0; text: "you@example.com"; color: Theme.textFaint; font.pixelSize: 14 }
            }
            TextInput {
                id: digits
                anchors { fill: parent; leftMargin: 14; rightMargin: 14 }
                visible: steps.sent
                verticalAlignment: TextInput.AlignVCenter
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                selectByMouse: true
                maximumLength: 6
                validator: RegularExpressionValidator { regularExpression: /[0-9]{0,6}/ }
                inputMethodHints: Qt.ImhDigitsOnly
                font.pixelSize: 18
                font.weight: Font.DemiBold
                font.letterSpacing: 5
                font.family: "monospace"
                enabled: !steps.connect.mailBusy
                Accessible.name: "The code from the email"
                Keys.onReturnPressed: steps.go()
                Keys.onEnterPressed: steps.go()
                Text { anchors.verticalCenter: parent.verticalCenter; visible: digits.text.length === 0 && digits.preeditText.length === 0; text: "6-digit code"; color: Theme.textFaint; font.pixelSize: 14 }
            }
        }

        TextButton {
            id: button
            implicitHeight: 44
            primary: true
            label: steps.connect.mailBusy ? (steps.sent ? "Checking…" : "Sending…") : (steps.sent ? steps.confirm : "Send code")
            enabled: steps.ready && !steps.connect.mailBusy
            onActivated: steps.go()
        }
    }

    Text {
        width: parent.width
        visible: text.length > 0
        wrapMode: Text.WordWrap
        lineHeight: 1.15
        text: steps.connect.mailError.length > 0 ? steps.connect.mailError
            : (steps.sent ? "Code sent to " + steps.connect.mailSent + ". It works for 10 minutes." : steps.note)
        color: steps.connect.mailError.length > 0 ? Theme.danger : Theme.textFaint
        font.pixelSize: 12
    }

    Text {
        visible: steps.sent && !steps.connect.mailBusy
        text: "Use another email"
        color: anotherArea.containsMouse ? Theme.text : Theme.textDim
        font.pixelSize: 12
        font.weight: Font.DemiBold
        MouseArea { id: anotherArea; anchors { fill: parent; margins: -6 } hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: { steps.reset(); address.forceActiveFocus(); } }
    }
}
