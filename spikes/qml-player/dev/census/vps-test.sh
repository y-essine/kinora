#!/bin/sh
# Laptop: sync the worktree and run some tests on the VPS with output shown.
#   vps-test.sh "<cargo test args after -->" [ENV=VALUE ...]
set -e
SRC=$HOME/Projects/kinora/.claude/worktrees/qml-player
ARGS="$1"; shift
ENVS=""; for e in "$@"; do ENVS="$ENVS -e $e"; done
rsync -a --chmod=a+rwX --delete --exclude target/ --exclude .git/ --exclude node_modules/ "$SRC/" yessine@vps:kbuild/src/
ssh -o ServerAliveInterval=30 yessine@vps "chmod -R a+rwX kbuild/src/spikes/qml-player/target 2>/dev/null; docker run --rm --cpus 4 --memory 8g --cgroup-parent=orbs.slice --network orbs \
  --user 1000:1000 -e HOME=/home/b -e RUSTUP_HOME=/home/b/.rustup -e CARGO_HOME=/cache/cargo -e PATH=/home/b/.cargo/bin:/usr/lib/qt6/bin:/usr/bin \
  -e OPENSSL_INCLUDE_DIR=/usr/include/openssl-3 -e OPENSSL_LIB_DIR=/usr/lib/openssl-3 -e QSB=/usr/lib/qt6/bin/qsb -e QMAKE=/usr/bin/qmake6 -e RUSTFLAGS='-C link-arg=-fuse-ld=mold' -e CARGO_TARGET_DIR=/cache/target $ENVS \
  -v \$HOME/kbuild/src:/src -v \$HOME/kbuild/cargo:/cache/cargo -v \$HOME/kbuild/target:/cache/target -v \$HOME/kbuild/songs:/songs:ro -w /src/spikes/qml-player kinora-build \
  sh -c 'export KQ_NO_AUDIO=1 KQ_TEST_FIXTURES=\$(CARGO_TARGET_DIR= sh dev/fixtures.sh); timeout 900 cargo test --release --bin kinora-qml-spike -- $ARGS 2>&1 | grep -v \"^\s*Compiling\"'"
