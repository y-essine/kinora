-- Every native build that asks for updates (so a build made on another machine can be found and served).
create table ota_asks (
    runtime text not null,
    channel text not null,
    current text not null default '',   -- the update it had when asking ('' = the built-in JS)
    asks bigint not null default 1,
    first_at timestamptz not null default now(),
    last_at timestamptz not null default now(),
    primary key (runtime, channel, current)
);
