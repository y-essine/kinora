#!/bin/sh
# The detectors against the user's marks (bar 1, first drop, outro start:
# made by ear in the Decks view with B, F and O, kept in <cache>/marks):
#   dev/marks-eval.sh [CACHE]
# One line per marked track, then the share that agrees per field: bar 1 on
# the same beat of the bar, the drop and the outro within a bar of the mark.
# A track whose audio is in the cache is analysed again by this build, so a
# change to src/structure.rs shows at once; the others are compared with
# their kept analysis. Silent, and nothing in the cache is changed.
# CACHE defaults to the app's own (~/.cache/kinora-qml).
cd "$(dirname "$0")/.." || exit 1
[ -n "$1" ] && export KQ_CACHE="$1"
KQ_MARKS_EVAL=1 KQ_NO_AUDIO=1 exec cargo test --release -- marks_against_the_detectors --nocapture --test-threads=1
