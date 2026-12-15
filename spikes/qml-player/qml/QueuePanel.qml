import QtQuick

// Up next. The rows are kept in step with the DJ's queue one change at a
// time (insert, remove, move), so a row that stays is never rebuilt and
// every change can be seen happening.
Item {
    id: panel

    required property var dj
    // The list itself, for the player that folds above it.
    readonly property alias view: list
    property bool framed: true
    readonly property real rowHeight: 58
    // A row is in the hand: the queue waits with what the DJ says meanwhile.
    property bool dragging: false
    property real pointerY: 0
    property var heldRow: null
    property var heldContent: null

    function sync() {
        if (dragging)
            return;
        let wanted = [];
        try {
            wanted = JSON.parse(dj.queueJson);
        } catch (e) {
            wanted = [];
        }
        const ids = new Set(wanted.map(track => track.id));
        for (let i = rows.count - 1; i >= 0; --i) {
            if (!ids.has(rows.get(i).tid))
                rows.remove(i);
        }
        for (let i = 0; i < wanted.length; ++i) {
            const track = wanted[i];
            let at = -1;
            for (let j = i; j < rows.count; ++j) {
                if (rows.get(j).tid === track.id) {
                    at = j;
                    break;
                }
            }
            const row = { tid: track.id, title: track.title || "", artist: track.artist || "", cover: track.cover || "", seconds: track.duration || 0 };
            if (at < 0) {
                rows.insert(i, row);
                continue;
            }
            if (at !== i)
                rows.move(at, i, 1);
            const now = rows.get(i);
            for (const key of ["title", "artist", "cover", "seconds"]) {
                if (now[key] !== row[key])
                    rows.setProperty(i, key, row[key]);
            }
        }
        if (rows.count > wanted.length)
            rows.remove(wanted.length, rows.count - wanted.length);
    }

    // The held row follows the pointer; the others make room as it passes.
    function dragTo(row, content, y) {
        heldRow = row;
        heldContent = content;
        pointerY = y;
        place();
    }

    function place() {
        if (!heldRow || !heldContent)
            return;
        const top = list.contentY;
        const y = Math.max(top, Math.min(top + list.height - rowHeight, top + pointerY));
        heldContent.y = y;
        const target = Math.max(0, Math.min(rows.count - 1, Math.floor((y - list.originY + rowHeight / 2) / rowHeight)));
        if (target !== heldRow.index)
            rows.move(heldRow.index, target, 1);
    }

    function drop(id, index) {
        heldRow = null;
        heldContent = null;
        dj.moveTo(id, index);
        settle.restart();
    }

    Component.onCompleted: sync()

    Connections {
        target: panel.dj
        function onQueueJsonChanged() { panel.sync(); }
    }

    // The DJ's answer to a drop arrives within a tick or two.
    Timer { id: settle; interval: 160; onTriggered: { panel.dragging = false; panel.sync(); } }

    // Near the top or bottom, the list moves under the held row.
    Timer {
        interval: 16
        repeat: true
        running: panel.dragging && panel.heldRow !== null && (panel.pointerY < 8 || panel.pointerY > list.height - panel.rowHeight - 8)
        onTriggered: {
            const step = panel.pointerY < 8 ? -8 : 8;
            const most = Math.max(0, list.contentHeight - list.height) + list.originY;
            list.contentY = Math.max(list.originY, Math.min(most, list.contentY + step));
            panel.place();
        }
    }

    ListModel { id: rows }

    Rectangle {
        anchors.fill: parent
        visible: panel.framed
        radius: 16
        color: Qt.rgba(0.071, 0.078, 0.098, 0.72)
        border.width: 1
        border.color: Theme.line
    }

    Row {
        id: heading
        anchors { left: parent.left; leftMargin: panel.framed ? 20 : 8; top: parent.top; topMargin: panel.framed ? 18 : 4 }
        spacing: 10

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: "Up next"
            color: Theme.text
            font.pixelSize: panel.framed ? 19 : 16
            font.weight: Font.Bold
        }
        Text {
            anchors.verticalCenter: parent.verticalCenter
            anchors.verticalCenterOffset: 2
            visible: rows.count > 0
            text: rows.count + (rows.count === 1 ? " song" : " songs")
            color: Theme.textFaint
            font.pixelSize: 13
        }
        height: panel.framed ? 26 : 22
    }

    ListView {
        SmoothScroll {}
        id: list

        anchors {
            left: parent.left; right: parent.right; top: heading.bottom; bottom: parent.bottom
            leftMargin: panel.framed ? 10 : 0; rightMargin: panel.framed ? 10 : 0
            topMargin: panel.framed ? 12 : 6; bottomMargin: panel.framed ? 10 : 0
        }
        clip: true
        model: rows
        boundsBehavior: Flickable.StopAtBounds
        // The mouse drags rows, not the list; wheels and fingers scroll it.
        acceptedButtons: Qt.NoButton
        cacheBuffer: 240
        delegate: QueueRow { queue: panel }

        add: Transition { NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Theme.normal } }
        remove: Transition { NumberAnimation { property: "opacity"; to: 0; duration: Theme.fast } }
        displaced: Transition {
            NumberAnimation { property: "y"; duration: Theme.normal; easing.type: Easing.OutCubic }
            NumberAnimation { property: "opacity"; to: 1; duration: Theme.fast }
        }
        move: Transition { NumberAnimation { property: "y"; duration: Theme.normal; easing.type: Easing.OutCubic } }

        // A thin bar while there is more than fits.
        Rectangle {
            visible: list.contentHeight > list.height
            anchors.right: parent.right
            y: list.height * (list.contentY - list.originY) / Math.max(1, list.contentHeight)
            width: 3
            height: Math.max(24, list.height * list.height / Math.max(1, list.contentHeight))
            radius: 2
            color: Qt.rgba(1, 1, 1, list.moving ? 0.32 : 0.14)
            Behavior on color { ColorAnimation { duration: Theme.normal } }
        }
    }

    // Shown through, so the list's last row fades instead of being cut.
    Column {
        anchors.centerIn: list
        width: Math.min(260, list.width - 24)
        spacing: 8
        visible: rows.count === 0 && panel.dj.hasTrack

        Glyph { anchors.horizontalCenter: parent.horizontalCenter; name: "queue"; size: 30; color: Theme.textFaint }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            text: "Nothing queued"
            color: Theme.textDim
            font.pixelSize: 15
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            visible: list.height > 150
            text: "The DJ adds songs as it goes. This one plays to its end."
            color: Theme.textFaint
            font.pixelSize: 13
        }
    }
}
