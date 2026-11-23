import QtQuick

// The Decks view: both decks as a DJ sees them, over the player. Closed, it
// is not there at all; `D` or its button opens and closes it, and the music
// never notices.
Item {
    id: view

    required property var dj
    property bool open: false
    // The window is on screen.
    property bool seen: true
    signal closeRequested()

    // Opaque: what is behind it need not be drawn.
    readonly property bool covering: opacity >= 1

    opacity: open ? 1 : 0
    visible: opacity > 0
    enabled: open

    Behavior on opacity { NumberAnimation { duration: Theme.normal } }

    Shortcut {
        sequence: "Escape"
        enabled: view.open
        onActivated: view.closeRequested()
    }

    Loader {
        id: loader
        anchors.fill: parent
        active: view.visible
        sourceComponent: DecksBoard {
            dj: view.dj
            active: view.open && view.seen
            onClosed: view.closeRequested()
        }
    }
}
