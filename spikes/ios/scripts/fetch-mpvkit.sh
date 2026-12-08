#!/usr/bin/env bash
# MPVKit 1.0.0's prebuilt libmpv and the libraries it needs (iOS xcframeworks, ~115 MB) into
# $KINORA_IOS_DEPS/mpvkit (default ~/.local/share/kinora-ios/mpvkit). Its FFmpeg is not fetched:
# build-ffmpeg.sh builds one with every audio filter. Also fetches the FFmpeg source.
set -euo pipefail
ROOT=${KINORA_IOS_DEPS:-$HOME/.local/share/kinora-ios}
DEST=$ROOT/mpvkit
FFMPEG=${FFMPEG_VERSION:-8.1.4}
mkdir -p "$DEST" "$ROOT/src"
urls=(
  https://github.com/mpvkit/MPVKit/releases/download/1.0.0/Libmpv.xcframework.zip
  https://github.com/mpvkit/gnutls-build/releases/download/3.8.11/gmp.xcframework.zip
  https://github.com/mpvkit/gnutls-build/releases/download/3.8.11/gnutls.xcframework.zip
  https://github.com/mpvkit/gnutls-build/releases/download/3.8.11/hogweed.xcframework.zip
  https://github.com/mpvkit/gnutls-build/releases/download/3.8.11/nettle.xcframework.zip
  https://github.com/mpvkit/lcms2-build/releases/download/2.17.0/lcms2.xcframework.zip
  https://github.com/mpvkit/libass-build/releases/download/0.17.5/Libass.xcframework.zip
  https://github.com/mpvkit/libass-build/releases/download/0.17.5/Libfreetype.xcframework.zip
  https://github.com/mpvkit/libass-build/releases/download/0.17.5/Libfribidi.xcframework.zip
  https://github.com/mpvkit/libass-build/releases/download/0.17.5/Libharfbuzz.xcframework.zip
  https://github.com/mpvkit/libass-build/releases/download/0.17.5/Libunibreak.xcframework.zip
  https://github.com/mpvkit/libbluray-build/releases/download/1.4.0/Libbluray.xcframework.zip
  https://github.com/mpvkit/libdav1d-build/releases/download/1.5.3/Libdav1d.xcframework.zip
  https://github.com/mpvkit/libdovi-build/releases/download/3.3.2/Libdovi.xcframework.zip
  https://github.com/mpvkit/libplacebo-build/releases/download/7.360.1/Libplacebo.xcframework.zip
  https://github.com/mpvkit/libshaderc-build/releases/download/2025.5.0/Libshaderc_combined.xcframework.zip
  https://github.com/mpvkit/libsmbclient-build/releases/download/4.15.13-2512/Libsmbclient.xcframework.zip
  https://github.com/mpvkit/libuavs3d-build/releases/download/1.2.1-fix/Libuavs3d.xcframework.zip
  https://github.com/mpvkit/libuchardet-build/releases/download/0.0.8/Libuchardet.xcframework.zip
  https://github.com/mpvkit/moltenvk-build/releases/download/1.4.2/MoltenVK.xcframework.zip
  https://github.com/mpvkit/openssl-build/releases/download/3.3.5/Libcrypto.xcframework.zip
  https://github.com/mpvkit/openssl-build/releases/download/3.3.5/Libssl.xcframework.zip
)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
for url in "${urls[@]}"; do
  name=$(basename "$url" .zip)
  [ -d "$DEST/$name" ] && continue
  echo "fetching $name"
  curl -fsSL --retry 3 -o "$tmp/$name.zip" "$url"
  unzip -q -o "$tmp/$name.zip" -d "$DEST"
done
[ -f "$ROOT/src/ffmpeg-$FFMPEG.tar.xz" ] ||
  curl -fsSL --retry 3 -o "$ROOT/src/ffmpeg-$FFMPEG.tar.xz" "https://ffmpeg.org/releases/ffmpeg-$FFMPEG.tar.xz"
echo "mpvkit: $DEST"
