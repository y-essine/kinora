import QtQuick

// A channel (its banner, its name, its newest videos) or a playlist (its
// videos in order, played as a queue).
Item {
    id: page

    required property var view
    required property var watch

    property var data_: ({})
    readonly property bool isList: data_.kind === "list"
    readonly property var channel: data_.channel || ({})
    readonly property var list: data_.list || ({})
    readonly property string banner: data_.banner || ""
    readonly property bool ready: watch.pageState === "ready"

    ListModel { id: clips }

    function take() {
        data_ = view.thing(watch.pageJson);
        view.fill(clips, data_.clips || []);
    }

    function all() {
        const out = [];
        for (let i = 0; i < clips.count; i++)
            out.push(view.norm(clips.get(i)));
        return out;
    }

    Component.onCompleted: take()
    Connections {
        target: page.watch
        function onPageJsonChanged() { page.take(); }
    }

    GridView {
        SmoothScroll {}
        id: grid
        anchors.fill: parent
        leftMargin: page.view.gutter
        bottomMargin: page.view.hasVideo ? 120 : 16
        cellWidth: page.view.side + page.view.gap
        cellHeight: page.view.cardHeight + 18 - (page.isList ? 0 : 18)
        model: clips
        visible: page.ready
        cacheBuffer: Math.max(0, cellHeight * 2)
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200

        delegate: WatchCard {
            required property var model
            required property int index
            view: page.view
            video: model
            side: page.view.side
            bare: !page.isList
            // A playlist goes on from the video picked; a channel's video plays alone.
            onActivated: page.isList ? page.view.openQueue(page.all(), index, page.list.title || "Playlist") : page.view.open(pick())
        }

        header: Item {
            width: grid.width - page.view.gutter
            height: top.height

            Column {
                id: top
                width: parent.width - page.view.gutter
                spacing: 0

                // ---- A channel ----
                Art {
                    visible: !page.isList && page.banner.length > 0
                    width: parent.width
                    height: visible ? Math.round(Math.min(190, width / 6.2)) : 0
                    radius: 16
                    sourceA: page.banner
                    decode: 1280
                }
                Item { width: 1; height: !page.isList && page.banner.length > 0 ? 18 : 6 }
                Row {
                    visible: !page.isList
                    spacing: 18
                    Art { width: 84; height: 84; radius: 42; sourceA: page.channel.avatar || ""; decode: 168; empty: Theme.surface3 }
                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: top.width - 84 - 18
                        spacing: 4
                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            text: page.channel.name || ""
                            color: Theme.text
                            font.pixelSize: 28
                            font.weight: Font.ExtraBold
                            font.letterSpacing: -0.6
                        }
                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            text: [page.channel.handle || "", page.channel.subscribers !== null && page.channel.subscribers !== undefined ? page.view.count(page.channel.subscribers) + " subscribers" : ""].filter(s => s.length > 0).join(" · ")
                            color: Theme.textDim
                            font.pixelSize: 14
                        }
                        Text {
                            width: Math.min(parent.width, 720)
                            visible: (page.data_.about || "").length > 0
                            elide: Text.ElideRight
                            maximumLineCount: 1
                            text: (page.data_.about || "").split("\n")[0]
                            color: Theme.textFaint
                            font.pixelSize: 13
                        }
                    }
                }

                // ---- A playlist ----
                Column {
                    visible: page.isList
                    width: parent.width
                    spacing: 6
                    Text { text: "PLAYLIST"; color: Theme.accent; font.pixelSize: 11; font.weight: Font.Bold; font.letterSpacing: 1.4 }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: page.list.title || ""
                        color: Theme.text
                        font.pixelSize: 28
                        font.weight: Font.ExtraBold
                        font.letterSpacing: -0.6
                    }
                    Text {
                        text: [page.list.owner || "", clips.count === 1 ? "1 video" : clips.count + " videos"].filter(s => s.length > 0).join(" · ")
                        color: Theme.textDim
                        font.pixelSize: 14
                    }
                    Item { width: 1; height: 6 }
                    TextButton {
                        primary: true
                        icon: "play"
                        label: "Play all"
                        visible: clips.count > 0
                        onActivated: page.view.openQueue(page.all(), 0, page.list.title || "Playlist")
                    }
                }

                Item {
                    width: parent.width
                    height: 56
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.verticalCenterOffset: 4
                        text: page.isList ? "Videos" : "Latest videos"
                        color: Theme.text
                        font.pixelSize: 19
                        font.weight: Font.Bold
                        font.letterSpacing: -0.2
                    }
                }
                Text {
                    visible: clips.count === 0
                    height: 60
                    text: page.isList ? "This playlist is empty." : "No videos here yet."
                    color: Theme.textDim
                    font.pixelSize: 14
                }
            }
        }
    }

    Spinner { anchors.centerIn: parent; size: 36; visible: page.watch.pageState === "loading" }

    Column {
        anchors.centerIn: parent
        width: Math.min(440, parent.width - 48)
        spacing: 12
        visible: page.watch.pageState === "error"

        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "alert"; size: 38; color: Theme.textFaint }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: page.watch.pageError
            color: Theme.text
            font.pixelSize: 17
            font.weight: Font.Bold
        }
        TextButton { anchors.horizontalCenter: parent.horizontalCenter; label: "Back"; onActivated: page.watch.closePage() }
    }
}
