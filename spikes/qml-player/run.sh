#!/bin/sh
# Starts the spike: run.sh [VIDEO_A [VIDEO_B]] (YouTube links or IDs).
cd "$(dirname "$0")" || exit 1
[ -x target/release/kinora-qml-spike ] || cargo build --release || exit 1

PATH="$(cd ../../extras && pwd):$PATH"
KQ_ACCOUNT_CMD=$(gsettings get io.github.y_essine.Kinora account-cookies-command 2>/dev/null | sed -e 's/^"//' -e 's/"$//')
[ "$KQ_ACCOUNT_CMD" = "''" ] && KQ_ACCOUNT_CMD=
export PATH KQ_ACCOUNT_CMD QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES="qml=true"
[ -n "$1" ] && export KQ_A="$1"
[ -n "$2" ] && export KQ_B="$2"
exec ./target/release/kinora-qml-spike
