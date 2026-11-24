#!/bin/sh
# The real DJ, silently, in a headless compositor on a private D-Bus, driven
# through MPRIS: dev/e2e.sh YOUTUBE_ID_OR_LINK [BINARY]
# It streams real tracks, so it refuses to run on a metered connection.
cd "$(dirname "$0")/.." || exit 1
seed=${1:?usage: dev/e2e.sh YOUTUBE_ID_OR_LINK [BINARY]}
binary=${2:-$PWD/target/release/kinora-qml-spike}

device=$(ip route show default | awk '{print $5; exit}')
case "$(nmcli -g GENERAL.METERED device show "$device" 2>/dev/null)" in
    # (KQ_METERED=no: the user allowed it; the app then downloads too.)
    yes*) [ "$KQ_METERED" = no ] || { echo "refusing to stream on a metered connection (KQ_METERED=no to allow)" >&2; exit 2; } ;;
esac

PATH="$(cd ../../extras && pwd):$PATH"
export PATH
command=$(gsettings get io.github.y_essine.Kinora account-cookies-command 2>/dev/null | sed -e 's/^"//' -e 's/"$//')
account=
if [ -n "$command" ] && [ "$command" != "''" ]; then
    # Resolved here: the private bus below has no keyring.
    cookies=$(timeout 25 sh -c "$command" 2>/dev/null | tail -1)
    [ -s "$cookies" ] && account="printf %s '$cookies'"
fi

exec env -u WAYLAND_DISPLAY -u DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE -u XDG_CURRENT_DESKTOP -u KINORA_COOKIES \
    dbus-run-session -- python3 -I dev/e2e.py "$binary" "$seed" "$PWD/target/dev/e2e" "$account"
