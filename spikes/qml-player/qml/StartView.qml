import QtQuick

// Where a session begins: paste a link, or let the DJ play the account's mix.
Item {
    id: start

    required property var dj
    // Shown over the music, as a sheet: tighter, and it can be closed.
    property bool sheet: false
    readonly property bool typing: field.activeFocus
    signal started()
    signal dismissed()

    function focusField() {
        field.forceActiveFocus();
        field.selectAll();
    }

    function submit() {
        const problem = dj.start(field.text);
        if (problem.length > 0) {
            trouble.text = problem;
            return;
        }
        trouble.text = "";
        field.text = "";
        field.focus = false;
        started();
    }

    implicitHeight: column.implicitHeight

    Column {
        id: column

        anchors.centerIn: parent
        width: Math.min(520, parent.width - (start.sheet ? 0 : 40))
        spacing: 0

        // A record at rest, with Kinora's lamp for a label.
        Item {
            anchors.horizontalCenter: parent.horizontalCenter
            width: start.sheet ? 0 : Math.max(96, Math.min(168, start.height * 0.2))
            height: width
            visible: !start.sheet

            Shadow { anchors.fill: parent; radius: width / 2; spread: 22; drop: 10 }
            ShaderEffect {
                readonly property real label: 0.4
                readonly property real sheen: 1
                readonly property size size: Qt.size(width, height)
                readonly property color tint: Theme.accent
                anchors.fill: parent
                fragmentShader: Theme.shader("vinyl")
            }
            Rectangle {
                anchors.centerIn: parent
                width: parent.width * 0.4
                height: width
                radius: width / 2
                gradient: Gradient {
                    GradientStop { position: 0; color: "#ffc978" }
                    GradientStop { position: 1; color: "#e8862b" }
                }
                Glyph { anchors.centerIn: parent; name: "note"; size: parent.width * 0.42; color: Theme.accentInk }
            }
        }

        Item { width: 1; height: start.sheet ? 0 : 26 }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: start.sheet ? "NEW MIX" : "KINORA DJ"
            color: Theme.accent
            font.pixelSize: 11
            font.weight: Font.Bold
            font.letterSpacing: 1.4
        }

        Item { width: 1; height: 10 }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: start.sheet ? "Start from something else" : "What should the music start from?"
            color: Theme.text
            wrapMode: Text.WordWrap
            font.pixelSize: start.sheet ? 24 : 30
            font.weight: Font.ExtraBold
            font.letterSpacing: -0.6
        }

        Item { width: 1; height: 10 }

        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: "Give the DJ a song or a playlist. It picks what comes after and mixes one track into the next."
            color: Theme.textDim
            wrapMode: Text.WordWrap
            lineHeight: 1.25
            font.pixelSize: 15
        }

        Item { width: 1; height: 26 }

        Rectangle {
            id: box
            width: parent.width
            height: 56
            radius: 16
            color: Theme.surface2
            border.width: field.activeFocus ? 2 : 1
            border.color: trouble.text.length > 0 ? Theme.danger : (field.activeFocus ? Theme.accent : Theme.line)

            Behavior on border.color { ColorAnimation { duration: Theme.fast } }

            Glyph {
                id: linkIcon
                anchors { left: parent.left; leftMargin: 18; verticalCenter: parent.verticalCenter }
                name: "link"
                size: 20
                color: field.activeFocus ? Theme.accent : Theme.textFaint
            }

            TextInput {
                id: field
                anchors { left: linkIcon.right; leftMargin: 12; right: go.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                clip: true
                selectByMouse: true
                font.pixelSize: 15
                inputMethodHints: Qt.ImhUrlCharactersOnly | Qt.ImhNoPredictiveText
                Accessible.name: "YouTube link"
                onTextEdited: trouble.text = ""
                onAccepted: start.submit()
                Keys.onEscapePressed: {
                    focus = false;
                    start.dismissed();
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: field.text.length === 0 && field.preeditText.length === 0
                    text: "Paste a YouTube link"
                    color: Theme.textFaint
                    font.pixelSize: 15
                }
            }

            // "/" jumps here.
            Rectangle {
                anchors { right: go.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
                visible: field.text.length === 0 && !field.activeFocus
                width: 22
                height: 22
                radius: 6
                color: "transparent"
                border.width: 1
                border.color: Theme.line
                Text { anchors.centerIn: parent; text: "/"; color: Theme.textFaint; font.pixelSize: 12; font.weight: Font.Bold }
            }

            TextButton {
                id: go
                anchors { right: parent.right; rightMargin: 7; verticalCenter: parent.verticalCenter }
                implicitHeight: 42
                radius: 11
                primary: true
                label: "Start"
                enabled: field.text.trim().length > 0
                onActivated: start.submit()
            }
        }

        Item {
            width: parent.width
            height: 26
            Text {
                id: trouble
                anchors { left: parent.left; leftMargin: 6; verticalCenter: parent.verticalCenter }
                color: Theme.danger
                font.pixelSize: 13
            }
        }

        Item {
            width: parent.width
            height: 20
            Rectangle { anchors { left: parent.left; right: orText.left; rightMargin: 14; verticalCenter: parent.verticalCenter } height: 1; color: Theme.line }
            Text { id: orText; anchors.centerIn: parent; text: "or"; color: Theme.textFaint; font.pixelSize: 13 }
            Rectangle { anchors { left: orText.right; leftMargin: 14; right: parent.right; verticalCenter: parent.verticalCenter } height: 1; color: Theme.line }
        }

        Item { width: 1; height: 20 }

        // My Mix.
        Rectangle {
            id: mix
            width: parent.width
            height: 72
            radius: 16
            color: Theme.alpha(Theme.accent, mixArea.containsMouse ? 0.2 : 0.13)
            border.width: activeFocus ? 2 : 1
            border.color: Theme.alpha(Theme.accent, activeFocus ? 1 : 0.32)
            scale: mixArea.pressed ? 0.985 : 1
            activeFocusOnTab: true

            Accessible.role: Accessible.Button
            Accessible.name: "Start My Mix"
            Keys.onReturnPressed: { start.dj.startMix(); start.started(); }
            Keys.onSpacePressed: { start.dj.startMix(); start.started(); }

            Behavior on color { ColorAnimation { duration: Theme.fast } }
            Behavior on scale { NumberAnimation { duration: 90 } }

            Rectangle {
                id: mixIcon
                anchors { left: parent.left; leftMargin: 14; verticalCenter: parent.verticalCenter }
                width: 44
                height: 44
                radius: 22
                color: Theme.accent
                Glyph { anchors.centerIn: parent; name: "sparkle"; size: 22; color: Theme.accentInk }
            }
            Column {
                anchors { left: mixIcon.right; leftMargin: 14; right: mixGo.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                spacing: 2
                Text { text: "Start My Mix"; color: Theme.text; font.pixelSize: 16; font.weight: Font.Bold }
                Text {
                    width: parent.width
                    text: "Songs picked for you, without an end"
                    color: Theme.textDim
                    elide: Text.ElideRight
                    font.pixelSize: 13
                }
            }
            Glyph {
                id: mixGo
                anchors { right: parent.right; rightMargin: 18; verticalCenter: parent.verticalCenter }
                name: "arrow"
                size: 20
                color: Theme.accent
            }
            MouseArea {
                id: mixArea
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: { start.dj.startMix(); start.started(); }
            }
        }

        Item { width: 1; height: start.sheet ? 0 : 30; visible: !start.sheet }

        // The keys, said once, where a new listener looks first.
        Row {
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 16
            visible: !start.sheet && start.height > 620 && column.width > 440

            component Key: Row {
                property string cap
                property string does
                spacing: 6
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(22, capText.implicitWidth + 12)
                    height: 22
                    radius: 6
                    color: Theme.glass
                    Text { id: capText; anchors.centerIn: parent; text: parent.parent.cap; color: Theme.textDim; font.pixelSize: 11; font.weight: Font.Bold }
                }
                Text { anchors.verticalCenter: parent.verticalCenter; text: parent.does; color: Theme.textFaint; font.pixelSize: 12 }
            }

            Key { cap: "Space"; does: "play, pause" }
            Key { cap: "← →"; does: "seek" }
            Key { cap: "N"; does: "next" }
            Key { cap: "P"; does: "previous" }
        }
    }
}
