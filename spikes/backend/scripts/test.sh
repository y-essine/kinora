#!/usr/bin/env bash
# Runs every test against a throwaway local Postgres (started here if none is up on $PGPORT).
set -euo pipefail
cd "$(dirname "$0")/.."
PGPORT=${PGPORT:-54329}
DIR=${KINORA_PG_DIR:-$HOME/.local/share/kinora-pg}
BIN=${PG_BIN:-$(ls -d /usr/lib/postgresql/*/bin 2>/dev/null | sort -V | tail -1 || true)}
[ -n "$BIN" ] || BIN=$(dirname "$(command -v pg_ctl 2>/dev/null || echo /nonexistent/x)")
up() { (exec 3<>"/dev/tcp/127.0.0.1/$PGPORT") 2>/dev/null; }
if ! up; then
  if [ -x "$BIN/pg_ctl" ]; then
    mkdir -p "$DIR"
    [ -f "$DIR/data/PG_VERSION" ] || "$BIN/initdb" -D "$DIR/data" -U kinora --auth=trust >/dev/null
    "$BIN/pg_ctl" -D "$DIR/data" -o "-p $PGPORT -k $DIR -c listen_addresses=127.0.0.1" -l "$DIR/log" -w start >/dev/null
  else
    # No Postgres installed (the laptop): a throwaway container (docker rm -f kinora-test-pg to drop it).
    docker start kinora-test-pg >/dev/null 2>&1 ||
      docker run -d --name kinora-test-pg -p "127.0.0.1:$PGPORT:5432" -e POSTGRES_USER=kinora \
        -e POSTGRES_HOST_AUTH_METHOD=trust postgres:17-bookworm >/dev/null
    for _ in $(seq 60); do docker exec kinora-test-pg pg_isready -q -U kinora 2>/dev/null && break; sleep 0.5; done
  fi
fi
export TEST_DATABASE_URL=postgres://kinora@127.0.0.1:$PGPORT/postgres
exec cargo test "$@"
