import QtQuick

// Settings, kept out of the way: a sheet from the right, over everything.
// The YouTube account (switch to another browser profile, sign out, sign in
// again when YouTube has ended the session) and how mixes go (their style
// and length). Opened from the gear in the library and the player, or Ctrl+,.
Item {
    id: panel

    required property var dj
    required property var library
    // The Kinora account and its devices (Kinora Connect).
    required property var connect
    // The listener's library, for what is kept on this computer (Mine).
    required property var mine
    // The window's one question sheet.
    required property var ask
    // What Watch mode is told here: `sponsorSkip`, `sponsorAsk`, the feed
    // switches, DeArrow, and how videos are saved offline.
    property var watchOptions: null
    // Watch mode itself, once it was opened (what is saved offline is its to say).
    property var watchView: null
    readonly property var saved: watchView !== null ? watchView.offlineAll : null
    property bool open: false
    // Something is being typed in it: the keys are its own.
    readonly property bool typing: kinora.typing

    // The four styles, as the engine names them.
    readonly property var styles: [
        { key: "auto", label: "Auto", about: "Picks per mix: a blend when the beats match, a filter on the way out, an echo when they cannot match (a drop swap instead, when Punchy)." },
        { key: "blend", label: "Blend", about: "Always a smooth EQ blend, the bass lines swapped halfway." },
        { key: "filter", label: "Filter", about: "The outgoing track always leaves through a rising high-pass sweep." },
        { key: "echo", label: "Echo", about: "The outgoing track always echoes out on its own beat." }
    ]
    readonly property var lengths: [0, 4, 8, 16]
    readonly property var energies: [
        { key: "smooth", label: "Smooth", about: "Mixes through the quiet parts, at an even loudness: the next intro comes in under the outro, the last track waits for it to build, and the next drop lands as the last track leaves. Never before 70% of a track, never more than 30% into the next." },
        { key: "punchy", label: "Punchy", about: "Drop on drop: the next drop lands where the last track falls into its outro, which is skipped. Tempos too far apart swap on a drop." }
    ]

    readonly property var logLevels: [
        { key: "off", label: "Off", about: "Nothing is logged." },
        { key: "mixes", label: "Mixes", about: "Every transition: how it was mixed and why, and the moments you flag (Ctrl+M, while it plays: \"that one sounded wrong\")." },
        { key: "all", label: "All", about: "Mixes, and every step of every track: fetching, decoding, analysis, with timings." }
    ]

    // The window look closest to the saved opacity.
    readonly property int lookIndex: {
        let best = 0;
        for (let i = 1; i < Theme.windowLooks.length; i++)
            if (Math.abs(Theme.windowLooks[i].alpha - Theme.windowLook) < Math.abs(Theme.windowLooks[best].alpha - Theme.windowLook))
                best = i;
        return best;
    }

    function close() {
        open = false;
    }

    onOpenChanged: {
        // (The downloads are looked at while the sheet shows them.)
        mine.watchers += open ? 1 : -1;
        if (open) {
            sheet.forceActiveFocus();
            if (library.accountsState !== "loading")
                library.listAccounts();
            // (Development: KQ_SETTINGS_AT=performance, watch or offline opens it at that section, for pictures.)
            const at = panel.dj.env("KQ_SETTINGS_AT");
            const heading = at === "performance" ? perfHeading : (at === "watch" ? watchHeading : (at === "offline" ? offlineHeading : null));
            if (heading !== null)
                Qt.callLater(() => settingsFlick.contentY = Math.max(0, Math.min(heading.y - 8, settingsFlick.contentHeight - settingsFlick.height)));
        }
    }

    visible: scrim.opacity > 0
    enabled: open

    // ------------------------------------------------------------ the scrim
    Rectangle {
        id: scrim
        anchors.fill: parent
        color: Qt.rgba(0, 0, 0, 0.45)
        opacity: panel.open ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: Theme.normal } }
        MouseArea { anchors.fill: parent; onClicked: panel.close() }
    }

    // ------------------------------------------------------------ the sheet
    Rectangle {
        id: sheet
        width: Math.min(420, panel.width - 24)
        height: panel.height
        // (Light: it fades in where it stands instead of sliding.)
        x: panel.open || !Theme.motion ? panel.width - width : panel.width + 12
        opacity: panel.open || Theme.motion ? 1 : 0
        color: Theme.surface1
        border.width: 1
        border.color: Theme.line
        focus: panel.open

        Behavior on x { enabled: Theme.motion; NumberAnimation { duration: Theme.slow; easing.type: Easing.OutCubic } }
        Behavior on opacity { NumberAnimation { duration: Theme.normal } }

        Keys.onEscapePressed: panel.close()
        // Clicks on the sheet stay on it.
        MouseArea { anchors.fill: parent }

        Item {
            id: head
            width: parent.width
            height: 64
            Text {
                anchors { left: parent.left; leftMargin: 24; verticalCenter: parent.verticalCenter }
                text: "Settings"
                color: Theme.text
                font.pixelSize: 20
                font.weight: Font.ExtraBold
                font.letterSpacing: -0.3
            }
            LibraryButton {
                anchors { right: parent.right; rightMargin: 16; verticalCenter: parent.verticalCenter }
                icon: "close"
                hint: "Close (Esc)"
                size: 34
                quiet: true
                onActivated: panel.close()
            }
        }

        Flickable {
            id: settingsFlick
            SmoothScroll {}
            anchors { top: head.bottom; left: parent.left; right: parent.right; bottom: parent.bottom }
            contentHeight: body.height + 32
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Column {
                id: body
                x: 24
                width: parent.width - 48
                spacing: 0

                // ------------------------------------------ Kinora account
                Heading { text: "Kinora account"; visible: kinora.visible }
                KinoraAccount {
                    id: kinora
                    width: parent.width
                    connect: panel.connect
                    active: panel.open
                }
                Item { width: 1; height: kinora.visible ? 14 : 0 }

                // ------------------------------------------------- account
                Heading { text: "YouTube account" }

                Rectangle {
                    width: parent.width
                    height: who.height + 28
                    radius: 14
                    color: Theme.surface2
                    border.width: 1
                    border.color: panel.library.signInLost ? Theme.alpha(Theme.accent, 0.45) : Theme.line

                    Column {
                        id: who
                        x: 14
                        y: 14
                        width: parent.width - 28
                        spacing: 12

                        Row {
                            spacing: 12
                            Rectangle {
                                width: 38
                                height: 38
                                radius: 19
                                color: panel.library.accountName.length > 0 ? Theme.alpha(Theme.accent, 0.2) : Theme.glass
                                Text {
                                    anchors.centerIn: parent
                                    visible: panel.library.accountName.length > 0
                                    text: panel.library.accountName.charAt(0).toUpperCase()
                                    color: Theme.accent
                                    font.pixelSize: 17
                                    font.weight: Font.Bold
                                }
                                LibraryIcon {
                                    anchors.centerIn: parent
                                    visible: panel.library.accountName.length === 0
                                    name: "person"
                                    size: 20
                                    color: Theme.textFaint
                                }
                            }
                            Column {
                                anchors.verticalCenter: parent.verticalCenter
                                width: who.width - 50
                                spacing: 2
                                Text {
                                    width: parent.width
                                    elide: Text.ElideRight
                                    text: panel.library.accountName.length > 0 ? panel.library.accountName.split(" · ")[0] : "Not signed in"
                                    color: Theme.text
                                    font.pixelSize: 15
                                    font.weight: Font.DemiBold
                                }
                                Text {
                                    width: parent.width
                                    elide: Text.ElideRight
                                    text: panel.library.signInLost ? "YouTube signed this account out"
                                        : panel.library.accountName.length > 0 ? "From " + panel.library.accountName.split(" · ").slice(1).join(" · ")
                                        : "Home shows YouTube's own picks"
                                    color: panel.library.signInLost ? Theme.accent : Theme.textFaint
                                    font.pixelSize: 12
                                }
                            }
                        }

                        Row {
                            spacing: 8
                            visible: panel.library.accountName.length > 0
                            LibraryButton {
                                visible: panel.library.signInLost
                                icon: "refresh"
                                label: "Sign in again"
                                size: 32
                                iconSize: 16
                                primary: true
                                onActivated: panel.library.signInAgain()
                            }
                            LibraryButton {
                                visible: panel.library.signInLost
                                icon: "check"
                                label: "Done, reload"
                                size: 32
                                iconSize: 16
                                onActivated: panel.library.refresh()
                            }
                            LibraryButton {
                                visible: !panel.library.signInLost
                                icon: "close"
                                label: "Sign out"
                                size: 32
                                iconSize: 15
                                onActivated: panel.library.signOut()
                            }
                        }
                        Text {
                            width: parent.width
                            visible: panel.library.signInLost
                            wrapMode: Text.WordWrap
                            text: "Opens YouTube in that browser profile. Sign in there, then press Done."
                            color: Theme.textFaint
                            font.pixelSize: 12
                        }
                    }
                }

                Sub { text: "Switch to" }

                Text {
                    width: parent.width
                    visible: panel.library.accountsState === "loading" && profiles.count === 0
                    height: 36
                    verticalAlignment: Text.AlignVCenter
                    text: "Looking in your browsers…"
                    color: Theme.textFaint
                    font.pixelSize: 13
                }
                Text {
                    width: parent.width
                    visible: panel.library.accountsState === "error"
                    wrapMode: Text.WordWrap
                    text: panel.library.accountsError
                    color: Theme.danger
                    font.pixelSize: 13
                }
                Text {
                    width: parent.width
                    visible: panel.library.accountsState === "ready" && profiles.count === 0
                    wrapMode: Text.WordWrap
                    text: "No browser profile is signed in to YouTube. Sign in to YouTube in Chromium, Chrome, Brave or Firefox, then open Settings again."
                    color: Theme.textFaint
                    font.pixelSize: 13
                }

                Column {
                    width: parent.width
                    spacing: 6
                    Repeater {
                        id: profiles
                        model: panel.open ? JSON.parse(panel.library.accountsJson) : []
                        delegate: Rectangle {
                            id: row
                            required property var modelData
                            required property int index
                            width: parent.width
                            height: 52
                            radius: 12
                            color: rowArea.containsMouse ? Theme.glassHover : (modelData.current ? Theme.alpha(Theme.accent, 0.1) : Theme.glass)
                            border.width: modelData.current ? 1 : 0
                            border.color: Theme.alpha(Theme.accent, 0.35)
                            Behavior on color { ColorAnimation { duration: Theme.fast } }

                            Column {
                                anchors { left: parent.left; leftMargin: 14; right: mark.left; rightMargin: 10; verticalCenter: parent.verticalCenter }
                                spacing: 2
                                Text { width: parent.width; elide: Text.ElideRight; text: row.modelData.name; color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
                                Text { width: parent.width; elide: Text.ElideRight; text: row.modelData.browser_name + " · " + row.modelData.profile; color: Theme.textFaint; font.pixelSize: 12 }
                            }
                            LibraryIcon {
                                id: mark
                                anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                                name: "check"
                                size: 18
                                color: Theme.accent
                                visible: row.modelData.current
                            }
                            MouseArea {
                                id: rowArea
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: panel.library.useAccount(row.index)
                            }
                        }
                    }
                }

                // ------------------------------------------------- friends
                Item { width: 1; height: 14 }
                Heading { text: "Friends" }

                Rectangle {
                    width: parent.width
                    height: sociable.height
                    radius: 14
                    color: Theme.surface2
                    border.width: 1
                    border.color: Theme.line

                    Line {
                        id: sociable
                        title: "Friends and messages"
                        note: panel.mine.socialOn ? "People, profiles, what friends play and messages, with your Kinora account"
                                                  : "Off: nothing of them is loaded or asked for"
                        Switch {
                            anchors.verticalCenter: parent.verticalCenter
                            name: "Friends and messages"
                            on: panel.mine.socialOn
                            onFlipped: on => panel.mine.setSocialTo(on)
                        }
                    }
                }

                // --------------------------------------------------- watch
                Item { width: 1; height: 14; visible: panel.watchOptions !== null }
                Heading { id: watchHeading; text: "Watch"; visible: panel.watchOptions !== null }

                Rectangle {
                    width: parent.width
                    height: watching.height
                    radius: 14
                    color: Theme.surface2
                    border.width: 1
                    border.color: Theme.line
                    visible: panel.watchOptions !== null

                    Column {
                        id: watching
                        width: parent.width

                        Line {
                            title: "Skip sponsors"
                            note: panel.watchOptions && panel.watchOptions.sponsorSkip
                                ? "Sponsor reads, self-promotion and “subscribe!” reminders are jumped over, with a moment to undo. Intros and outros get a Skip button. From SponsorBlock, asked without naming the video"
                                : "Off: nothing is asked of SponsorBlock, nothing is skipped"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Skip sponsors"
                                on: panel.watchOptions !== null && panel.watchOptions.sponsorSkip
                                onFlipped: on => panel.watchOptions.sponsorSkip = on
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            opacity: panel.watchOptions && panel.watchOptions.sponsorSkip ? 1 : 0.45
                            enabled: panel.watchOptions !== null && panel.watchOptions.sponsorSkip
                            title: "Ask before skipping"
                            note: "Nothing is jumped over by itself: a Skip button shows while a sponsor plays"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Ask before skipping"
                                on: panel.watchOptions !== null && panel.watchOptions.sponsorAsk
                                onFlipped: on => panel.watchOptions.sponsorAsk = on
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Hide Shorts"
                            note: panel.watchOptions && panel.watchOptions.hideShorts ? "Left out of every list" : "Shown in search, channels and subscriptions"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Hide Shorts"
                                on: panel.watchOptions !== null && panel.watchOptions.hideShorts
                                onFlipped: on => panel.watchOptions.hideShorts = on
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Hide watched"
                            note: "Videos you finished leave Home, Subscriptions and search"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Hide watched"
                                on: panel.watchOptions !== null && panel.watchOptions.hideWatched
                                onFlipped: on => panel.watchOptions.hideWatched = on
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Honest titles"
                            note: panel.watchOptions && panel.watchOptions.dearrow
                                ? "Titles from DeArrow, where there are any, asked without naming the video. A video's menu has its original title"
                                : "Crowd-written titles in place of clickbait (DeArrow)"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Honest titles"
                                on: panel.watchOptions !== null && panel.watchOptions.dearrow
                                onFlipped: on => panel.watchOptions.dearrow = on
                            }
                        }
                    }
                }

                // ------------------------------------------ offline videos
                Sub { id: offlineHeading; text: "Offline videos"; visible: panel.watchOptions !== null }
                Rectangle {
                    width: parent.width
                    height: keeping.height
                    radius: 14
                    color: Theme.surface2
                    border.width: 1
                    border.color: Theme.line
                    visible: panel.watchOptions !== null

                    Column {
                        id: keeping
                        width: parent.width

                        Line {
                            title: "Download quality"
                            note: panel.watchOptions && panel.watchOptions.offlineQuality === 0
                                ? (Theme.lite ? "Auto: 720p in Light mode" : "Auto: 1080p") : "Never on metered data"
                            Segmented {
                                readonly property var heights: [0, 1080, 720, 480]
                                anchors.verticalCenter: parent.verticalCenter
                                width: 244
                                options: ["Auto", "1080p", "720p", "480p"]
                                current: panel.watchOptions ? Math.max(0, heights.indexOf(panel.watchOptions.offlineQuality)) : 0
                                onPicked: index => panel.watchOptions.offlineQuality = heights[index]
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Storage"
                            note: panel.saved === null ? "Open Watch to see what is saved"
                                : (panel.saved.count > 0 ? (panel.saved.count === 1 ? "1 video" : panel.saved.count + " videos") + " · " + panel.saved.size
                                                         : "Right-click a video, then Save offline")
                            TextButton {
                                anchors.verticalCenter: parent.verticalCenter
                                implicitHeight: 34
                                label: "Open folder"
                                enabled: panel.saved !== null && panel.saved.folder.length > 0
                                onActivated: Qt.openUrlExternally("file://" + panel.saved.folder)
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Storage limit"
                            note: "In GB. Stops new saves, deletes nothing"
                            Segmented {
                                readonly property var sizes: [0, 5, 10, 25, 50]
                                anchors.verticalCenter: parent.verticalCenter
                                width: 220
                                options: ["None", "5", "10", "25", "50"]
                                current: panel.watchOptions ? Math.max(0, sizes.indexOf(panel.watchOptions.offlineLimit)) : 0
                                onPicked: index => panel.watchOptions.offlineLimit = sizes[index]
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Remove watched downloads"
                            note: panel.saved !== null && panel.saved.watched > 0
                                ? (panel.saved.watched === 1 ? "1 video" : panel.saved.watched + " videos") + " watched to the end" : "None watched to the end"
                            TextButton {
                                anchors.verticalCenter: parent.verticalCenter
                                implicitHeight: 34
                                label: "Remove"
                                enabled: panel.saved !== null && panel.saved.watched > 0
                                onActivated: panel.ask.confirm("Remove watched downloads?",
                                    "Deletes " + (panel.saved.watched === 1 ? "1 saved video" : panel.saved.watched + " saved videos") + " you finished from this computer.",
                                    "Remove", () => {
                                        const gone = panel.watchView.controller.removeWatchedOffline();
                                        panel.watchView.say(gone === 1 ? "1 download removed" : gone + " downloads removed");
                                    }, true)
                            }
                        }
                    }
                }

                // ------------------------------------------------- storage
                Item { width: 1; height: 14 }
                Heading { text: "Storage" }

                Rectangle {
                    width: parent.width
                    height: storage.height
                    radius: 14
                    color: Theme.surface2
                    border.width: 1
                    border.color: Theme.line

                    Column {
                        id: storage
                        width: parent.width

                        Line {
                            title: "Download liked songs"
                            note: panel.mine.offlineSupported || !panel.mine.downloadLikes ? panel.mine.offlineLine : "Liked songs play without a connection"
                            Switch {
                                anchors.verticalCenter: parent.verticalCenter
                                name: "Download liked songs"
                                on: panel.mine.downloadLikes
                                onFlipped: on => panel.mine.setDownloadLikesTo(on)
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Remove downloads"
                            note: panel.mine.downloadedCount > 0
                                ? (panel.mine.downloadedCount === 1 ? "1 song" : panel.mine.downloadedCount + " songs") + " · " + panel.mine.downloadedSize
                                : "Nothing downloaded"
                            TextButton {
                                anchors.verticalCenter: parent.verticalCenter
                                implicitHeight: 34
                                label: "Remove"
                                enabled: panel.mine.downloadedCount > 0
                                onActivated: panel.ask.confirm("Remove downloads?",
                                    "Deletes the downloaded songs from this computer (" + panel.mine.downloadedSize + ") and stops downloading likes. They stay liked.",
                                    "Remove", () => { panel.mine.removeDownloads(); panel.mine.said("Downloads removed"); }, true)
                            }
                        }
                        Rectangle { x: 14; width: parent.width - 28; height: 1; color: Theme.line }
                        Line {
                            title: "Cached songs"
                            note: panel.mine.hasCached ? panel.mine.cachedSize + " of songs played lately, kept to start faster" : "Nothing cached"
                            TextButton {
                                anchors.verticalCenter: parent.verticalCenter
                                implicitHeight: 34
                                label: "Clear"
                                enabled: panel.mine.hasCached
                                onActivated: panel.ask.confirm("Clear cached songs?",
                                    "Frees " + panel.mine.cachedSize + ". Liked songs you downloaded stay, and so does what is playing.",
                                    "Clear", () => { panel.mine.clearCached(); panel.mine.said("Cached songs cleared"); }, true)
                            }
                        }
                    }
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: "Only on this computer. Your likes and playlists are not touched."
                    color: Theme.textFaint
                    font.pixelSize: 12
                }

                // -------------------------------------------------- window
                Item { width: 1; height: 14 }
                Heading { text: "Window" }
                Segmented {
                    width: parent.width
                    options: Theme.windowLooks.map(l => l.label)
                    current: panel.lookIndex
                    onPicked: index => Theme.setWindowAlpha(Theme.windowLooks[index].alpha)
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: Theme.windowLooks[panel.lookIndex].about
                    color: Theme.textFaint
                    font.pixelSize: 12
                    lineHeight: 1.15
                }

                // --------------------------------------------- performance
                Item { width: 1; height: 14 }
                Heading { id: perfHeading; text: "Performance" }
                Segmented {
                    readonly property var keys: ["auto", "full", "light"]
                    width: parent.width
                    options: ["Automatic", "Full", "Light"]
                    current: Math.max(0, keys.indexOf(Theme.perf.choice))
                    onPicked: index => Theme.setPerformance(keys[index])
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    textFormat: Text.PlainText
                    readonly property var perf: Theme.perf
                    readonly property string why: perf.reasons.split("\n").map(r => "· " + r).join("\n")
                    text: {
                        const now = perf.light ? "Light" : "Full";
                        if (perf.forced.length > 0)
                            return now + " (KQ_TIER=" + perf.forced + " decides while it is set).";
                        if (perf.choice === "auto")
                            return perf.autoLight ? "Light now, because:\n" + why : "Full now. This machine:\n" + why;
                        return now + ", picked here. Automatic would be " + (perf.autoLight ? "Light:\n" + why : "Full (" + perf.reasons + ").");
                    }
                    color: Theme.textDim
                    font.pixelSize: 12
                    lineHeight: 1.15
                }
                Text {
                    width: parent.width
                    topPadding: 6
                    wrapMode: Text.WordWrap
                    text: "Light keeps the look and drops what costs: the light behind the record and the record itself stand still, "
                        + "no blur, smaller pictures, short fades instead of movement, videos at 720p at most (480p without hardware decoding), "
                        + "no split view, and fewer downloads and analysis threads at once."
                    color: Theme.textFaint
                    font.pixelSize: 12
                    lineHeight: 1.15
                }

                // -------------------------------------------------- mixing
                Item { width: 1; height: 14 }
                Heading { text: "Mixing" }

                Sub { text: "Energy"; topPadding: 0 }
                Segmented {
                    width: parent.width
                    options: panel.energies.map(e => e.label)
                    current: Math.max(0, panel.energies.findIndex(e => e.key === panel.dj.energy))
                    onPicked: index => panel.dj.setEnergyTo(panel.energies[index].key)
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: (panel.energies.find(e => e.key === panel.dj.energy) || panel.energies[0]).about
                    color: Theme.textFaint
                    font.pixelSize: 12
                    lineHeight: 1.15
                }

                Sub { text: "Transition" }
                Segmented {
                    width: parent.width
                    options: panel.styles.map(s => s.label)
                    current: Math.max(0, panel.styles.findIndex(s => s.key === panel.dj.transition))
                    onPicked: index => panel.dj.setTransitionTo(panel.styles[index].key)
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: (panel.styles.find(s => s.key === panel.dj.transition) || panel.styles[0]).about
                    color: Theme.textFaint
                    font.pixelSize: 12
                    lineHeight: 1.15
                }

                Sub { text: "Mix length" }
                Segmented {
                    width: parent.width
                    options: ["Cut", "4 bars", "8 bars", "16 bars"]
                    current: Math.max(0, panel.lengths.indexOf(panel.dj.fadeBars))
                    onPicked: index => panel.dj.setFadeBarsTo(panel.lengths[index])
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: panel.dj.fadeBars === 0 ? "Tracks change at once, no overlap."
                        : "Matched tracks overlap " + panel.dj.fadeBars + " bars; others fade for about " + Math.round(Math.min(12, panel.dj.fadeBars * 2)) + " s."
                    color: Theme.textFaint
                    font.pixelSize: 12
                }

                // ----------------------------------------------- developer
                Item { width: 1; height: 14 }
                Heading { text: "Developer" }

                Sub { text: "Dev log"; topPadding: 0 }
                Segmented {
                    width: parent.width
                    options: panel.logLevels.map(l => l.label)
                    current: Math.max(0, panel.logLevels.findIndex(l => l.key === panel.dj.devLog))
                    onPicked: index => panel.dj.setDevLogTo(panel.logLevels[index].key)
                }
                Text {
                    width: parent.width
                    topPadding: 8
                    wrapMode: Text.WordWrap
                    text: (panel.logLevels.find(l => l.key === panel.dj.devLog) || panel.logLevels[1]).about
                        + (panel.dj.devLog !== "off" && panel.dj.devLogPath !== "" ? "\n" + panel.dj.devLogPath : "")
                    color: Theme.textFaint
                    font.pixelSize: 12
                    lineHeight: 1.15
                }

                Rectangle {
                    id: flagButton
                    property bool flagged: false
                    width: parent.width
                    height: 38
                    radius: 12
                    color: flagArea.containsMouse ? Theme.alpha(Theme.accent, 0.2) : Theme.glass
                    visible: panel.dj.devLog !== "off"
                    Text {
                        anchors.centerIn: parent
                        text: flagButton.flagged ? "Flagged" : "Flag this moment (Ctrl+M)"
                        color: flagButton.flagged ? Theme.accent : Theme.text
                        font.pixelSize: 13
                        font.weight: Font.DemiBold
                    }
                    MouseArea {
                        id: flagArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: {
                            panel.dj.flag("flagged from Settings");
                            flagButton.flagged = true;
                            flagTimer.restart();
                        }
                    }
                    Timer { id: flagTimer; interval: 1500; onTriggered: flagButton.flagged = false }
                }
            }
        }
    }

    // ------------------------------------------------------------- pieces
    component Heading: Text {
        topPadding: 6
        bottomPadding: 12
        color: Theme.textDim
        font.pixelSize: 11
        font.weight: Font.Bold
        font.letterSpacing: 1.3
        font.capitalization: Font.AllUppercase
    }

    // A row of a card: what it is, a line about it, and its control on the right.
    component Line: Item {
        id: line
        property string title
        property string note
        default property alias control: slot.data

        width: parent ? parent.width : 0
        height: Math.max(60, words.height + 24)

        Column {
            id: words
            anchors { left: parent.left; leftMargin: 14; right: slot.left; rightMargin: 12; verticalCenter: parent.verticalCenter }
            spacing: 3
            Text { width: parent.width; wrapMode: Text.WordWrap; text: line.title; color: Theme.text; font.pixelSize: 14; font.weight: Font.DemiBold }
            Text { width: parent.width; visible: text.length > 0; wrapMode: Text.WordWrap; text: line.note; color: Theme.textFaint; font.pixelSize: 12; lineHeight: 1.15 }
        }
        Row {
            id: slot
            anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
            height: parent.height
        }
    }

    component Sub: Text {
        topPadding: 18
        bottomPadding: 8
        color: Theme.text
        font.pixelSize: 13
        font.weight: Font.DemiBold
    }

    // One of a few, side by side.
    component Segmented: Rectangle {
        id: seg
        property var options: []
        property int current: 0
        signal picked(int index)

        height: 38
        radius: 12
        color: Theme.glass

        Rectangle {
            id: knob
            readonly property real cell: (seg.width - 6) / Math.max(1, seg.options.length)
            x: 3 + seg.current * cell
            y: 3
            width: cell
            height: seg.height - 6
            radius: 9
            color: Theme.alpha(Theme.accent, 0.2)
            border.width: 1
            border.color: Theme.alpha(Theme.accent, 0.45)
            Behavior on x { enabled: Theme.motion; NumberAnimation { duration: Theme.normal; easing.type: Easing.OutCubic } }
        }
        Row {
            x: 3
            y: 3
            Repeater {
                model: seg.options
                delegate: Item {
                    required property string modelData
                    required property int index
                    width: knob.cell
                    height: seg.height - 6
                    Text {
                        anchors.centerIn: parent
                        text: parent.modelData
                        color: parent.index === seg.current ? Theme.accent : (cellArea.containsMouse ? Theme.text : Theme.textDim)
                        font.pixelSize: 13
                        font.weight: Font.DemiBold
                    }
                    MouseArea {
                        id: cellArea
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: seg.picked(parent.index)
                    }
                }
            }
        }
    }
}
