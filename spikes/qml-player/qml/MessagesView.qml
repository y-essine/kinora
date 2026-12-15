import QtQuick

// Messages: the conversations on one side, the one that is open on the
// other. Friends send each other words and songs; a song plays from its
// bubble. Messages from people the listener does not follow wait under
// Requests until they are accepted.
Item {
    id: messages

    required property var social
    required property var chats
    required property var mine
    required property var view
    required property var ask
    property bool active: false
    signal settingsRequested()
    signal profileRequested(string name)
    // "New message": pick someone.
    signal composeRequested()

    readonly property bool split: width >= 820
    readonly property bool typing: chat.item !== null && chat.item.typing
    // The requests are listed, not the inbox.
    property bool requests: false
    property string openId: ""
    readonly property var open: openId.length > 0 ? chats.find(openId) : null
    readonly property var rows: requests ? chats.requests : chats.inbox

    function show(conversation) {
        requests = conversation.request === true;
        openId = conversation.id;
    }
    // Opens the conversation with someone (from their profile, or the picker).
    function openWith(person) {
        chats.withUser(person.name, conversation => {
            if (!conversation)
                return;
            // (One without a message yet is not listed by the server: kept here so it shows.)
            if (!chats.find(conversation.id))
                chats.keep(conversation);
            show(conversation);
        });
    }

    onActiveChanged: if (active) { if (chats.wanted) chats.refresh(); else chats.want(); }
    Component.onCompleted: if (active) chats.want()
    onRequestsChanged: if (open && open.request !== requests) openId = ""
    // (A request that was accepted is in the inbox now.)
    onOpenChanged: if (open && open.request !== requests) requests = open.request === true

    // ----------------------------------------------------------- signed out
    Column {
        anchors.centerIn: parent
        width: Math.min(400, parent.width - 48)
        visible: !messages.social.signedIn
        spacing: 10
        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "chat"; size: 44; color: Theme.textFaint }
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: "Send songs to friends"; color: Theme.text; font.pixelSize: 20; font.weight: Font.ExtraBold }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            lineHeight: 1.2
            text: "Sign in to your Kinora account to message friends and send each other songs."
            color: Theme.textDim
            font.pixelSize: 14
        }
        Item { width: 1; height: 4 }
        TextButton { anchors.horizontalCenter: parent.horizontalCenter; primary: true; label: "Sign in to Kinora"; onActivated: messages.settingsRequested() }
    }

    // ------------------------------------------------------- conversations
    Item {
        id: lists
        width: messages.split ? 340 : parent.width
        height: parent.height
        visible: messages.social.signedIn && (messages.split || messages.openId.length === 0)

        Item {
            id: head
            x: messages.view.gutter
            y: 6
            width: parent.width - x - (messages.split ? 14 : messages.view.gutter)
            height: 42

            LibraryButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: messages.requests
                icon: "back"
                hint: "Messages"
                size: 36
                solid: true
                onActivated: messages.requests = false
            }
            Text {
                x: messages.requests ? 46 : 0
                anchors.verticalCenter: parent.verticalCenter
                text: messages.requests ? "Requests" : "Messages"
                color: Theme.text
                font.pixelSize: 22
                font.weight: Font.ExtraBold
                font.letterSpacing: -0.4
            }
            LibraryButton {
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                visible: !messages.requests
                icon: "plus"
                hint: "New message"
                size: 36
                solid: true
                onActivated: messages.composeRequested()
            }
        }

        ListView {
            SmoothScroll {}
            id: list
            anchors { top: head.bottom; topMargin: 10; bottom: parent.bottom }
            x: messages.view.gutter - 8
            width: head.width + 16
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: messages.rows

            header: Column {
                width: list.width
                // The requests that wait, over the inbox.
                Rectangle {
                    width: parent.width
                    height: visible ? 52 : 0
                    visible: !messages.requests && messages.chats.requests.length > 0
                    radius: 12
                    color: waitArea.containsMouse ? Theme.glass : "transparent"
                    LibraryIcon { id: waitIcon; x: 20; anchors.verticalCenter: parent.verticalCenter; name: "mail"; size: 20; color: Theme.accent }
                    Text { anchors { left: waitIcon.right; leftMargin: 24; verticalCenter: parent.verticalCenter } text: "Requests"; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
                    Rectangle {
                        anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                        width: Math.max(22, waitText.implicitWidth + 12)
                        height: 22
                        radius: 11
                        color: Theme.accent
                        Text { id: waitText; anchors.centerIn: parent; text: messages.chats.requests.length; color: Theme.accentInk; font.pixelSize: 12; font.weight: Font.Bold }
                    }
                    MouseArea { id: waitArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: messages.requests = true }
                }
                Text {
                    width: parent.width
                    visible: messages.requests && messages.chats.requests.length > 0
                    leftPadding: 10
                    rightPadding: 10
                    bottomPadding: 8
                    wrapMode: Text.WordWrap
                    lineHeight: 1.15
                    text: "From people you don’t follow. They only see that you’ve read a message once you accept."
                    color: Theme.textFaint
                    font.pixelSize: 12
                }
            }

            delegate: PersonRow {
                id: row
                required property var modelData
                width: list.width
                user: modelData.with
                note: messages.chats.preview(modelData, messages.social.me)
                on: messages.openId === modelData.id
                onPicked: messages.show(modelData)

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 5
                    Text {
                        anchors.right: parent.right
                        text: row.modelData.last ? messages.chats.when(row.modelData.last.at) : ""
                        color: row.modelData.unread > 0 ? Theme.accent : Theme.textFaint
                        font.pixelSize: 11
                    }
                    Rectangle {
                        anchors.right: parent.right
                        visible: row.modelData.unread > 0
                        width: Math.max(18, unreadText.implicitWidth + 10)
                        height: 18
                        radius: 9
                        color: Theme.accent
                        Text { id: unreadText; anchors.centerIn: parent; text: row.modelData.unread; color: Theme.accentInk; font.pixelSize: 11; font.weight: Font.Bold }
                    }
                }
            }
        }

        Column {
            anchors.centerIn: list
            width: Math.min(280, list.width - 32)
            visible: messages.rows.length === 0 && (messages.requests || messages.chats.requests.length === 0)
            spacing: 8
            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: messages.chats.unreachable ? "alert" : (messages.requests ? "mail" : "send"); size: 36; color: Theme.textFaint }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                text: messages.chats.unreachable ? "Can’t reach Kinora" : (messages.requests ? "No requests" : "No messages yet")
                color: Theme.text
                font.pixelSize: 16
                font.weight: Font.Bold
            }
            Text {
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                lineHeight: 1.2
                text: messages.chats.unreachable ? "Check the connection and try again."
                    : (messages.requests ? "Messages from people you don’t follow wait here." : "Send a friend a song, or just say hi.")
                color: Theme.textFaint
                font.pixelSize: 13
            }
            TextButton {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: !messages.requests && !messages.chats.unreachable
                implicitHeight: 36
                label: "New message"
                onActivated: messages.composeRequested()
            }
        }
        Rectangle { visible: messages.split; anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }
    }

    // ------------------------------------------------------------ the chat
    Item {
        x: messages.split ? lists.width : 0
        width: parent.width - x
        height: parent.height
        visible: messages.social.signedIn && (messages.split || messages.openId.length > 0)

        // (Made when a conversation is first opened, kept from then on.)
        Loader {
            id: chat
            // (Inside the component, `messages` is the pane's own list: this view goes by this name.)
            readonly property var host: messages
            property bool once: false
            readonly property bool wanted: messages.open !== null
            onWantedChanged: if (wanted) once = true
            Component.onCompleted: if (wanted) once = true
            anchors.fill: parent
            active: once
            visible: wanted
            sourceComponent: ChatPane {
                social: chat.host.social
                chats: chat.host.chats
                mine: chat.host.mine
                view: chat.host.view
                ask: chat.host.ask
                conversation: chat.host.open
                active: chat.host.active && chat.visible
                narrow: !chat.host.split
                onClosed: chat.host.openId = ""
                onProfileRequested: name => chat.host.profileRequested(name)
            }
        }

        Column {
            anchors.centerIn: parent
            visible: messages.open === null && messages.split
            spacing: 8
            LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "chat"; size: 40; color: Theme.textFaint }
            Text { anchors.horizontalCenter: parent.horizontalCenter; text: "Pick a conversation"; color: Theme.textDim; font.pixelSize: 15; font.weight: Font.DemiBold }
        }
    }
}
