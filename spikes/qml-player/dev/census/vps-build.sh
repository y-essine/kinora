#!/bin/sh
# Laptop: copies the qml-player worktree to the VPS, builds the spike (release) and
# runs its tests there in the kinora-build container; brings back the binary + logs.
#   vps-build.sh [test-filter]
set -e
SRC=$HOME/Projects/kinora/.claude/worktrees/qml-player
OUT=${KBUILD_OUT:-$HOME/.local/share/kinora-kbuild/out}
mkdir -p "$OUT"
rsync -a --chmod=a+rwX --delete --exclude target/ --exclude .git/ --exclude node_modules/ "$SRC/" yessine@vps:kbuild/src/
ssh -o ServerAliveInterval=30 yessine@vps "mkdir -p kbuild/cargo kbuild/target && chmod 777 kbuild/cargo kbuild/target && (chmod -R a+rwX kbuild/src/spikes/qml-player/target 2>/dev/null; true) && docker run --rm --cpus 4 --memory 8g --cgroup-parent=orbs.slice --network orbs \
  --user 1000:1000 -e HOME=/home/b -e RUSTUP_HOME=/home/b/.rustup -e CARGO_HOME=/cache/cargo -e PATH=/home/b/.cargo/bin:/usr/lib/qt6/bin:/usr/bin \
  -e OPENSSL_INCLUDE_DIR=/usr/include/openssl-3 -e OPENSSL_LIB_DIR=/usr/lib/openssl-3 -e QSB=/usr/lib/qt6/bin/qsb -e QMAKE=/usr/bin/qmake6 -e RUSTFLAGS='-C link-arg=-fuse-ld=mold' -e CARGO_TARGET_DIR=/cache/target \
  -v \$HOME/kbuild/src:/src -v \$HOME/kbuild/cargo:/cache/cargo -v \$HOME/kbuild/target:/cache/target -w /src/spikes/qml-player kinora-build \
  sh -c 'cargo build --release > /cache/target/build.log 2>&1; grep -E -A14 \"^error\" /cache/target/build.log | head -150; tail -2 /cache/target/build.log; export KQ_NO_AUDIO=1 KQ_TEST_FIXTURES=\$(CARGO_TARGET_DIR= sh dev/fixtures.sh); timeout 900 cargo test --release --bin kinora-qml-spike -- --test-threads=4 ${1:-} > /cache/target/test.log 2>&1; grep -E -A14 \"^error\" /cache/target/test.log | head -150; grep -v \"^test .* ok\$\" /cache/target/test.log | grep -v \"^\s*Compiling\" | tail -150'" > "$OUT/log.txt" 2>&1 || echo "FAILED (see log)" >> "$OUT/log.txt"
scp -q yessine@vps:kbuild/target/release/kinora-qml-spike "$OUT/" 2>/dev/null || true
tail -60 "$OUT/log.txt"
