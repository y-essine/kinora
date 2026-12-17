import QtQuick

// The player's menu, over the picture's corner: quality, speed, captions,
// whether the next video starts by itself, the sleep timer, and what can be
// done with this video (save it offline, save this frame, its link from the
// start). One list, and one more behind each line of a choice.
Rectangle {
    id: menu

    required property var stage
    required property var view
    // "" (closed), "main", "quality", "speed", "captions" or "sleep".
    property string pane
    readonly property bool open: pane.length > 0

    readonly property var heights: view.play.heights || []
    readonly property int playing: view.play.height || 0
    // What the quality line says: the choice, and what it comes to.
    readonly property string qualityNow: stage.offline ? (playing > 0 ? playing + "p · Offline" : "Offline")
        : (view.saved.quality === 0 || heights.indexOf(view.saved.quality) < 0 ? "Auto" + (playing > 0 ? " (" + playing + "p)" : "") : playing + "p")
    // No taller than the picture leaves room for: the list scrolls then.
    readonly property real listRoom: Math.max(160, stage.height - 78 - 40)
    readonly property string captionNow: stage.caption >= 0 && stage.captions[stage.caption] ? stage.captionLabel(stage.captions[stage.caption]) : "Off"
    // The captions' other languages are listed (under "More languages").
    property bool moreOpen: false
    property string filter: ""
    readonly property bool typing: filterInput.activeFocus
    readonly property var moreShown: {
        const all = stage.captionOrder.more;
        const words = filter.trim().toLowerCase();
        if (words.length === 0)
            return all;
        return all.filter(index => stage.captions[index].name.toLowerCase().indexOf(words) >= 0 || stage.captions[index].lang.toLowerCase().indexOf(words) === 0);
    }

    // (For a scene: the other languages, opened, with a filter typed.)
    function showMore(words) {
        pane = "captions";
        moreOpen = true;
        filterInput.text = words || "";
        filter = filterInput.text;
    }

    function pickCaption(index) {
        stage.setCaption(index, true);
        pane = "";
    }

    onPaneChanged: {
        if (pane !== "captions") {
            moreOpen = false;
            filter = "";
            filterInput.text = "";
            if (filterInput.activeFocus)
                view.forceActiveFocus();
        }
    }

    function pickQuality(height) {
        view.saved.quality = height;
        // (Picked just now: it goes above what a metered connection is held to.)
        stage.reload(height, height > 0, false);
        pane = "";
    }

    width: 288
    height: column.implicitHeight + 16
    radius: 14
    color: Qt.rgba(0.07, 0.075, 0.09, 0.96)
    border.width: 1
    border.color: Theme.line
    visible: opacity > 0
    opacity: open ? 1 : 0
    scale: open ? 1 : 0.97
    transformOrigin: Item.BottomRight
    enabled: open

    Behavior on opacity { NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }
    Behavior on scale { enabled: Theme.motion; NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }

    // (A click on the menu is not a click on the video.)
    MouseArea { anchors.fill: parent; onWheel: wheel => wheel.accepted = true }
    // (Opening the rest of the languages puts the keys in their filter.)
    onMoreShownChanged: Qt.callLater(() => others.positionViewAtBeginning())
    onMoreOpenChanged: {
        Qt.callLater(() => others.positionViewAtBeginning());
        if (moreOpen)
            filterInput.forceActiveFocus();
        else if (filterInput.activeFocus)
            view.forceActiveFocus();
    }

    component Line: Item {
        id: line
        property string icon
        property string label
        property string value
        // A line of a choice: marked when it is the one.
        property bool choice: false
        property bool chosen: false
        property bool more: false
        // A quiet word under the label (where a download stands).
        property string sub
        property bool grave: false
        signal activated()

        width: parent.width
        height: sub.length > 0 ? 50 : 40
        activeFocusOnTab: true
        Accessible.role: Accessible.MenuItem
        Accessible.name: label + (value.length > 0 ? ": " + value : "")
        Keys.onReturnPressed: activated()
        Keys.onSpacePressed: activated()

        Rectangle {
            anchors { fill: parent; leftMargin: 6; rightMargin: 6 }
            radius: 9
            color: lineArea.containsMouse ? Theme.glassHover : "transparent"
            border.width: line.activeFocus ? 2 : 0
            border.color: Theme.accent
        }
        LibraryIcon {
            id: lead
            x: 18
            anchors.verticalCenter: parent.verticalCenter
            visible: line.icon.length > 0 || line.choice
            name: line.choice ? (line.chosen ? "check" : "") : line.icon
            size: 18
            color: line.choice ? Theme.accent : (line.grave ? Theme.danger : Theme.textDim)
        }
        Column {
            anchors { left: parent.left; leftMargin: 48; right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
            spacing: 1
            Text {
                text: line.label
                color: line.grave ? Theme.danger : Theme.text
                font.pixelSize: 14
                font.weight: line.chosen ? Font.Bold : Font.Medium
            }
            Text {
                visible: line.sub.length > 0
                width: parent.width
                elide: Text.ElideRight
                text: line.sub
                color: Theme.textFaint
                font.pixelSize: 12
            }
        }
        Text {
            anchors { right: parent.right; rightMargin: line.more ? 36 : 18; verticalCenter: parent.verticalCenter }
            width: Math.min(implicitWidth, 130)
            elide: Text.ElideRight
            text: line.value
            color: Theme.textDim
            font.pixelSize: 13
        }
        LibraryIcon {
            visible: line.more
            anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
            name: "forward"
            size: 18
            color: Theme.textFaint
        }
        MouseArea { id: lineArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: line.activated() }
    }

    component Head: Item {
        property string label
        width: parent.width
        height: 42
        LibraryButton {
            x: 10
            anchors.verticalCenter: parent.verticalCenter
            icon: "back"
            hint: ""
            size: 30
            iconSize: 20
            quiet: true
            onActivated: menu.pane = "main"
        }
        Text {
            anchors { left: parent.left; leftMargin: 48; verticalCenter: parent.verticalCenter }
            text: parent.label
            color: Theme.text
            font.pixelSize: 14
            font.weight: Font.Bold
        }
        Rectangle {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom; leftMargin: 12; rightMargin: 12 }
            height: 1
            color: Theme.line
        }
    }

    Column {
        id: column
        y: 8
        width: parent.width

        // ---------------------------------------------------------- the list
        Flickable {
            SmoothScroll {}
            id: mainList
            width: parent.width
            height: Math.min(list.height, menu.listRoom)
            contentHeight: list.height
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            interactive: contentHeight > height
            visible: menu.pane === "main" || menu.pane === ""
            onVisibleChanged: contentY = 0

        Column {
            id: list
            width: parent.width

            Line { icon: "tune"; label: "Quality"; value: menu.qualityNow; more: true; onActivated: menu.pane = "quality" }
            Line { icon: "speed"; label: "Speed"; value: menu.stage.speed === 1 ? "Normal" : menu.stage.speed + "×"; more: true; onActivated: menu.pane = "speed" }
            Line { icon: "captions"; label: "Captions"; value: menu.stage.captions.length === 0 ? "None" : menu.captionNow; more: menu.stage.captions.length > 0
                   onActivated: { if (menu.stage.captions.length > 0) menu.pane = "captions"; } }
            Item {
                width: parent.width
                height: 44
                LibraryIcon { x: 18; anchors.verticalCenter: parent.verticalCenter; name: "play-next"; size: 18; color: Theme.textDim }
                Text {
                    anchors { left: parent.left; leftMargin: 48; verticalCenter: parent.verticalCenter }
                    text: "Autoplay next"
                    color: Theme.text
                    font.pixelSize: 14
                    font.weight: Font.Medium
                }
                Switch {
                    anchors { right: parent.right; rightMargin: 16; verticalCenter: parent.verticalCenter }
                    on: menu.view.saved.autoplay
                    name: "Autoplay next"
                    onFlipped: on => menu.view.saved.autoplay = on
                }
            }
            Line { icon: "clock"; label: "Sleep timer"; value: menu.view.sleepWord; more: true; onActivated: menu.pane = "sleep" }

            Item {
                width: parent.width
                height: 9
                Rectangle { anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 12; rightMargin: 12 }
                    height: 1
                    color: Theme.line
                }
            }
            // Save offline, or where its download stands (see WatchView.offlineEntries).
            Repeater {
                model: menu.open ? menu.view.offlineEntries(menu.view.current) : []
                Line {
                    required property var modelData
                    required property int index
                    icon: modelData.icon
                    label: modelData.label
                    sub: modelData.note || ""
                    grave: modelData.grave === true
                    onActivated: {
                        // (From the list itself: a model's copy of an entry does not carry its function.)
                        const act = menu.view.offlineEntries(menu.view.current)[index].act;
                        menu.pane = "";
                        act();
                    }
                }
            }
            Line { icon: "image"; label: "Save this frame"; onActivated: { menu.pane = ""; menu.stage.saveFrame(); } }
            Line {
                visible: menu.stage.position > 10 && !menu.stage.live
                icon: "link"
                label: "Copy link from start"
                onActivated: { menu.pane = ""; menu.view.copyLink(true); }
            }
            Repeater {
                model: menu.open ? menu.view.titleEntries(menu.view.current) : []
                Line {
                    required property var modelData
                    icon: modelData.icon
                    label: modelData.label
                    onActivated: {
                        const act = menu.view.titleEntries(menu.view.current)[0].act;
                        menu.pane = "";
                        act();
                    }
                }
            }
        }
        }

        // -------------------------------------------------------- sleep timer
        Column {
            width: parent.width
            visible: menu.pane === "sleep"

            Head { label: "Sleep timer" }
            Item { width: 1; height: 4 }
            Repeater {
                model: [{ key: "", label: "Off" }, { key: "end", label: "End of video" }, { key: "15", label: "15 min" }, { key: "30", label: "30 min" }, { key: "60", label: "60 min" }]
                Line {
                    required property var modelData
                    choice: true
                    chosen: menu.view.sleepKind === modelData.key
                    label: chosen && modelData.key.length > 0 && modelData.key !== "end" ? menu.view.sleepWord : modelData.label
                    height: 36
                    onActivated: { menu.view.setSleep(modelData.key); menu.pane = ""; }
                }
            }
        }

        // ------------------------------------------------------------ quality
        Column {
            width: parent.width
            visible: menu.pane === "quality"

            Head { label: "Quality" }
            Item { width: 1; height: 4 }
            Line {
                choice: true
                chosen: menu.view.saved.quality === 0 || menu.heights.indexOf(menu.view.saved.quality) < 0
                label: "Auto"
                value: menu.view.play.metered === true ? "480p at most"
                     : ((menu.view.play.light_cap || 0) > 0 ? menu.view.play.light_cap + "p at most · Light" : "up to 1080p")
                onActivated: menu.pickQuality(0)
            }
            Repeater {
                model: menu.heights
                Line {
                    required property int modelData
                    choice: true
                    chosen: menu.view.saved.quality === modelData
                    label: modelData + "p"
                    value: modelData >= 2160 ? "4K" : (modelData >= 1440 ? "2K" : (modelData >= 720 ? "HD" : ""))
                    onActivated: menu.pickQuality(modelData)
                }
            }
            Text {
                visible: menu.view.play.metered === true
                x: 18
                width: parent.width - 36
                topPadding: 6
                bottomPadding: 4
                wrapMode: Text.WordWrap
                text: "This connection counts its data: Auto stays at 480p. A higher one picked here holds for this video."
                color: Theme.textFaint
                font.pixelSize: 12
                lineHeight: 1.2
            }
            Text {
                visible: menu.heights.length === 0
                x: 18
                width: parent.width - 36
                topPadding: 6
                bottomPadding: 4
                wrapMode: Text.WordWrap
                text: "This stream picks its own quality."
                color: Theme.textFaint
                font.pixelSize: 12
            }
        }

        // -------------------------------------------------------------- speed
        Column {
            width: parent.width
            visible: menu.pane === "speed"

            Head { label: "Speed" }
            Item { width: 1; height: 4 }
            Repeater {
                model: menu.stage.speeds
                Line {
                    required property real modelData
                    choice: true
                    chosen: menu.stage.speed === modelData
                    label: modelData === 1 ? "Normal" : modelData + "×"
                    height: 36
                    onActivated: { menu.stage.setSpeed(modelData); menu.pane = ""; }
                }
            }
        }

        // ----------------------------------------------------------- captions
        // Off, the few that matter here (the video's own language, the
        // listener's, the one picked last), and the rest behind "More languages".
        Column {
            width: parent.width
            visible: menu.pane === "captions"

            Head { label: "Captions" }
            Item { width: 1; height: 4 }
            Line { choice: true; chosen: menu.stage.caption < 0; label: "Off"; height: 36; onActivated: { menu.stage.setCaption(-1); menu.pane = ""; } }
            Repeater {
                model: menu.stage.captionOrder.top
                Line {
                    required property int modelData
                    readonly property var track: menu.stage.captions[modelData] || ({ name: "", lang: "" })
                    choice: true
                    chosen: menu.stage.caption === modelData
                    label: menu.stage.captionLabel(track)
                    height: 36
                    onActivated: menu.pickCaption(modelData)
                }
            }

            Item {
                width: parent.width
                height: 7
                visible: more.visible
                Rectangle { anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 12; rightMargin: 12 }
                    height: 1
                    color: Theme.line
                }
            }
            Item {
                id: more
                width: parent.width
                height: 38
                visible: menu.stage.captionOrder.more.length > 0
                activeFocusOnTab: true
                Accessible.role: Accessible.Button
                Accessible.name: "More languages, " + menu.stage.captionOrder.more.length
                Keys.onReturnPressed: menu.moreOpen = !menu.moreOpen
                Keys.onSpacePressed: menu.moreOpen = !menu.moreOpen

                Rectangle {
                    anchors { fill: parent; leftMargin: 6; rightMargin: 6 }
                    radius: 9
                    color: moreArea.containsMouse ? Theme.glassHover : "transparent"
                    border.width: more.activeFocus ? 2 : 0
                    border.color: Theme.accent
                }
                Text {
                    anchors { left: parent.left; leftMargin: 48; verticalCenter: parent.verticalCenter }
                    text: "More languages (" + menu.stage.captionOrder.more.length + ")"
                    color: Theme.textDim
                    font.pixelSize: 13
                    font.weight: Font.DemiBold
                }
                LibraryIcon {
                    anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                    name: "down"
                    size: 18
                    color: Theme.textFaint
                    rotation: menu.moreOpen ? 180 : 0
                    Behavior on rotation { enabled: Theme.motion; NumberAnimation { duration: 140; easing.type: Easing.OutCubic } }
                }
                MouseArea { id: moreArea; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: menu.moreOpen = !menu.moreOpen }
            }

            // The rest, opened in place: a filter, then the list, which scrolls.
            Item {
                id: rest
                // (No taller than the picture leaves room for.)
                readonly property real listHeight: Math.max(72, Math.min(216, menu.stage.height - 150 - (menu.stage.captionOrder.top.length + 3) * 36 - 42))
                width: parent.width
                height: menu.moreOpen ? 40 + listHeight : 0
                visible: height > 0
                clip: true
                Behavior on height { enabled: Theme.motion; NumberAnimation { duration: 160; easing.type: Easing.OutCubic } }

                Rectangle {
                    x: 12
                    y: 2
                    width: parent.width - 24
                    height: 32
                    radius: 9
                    color: Theme.glass
                    border.width: 1
                    border.color: filterInput.activeFocus ? Theme.alpha(Theme.accent, 0.7) : Theme.line

                    LibraryIcon { x: 9; anchors.verticalCenter: parent.verticalCenter; name: "search"; size: 15; color: Theme.textFaint }
                    TextInput {
                        id: filterInput
                        anchors { left: parent.left; right: parent.right; leftMargin: 32; rightMargin: 10; verticalCenter: parent.verticalCenter }
                        color: Theme.text
                        selectionColor: Theme.alpha(Theme.accent, 0.5)
                        font.pixelSize: 13
                        clip: true
                        selectByMouse: true
                        Accessible.name: "Filter languages"
                        onTextEdited: menu.filter = text
                        // Enter takes the first one left; Escape gives the keys back to the player.
                        onAccepted: { if (menu.moreShown.length > 0) menu.pickCaption(menu.moreShown[0]); }
                        Keys.onEscapePressed: {
                            if (text.length > 0) {
                                text = "";
                                menu.filter = "";
                            } else {
                                menu.view.forceActiveFocus();
                            }
                        }
                    }
                    Text {
                        anchors { left: filterInput.left; verticalCenter: parent.verticalCenter }
                        visible: filterInput.text.length === 0
                        text: "Filter languages"
                        color: Theme.textFaint
                        font.pixelSize: 13
                    }
                }

                ListView {
                    SmoothScroll {}
                    id: others
                    y: 40
                    width: parent.width
                    height: rest.listHeight
                    clip: true
                    boundsBehavior: Flickable.StopAtBounds
                    model: menu.moreOpen ? menu.moreShown : []
                    delegate: Line {
                        required property int modelData
                        readonly property var track: menu.stage.captions[modelData] || ({ name: "", lang: "" })
                        width: others.width
                        choice: true
                        chosen: menu.stage.caption === modelData
                        label: menu.stage.captionLabel(track)
                        height: 34
                        onActivated: menu.pickCaption(modelData)
                    }

                    Text {
                        anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: 18 }
                        visible: menu.moreOpen && menu.moreShown.length === 0
                        text: "No language like that"
                        color: Theme.textFaint
                        font.pixelSize: 13
                    }
                    // (More below: a thin bar says where the list is.)
                    Rectangle {
                        visible: others.contentHeight > others.height
                        anchors.right: parent.right
                        anchors.rightMargin: 3
                        y: others.visibleArea.yPosition * others.height
                        width: 3
                        height: Math.max(18, others.visibleArea.heightRatio * others.height)
                        radius: 1.5
                        color: Qt.rgba(1, 1, 1, 0.28)
                    }
                }
            }
        }
    }
}
