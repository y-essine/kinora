#!/usr/bin/env bash
# FFmpeg 8.1 for the iPhone (arm64 device), built on Linux with the Darwin SDK from omarchy-apple-dev.
# MPVKit's own FFmpeg leaves out most audio filters (acrossover, aecho, aloop, asplit, highpass,
# lowshelf...) that Kinora's mixes are made of; its libmpv links against this one instead.
# Output: $OUT/lib/*.a and $OUT/include.
set -euo pipefail
VER=${FFMPEG_VERSION:-8.1.4}
ROOT=${KINORA_IOS_DEPS:-$HOME/.local/share/kinora-ios}
OUT=$ROOT/ffmpeg
SRC=$ROOT/src/ffmpeg-$VER
OAD=${OAD:-$HOME/Projects/omarchy-apple-dev}
. "$OAD/rust/ios-sdk.sh"
ios_sdk_paths device
SSL=$ROOT/mpvkit
[ -d "$SRC" ] || tar xJf "$ROOT/src/ffmpeg-$VER.tar.xz" -C "$ROOT/src"
# MPVKit's OpenSSL frameworks hold one-arch universal archives named Libssl / Libcrypto: give the linker
# plain arm64 lib*.a files.
SSL_LIB=$ROOT/build/ssl-lib
mkdir -p "$SSL_LIB"
llvm-lipo -thin arm64 "$SSL/Libssl.xcframework/ios-arm64/Libssl.framework/Libssl" -output "$SSL_LIB/libssl.a"
llvm-lipo -thin arm64 "$SSL/Libcrypto.xcframework/ios-arm64/Libcrypto.framework/Libcrypto" -output "$SSL_LIB/libcrypto.a"
CC="$OAD/rust/aarch64-apple-ios-cc"
mkdir -p "$ROOT/build/ffmpeg" && cd "$ROOT/build/ffmpeg"
"$SRC/configure" \
  --prefix="$OUT" --enable-cross-compile --target-os=darwin --arch=aarch64 \
  --cc="$CC" --cxx="$CC" --ld="$CC" --ar="$(command -v llvm-ar)" --ranlib="$(command -v llvm-ranlib)" \
  --nm="$(command -v llvm-nm)" --strip="$(command -v llvm-strip)" --host-cc=cc \
  --sysroot="$IOS_SDK" \
  --extra-cflags="-I$SSL/Libssl.xcframework/ios-arm64/Libssl.framework/Headers -I$SSL/Libcrypto.xcframework/ios-arm64/Libcrypto.framework/Headers" \
  --extra-ldflags="-L$SSL_LIB" \
  --enable-static --disable-shared --enable-pic --disable-programs --disable-doc --disable-debug \
  --disable-autodetect --enable-audiotoolbox --enable-videotoolbox --enable-zlib --enable-bzlib --enable-iconv \
  --enable-openssl --enable-network \
  --disable-indevs --disable-outdevs --disable-encoders --enable-encoder=pcm_s16le,pcm_f32le,pcm_s16be \
  --disable-muxers --enable-muxer=wav,pcm_s16le,pcm_f32le,null \
  --disable-decoders --enable-decoder='opus,libopus,vorbis,aac,aac_latm,aac_fixed,mp3,mp3float,flac,alac,pcm_*,wavpack,h264,hevc,vp9,av1,mjpeg,png' \
  --disable-demuxers --enable-demuxer='matroska,webm_dash_manifest,mov,ogg,mp3,aac,flac,wav,hls,dash,pcm_*,concat,image2,mjpeg,png_pipe,data,lavfi' \
  --disable-parsers --enable-parser='opus,vorbis,aac,aac_latm,mpegaudio,flac,h264,hevc,vp9,av1' \
  --disable-protocols --enable-protocol='file,http,https,tls,tcp,udp,crypto,hls,pipe,fd,data,subfile,cache,async,httpproxy' \
  --disable-bsfs --enable-bsf='aac_adtstoasc,h264_mp4toannexb,hevc_mp4toannexb,vp9_superframe,null,extract_extradata' \
  --disable-filters --enable-filter="$(grep -oE 'ff_(af|asrc|asink)_[a-z0-9_]+' "$SRC/libavfilter/allfilters.c" | sed -E 's/^ff_(af|asrc|asink)_//' | sort -u | tr '\n' ',')anull,abuffer,abuffersink,amovie,aevalsrc,anoisesrc,sine,anullsrc,buffer,buffersink,format,null,scale,setpts,setsar,fps,hflip,vflip,transpose,crop,pad,overlay,copy,split,trim" \
  > configure.log 2>&1 || { tail -30 configure.log; tail -40 ffbuild/config.log; exit 1; }
make -j"$(nproc)" >make.log 2>&1 || { grep -m20 -B2 -A6 "error" make.log; exit 1; }
make install >/dev/null
echo "ffmpeg: $OUT"
