#!/bin/sh
# One picture (or more) of the app on made-up data, headless and silent:
#   dev/shots.sh NAME WIDTHxHEIGHT [KEY=VALUE ...] [-- STEP ...]
# See dev/shots.py. Pictures go to target/dev/shots. KQ_BIN picks the binary;
# the QML is read from qml/, so a change to it needs no build.
cd "$(dirname "$0")/.." || exit 1
binary=${KQ_BIN:-$PWD/target/release/kinora-qml-spike}
name=${1:?usage: dev/shots.sh NAME WIDTHxHEIGHT [KEY=VALUE ...] [-- STEP ...]}
size=${2:?usage: dev/shots.sh NAME WIDTHxHEIGHT [KEY=VALUE ...] [-- STEP ...]}
shift 2
exec env -u WAYLAND_DISPLAY -u DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u XDG_CURRENT_DESKTOP -u SWAYSOCK -u KQ_ACCOUNT_CMD \
    dbus-run-session -- python3 -I dev/shots.py "$binary" "$PWD/target/dev/shots" "$name" "$size" "KQ_QML_DIR=$PWD/qml" "$@" \
    2>"$PWD/target/dev/shots-session.log"
