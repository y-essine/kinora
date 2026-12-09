-- Accounts: an email, signed in with a one-time code (no passwords).
create table users (
    id uuid primary key,
    email text not null unique,
    name text,
    created_at timestamptz not null default now()
);

-- One-time sign-in codes, stored hashed; a few tries each, short-lived.
create table login_codes (
    id bigserial primary key,
    email text not null,
    code_hash text not null,
    tries int not null default 0,
    expires_at timestamptz not null,
    used boolean not null default false,
    created_at timestamptz not null default now()
);
create index login_codes_email on login_codes (email, created_at desc);

-- Refresh tokens, stored hashed. Each use replaces the token with a new one of the same family;
-- a token used twice means it was stolen, and the whole family is revoked.
create table refresh_tokens (
    id uuid primary key,
    user_id uuid not null references users (id) on delete cascade,
    family uuid not null,
    token_hash text not null unique,
    device text,
    used boolean not null default false,
    revoked boolean not null default false,
    expires_at timestamptz not null,
    created_at timestamptz not null default now()
);
create index refresh_tokens_family on refresh_tokens (family);

-- The library, synced between devices: likes, playlists, history, settings, as documents
-- (kind, key) -> JSON. Every write takes the next number of one global sequence, so a device
-- asks "what changed after N" and gets exactly that. Deletes stay as tombstones.
create sequence library_seq;
create table library (
    user_id uuid not null references users (id) on delete cascade,
    kind text not null,
    key text not null,
    body jsonb,
    deleted boolean not null default false,
    version int not null default 1,
    seq bigint not null default nextval('library_seq'),
    updated_at timestamptz not null default now(),
    primary key (user_id, kind, key)
);
create index library_changes on library (user_id, seq);

-- Track analysis (beat grid, structure, loudness, key) shared between all users: the first
-- device to analyse a song uploads it, every other one downloads it instead of decoding.
create table analysis (
    video_id text not null,
    version int not null,
    body jsonb not null,
    uploaded_by uuid references users (id) on delete set null,
    confirmations int not null default 1,
    created_at timestamptz not null default now(),
    primary key (video_id, version)
);

-- Live sessions: remote control, party, listen together.
create table sessions (
    id uuid primary key,
    code text not null unique,
    mode text not null check (mode in ('remote', 'party', 'listen')),
    host uuid not null references users (id) on delete cascade,
    closed boolean not null default false,
    created_at timestamptz not null default now()
);

create table session_members (
    session_id uuid not null references sessions (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    joined_at timestamptz not null default now(),
    primary key (session_id, user_id)
);

-- Every event of a session in order, so a device that reconnects catches up from its last seq.
create table session_events (
    session_id uuid not null references sessions (id) on delete cascade,
    seq bigint not null,
    author uuid references users (id) on delete set null,
    body jsonb not null,
    at timestamptz not null default now(),
    primary key (session_id, seq)
);
