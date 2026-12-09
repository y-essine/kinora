-- Accounts without an email: a unique name (case-insensitive) is enough; more devices join by pairing.
alter table users alter column email drop not null;
create unique index users_name_unique on users (lower(name));

-- One-time codes a signed-in device shows to sign another device in to the same account.
create table pair_codes (
    code_hash text primary key,
    user_id uuid not null references users (id) on delete cascade,
    expires_at timestamptz not null,
    used boolean not null default false
);
