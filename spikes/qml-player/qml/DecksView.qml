import QtQuick
import QtQuick.Effects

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

    // What it lays over: frozen, blurred and darkened behind the board.
    property Item backdrop: null
    // Opaque: what is behind it need not be drawn.
    readonly property bool covering: opacity >= 1
    // Light: no frosted copy (a blur costs a lot without a fast GPU), a solid tint.
    readonly property bool frosted: !Theme.lite
    onOpenChanged: if (open && frosted) snapshot.scheduleUpdate()
    Component.onCompleted: if (open && frosted) snapshot.scheduleUpdate()

    opacity: open ? 1 : 0
    visible: opacity > 0
    enabled: open

    Behavior on opacity { NumberAnimation { duration: Theme.normal } }

    Shortcut {
        sequence: "Escape"
        enabled: view.open
        onActivated: view.closeRequested()
    }

    // A snapshot taken as it opens (the player stops moving under it), blurred
    // once and kept in a layer, so the board's meters don't redo the blur.
    ShaderEffectSource {
        id: snapshot
        anchors.fill: parent
        sourceItem: view.frosted ? view.backdrop : null
        live: false
        visible: false
    }
    // (Not made at all in Light.)
    Loader {
        anchors.fill: parent
        active: view.backdrop !== null && view.frosted
        sourceComponent: Item {
            layer.enabled: true
            MultiEffect {
                anchors.fill: parent
                source: snapshot
                blurEnabled: true
                blur: 1.0
                blurMax: 64
                saturation: 0.15
                brightness: -0.12
            }
        }
    }
    // A tint over the blur, as opaque as the window look allows and a bit more,
    // so the decks read cleanly whatever is behind.
    Rectangle {
        anchors.fill: parent
        color: view.frosted ? Theme.alpha(Theme.stageBg, Math.min(0.72, 0.45 + Theme.windowAlpha * 0.3))
                            : Theme.alpha(Theme.blend(Theme.stageBg, Theme.surface1, 0.5), Math.max(0.94, Theme.windowAlpha))
    }

    Loader {
        id: loader
        anchors.fill: parent
        active: view.visible
        sourceComponent: DecksBoard {
            color: "transparent"
            dj: view.dj
            active: view.open && view.seen
            onClosed: view.closeRequested()
        }
    }
}
