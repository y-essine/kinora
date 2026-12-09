#!/usr/bin/env bash
# Runs every test against a throwaway local Postgres (started here if none is up on $PGPORT).
set -euo pipefail
cd "$(dirname "$0")/.."
PGPORT=${PGPORT:-54329}
DIR=${KINORA_PG_DIR:-$HOME/.local/share/kinora-pg}
BIN=${PG_BIN:-$(ls -d /usr/lib/postgresql/*/bin 2>/dev/null | sort -V | tail -1)}
if ! "$BIN/pg_isready" -q -h 127.0.0.1 -p "$PGPORT"; then
  mkdir -p "$DIR"
  [ -f "$DIR/data/PG_VERSION" ] || "$BIN/initdb" -D "$DIR/data" -U kinora --auth=trust >/dev/null
  "$BIN/pg_ctl" -D "$DIR/data" -o "-p $PGPORT -k $DIR -c listen_addresses=127.0.0.1" -l "$DIR/log" -w start >/dev/null
fi
export TEST_DATABASE_URL=postgres://kinora@127.0.0.1:$PGPORT/postgres
exec cargo test "$@"
