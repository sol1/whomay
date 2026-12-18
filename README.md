# whomay

**Who may do what, and why.**

whomay is an open source automated governance system (AGS): the system of
record for which people and services may access which systems, why they may,
who said so, and whether they still should. It syncs the facts from identity
providers and applications, keeps a bitemporal history of every grant, answers
"who may" questions over a graph, and runs the governance work around them:
requests, approvals, certification campaigns, policy and simulation.

**Status: pre-alpha.** What works today:

- Syncing any [Baton](https://github.com/ConductorOne/baton-sdk) connector
  (160 open source connectors, Go binaries) over its gRPC service into
  Postgres: resource types, resources, accounts, entitlements and grants,
  with history. `baton-jumpcloud` ships in the Docker image.
- A read API over the inventory, including effective access derived through
  group membership, search, and an endpoint to trigger a sync.
- People: a system marked as the identity source creates one person per
  human account; accounts everywhere else are matched by email. Orphans
  (accounts with nobody) and leavers (people gone from the source who still
  hold accounts) are first-class views.
- The org chart: reporting lines from the identity source's manager field
  (set by hand where it is blank), with history, shown as a tree and on
  every person. Owners of systems, resources and entitlements, from
  connectors' ownership grants or set by hand, with a system default.
- Privileged accounts: a per-system pattern (default: a plus tag containing
  `admin`) marks the admin alter ego of a person; it joins the person behind
  the regular account rather than becoming a person of its own, and is
  reviewed and requested on its own terms.
- Access reviews: campaigns that ask each manager about their reports'
  grants, or each owner about who holds what they own, optionally for
  privileged accounts only; removals are tracked against later syncs.
- Access requests: the target's manager and the owners approve; fulfilment
  through the connector where a system allows whomay to make changes, or
  by hand with the next sync as proof.
- Leaver cases: when the people source drops someone, every account and
  grant they still hold anywhere becomes a case, each item handed to the
  owner that answers for it. Whomay revokes where it may, people report
  what they removed by hand or keep on purpose, and each sync confirms
  what is gone until the case closes itself.
- Notifications: reviewers, approvers and owners are told by email when
  something waits on them, requesters how it went; without mail configured
  the messages are still recorded under Admin.
- Connectors in the image: JumpCloud, Microsoft Entra ID (`baton-ms365`,
  with managers, titles and departments read from Microsoft Graph, which
  the connector leaves out), Slack (`baton-slack`) and the Baton demo. Any
  other Baton connector binary works too.
- Single sign-on through the organisation's OpenID Connect provider
  (JumpCloud, Entra ID, Okta and the like), creating a viewer login for
  anyone the people source knows. Roles stay whomay's to give.
- Scheduled syncs per system, with stale warnings, plus manual runs.
- A web console with local login and two roles (admin, viewer): systems and
  their syncs, people, accounts, resources, grants, and for any account or
  resource the answer to "who may, and how", every path direct and through
  groups, as a table and as a graph. Reviews, requests and leaver cases
  live together under Workflows, with one list of everything waiting on
  the signed-in person. Admins add systems from a connector catalogue that
  knows what each connector needs and checks the server has it, define
  types for other Baton connectors, and manage schedules, users and
  manual person links from the console.

See `docs/research/` for the landscape and design, and `docs/adr/` for
decisions.

## Layout

```
crates/whomay-core       domain model and pure derivations (no I/O)
crates/whomay-db         Postgres pool, migrations, queries, audit hash chain
crates/whomay-api        HTTP API (axum) and OpenAPI document
crates/whomay-connector  connector contract, observation types, Baton gRPC host
crates/whomay-sync       runs connectors and ingests what they observe
crates/whomay-server     the server binary (also the `sync` command line)
crates/whomay-agent      the deployable agent binary (placeholder)
connectors/              native Rust connectors, one crate each (none yet)
migrations/              plain SQL, applied by the server on start
web/                     the console: TypeScript, React, Vite
docs/adr                 architecture decision records
docs/research            background research
```

## Quick start: Docker

```sh
cp .env.example .env            # set WHOMAY_BOOTSTRAP_ADMIN_PASSWORD and JUMPCLOUD_BATON_API_KEY
docker compose up --build -d    # Postgres + whomay on http://127.0.0.1:8080; sign in as admin
docker compose run --rm server sync --system jumpcloud --name JumpCloud --connector baton-jumpcloud --identity-source --every 3600
open http://127.0.0.1:8080
```

`--identity-source` makes JumpCloud the source of people; `--every 3600`
syncs it hourly; `--provisioning` would let whomay grant and revoke there
(off by default). All three can be changed later under Admin, where the
privileged account pattern for the system is set too. More users:
`docker compose run --rm server user create --username alice --role viewer --password …`.

To see the console with data before you have a JumpCloud key, sync the
demo connector that ships in the image: `docker compose run --rm server sync
--system demo --name "Baton demo" --connector baton-demo`.

JumpCloud notes: use an API key created inside the organisation you are
syncing, with a read-only admin role. A multi-tenant portal key can list
users once you add `--arg --org-id=<id>` to the sync command, but JumpCloud
refuses the admin-user lookup the connector makes for every user when the
organisation comes from a header, so such syncs fail with 403.

The `sync` command registers the system (once) and runs one full sync,
printing a report of what was new, changed and closed. After that,
`POST /api/v1/systems/jumpcloud/sync` runs it again in the background.

Connector secrets never go in the database. A system's `BATON_*` settings
are read from the server's environment with the upper-cased slug as prefix:
`JUMPCLOUD_BATON_API_KEY` reaches `baton-jumpcloud` as `BATON_API_KEY`.
Under Admin, Systems the form for a new system is built from the connector
you pick: it lists the variables that connector reads and shows whether
each is set, offers the connector's options, and allows provisioning only
where the connector can do it. Admin, Connectors lists what the image
ships, with versions, and lets you define a type for any other Baton
connector (its binary, the variables it reads, its flags) so systems using
it get the same form. ADR-0013.

## Microsoft Entra ID

Register an application in Entra (App registrations, New registration,
no redirect URI), add a client secret, and under API permissions grant
these **application** permissions for Microsoft Graph, then press "Grant
admin consent": `User.Read.All`, `Group.Read.All`, and
`RoleManagement.Read.Directory`. To let whomay add and remove members
(provisioning), use `Group.ReadWrite.All` and `RoleManagement.ReadWrite.Directory`
instead. Then:

```sh
# in .env
ENTRA_BATON_MS365_TENANT_ID=<directory (tenant) id>
ENTRA_BATON_MS365_CLIENT_ID=<application (client) id>
ENTRA_BATON_MS365_CLIENT_SECRET=<the secret's value>

docker compose run --rm server sync --system entra --name "Entra ID" --connector baton-ms365 --identity-source --every 3600
```

The connector syncs users, groups and directory roles. It does not
report who manages whom, or titles and departments, so after each sync
whomay reads those from Graph with the same credentials (`User.Read.All`
covers it) and the org chart fills in from Entra's manager field. Set
`"graph_profile": false` in the system's config to turn that off. Drop
`--identity-source` when JumpCloud or another directory remains the
source of people; Entra accounts are then matched to them by email.

## Slack

Create a Slack app (api.slack.com, Create New App, from scratch) in the
workspace, give its bot these scopes under OAuth & Permissions, install
it to the workspace, and copy the Bot User OAuth Token: `users:read`,
`users:read.email`, `users.profile:read`, `team:read`, `usergroups:read`,
`channels:read`, `channels:join`, `groups:read`. Then:

```sh
# in .env
SLACK_BATON_TOKEN=xoxb-…

docker compose run --rm server sync --system slack --name Slack --connector baton-slack --every 3600
```

The connector syncs users, the workspace, user groups (the @handles) and
workspace roles (primary owner, owner, admin), so admins show up as
grants an owner campaign can ask about. Slack accounts are matched to
people by email; single-channel and multi-channel guests who are not in
the people source appear under People as accounts with no person, which
is the list of contractors and clients worth a look. Channel membership
is not synced: the connector's README mentions channels, but the current
release has no channel resource type. On a Business+ plan, a user token
with the admin scopes in `SLACK_BATON_BUSINESS_PLUS_TOKEN` adds Business+
roles and, with SSO, identity-provider groups.

## Quick start: from source

```sh
docker compose up -d db
cp .env.example .env
cargo run -p whomay-server                       # API on 127.0.0.1:8080
cargo run -p whomay-server -- sync --system demo --connector /path/to/baton-demo
cd web && npm install && npm run dev             # console on http://127.0.0.1:5173
```

Any Baton connector binary works in place of `baton-demo`; release tarballs
are on each `ConductorOne/baton-*` GitHub repo. Without `DATABASE_URL` the
server still starts and serves `/healthz` and the OpenAPI document.

## Notifications and sign-in

Both are configured in the server's environment (see `.env.example`).

Mail: `WHOMAY_SMTP_URL` (such as `smtps://user:pass@mail.example.com:465`,
or `smtp://host:587` which upgrades with STARTTLS), `WHOMAY_MAIL_FROM`, and
`WHOMAY_BASE_URL` so each message can link to the right page. A person is
written to at their primary email; a console user at their own email if
one is set under Admin, else their person's. Without an SMTP URL nothing
is sent; the messages are recorded and shown under Admin, Notifications.

Single sign-on: register whomay as an OpenID Connect application at your
identity provider with redirect URI `<WHOMAY_BASE_URL>/api/v1/auth/oidc/callback`
and scopes `openid email profile`, then set `WHOMAY_OIDC_ISSUER` (the
provider's issuer URL, which must serve `.well-known/openid-configuration`),
`WHOMAY_OIDC_CLIENT_ID`, `WHOMAY_OIDC_CLIENT_SECRET` and, for the button,
`WHOMAY_OIDC_NAME`. Who gets in: a user already tied to the provider, else
one whose email (or whose person's) matches, else anyone the people source
knows by that email, who becomes a viewer linked to their person. Set
`WHOMAY_OIDC_AUTO_CREATE=false` to admit existing users only. Password
sign-in stays as a fallback.

## API

`GET /api/v1/openapi.json` describes everything. The useful routes:

| Route | What |
|---|---|
| `GET /api/v1/systems` | systems, counts, last sync |
| `GET /api/v1/systems/{slug}/syncs` | sync runs with their reports or errors |
| `POST /api/v1/systems/{slug}/sync` | run a sync in the background |
| `GET /api/v1/systems/{slug}/accounts` | current accounts |
| `GET /api/v1/systems/{slug}/grants?limit=` | current grants, newest first |
| `GET /api/v1/systems/{slug}/resources?type=` | current resources, optionally of one type |
| `GET /api/v1/accounts/{id}/access` | direct grants plus effective access with every path, direct and through groups |
| `GET /api/v1/resources/{id}` | a resource's entitlements and who holds each, with every path |
| `GET /api/v1/search?q=` | people, accounts and resources by name, identifier, login or email |
| `GET /api/v1/people`, `/people/{id}` | people and their accounts across systems; `?status=deprovisioned` for leavers |
| `GET /api/v1/accounts/orphans` | accounts linked to nobody |
| `GET /api/v1/connectors`, `/connectors/check` | connector types, whether each binary is present and which settings the environment carries (admin) |
| `POST /api/v1/connectors`, `PUT`/`DELETE /connectors/{id}` | define, change or remove an organisation's own connector type (admin) |
| `GET /api/v1/leavers`, `/leavers/{id}`, `/leavers/mine` | leaver cases, their items, and the items waiting on the signed-in user |
| `POST /api/v1/leavers/items/{id}/act`, `…/revoke`, `/leavers/{id}/revoke-all`, `/leavers/{id}/close` | report a hand removal or keep an item; revoke through the connector; close a case (admin) |
| `PUT /api/v1/accounts/{id}/identity` | link or unlink an account by hand (admin) |
| `GET /api/v1/overview` | headline numbers |
| `POST/PUT /api/v1/systems…`, `/users…`, `/auth/…` | registration, schedules, users, login |

Every route except health, version, the OpenAPI document and login needs a
session cookie from `POST /api/v1/auth/login`.

## Developing

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Two integration tests are skipped unless their environment is set:
`DATABASE_URL` for the Postgres ingest test, and `WHOMAY_BATON_DEMO` (path
to a `baton-demo` binary) for the connector host test. CI sets both.

After an API change, refresh the frontend's types and commit the result:

```sh
cargo run -p whomay-server -- openapi > web/openapi.json
cd web && npm run gen:api && npm run build
```

## Licence

Apache-2.0. See `LICENSE` and ADR-0005.
