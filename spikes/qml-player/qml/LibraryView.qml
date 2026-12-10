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
    // On screen. Home is only asked for once it is.
    property bool active: true

    readonly property bool typing: field.typing
    // The library's controller, for Settings (the account lives there).
    readonly property alias controller: library
    signal settingsRequested()
    readonly property real gutter: width < 720 ? 16 : 24
    readonly property real gap: width < 720 ? 12 : 16
    // Cards are at least 184 wide (216 on a large screen); a wider window
    // gets more of them.
    readonly property int columns: Math.max(2, Math.floor((width - gutter * 2 + gap) / ((width >= 1500 ? 216 : 184) + gap)))
    readonly property real side: Math.floor((width - gutter * 2 - (columns - 1) * gap) / columns)
    readonly property real barHeight: width < 720 ? 62 : 72
    // The track that is heard, to mark it where it is listed.
    readonly property string playingId: dj.hasTrack ? (dj.blend < 0.5 ? dj.idA : dj.idB) : ""

    // What is in the field, tidied.
    property string query: ""
    readonly property bool linking: query.length > 0 && library.isLink(query)
    readonly property bool searching: query.length >= 2

    function focusSearch() {
        field.take();
    }

    function searchFor(words) {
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
        return item.subtitle.split(" · ")[0];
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
        dj.playTrackNext(item.iid, item.title, artist(item), item.cover, item.seconds);
        notice.say(playing ? "Plays next: " + item.title : "Starting with " + item.title);
    }

    function enqueue(item) {
        const playing = dj.hasTrack;
        dj.enqueueTrack(item.iid, item.title, artist(item), item.cover, item.seconds);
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
            visible: view.width >= 940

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
            readonly property real room: view.width - view.gutter * 2 - (side.visible ? side.width + 10 : 0)
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(640, brand.visible ? view.width - (brand.width + view.gutter + 28) * 2 : room)
            x: brand.visible ? Math.round((view.width - width) / 2) : view.gutter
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
            anchors.fill: parent
            view: view
            library: library
            dj: view.dj
            connect: view.connect
            opacity: view.searching ? 0 : 1
            visible: opacity > 0
            enabled: !view.searching
            Behavior on opacity { NumberAnimation { duration: Theme.fast } }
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
