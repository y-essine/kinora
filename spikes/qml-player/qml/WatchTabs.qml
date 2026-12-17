import QtQuick

// The open videos as tabs, over the player: each with the picture it was
// left on (or the video's own), its title and a cross. A click goes to it,
// the middle button closes it, the right one has its menu, and dragged to
// the right edge of the player it plays beside the one that is there.
Item {
    id: strip

    required property var view

    readonly property var tabs: view.tabs
    readonly property real room: width - view.gutter * 2 - tools.width - 12
    readonly property real tabWidth: Math.max(120, Math.min(260, Math.floor((room - (tabs.length - 1) * 6) / Math.max(1, tabs.length))))

    implicitHeight: 46

    Row {
        id: row
        x: strip.view.gutter
        anchors.verticalCenter: parent.verticalCenter
        spacing: 6

        Repeater {
            model: strip.tabs

            delegate: Rectangle {
                id: tab

                required property var modelData
                required property int index
                readonly property string key: modelData.key
                readonly property bool main: key === strip.view.mainKey
                readonly property bool beside: key === strip.view.sideKey
                // The one the keys act on.
                readonly property bool active: key === strip.view.activeKey
                readonly property bool hot: area.containsMouse || cross.hovered || beside_.hovered
                readonly property var deck: main ? strip.view.deck : (beside ? strip.view.sideDeck : null)

                width: strip.tabWidth
                height: 36
                radius: 10
                color: active ? Theme.surface3 : (hot ? Theme.glassHover : Theme.glass)
                border.width: activeFocus ? 2 : 1
                border.color: activeFocus ? Theme.accent : (main || beside ? Theme.alpha(Theme.accent, active ? 0.7 : 0.35) : Theme.line)
                opacity: strip.view.dragKey === key ? 0.5 : 1
                activeFocusOnTab: true

                Accessible.role: Accessible.PageTab
                Accessible.name: modelData.clip.title
                Keys.onReturnPressed: strip.view.switchTab(key)
                Keys.onDeletePressed: strip.view.closeTab(key)

                Behavior on color { ColorAnimation { duration: Theme.fast } }
                Behavior on width { enabled: Theme.motion; NumberAnimation { duration: Theme.fast; easing.type: Easing.OutCubic } }

                MouseArea {
                    id: area
                    property point from: Qt.point(0, 0)
                    property bool dragging: false
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton | Qt.MiddleButton | Qt.RightButton
                    cursorShape: dragging ? Qt.ClosedHandCursor : Qt.PointingHandCursor
                    preventStealing: true
                    onPressed: mouse => {
                        from = Qt.point(mouse.x, mouse.y);
                        dragging = false;
                    }
                    onPositionChanged: mouse => {
                        if (!(pressedButtons & Qt.LeftButton))
                            return;
                        if (!dragging && Math.abs(mouse.x - from.x) + Math.abs(mouse.y - from.y) > 12 && strip.tabs.length > 1) {
                            dragging = true;
                            strip.view.dragKey = tab.key;
                            // (Split is on its way: the video that would come in is looked up now.)
                            const coming = tab.main ? strip.tabs.find(t => t.key !== tab.key) : tab.modelData;
                            if (coming && !coming.clip.live)
                                strip.view.controller.warm(coming.clip.vid);
                        }
                        if (dragging)
                            strip.view.dragAt = mapToItem(strip.view, mouse.x, mouse.y);
                    }
                    onReleased: mouse => {
                        if (dragging) {
                            dragging = false;
                            strip.view.dropTab();
                        } else if (mouse.button === Qt.MiddleButton) {
                            strip.view.closeTab(tab.key);
                        } else if (mouse.button === Qt.RightButton) {
                            strip.view.tabMenu(tab, tab.key);
                        } else if (tab.main) {
                            strip.view.focusSide = "main";
                        } else {
                            strip.view.switchTab(tab.key);
                        }
                    }
                    onCanceled: {
                        dragging = false;
                        strip.view.dragKey = "";
                    }
                }

                // The picture it was left on; the video's own until there is one.
                Rectangle {
                    id: picture
                    x: 5
                    anchors.verticalCenter: parent.verticalCenter
                    width: 46
                    height: 26
                    radius: 6
                    color: "black"
                    clip: true
                    Image {
                        anchors.fill: parent
                        source: tab.modelData.frame.length > 0 && tab.deck === null ? tab.modelData.frame : tab.modelData.clip.thumb
                        sourceSize: tab.modelData.frame.length > 0 && tab.deck === null ? undefined : Qt.size(184, 104)
                        fillMode: Image.PreserveAspectCrop
                        asynchronous: true
                    }
                    // Put away: it waits.
                    Rectangle {
                        anchors.fill: parent
                        visible: tab.deck === null
                        color: Qt.rgba(0, 0, 0, 0.45)
                        LibraryIcon { anchors.centerIn: parent; name: "pause"; size: 14; color: "white" }
                    }
                }
                // Along the bottom: how far it is.
                Rectangle {
                    readonly property real far: tab.deck !== null ? (tab.deck.duration > 0 ? tab.deck.position / tab.deck.duration : 0)
                                                                 : (tab.modelData.clip.seconds > 0 && tab.modelData.position > 0 ? tab.modelData.position / tab.modelData.clip.seconds
                                                                                                                               : (strip.view.progress[tab.modelData.clip.vid] || 0))
                    x: 10
                    y: parent.height - 3
                    width: (parent.width - 20) * Math.max(0, Math.min(1, far))
                    height: 2
                    radius: 1
                    color: tab.main || tab.beside ? Theme.accent : Theme.textFaint
                }

                Column {
                    anchors { left: picture.right; leftMargin: 8; right: buttons.left; rightMargin: 4; verticalCenter: parent.verticalCenter }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: tab.modelData.clip.title.length > 0 ? strip.view.titleOf(tab.modelData.clip) : "Loading…"
                        color: tab.active ? Theme.text : Theme.textDim
                        font.pixelSize: 13
                        font.weight: tab.active ? Font.DemiBold : Font.Medium
                    }
                }

                Row {
                    id: buttons
                    anchors { right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter }
                    spacing: 0
                    LibraryButton {
                        id: beside_
                        readonly property bool hovered: besideHover.hovered
                        visible: tab.hot && !tab.main && !tab.beside && strip.tabWidth >= 170 && strip.view.canSplit
                        icon: "split"
                        hint: "Watch beside the video that plays"
                        size: 26
                        iconSize: 15
                        quiet: true
                        onActivated: strip.view.splitWith(tab.key)
                        HoverHandler { id: besideHover }
                    }
                    LibraryButton {
                        id: cross
                        readonly property bool hovered: crossHover.hovered
                        visible: tab.hot || tab.active
                        icon: "close"
                        hint: "Close tab (Ctrl+W)"
                        size: 26
                        iconSize: 13
                        quiet: true
                        onActivated: strip.view.closeTab(tab.key)
                        HoverHandler { id: crossHover }
                    }
                }
            }
        }
    }

    Row {
        id: tools
        anchors { right: parent.right; rightMargin: strip.view.gutter; verticalCenter: parent.verticalCenter }
        spacing: 6

        LibraryButton {
            visible: strip.view.closedTabs.length > 0 && strip.tabs.length < strip.view.maxTabs
            icon: "history"
            hint: "Reopen the closed tab (Ctrl+T)"
            size: 32
            iconSize: 17
            quiet: true
            onActivated: strip.view.reopenTab()
        }
        LibraryButton {
            visible: strip.view.canSplit || strip.view.split
            icon: "split"
            label: strip.width > 900 ? (strip.view.split ? "One video" : "Split") : ""
            hint: strip.view.split ? "Back to one video (S, Esc)" : "Two videos side by side (S)"
            size: 32
            iconSize: 17
            lit: strip.view.split
            onActivated: strip.view.toggleSplit()
        }
    }
}
