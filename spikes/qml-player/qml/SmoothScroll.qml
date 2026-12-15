import QtQuick

// Scrolls the Flickable it is put in the way Chromium does (the user's
// reference), instead of Qt's jumps:
// - The wheel and the touchpad move a goal; the view eases to it every frame.
//   A wheel notch is ~100 px over ~150 ms. Fingers are followed closely, with
//   just enough easing to hide the steps between touchpad events.
// - When the fingers leave the touchpad, the list carries on with their speed
//   and slows down (momentum), as Chromium's fling does.
// - A list that can't go further in that direction lets the wheel through, to
//   the page around it (a shelf inside Home, the queue under the player).
//
//   ListView { ...; SmoothScroll {} }
WheelHandler {
    id: smooth

    // The list: the Flickable it was put in (Qt puts it on the content item).
    readonly property Flickable view: parent instanceof Flickable ? parent : (parent && parent.parent instanceof Flickable ? parent.parent : null)
    // Pixels per wheel notch.
    property real notchPixels: 100

    property real goal: 0
    property bool easing: false
    // Fingers on the touchpad: followed closely; their speed is kept for the fling.
    property bool fingers: false
    property real speed: 0
    property real lastAt: 0

    readonly property real top: view ? view.originY - view.topMargin : 0
    readonly property real bottom: view ? Math.max(top, view.originY + view.contentHeight + view.bottomMargin - view.height) : 0

    target: null
    orientation: Qt.Vertical
    acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
    enabled: view !== null && view.interactive

    onWheel: event => {
        const list = view;
        // The fingers left the touchpad (that event moves nothing).
        if (event.phase === Qt.ScrollEnd && event.pixelDelta.y === 0 && event.angleDelta.y === 0) {
            if (fingers) {
                fingers = false;
                fling();
            }
            return;
        }
        const a = event.angleDelta.y;
        const pad = event.pixelDelta.y !== 0 && !(a !== 0 && a % 120 === 0);
        const d = pad ? event.pixelDelta.y : a / 120 * notchPixels;
        if (!easing)
            goal = list.contentY;
        // Nowhere to go that way: the page around it scrolls instead.
        if ((d > 0 && goal <= top + 0.5) || (d < 0 && goal >= bottom - 0.5)) {
            event.accepted = false;
            return;
        }
        list.cancelFlick();
        goal = Math.max(top, Math.min(bottom, goal - d));
        fingers = pad && event.phase !== Qt.ScrollEnd && event.phase !== Qt.ScrollMomentum;
        if (pad) {
            const now = Date.now();
            const dt = Math.max(1, now - lastAt);
            // Fingers' speed in px/s, smoothed; reset after a pause.
            speed = now - lastAt > 80 ? -d / dt * 1000 : speed * 0.6 + (-d / dt * 1000) * 0.4;
            lastAt = now;
            if (event.phase === Qt.ScrollEnd)
                fling();
            else if (fingers)
                lift.restart();
        }
        easing = true;
    }

    // The fingers left: keep going at their speed, slowing down as Chromium does.
    function fling() {
        if (Math.abs(speed) < 120)
            return;
        easing = false;
        view.flick(0, -speed);
        speed = 0;
    }

    // A touchpad that says nothing when the fingers leave (some do): treat a
    // short silence after finger movement as the lift.
    // (A handler holds no children: its timers are properties.)
    readonly property Timer lift: Timer {
        interval: 120
        onTriggered: if (smooth.fingers) { smooth.fingers = false; smooth.fling(); }
    }

    readonly property FrameAnimation frames: FrameAnimation {
        running: smooth.easing
        onTriggered: {
            const list = smooth.view;
            if (!list) { smooth.easing = false; return; }
            // Time constant: ~25 ms under the fingers (only the steps are
            // smoothed), ~50 ms for a wheel notch (~150 ms to settle).
            const tau = smooth.fingers ? 0.025 : 0.05;
            const k = 1 - Math.exp(-frameTime / tau);
            const left = smooth.goal - list.contentY;
            if (Math.abs(left) < 0.5) {
                list.contentY = smooth.goal;
                smooth.easing = smooth.fingers;
                return;
            }
            list.contentY += left * k;
        }
    }
}
