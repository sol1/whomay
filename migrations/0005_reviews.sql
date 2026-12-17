-- 0005: access reviews. A campaign asks each manager to certify what
-- their reports hold, or each owner to certify who holds what they own.
-- Every current grant in scope becomes an item with one reviewer; a
-- decision to remove is remediated outside whomay (or by provisioning,
-- later) and checked against the next sync.

create type review_kind     as enum ('manager', 'owner');
create type review_status   as enum ('open', 'closed');
create type review_decision as enum ('pending', 'keep', 'remove');

create table review_campaign (
    id          uuid primary key default gen_random_uuid(),
    org_id      uuid not null references org (id),
    name        text not null,
    kind        review_kind not null,
    system_id   uuid references system (id),          -- null: every system
    status      review_status not null default 'open',
    due_at      timestamptz,
    created_by  uuid references app_user (id),
    created_at  timestamptz not null default now(),
    closed_at   timestamptz,
    closed_by   uuid references app_user (id)
);
create index review_campaign_org_idx on review_campaign (org_id, status);

create table review_item (
    id           uuid primary key default gen_random_uuid(),
    campaign_id  uuid not null references review_campaign (id) on delete cascade,
    grant_id     uuid not null references access_grant (id),
    account_id   uuid not null references account (id),
    identity_id  uuid references identity (id),      -- who holds it; null for an orphan account
    reviewer_id  uuid references identity (id),      -- who decides; null when nobody could be found
    decision     review_decision not null default 'pending',
    decided_at   timestamptz,
    decided_by   uuid references app_user (id),
    note         text,
    unique (campaign_id, grant_id)
);
create index review_item_reviewer_idx on review_item (reviewer_id, decision);
create index review_item_campaign_idx on review_item (campaign_id, decision);
