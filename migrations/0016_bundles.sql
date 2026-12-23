-- ADR-0020: bundles, named sets of apps a joiner or mover case can start
-- from, kept beside the apps. A bundle may name the title it suits.
create table bundle (
    id          uuid primary key default gen_random_uuid(),
    org_id      uuid not null references org (id),
    slug        text not null,
    name        text not null,
    description text not null default '',
    -- the title this bundle suits, matched to a joiner's title
    title_match text,
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    unique (org_id, slug)
);

-- One line of a bundle: an app, and for a backed app the entitlement to
-- grant, named by external id like a backing (ADR-0018). Without one, a
-- source-backed app means an account there, and a manual app a step.
create table bundle_item (
    id                      uuid primary key default gen_random_uuid(),
    bundle_id               uuid not null references bundle (id) on delete cascade,
    app_id                  uuid not null references application (id) on delete cascade,
    system_id               uuid references system (id) on delete cascade,
    resource_external_id    text,
    entitlement_external_id text,
    constraint bundle_item_shape check (
        (entitlement_external_id is null) or (system_id is not null and resource_external_id is not null))
);
create unique index bundle_item_unique_idx on bundle_item (
    bundle_id, app_id,
    coalesce(system_id, '00000000-0000-0000-0000-000000000000'::uuid),
    coalesce(resource_external_id, ''),
    coalesce(entitlement_external_id, ''));

alter table lifecycle_case add column bundle_id uuid references bundle (id) on delete set null;
