-- 0001_init: core inventory and the audit log.
--
-- Every fact table carries:
--   validity     tstzrange   when the fact was true in the world (business time)
--   recorded_at  timestamptz when whomay learnt it (transaction time)
-- Facts are never deleted; their validity is closed instead.
--
-- resource, account and entitlement rows are incarnations: the id stays
-- stable while the thing is continuously observed (so grants can reference
-- it) and attributes are updated in place; a vanished thing is closed and a
-- reappearance is a new row. access_grant rows are holding periods.

create extension if not exists btree_gist;  -- exclusion constraints mixing = and &&
create extension if not exists ltree;       -- organisation trees, later

create table org (
    id          uuid primary key default gen_random_uuid(),
    slug        text not null unique,
    name        text not null,
    created_at  timestamptz not null default now()
);

-- Single-tenant deployments live in this organisation. Multi-tenant ones
-- add more rows; every table below is scoped by org_id through system.
insert into org (slug, name) values ('default', 'Default');

create type identity_kind   as enum ('person', 'service', 'bot');
create type identity_status as enum ('active', 'suspended', 'deprovisioned');

create table identity (
    id             uuid primary key default gen_random_uuid(),
    org_id         uuid not null references org (id),
    kind           identity_kind not null default 'person',
    status         identity_status not null default 'active',
    display_name   text not null,
    primary_email  text,
    manager_id     uuid references identity (id),
    -- the person who answers for a service or bot identity
    owner_id       uuid references identity (id),
    attrs          jsonb not null default '{}'::jsonb,
    validity       tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at    timestamptz not null default now(),
    constraint identity_non_person_has_owner check (kind = 'person' or owner_id is not null)
);
create index identity_org_email_idx on identity (org_id, lower(primary_email));
create index identity_manager_idx on identity (manager_id);

create table system (
    id          uuid primary key default gen_random_uuid(),
    org_id      uuid not null references org (id),
    slug        text not null,
    name        text not null,
    connector   text,                                -- e.g. 'baton-okta', 'native-ldap'
    config      jsonb not null default '{}'::jsonb,  -- non-secret configuration only
    created_at  timestamptz not null default now(),
    unique (org_id, slug)
);

create table resource_type (
    id         uuid primary key default gen_random_uuid(),
    system_id  uuid not null references system (id) on delete cascade,
    slug       text not null,
    name       text not null,
    traits     text[] not null default '{}',         -- user, group, role, app, secret
    unique (system_id, slug)
);

create table resource (
    id                uuid primary key default gen_random_uuid(),
    system_id         uuid not null references system (id) on delete cascade,
    resource_type_id  uuid not null references resource_type (id),
    external_id       text not null,
    display_name      text not null,
    parent_id         uuid references resource (id),
    attrs             jsonb not null default '{}'::jsonb,
    validity          tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at       timestamptz not null default now(),
    exclude using gist (system_id with =, resource_type_id with =, external_id with =, validity with &&)
);
create index resource_parent_idx on resource (parent_id);

create table account (
    id            uuid primary key default gen_random_uuid(),
    system_id     uuid not null references system (id) on delete cascade,
    resource_id   uuid references resource (id),     -- the user-trait resource, when the system has one
    identity_id   uuid references identity (id),     -- null until correlated: an orphan
    external_id   text not null,
    display_name  text not null,
    attrs         jsonb not null default '{}'::jsonb,
    validity      tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at   timestamptz not null default now(),
    exclude using gist (system_id with =, external_id with =, validity with &&)
);
create index account_identity_idx on account (identity_id);
create index account_orphan_idx on account (system_id) where identity_id is null;

create type entitlement_purpose as enum ('assignment', 'permission', 'ownership');

create table entitlement (
    id            uuid primary key default gen_random_uuid(),
    resource_id   uuid not null references resource (id) on delete cascade,
    slug          text not null,
    display_name  text not null,
    purpose       entitlement_purpose not null,
    attrs         jsonb not null default '{}'::jsonb,
    validity      tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at   timestamptz not null default now(),
    exclude using gist (resource_id with =, slug with =, validity with &&)
);

create table sync_run (
    id           uuid primary key default gen_random_uuid(),
    system_id    uuid not null references system (id) on delete cascade,
    started_at   timestamptz not null default now(),
    finished_at  timestamptz,
    status       text not null default 'running',    -- running, succeeded, failed
    stats        jsonb not null default '{}'::jsonb,
    error        text
);

create type principal_kind   as enum ('account', 'identity', 'entitlement');
create type grant_status     as enum ('observed', 'intended', 'pending', 'revoked');
create type grant_provenance as enum ('direct', 'via_group', 'via_role', 'policy', 'request', 'unknown');

-- "grant" is reserved in SQL, hence access_grant.
create table access_grant (
    id              uuid primary key default gen_random_uuid(),
    entitlement_id  uuid not null references entitlement (id) on delete cascade,
    principal_kind  principal_kind not null,
    principal_id    uuid not null,
    status          grant_status not null default 'observed',
    provenance      grant_provenance not null default 'unknown',
    provenance_ref  uuid,                             -- the group entitlement, role, policy or request behind it
    sync_run_id     uuid references sync_run (id),
    attrs           jsonb not null default '{}'::jsonb,
    validity        tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at     timestamptz not null default now(),
    exclude using gist (
        entitlement_id with =,
        principal_kind with =,
        principal_id with =,
        status with =,
        validity with &&
    )
);
create index access_grant_principal_idx on access_grant (principal_kind, principal_id);
create index access_grant_entitlement_idx on access_grant (entitlement_id);

-- Append-only, hash-chained audit log.
-- hash = sha256(prev_hash || canonical row bytes), computed by the application
-- (whomay_db::audit::chain_hash). Partition by month once volume warrants it.
create table audit_log (
    seq           bigint generated always as identity primary key,
    org_id        uuid not null references org (id),
    at            timestamptz not null default now(),
    actor_kind    text not null,                      -- user, agent, connector, system
    actor_id      text not null,
    action        text not null,                      -- e.g. grant.observed, request.approved
    subject_kind  text not null,
    subject_id    uuid,
    payload       jsonb not null default '{}'::jsonb,
    prev_hash     bytea,
    hash          bytea not null
);
create index audit_log_org_at_idx on audit_log (org_id, at);
create index audit_log_subject_idx on audit_log (subject_kind, subject_id);

create function audit_log_append_only() returns trigger language plpgsql as $$
begin
    raise exception 'audit_log is append-only';
end
$$;
create trigger audit_log_no_update before update on audit_log
    for each row execute function audit_log_append_only();
create trigger audit_log_no_delete before delete on audit_log
    for each row execute function audit_log_append_only();
