import QtQuick

// The page's background: the artwork's colours as a soft light behind the
// record. One pass over the window; it only redraws when something changes,
// and drifts only while `live`.
Item {
    id: ambient

    property string sourceA
    property string sourceB
    property real blend: 0
    property color toneA: Theme.accent
    property color toneB: Theme.accent
    property point lamp: Qt.point(width / 2, height * 0.35)
    property real reach: 420
    property real strength: 1
    property bool live: false

    // Sixteen pixels a side hold all the colour that is wanted here.
    Image { id: a; visible: false; source: ambient.sourceA; asynchronous: true; sourceSize: Qt.size(16, 16); fillMode: Image.PreserveAspectCrop; smooth: true }
    Image { id: b; visible: false; source: ambient.sourceB; asynchronous: true; sourceSize: Qt.size(16, 16); fillMode: Image.PreserveAspectCrop; smooth: true }

    ShaderEffect {
        readonly property var sourceA: a
        readonly property var sourceB: b
        readonly property real blend: ambient.blend
        property real time: 0
        property real readyA: a.status === Image.Ready ? 1 : 0
        property real readyB: b.status === Image.Ready ? 1 : 0
        readonly property real strength: ambient.strength
        readonly property real reach: ambient.reach
        readonly property size size: Qt.size(width, height)
        readonly property point lamp: ambient.lamp
        readonly property size cellsA: Qt.size(Math.max(1, a.implicitWidth), Math.max(1, a.implicitHeight))
        readonly property size cellsB: Qt.size(Math.max(1, b.implicitWidth), Math.max(1, b.implicitHeight))
        readonly property color tintA: ambient.toneA
        readonly property color tintB: ambient.toneB
        readonly property color base: Theme.stageBg
        readonly property real glass: Theme.windowAlpha

        anchors.fill: parent
        blending: false
        fragmentShader: Theme.shader("ambient")
        // Light: drawn once at half size and kept (soft patches lose nothing),
        // so a frame only copies it; drawn again only when it changes (a mix).
        layer.enabled: Theme.lite
        layer.textureSize: Qt.size(Math.max(1, Math.round(width / 2)), Math.max(1, Math.round(height / 2)))
        layer.smooth: true

        Behavior on readyA { NumberAnimation { duration: 400 } }
        Behavior on readyB { NumberAnimation { duration: 400 } }

        UniformAnimator on time {
            from: 0
            to: Math.PI * 2
            duration: 48000
            loops: Animation.Infinite
            running: ambient.live && !Theme.lite
        }
    }
}
