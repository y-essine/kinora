import QtQuick

// One conversation: its messages, the newest at the bottom, and the field
// to answer. A song that was sent is a card that plays it. A request (from
// someone the listener does not follow) is answered first: Accept or Delete.
Item {
    id: pane

    required property var social
    required property var chats
    required property var mine
    required property var view
    required property var ask
    // The Conversation that is open; null for none.
    property var conversation: null
    property bool active: false
    // No list beside it: a Back button leads to it.
    property bool narrow: false
    readonly property string cid: conversation ? conversation.id : ""
    readonly property var them: conversation ? conversation.with : ({ name: "", seed: "" })
    readonly property string myId: social.me ? social.me.id : ""
    readonly property bool typing: field.activeFocus
    // Message each, oldest first; one being sent has { pending } or { failed }, and a negative id.
    property var messages: []
    // "loading", "ready", "error"
    property string phase: "loading"
    // There may be older ones than the first shown.
    property bool more: false
    property bool older: false
    property int asked: 0
    property int drafts: 0
    signal closed()
    signal profileRequested(string name)

    function load() {
        const ticket = ++asked;
        messages = [];
        more = false;
        if (cid.length === 0)
            return;
        phase = "loading";
        social.get("/v1/conversations/" + cid + "/messages?limit=50", (ok, data) => {
            if (ticket !== asked)
                return;
            phase = ok ? "ready" : "error";
            if (!ok)
                return;
            messages = data;
            more = data.length >= 50;
            list.positionViewAtEnd();
            seenAll();
        });
    }
    function loadOlder() {
        const first = messages.find(m => m.id > 0);
        if (!more || older || !first)
            return;
        older = true;
        const ticket = asked;
        social.get("/v1/conversations/" + cid + "/messages?limit=50&before=" + first.id, (ok, data) => {
            older = false;
            if (ticket !== asked || !ok)
                return;
            more = data.length >= 50;
            // (The view stays on the message it was on.)
            const from = list.count;
            messages = data.concat(messages);
            list.positionViewAtIndex(list.count - from, ListView.Beginning);
        });
    }
    // Tells the server the newest message was seen, while the chat is looked at.
    function seenAll() {
        if (!active || !conversation || conversation.request)
            return;
        for (let i = messages.length - 1; i >= 0; i--) {
            if (messages[i].id > 0) {
                chats.read(cid, messages[i].id);
                return;
            }
        }
    }

    function send(text, track) {
        const draft = { id: -(++drafts), conversation: cid, author: myId, at: Date.now(), text: text.length > 0 ? text : null, track: track, kind: track ? "track" : "text", pending: true };
        messages = messages.concat([draft]);
        list.positionViewAtEnd();
        deliver(draft);
    }
    function deliver(draft) {
        const into = cid;
        chats.send(into, draft.text || "", draft.track, (message, why) => {
            if (into !== cid)
                return;
            // (The socket may have brought it first: once is enough.)
            const rest = messages.filter(m => m.id !== draft.id && !(message && m.id === message.id));
            messages = message ? rest.concat([message]) : messages.map(m => m.id === draft.id ? Object.assign({}, m, { pending: false, failed: true }) : m);
            if (!message)
                social.said(why);
        });
    }
    function retry(draft) {
        messages = messages.map(m => m.id === draft.id ? Object.assign({}, m, { pending: true, failed: false }) : m);
        deliver(draft);
    }
    function submit() {
        const text = field.text.trim();
        if (text.length === 0 || cid.length === 0)
            return;
        field.text = "";
        send(text.slice(0, 2000), null);
    }

    function menu(anchor) {
        const person = them;
        const id = cid;
        actions.openFor(anchor, [
            { icon: "person", label: "View profile", act: () => pane.profileRequested(person.name) },
            { icon: "trash", label: "Delete conversation", grave: true, act: () => pane.ask.confirm("Delete the conversation with " + pane.social.shown(person) + "?",
                "It is removed for you only.", "Delete conversation", () => pane.chats.remove(id, ok => { if (ok) pane.closed(); }), true) }
        ]);
    }

    onCidChanged: {
        field.text = "";
        load();
    }
    onActiveChanged: if (active) seenAll()

    Connections {
        target: pane.chats
        function onArrived(message) {
            if (message.conversation !== pane.cid || pane.messages.some(m => m.id === message.id))
                return;
            // (From another device of the listener's, the draft here is the same message.)
            const end = list.atYEnd;
            pane.messages = pane.messages.concat([message]);
            if (end || message.author === pane.myId)
                list.positionViewAtEnd();
            pane.seenAll();
        }
    }
    // (The socket came back: what was missed in between.)
    Connections {
        target: pane.social
        function onRefreshed() {
            if (pane.cid.length > 0 && pane.phase !== "loading")
                pane.load();
        }
    }

    // ------------------------------------------------------------ who
    Item {
        id: head
        x: pane.view.gutter
        y: 6
        width: parent.width - pane.view.gutter * 2
        height: 48

        LibraryButton { id: back; anchors.verticalCenter: parent.verticalCenter; visible: pane.narrow; icon: "back"; hint: "Back"; size: 36; solid: true; onActivated: pane.closed() }
        Avatar { id: face; x: back.visible ? 46 : 0; anchors.verticalCenter: parent.verticalCenter; user: pane.them; size: 40 }
        Column {
            anchors { left: face.right; leftMargin: 12; right: dots.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
            spacing: 1
            Text { width: parent.width; elide: Text.ElideRight; text: pane.social.shown(pane.them); color: Theme.text; font.pixelSize: 16; font.weight: Font.Bold }
            Text { width: parent.width; elide: Text.ElideRight; text: "@" + pane.them.name; color: Theme.textDim; font.pixelSize: 12 }
        }
        MouseArea { anchors { fill: parent; rightMargin: 44; leftMargin: back.visible ? 46 : 0 } cursorShape: Qt.PointingHandCursor; onClicked: pane.profileRequested(pane.them.name) }
        LibraryButton { id: dots; anchors { right: parent.right; verticalCenter: parent.verticalCenter } icon: "more"; hint: "More"; size: 36; iconSize: 18; onActivated: pane.menu(dots) }
    }
    Rectangle { anchors { top: head.bottom; topMargin: 6; left: parent.left; right: parent.right } height: 1; color: Theme.line }

    // ------------------------------------------------------ the messages
    ListView {
        SmoothScroll {}
        id: list
        anchors { top: head.bottom; topMargin: 7; bottom: foot.top; left: parent.left; right: parent.right }
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        topMargin: 12
        bottomMargin: 8
        spacing: 3
        model: pane.messages
        onContentYChanged: if (atYBeginning && pane.phase === "ready") pane.loadOlder()

        delegate: Item {
            id: line
            required property var modelData
            required property int index
            readonly property bool own: modelData.author === pane.myId
            readonly property var before: index > 0 ? pane.messages[index - 1] : null
            // A new day, or a pause: the time is said again.
            readonly property bool stamped: !before || modelData.at - before.at > 20 * 60000
            // The newest of the listener's that the other side has read.
            readonly property bool seenHere: own && pane.conversation && pane.conversation.seen === modelData.id
            width: list.width
            height: column.height

            Column {
                id: column
                x: pane.view.gutter
                width: parent.width - pane.view.gutter * 2
                spacing: 3

                Text {
                    width: parent.width
                    visible: line.stamped
                    topPadding: 10
                    bottomPadding: 6
                    horizontalAlignment: Text.AlignHCenter
                    text: {
                        const at = new Date(line.modelData.at);
                        const today = at.toDateString() === new Date().toDateString();
                        return (today ? "" : at.toLocaleDateString(Qt.locale(), "ddd d MMM") + " · ") + at.toLocaleTimeString(Qt.locale(), "HH:mm");
                    }
                    color: Theme.textFaint
                    font.pixelSize: 11
                }

                // A song that was sent.
                Rectangle {
                    id: card
                    readonly property var track: line.modelData.track || ({ id: "", title: "", artist: "" })
                    readonly property bool current: track.id.length > 0 && pane.view.playingId === track.id
                    anchors.right: line.own ? parent.right : undefined
                    visible: line.modelData.track !== null && line.modelData.track !== undefined
                    width: Math.min(340, parent.width * 0.86)
                    height: 72
                    radius: 16
                    color: cardArea.containsMouse ? Theme.glassHover : Theme.surface2
                    border.width: 1
                    border.color: current ? Theme.alpha(Theme.accent, 0.6) : Theme.line
                    opacity: line.modelData.pending ? 0.6 : 1
                    Behavior on color { ColorAnimation { duration: Theme.fast } }

                    MouseArea {
                        id: cardArea
                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: Qt.LeftButton | Qt.RightButton
                        cursorShape: Qt.PointingHandCursor
                        onClicked: mouse => {
                            if (mouse.button === Qt.RightButton)
                                pane.view.openMenu(card.track, more, "");
                            else
                                pane.view.playSongs([card.track], 0, false);
                        }
                    }
                    Rectangle {
                        id: cover
                        x: 10
                        anchors.verticalCenter: parent.verticalCenter
                        width: 52
                        height: 52
                        radius: 10
                        color: Theme.surface1
                        Art { anchors.fill: parent; visible: (card.track.cover || "").length > 0; radius: 10; decode: 160; sourceA: card.track.cover || "" }
                        LibraryIcon { anchors.centerIn: parent; visible: (card.track.cover || "").length === 0; name: "note"; size: 22; color: Theme.textFaint }
                        Rectangle {
                            anchors.fill: parent
                            radius: 10
                            color: Qt.rgba(0, 0, 0, 0.45)
                            opacity: cardArea.containsMouse || card.current ? 1 : 0
                            Behavior on opacity { NumberAnimation { duration: 110 } }
                            LibraryIcon { anchors.centerIn: parent; name: card.current ? "note" : "play"; size: 22; color: card.current ? Theme.accent : "#ffffff" }
                        }
                    }
                    Column {
                        anchors { left: cover.right; leftMargin: 12; right: more.left; rightMargin: 4; verticalCenter: parent.verticalCenter }
                        spacing: 2
                        Text { width: parent.width; elide: Text.ElideRight; text: card.track.title; color: card.current ? Theme.accent : Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
                        Text { width: parent.width; elide: Text.ElideRight; text: card.track.artist; color: Theme.textDim; font.pixelSize: 12 }
                    }
                    LibraryButton {
                        id: more
                        anchors { right: parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
                        icon: "more"
                        hint: "More for this song"
                        size: 32
                        iconSize: 17
                        quiet: true
                        onActivated: pane.view.openMenu(card.track, more, "")
                    }
                }

                // Words.
                Rectangle {
                    anchors.right: line.own ? parent.right : undefined
                    visible: (line.modelData.text || "").length > 0
                    width: Math.min(words.implicitWidth + 26, Math.min(520, parent.width * 0.78))
                    height: words.height + 18
                    radius: 18
                    color: line.own ? Theme.accent : Theme.surface2
                    opacity: line.modelData.pending ? 0.6 : 1
                    Text {
                        id: words
                        x: 13
                        y: 9
                        width: parent.width - 26
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        lineHeight: 1.15
                        text: line.modelData.text || ""
                        color: line.own ? Theme.accentInk : Theme.text
                        font.pixelSize: 14
                    }
                }

                Text {
                    anchors.right: parent.right
                    visible: line.modelData.failed === true || line.seenHere
                    rightPadding: 4
                    text: line.modelData.failed ? "Not sent. Click to try again" : "Seen"
                    color: line.modelData.failed ? Theme.danger : Theme.textFaint
                    font.pixelSize: 11
                    MouseArea {
                        anchors.fill: parent
                        enabled: line.modelData.failed === true
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: pane.retry(line.modelData)
                    }
                }
            }
        }
    }

    Spinner { anchors.centerIn: list; size: 24; visible: pane.phase === "loading" && pane.cid.length > 0 }
    Column {
        anchors.centerIn: list
        visible: pane.phase !== "loading" && pane.messages.length === 0
        spacing: 6
        Avatar { anchors.horizontalCenter: parent.horizontalCenter; user: pane.them; size: 72 }
        Text { anchors.horizontalCenter: parent.horizontalCenter; topPadding: 6; text: pane.social.shown(pane.them); color: Theme.text; font.pixelSize: 17; font.weight: Font.Bold }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: pane.phase === "error" ? "Can’t reach Kinora. Check the connection and try again." : "Say hi, or send a song."
            color: Theme.textDim
            font.pixelSize: 13
        }
    }

    // ------------------------------------------------- answering, or a request
    Item {
        id: foot
        anchors { bottom: parent.bottom; left: parent.left; right: parent.right }
        height: pane.conversation && pane.conversation.request ? request.height + 20 : 66

        Rectangle {
            id: box
            visible: !(pane.conversation && pane.conversation.request)
            x: pane.view.gutter
            y: 10
            width: parent.width - pane.view.gutter * 2
            height: 44
            radius: 22
            color: field.activeFocus ? Theme.surface2 : Theme.alpha(Theme.surface2, 0.86)
            border.width: field.activeFocus ? 2 : 1
            border.color: field.activeFocus ? Theme.accent : Theme.line

            LibraryButton {
                id: song
                x: 5
                anchors.verticalCenter: parent.verticalCenter
                visible: pane.view.heard.id.length > 0
                icon: "note"
                hint: "Send what plays: " + pane.view.heard.title
                size: 34
                iconSize: 18
                quiet: true
                onActivated: pane.send("", pane.view.heard)
            }
            TextInput {
                id: field
                anchors { left: parent.left; leftMargin: song.visible ? 46 : 18; right: sendButton.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                selectByMouse: true
                clip: true
                maximumLength: 2000
                font.pixelSize: 14
                Accessible.name: "Message"
                Keys.onReturnPressed: pane.submit()
                Keys.onEnterPressed: pane.submit()
                Keys.onEscapePressed: pane.forceActiveFocus()
                Text { anchors.verticalCenter: parent.verticalCenter; visible: field.text.length === 0 && field.preeditText.length === 0; text: "Message"; color: Theme.textFaint; font.pixelSize: 14 }
            }
            LibraryButton {
                id: sendButton
                anchors { right: parent.right; rightMargin: 5; verticalCenter: parent.verticalCenter }
                icon: "send"
                hint: "Send"
                size: 34
                iconSize: 17
                primary: field.text.trim().length > 0
                enabled: field.text.trim().length > 0
                onActivated: pane.submit()
            }
        }

        Rectangle {
            id: request
            visible: pane.conversation !== null && pane.conversation.request === true
            x: pane.view.gutter
            y: 10
            width: parent.width - pane.view.gutter * 2
            height: requestWords.height + 76
            radius: 16
            color: Theme.surface2
            border.width: 1
            border.color: Theme.line

            Text {
                id: requestWords
                x: 16
                y: 14
                width: parent.width - 32
                wrapMode: Text.WordWrap
                lineHeight: 1.15
                text: "You don’t follow each other. They won’t know you’ve seen this unless you accept."
                color: Theme.textDim
                font.pixelSize: 13
            }
            Row {
                anchors { right: parent.right; rightMargin: 14; bottom: parent.bottom; bottomMargin: 12 }
                spacing: 8
                TextButton {
                    implicitHeight: 36
                    label: "Delete"
                    onActivated: {
                        const id = pane.cid;
                        pane.ask.confirm("Delete " + pane.social.shown(pane.them) + "’s request?", "They can’t message you again unless you follow each other.", "Delete",
                            () => pane.chats.remove(id, ok => { if (ok) pane.closed(); }), true);
                    }
                }
                TextButton { implicitHeight: 36; primary: true; label: "Accept"; onActivated: pane.chats.accept(pane.cid, null) }
            }
        }
    }

    ActionMenu { id: actions }
}
