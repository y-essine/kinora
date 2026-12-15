import QtQuick

// The player's menu, over the picture's corner: quality, speed, captions and
// whether the next video starts by itself. One list, and one more behind
// each line of it.
Rectangle {
    id: menu

    required property var stage
    required property var view
    // "" (closed), "main", "quality", "speed" or "captions".
    property string pane
    readonly property bool open: pane.length > 0

    readonly property var heights: view.play.heights || []
    readonly property int playing: view.play.height || 0
    // What the quality line says: the choice, and what it comes to.
    readonly property string qualityNow: view.saved.quality === 0 || heights.indexOf(view.saved.quality) < 0
        ? "Auto" + (playing > 0 ? " (" + playing + "p)" : "") : playing + "p"
    readonly property string captionNow: stage.caption >= 0 && stage.captions[stage.caption] ? stage.captions[stage.caption].name : "Off"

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
    Behavior on scale { NumberAnimation { duration: 110; easing.type: Easing.OutCubic } }

    // (A click on the menu is not a click on the video.)
    MouseArea { anchors.fill: parent; onWheel: wheel => wheel.accepted = true }

    component Line: Item {
        id: line
        property string icon
        property string label
        property string value
        // A line of a choice: marked when it is the one.
        property bool choice: false
        property bool chosen: false
        property bool more: false
        signal activated()

        width: parent.width
        height: 40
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
            color: line.choice ? Theme.accent : Theme.textDim
        }
        Text {
            anchors { left: parent.left; leftMargin: 48; verticalCenter: parent.verticalCenter }
            text: line.label
            color: Theme.text
            font.pixelSize: 14
            font.weight: line.chosen ? Font.Bold : Font.Medium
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
        Column {
            width: parent.width
            visible: menu.pane === "main" || menu.pane === ""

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
                value: menu.view.play.metered === true ? "480p at most" : "up to 1080p"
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
        Column {
            width: parent.width
            visible: menu.pane === "captions"

            Head { label: "Captions" }
            Item { width: 1; height: 4 }
            Line { choice: true; chosen: menu.stage.caption < 0; label: "Off"; onActivated: { menu.stage.setCaption(-1); menu.pane = ""; } }
            Repeater {
                model: menu.stage.captions
                Line {
                    required property var modelData
                    required property int index
                    choice: true
                    chosen: menu.stage.caption === index
                    label: modelData.name
                    onActivated: { menu.stage.setCaption(index); menu.pane = ""; }
                }
            }
        }
    }
}
