-- 0008: notifications and single sign-on.

-- Outbox for email. Rows are written where things happen (a campaign
-- opens, a request needs approving, a leaver's things need removing) and
-- a background sender delivers them. Without mail configured they are
-- marked skipped, so the console can still show what would have gone out.
create table notification (
    id              uuid primary key default gen_random_uuid(),
    org_id          uuid not null references org (id),
    kind            text not null,                       -- review_assigned, request_awaiting, request_decided, leaver_assigned, ...
    ref_id          uuid,                                -- the campaign, request or case
    to_email        text not null,
    to_user_id      uuid references app_user (id),
    to_identity_id  uuid references identity (id),
    subject         text not null,
    body            text not null,
    -- where in the console the recipient should go; the sender prefixes the base URL
    path            text,
    status          text not null default 'pending' check (status in ('pending', 'sent', 'failed', 'skipped')),
    attempts        integer not null default 0,
    error           text,
    created_at      timestamptz not null default now(),
    sent_at         timestamptz
);
create index notification_pending_idx on notification (created_at) where status = 'pending';
create index notification_org_idx on notification (org_id, created_at desc);

-- Leaver items are notified once, when they appear.
alter table leaver_item add column notified_at timestamptz;

-- Console users may sign in through the organisation's identity provider.
-- The subject ties a user to the provider's account; the email is where
-- their notifications go when they are not linked to a person.
alter table app_user
    add column email text,
    add column oidc_subject text;
create unique index app_user_oidc_idx on app_user (org_id, oidc_subject) where oidc_subject is not null;

-- An authorization-code login in flight: the state parameter and what
-- must match when the provider sends the browser back.
create table oidc_login (
    state          text primary key,
    nonce          text not null,
    pkce_verifier  text not null,
    created_at     timestamptz not null default now()
);
