#!/usr/bin/env bash
# The Rust core (spikes/ios/core) for the iPhone, and every static library the app links, in one folder:
# $KINORA_IOS_DEPS/lib (default ~/.local/share/kinora-ios/lib). Needs build-ffmpeg.sh's output and
# MPVKit's iPhone slices in $KINORA_IOS_DEPS/mpvkit (scripts/fetch-mpvkit.sh). On a Mac: Xcode, rustup's
# aarch64-apple-ios target and Homebrew's llvm (for llvm-objcopy); on Linux: omarchy-apple-dev.
set -euo pipefail
ROOT=${KINORA_IOS_DEPS:-$HOME/.local/share/kinora-ios}
OAD=${OAD:-$HOME/Projects/omarchy-apple-dev}
HERE=$(cd "$(dirname "$0")/.." && pwd)
LIB=$ROOT/lib
PROFILE=${PROFILE:-release}
mkdir -p "$LIB"
if [ "$(uname)" = Darwin ]; then
  LIPO=lipo
  OBJCOPY=$(command -v llvm-objcopy || echo "$(brew --prefix llvm 2>/dev/null)/bin/llvm-objcopy")
  [ -x "$OBJCOPY" ] || { echo "llvm-objcopy not found: brew install llvm"; exit 1; }
else
  LIPO=llvm-lipo OBJCOPY=llvm-objcopy
fi

# MPVKit: one-arch universal archives named like the framework; plain lib*.a here. Its own FFmpeg is
# left out (it lacks most audio filters): build-ffmpeg.sh's is used.
for fw in "$ROOT"/mpvkit/*.xcframework; do
  n=$(basename "$fw" .xcframework)
  case $n in Libav*|Libsw*) continue ;; esac
  bin=$(ls "$fw"/ios-arm64/*.framework/"$n" 2>/dev/null || ls "$fw"/ios-arm64/*.a | head -1)
  out=$(echo "$n" | sed -E 's/^Lib//' | awk '{ print tolower(substr($0, 1, 1)) substr($0, 2) }')
  $LIPO -thin arm64 "$bin" -output "$LIB/lib$out.a" 2>/dev/null || cp "$bin" "$LIB/lib$out.a"
done
# libdovi is Rust too: its rust_eh_personality would clash with the core's.
"$OBJCOPY" --localize-symbol=_rust_eh_personality "$LIB/libdovi.a"
cp "$ROOT"/ffmpeg/lib/*.a "$LIB/"

cd "$HERE/core"
[ "$(uname)" = Darwin ] || . "$OAD/rust/ios-env.sh" >/dev/null
export IPHONEOS_DEPLOYMENT_TARGET=${IPHONEOS_DEPLOYMENT_TARGET:-17.0}
flag=--release; [ "$PROFILE" = release ] || flag=
cargo build $flag --target aarch64-apple-ios
cp "target/aarch64-apple-ios/$PROFILE/libkinora_ios_core.a" "$LIB/"
echo "libs: $LIB"
