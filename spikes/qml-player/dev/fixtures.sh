#!/bin/sh
# Writes the synthetic test tracks to target/dev/fixtures and prints that path.
cd "$(dirname "$0")/.." || exit 1
out="$PWD/target/dev/fixtures"
mkdir -p "$out"

make_track() { # bpm note file seconds-before-the-drums
    [ -s "$out/$3" ] && return
    ffmpeg -v error -y -f lavfi -i "aevalsrc='gte(t,$4)*0.8*exp(-mod(t,60/$1)*28)*sin(2*PI*62*mod(t,60/$1))+0.16*sin(2*PI*$2*t)*(0.6+0.4*sin(2*PI*t*$1/240))':s=44100:d=100" \
        -ac 2 -c:a libopus -b:a 128k "$out/$3" || exit 1
}

make_track 120 220 a-120bpm.opus 0
make_track 124 277 b-124bpm-8s-intro.opus 8
make_track 96 330 c-96bpm.opus 0
echo "$out"
