#!/bin/sh
# Starts the DJ: run.sh [VIDEO_OR_PLAYLIST_LINK]. With a link it starts playing.
cd "$(dirname "$0")" || exit 1
[ -x target/release/kinora-qml-spike ] || cargo build --release || exit 1

PATH="$(cd ../../extras && pwd):$PATH"
KQ_ACCOUNT_CMD=$(gsettings get io.github.y_essine.Kinora account-cookies-command 2>/dev/null | sed -e 's/^"//' -e 's/"$//')
[ "$KQ_ACCOUNT_CMD" = "''" ] && KQ_ACCOUNT_CMD=
export PATH KQ_ACCOUNT_CMD QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES="qml=true"
[ -n "$1" ] && export KQ_DJ_SEED="$1"
exec ./target/release/kinora-qml-spike
