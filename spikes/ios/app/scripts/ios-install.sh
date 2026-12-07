#!/usr/bin/env bash
# Sign and install the Debug build on the USB-connected iPhone, pointed at Metro on this machine.
#   scripts/ios-install.sh            # auto-detect the laptop's IP on the iPhone's network
#   scripts/ios-install.sh 10.0.0.5   # or give the host explicitly
# Metro must run on $PORT:  npx expo start --lan --port 8091
set -euo pipefail
cd "$(dirname "$0")/.."

PORT=${PORT:-8091}
CONFIG=${CONFIG:-Debug}
APP=ios/build/xcbuild/Build/Products/$CONFIG-iphoneos/Kinora.app
XTOOL=${XTOOL:-$HOME/.local/bin/xtool}

[ -d "$APP" ] || { echo "No build at $APP; build first (spikes/ios/README.md)"; exit 1; }

# The iPhone's hotspot/USB tether is always 172.20.10.0/28; prefer it, else the default-route address.
HOST=${1:-$(ip -4 -o addr show | awk '{print $4}' | cut -d/ -f1 | grep -m1 '^172\.20\.10\.' || true)}
HOST=${HOST:-$(ip -4 route get 1.1.1.1 | awk '{for(i=1;i<=NF;i++) if($i=="src"){print $(i+1); exit}}')}
echo "$HOST:$PORT" > "$APP/ip.txt"
echo "Metro address baked into the app: $HOST:$PORT"

curl -s -m 2 "http://$HOST:$PORT/status" | grep -q running ||
  echo "WARNING: Metro is not answering on $HOST:$PORT (npx expo start --lan --port $PORT)"

for i in 1 2 3 4; do
  if "$XTOOL" install "$APP" 2>&1 | tr '\r' '\n' | grep -vE '^\s*$|%' | tee /dev/stderr | grep -q 'Successfully installed'; then
    exit 0
  fi
  echo "Install attempt $i failed; retrying…"
done
exit 1
