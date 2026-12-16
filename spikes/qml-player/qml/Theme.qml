pragma Singleton
import QtQuick
import QtCore
import org.kinora.spike as Kinora

// Kinora's tokens (docs/design.md): one dark stage, one warm light.
QtObject {
    readonly property color bg: "#0b0c0f"
    // How much of the window's own background shows (Settings > Window): 1 is solid, lower lets the
    // desktop through, blurred by the compositor (Hyprland), like the terminal.
    readonly property var windowLooks: [
        { label: "Solid", alpha: 1.0, about: "An opaque window." },
        { label: "Glass", alpha: 0.8, about: "The desktop shows through, blurred, at the edges. The cover's light stays strong behind the record." },
        { label: "Clear", alpha: 0.6, about: "Mostly see-through. Best over a dark wallpaper." },
        { label: "Terminal", alpha: -1, about: "Your terminal's colour and see-through (ii's App opacity), following the wallpaper." }
    ]
    // What Settings saved: an opacity, or -1 for "like the terminal".
    readonly property real windowLook: saved.windowAlpha
    readonly property bool likeTerminal: windowLook < 0
    readonly property real windowAlpha: likeTerminal ? terminalAlpha : windowLook
    function setWindowAlpha(value) {
        saved.windowAlpha = value;
    }
    // The page's own colour: Kinora's, or the terminal's.
    readonly property color stageBg: likeTerminal ? terminalBg : bg
    // The background colour at the chosen opacity.
    readonly property color bgGlass: Qt.rgba(stageBg.r, stageBg.g, stageBg.b, windowAlpha)

    // The terminal's look, from end-4 illogical-impulse: the wallpaper's generated colours and the
    // "App opacity" slider. Read every few seconds while used, so a new wallpaper shows here too.
    property color terminalBg: bg
    property real terminalAlpha: 0.51
    readonly property string home: StandardPaths.writableLocation(StandardPaths.HomeLocation).toString()
    function readJson(url, use) {
        const x = new XMLHttpRequest();
        x.onreadystatechange = () => {
            if (x.readyState !== XMLHttpRequest.DONE || !x.responseText)
                return;
            try {
                use(JSON.parse(x.responseText));
            } catch (e) {}
        };
        x.open("GET", url);
        x.send();
    }
    function readTerminal() {
        readJson(home + "/.local/state/quickshell/user/generated/colors.json", c => {
            if (/^#[0-9a-fA-F]{6}$/.test(c.background || ""))
                terminalBg = c.background;
        });
        readJson(home + "/.config/illogical-impulse/config.json", c => {
            const a = ((c.appearance || {}).appOpacity || {}).terminal;
            if (typeof a === "number" && a >= 0.2 && a <= 1)
                terminalAlpha = a;
        });
    }
    property Timer terminalWatch: Timer {
        interval: 4000
        repeat: true
        triggeredOnStart: true
        running: likeTerminal
        onTriggered: readTerminal()
    }
    property Settings saved: Settings {
        location: StandardPaths.writableLocation(StandardPaths.GenericConfigLocation) + "/kinora-qml/window.ini"
        category: "window"
        property real windowAlpha: 0.8
        // "music" or "watch": the mode the app was left in.
        property string mode: "music"
        // Settings › Performance: "auto", "full" or "light" (Rust reads it at start, src/perf.rs).
        property string performance: "auto"
    }

    // Full or Light (a low-spec mode): picked by hand, or worked out from the
    // machine, the renderer and the power profile (src/perf.rs; KQ_TIER overrides).
    // Light keeps the look and drops what costs: nothing loops while music plays
    // (no drift, no turning record, a flat wave), static effects are drawn once
    // and kept, no blur, smaller pictures, shorter fades without movement.
    readonly property Kinora.PerfController perf: Kinora.PerfController {}
    readonly property bool lite: perf.light
    // Things may move (slide, grow); in Light they only fade.
    readonly property bool motion: !lite
    function setPerformance(choice) {
        saved.performance = choice;
        perf.choose(choice);
    }
    // The side a picture is decoded at: smaller in Light.
    function decodeSide(side) {
        return lite ? Math.max(48, Math.round(side * 0.6 / 8) * 8) : side;
    }
    // The watched part of a video, on its card and in a list.
    readonly property color seen: "#ff4e45"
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

    readonly property int fast: lite ? 100 : 150
    readonly property int normal: lite ? 120 : 200
    readonly property int slow: lite ? 150 : 250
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
