#!/bin/sh
# The Decks view on the real engine and the synthetic tracks, silently, in a
# headless compositor on a private D-Bus, with screenshots before, during and
# after a mix in target/dev/shots:
#   dev/decks.sh NAME WIDTHxHEIGHT FILE,FILE[,...] match,entry,fade=12 [FLAG...]
# Flags: metered (as on a phone's hotspot), closed (the view stays shut),
# cost (print the CPU), toggle (press D twice), short (no mix), fresh (no cache),
# marks (mark bar 1, the drop and the outro with the keys: see src/marks.rs).
cd "$(dirname "$0")/.." || exit 1
name=${1:?usage: dev/decks.sh NAME WIDTHxHEIGHT FILES SETTINGS [FLAG...]}
size=${2:-1280x800}
order=${3:-a-120bpm.opus,b-124bpm-8s-intro.opus,c-96bpm.opus}
settings=${4:-match,entry,fade=12}
[ $# -ge 4 ] && shift 4 || shift $#
binary=${KQ_BINARY:-$PWD/target/release/kinora-qml-spike}
fixtures=$(dev/fixtures.sh) || exit 1

exec env -u WAYLAND_DISPLAY -u DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u XDG_CURRENT_DESKTOP \
    dbus-run-session -- python3 -I dev/decks.py "$binary" "$fixtures" "$PWD/target/dev" "$name" "$size" "$order" "$settings" "$@"
