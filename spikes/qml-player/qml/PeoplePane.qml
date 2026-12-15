import QtQuick

// A list of people: who asked to follow the listener (Confirm or Delete),
// someone's followers or who they follow, or the accounts that are blocked.
Item {
    id: pane

    required property var social
    required property var view
    required property var ask
    // "requests", "followers", "following" or "blocked".
    property string list: "requests"
    // Whose followers or following; "" for the listener's own lists.
    property string name
    property var people: []
    // "loading", "ready", "private", "error"
    property string phase: "loading"
    property int asked: 0
    readonly property bool own: name === "" || (social.me !== null && name === social.me.name)
    readonly property string title: list === "requests" ? "Follow requests" : (list === "blocked" ? "Blocked accounts" : (list === "followers" ? "Followers" : "Following"))
    signal opened(var entry)

    function load() {
        if (list === "requests") {
            people = social.requests;
            phase = "ready";
            social.refreshRequests();
            return;
        }
        const ticket = ++asked;
        const path = list === "blocked" ? "/v1/me/blocks" : social.user(name) + "/" + list;
        social.get(path, (ok, data, status) => {
            if (ticket !== asked)
                return;
            people = ok ? data : [];
            phase = ok ? "ready" : (status === 403 ? "private" : "error");
        });
    }

    onListChanged: { phase = "loading"; load(); }
    onNameChanged: { phase = "loading"; load(); }
    Component.onCompleted: load()

    Connections {
        target: pane.social
        function onRequestsChanged() {
            if (pane.list === "requests")
                pane.people = pane.social.requests;
        }
    }

    Text {
        id: heading
        x: pane.view.gutter + 44
        y: 10
        text: pane.title
        color: Theme.text
        font.pixelSize: 22
        font.weight: Font.ExtraBold
        font.letterSpacing: -0.4
    }

    ListView {
        SmoothScroll {}
        id: rows
        anchors { top: heading.bottom; topMargin: 14; bottom: parent.bottom }
        x: pane.view.gutter - 8
        width: Math.min(640, parent.width - x * 2)
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        model: pane.people
        delegate: PersonRow {
            id: person
            required property var modelData
            width: rows.width
            user: modelData
            onPicked: pane.opened({ kind: "profile", name: modelData.name })

            // Requests: answer them.
            TextButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: pane.list === "requests"
                implicitHeight: 34
                primary: true
                label: "Confirm"
                onActivated: pane.social.answer(person.modelData, true)
            }
            TextButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: pane.list === "requests"
                implicitHeight: 34
                label: "Delete"
                onActivated: pane.social.answer(person.modelData, false)
            }
            // The listener's own followers can be removed.
            TextButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: pane.list === "followers" && pane.own
                implicitHeight: 34
                label: "Remove"
                onActivated: pane.ask.confirm("Remove " + pane.social.shown(person.modelData) + "?", "They stop following you, and aren’t told.", "Remove follower", () => {
                    pane.social.removeFollower(person.modelData);
                    pane.people = pane.people.filter(p => p.name !== person.modelData.name);
                }, true)
            }
            TextButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: pane.list === "blocked"
                implicitHeight: 34
                label: "Unblock"
                onActivated: pane.social.unblock(person.modelData, () => pane.people = pane.people.filter(p => p.name !== person.modelData.name))
            }
            FollowButton {
                anchors.verticalCenter: parent.verticalCenter
                visible: (pane.list === "following" || (pane.list === "followers" && !pane.own)) && !(pane.social.me && person.modelData.name === pane.social.me.name)
                social: pane.social
                ask: pane.ask
                user: person.modelData
            }
        }
        footer: Text {
            width: rows.width
            visible: pane.list === "blocked" && pane.people.length > 0
            leftPadding: 10
            topPadding: 12
            wrapMode: Text.WordWrap
            text: "They can’t find you, see your profile or message you. They aren’t told."
            color: Theme.textFaint
            font.pixelSize: 12
        }
    }

    Spinner { anchors.centerIn: parent; size: 24; visible: pane.phase === "loading" }
    Column {
        anchors.centerIn: parent
        width: Math.min(340, parent.width - 48)
        visible: pane.phase !== "loading" && pane.people.length === 0
        spacing: 8
        LibraryIcon {
            anchors.horizontalCenter: parent.horizontalCenter
            name: pane.phase === "private" ? "lock" : (pane.phase === "error" ? "alert" : (pane.list === "blocked" ? "block" : "people"))
            size: 38
            color: Theme.textFaint
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: pane.phase === "private" ? "This profile is private" : pane.phase === "error" ? "Can’t reach Kinora"
                : pane.list === "requests" ? "No requests" : pane.list === "blocked" ? "No blocked accounts"
                : pane.list === "followers" ? "No followers yet" : "Not following anyone yet"
            color: Theme.text
            font.pixelSize: 17
            font.weight: Font.Bold
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            lineHeight: 1.2
            text: pane.phase === "private" ? "Follow " + pane.name + " to see who they know." : pane.phase === "error" ? "Check the connection and try again."
                : pane.list === "requests" ? "When someone asks to follow you, they wait here until you answer."
                : pane.list === "blocked" ? "Block someone from their profile. They aren’t told."
                : !pane.own ? "" : (pane.list === "followers" ? "People who follow you show here." : "People you follow show here.")
            color: Theme.textFaint
            font.pixelSize: 13
        }
    }
}
