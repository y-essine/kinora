-- Over-the-air JavaScript updates for the iOS app (src/ota.rs). An update is a manifest signed on the
-- publisher's laptop (Ed25519) that names its files by SHA-256; the files are stored once, by hash.
-- Rows are never deleted: a published id can't be published again (no replay of an old update), and a
-- rollback is a new update that points at older files.
create table ota_updates (
    id text primary key,
    channel text not null,
    -- The native build the JavaScript was made for; a phone only gets updates for its own.
    runtime text not null,
    -- The manifest's own time (when it was signed): the newest one wins.
    created_at timestamptz not null,
    -- The signed bytes, exactly as uploaded, and their signature (base64).
    manifest text not null,
    signature text not null,
    size bigint not null,
    note text,
    -- Every file is stored: only then is the update offered.
    complete boolean not null default false,
    uploaded_at timestamptz not null default now()
);
create index ota_updates_latest on ota_updates (channel, runtime, created_at desc) where complete;

create table ota_files (
    update_id text not null references ota_updates (id) on delete cascade,
    path text not null,
    sha256 text not null,
    size bigint not null,
    primary key (update_id, path)
);
create index ota_files_sha256 on ota_files (sha256);

-- File contents, gzipped, by the SHA-256 of the plain bytes.
create table ota_blobs (
    sha256 text primary key,
    size bigint not null,
    gzip bytea not null,
    created_at timestamptz not null default now()
);
