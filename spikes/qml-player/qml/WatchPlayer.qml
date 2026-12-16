import QtQuick

// The player's page: the video, under it what it is (title, who made it, the
// description with its timestamps, the chapters), beside it what plays next
// (the queue of a playlist, or YouTube's suggestions). In theater the video
// takes the page's whole width and the rest moves under it. With more than
// one video open, their tabs lie over it; a split takes the width as theater
// does, for two pictures side by side.
Item {
    id: player

    required property var view
    required property var watch

    // Where the video itself sits (WatchView puts it there).
    readonly property alias slot: videoSlot

    readonly property bool theater: view.theater || width < 1040 || view.splitShown
    readonly property bool tabbed: view.tabs.length > 1
    readonly property real room: height - (tabbed ? tabs.height : 0)
    readonly property real gutter: view.gutter
    readonly property real sideWidth: theater ? 0 : Math.max(340, Math.min(420, Math.round(width * 0.27)))
    readonly property real mainWidth: theater ? width : width - gutter * 3 - sideWidth
    // The video: as wide as its column, never taller than the page leaves room for.
    // (Two pictures side by side are each half as wide.)
    readonly property real videoHeight: Math.round(view.splitShown ? Math.min((width - view.splitGap) * 9 / 32, room - 108)
                                                   : (theater ? Math.min(width * 9 / 16, room - 108)
                                                              : Math.min(mainWidth * 9 / 16, room - 132)))
    readonly property var now: view.current || ({ vid: "", title: "", channel: "", channelId: "", views: -1, age: "", live: false })
    readonly property var channel: view.details.channel || ({})
    readonly property bool hasQueue: view.queue.length > 0
    property bool wholeText: false

    onNowChanged: {
        wholeText = false;
        flick.contentY = 0;
    }

    // The description, with its timestamps and links made to be clicked.
    function rich(text) {
        const safe = text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
        return safe.replace(/(https?:\/\/[^\s<]+[^\s<.,;:!?)\]])/g, '<a href="$1">$1</a>')
                   .replace(/(^|[\s(\[])((?:\d{1,2}:)?\d{1,2}:\d{2})(?=$|[\s)\],.;-])/gm, (all, lead, stamp) => lead + '<a href="t:' + stamp + '">' + stamp + '</a>')
                   .replace(/\n/g, "<br>");
    }

    // (For a scene: the whole description, scrolled to.)
    function showMore() {
        wholeText = true;
        flick.contentY = Math.max(0, Math.min(main.y - 90, flick.contentHeight - flick.height));
    }

    function follow(link) {
        if (link.startsWith("t:")) {
            const parts = link.slice(2).split(":").map(Number);
            let seconds = 0;
            for (const part of parts)
                seconds = seconds * 60 + part;
            view.deck.seekTo(seconds);
            flick.contentY = 0;
            return;
        }
        // A link to another video or playlist opens here; anything else, in the browser.
        const known = watch.linkOf(link);
        if (known.startsWith("video:"))
            view.open({ vid: known.slice(6), title: "", channel: "", channelId: "", thumb: "", seconds: 0, views: -1, age: "", live: false });
        else if (known.startsWith("list:"))
            view.openList(known.slice(5));
        else
            Qt.openUrlExternally(link);
    }

    // (The way to the clipboard from QML: a text that is never shown.)
    TextEdit { id: clipboard; visible: false }

    WatchTabs {
        id: tabs
        width: parent.width
        view: player.view
        visible: player.tabbed
    }

    Flickable {
        SmoothScroll {}
        id: flick
        anchors { fill: parent; topMargin: player.tabbed ? tabs.height : 0 }
        contentHeight: Math.max(main.y + main.height, side.visible ? side.y + side.height : 0) + 28
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200
        clip: true

        Item {
            id: videoSlot
            // (As wide as its column: a video that is not 16:9, or a short page, gets black beside it.)
            x: player.theater ? 0 : player.gutter
            width: player.theater ? player.width : player.mainWidth
            height: player.videoHeight
        }
        // (In theater the bars beside a narrow video are black too.)
        Rectangle { visible: player.theater; width: player.width; height: player.videoHeight; color: "black"; z: -1 }

        // ------------------------------------------------------ what it is
        Column {
            id: main
            x: player.gutter
            y: player.videoHeight + 16
            width: player.theater ? Math.min(player.width - player.gutter * 2 - (player.width >= 1040 ? 420 + player.gutter : 0), 1100) : player.mainWidth
            spacing: 0

            Text {
                width: parent.width
                text: player.now.title
                color: Theme.text
                wrapMode: Text.WordWrap
                maximumLineCount: 2
                elide: Text.ElideRight
                font.pixelSize: 21
                font.weight: Font.Bold
                font.letterSpacing: -0.3
            }
            Item { width: 1; height: 12 }

            Item {
                width: parent.width
                height: 48

                Art {
                    id: face
                    width: 44
                    height: 44
                    radius: 22
                    anchors.verticalCenter: parent.verticalCenter
                    sourceA: player.channel.avatar || ""
                    decode: 88
                    empty: Theme.surface3
                }
                Column {
                    anchors { left: face.right; leftMargin: 12; verticalCenter: parent.verticalCenter }
                    width: parent.width - 56 - tools.width - 12
                    spacing: 2
                    Text {
                        width: Math.min(implicitWidth, parent.width)
                        elide: Text.ElideRight
                        text: player.now.channel
                        color: Theme.text
                        font.pixelSize: 15
                        font.weight: Font.Bold
                        MouseArea {
                            anchors.fill: parent
                            enabled: player.now.channelId.length > 0
                            cursorShape: Qt.PointingHandCursor
                            onClicked: player.view.openChannel(player.now.channelId)
                        }
                    }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: {
                            const parts = [];
                            if (player.channel.subscribers !== null && player.channel.subscribers !== undefined)
                                parts.push(player.view.count(player.channel.subscribers) + " subscribers");
                            const about = player.view.about(player.now);
                            if (about.length > 0)
                                parts.push(about);
                            return parts.join(" · ");
                        }
                        color: Theme.textFaint
                        font.pixelSize: 13
                    }
                }
                Row {
                    id: tools
                    anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                    spacing: 8
                    LibraryButton {
                        visible: (player.view.details.likes || 0) > 0
                        icon: "heart-line"
                        label: player.view.count(player.view.details.likes || 0)
                        hint: "Likes"
                        size: 36
                        enabled: false
                        opacity: 1
                    }
                    LibraryButton {
                        icon: "link"
                        label: main.width > 620 ? "Copy link" : ""
                        hint: "Copy the link, at this moment"
                        size: 36
                        onActivated: {
                            const at = Math.floor(player.view.deck.position);
                            clipboard.text = "https://youtu.be/" + player.now.vid + (at > 5 ? "?t=" + at : "");
                            clipboard.selectAll();
                            clipboard.copy();
                            player.view.say("Link copied");
                        }
                    }
                }
            }
            Item { width: 1; height: 14 }

            // ---- The description ----
            Rectangle {
                width: parent.width
                height: words.height + 28
                radius: 14
                color: Theme.glass
                visible: player.view.description.length > 0 || player.watch.playState === "ready"

                Column {
                    id: words
                    x: 16
                    y: 14
                    width: parent.width - 32
                    spacing: 8

                    Text {
                        id: text
                        width: parent.width
                        visible: player.view.description.length > 0
                        text: player.rich(player.wholeText ? player.view.description : player.view.description.split("\n").slice(0, 3).join("\n"))
                        textFormat: Text.StyledText
                        linkColor: Theme.accent
                        color: Theme.textDim
                        wrapMode: Text.WordWrap
                        maximumLineCount: player.wholeText ? 4000 : 3
                        elide: Text.ElideRight
                        lineHeight: 1.3
                        font.pixelSize: 14
                        onLinkActivated: link => player.follow(link)
                        HoverHandler { cursorShape: text.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor }
                    }
                    Text {
                        visible: player.view.description.length === 0
                        text: "No description."
                        color: Theme.textFaint
                        font.pixelSize: 14
                    }
                    Text {
                        visible: player.view.description.split("\n").length > 3 || player.view.description.length > 260
                        text: player.wholeText ? "Show less" : "Show more"
                        color: Theme.text
                        font.pixelSize: 13
                        font.weight: Font.Bold
                        MouseArea { anchors.fill: parent; anchors.margins: -6; cursorShape: Qt.PointingHandCursor; onClicked: player.wholeText = !player.wholeText }
                    }
                }
            }

            // ---- Its chapters ----
            Item { width: 1; height: player.view.chapters.length > 0 ? 18 : 0 }
            Text {
                visible: player.view.chapters.length > 0
                height: 34
                text: "Chapters"
                color: Theme.text
                font.pixelSize: 17
                font.weight: Font.Bold
            }
            Flow {
                width: parent.width
                spacing: 8
                visible: player.view.chapters.length > 0

                Repeater {
                    model: player.view.chapters
                    delegate: Rectangle {
                        id: chapter
                        required property var modelData
                        required property int index
                        readonly property real until: index + 1 < player.view.chapters.length ? player.view.chapters[index + 1].start : 1e12
                        readonly property bool current: player.view.deck.position + 0.25 >= modelData.start && player.view.deck.position + 0.25 < until
                        width: Math.min(main.width, stamp.implicitWidth + name.implicitWidth + 34)
                        height: 34
                        radius: 17
                        color: current ? Theme.alpha(Theme.accent, 0.16) : (chapterArea.containsMouse ? Theme.glassHover : Theme.glass)
                        border.width: 1
                        border.color: current ? Theme.alpha(Theme.accent, 0.5) : Theme.line
                        Behavior on color { ColorAnimation { duration: Theme.fast } }

                        Text {
                            id: stamp
                            x: 12
                            anchors.verticalCenter: parent.verticalCenter
                            text: Theme.clock(chapter.modelData.start)
                            color: Theme.accent
                            font.pixelSize: 13
                            font.weight: Font.Bold
                            font.features: { "tnum": 1 }
                        }
                        Text {
                            id: name
                            anchors { left: stamp.right; leftMargin: 8; right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
                            elide: Text.ElideRight
                            text: chapter.modelData.name
                            color: Theme.text
                            font.pixelSize: 13
                            font.weight: chapter.current ? Font.Bold : Font.Medium
                        }
                        MouseArea { id: chapterArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: player.view.deck.seekTo(chapter.modelData.start) }
                    }
                }
            }
        }

        // ---------------------------------------------------- what is next
        Column {
            id: side
            // Beside the video; in theater, beside what is under it (or under that, on a narrow page).
            readonly property bool under: player.theater && player.width < 1040
            x: under ? player.gutter : player.width - player.gutter - width
            y: player.theater ? (under ? main.y + main.height + 22 : player.videoHeight + 16) : 0
            width: under ? player.width - player.gutter * 2 : (player.theater ? 420 : player.sideWidth)
            spacing: 2

            Item {
                width: parent.width
                height: 40
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    x: 6
                    width: parent.width - auto.width - 16
                    elide: Text.ElideRight
                    text: player.hasQueue ? player.view.queueTitle + "  ·  " + (player.view.queueAt + 1) + " / " + player.view.queue.length : "Up next"
                    color: Theme.text
                    font.pixelSize: 17
                    font.weight: Font.Bold
                }
                Row {
                    id: auto
                    anchors { right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter }
                    spacing: 8
                    Text { anchors.verticalCenter: parent.verticalCenter; text: "Autoplay"; color: Theme.textDim; font.pixelSize: 13 }
                    Switch {
                        anchors.verticalCenter: parent.verticalCenter
                        on: player.view.saved.autoplay
                        name: "Autoplay next"
                        onFlipped: on => player.view.saved.autoplay = on
                    }
                }
            }

            // A playlist: its videos, the one that plays marked.
            Repeater {
                model: player.hasQueue ? player.view.queue : []
                delegate: WatchRow {
                    required property var modelData
                    required property int index
                    width: side.width
                    view: player.view
                    video: modelData
                    number: index + 1
                    current: index === player.view.queueAt
                    onActivated: {
                        if (index !== player.view.queueAt) {
                            player.view.queueAt = index;
                            player.view.open(modelData, true);
                        }
                    }
                }
            }
            Item {
                width: parent.width
                height: 44
                visible: player.hasQueue && player.view.upNext.length > 0
                Text { x: 6; anchors.verticalCenter: parent.verticalCenter; anchors.verticalCenterOffset: 4; text: "More like this"; color: Theme.text; font.pixelSize: 17; font.weight: Font.Bold }
            }
            Repeater {
                model: player.view.upNext
                delegate: WatchRow {
                    required property var modelData
                    width: side.width
                    view: player.view
                    video: modelData
                    onActivated: player.view.open(modelData)
                }
            }
            // Its page is still on the way.
            Item {
                width: parent.width
                height: 80
                visible: player.view.upNext.length === 0 && !player.hasQueue
                Spinner { anchors.centerIn: parent; size: 22; visible: player.watch.detailsJson.length < 3 && player.watch.playState !== "error" }
            }
        }
    }
}
