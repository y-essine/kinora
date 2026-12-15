import QtQuick

// Someone's profile: who they are, whether they are followed, what they
// play now, their profile song, and, when it may be seen, the songs they
// like and their playlists. The listener's own has Edit in place of Follow.
Item {
    id: pane

    required property var social
    required property var mine
    required property var view
    required property var ask
    // The account name of who is shown.
    property string name
    // Room at the top left for a Back button.
    property real inset: 0
    // There is a Messages section to write to them in.
    property bool canMessage: false
    // "loading", "ready", "missing", "error"
    property string phase: "loading"
    property var profile: null
    readonly property bool own: social.me !== null && name === social.me.name
    readonly property string who: profile ? social.shown(profile) : name
    property int asked: 0
    // { kind, ... }: something of this profile to open (see FriendsView).
    signal opened(var entry)
    signal messageRequested(var user)
    // It is no more (blocked): whoever shows it goes back.
    signal gone()

    function load() {
        if (name.length === 0)
            return;
        const ticket = ++asked;
        social.get(social.user(name), (ok, data, status) => {
            if (ticket !== asked)
                return;
            if (ok) {
                profile = data;
                phase = "ready";
            } else if (profile === null || status === 404) {
                profile = null;
                phase = status === 404 ? "missing" : "error";
            }
        });
    }

    function more(anchor) {
        const person = profile;
        const entries = [];
        if (person.rel.follows_me)
            entries.push({ icon: "close", label: "Remove follower", act: () => pane.ask.confirm("Remove " + pane.who + "?", "They stop following you, and aren’t told.", "Remove follower", () => pane.social.removeFollower(person), true) });
        entries.push({ icon: "block", label: "Block", grave: true, act: () => pane.ask.confirm("Block " + pane.who + "?",
            "You stop following each other, and neither of you can find, see or message the other. They aren’t told.", "Block",
            () => pane.social.block(person, () => pane.gone()), true) });
        entries.push({ icon: "alert", label: "Report", act: () => pane.ask.prompt("Report " + pane.who, "What is wrong? Only Kinora sees this.", "", "Report",
            reason => pane.social.report(person, reason), 500) });
        actions.openFor(anchor, entries);
    }

    onNameChanged: {
        profile = null;
        phase = "loading";
        scroll.contentY = 0;
        load();
    }
    Component.onCompleted: load()

    Connections {
        target: pane.social
        function onTouched(name) {
            if (name === pane.name || pane.own)
                pane.load();
        }
        // (The listener's own card is kept by Social: an edit shows here at once.)
        function onMeChanged() {
            if (pane.own)
                pane.load();
        }
    }

    // ------------------------------------------------- not there, not yet
    Spinner { anchors.centerIn: parent; size: 26; visible: pane.phase === "loading" }
    Column {
        anchors.centerIn: parent
        width: Math.min(360, parent.width - 48)
        visible: pane.phase === "missing" || pane.phase === "error"
        spacing: 8
        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: pane.phase === "missing" ? "person" : "alert"; size: 40; color: Theme.textFaint }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: pane.phase === "missing" ? "This account isn’t available" : "Can’t reach Kinora"
            color: Theme.text
            font.pixelSize: 17
            font.weight: Font.Bold
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: pane.phase === "missing" ? "It may have been removed, or the name is different." : "Check the connection and try again."
            color: Theme.textFaint
            font.pixelSize: 13
        }
        TextButton { anchors.horizontalCenter: parent.horizontalCenter; visible: pane.phase === "error"; implicitHeight: 38; label: "Try again"; onActivated: { pane.phase = "loading"; pane.load(); } }
    }

    // ----------------------------------------------------------- the profile
    Flickable {
        SmoothScroll {}
        id: scroll
        anchors.fill: parent
        visible: pane.phase === "ready" && pane.profile !== null
        contentHeight: body.height + 40
        clip: true
        boundsBehavior: Flickable.StopAtBounds

        Column {
            id: body
            readonly property var p: pane.profile || ({ name: "", rel: {}, followers: 0, following: 0 })
            x: pane.view.gutter
            y: 10
            width: Math.min(760, scroll.width - pane.view.gutter * 2)

            Item {
                width: parent.width
                height: Math.max(face.height, words.height) + 8

                Avatar { id: face; x: pane.inset; user: body.p; size: 104 }

                Column {
                    id: words
                    anchors { left: face.right; leftMargin: 20; right: parent.right }
                    spacing: 4

                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: pane.who
                        color: Theme.text
                        font.pixelSize: 26
                        font.weight: Font.ExtraBold
                        font.letterSpacing: -0.5
                    }
                    Row {
                        spacing: 8
                        Text { anchors.verticalCenter: parent.verticalCenter; text: "@" + body.p.name; color: Theme.textDim; font.pixelSize: 13 }
                        LibraryIcon { anchors.verticalCenter: parent.verticalCenter; visible: body.p.public === false; name: "lock"; size: 12; color: Theme.textFaint }
                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: body.p.rel.follows_me === true
                            width: followsText.implicitWidth + 14
                            height: 20
                            radius: 10
                            color: Theme.glass
                            Text { id: followsText; anchors.centerIn: parent; text: "Follows you"; color: Theme.textDim; font.pixelSize: 11; font.weight: Font.DemiBold }
                        }
                    }
                    Text {
                        width: parent.width
                        visible: (body.p.bio || "").length > 0
                        topPadding: 4
                        wrapMode: Text.WordWrap
                        lineHeight: 1.2
                        text: body.p.bio || ""
                        color: Theme.text
                        font.pixelSize: 14
                    }
                    Row {
                        topPadding: 6
                        spacing: 18
                        Count { number: body.p.followers; label: body.p.followers === 1 ? "follower" : "followers"; onPicked: pane.opened({ kind: "people", list: "followers", name: body.p.name }) }
                        Count { number: body.p.following; label: "following"; onPicked: pane.opened({ kind: "people", list: "following", name: body.p.name }) }
                    }
                    Row {
                        topPadding: 10
                        spacing: 8

                        TextButton { visible: pane.own; implicitHeight: 36; label: "Edit profile"; onActivated: pane.opened({ kind: "edit" }) }
                        TextButton { visible: pane.own; implicitHeight: 36; label: "Blocked accounts"; onActivated: pane.opened({ kind: "people", list: "blocked", name: "" }) }
                        FollowButton {
                            visible: !pane.own
                            implicitHeight: 36
                            social: pane.social
                            ask: pane.ask
                            user: body.p
                        }
                        TextButton { visible: !pane.own && pane.canMessage; implicitHeight: 36; label: "Message"; onActivated: pane.messageRequested(pane.profile) }
                        LibraryButton { id: dots; visible: !pane.own; icon: "more"; hint: "More"; size: 36; iconSize: 18; onActivated: pane.more(dots) }
                    }
                }
            }

            // -------------------------------------------- what they play
            Label { text: body.p.now && body.p.now.playing ? "Listening now" : "Last played" + (body.p.now ? " · " + pane.social.ago(body.p.now.at) : ""); visible: !!body.p.now }
            Loader {
                width: parent.width
                active: !!body.p.now
                sourceComponent: SongRow {
                    song: body.p.now ? body.p.now.track : ({ id: "", title: "", artist: "" })
                    mine: pane.mine
                    playingId: pane.view.playingId
                    onPlayed: pane.view.playSongs([song], 0, false)
                    onMenuRequested: anchor => pane.view.openMenu(song, anchor, "")
                }
            }

            Label { text: "Profile song"; visible: !!body.p.song }
            Loader {
                width: parent.width
                active: !!body.p.song
                sourceComponent: SongRow {
                    song: body.p.song || ({ id: "", title: "", artist: "" })
                    mine: pane.mine
                    playingId: pane.view.playingId
                    onPlayed: pane.view.playSongs([song], 0, false)
                    onMenuRequested: anchor => pane.view.openMenu(song, anchor, "")
                }
            }
            Text {
                width: parent.width
                visible: pane.own && !body.p.song
                topPadding: 18
                wrapMode: Text.WordWrap
                text: "Pick a profile song in Edit profile: its cover becomes the label of your record."
                color: Theme.textFaint
                font.pixelSize: 13
            }

            // ------------------------------------------------- private
            Column {
                width: parent.width
                visible: body.p.visible === false
                topPadding: 36
                spacing: 6
                LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "lock"; size: 30; color: Theme.textFaint }
                Text { width: parent.width; horizontalAlignment: Text.AlignHCenter; text: "This profile is private"; color: Theme.text; font.pixelSize: 16; font.weight: Font.Bold }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: body.p.rel.following === "requested" ? "Your request is with " + pane.who + ". You’ll see their music once they accept." : "Follow to see their music."
                    color: Theme.textFaint
                    font.pixelSize: 13
                }
            }

            // -------------------------------------------- their music
            Label { text: "Playlists"; visible: (body.p.playlists || []).length > 0 }
            Flow {
                width: parent.width
                spacing: 10
                Repeater {
                    model: body.p.playlists || []
                    delegate: Rectangle {
                        id: card
                        required property var modelData
                        width: Math.min(body.width, Math.max(220, Math.floor((body.width - 10) / 2)))
                        height: 64
                        radius: 12
                        color: cardArea.containsMouse ? Theme.glassHover : Theme.glass
                        Behavior on color { ColorAnimation { duration: Theme.fast } }

                        Rectangle {
                            id: tile
                            x: 8
                            anchors.verticalCenter: parent.verticalCenter
                            width: 48
                            height: 48
                            radius: 9
                            color: Theme.surface2
                            Art { anchors.fill: parent; visible: (card.modelData.cover || "").length > 0; radius: 9; decode: 128; sourceA: card.modelData.cover || "" }
                            LibraryIcon { anchors.centerIn: parent; visible: (card.modelData.cover || "").length === 0; name: "list"; size: 20; color: Theme.textFaint }
                        }
                        Column {
                            anchors { left: tile.right; leftMargin: 12; right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
                            spacing: 2
                            Text { width: parent.width; elide: Text.ElideRight; text: card.modelData.name; color: Theme.text; font.pixelSize: 15; font.weight: Font.DemiBold }
                            Text { text: card.modelData.count === 1 ? "1 song" : card.modelData.count + " songs"; color: Theme.textDim; font.pixelSize: 12 }
                        }
                        MouseArea {
                            id: cardArea
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: pane.opened({ kind: "playlist", name: body.p.name, id: card.modelData.id, title: card.modelData.name })
                        }
                    }
                }
            }

            Item {
                width: parent.width
                height: likesLabel.height
                visible: (body.p.likes || []).length > 0
                Label { id: likesLabel; text: "Liked songs" }
                LibraryButton {
                    anchors { right: parent.right; bottom: parent.bottom; bottomMargin: 2 }
                    icon: "play"
                    label: "Play"
                    size: 30
                    iconSize: 15
                    onActivated: pane.view.playSongs(body.p.likes, 0, false)
                }
            }
            Repeater {
                model: body.p.likes || []
                delegate: SongRow {
                    required property var modelData
                    required property int index
                    width: body.width
                    song: modelData
                    mine: pane.mine
                    playingId: pane.view.playingId
                    onPlayed: pane.view.playSongs(body.p.likes, index, false)
                    onMenuRequested: anchor => pane.view.openMenu(modelData, anchor, "")
                }
            }

            Text {
                width: parent.width
                visible: body.p.visible !== false && (body.p.likes || []).length === 0 && (body.p.playlists || []).length === 0
                topPadding: 28
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: pane.own ? "Songs you like and playlists you make show here." : "No likes or playlists yet."
                color: Theme.textFaint
                font.pixelSize: 13
            }
        }
    }

    ActionMenu { id: actions }

    component Label: Text {
        topPadding: 22
        bottomPadding: 8
        color: Theme.textDim
        font.pixelSize: 11
        font.weight: Font.Bold
        font.letterSpacing: 1.3
        font.capitalization: Font.AllUppercase
    }

    // "12 followers": a number that opens its list.
    component Count: Row {
        id: count
        property int number
        property string label
        signal picked()
        spacing: 5
        Text { text: count.number; color: Theme.text; font.pixelSize: 14; font.weight: Font.Bold }
        Text {
            text: count.label
            color: countArea.containsMouse ? Theme.text : Theme.textDim
            font.pixelSize: 14
            MouseArea { id: countArea; anchors { fill: parent; leftMargin: -30; margins: -6 } hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: count.picked() }
        }
    }
}
