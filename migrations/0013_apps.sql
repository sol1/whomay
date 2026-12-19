-- 0013: apps (ADR-0018). The things people get access to, as an
-- organisation names them, backed by whatever a source shows about them:
-- a resource (an SSO application, a licence), one entitlement (a group
-- whose membership means access), a whole source (an account there is the
-- app), or nothing at all (a VPN certificate nobody syncs). Backings name
-- resources and entitlements by the source's external ids, because rows
-- are incarnations and the backing must follow the thing across them.
-- The console's own tables are app_user and app_group; these are
-- application and application_backing to keep the two apart.

alter type owner_subject add value if not exists 'app';

create table application (
    id            uuid primary key default gen_random_uuid(),
    org_id        uuid not null references org (id) on delete cascade,
    slug          text not null,
    name          text not null,
    description   text not null default '',
    -- How access is given and taken away by hand: what a checklist item
    -- says when no connector covers it.
    instructions  text not null default '',
    created_at    timestamptz not null default now(),
    updated_at    timestamptz not null default now(),
    unique (org_id, slug)
);

create type app_backing_kind as enum ('resource', 'entitlement', 'source');

create table application_backing (
    id                       uuid primary key default gen_random_uuid(),
    app_id                   uuid not null references application (id) on delete cascade,
    kind                     app_backing_kind not null,
    system_id                uuid not null references system (id) on delete cascade,
    resource_external_id     text,
    entitlement_external_id  text,
    created_at               timestamptz not null default now(),
    check (
        (kind = 'source' and resource_external_id is null and entitlement_external_id is null)
     or (kind = 'resource' and resource_external_id is not null and entitlement_external_id is null)
     or (kind = 'entitlement' and resource_external_id is not null and entitlement_external_id is not null)
    )
);
create unique index application_backing_once
    on application_backing (app_id, kind, system_id, coalesce(resource_external_id, ''), coalesce(entitlement_external_id, ''));
create index application_backing_system_idx on application_backing (system_id);
