-- 0002: local users and sessions, scheduled syncs, and identity sources.

-- Console users. Passwords are argon2id hashes; sessions are random tokens
-- stored hashed.
create type user_role as enum ('admin', 'viewer');

create table app_user (
    id             uuid primary key default gen_random_uuid(),
    org_id         uuid not null references org (id),
    username       text not null,
    display_name   text not null,
    password_hash  text not null,
    role           user_role not null default 'viewer',
    disabled_at    timestamptz,
    last_login_at  timestamptz,
    created_at     timestamptz not null default now(),
    unique (org_id, username)
);

create table user_session (
    id            uuid primary key default gen_random_uuid(),
    user_id       uuid not null references app_user (id) on delete cascade,
    token_hash    bytea not null unique,
    created_at    timestamptz not null default now(),
    expires_at    timestamptz not null,
    last_seen_at  timestamptz not null default now()
);
create index user_session_user_idx on user_session (user_id);

-- Scheduling: null interval means manual only. next_sync_at is claimed by
-- the scheduler before it starts a run.
alter table system
    add column sync_interval_secs integer
        check (sync_interval_secs is null or sync_interval_secs >= 60),
    add column next_sync_at timestamptz,
    -- Accounts from an identity source create and maintain identities
    -- (people). Accounts elsewhere are correlated to those identities.
    add column identity_source boolean not null default false;

-- Which account an identity was created from. When that account's
-- validity closes, the person has left.
alter table identity
    add column source_system_id  uuid references system (id),
    add column source_account_id uuid references account (id);
create index identity_source_account_idx on identity (source_account_id);
