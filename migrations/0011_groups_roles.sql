-- 0011: a third role, and groups that carry roles and map to the identity
-- provider's groups.

-- admin configures; operator runs governance (syncs, campaigns, cases,
-- owners, the items nobody is set to decide); viewer reads and acts on
-- what is assigned to them.
alter type user_role add value 'operator';

-- A group gives its members a role. A user's effective role is the
-- highest of their own and their groups'. `idp_groups` are the names (or
-- ids) the identity provider sends in its groups claim that make someone
-- a member at sign-in.
create table app_group (
    id          uuid primary key default gen_random_uuid(),
    org_id      uuid not null references org (id) on delete cascade,
    slug        text not null,
    name        text not null,
    description text not null default '',
    role        user_role not null default 'viewer',
    idp_groups  text[] not null default '{}',
    created_at  timestamptz not null default now(),
    updated_at  timestamptz not null default now(),
    unique (org_id, slug)
);

-- Membership, and where it came from: added by an admin here, or set by
-- the identity provider at the last sign-in (and replaced at the next).
create table app_user_group (
    user_id  uuid not null references app_user (id) on delete cascade,
    group_id uuid not null references app_group (id) on delete cascade,
    source   text not null check (source in ('manual', 'idp')),
    added_at timestamptz not null default now(),
    primary key (user_id, group_id)
);
