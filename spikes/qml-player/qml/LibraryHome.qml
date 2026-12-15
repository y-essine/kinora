import QtQuick

// Home: what was played lately, the account's mixes and playlists, then the
// music of its Home feed, a topic at a time, for as long as it is scrolled.
// Without an account: a way in (search, a link, the popular mix).
Item {
    id: home

    required property var view
    required property var library
    required property var dj
    property var connect: null

    readonly property bool bare: !library.signedIn
    readonly property string phase: library.homeState
    property var chips: []
    property string mixesTitle: "Made for you"
    property string playlistsTitle: "Your playlists"
    readonly property real cardHeight: Math.round(view.side * 9 / 16) + 10 + 38 + 3 + 18
    readonly property int tileColumns: width < 720 ? 2 : (width < 1200 ? 3 : 4)
    // Recent picks fill whole rows, two at most.
    readonly property int tileCount: recent.count >= tileColumns ? Math.min(2, Math.floor(recent.count / tileColumns)) * tileColumns : recent.count
    readonly property var tries: ["Lo-fi beats", "Deep house", "Jazz classics", "Synthwave", "Indie folk", "Piano", "90s hip hop", "Afrobeats"]

    function rows(json) {
        try {
            const parsed = JSON.parse(json);
            return Array.isArray(parsed) ? parsed : [];
        } catch (e) {
            return [];
        }
    }

    function fill(model, list) {
        model.clear();
        if (list.length > 0)
            model.append(list);
    }

    function showShelves() {
        const shelves = rows(library.shelvesJson);
        const find = key => shelves.find(shelf => shelf.key === key);
        const mixShelf = find("mixes"), listShelf = find("playlists");
        fill(mixes, mixShelf ? mixShelf.items : []);
        fill(playlists, listShelf ? listShelf.items : []);
        if (mixShelf)
            mixesTitle = mixShelf.title;
        if (listShelf)
            playlistsTitle = listShelf.title;
    }

    function greeting() {
        const hour = new Date().getHours();
        return hour < 5 ? "Still up" : (hour < 12 ? "Good morning" : (hour < 18 ? "Good afternoon" : "Good evening"));
    }

    ListModel { id: feed }
    ListModel { id: recent }
    ListModel { id: mixes }
    ListModel { id: playlists }

    Connections {
        target: home.library
        function onFeedJsonChanged() { home.fill(feed, home.rows(home.library.feedJson)); }
        function onFeedAppended(json) { feed.append(home.rows(json)); }
        function onRecentJsonChanged() { home.fill(recent, home.rows(home.library.recentJson)); }
        function onShelvesJsonChanged() { home.showShelves(); }
        function onChipsJsonChanged() { home.chips = home.rows(home.library.chipsJson); }
        function onFeedMoreChanged() {
            if (home.library.feedMore === "" && grid.nearEnd)
                Qt.callLater(home.library.loadMore);
        }
    }

    Component.onCompleted: {
        fill(feed, rows(library.feedJson));
        fill(recent, rows(library.recentJson));
        showShelves();
        chips = rows(library.chipsJson);
    }

    component Ghost: Rectangle {
        radius: 12
        color: Theme.alpha(Theme.surface2, 0.7)
    }

    // A card that is not there yet.
    component GhostCard: Item {
        width: home.view.side
        height: home.cardHeight
        Ghost { width: parent.width; height: Math.round(parent.width * 9 / 16) }
        Ghost { y: Math.round(parent.width * 9 / 16) + 12; width: parent.width * 0.82; height: 12; radius: 6 }
        Ghost { y: Math.round(parent.width * 9 / 16) + 34; width: parent.width * 0.5; height: 10; radius: 5 }
    }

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

    GridView {
        SmoothScroll {}
        id: grid

        readonly property bool nearEnd: contentHeight > 0 && contentY + height > originY + contentHeight - cellHeight * 2
        onNearEndChanged: if (nearEnd) home.library.loadMore()

        // At the top until it is scrolled: what loads above the feed (the
        // shelves, the recent picks) must not push the page down.
        property bool pinned: true
        onMovementStarted: pinned = false
        onMovementEnded: pinned = atYBeginning
        function settle() {
            if (pinned && !moving)
                contentY = originY - topMargin;
        }
        onOriginYChanged: settle()
        onContentHeightChanged: settle()

        anchors.fill: parent
        leftMargin: home.view.gutter
        bottomMargin: 12
        cellWidth: home.view.side + home.view.gap
        cellHeight: home.cardHeight + 14
        model: feed
        reuseItems: true
        cacheBuffer: Math.max(0, cellHeight * 2)
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200

        delegate: LibraryCard {
            view: home.view
            side: home.view.side
        }

        header: Item {
            width: grid.width - home.view.gutter
            height: top.height
            onHeightChanged: Qt.callLater(grid.settle)

            Column {
                id: top
                x: -home.view.gutter
                width: home.width
                spacing: 0

                // ---- A song another of the account's devices had (Kinora Connect) ----
                ContinueRow {
                    x: home.view.gutter
                    width: parent.width - home.view.gutter * 2
                    connect: home.connect
                }

                // ---- The way in, without an account ----
                // On a tall window it sits a little down, not against the top.
                Item { width: 1; height: home.bare ? Math.max(0, Math.round((grid.height - 620) * 0.22)) : 0 }
                Item {
                    width: parent.width
                    height: visible ? hero.height + 8 : 0
                    visible: home.bare

                    Rectangle {
                        id: hero
                        readonly property bool roomy: width >= 680
                        x: home.view.gutter
                        y: 8
                        width: parent.width - home.view.gutter * 2
                        height: Math.max(heroWords.height + (roomy ? 72 : 48), roomy ? 250 : 0)
                        radius: 22
                        border.width: 1
                        border.color: Theme.line
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: Theme.alpha(Theme.surface2, 0.92) }
                            GradientStop { position: 1; color: Theme.alpha(Theme.surface1, 0.72) }
                        }

                        Column {
                            id: heroWords
                            x: hero.roomy ? 40 : 22
                            anchors.verticalCenter: parent.verticalCenter
                            width: hero.width - x * 2 - (hero.roomy ? Math.min(260, hero.width * 0.3) : 0)
                            spacing: 0

                            Text { text: "KINORA DJ"; color: Theme.accent; font.pixelSize: 11; font.weight: Font.Bold; font.letterSpacing: 1.4 }
                            Item { width: 1; height: 10 }
                            Text {
                                width: parent.width
                                text: "What should the music start from?"
                                color: Theme.text
                                wrapMode: Text.WordWrap
                                font.pixelSize: hero.roomy ? 30 : 24
                                font.weight: Font.ExtraBold
                                font.letterSpacing: -0.6
                            }
                            Item { width: 1; height: 10 }
                            Text {
                                width: Math.min(parent.width, 520)
                                text: "Search for a song, an album or a playlist, or paste a YouTube link. The DJ picks what comes after and mixes one track into the next."
                                color: Theme.textDim
                                wrapMode: Text.WordWrap
                                lineHeight: 1.25
                                font.pixelSize: 15
                            }
                            Item { width: 1; height: 22 }
                            Flow {
                                width: parent.width
                                spacing: 10
                                TextButton {
                                    primary: true
                                    icon: "sparkle"
                                    label: "Play the Popular Mix"
                                    onActivated: home.view.play({ kind: "mymix", iid: "", title: "Popular Mix", subtitle: "", cover: "", thumb: "", seconds: 0, badge: "", wide: true })
                                }
                                TextButton { label: "Search for music"; onActivated: home.view.focusSearch() }
                            }
                        }

                        // A record at rest, with Kinora's lamp for a label.
                        Item {
                            visible: hero.roomy
                            anchors { right: parent.right; rightMargin: 44; verticalCenter: parent.verticalCenter }
                            width: Math.min(190, hero.height - 56)
                            height: width
                            Rectangle { anchors.fill: parent; radius: width / 2; color: "#08080a"; border.width: 1; border.color: Qt.rgba(1, 1, 1, 0.1) }
                            Repeater {
                                model: 5
                                Rectangle {
                                    required property int index
                                    anchors.centerIn: parent
                                    width: parent.width * (0.9 - index * 0.09)
                                    height: width
                                    radius: width / 2
                                    color: "transparent"
                                    border.width: 1
                                    border.color: Qt.rgba(1, 1, 1, 0.055)
                                }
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
                                LibraryIcon { anchors.centerIn: parent; name: "note"; size: parent.width * 0.42; color: Theme.accentInk }
                            }
                        }
                    }
                }

                // ---- A greeting, and what was played lately ----
                Item {
                    width: parent.width
                    height: 58
                    visible: !home.bare || recent.count > 0

                    Text {
                        x: home.view.gutter
                        anchors.verticalCenter: parent.verticalCenter
                        text: home.bare ? "Jump back in" : home.greeting()
                        color: Theme.text
                        font.pixelSize: home.bare ? 19 : 28
                        font.weight: home.bare ? Font.Bold : Font.ExtraBold
                        font.letterSpacing: home.bare ? -0.2 : -0.6
                    }
                }

                Flow {
                    id: tiles
                    readonly property real tileWidth: Math.floor((width - (home.tileColumns - 1) * spacing) / home.tileColumns)
                    x: home.view.gutter
                    width: parent.width - home.view.gutter * 2
                    spacing: home.view.gap > 12 ? 12 : 10
                    visible: recent.count > 0

                    Repeater {
                        model: recent
                        LibraryTile {
                            view: home.view
                            width: tiles.tileWidth
                            visible: index < home.tileCount
                        }
                    }
                }

                Item { width: 1; height: recent.count > 0 ? 18 : 0 }

                // ---- Something to try, without an account ----
                Column {
                    x: home.view.gutter
                    width: parent.width - home.view.gutter * 2
                    visible: home.bare
                    spacing: 0

                    Text { height: 40; verticalAlignment: Text.AlignVCenter; text: "Try a search"; color: Theme.text; font.pixelSize: 19; font.weight: Font.Bold; font.letterSpacing: -0.2 }
                    Item { width: 1; height: 6 }
                    Flow {
                        width: parent.width
                        spacing: 8
                        Repeater {
                            model: home.tries
                            LibraryChip {
                                required property string modelData
                                label: modelData
                                onActivated: home.view.searchFor(modelData)
                            }
                        }
                    }
                    Item { width: 1; height: 26 }
                    Row {
                        spacing: 10
                        LibraryIcon { anchors.verticalCenter: parent.verticalCenter; name: "person"; size: 18; color: Theme.textFaint }
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, home.width - home.view.gutter * 2 - 30)
                            text: "With a YouTube account, your mixes, playlists and Home appear here. <a href=\"#\">Sign in</a>"
                            textFormat: Text.StyledText
                            linkColor: Theme.accent
                            color: Theme.textFaint
                            wrapMode: Text.WordWrap
                            font.pixelSize: 13
                            onLinkActivated: home.view.settingsRequested()
                            HoverHandler { cursorShape: parent.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }
                        }
                    }
                    Item { width: 1; height: 20 }
                }

                // ---- Home did not load ----
                Item {
                    width: parent.width
                    height: 300
                    visible: !home.bare && home.phase === "error"
                    Words {
                        anchors.centerIn: parent
                        width: Math.min(420, parent.width - 48)
                        icon: "alert"
                        title: "Home did not load"
                        message: home.library.homeError
                        action: home.library.signInLost ? "Fix the Sign-in" : "Try Again"
                        onActivated: home.library.signInLost ? home.view.settingsRequested() : home.library.refresh()
                    }
                }

                // ---- Still loading: where things will be ----
                Column {
                    width: parent.width
                    visible: !home.bare && home.phase === "loading"
                    spacing: 0
                    Repeater {
                        model: grid.height > 800 ? 3 : 2
                        Column {
                            width: parent.width
                            Item {
                                width: parent.width
                                height: 52
                                Ghost { x: home.view.gutter; anchors.verticalCenter: parent.verticalCenter; width: 150; height: 16; radius: 8 }
                            }
                            Row {
                                x: home.view.gutter
                                spacing: home.view.gap
                                Repeater { model: home.view.columns; GhostCard { height: home.cardHeight - 12 } }
                            }
                        }
                    }
                }

                // ---- The account's shelves ----
                LibraryShelf {
                    width: parent.width
                    visible: !home.bare && home.phase === "ready" && mixes.count > 0
                    height: visible ? implicitShelf : 0
                    readonly property real implicitShelf: 40 + 12 + cardHeight
                    title: home.mixesTitle
                    view: home.view
                    model: mixes
                    side: home.view.side
                    gap: home.view.gap
                    gutter: home.view.gutter
                }
                Item { width: 1; height: playlists.count > 0 && home.phase === "ready" ? 10 : 0 }
                LibraryShelf {
                    width: parent.width
                    visible: !home.bare && home.phase === "ready" && playlists.count > 0
                    height: visible ? implicitShelf : 0
                    readonly property real implicitShelf: 40 + 12 + cardHeight
                    title: home.playlistsTitle
                    view: home.view
                    model: playlists
                    side: home.view.side
                    gap: home.view.gap
                    gutter: home.view.gutter
                }

                // ---- The feed's title and its topics ----
                Item {
                    width: parent.width
                    height: 58
                    visible: !home.bare && home.phase === "ready"

                    Text {
                        x: home.view.gutter
                        y: 14
                        height: 40
                        verticalAlignment: Text.AlignVCenter
                        text: "From your Home"
                        color: Theme.text
                        font.pixelSize: 19
                        font.weight: Font.Bold
                        font.letterSpacing: -0.2
                    }
                    Spinner {
                        anchors { right: parent.right; rightMargin: home.view.gutter + 4; verticalCenter: parent.verticalCenter; verticalCenterOffset: 7 }
                        size: 18
                        visible: home.library.refreshing
                    }
                }
                ListView {
                    SmoothScroll {}
                    width: parent.width
                    height: visible ? 34 : 0
                    visible: !home.bare && home.phase === "ready" && home.chips.length > 1
                    orientation: ListView.Horizontal
                    leftMargin: home.view.gutter
                    rightMargin: home.view.gutter
                    spacing: 8
                    boundsBehavior: Flickable.StopAtBounds
                    model: home.chips
                    delegate: LibraryChip {
                        required property int index
                        required property var modelData
                        label: modelData.title
                        chosen: index === home.library.chip
                        onActivated: home.library.selectChip(index)
                    }
                }
                Item { width: 1; height: home.bare ? 0 : 18 }
            }
        }

        footer: Item {
            readonly property string feedState: home.library.feedState
            readonly property string more: home.library.feedMore
            readonly property bool shown: !home.bare && home.phase === "ready"

            width: grid.width - home.view.gutter * 2
            height: !shown ? 12 : (feedState === "loading" ? ghosts.height : (feedState === "ready" ? (more === "end" ? 28 : 84) : 220))

            Flow {
                id: ghosts
                width: parent.width + home.view.gap
                spacing: home.view.gap
                visible: parent.shown && parent.feedState === "loading"
                Repeater {
                    model: home.view.columns * 2
                    Item {
                        width: home.view.side
                        height: home.cardHeight + 14 - home.view.gap
                        GhostCard {}
                    }
                }
            }

            Words {
                anchors.centerIn: parent
                width: Math.min(420, parent.width)
                visible: parent.shown && (parent.feedState === "empty" || parent.feedState === "error")
                icon: parent.feedState === "error" ? "alert" : "note"
                title: parent.feedState === "error" ? "This did not load" : "Nothing here right now"
                message: parent.feedState === "error" ? home.library.homeError
                       : (home.chips.length > 1 ? "YouTube has nothing under this topic at the moment. Try another one."
                                                : "YouTube sent an empty Home. Search for something, or start My Mix.")
                action: parent.feedState === "error" ? "Try Again" : ""
                onActivated: home.library.selectChip(home.library.chip)
            }

            Spinner {
                anchors.centerIn: parent
                size: 24
                visible: parent.shown && parent.feedState === "ready" && parent.more === "loading"
            }

            Row {
                anchors.centerIn: parent
                spacing: 12
                visible: parent.shown && parent.feedState === "ready" && parent.more === "error"
                Text { anchors.verticalCenter: parent.verticalCenter; text: "More did not load."; color: Theme.textDim; font.pixelSize: 14 }
                TextButton { implicitHeight: 36; label: "Try Again"; onActivated: home.library.loadMore() }
            }
        }
    }

    // Where the page is, thin, only while it moves or is pointed at.
    Rectangle {
        anchors { right: parent.right; rightMargin: 3 }
        y: grid.visibleArea.yPosition * grid.height + 2
        width: 4
        height: Math.max(28, grid.visibleArea.heightRatio * grid.height - 4)
        radius: 2
        color: Qt.rgba(1, 1, 1, 0.22)
        visible: grid.visibleArea.heightRatio < 1
        opacity: grid.moving ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: 300 } }
    }
}
