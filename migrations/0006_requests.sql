-- 0006: access requests and approvals, and what provisioning needs.

-- The target system's own id for an entitlement, as the connector reports
-- it. Needed to ask the connector to grant it. Filled by the next sync.
alter table entitlement add column external_id text;

-- Whether whomay may make changes in the system through its connector
-- (grant on an approved request, revoke on a review decision). Off by
-- default: whomay observes until told otherwise.
alter table system add column provisioning boolean not null default false;

create type request_status as enum ('pending', 'approved', 'denied', 'fulfilled', 'cancelled');

create table access_request (
    id              uuid primary key default gen_random_uuid(),
    org_id          uuid not null references org (id),
    identity_id     uuid not null references identity (id),      -- for whom
    account_id      uuid references account (id),                -- their account in that system, when they have one
    entitlement_id  uuid not null references entitlement (id),
    justification   text not null,
    status          request_status not null default 'pending',
    requested_by    uuid not null references app_user (id),
    created_at      timestamptz not null default now(),
    decided_at      timestamptz,
    fulfilled_at    timestamptz,
    fulfilled_by    uuid references app_user (id),
    fulfilment      text,                                        -- 'manual' or 'connector'
    error           text                                         -- last provisioning failure
);
create index access_request_org_idx on access_request (org_id, status);
create index access_request_identity_idx on access_request (identity_id);

create type approval_decision as enum ('pending', 'approved', 'denied');

-- Who must approve a request: the target's manager, the owners of what
-- is asked for, or admins when neither exists.
create table request_approval (
    id           uuid primary key default gen_random_uuid(),
    request_id   uuid not null references access_request (id) on delete cascade,
    role         text not null check (role in ('manager', 'owner', 'admin')),
    approver_id  uuid references identity (id),                 -- null: any admin
    decision     approval_decision not null default 'pending',
    decided_at   timestamptz,
    decided_by   uuid references app_user (id),
    note         text
);
create index request_approval_approver_idx on request_approval (approver_id, decision);
create index request_approval_request_idx on request_approval (request_id);

-- One human, several accounts: a regular one and a privileged one is the
-- common pattern (jane@ and jane+admin@). The classification says which
-- is which, so privileged access can be reviewed and requested on its own
-- terms. Set by a per-system login pattern, or by hand (which wins).
alter table account
    add column classification text check (classification in ('regular', 'privileged', 'service')),
    add column classification_source text check (classification_source in ('rule', 'manual'));
create index account_privileged_idx on account (system_id) where classification = 'privileged' and upper_inf(validity);

-- A review can be about privileged accounts only.
alter table review_campaign add column privileged_only boolean not null default false;
