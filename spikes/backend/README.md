# kinora-server

Kinora's backend: accounts, library sync between devices, a shared track-analysis cache, and live
sessions (remote control, party, listen together). One Rust binary (axum + tokio) over one Postgres.

- `scripts/test.sh`: every test, against a throwaway local Postgres it starts if needed.
- `cargo run` with the variables in `deploy/.env.example` (plus `DATABASE_URL`) serves on `KINORA_BIND`
  (default `0.0.0.0:8080`). It runs the migrations itself at start.
- Deployed at https://kinora-api.yessine.xyz (k3s on the VPS: `~/vps/k8s/kinora`, `~/vps/bin/kinora deploy|codes|logs|check`).
  `deploy/` also has a standalone compose file with Postgres and Caddy (TLS) for any other server.
- `scripts/guest.mjs CODE [--chatty]` / `--create party`: a pretend second phone, to try sessions with one real phone.
- `scripts/social.mjs --as NAME`: a pretend friend (follows, messages, what they play), to try the social side with one real phone.

## Accounts

No passwords: an email gets a 6-digit code, and the code gets tokens.

| | |
|---|---|
| `POST /v1/auth/code {email}` | Mails a code (10 minutes, 5 tries, 5 codes per hour per email). 204. |
| `POST /v1/auth/verify {email, code, device?}` | `{access, refresh, expires_in, user}`. Creates the account the first time. |
| `POST /v1/auth/refresh {refresh}` | A new pair. Every refresh token works once; a reused one revokes its whole family (stolen token). |
| `POST /v1/auth/logout {refresh}` | Revokes that device's family. |
| `GET /v1/me` | The user. |
| `PATCH /v1/me {name}` | The name other people see in sessions (1 to 40 characters). |

`access` is a 15-minute HS256 JWT, sent as `Authorization: Bearer`, checked without the database.
`refresh` is opaque, kept hashed, valid 60 days. Codes are kept hashed with a server pepper.
YouTube cookies never reach this server: they stay on the device.

Mail: `mail::Mailer`. Until an SMTP or API mailer is plugged in, `KINORA_LOG_CODES=1` writes codes to the log.

## Library sync

Documents `(kind, key) -> JSON`, kinds `like`, `playlist`, `history`, `setting`, `source`.

| | |
|---|---|
| `GET /v1/library?since=<cursor>&limit=500` | `{changes, cursor, more}`: every change after `cursor`, in order, tombstones included. |
| `PUT /v1/library/{kind}/{key} {body, if_version?}` | Writes. With `if_version`, a stale write gets 409 with `current` to merge. |
| `DELETE /v1/library/{kind}/{key}?if_version=` | Tombstone. |
| `POST /v1/library/batch {writes: [{kind, key, body|null, if_version?}]}` | Up to 500; `{written, conflicts}`. |

A device keeps its last `cursor`, pulls on start and on resume, and pushes its writes as they happen.

## Shared analysis

Beat grid, structure, loudness and key per YouTube video, under the analysis version that made them.
The first device to analyse a song uploads it, and every other one downloads it instead of decoding.

| | |
|---|---|
| `GET /v1/analysis/{video}?version=` | The analysis, or 404. |
| `PUT /v1/analysis/{video}?version= <json>` | Keeps the first upload; later ones count as confirmations. `{new, confirmations}`. |
| `POST /v1/analysis/lookup {ids, version}` | Up to 100 at once: `{id: analysis}` for the ones known. |

## App updates (over the air)

New JavaScript for the iOS app that is already on a phone (`src/ota.rs`; published with
`spikes/ios/scripts/kinora-publish`, checked on the phone by `modules/kinora/ios/Ota.swift`). An update is a
JSON manifest signed with the publisher's Ed25519 key, listing its files by SHA-256; the app verifies the
signature and every hash itself, so the server is only a shelf. No account and no token: a manifest is taken
only when its signature matches `KINORA_OTA_PUBKEY` (the public key, 32 bytes in base64; unset = nothing can
be published), a file only when a stored manifest names its hash and the bytes match. Files live in Postgres
(`ota_blobs`, gzipped, once per hash). Updates are never deleted, and an id is used once, so an old update
can't be published again by someone who copied it; a rollback is a new update that names older files.

| | |
|---|---|
| `GET /v1/app/update?runtime=&channel=main&current=` | The newest complete update for that native build: `{manifest, signature}` (the signed text and its signature), or 204 when `current` is it or there is none. |
| `GET /v1/app/blobs/{sha256}` | A file, sent with `Content-Encoding: gzip`. |
| `GET /v1/app/updates?channel=&runtime=&full=` | The last 50, newest first; `full=true` adds the manifests. |
| `POST /v1/app/updates {manifest, signature}` | Stores a signed manifest; `{id, new, complete, missing: [sha256]}`. 403 on a wrong signature, 409 when the id is taken by another manifest. |
| `PUT /v1/app/blobs/{sha256} <gzip>` | A missing file (up to 48 MB gzipped). 404 unless a manifest names it, 400 unless it hashes to it. The update is offered once none is missing. |

## Social

Profiles (private by default), follow requests, blocks and reports, suggestions, what friends play, and
conversations with message requests, pushed live over one socket per user: `src/social.rs`,
`src/messages.rs`, `src/live.rs`, tables in `migrations/0006_social.sql`. The routes, the types and the
privacy rules are in [docs/social.md](docs/social.md), the contract the app is built against;
`tests/social.rs` proves the rules. A profile's likes and playlists are read from the library documents
above (`like`, `playlist`), so the app uploads nothing more. The socket's devices and the rate limits
live in this process (one replica).

## Sessions

| | |
|---|---|
| `POST /v1/sessions {mode}` | `remote`, `party` or `listen`. `{id, code, mode, host, closed}`; the code is 6 letters to share. |
| `POST /v1/sessions/join {code}` | Joins. A `remote` session only takes the host's own devices (same account). |
| `GET /v1/sessions/{id}` | The session, its members, who is online, and `names` (each member's chosen name, else the start of their email). |
| `POST /v1/sessions/{id}/close` | Host only; everyone connected gets `{"t":"closed"}`. |
| `GET /v1/sessions/{id}/ws?token=<access>` | The live channel. |

The live channel carries an ordered event log; the server stores and relays, and never plays anything.
The host's engine decides what plays and where each mix starts, and every device carries it out itself.

Client to server:
- `{"t":"hello","after":seq}`: answered with `welcome` (the mode, host, current `seq`, `server_ms`, members, and up to 500 events after `seq`).
- `{"t":"event","body":{"kind":...}}`: appended with the next `seq` and sent to everyone, the author included (its confirmation).
- `{"t":"ping","c":<client ms>}`: answered with `{"t":"pong","c","s":<server ms>}`. Several of these give each device its offset to the server clock; a "listen together" mix is scheduled in server time.

Server to client: `welcome`, `event {seq, author, body, at}`, `presence {members}`, `pong`, `error {message}`, `closed`.
Events can arrive both in `welcome` and live around a reconnect: keep the highest `seq` seen and drop the ones at or below it.

Who may send what: the host anything. Members of a `party`: `queue.add`, `vote`, `chat`, `reaction`. Members of a `listen` session: `chat`, `reaction`. Members of a `remote` session: `chat`.
