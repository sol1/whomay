-- 0009: connector types an organisation defines itself.

-- The built-in types (JumpCloud, Entra ID, Slack, the demo) are code. Any
-- other Baton binary gets a row here so the console can build a system
-- form for it: which environment variables it reads, which flags it takes.
-- Secrets are never stored; a setting of kind `secret` only names the
-- variable the server's environment must carry.
create table connector_type (
    id              uuid primary key default gen_random_uuid(),
    org_id          uuid not null references org (id) on delete cascade,
    slug            text not null,
    name            text not null,
    description     text not null default '',
    binary_name     text not null,
    docs_url        text,
    identity_source boolean not null default true,
    provisioning    boolean not null default false,
    settings        jsonb not null default '[]',
    notes           text,
    created_at      timestamptz not null default now(),
    updated_at      timestamptz not null default now(),
    unique (org_id, slug)
);
