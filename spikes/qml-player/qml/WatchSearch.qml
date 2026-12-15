import QtQuick

// What a search found: the channels first as a line of faces, the playlists
// as chips, then the videos as the same grid as Home.
Item {
    id: search

    required property var view
    required property var watch

    property var found: ({})
    readonly property var channels: found.channels || []
    readonly property var lists: found.lists || []

    ListModel { id: clips }

    function take() {
        found = view.thing(watch.searchJson);
        view.fill(clips, found.clips || []);
    }

    Component.onCompleted: take()
    Connections {
        target: search.watch
        function onSearchJsonChanged() { search.take(); }
    }

    GridView {
        SmoothScroll {}
        id: grid
        anchors.fill: parent
        leftMargin: search.view.gutter
        bottomMargin: search.view.hasVideo ? 120 : 16
        cellWidth: search.view.side + search.view.gap
        cellHeight: search.view.cardHeight + 18
        model: clips
        cacheBuffer: Math.max(0, cellHeight * 2)
        boundsBehavior: Flickable.StopAtBounds
        flickDeceleration: 4200
        maximumFlickVelocity: 5200
        visible: search.watch.searchState === "ready" || (search.watch.searchState === "loading" && clips.count > 0)
        opacity: search.watch.searchState === "loading" ? 0.5 : 1
        Behavior on opacity { NumberAnimation { duration: Theme.fast } }

        delegate: WatchCard {
            required property var model
            view: search.view
            video: model
            side: search.view.side
            onActivated: search.view.open(pick())
        }

        header: Item {
            width: grid.width - search.view.gutter
            height: top.height

            Column {
                id: top
                width: parent.width
                spacing: 0

                Text {
                    visible: (search.found.corrected || "").length > 0
                    height: 34
                    verticalAlignment: Text.AlignVCenter
                    text: "Showing results for “" + (search.found.corrected || "") + "”"
                    color: Theme.textDim
                    font.pixelSize: 14
                }

                // ---- Channels ----
                Flow {
                    width: parent.width - search.view.gutter
                    spacing: 10
                    visible: search.channels.length > 0
                    topPadding: 6
                    bottomPadding: 14

                    Repeater {
                        model: search.channels.slice(0, 4)
                        delegate: Rectangle {
                            id: face
                            required property var modelData
                            width: Math.min(340, row.implicitWidth + 30)
                            height: 68
                            radius: 34
                            color: faceArea.containsMouse ? Theme.glassHover : Theme.glass
                            border.width: 1
                            border.color: Theme.line
                            Behavior on color { ColorAnimation { duration: Theme.fast } }

                            Row {
                                id: row
                                x: 8
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 12
                                Art { width: 52; height: 52; radius: 26; sourceA: face.modelData.avatar; decode: 104; empty: Theme.surface3 }
                                Column {
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: 2
                                    Text {
                                        width: Math.min(implicitWidth, 230)
                                        elide: Text.ElideRight
                                        text: face.modelData.name
                                        color: Theme.text
                                        font.pixelSize: 15
                                        font.weight: Font.Bold
                                    }
                                    Text {
                                        text: "Channel" + (face.modelData.subscribers !== null && face.modelData.subscribers !== undefined ? " · " + search.view.count(face.modelData.subscribers) + " subscribers" : "")
                                        color: Theme.textFaint
                                        font.pixelSize: 13
                                    }
                                }
                            }
                            MouseArea { id: faceArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: search.view.openChannel(face.modelData.id) }
                        }
                    }
                }

                // ---- Playlists ----
                Flow {
                    width: parent.width - search.view.gutter
                    spacing: 10
                    visible: search.lists.length > 0
                    bottomPadding: 16

                    Repeater {
                        model: search.lists.slice(0, 4)
                        delegate: Rectangle {
                            id: list
                            required property var modelData
                            width: Math.min(360, 96 + 14 + words.implicitWidth + 18)
                            height: 62
                            radius: 12
                            color: listArea.containsMouse ? Theme.glassHover : Theme.glass
                            border.width: 1
                            border.color: Theme.line
                            Behavior on color { ColorAnimation { duration: Theme.fast } }

                            Art { x: 4; y: 4; width: 96; height: 54; radius: 9; sourceA: list.modelData.thumb; decode: 192; empty: Theme.surface3 }
                            Column {
                                id: words
                                x: 112
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 2
                                Text {
                                    width: Math.min(implicitWidth, 230)
                                    elide: Text.ElideRight
                                    text: list.modelData.title
                                    color: Theme.text
                                    font.pixelSize: 14
                                    font.weight: Font.Bold
                                }
                                Text {
                                    width: Math.min(implicitWidth, 230)
                                    elide: Text.ElideRight
                                    text: "Playlist" + (list.modelData.count ? " · " + list.modelData.count + " videos" : "") + (list.modelData.owner ? " · " + list.modelData.owner : "")
                                    color: Theme.textFaint
                                    font.pixelSize: 13
                                }
                            }
                            MouseArea { id: listArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: search.view.openList(list.modelData.id) }
                        }
                    }
                }
            }
        }
    }

    Spinner { anchors.centerIn: parent; size: 36; visible: search.watch.searchState === "loading" && clips.count === 0 }

    // A link is not searched for: Enter opens it.
    Column {
        anchors.centerIn: parent
        spacing: 10
        visible: search.watch.searchState === "idle"
        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "link"; size: 34; color: Theme.textFaint }
        Text { anchors.horizontalCenter: parent.horizontalCenter; text: "Press Enter to open this link"; color: Theme.textDim; font.pixelSize: 15; font.weight: Font.DemiBold }
    }

    Column {
        anchors.centerIn: parent
        width: Math.min(440, parent.width - 48)
        spacing: 12
        visible: search.watch.searchState === "empty" || search.watch.searchState === "error"

        LibraryIcon { anchors.horizontalCenter: parent.horizontalCenter; name: search.watch.searchState === "error" ? "alert" : "search"; size: 38; color: Theme.textFaint }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: search.watch.searchState === "error" ? search.watch.searchError : "Nothing found for “" + search.view.query + "”"
            color: Theme.text
            font.pixelSize: 17
            font.weight: Font.Bold
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            text: search.watch.searchState === "error" ? "Check the connection and try again." : "Try other words, or paste a link to the video."
            color: Theme.textDim
            font.pixelSize: 14
        }
        TextButton {
            anchors.horizontalCenter: parent.horizontalCenter
            visible: search.watch.searchState === "error"
            primary: true
            label: "Try again"
            onActivated: search.watch.search(search.view.query)
        }
    }
}
