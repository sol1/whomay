-- 0012: setup help on an organisation's own connector types: what to do
-- at the other end (create the app, grant the scopes, copy the token)
-- before the system here can sync, and anything to paste there (an app
-- manifest, a policy document).
alter table connector_type add column setup text[] not null default '{}';
alter table connector_type add column pastes jsonb not null default '[]';
