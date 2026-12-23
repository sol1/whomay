# whomay

Open source automated governance system (access governance / IGA): who may
access what, why, who approved it, and whether they still should. Rust
workspace, PostgreSQL, web frontend. Released as 1.0.

## Layout

- `crates/whomay-core`: domain model and pure derivations. No I/O. Keep it
  unit-testable without a database.
- `crates/whomay-db`: sqlx pool, migrations (from `../../migrations`), audit
  hash chain.
- `crates/whomay-api`: axum router and utoipa OpenAPI document.
- `crates/whomay-connector`: connector trait, observation types, and the
  Baton gRPC host (`src/baton/`, protos vendored under `proto/`). c1z is
  never parsed (ADR-0004).
- `crates/whomay-sync`: runs a system's connector and ingests observations
  into the bitemporal tables; owns the sync_run lifecycle, correlation of
  accounts into people and reporting lines (`people.rs`), account
  classification (`classify.rs`: regular, privileged, service), the
  scheduler, provisioning through the connector (`provision.rs`,
  only for systems with `provisioning` on), mail delivery (`mail.rs`),
  and Entra profile enrichment from Microsoft Graph (`entra.rs`, after
  every `baton-ms365` sync, because that connector omits the manager),
  and JumpCloud enrichment (`jumpcloud.rs`, after every
  `baton-jumpcloud` sync: the connector names console admins who are
  not directory users by id alone, so they are named and come out
  privileged; and its user profile is empty, so the directory users are
  listed for title, department, manager, state and, through
  `config.start_date_attribute`, the start date). People carry
  `starts_at` (ADR-0020), read from the profile by correlation.
  `network.rs` derives the `network` trait before ingest (ADR-0019):
  from the source's `config.network_types` or from resources whose
  profile says `network: true`.
- `crates/whomay-db` modules: `apps` (ADR-0018: apps, their backings,
  derived holders and suggestions), `org` (reporting lines, merge), `owners`,
  `reviews`, `requests`, `cases` (ADR-0020: lifecycle cases in
  `lifecycle_case` and `lifecycle_item`, kinds joiner, mover, leaver and
  suspender, all opened by operators; `cases::holdings` turns what a
  person holds into proposals, `cases::diff` sets a target against
  them for a mover, `cases::open` takes the ticked ones and fills a
  suspension's checklist; `reinstate` and `to_leaver` settle a
  suspension), `bundles` (ADR-0020: named sets of apps, lines by
  external id like backings; `bundles::proposal` and
  `bundles::save_from_person`), `reports` (the fixed report
  list; CSV exports are audited), `users`, `queries`, `connectors` (the
  connector catalogue: built-in types in `builtin()`, an organisation's
  own in `connector_type`; a type names the `BATON_*` variables a
  connector reads and never holds a value. Adding a shipped connector
  means a Dockerfile entry, a type there, a row in the README's
  connector table and a section in `docs/connectors.md`; the console
  form follows the type. `whomay_sync::catalog` checks the
  machine against it. ADR-0013). Anything that
  points at a person by column must be listed in `MERGE_FOLLOWERS`.
- Leaver cases are reconciled at the end of every correlation
  (`cases::reconcile`): items on accounts and grants are never cleared by
  hand, only by a sync showing them gone; an item on a manual app is
  cleared by the person who did it. An operator opens a leaver case
  ahead of the last day with `cases::open`; the source dropping the
  person then attaches to it. Read ADR-0009 and ADR-0020.
- Notifications are rows in `notification` written by `whomay_db::notify`
  where the event happens (campaign opened, request opened or settled,
  leaver items added); `whomay_sync::mail` delivers them, reading the
  mail settings every tick. Never send mail from a request handler.
  Single sign-on lives in `whomay_api::oidc`, reading its settings on
  every attempt; SSO users have the password hash `!sso`, which never
  verifies. ADR-0010, ADR-0014.
- Reviews, requests and leaver cases are workflows and share one shape
  (opens on an event, items handed to named people, recorded actions,
  closes on evidence; ADR-0012). In the console they are tabs of one
  section, `/workflows/<kind>`, owned by `web/src/pages/Workflows.tsx`;
  a new workflow is a new tab there, not a new top-bar entry, and
  notification paths must point under `/workflows/`. Lifecycle cases
  are `/workflows/joiners`, `movers`, `leavers`, `suspensions`
  (`Cases.tsx`, one page per kind, `KINDS` holds the copy) and
  `/workflows/cases/<id>` (`CasePage.tsx`). The front page (`Home.tsx`)
  is search, a tile per lifecycle workflow plus Reports with live counts
  from `/api/v1/cases/summary`, then what waits on the user. API:
  `/api/v1/cases…`; the `/api/v1/leavers…` routes are aliases for one
  release. Reports are `/reports` and `/api/v1/reports/{name}`
  (`?format=csv` downloads and writes an audit row), operators only.
- API handler functions need unique names across modules: utoipa keys
  operations by function name, so `reviews::list` and `requests::list`
  would overwrite each other in the document.
- Auth: local users in `app_user`, argon2id hashes, session cookie
  `whomay_session` (hash stored). Three roles: admin configures,
  operator runs governance, viewer reads and acts on their own queue.
  Handlers take `CurrentUser`, `Operator` (admin or operator) or `Admin`
  extractors; in-handler checks use `Role::operates`; the console uses
  `canOperate` and `isAdmin`. `UserRow.role` is the effective role (own
  role or the highest of their groups'); groups live in `app_group` and
  map to identity-provider groups at sign-in (`whomay_db::groups`,
  ADR-0015). utoipa cannot parse destructured arguments, so bind them as
  `user: CurrentUser` and use `user.0`.
- The honesty box (ADR-0017): `whomay_core::support` holds the key
  format and Sol1's public keys, `whomay_db::support` the state in
  `setting` (`support.*`), `whomay_api::support` the two routes, and the
  console shows the ask at the top of Admin. The signing secret is never
  in the repository; `whomay-server support` issues keys.
- `crates/whomay-server`, `crates/whomay-agent`: binaries.
- `migrations/`: numbered plain SQL. Never edit a migration after it is
  merged; add a new one.
- `web/`: the console (TypeScript, React, Vite). `src/api/schema.d.ts` is
  generated from `web/openapi.json`, which is the server's document: after
  an API change run `cargo run -p whomay-server -- openapi > web/openapi.json`
  and `npm run gen:api` in `web/`, and commit both. CI checks they match.
- `docs/adr/`: decisions. `docs/research/`: background. Read ADRs before
  changing architecture.

## Conventions

- Edition 2024. `cargo fmt --all` and
  `cargo clippy --workspace --all-targets -- -D warnings` must pass.
- sqlx: use runtime `sqlx::query*` functions. When `.sqlx/` offline data is
  introduced, switch to the macros and commit that directory.
- SQL: the grants table is `access_grant` (`grant` is reserved). Every fact
  table has `validity tstzrange` and `recorded_at`. Never delete fact rows;
  close `validity`. Resource, account and entitlement rows are incarnations:
  the id is stable while the thing is continuously observed and attributes
  are updated in place; a thing that vanishes is closed and one that
  reappears is a new row. Grants are holding periods, one row each. `audit_log` is append-only, enforced by trigger; write to it with
  `whomay_db::audit::record` inside the transaction of the change.
  Deleting a system (`queries::delete_system`) is the one hard delete: it
  takes everything known through the system, in dependency order.
- Secrets never go in `system.config`; that column is non-secret config
  (`baton` connector settings, `privileged_pattern`). Secrets the console
  takes (connector variables in `system_setting`, the SMTP password and
  OIDC client secret in `setting`) are encrypted by `whomay_db::secrets`
  under the server's key (`WHOMAY_SECRET_KEY` or `secret.key` in
  `WHOMAY_DATA_DIR`); the environment is a fallback read by
  `whomay_db::settings::load` and `whomay_sync::connector_env`. Never
  return a secret from the API. ADR-0014.
- A privileged account (`account.classification`) belongs to the person
  behind the matching regular account and never creates a person. Read
  ADR-0008 before touching correlation, owners, reviews or requests.
- Sources and apps (ADR-0018): the `system` table, `system_id` columns
  and `SystemRow` keep their names, but every word people see says
  **source**: API paths are `/api/v1/sources…`, console routes
  `/sources/<slug>`, the CLI takes `--source`. An **app** is what people
  get access to, in tables `application` and `application_backing`
  (the console's own tables are `app_user` and `app_group`). Backings
  name resources and entitlements by external id, never row id. Holders
  are derived in `apps.rs`, never stored. Owners take `subject_kind =
  'app'`. Bundles live beside Apps: `/bundles` and `/bundles/<slug>`
  share the Apps tabs. The top bar is Workflows, Apps, People, Reports, Admin, each
  with an icon from `web/src/components/Icon.tsx`; sources are an Admin
  tab. Workflow items (leaver, review, request) carry `apps:
  Vec<AppRef>` computed in SQL by `apps::apps_from_entitlement` (through
  group memberships) and `apps::apps_from_source`; a new workflow does
  the same. `whomay-server source export | source import` moves a source
  between instances, settings re-encrypted on arrival.
- Network controls (ADR-0019): a source whose resource types carry the
  `network` trait answers "who may connect". A backing on such a
  resource is on the `connect` layer, every other on `login`; the layer
  is derived, never set. An app with a connect backing is gated and
  counts people on each layer. Sessions (a Knocknoc grant, a VPN
  connection) are usage on the standing grant, never grants of their
  own. Leaver items on network resources come first.
- Name: project and crates are `whomay`, lowercase. "Whomay" in prose.
  Never "WhoMay".
- UI copy: sentence case, plain verbs, no all-caps labels, no middle-dot
  joined strings. The access path chain is the one decorated element.

## Commands

```sh
docker compose up -d db
cargo test --workspace            # DATABASE_URL and WHOMAY_BATON_DEMO enable the integration tests
cargo run -p whomay-server
cargo run -p whomay-server -- sync --source demo --connector /path/to/baton-demo
docker compose up --build         # UI, API and the connectors, on 127.0.0.1:8080
cd web && npm run dev             # frontend dev server, proxies /api to 8080
```
