import QtQuick

// Who to send to, over everything: the people the listener talks to and
// follows, or anyone found by name. Opened with a song (it is sent to who is
// picked) or without (a conversation with them is opened).
Item {
    id: sheet

    required property var social
    required property var chats
    property bool open: false
    // The song to send; null for a new message.
    property var song: null
    property string query: ""
    property var friends: []
    property var found: []
    property bool looking: false
    // Who it is being sent to.
    property string sending: ""
    property int asked: 0
    readonly property bool typing: open
    // Without a song: who to write to.
    signal picked(var user)

    // The people to offer: those already written to first, then the rest who are followed.
    readonly property var offered: {
        if (query.trim().length > 0)
            return found;
        const seen = {};
        const out = [];
        for (const c of chats.inbox) {
            if (!seen[c.with.name]) {
                seen[c.with.name] = true;
                out.push(c.with);
            }
        }
        for (const f of friends) {
            if (!seen[f.name]) {
                seen[f.name] = true;
                out.push(f);
            }
        }
        return out;
    }

    function openFor(song) {
        sheet.song = song || null;
        query = "";
        field.text = "";
        found = [];
        sending = "";
        open = true;
        chats.want();
        field.forceActiveFocus();
        if (social.me)
            social.get(social.user(social.me.name) + "/following", (ok, data) => { if (ok) friends = data; });
    }
    function close() {
        open = false;
    }
    function search() {
        const words = query.trim();
        const ticket = ++asked;
        if (words.length === 0) {
            found = [];
            looking = false;
            return;
        }
        looking = true;
        social.get("/v1/users/search?q=" + encodeURIComponent(words), (ok, data) => {
            if (ticket !== asked)
                return;
            looking = false;
            found = ok ? data : [];
        });
    }
    function pick(user) {
        if (sending.length > 0)
            return;
        if (!song) {
            close();
            picked(user);
            return;
        }
        sending = user.name;
        chats.sendSong(user, song, ok => {
            sending = "";
            if (ok)
                close();
        });
    }

    anchors.fill: parent
    visible: scrim.opacity > 0
    enabled: open

    Timer { id: wait; interval: 260; onTriggered: sheet.search() }

    Rectangle {
        id: scrim
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, 0.5)
        opacity: sheet.open ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        MouseArea { anchors.fill: parent; acceptedButtons: Qt.AllButtons; hoverEnabled: true; onClicked: sheet.close(); onWheel: wheel => wheel.accepted = true }
    }

    Rectangle {
        id: card
        anchors.centerIn: parent
        width: Math.min(420, parent.width - 32)
        height: Math.min(540, parent.height - 48)
        radius: 20
        color: Theme.surface2
        border.width: 1
        border.color: Theme.line
        opacity: sheet.open ? 1 : 0
        scale: sheet.open ? 1 : 0.97
        Behavior on opacity { NumberAnimation { duration: Theme.fast } }
        Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

        MouseArea { anchors.fill: parent; hoverEnabled: true }
        Keys.onEscapePressed: sheet.close()

        Text { id: title; x: 20; y: 18; text: sheet.song ? "Send to" : "New message"; color: Theme.text; font.pixelSize: 18; font.weight: Font.ExtraBold }
        LibraryButton { anchors { right: parent.right; rightMargin: 12; verticalCenter: title.verticalCenter } icon: "close"; hint: "Close"; size: 32; iconSize: 16; quiet: true; onActivated: sheet.close() }

        // The song that goes.
        Text {
            id: what
            anchors { top: title.bottom; topMargin: 4; left: parent.left; leftMargin: 20; right: parent.right; rightMargin: 20 }
            visible: sheet.song !== null
            elide: Text.ElideRight
            text: sheet.song ? sheet.song.title + " · " + sheet.song.artist : ""
            color: Theme.textDim
            font.pixelSize: 13
        }

        Rectangle {
            id: box
            anchors { top: what.visible ? what.bottom : title.bottom; topMargin: 14; left: parent.left; leftMargin: 16; right: parent.right; rightMargin: 16 }
            height: 40
            radius: 20
            color: Theme.glass
            border.width: field.activeFocus ? 2 : 1
            border.color: field.activeFocus ? Theme.accent : Theme.line
            LibraryIcon { id: lens; x: 13; anchors.verticalCenter: parent.verticalCenter; name: "search"; size: 17; color: Theme.textFaint }
            TextInput {
                id: field
                anchors { left: lens.right; leftMargin: 9; right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                selectByMouse: true
                clip: true
                maximumLength: 40
                font.pixelSize: 14
                Accessible.name: "Search people"
                onTextEdited: {
                    sheet.query = text;
                    if (text.trim().length === 0)
                        sheet.search();
                    else
                        wait.restart();
                }
                Keys.onEscapePressed: sheet.close()
                Keys.onReturnPressed: if (sheet.offered.length > 0) sheet.pick(sheet.offered[0])
                Text { anchors.verticalCenter: parent.verticalCenter; visible: field.text.length === 0 && field.preeditText.length === 0; text: "Search people"; color: Theme.textFaint; font.pixelSize: 14 }
            }
        }

        ListView {
            SmoothScroll {}
            id: list
            anchors { top: box.bottom; topMargin: 8; bottom: parent.bottom; bottomMargin: 10; left: parent.left; leftMargin: 8; right: parent.right; rightMargin: 8 }
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: sheet.offered
            delegate: PersonRow {
                id: row
                required property var modelData
                width: list.width
                user: modelData
                onPicked: sheet.pick(modelData)
                Spinner { anchors.verticalCenter: parent.verticalCenter; size: 18; visible: sheet.sending === row.modelData.name }
                LibraryIcon { anchors.verticalCenter: parent.verticalCenter; visible: sheet.sending !== row.modelData.name; name: "send"; size: 17; color: Theme.textFaint }
                Item { width: 4; height: 1 }
            }
        }
        Column {
            anchors.centerIn: list
            width: list.width - 48
            visible: sheet.offered.length === 0 && !sheet.looking
            spacing: 6
            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: sheet.query.trim().length > 0 ? "search" : "people"; size: 32; color: Theme.textFaint }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: sheet.query.trim().length > 0 ? "No one by that name" : "No friends here yet"
                color: Theme.text
                font.pixelSize: 15
                font.weight: Font.Bold
            }
            Text {
                width: parent.width
                visible: sheet.query.trim().length === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: "Search for someone by their Kinora name."
                color: Theme.textFaint
                font.pixelSize: 13
            }
        }
    }
}
