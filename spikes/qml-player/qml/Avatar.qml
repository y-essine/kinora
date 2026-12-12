import QtQuick
import QtQuick.Window

// Someone's picture: a small record. Its label is the cover of their
// profile song when they have one, else a colour of their own (from their
// seed) with their initial.
Item {
    id: avatar

    // A UserCard: { name, display, seed, song }.
    property var user: null
    property real size: 44
    readonly property string seed: user ? String(user.seed || user.id || user.name || "") : ""
    readonly property string cover: user && user.song && user.song.cover ? user.song.cover : ""
    readonly property string letter: {
        const name = user ? (user.display && user.display.length > 0 ? user.display : (user.name || "")) : "";
        return name.length > 0 ? name.charAt(0).toUpperCase() : "";
    }
    // A hue of their own, the same on every device.
    readonly property real hue: {
        let h = 0;
        for (let i = 0; i < seed.length; i++)
            h = (h * 31 + seed.charCodeAt(i)) % 360;
        return h / 360;
    }

    implicitWidth: size
    implicitHeight: size

    // The record...
    Rectangle {
        anchors.fill: parent
        radius: width / 2
        color: "#0a0a0c"
        border.width: 1
        border.color: Qt.rgba(1, 1, 1, 0.12)
    }
    Rectangle {
        anchors.centerIn: parent
        width: parent.width * 0.84
        height: width
        radius: width / 2
        color: "transparent"
        border.width: 1
        border.color: Qt.rgba(1, 1, 1, 0.05)
    }
    // ...and its label.
    Rectangle {
        id: label
        anchors.centerIn: parent
        width: Math.round(avatar.size * 0.66)
        height: width
        radius: width / 2
        color: Qt.hsla(avatar.hue, 0.55, 0.36, 1)

        Art {
            anchors.fill: parent
            visible: avatar.cover.length > 0
            radius: width / 2
            // (As large as it is drawn, no more: a 30 px label is not a 128 px picture.)
            decode: Math.max(48, Math.ceil(width * Screen.devicePixelRatio / 32) * 32)
            sourceA: avatar.cover
            empty: label.color
        }
        Text {
            anchors.centerIn: parent
            visible: avatar.cover.length === 0
            text: avatar.letter
            color: Qt.hsla(avatar.hue, 0.5, 0.9, 1)
            font.pixelSize: Math.round(avatar.size * 0.3)
            font.weight: Font.Bold
        }
        // The hole in the middle.
        Rectangle {
            anchors.centerIn: parent
            visible: avatar.cover.length > 0
            width: Math.max(3, Math.round(avatar.size * 0.09))
            height: width
            radius: width / 2
            color: "#0a0a0c"
        }
    }
}
