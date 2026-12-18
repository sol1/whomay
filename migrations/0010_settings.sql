-- 0010: settings in the console, secrets encrypted at rest.

-- Server settings an admin changes from the console: where the console is
-- reached, how mail goes out, which identity provider signs people in.
-- A secret setting holds its value encrypted (value_enc) under the
-- server's secret key; everything else is plain JSON (value). The
-- environment remains a fallback for any key without a row.
create table setting (
    org_id     uuid not null references org (id) on delete cascade,
    key        text not null,
    value      jsonb,
    value_enc  bytea,
    updated_at timestamptz not null default now(),
    primary key (org_id, key),
    check ((value is null) <> (value_enc is null))
);

-- A system's connector settings (BATON_* variables) entered in the
-- console. Every value is encrypted; `secret` says whether the console
-- may show it back. Values under the system's prefix in the server's
-- environment remain a fallback.
create table system_setting (
    system_id  uuid not null references system (id) on delete cascade,
    key        text not null,
    value_enc  bytea not null,
    secret     boolean not null default true,
    updated_at timestamptz not null default now(),
    primary key (system_id, key)
);
