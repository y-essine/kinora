import QtQuick

// A recent pick, small: its picture, its name, one click to play it again.
Rectangle {
    id: tile

    required property int index
    required property string kind
    required property string iid
    required property string title
    required property string subtitle
    required property string cover
    required property string thumb
    required property real seconds
    required property string badge
    required property bool wide

    property var view
    readonly property bool hot: area.containsMouse || activeFocus
    readonly property bool isTrack: kind === "song" || kind === "video"

    function pick() {
        return { kind: kind, iid: iid, title: title, subtitle: subtitle, cover: cover, thumb: thumb, seconds: seconds, badge: badge, wide: wide };
    }

    height: 60
    radius: 12
    color: hot ? Theme.glassHover : Theme.glass
    activeFocusOnTab: true
    border.width: activeFocus ? 2 : 0
    border.color: Theme.accent

    Accessible.role: Accessible.Button
    Accessible.name: title
    Keys.onReturnPressed: view.play(pick())
    Keys.onSpacePressed: view.play(pick())

    Behavior on color { ColorAnimation { duration: Theme.fast } }

    Art {
        id: picture
        x: 6
        anchors.verticalCenter: parent.verticalCenter
        width: 48
        height: 48
        radius: 8
        decode: 128
        sourceA: tile.thumb.length > 0 ? tile.thumb : tile.cover
        empty: Theme.surface3
    }

    Column {
        anchors { left: picture.right; leftMargin: 12; right: parent.right; rightMargin: tile.hot ? 46 : 12; verticalCenter: parent.verticalCenter }
        spacing: 1
        Text {
            width: parent.width
            text: tile.title
            color: Theme.text
            elide: Text.ElideRight
            font.pixelSize: 14
            font.weight: Font.DemiBold
        }
        Text {
            width: parent.width
            text: tile.isTrack ? tile.subtitle : tile.subtitle.split(" · ")[0]
            color: Theme.textDim
            elide: Text.ElideRight
            font.pixelSize: 12
        }
    }

    MouseArea {
        id: area
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: tile.view.play(tile.pick())
    }

    Loader {
        anchors { right: parent.right; rightMargin: 10; verticalCenter: parent.verticalCenter }
        active: tile.hot
        sourceComponent: Rectangle {
            width: 32
            height: 32
            radius: 16
            color: Theme.accent
            LibraryIcon { anchors.centerIn: parent; name: "play"; size: 18; color: Theme.accentInk }
        }
    }
}
