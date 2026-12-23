-- ADR-0020: joiner items. An `add` item names what the person is to get:
-- an entitlement, carried by an access request, or an account in a
-- source, which somebody creates there. Manual apps get holders: a done
-- joiner step records that the person holds the app, a done leaver step
-- that they no longer do.

alter table lifecycle_item
    add column system_id  uuid references system (id),
    add column request_id uuid references access_request (id);
alter table lifecycle_item drop constraint lifecycle_item_target_columns;
alter table lifecycle_item add constraint lifecycle_item_target_columns check (
    case target
        when 'grant'       then grant_id is not null and account_id is not null
        when 'account'     then account_id is not null or system_id is not null
        when 'app'         then app_id is not null
        when 'entitlement' then entitlement_id is not null
    end);
create unique index lifecycle_item_entitlement_idx on lifecycle_item (case_id, entitlement_id) where target = 'entitlement';
create unique index lifecycle_item_system_idx on lifecycle_item (case_id, system_id) where target = 'account' and account_id is null;

create table app_holding (
    id          uuid primary key default gen_random_uuid(),
    org_id      uuid not null references org (id),
    app_id      uuid not null references application (id) on delete cascade,
    identity_id uuid not null references identity (id),
    validity    tstzrange not null default tstzrange(now(), null, '[)'),
    recorded_at timestamptz not null default now(),
    -- the case item that recorded it
    item_id     uuid references lifecycle_item (id) on delete set null
);
create index app_holding_app_idx on app_holding (app_id) where upper_inf(validity);
create index app_holding_identity_idx on app_holding (identity_id) where upper_inf(validity);
create unique index app_holding_open_idx on app_holding (app_id, identity_id) where upper_inf(validity);
