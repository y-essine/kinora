#!/bin/sh
# Kinora Connect, live against the real server but on a throwaway account:
# the real engine (silent, on the synthetic tracks: not a word to YouTube) in
# a headless compositor on a private D-Bus, beside the backend's pretend
# device (`device.mjs`, see DEVICE below). The app is paired through its own
# Settings sheet, then every way of the two devices is tried: see dev/connect.py.
#   dev/connect.sh [BINARY]        (KQ_QML_DIR=qml to read the QML from disk)
# Pictures and logs go to target/dev/connect. The test account is deleted at
# the end when ~/vps/bin/kinora is there (else: see the last lines printed).
cd "$(dirname "$0")/.." || exit 1
binary=${1:-${KQ_BIN:-$PWD/target/release/kinora-qml-spike}}
DEVICE=${KQ_DEVICE_MJS:-$PWD/../../../ios/spikes/backend/scripts/device.mjs}
[ -f "$DEVICE" ] || { echo "no pretend device at $DEVICE (set KQ_DEVICE_MJS)" >&2; exit 2; }
fixtures=$(dev/fixtures.sh) || exit 1
exec env -u WAYLAND_DISPLAY -u DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u XDG_CURRENT_DESKTOP -u SWAYSOCK -u KQ_ACCOUNT_CMD \
    dbus-run-session -- python3 -I dev/connect.py "$binary" "$fixtures" "$PWD/target/dev/connect" "$DEVICE" "$@"
