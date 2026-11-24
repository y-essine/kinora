#!/bin/sh
# How tightly a real mix holds two tracks' beats and bars together, silently:
# dev/phase.sh PYTHON [BINARY]
# PYTHON has numpy, scipy and soundfile. Two click tracks (A: 1 kHz at 120
# BPM, B: 3.5 kHz at 124 BPM, bar starts louder) play through the real app
# into a null sink of their own, which is recorded and measured. The default
# output is never touched; the sink is removed afterwards.
cd "$(dirname "$0")/.." || exit 1
python=${1:?usage: dev/phase.sh PYTHON [BINARY]}
binary=${2:-$PWD/target/release/kinora-qml-spike}
out="$PWD/target/dev/measure"
mkdir -p "$out/tracks"

click_track() { # bpm click-hz first-beat file
    [ -s "$out/tracks/$4" ] && return
    ffmpeg -v error -y -f lavfi -i "aevalsrc='gte(t,$3)*(if(eq(mod(floor((t-$3)*$1/60),4),0),1,0.55))*(0.8*exp(-mod(t-$3,60/$1)*28)*sin(2*PI*62*mod(t-$3,60/$1))+0.5*exp(-mod(t-$3,60/$1)*500)*sin(2*PI*$2*mod(t-$3,60/$1)))':s=44100:d=100" \
        -ac 2 -c:a libopus -b:a 160k "$out/tracks/$4" || exit 1
}
click_track 120 1000 0 a-120bpm.opus
click_track 124 3500 0.3 b-124bpm-8s-intro.opus
cp -n "$out/tracks/a-120bpm.opus" "$out/tracks/c-96bpm.opus"

default=$(pactl get-default-sink)
module=$(pactl load-module module-null-sink sink_name=kq_phase sink_properties=device.description=kq-phase) || exit 1
trap 'pactl unload-module "$module"; [ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"' EXIT
[ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"

dbus-run-session -- env -u WAYLAND_DISPLAY -u DISPLAY -u KQ_NO_AUDIO "$python" -I dev/phase.py "$binary" "$out" kq_phase
