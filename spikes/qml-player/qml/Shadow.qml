import QtQuick

// A soft shadow under a rounded box. Put it behind the box, as its sibling,
// and fill it over the box: it grows past it by itself.
Item {
    id: shadow

    property real radius: 12
    property real spread: 28
    property real drop: 10
    property color color: Qt.rgba(0, 0, 0, 0.55)
    // It rarely changes: in Light it is drawn once and kept.
    property bool still: false

    ShaderEffect {
        readonly property real pad: shadow.spread + Math.abs(shadow.drop)
        readonly property real radius: shadow.radius
        readonly property real spread: shadow.spread
        readonly property size size: Qt.size(width, height)
        readonly property size box: Qt.size(shadow.width, shadow.height)
        readonly property point shift: Qt.point(0, shadow.drop)
        readonly property color tint: shadow.color

        x: -pad
        y: -pad
        width: shadow.width + pad * 2
        height: shadow.height + pad * 2
        fragmentShader: Theme.shader("shadow")
        layer.enabled: shadow.still && Theme.lite
    }
}
