-- 0003: the org chart. Who reports to whom, profile attributes from the
-- identity source, merging duplicate people, and which person a console
-- user is.

-- Profile attributes come from the identity source and are updated in
-- place, like the rest of the identity row. Empty means the source did
-- not say.
alter table identity
    add column title          text,
    add column department     text,
    add column employee_type  text,
    add column employee_id    text,
    add column location       text,
    -- 'source' when correlation set manager_id from the identity source,
    -- 'manual' when someone set it in whomay; correlation then leaves it.
    add column manager_source text check (manager_source in ('source', 'manual')),
    -- A duplicate person folded into another: this row's validity is
    -- closed and everything it had moved to merged_into.
    add column merged_into    uuid references identity (id);

-- Reporting lines as holding periods, so "who was X's manager when this
-- was approved" has an answer. identity.manager_id mirrors the current
-- row. A manual row with a null manager means "nobody, and we mean it".
create table reports_to (
    id           uuid primary key default gen_random_uuid(),
    identity_id  uuid not null references identity (id),
    manager_id   uuid references identity (id),
    source       text not null check (source in ('source', 'manual')),
    validity     tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at  timestamptz not null default now(),
    exclude using gist (identity_id with =, validity with &&)
);
create index reports_to_manager_idx on reports_to (manager_id) where upper_inf(validity);

-- A console user may be one of the people: that is how "your reviews" and
-- "your approvals" find them.
alter table app_user
    add column identity_id uuid references identity (id);
create index app_user_identity_idx on app_user (identity_id);
