-- The social layer (docs/social.md): profiles, follows, blocks, reports, listening activity, messages.

-- Profiles are private by default; listening activity is shared with whoever may see the profile.
alter table users
    add column display text,
    add column bio text,
    add column public boolean not null default false,
    add column share_listening boolean not null default true;
-- "New on Kinora": the newest public profiles.
create index users_public_recent on users (created_at desc) where public;

-- A follow, or (accepted = false) a request waiting for the owner of a private profile.
create table follows (
    follower uuid not null references users (id) on delete cascade,
    followee uuid not null references users (id) on delete cascade,
    accepted boolean not null,
    created_at timestamptz not null default now(),
    primary key (follower, followee),
    check (follower <> followee)
);
-- The primary key answers "who do I follow"; this one "who follows me" and "my requests, newest first".
create index follows_followee on follows (followee, accepted, created_at desc);

create table blocks (
    blocker uuid not null references users (id) on delete cascade,
    blocked uuid not null references users (id) on delete cascade,
    created_at timestamptz not null default now(),
    primary key (blocker, blocked),
    check (blocker <> blocked)
);
create index blocks_blocked on blocks (blocked);

-- Kept for review; nothing reads them yet.
create table reports (
    id bigserial primary key,
    reporter uuid references users (id) on delete set null,
    reported uuid not null references users (id) on delete cascade,
    reason text not null,
    created_at timestamptz not null default now()
);
create index reports_reported on reports (reported, created_at desc);

-- What each user plays now (or played last): one row, replaced on every change.
create table now_playing (
    user_id uuid primary key references users (id) on delete cascade,
    track jsonb not null,
    playing boolean not null,
    at timestamptz not null default now()
);

-- Suggestions by shared liked artists read the artist of every like (the app's like document is
-- {track: {id, title, artist, ...}, at}).
create index library_like_artist on library (lower(body -> 'track' ->> 'artist'))
    where kind = 'like' and not deleted;

-- One conversation per pair of users (a < b).
create table conversations (
    id uuid primary key,
    a uuid not null references users (id) on delete cascade,
    b uuid not null references users (id) on delete cascade,
    -- The newest message (messages.id), null while empty.
    last_message bigint,
    created_at timestamptz not null default now(),
    unique (a, b),
    check (a < b)
);

-- Each side's view of a conversation.
create table conversation_members (
    conversation_id uuid not null references conversations (id) on delete cascade,
    user_id uuid not null references users (id) on delete cascade,
    -- active: in the inbox. request: a message request waiting for this user. declined: this user
    -- declined the request (the other side can't write until they follow each other).
    state text not null check (state in ('active', 'request', 'declined')),
    -- Read up to this message.
    read_upto bigint not null default 0,
    -- "Delete for me": messages up to this one are gone for this user.
    cleared_upto bigint not null default 0,
    -- When the conversation last got a message (copied here to list a user's conversations in order).
    last_at timestamptz not null default now(),
    primary key (conversation_id, user_id)
);
create index conversation_members_user on conversation_members (user_id, last_at desc);

create table messages (
    id bigserial primary key,
    conversation_id uuid not null references conversations (id) on delete cascade,
    author uuid not null references users (id) on delete cascade,
    text text,
    track jsonb,
    at timestamptz not null default now(),
    check (text is not null or track is not null)
);
create index messages_conversation on messages (conversation_id, id);
