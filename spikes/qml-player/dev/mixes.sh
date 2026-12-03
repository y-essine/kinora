#!/bin/sh
# Every transition of a session, rendered through the real app (silently: a
# null sink of its own is recorded), one short file each, to listen to:
#   dev/mixes.sh FOLDER [BINARY]
# FOLDER holds <id>.webm files and an order.txt (one file a line). Each track
# is jumped to about 75 s before its end and recorded until the next one has
# taken over; files and a summary go to FOLDER/mixes. Match Beats and Start on
# the Beat are on, mixes of 8 bars. KQ_ENERGY=smooth|punchy (default smooth) sets
# where the mixes go; KQ_MIXES names the folder of the files (default mixes).
cd "$(dirname "$0")/.." || exit 1
folder=$(cd "${1:?usage: dev/mixes.sh FOLDER [BINARY]}" && pwd) || exit 1
binary=${2:-$PWD/target/release/kinora-qml-spike}
default=$(pactl get-default-sink)
module=$(pactl load-module module-null-sink sink_name=kq_mixes sink_properties=device.description=kq-mixes) || exit 1
trap 'pactl unload-module "$module"; [ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"' EXIT
[ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"
dbus-run-session -- env -u WAYLAND_DISPLAY -u DISPLAY -u KQ_NO_AUDIO python3 -I dev/mixes.py "$binary" "$folder" kq_mixes
