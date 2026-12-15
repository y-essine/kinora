import QtQuick

// Friends: on one side, finding people (a search, who asked to follow, what
// friends play now, who to follow next); on the other, the profile that is
// open, the listener's own to begin with. In a narrow window, one or the
// other.
Item {
    id: friends

    required property var social
    required property var mine
    // Who plays: `playSongs`, `openMenu`, `playingId`, `gutter`.
    required property var view
    required property var ask
    property bool active: false
    // There is a Messages section: profiles offer "Message".
    property bool canMessage: false
    signal settingsRequested()
    // "Message" on someone's profile.
    signal messageRequested(var user)

    readonly property bool split: width >= 820
    readonly property bool typing: field.activeFocus || (loader.item !== null && loader.item.typing === true)
    // What is open on the right, the last one in front:
    // { kind: "profile", name } | { kind: "people", list: "requests"|"blocked"|"followers"|"following", name }
    // | { kind: "playlist", name, id, title } | { kind: "edit" }
    property var route: []
    readonly property var front: route.length > 0 ? route[route.length - 1] : { kind: "profile", name: social.me ? social.me.name : "" }
    // In a narrow window: the right side is in front.
    property bool inside: false
    property string query: ""
    property var found: []
    // "idle", "loading", "ready", "error"
    property string searchState: "idle"
    property int asked: 0

    function open(entry) {
        route = route.concat([entry]);
        inside = true;
    }
    function openProfile(name) {
        // (From the list on the left: a fresh start, not one more step.)
        route = social.me && name === social.me.name ? [] : [{ kind: "profile", name: name }];
        inside = true;
    }
    function back() {
        if (route.length > 0)
            route = route.slice(0, route.length - 1);
        else
            inside = false;
    }

    function search() {
        const words = query.trim();
        if (words.length < 1) {
            searchState = "idle";
            found = [];
            return;
        }
        const ticket = ++asked;
        searchState = found.length > 0 ? searchState : "loading";
        social.get("/v1/users/search?q=" + encodeURIComponent(words), (ok, data) => {
            if (ticket !== asked)
                return;
            found = ok ? data : [];
            searchState = ok ? "ready" : "error";
        });
    }

    onActiveChanged: if (active) { if (social.wanted) social.refresh(); else social.want(); }
    Component.onCompleted: if (active) social.want()
    Timer { id: wait; interval: 260; onTriggered: friends.search() }

    // What friends play comes over the socket; while this is open and on
    // screen it is also asked for now and then (what stopped is forgotten).
    Timer { interval: 60000; repeat: true; running: friends.active && friends.social.signedIn && friends.social.seen; onTriggered: friends.social.refreshNow() }

    // ----------------------------------------------------------- signed out
    Column {
        anchors.centerIn: parent
        width: Math.min(400, parent.width - 48)
        visible: !friends.social.signedIn
        spacing: 10

        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "people"; size: 44; color: Theme.textFaint }
        Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: "Find your people"; color: Theme.text; font.pixelSize: 20; font.weight: Font.ExtraBold }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            lineHeight: 1.2
            text: "Sign in to your Kinora account to follow friends, see what they’re playing and send each other songs."
            color: Theme.textDim
            font.pixelSize: 14
        }
        Item { width: 1; height: 4 }
        TextButton { anchors.horizontalCenter: parent.horizontalCenter; primary: true; label: "Sign in to Kinora"; onActivated: friends.settingsRequested() }
    }

    // ------------------------------------------------------------ the lists
    Item {
        id: lists
        width: friends.split ? 340 : parent.width
        height: parent.height
        visible: friends.social.signedIn && (friends.split || !friends.inside)

        Rectangle {
            id: box
            x: friends.view.gutter
            y: 6
            width: parent.width - friends.view.gutter - (friends.split ? 14 : friends.view.gutter)
            height: 42
            radius: 21
            color: field.activeFocus ? Theme.surface2 : Theme.alpha(Theme.surface2, 0.86)
            border.width: field.activeFocus ? 2 : 1
            border.color: field.activeFocus ? Theme.accent : Theme.line

            LibraryIcon { id: lens; x: 14; anchors.verticalCenter: parent.verticalCenter; name: "search"; size: 18; color: field.activeFocus ? Theme.accent : Theme.textFaint }
            TextInput {
                id: field
                anchors { left: lens.right; leftMargin: 10; right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                color: Theme.text
                selectionColor: Theme.alpha(Theme.accent, 0.45)
                selectedTextColor: Theme.text
                clip: true
                selectByMouse: true
                maximumLength: 40
                font.pixelSize: 14
                Accessible.name: "Search people by name"
                onTextEdited: {
                    friends.query = text;
                    if (text.trim().length === 0)
                        friends.search();
                    else
                        wait.restart();
                }
                Keys.onEscapePressed: { text = ""; friends.query = ""; friends.search(); friends.forceActiveFocus(); }
                Text { anchors.verticalCenter: parent.verticalCenter; visible: field.text.length === 0 && field.preeditText.length === 0; text: "Search by name"; color: Theme.textFaint; font.pixelSize: 14 }
            }
        }

        Flickable {
            SmoothScroll {}
            anchors { top: box.bottom; topMargin: 10; bottom: parent.bottom; left: parent.left; right: parent.right }
            contentHeight: column.height + 24
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: column
                x: friends.view.gutter - 8
                width: box.width + 16

                // ------------------------------------------------ a search
                Text {
                    width: parent.width
                    visible: friends.query.trim().length > 0 && (friends.searchState === "loading" || friends.searchState === "error" || friends.found.length === 0)
                    leftPadding: 10
                    topPadding: 14
                    wrapMode: Text.WordWrap
                    lineHeight: 1.2
                    text: friends.searchState === "loading" ? "Looking…"
                        : friends.searchState === "error" ? "Can’t reach Kinora. Check the connection and try again."
                        : "No one by that name. Check the spelling, or ask them for their Kinora name."
                    color: Theme.textFaint
                    font.pixelSize: 13
                }
                Repeater {
                    model: friends.query.trim().length > 0 ? friends.found : []
                    delegate: PersonRow {
                        required property var modelData
                        width: column.width
                        user: modelData
                        on: friends.front.kind === "profile" && friends.front.name === modelData.name
                        onPicked: friends.openProfile(modelData.name)
                        FollowButton { anchors.verticalCenter: parent.verticalCenter; social: friends.social; ask: friends.ask; user: modelData }
                    }
                }

                // ----------------------------------------- without a search
                Column {
                    width: parent.width
                    visible: friends.query.trim().length === 0

                    PersonRow {
                        width: parent.width
                        visible: friends.social.me !== null
                        user: friends.social.me || ({ name: "", seed: "" })
                        note: "Your profile"
                        on: friends.front.kind === "profile" && friends.social.me !== null && friends.front.name === friends.social.me.name
                        onPicked: friends.openProfile(friends.social.me.name)
                    }

                    Rectangle {
                        id: asks
                        readonly property bool on: friends.front.kind === "people" && friends.front.list === "requests"
                        width: parent.width
                        height: visible ? 60 : 0
                        visible: friends.social.requests.length > 0
                        radius: 12
                        color: on ? Theme.alpha(Theme.accent, 0.14) : (asksArea.containsMouse ? Theme.glass : "transparent")
                        Rectangle {
                            id: asksIcon
                            x: 8
                            anchors.verticalCenter: parent.verticalCenter
                            width: 44
                            height: 44
                            radius: 22
                            color: Theme.alpha(Theme.accent, 0.18)
                            LibraryIcon { anchors.centerIn: parent; name: "person"; size: 20; color: Theme.accent }
                        }
                        Column {
                            anchors { left: asksIcon.right; leftMargin: 12; right: asksCount.left; rightMargin: 8; verticalCenter: parent.verticalCenter }
                            spacing: 2
                            Text { text: "Follow requests"; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
                            Text { text: "Approve or delete them"; color: Theme.textDim; font.pixelSize: 12 }
                        }
                        Rectangle {
                            id: asksCount
                            anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                            width: Math.max(22, asksText.implicitWidth + 12)
                            height: 22
                            radius: 11
                            color: Theme.accent
                            Text { id: asksText; anchors.centerIn: parent; text: friends.social.requests.length; color: Theme.accentInk; font.pixelSize: 12; font.weight: Font.Bold }
                        }
                        MouseArea {
                            id: asksArea
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: { friends.route = [{ kind: "people", list: "requests", name: "" }]; friends.inside = true; }
                        }
                    }

                    Label { text: "Friends listening"; visible: friends.social.friendsNow.length > 0 }
                    Repeater {
                        model: friends.social.friendsNow
                        delegate: PersonRow {
                            id: listener
                            required property var modelData
                            width: column.width
                            user: modelData.user
                            note: (modelData.playing ? "♪ " : friends.social.ago(modelData.at) + " · ") + modelData.track.title + " · " + modelData.track.artist
                            on: friends.front.kind === "profile" && friends.front.name === modelData.user.name
                            onPicked: friends.openProfile(modelData.user.name)
                            LibraryButton {
                                anchors.verticalCenter: parent.verticalCenter
                                icon: "play"
                                hint: "Play " + listener.modelData.track.title
                                size: 34
                                iconSize: 18
                                lit: listener.modelData.playing
                                onActivated: friends.view.playSongs([listener.modelData.track], 0, false)
                            }
                        }
                    }

                    Label { text: "Suggested" }
                    Text {
                        width: parent.width
                        visible: friends.social.suggested.length === 0
                        leftPadding: 10
                        rightPadding: 10
                        wrapMode: Text.WordWrap
                        lineHeight: 1.2
                        text: friends.social.unreachable ? "Can’t reach Kinora. Check the connection and try again."
                                                         : "Nobody to suggest yet. Search for a friend by their Kinora name."
                        color: Theme.textFaint
                        font.pixelSize: 13
                    }
                    Repeater {
                        model: friends.social.suggested
                        delegate: PersonRow {
                            required property var modelData
                            width: column.width
                            user: modelData
                            note: modelData.reason || ""
                            on: friends.front.kind === "profile" && friends.front.name === modelData.name
                            onPicked: friends.openProfile(modelData.name)
                            FollowButton { anchors.verticalCenter: parent.verticalCenter; social: friends.social; ask: friends.ask; user: modelData }
                        }
                    }
                }
            }
        }
        Rectangle { visible: friends.split; anchors.right: parent.right; width: 1; height: parent.height; color: Theme.line }
    }

    // ------------------------------------------------------- what is open
    Item {
        id: pane
        x: friends.split ? lists.width : 0
        width: parent.width - x
        height: parent.height
        visible: friends.social.signedIn && (friends.split || friends.inside)
        clip: true

        LibraryButton {
            id: backButton
            z: 2
            x: friends.view.gutter - 4
            y: 6
            visible: friends.route.length > 0 || !friends.split
            icon: "back"
            hint: "Back"
            size: 36
            solid: true
            onActivated: friends.back()
        }

        Loader {
            id: loader
            anchors.fill: parent
            // (Each asks the server for itself, again when what it shows changes.)
            property var entry: friends.front
            sourceComponent: !friends.social.signedIn || (entry.kind === "profile" && entry.name === "") ? null
                : entry.kind === "people" ? people
                : entry.kind === "playlist" ? playlist
                : entry.kind === "edit" ? edit : profile
        }

        Component {
            id: profile
            ProfilePane {
                social: friends.social
                mine: friends.mine
                view: friends.view
                ask: friends.ask
                name: friends.front.name || ""
                inset: backButton.visible ? 44 : 0
                canMessage: friends.canMessage
                onOpened: entry => friends.open(entry)
                onMessageRequested: user => friends.messageRequested(user)
                onGone: friends.back()
            }
        }
        Component {
            id: people
            PeoplePane {
                social: friends.social
                view: friends.view
                ask: friends.ask
                list: friends.front.list || "requests"
                name: friends.front.name || ""
                onOpened: entry => friends.open(entry)
            }
        }
        Component {
            id: playlist
            FriendPlaylist {
                social: friends.social
                mine: friends.mine
                view: friends.view
                owner: friends.front.name || ""
                playlistId: friends.front.id || ""
                title: friends.front.title || ""
            }
        }
        Component {
            id: edit
            ProfileEdit {
                social: friends.social
                view: friends.view
                onOpened: entry => friends.open(entry)
                onDone: friends.back()
            }
        }
    }

    // A small heading over a list.
    component Label: Text {
        leftPadding: 10
        topPadding: 18
        bottomPadding: 8
        color: Theme.textDim
        font.pixelSize: 11
        font.weight: Font.Bold
        font.letterSpacing: 1.3
        font.capitalization: Font.AllUppercase
    }
}
