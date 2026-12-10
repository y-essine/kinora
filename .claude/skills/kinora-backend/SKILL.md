---
name: kinora-backend
description: Work on kinora-server (Rust axum + Postgres in spikes/backend, live at https://kinora-api.yessine.xyz on the user's VPS k3s) - tests, deploy, logs, psql, request timing, and the guest.mjs tool that joins or hosts live sessions from the terminal (chat, reactions, fake host playback for sync tests). Use for any backend change, account/session/sync bug, or to test the Session tab against a fake second person.
---

# kinora-server

Code: `spikes/backend` on branch `spike/ios` (worktree `~/Projects/kinora/.claude/worktrees/ios`).
README there. Commits without AI attribution (see kinora-ios).

## Test

`cd spikes/backend && scripts/test.sh` — uses a local Postgres, or a Docker container
`kinora-test-pg` on :54329 when there is none. Integration tests are `tests/api.rs`.

## Deploy (the user approved deploys of this server; still say when you do)

`~/vps/bin/kinora` (in the user's ~/vps repo, k8s manifest `~/vps/k8s/kinora/kinora.yaml`):

| Command | What |
|---|---|
| `bin/kinora deploy [REPO]` | build the image locally (docker, cached), import into k3s, roll out |
| `bin/kinora check` | `/health` through Cloudflare: db, live rooms |
| `bin/kinora logs` | server logs; `kinora::timing` lines give route + ms, warn over 300 ms |
| `bin/kinora psql` | SQL shell (pipe a query in: `echo "select …" \| bin/kinora psql`) |
| `bin/kinora codes` / `status` / `secrets` | login codes log, pods, the `kinora-env` secret |

Every response carries `Server-Timing: app;dur=<ms>`; the app's `kdev perf` shows it next to the
client time (network vs server). Cloudflare Access app "kinora (public)" is set to Bypass; Cloudflare
closes idle WebSockets after 100 s (the app pings every 10 s).

## Accounts and sessions

- Accounts are a unique name (2-24 chars, letters, digits, `_` `.`); a second device joins with a
  6-character pairing code (`/v1/auth/pair`, `/pair/claim`). No email.
- Session codes use `ABCDEFGHJKLMNPQRSTUVWXYZ23456789` (digits included).
- Live sessions: WebSocket, messages hello/event/ping → welcome/event/presence/pong/closed, plus the
  ephemeral `state` (host playback for listen-together; relayed, newest kept for late joiners, never stored).

## App updates (src/ota.rs)

`/v1/app/update`, `/v1/app/updates`, `/v1/app/blobs/{sha256}`: signed JS updates for the iOS app, stored in
Postgres (`ota_updates`, `ota_files`, `ota_blobs`). No token: uploads must be signed with the key whose public
half is `KINORA_OTA_PUBKEY` (ConfigMap in `~/vps/k8s/kinora/kinora.yaml`). Published from the laptop with
`spikes/ios/scripts/kinora-publish` (see the kinora-ios skill); rows are never deleted.

## A fake second person: scripts/guest.mjs

- Join the user's room: `node scripts/guest.mjs CODE --chatty --as NAME` (chat + reactions every 4 s).
  Names are global and unique: `alice` is taken; pick a fresh one.
- Fake host for sync: `node scripts/guest.mjs --create listen --host-playing VIDEOID [--duration S]`,
  then type `pause | play | seek 90 | track VIDEOID | quit`.
- Follow and print drift: `node scripts/guest.mjs CODE --follow --as bob`.
- `--base http://127.0.0.1:PORT` targets a local server. Tokens are cached in `~/.cache/kdev/guest-NAME.json`.

## Social (docs/social.md) and a fake friend: scripts/social.mjs

Profiles are private by default; follows of private profiles are requests; messages from non-followers
are message requests; blocks hide both ways. Contract in `docs/social.md` (single source for app and server).

- Fake friend that stays connected and prints socket events, commands on stdin:
  `node scripts/social.mjs --as mira --auto-accept --echo "public on" "follow yessine"`
  then `msg yessine hi`, `track yessine VIDEOID Title - Artist`, `now VIDEOID Title - Artist`, `like …`,
  `playlist NAME VIDEOID…`, `requests`, `accept all`, `block NAME`… (`--exit` runs and leaves).
- The account it creates is real on prod (shows in search/suggestions when public): use a name that
  reads as a test account and delete it after (`delete from users where name = '…'` via bin/kinora psql).
