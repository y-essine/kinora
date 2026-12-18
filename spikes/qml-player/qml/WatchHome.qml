import QtQuick

// Watch mode's Home, and its two neighbours on the rail. Home: what was
// left unfinished, the videos saved to this computer (when there are any),
// the newest of the subscriptions, Watch later, then what YouTube recommends
// as a grid that goes on. Subscriptions, History and the saved videos
// ("See all") are the same grid with one list each. Without a connection
// Home is the saved videos alone.
Item {
    id: home

    required property var view
    required property var watch

    readonly property string section: view.section
    // No account: Home has no feed of its own to show.
    readonly property bool anon: watch.homeState === "anon"
    // No connection: Home has only what is on this computer to show.
    readonly property bool cutOff: !view.online
    // The grid lists the saved videos: asked for ("See all"), or all there is.
    readonly property bool savedGrid: section === "offline" || (section === "home" && cutOff)
    readonly property string state_: savedGrid ? ((section === "offline" ? savedAll.count : saved.count) > 0 ? "ready" : "empty")
        : (section === "home" ? watch.homeState : (section === "subs" ? (watch.signedIn ? watch.subsState : "anon") : (history.count > 0 ? "ready" : "empty")))
    // The saved videos that are whole, the newest first; and every one, with those that still come.
    readonly property var savedDone: view.offlineAll.list.filter(s => s.state === "done")
    readonly property string savedIds: view.offlineAll.list.map(s => s.id + ":" + (s.state === "done" ? 1 : 0)).join(",")
    onSavedIdsChanged: fillSaved()

    function fillSaved() {
        view.fill(saved, savedDone);
        view.fill(savedAll, view.offlineAll.list);
    }

    ListModel { id: feed }
    ListModel { id: subs }
    ListModel { id: later }
    ListModel { id: going }
    ListModel { id: history }
    ListModel { id: saved }
    ListModel { id: savedAll }

    function seen() {
        const all = view.thing(watch.seenJson);
        view.fill(going, all["continue"] || []);
        view.fill(history, all.history || []);
    }

    Component.onCompleted: {
        view.fill(feed, view.rows(watch.feedJson));
        view.fill(subs, view.rows(watch.subsJson));
        view.fill(later, view.rows(watch.laterJson));
        seen();
        fillSaved();
    }

    Connections {
        target: home.watch
        function onFeedJsonChanged() { home.view.fill(feed, home.view.rows(home.watch.feedJson)); }
        function onFeedAppended(json) {
            const more = home.view.rows(json);
            if (more.length > 0)
                feed.append(more.map(home.view.norm));
        }
        function onSubsJsonChanged() { home.view.fill(subs, home.view.rows(home.watch.subsJson)); }
        function onLaterJsonChanged() { home.view.fill(later, home.view.rows(home.watch.laterJson)); }
        function onSeenJsonChanged() { home.seen(); }
    }

    function all(model) {
        const list = [];
        for (let i = 0; i < model.count; i++)
            list.push(view.norm(model.get(i)));
        return list;
    }

    GridView {
        SmoothScroll {}
        id: grid

        // Stays at the top while what is above the grid arrives.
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
        // (Room for the video in the corner.)
        bottomMargin: home.view.hasVideo ? 120 : 16
        cellWidth: home.view.side + home.view.gap
        cellHeight: home.view.cardHeight + 18
        model: home.savedGrid ? (home.section === "offline" ? savedAll : saved)
             : (home.section === "home" ? (home.anon ? null : feed) : (home.section === "subs" ? subs : history))
        cacheBuffer: Math.max(0, cellHeight * 2)
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200
        onModelChanged: { pinned = true; Qt.callLater(settle); }
        onAtYEndChanged: {
            if (atYEnd && home.section === "home" && !home.cutOff && home.watch.feedMore && feed.count > 0)
                home.watch.loadMore();
        }

        delegate: WatchCard {
            required property var model
            view: home.view
            video: model
            side: home.view.side
            removable: home.section === "history"
            savedLine: home.savedGrid
            onActivated: home.view.open(pick())
            onRemoved: home.watch.forget(model.vid)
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

                // ---- Without an account: the way in ----
                Item {
                    width: parent.width
                    height: visible ? hero.height + 16 : 0
                    visible: home.section === "home" && home.anon && !home.cutOff

                    Rectangle {
                        id: hero
                        readonly property bool roomy: width >= 680
                        x: home.view.gutter
                        y: 8
                        width: parent.width - home.view.gutter * 2
                        height: words.height + (roomy ? 72 : 48)
                        radius: 22
                        border.width: 1
                        border.color: Theme.line
                        gradient: Gradient {
                            orientation: Gradient.Horizontal
                            GradientStop { position: 0; color: Theme.alpha(Theme.surface2, 0.92) }
                            GradientStop { position: 1; color: Theme.alpha(Theme.surface1, 0.72) }
                        }

                        Column {
                            id: words
                            x: hero.roomy ? 40 : 22
                            anchors.verticalCenter: parent.verticalCenter
                            width: hero.width - x * 2
                            spacing: 0

                            Text { text: "KINORA WATCH"; color: Theme.accent; font.pixelSize: 11; font.weight: Font.Bold; font.letterSpacing: 1.4 }
                            Item { width: 1; height: 10 }
                            Text {
                                width: parent.width
                                text: "What do you want to watch?"
                                color: Theme.text
                                wrapMode: Text.WordWrap
                                font.pixelSize: hero.roomy ? 30 : 24
                                font.weight: Font.ExtraBold
                                font.letterSpacing: -0.6
                            }
                            Item { width: 1; height: 10 }
                            Text {
                                width: Math.min(parent.width, 560)
                                text: "Search for a video or a channel, or paste a YouTube link. With a YouTube account in Settings, your subscriptions and recommendations show up here; videos always play without it."
                                color: Theme.textDim
                                wrapMode: Text.WordWrap
                                lineHeight: 1.25
                                font.pixelSize: 15
                            }
                            Item { width: 1; height: 22 }
                            Flow {
                                width: parent.width
                                spacing: 10
                                TextButton { primary: true; label: "Search videos"; onActivated: home.view.focusSearch() }
                                TextButton { label: "Add a YouTube account"; onActivated: home.view.settingsRequested() }
                            }
                        }
                    }
                }

                // ---- From another device of the Kinora account ----
                WatchContinue {
                    width: parent.width
                    view: home.view
                    visible: height > 0 && home.section === "home" && !home.cutOff
                }

                // ------------------------------------------------------ Home
                WatchShelf {
                    width: parent.width
                    visible: home.section === "home" && going.count > 0 && !home.cutOff
                    view: home.view
                    title: "Continue watching"
                    model: going
                    side: Math.min(home.view.side, 300)
                    removable: true
                    onRemoved: id => home.watch.forget(id)
                }
                Item { width: 1; height: 14; visible: home.section === "home" && going.count > 0 && !home.cutOff }

                // ---- Saved to this computer: only when something is ----
                WatchShelf {
                    width: parent.width
                    visible: home.section === "home" && saved.count > 0 && !home.cutOff
                    view: home.view
                    title: "Offline"
                    note: home.view.offlineAll.size
                    action: "See all"
                    model: saved
                    side: Math.min(home.view.side, 300)
                    onActionPicked: home.view.go("offline")
                }
                Item { width: 1; height: 14; visible: home.section === "home" && saved.count > 0 && !home.cutOff }

                WatchShelf {
                    width: parent.width
                    visible: home.section === "home" && subs.count > 0 && !home.cutOff
                    view: home.view
                    title: "Subscriptions"
                    note: "Newest first"
                    action: "See all"
                    model: subs
                    side: Math.min(home.view.side, 300)
                    onActionPicked: home.view.go("subs")
                }
                Item { width: 1; height: 14; visible: home.section === "home" && subs.count > 0 && !home.cutOff }

                WatchShelf {
                    width: parent.width
                    visible: home.section === "home" && later.count > 0 && !home.cutOff
                    view: home.view
                    title: "Watch later"
                    note: later.count === 1 ? "1 video" : later.count + " videos"
                    action: "Play all"
                    model: later
                    side: Math.min(home.view.side, 300)
                    onActionPicked: home.view.openQueue(home.all(later), 0, "Watch later")
                }
                Item { width: 1; height: 14; visible: home.section === "home" && later.count > 0 && !home.cutOff }

                // ---- The heading over the grid ----
                Item {
                    width: parent.width
                    height: 54
                    visible: !(home.section === "home" && home.anon) || home.savedGrid

                    Row {
                        x: home.view.gutter
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: 10
                        Text {
                            id: heading
                            readonly property bool small: home.section === "home" && !home.cutOff
                            text: home.savedGrid ? "Offline" : (home.section === "home" ? "Recommended" : (home.section === "subs" ? "Subscriptions" : "History"))
                            color: Theme.text
                            font.pixelSize: small ? 19 : 28
                            font.weight: small ? Font.Bold : Font.ExtraBold
                            font.letterSpacing: small ? -0.2 : -0.6
                        }
                        // (How much room they take, and why nothing comes when something waits.)
                        Text {
                            anchors.baseline: heading.baseline
                            visible: home.savedGrid && text.length > 0
                            text: {
                                const all = home.view.offlineAll;
                                const parts = [];
                                if (home.cutOff)
                                    parts.push("No connection");
                                if (all.size.length > 0)
                                    parts.push(all.size);
                                if (all.waiting === "metered")
                                    parts.push("Downloads wait for an unmetered connection");
                                else if (all.waiting === "held")
                                    parts.push("Downloads are paused for a while");
                                return parts.join(" · ");
                            }
                            color: Theme.textFaint
                            font.pixelSize: 13
                        }
                    }
                    Row {
                        anchors { right: parent.right; rightMargin: home.view.gutter; verticalCenter: parent.verticalCenter }
                        spacing: 8
                        LibraryButton {
                            visible: home.section === "subs" && subs.count > 0
                            icon: "play"
                            label: "Play all"
                            size: 34
                            onActivated: home.view.openQueue(home.all(subs), 0, "Subscriptions")
                        }
                        LibraryButton {
                            visible: home.section === "history" && history.count > 0
                            icon: "trash"
                            label: "Clear history"
                            hint: "Forgets what was watched here. YouTube's own history is not touched"
                            size: 34
                            onActivated: home.watch.clearHistory()
                        }
                    }
                }

                // ---- Home's topics, as YouTube has them: All first ----
                ListView {
                    id: topics
                    SmoothScroll {}
                    readonly property bool shown: home.section === "home" && !home.anon && !home.cutOff && count > 1
                    width: parent.width
                    height: shown ? 34 : 0
                    visible: shown
                    orientation: ListView.Horizontal
                    leftMargin: home.view.gutter
                    rightMargin: home.view.gutter
                    spacing: 8
                    boundsBehavior: Flickable.StopAtBounds
                    model: home.view.rows(home.watch.chipsJson)
                    delegate: LibraryChip {
                        required property int index
                        required property var modelData
                        label: modelData.title
                        chosen: index === home.watch.chip
                        onActivated: home.watch.selectChip(index)
                    }
                }
                Item { width: 1; height: topics.shown ? 18 : 0 }

                // ---- Nothing to show in the grid, and why ----
                Item {
                    width: parent.width
                    height: visible ? Math.max(260, grid.height - y - 40) : 0
                    visible: home.state_ !== "ready" && (home.savedGrid || !(home.section === "home" && home.anon))

                    Spinner { anchors.centerIn: parent; size: 36; visible: home.state_ === "loading" }

                    Column {
                        anchors.centerIn: parent
                        width: Math.min(440, parent.width - 48)
                        spacing: 12
                        visible: home.state_ !== "loading"

                        LibraryIcon {
                            anchors.horizontalCenter: parent.horizontalCenter
                            name: home.savedGrid ? (home.cutOff ? "cloud-off" : "download")
                                : (home.state_ === "error" ? "alert" : (home.section === "history" ? "history" : (home.section === "subs" ? "subscriptions" : "watch")))
                            size: 38
                            color: Theme.textFaint
                        }
                        Text {
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            wrapMode: Text.WordWrap
                            text: home.savedGrid ? (home.cutOff ? "You're offline" : "Nothing saved offline yet")
                                : home.state_ === "error" ? (home.section === "home" && home.watch.homeError.length > 0 ? home.watch.homeError : "That did not load.")
                                : (home.section === "history" ? "Nothing watched yet"
                                : (home.section === "subs" ? (home.state_ === "anon" ? "Subscriptions need a YouTube account" : "No new videos from your subscriptions")
                                : (home.watch.chip > 0 ? "Nothing under this topic right now" : "Nothing recommended right now")))
                            color: Theme.text
                            font.pixelSize: 17
                            font.weight: Font.Bold
                        }
                        Text {
                            width: parent.width
                            horizontalAlignment: Text.AlignHCenter
                            wrapMode: Text.WordWrap
                            lineHeight: 1.25
                            text: home.savedGrid ? "Videos you save offline show up here, ready to watch with no connection. Right-click a video, then Save offline."
                                : home.state_ === "error" ? "Check the connection and try again."
                                : (home.section === "history" ? "Videos you watch here are kept on this computer, with where you stopped."
                                : (home.state_ === "anon" ? "Add one in Settings. It is only used to read your feeds; videos play without it."
                                : (home.section === "home" && home.watch.chip > 0 ? "Try another one." : "Search for something above.")))
                            color: Theme.textDim
                            font.pixelSize: 14
                        }
                        Item { width: 1; height: 4 }
                        TextButton {
                            anchors.horizontalCenter: parent.horizontalCenter
                            visible: !home.savedGrid && (home.state_ === "error" || home.state_ === "anon")
                            primary: true
                            label: home.state_ === "error" ? "Try again" : "Open Settings"
                            onActivated: home.state_ !== "error" ? home.view.settingsRequested()
                                : (home.section === "home" && home.watch.chip > 0 ? home.watch.selectChip(home.watch.chip) : home.watch.refresh())
                        }
                    }
                }
            }
        }

        footer: Item {
            width: grid.width - home.view.gutter
            height: home.section === "home" && !home.cutOff && home.watch.feedMore && feed.count > 0 ? 56 : 0
            Spinner { anchors.centerIn: parent; size: 22; visible: parent.height > 0 }
        }
    }
}
