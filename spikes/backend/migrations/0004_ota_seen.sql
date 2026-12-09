-- Which update each signed-in account's phone runs and has waiting (the app reports it after each check).
create table ota_seen (
    user_id uuid not null references users(id) on delete cascade,
    runtime text not null,
    running text,             -- update id in use; null = the JS built into the app
    pending text,             -- downloaded, used from the next launch
    seen_at timestamptz not null default now(),
    primary key (user_id, runtime)
);
