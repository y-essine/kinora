#!/usr/bin/env bash
# Sign and install a build on the USB-connected iPhone.
#   scripts/ios-install.sh                 # Debug, as the separate "Kinora Dev" app, pointed at Metro here
#   scripts/ios-install.sh 10.0.0.5        # the same, with Metro's host given
#   CONFIG=Release scripts/ios-install.sh  # Release (JS inside), as the real "Kinora"
# Dev runs never replace the real app: Debug goes in as dev.yessine.kinora.dev, with data of its own.
# Metro must run on $PORT for Debug:  npx expo start --lan --port 8091
set -euo pipefail
cd "$(dirname "$0")/.."

PORT=${PORT:-8091}
CONFIG=${CONFIG:-Debug}
APP=${APP:-ios/build/Build/Products/$CONFIG-iphoneos/Kinora.app}
XTOOL=${XTOOL:-$HOME/.local/bin/xtool}

[ -d "$APP" ] || { echo "No build at $APP; build first (spikes/ios/README.md)"; exit 1; }

# Debug builds go in as their own app, next to the real one.
VARIANT=${VARIANT:-$([ "$CONFIG" = Release ] && echo main || echo dev)}
if [ "$VARIANT" = dev ]; then
  DEV=ios/build/dev/Kinora.app
  rm -rf "$DEV" && mkdir -p "$(dirname "$DEV")" && cp -a "$APP" "$DEV"
  rm -rf "$DEV/_CodeSignature" "$DEV/embedded.mobileprovision"
  python3 - "$DEV/Info.plist" <<'PY'
import plistlib, sys
path = sys.argv[1]
with open(path, 'rb') as f:
    info = plistlib.load(f)
info['CFBundleIdentifier'] = 'dev.yessine.kinora.dev'
info['CFBundleDisplayName'] = 'Kinora Dev'
info['CFBundleName'] = 'Kinora Dev'
with open(path, 'wb') as f:
    plistlib.dump(info, f, fmt=plistlib.FMT_BINARY)
PY
  APP=$DEV
  echo "Installing as Kinora Dev (dev.yessine.kinora.dev)"
fi

# The iPhone's hotspot/USB tether is always 172.20.10.0/28; prefer it, else the default-route address.
HOST=${1:-$(ip -4 -o addr show | awk '{print $4}' | cut -d/ -f1 | grep -m1 '^172\.20\.10\.' || true)}
HOST=${HOST:-$(ip -4 route get 1.1.1.1 | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')}
echo "$HOST:$PORT" > "$APP/ip.txt"
if [ "$CONFIG" != Release ]; then
  echo "Metro address baked into the app: $HOST:$PORT"
  curl -s -m 2 "http://$HOST:$PORT/status" | grep -q running ||
    echo "WARNING: Metro is not answering on $HOST:$PORT (npx expo start --lan --port $PORT)"
fi

# Which native build goes on the phone ("runtime"): scripts/kinora-publish makes over-the-air JS updates for
# exactly that one, and reads the last `main` line of this file to know it.
record_install() {
  local runtime dir=${XDG_CONFIG_HOME:-$HOME/.config}/kinora
  runtime=$(node scripts/ota/runtime.mjs "$APP" 2>/dev/null) || return 0
  mkdir -p "$dir"
  printf '%s\t%s\t%s\t%s\n' "$runtime" "$VARIANT" "$(date '+%Y-%m-%d %H:%M')" "$(git rev-parse --short HEAD 2>/dev/null || true)" >> "$dir/ota-installs.tsv"
  echo "Native build (runtime) $runtime"
}

for i in 1 2 3 4; do
  if "$XTOOL" install "$APP" 2>&1 | tr '\r' '\n' | grep -vE '^\s*$|%' | tee /dev/stderr | grep -q 'Successfully installed'; then
    record_install
    exit 0
  fi
  echo "Install attempt $i failed; retrying…"
done
exit 1
