-- 0007: leaver cases. When the people source says someone has left, every
-- account and grant they still hold anywhere becomes work to do, tracked
-- until a sync shows it gone.

create type leaver_status as enum ('open', 'closed');

create table leaver_case (
    id           uuid primary key default gen_random_uuid(),
    org_id       uuid not null references org (id),
    identity_id  uuid not null references identity (id),
    status       leaver_status not null default 'open',
    -- when the source stopped listing them, as best whomay knows
    left_at      timestamptz,
    opened_at    timestamptz not null default now(),
    closed_at    timestamptz,
    closed_by    uuid references app_user (id),             -- null: closed by whomay, nothing left
    close_note   text
);
create unique index leaver_case_open_idx on leaver_case (identity_id) where status = 'open';
create index leaver_case_org_idx on leaver_case (org_id, status);

-- One item per account the leaver still holds, and one per direct grant
-- on those accounts. An item is cleared when a sync closes the account or
-- grant; until then whomay can revoke it (where the system allows
-- provisioning), somebody can report doing it by hand, or the owner can
-- decide it stays on purpose.
create table leaver_item (
    id           uuid primary key default gen_random_uuid(),
    case_id      uuid not null references leaver_case (id) on delete cascade,
    kind         text not null check (kind in ('account', 'grant')),
    account_id   uuid not null references account (id),
    grant_id     uuid references access_grant (id),
    assignee_id  uuid references identity (id),             -- the owner that answers; null: admins
    action       text check (action in ('revoked', 'manual', 'kept')),
    acted_at     timestamptz,
    acted_by     uuid references app_user (id),
    note         text,
    error        text,                                      -- last failed revoke
    constraint leaver_item_grant_kind check ((kind = 'grant') = (grant_id is not null))
);
create unique index leaver_item_account_idx on leaver_item (case_id, account_id) where kind = 'account';
create unique index leaver_item_grant_idx on leaver_item (case_id, grant_id) where kind = 'grant';
create index leaver_item_assignee_idx on leaver_item (assignee_id) where action is null;
