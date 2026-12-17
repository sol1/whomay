-- 0004: owners. Who answers for a system, a resource or an entitlement:
-- the other half of who approves and reviews access.

create type owner_subject as enum ('system', 'resource', 'entitlement');
create type owner_source  as enum ('connector', 'manual');

-- Ownership as holding periods. A system owner is the default for
-- everything in it that has no owner of its own; a resource owner covers
-- its entitlements likewise. Connector rows come from grants on
-- ownership-purpose entitlements and are closed when those go.
create table owner (
    id            uuid primary key default gen_random_uuid(),
    subject_kind  owner_subject not null,
    subject_id    uuid not null,
    identity_id   uuid not null references identity (id),
    source        owner_source not null,
    validity      tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at   timestamptz not null default now(),
    exclude using gist (subject_kind with =, subject_id with =, identity_id with =, source with =, validity with &&)
);
create index owner_subject_idx on owner (subject_kind, subject_id) where upper_inf(validity);
create index owner_identity_idx on owner (identity_id) where upper_inf(validity);
