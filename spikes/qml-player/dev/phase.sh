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
# KQ_PHASE_INTRO=1: B has a five-bar intro (its clicks only, quieter) before
# its kick comes in, so the mix plays four bars of it twice (a loop).
intro=${KQ_PHASE_INTRO:-0}
out="$PWD/target/dev/measure"
[ "$intro" = 1 ] && out="$PWD/target/dev/measure-intro"
mkdir -p "$out/tracks"

click_track() { # bpm click-hz first-beat file [kick-from]
    [ -s "$out/tracks/$4" ] && return
    kick_from=${5:-0}
    ffmpeg -v error -y -f lavfi -i "aevalsrc='gte(t,$3)*(if(eq(mod(floor((t-$3)*$1/60),4),0),1,0.55))*(gte(t,$kick_from)*0.8*exp(-mod(t-$3,60/$1)*28)*sin(2*PI*62*mod(t-$3,60/$1))+if(gte(t,$kick_from),0.5,0.25)*exp(-mod(t-$3,60/$1)*500)*sin(2*PI*$2*mod(t-$3,60/$1)))':s=44100:d=100" \
        -ac 2 -c:a libopus -b:a 160k "$out/tracks/$4" || exit 1
}
click_track 120 1000 0 a-120bpm.opus
if [ "$intro" = 1 ]; then
    click_track 124 3500 0.3 b-124bpm-8s-intro.opus "$(echo "0.3 + 5 * 4 * 60 / 124 - 0.01" | bc -l)"
else
    click_track 124 3500 0.3 b-124bpm-8s-intro.opus
fi
cp -n "$out/tracks/a-120bpm.opus" "$out/tracks/c-96bpm.opus"

default=$(pactl get-default-sink)
module=$(pactl load-module module-null-sink sink_name=kq_phase sink_properties=device.description=kq-phase) || exit 1
trap 'pactl unload-module "$module"; [ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"' EXIT
[ "$(pactl get-default-sink)" = "$default" ] || pactl set-default-sink "$default"

dbus-run-session -- env -u WAYLAND_DISPLAY -u DISPLAY -u KQ_NO_AUDIO "$python" -I dev/phase.py "$binary" "$out" kq_phase
