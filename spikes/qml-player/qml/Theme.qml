pragma Singleton
import QtQuick
import QtCore

// Kinora's tokens (docs/design.md): one dark stage, one warm light.
QtObject {
    readonly property color bg: "#0b0c0f"
    // How much of the window's own background shows (Settings > Window): 1 is solid, lower lets the
    // desktop through, blurred by the compositor (Hyprland), like the terminal.
    readonly property var windowLooks: [
        { label: "Solid", alpha: 1.0, about: "An opaque window." },
        { label: "Glass", alpha: 0.8, about: "The desktop shows through, blurred, at the edges. The cover's light stays strong behind the record." },
        { label: "Clear", alpha: 0.55, about: "Mostly see-through, like a terminal. Best over a dark wallpaper." }
    ]
    readonly property real windowAlpha: saved.windowAlpha
    function setWindowAlpha(value) {
        saved.windowAlpha = value;
    }
    // The background colour at the chosen opacity.
    readonly property color bgGlass: Qt.rgba(bg.r, bg.g, bg.b, windowAlpha)
    property Settings saved: Settings {
        location: StandardPaths.writableLocation(StandardPaths.GenericConfigLocation) + "/kinora-qml/window.ini"
        category: "window"
        property real windowAlpha: 0.8
    }
    readonly property color surface1: "#121419"
    readonly property color surface2: "#1a1d24"
    readonly property color surface3: "#252a33"
    readonly property color line: Qt.rgba(1, 1, 1, 0.08)
    readonly property color text: "#f3f4f6"
    readonly property color textDim: Qt.rgba(0.953, 0.957, 0.965, 0.7)
    readonly property color textFaint: Qt.rgba(0.953, 0.957, 0.965, 0.5)
    readonly property color accent: "#ffb454"
    readonly property color accentInk: "#1d1200"
    readonly property color danger: "#ff8f85"
    readonly property color glass: Qt.rgba(1, 1, 1, 0.07)
    readonly property color glassHover: Qt.rgba(1, 1, 1, 0.13)

    readonly property int fast: 150
    readonly property int normal: 200
    readonly property int slow: 250
    // cubic-bezier(0.2, 0.8, 0.2, 1)
    readonly property var ease: [0.2, 0.8, 0.2, 1, 1, 1]

    function shader(name) {
        return "qrc:/kq/shaders/" + name + ".frag.qsb";
    }

    function clock(seconds) {
        const s = Math.max(0, Math.floor(seconds));
        const m = Math.floor(s / 60);
        return (m >= 60 ? Math.floor(m / 60) + ":" + String(m % 60).padStart(2, "0") : m) + ":" + String(s % 60).padStart(2, "0");
    }

    function blend(from, to, t) {
        const u = Math.max(0, Math.min(1, t));
        return Qt.rgba(from.r + (to.r - from.r) * u, from.g + (to.g - from.g) * u, from.b + (to.b - from.b) * u, from.a + (to.a - from.a) * u);
    }

    // Between two accents, keeping their lightness and some of their
    // strength, so the halfway colour is neither grey nor loud.
    function tone(from, to, t) {
        const u = Math.max(0, Math.min(1, t));
        if (u <= 0.001)
            return from;
        if (u >= 0.999)
            return to;
        const mixed = blend(from, to, u);
        const strength = from.hslSaturation + (to.hslSaturation - from.hslSaturation) * u;
        const light = from.hslLightness + (to.hslLightness - from.hslLightness) * u;
        return mixed.hslSaturation < 0.08 ? mixed : Qt.hsla(mixed.hslHue, Math.max(mixed.hslSaturation, strength * 0.4), light, 1);
    }

    function alpha(colour, a) {
        return Qt.rgba(colour.r, colour.g, colour.b, a);
    }
}
