import QtQuick
import org.kinora.spike as Kinora

// The library: a search field over Home, or over what the search found.
// Everything in it plays through the DJ, and it never stops the music: the
// player it sits beside goes on while this is browsed.
Item {
    id: view

    required property var dj
    // The Kinora account's devices (Kinora Connect), for Home's "Continue from".
    property var connect: null
    // The listener's own library: likes and playlists (Mine).
    required property var mine
    // The window's one question sheet.
    required property var ask
    // The social side of the Kinora account (Social).
    required property var social
    // The song that is heard: { id, title, artist, cover, duration }; id "" for none.
    property var heard: ({ id: "", title: "", artist: "", cover: "", duration: 0 })
    // The account's conversations (Chats).
    required property var chats
    // Which section is open: "home", "music", "friends" or "messages".
    property string section: "home"
    // On screen. Home is only asked for once it is.
    property bool active: true

    readonly property bool typing: field.typing || (friendsPage.item !== null && friendsPage.item.typing)
        || (messagesPage.item !== null && messagesPage.item.typing) || (sendSheet.item !== null && sendSheet.item.typing)
    // Friends and messages are on (Settings): their sections are in the rail.
    readonly property bool sociable: social.on
    // The sections' rail: icons only in a narrow window.
    readonly property bool railWide: width >= 1180
    readonly property real stageWidth: width - rail.width
    readonly property var sections: !sociable ? [
        { key: "home", icon: "home", label: "Home", badge: 0 },
        { key: "music", icon: "heart", label: "Your music", badge: 0 }
    ] : [
        { key: "home", icon: "home", label: "Home", badge: 0 },
        { key: "music", icon: "heart", label: "Your music", badge: 0 },
        { key: "friends", icon: "people", label: "Friends", badge: social.unread.follow_requests || 0 },
        { key: "messages", icon: "chat", label: "Messages", badge: (social.unread.messages || 0) + (social.unread.requests || 0) }
    ]
    // The library's controller, for Settings (the account lives there).
    readonly property alias controller: library
    signal settingsRequested()
    signal modeRequested(string mode)
    readonly property real gutter: stageWidth < 720 ? 16 : 24
    readonly property real gap: stageWidth < 720 ? 12 : 16
    // Cards are at least 184 wide (216 on a large screen); a wider window
    // gets more of them.
    readonly property int columns: Math.max(2, Math.floor((stageWidth - gutter * 2 + gap) / ((stageWidth >= 1500 ? 216 : 184) + gap)))
    readonly property real side: Math.floor((stageWidth - gutter * 2 - (columns - 1) * gap) / columns)
    readonly property real barHeight: stageWidth < 720 ? 62 : 72
    // The track that is heard, to mark it where it is listed.
    readonly property string playingId: dj.hasTrack ? (dj.blend < 0.5 ? dj.idA : dj.idB) : ""

    // What is in the field, tidied.
    property string query: ""
    readonly property bool linking: query.length > 0 && library.isLink(query)
    readonly property bool searching: query.length >= 2

    function focusSearch() {
        field.take();
    }

    function go(key) {
        // (A section is left with its search: the field is Home's.)
        if (key !== section && searching)
            field.clear();
        section = key;
    }

    // A song as the DJ and the library take one.
    function song(item) {
        return mine.songOf(item);
    }

    function like(item) {
        mine.toggle(item);
    }

    function openMenu(item, anchor, playlistId) {
        songMenu.openFor(song(item), anchor, playlistId || "");
    }

    // Plays a list of songs from one of them: that one now, the next ones
    // (fifty at most) right after it.
    function playSongs(songs, from, shuffle) {
        let list = songs.slice(from).map(song);
        if (shuffle) {
            list = songs.map(song);
            for (let i = list.length - 1; i > 0; i--) {
                const j = Math.floor(Math.random() * (i + 1));
                [list[i], list[j]] = [list[j], list[i]];
            }
        }
        if (list.length === 0)
            return;
        const first = list[0];
        const rest = list.slice(1, 51);
        if (dj.hasTrack) {
            queueAfter(rest);
            after.rest = [];
        } else {
            // (A session starts from the first; the others follow once it is there.)
            after.first = first.id;
            after.rest = rest;
        }
        dj.playTrackNow(first.id, first.title, first.artist, first.cover, first.duration);
    }

    function queueAfter(rest) {
        for (let i = rest.length - 1; i >= 0; i--)
            dj.playTrackNext(rest[i].id, rest[i].title, rest[i].artist, rest[i].cover, rest[i].duration);
    }

    function searchFor(words) {
        section = "home";
        field.text = words;
        query = words;
        wait.stop();
        library.search(words);
        field.take();
    }

    // A model's row as a plain thing.
    function plain(row) {
        return { kind: row.kind, iid: row.iid, title: row.title, subtitle: row.subtitle, cover: row.cover, thumb: row.thumb,
                 seconds: row.seconds, badge: row.badge, wide: row.wide };
    }

    function isTrack(item) {
        return item.kind === "song" || item.kind === "video";
    }

    function artist(item) {
        return item.artist !== undefined ? item.artist : item.subtitle.split(" · ")[0];
    }

    // Plays it now: a track is mixed into (or starts a session), anything
    // else starts the DJ from it.
    function play(item) {
        if (item.kind === "mymix") {
            dj.startMix();
        } else if (isTrack(item)) {
            dj.playTrackNow(item.iid, item.title, artist(item), item.cover, item.seconds);
        } else if (item.kind === "album") {
            library.openAlbum(item.iid, item.title);
            notice.say("Opening " + item.title);
        } else if (!dj.startList(item.iid, item.title, false)) {
            notice.say("This one cannot be played.");
            return;
        }
        library.remember(JSON.stringify(item));
    }

    function playNext(item) {
        const playing = dj.hasTrack;
        dj.playTrackNext(item.iid || item.id, item.title, artist(item), item.cover, item.seconds || item.duration || 0);
        notice.say(playing ? "Plays next: " + item.title : "Starting with " + item.title);
    }

    function enqueue(item) {
        const playing = dj.hasTrack;
        dj.enqueueTrack(item.iid || item.id, item.title, artist(item), item.cover, item.seconds || item.duration || 0);
        notice.say(playing ? "Added to the queue: " + item.title : "Starting with " + item.title);
    }

    // Enter in the field: a link plays, words play the chosen result (or are
    // searched for at once when the results are not there yet).
    function submit(queue) {
        if (linking) {
            const problem = dj.start(field.text);
            if (problem.length > 0) {
                notice.say(problem);
            } else {
                field.clear();
                notice.say("Starting from the link");
            }
            return;
        }
        if (!searching)
            return;
        if (!results.accept(queue)) {
            wait.stop();
            library.search(query);
        }
    }

    onActiveChanged: if (active) library.open()
    Component.onCompleted: {
        library.attach();
        if (active)
            library.open();
    }

    Kinora.LibraryController {
        id: library
        onAlbumReady: (id, title) => {
            if (!view.dj.startList(id, title, false))
                notice.say("This album cannot be played.");
        }
        onNotice: text => notice.say(text)
    }

    // Typing waits a moment before asking, so a word is one question.
    Timer { id: wait; interval: 260; onTriggered: library.search(view.query) }

    // The songs of a list that was started with nothing playing: they are
    // queued once the session is there.
    QtObject {
        id: after
        property string first
        property var rest: []
    }
    Connections {
        target: view.dj
        function onHasTrackChanged() {
            if (!view.dj.hasTrack || after.rest.length === 0)
                return;
            const rest = after.rest;
            after.rest = [];
            if (view.playingId === after.first)
                view.queueAfter(rest);
        }
    }
    Connections {
        target: view.mine
        function onSaid(text) { notice.say(text); }
    }
    Connections {
        target: view.social
        function onSaid(text) { notice.say(text); }
    }
    Connections {
        target: view.chats
        function onArrived(message) {
            const me = view.social.me;
            if (!me || message.author === me.id || (view.active && view.section === "messages" && messagesPage.item !== null && messagesPage.item.openId === message.conversation))
                return;
            const from = view.chats.find(message.conversation);
            if (from && !from.request)
                notice.say(view.social.shown(from.with) + (message.track ? " sent you " + message.track.title : ": " + message.text));
        }
    }

    // ---------------------------------------------------------- the sections
    SideRail {
        id: rail
        height: parent.height
        expanded: view.railWide
        items: view.sections
        current: view.section
        foot: view.connect && view.connect.signedIn ? view.connect.userName : "Kinora account"
        footNote: !view.connect || !view.connect.available ? "" : (view.connect.signedIn ? "Likes and playlists sync" : "Not signed in")
        onPicked: key => view.go(key)
        onFootPicked: view.settingsRequested()
        mode: "music"
        onModePicked: mode => view.modeRequested(mode)
    }

    Item {
        id: stage
        x: rail.width
        width: view.stageWidth
        height: parent.height

        // ------------------------------------------------------------- the top
        Item {
            id: bar
            width: parent.width
            height: view.barHeight

            Row {
                id: brand
                x: view.gutter + 2
                anchors.verticalCenter: parent.verticalCenter
                spacing: 10
                // (The rail carries the name.)
                visible: false

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: 26
                    height: 26
                    radius: 13
                    color: "#08080a"
                    border.width: 1
                    border.color: Qt.rgba(1, 1, 1, 0.14)
                    Rectangle { anchors.centerIn: parent; width: 10; height: 10; radius: 5; color: Theme.accent }
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Kinora"
                    color: Theme.text
                    font.pixelSize: 18
                    font.weight: Font.ExtraBold
                    font.letterSpacing: -0.4
                }
            }

            LibraryField {
                id: field
                readonly property real room: view.stageWidth - view.gutter * 2 - (side.visible ? side.width + 10 : 0)
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(640, room)
                // In the middle when the buttons on the right leave it the room.
                x: view.stageWidth >= 900 ? Math.round((view.stageWidth - width) / 2) : view.gutter
                busy: library.searchState === "loading" && view.searching && !view.linking
                onEdited: text => {
                    view.query = text.trim();
                    if (view.linking || !view.searching) {
                        wait.stop();
                        library.search("");
                    } else {
                        wait.restart();
                    }
                }
                onAccepted: queue => view.submit(queue)
                onMoved: by => results.move(by)
                onBlurred: view.forceActiveFocus()
            }

            Row {
                id: side
                anchors { right: parent.right; rightMargin: view.gutter; verticalCenter: parent.verticalCenter }
                spacing: 8

                LibraryButton {
                    visible: library.signedIn
                    icon: "refresh"
                    hint: "Refresh Home"
                    size: 38
                    enabled: !library.refreshing
                    onActivated: library.refresh()
                }
                LibraryButton {
                    icon: "settings"
                    hint: library.signInLost ? "Settings: YouTube signed you out" : "Settings (Ctrl+,)"
                    size: 38
                    iconSize: 19
                    onActivated: view.settingsRequested()

                    // YouTube ended the session: a dot says where to fix it.
                    Rectangle {
                        visible: library.signInLost
                        anchors { right: parent.right; top: parent.top; margins: 3 }
                        width: 9
                        height: 9
                        radius: 5
                        color: Theme.accent
                    }
                }
            }
        }

        // ------------------------------------------------------------ the pages
        Item {
            id: pages
            y: bar.height
            width: parent.width
            height: parent.height - bar.height
            clip: true

            LibraryHome {
                readonly property bool shown: !view.searching && view.section === "home"
                anchors.fill: parent
                view: view
                library: library
                dj: view.dj
                connect: view.connect
                opacity: shown ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            MyMusic {
                readonly property bool shown: !view.searching && view.section === "music"
                anchors.fill: parent
                mine: view.mine
                view: view
                ask: view.ask
                active: shown && view.active
                opacity: shown ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            // Friends and Messages are made the first time they are opened,
            // off the frame that opens them, and kept from then on; turned
            // off in Settings, they are let go.
            Loader {
                id: friendsPage
                // (Inside the component, `view` is the page's own property: the library goes by this name.)
                readonly property var host: view
                readonly property bool shown: !view.searching && view.section === "friends"
                property bool once: false
                // What to do with it once it is there (a profile asked for from a chat).
                property var then: null
                function with_(act) {
                    if (item !== null)
                        act(item);
                    else {
                        then = act;
                        once = true;
                    }
                }
                onShownChanged: if (shown) once = true
                Component.onCompleted: if (shown) once = true
                onLoaded: {
                    if (then)
                        then(item);
                    then = null;
                }
                anchors.fill: parent
                active: once && view.sociable
                asynchronous: true
                opacity: shown && status === Loader.Ready ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
                sourceComponent: FriendsView {
                    social: friendsPage.host.social
                    mine: friendsPage.host.mine
                    view: friendsPage.host
                    ask: friendsPage.host.ask
                    active: friendsPage.shown && friendsPage.host.active
                    canMessage: true
                    onSettingsRequested: friendsPage.host.settingsRequested()
                    onMessageRequested: user => { friendsPage.host.go("messages"); messagesPage.with_(page => page.openWith(user)); }
                }
            }

            Loader {
                id: messagesPage
                // (Inside the component, `view` is the page's own property: the library goes by this name.)
                readonly property var host: view
                readonly property bool shown: !view.searching && view.section === "messages"
                property bool once: false
                property var then: null
                function with_(act) {
                    if (item !== null)
                        act(item);
                    else {
                        then = act;
                        once = true;
                    }
                }
                onShownChanged: if (shown) once = true
                Component.onCompleted: if (shown) once = true
                onLoaded: {
                    if (then)
                        then(item);
                    then = null;
                }
                anchors.fill: parent
                active: once && view.sociable
                asynchronous: true
                opacity: shown && status === Loader.Ready ? 1 : 0
                visible: opacity > 0
                enabled: shown
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
                sourceComponent: MessagesView {
                    social: messagesPage.host.social
                    chats: messagesPage.host.chats
                    mine: messagesPage.host.mine
                    view: messagesPage.host
                    ask: messagesPage.host.ask
                    active: messagesPage.shown && messagesPage.host.active
                    onSettingsRequested: messagesPage.host.settingsRequested()
                    onProfileRequested: name => { messagesPage.host.go("friends"); friendsPage.with_(page => page.openProfile(name)); }
                    onComposeRequested: sendSheet.openFor(null)
                }
            }

            LibrarySearch {
                id: results
                anchors.fill: parent
                view: view
                library: library
                opacity: view.searching ? 1 : 0
                visible: opacity > 0
                enabled: view.searching
                Behavior on opacity { NumberAnimation { duration: Theme.fast } }
            }

            LibraryNotice {
                id: notice
                anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 16 }
            }
        }
    }

    // A song's menu, over the whole library.
    SongMenu {
        id: songMenu
        mine: view.mine
        view: view
        social: view.social
        onPlaylistRequested: song => view.ask.prompt("New playlist", "Its name", "", "Create", name => view.mine.newPlaylist(name, [song]), 80)
        onSendRequested: song => sendSheet.openFor(song)
    }

    // Who a song goes to, or who to write to (made the first time it is asked for).
    Loader {
        id: sendSheet
        readonly property var host: view
        property bool once: false
        function openFor(song) {
            once = true;
            if (item !== null)
                item.openFor(song);
        }
        anchors.fill: parent
        active: once && view.sociable
        sourceComponent: SendSheet {
            social: sendSheet.host.social
            chats: sendSheet.host.chats
            onPicked: user => { sendSheet.host.go("messages"); messagesPage.with_(page => page.openWith(user)); }
        }
    }

    // (Turned off while one of them was in front: back to the songs.)
    onSociableChanged: if (!sociable && (section === "friends" || section === "messages")) go("music")
}
