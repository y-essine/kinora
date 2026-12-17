#!/bin/sh
# Runs Watch mode on the made-up videos of dev/watch-fixtures.sh: nothing is
# asked of YouTube, nothing sounds, and the app has its own config, cache
# and MPRIS name, so a Kinora that is running is left alone.
#   dev/watch.sh [SCENE] [KEY=VALUE...]
# SCENE is a list of steps for WatchView (KQ_WATCH_SCENE), e.g.
#   dev/watch.sh "play:demo-00-a,wait:3,seek:95,controls"
# KEY=VALUE pairs go into the app's environment (KQ_WATCH_DEMO_ANON=1,
# KQ_METERED=yes, KQ_ONLINE=no, KQ_OFFLINE_SLOW=400 to look at a download);
# KQ_START=music starts in Music mode. KQ_BIN picks the binary; KQ_FRESH=1
# forgets what was watched and what was saved offline.
# The QML is read from qml/ and reloaded when a file is saved (KQ_LIVE): edit,
# then look again; no build, no restart (Watch mode's screens; Main.qml needs one).
# To look at it without it showing: cc-win run --hidden -- sh dev/watch.sh ...
cd "$(dirname "$0")/.." || exit 1
binary=${KQ_BIN:-$PWD/target/release/kinora-qml-spike}
fixtures=$(sh dev/watch-fixtures.sh) || exit 1
home=$PWD/target/dev/watch-home
[ -n "$KQ_FRESH" ] && rm -rf "$home"
mkdir -p "$home/config/kinora-qml" "$home/cache" "$home/data" "$home/state" "$home/tmp" "$home/pictures"
scene=$1
[ $# -gt 0 ] && shift
start=watch
for pair in "$@"; do
    case $pair in KQ_START=*) start=${pair#KQ_START=} ;; esac
done
# (KQ_INHIBIT=1 in the environment lets it keep the screen awake, to test that.)
awake=KQ_NO_INHIBIT=1
[ -n "$KQ_INHIBIT" ] && awake=KQ_INHIBIT=1
# (KQ_WATCH_INI="dearrow=true hideShorts=false" sets what Settings › Watch keeps, a space apart.)
{
    printf '[window]\nmode=%s\n' "$start"
    [ -n "$KQ_WATCH_INI" ] && printf '\n[watch]\n' && printf '%s\n' $KQ_WATCH_INI
} > "$home/config/kinora-qml/window.ini"
exec env -u KQ_ACCOUNT_CMD -u KQ_DJ_SEED \
    XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache" XDG_DATA_HOME="$home/data" XDG_STATE_HOME="$home/state" TMPDIR="$home/tmp" \
    KQ_CACHE="$home/cache/kinora" KQ_WATCH_DEMO="$fixtures" KQ_DJ_DEMO= KQ_LIB_DEMO= KQ_NO_AUDIO=1 $awake KQ_NO_GSETTINGS=1 \
    KQ_PICTURES="$home/pictures" KQ_OFFLINE_PACE=fast KQ_METERED=no KQ_ONLINE=yes KQ_MPRIS_NAME=org.mpris.MediaPlayer2.kqwatchdev KQ_QML_DIR="$PWD/qml" KQ_LIVE=1 KQ_WATCH_SCENE="$scene" QT_NO_XDG_DESKTOP_PORTAL=1 \
    QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES="qml=true" "$@" "$binary"
