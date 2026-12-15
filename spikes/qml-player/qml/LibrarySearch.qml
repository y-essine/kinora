import QtQuick

// What a search found: albums and playlists in a row, then the songs. The
// arrow keys move over the songs; Enter plays the chosen one.
Item {
    id: search

    required property var view
    required property var library

    readonly property string phase: library.searchState
    readonly property bool has: tracks.count > 0 || lists.count > 0
    // The results on screen answer what is in the field.
    readonly property bool settled: phase !== "loading" && library.searchQuery === view.query
    property string corrected: ""
    property int chosen: 0
    property string shownQuery: ""

    function move(by) {
        if (tracks.count === 0)
            return;
        chosen = Math.max(0, Math.min(tracks.count - 1, chosen + by));
        list.pinned = chosen === 0;
        if (chosen === 0)
            list.settle();
        else
            list.positionViewAtIndex(chosen, ListView.Contain);
    }

    // Plays the chosen song, or queues it. `false` when there is none yet.
    function accept(queue) {
        if (!settled || tracks.count === 0)
            return false;
        const item = view.plain(tracks.get(Math.min(chosen, tracks.count - 1)));
        if (queue)
            view.enqueue(item);
        else
            view.play(item);
        return true;
    }

    function show() {
        let found = {};
        try {
            found = JSON.parse(library.searchJson);
        } catch (e) {
            found = {};
        }
        tracks.clear();
        lists.clear();
        if (found.tracks && found.tracks.length > 0)
            tracks.append(found.tracks);
        if (found.lists && found.lists.length > 0)
            lists.append(found.lists);
        corrected = found.corrected || "";
        // The same search with more in it (its albums arrived) stays where it is.
        const same = shownQuery === library.searchQuery && shownQuery.length > 0;
        shownQuery = library.searchQuery;
        if (same) {
            chosen = Math.min(chosen, Math.max(0, tracks.count - 1));
            list.settle();
            return;
        }
        chosen = 0;
        list.pinned = true;
        list.settle();
    }

    ListModel { id: tracks }
    ListModel { id: lists }

    Connections {
        target: search.library
        function onSearchJsonChanged() { search.show(); }
    }
    Component.onCompleted: show()

    component Words: Column {
        property string icon
        property string title
        property string message
        property string action
        signal activated()
        spacing: 0
        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: parent.icon; size: 34; color: Theme.textFaint }
        Item { width: 1; height: 14 }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: parent.title
            color: Theme.text
            wrapMode: Text.WordWrap
            font.pixelSize: 19
            font.weight: Font.Bold
        }
        Item { width: 1; height: 6 }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: parent.message
            color: Theme.textDim
            wrapMode: Text.WordWrap
            lineHeight: 1.25
            font.pixelSize: 14
        }
        Item { width: 1; height: parent.action.length > 0 ? 18 : 0 }
        TextButton {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: parent.action.length > 0
            label: parent.action
            onActivated: parent.activated()
        }
    }

    ListView {
        SmoothScroll {}
        id: list

        readonly property real gutter: search.view.gutter

        // New results start at their top, whatever loads above the songs.
        property bool pinned: true
        onMovementStarted: pinned = false
        onMovementEnded: pinned = atYBeginning
        function settle() {
            if (pinned && !moving)
                contentY = originY - topMargin;
        }
        onOriginYChanged: settle()
        onContentHeightChanged: settle()

        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(parent.width, 1040)
        height: parent.height
        leftMargin: gutter
        rightMargin: gutter
        bottomMargin: 16
        model: tracks
        reuseItems: true
        cacheBuffer: 400
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200
        visible: !search.view.linking && (search.phase === "ready" || (search.phase === "loading" && search.has))
        opacity: search.phase === "loading" ? 0.45 : 1

        Behavior on opacity { NumberAnimation { duration: Theme.fast } }

        delegate: LibraryRow {
            width: list.width - list.gutter * 2
            view: search.view
            chosen: index === search.chosen && search.view.typing
        }

        header: Item {
            width: list.width - list.gutter * 2
            height: top.height

            Column {
                id: top
                x: -list.gutter
                width: list.width
                spacing: 0

                Item { width: 1; height: 6 }
                Text {
                    x: list.gutter
                    width: parent.width - list.gutter * 2
                    height: visible ? 30 : 0
                    visible: search.corrected.length > 0
                    verticalAlignment: Text.AlignVCenter
                    text: "Showing results for “" + search.corrected + "”"
                    color: Theme.textDim
                    elide: Text.ElideRight
                    font.pixelSize: 14
                }
                LibraryShelf {
                    width: parent.width
                    visible: lists.count > 0
                    title: "Albums and playlists"
                    view: search.view
                    model: lists
                    square: true
                    side: list.width < 600 ? 132 : 156
                    gap: search.view.gap
                    gutter: list.gutter
                }
                Item { width: 1; height: lists.count > 0 ? 6 : 0 }
                Text {
                    x: list.gutter
                    height: 44
                    visible: tracks.count > 0
                    verticalAlignment: Text.AlignVCenter
                    text: "Songs"
                    color: Theme.text
                    font.pixelSize: 19
                    font.weight: Font.Bold
                    font.letterSpacing: -0.2
                }
            }
        }

        footer: Item {
            width: list.width - list.gutter * 2
            height: 44
            Text {
                anchors.centerIn: parent
                visible: tracks.count > 0 && parent.width > 520
                text: "↑ ↓ to choose  ·  Enter plays  ·  Shift+Enter adds to the queue"
                color: Theme.textFaint
                font.pixelSize: 12
            }
        }
    }

    // Nothing to show yet: where the results will be.
    Column {
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(parent.width, 1040) - search.view.gutter * 2
        y: 14
        spacing: 0
        visible: !search.view.linking && (search.phase === "loading" || search.phase === "idle") && !search.has

        Rectangle { width: 120; height: 16; radius: 8; color: Theme.alpha(Theme.surface2, 0.7) }
        Item { width: 1; height: 20 }
        Repeater {
            model: Math.max(3, Math.min(9, Math.floor((search.height - 60) / 62)))
            Item {
                required property int index
                width: parent.width
                height: 62
                Rectangle { x: 8; anchors.verticalCenter: parent.verticalCenter; width: 46; height: 46; radius: 8; color: Theme.alpha(Theme.surface2, 0.7) }
                Rectangle { x: 68; y: 16; width: parent.width * (0.32 + (index * 37 % 23) / 100); height: 12; radius: 6; color: Theme.alpha(Theme.surface2, 0.7) }
                Rectangle { x: 68; y: 37; width: parent.width * (0.18 + (index * 53 % 17) / 100); height: 10; radius: 5; color: Theme.alpha(Theme.surface2, 0.45) }
            }
        }
    }

    Words {
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -24
        width: Math.min(440, parent.width - 48)
        visible: search.view.linking
        icon: "link"
        title: "Play this link"
        message: "Press Enter and the DJ starts from this song or playlist."
        action: "Play"
        onActivated: search.view.submit(false)
    }

    Words {
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -24
        width: Math.min(440, parent.width - 48)
        visible: !search.view.linking && search.phase === "empty"
        icon: "search"
        title: "Nothing found for “" + search.library.searchQuery + "”"
        message: "Check the spelling, or try fewer words: an artist, a song, a mood."
    }

    Words {
        anchors.centerIn: parent
        anchors.verticalCenterOffset: -24
        width: Math.min(440, parent.width - 48)
        visible: !search.view.linking && search.phase === "error"
        icon: "alert"
        title: "The search did not go through"
        message: search.library.searchError
        action: "Try Again"
        onActivated: search.library.search(search.view.query)
    }
}
