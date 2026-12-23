# whomay

**Who may do what, and why.**

[![ci](https://github.com/sol1/whomay/actions/workflows/ci.yml/badge.svg)](https://github.com/sol1/whomay/actions/workflows/ci.yml)

whomay is an access governance system: the record of which people and
services may use which systems, why they may, who said so, and whether
they still should. It syncs the facts out of identity providers and
applications, keeps the history of every account and grant, builds the
people and org chart behind the accounts, and runs the governance work
on top: joiners, movers, leavers and suspensions as cases, access
reviews, access requests, and reports.

**Status: 1.0.0.** It is in daily use at Sol1 against JumpCloud,
Microsoft Entra ID and Slack. It has the bones and the working parts:
syncing, people, apps, owners, the four lifecycle workflows, reviews,
requests and reports. It is young, so expect the console and the API to
grow between minor versions. Migrations only ever move forward, and a
newer image always upgrades an older database.

![The front page of the console: search, a tile per workflow, and what waits on you](docs/screenshots/home-top.png)

## What it does

- **Syncs any [Baton](https://github.com/ConductorOne/baton-sdk)
  connector.** Baton is ConductorOne's open source connector framework,
  with over 160 connectors as Go binaries. whomay drives them over their
  gRPC service and records resource types, resources, accounts,
  entitlements and grants, with history. JumpCloud, Microsoft Entra ID,
  Slack and a demo connector ship in the image; any other Baton binary
  works too.
- **Apps.** What people get access to, as you name it: Droids, Slack,
  the VPN certificate. Each app is backed by what the sources show about
  it (an SSO application, a licence, a group's membership, every account
  in a source) or by nothing at all when nobody syncs it, and whomay
  derives who holds it. Sources show applications and licences as
  suggested apps, one click to accept. A network control (Knocknoc, a
  VPN, a zero-trust product) is a source too, and an app behind one
  shows who may connect as well as who may log in.
- **People, not just accounts.** One source is the people source; its
  human accounts become people, and accounts everywhere else are matched
  to them by email. Reporting lines come from the source's manager
  field, titles and departments with them. Accounts nobody owns and
  people who have left but still hold something are first-class lists.
- **Privileged accounts.** A per-source pattern marks a person's admin
  alter ego, which joins the person behind their regular account and is
  reviewed and requested on its own terms.
- **Owners.** Who answers for each app, source, resource and entitlement,
  from connectors' ownership grants or set by hand.
- **The lifecycle as cases.** A joiner case lists what a new starter
  should get, copied from a colleague, a bundle or their peers, before
  day one; a mover case is the difference between what someone holds
  and the new role; a leaver case hands everything a departed person
  still holds to the people who can remove it; a suspension is a
  checklist to cut what connects and disable accounts while someone is
  away, reversed when they are back. Every item is handed to the person
  who answers for it and clears when a later sync shows it done. The
  front page is the work: a tile per workflow with what waits.
- **Reviews, requests and reports.** Access reviews ask managers or
  owners to keep or remove each grant. Access requests go to the
  target's manager and the owners, and are fulfilled through the
  connector where a source allows it. Reports table who holds what,
  privileged accounts, accounts with no person, leavers, sources and
  review outcomes, with a CSV download that is written to the audit log.
- **Who may, and how.** For any account or resource, every path to
  access, direct and through groups, as a table and as a graph.
- **A console** with local login and single sign-on through your OpenID
  Connect provider. Three roles: admin configures, operator runs
  governance, viewer reads and acts on their own queue. Groups map the
  provider's groups to those roles.
- **Everything configured in the console**, stored encrypted where it is
  secret. Only the database connection lives in the environment.
- **An append-only audit log**, hash chained.

## Quick start

You need Docker with Compose. The compose file starts the published
image with a Postgres beside it, and it works on its own:

```sh
mkdir whomay && cd whomay
curl -fsSLO https://raw.githubusercontent.com/sol1/whomay/main/docker-compose.yml
docker compose pull
docker compose up -d
```

Or clone the repository and run the same two commands in it. Pull
before the first `up`: the compose file can also build the image from a
checkout, and without one beside it there is nothing to build.

Open http://127.0.0.1:8080. The first visit asks you to create the
admin login. Then, under Admin, Sources, add a source: pick a connector,
and the form asks for exactly what that connector needs and walks you
through the steps at the provider (an Entra app registration with its
Graph permissions, a Slack app manifest to paste, a JumpCloud API key).
Tick "People source" on the source that knows who your people are,
choose a schedule and press Sync now. Once it has synced, Apps lists
what it found as suggestions; accept the ones people would recognise.

To upgrade, `docker compose pull && docker compose up -d` again: the
new server applies its migrations on start. To build the image from
source instead of pulling it, use `docker compose up --build -d`. The compose file binds the console to
127.0.0.1 only; put a TLS-terminating reverse proxy in front of it to
serve it to others, and set the base URL under Admin, Settings.

Secrets you enter in the console are encrypted under a key the server
writes to its data volume on first start. **Back up that volume with
the database**, or provide your own key as `WHOMAY_SECRET_KEY` (64 hex
digits) so the backup of the database alone is enough.

No credentials to hand? Add a source with the Baton demo connector to
see the console with data.

## Connectors

| Source | Connector | Reads | Writes |
|---|---|---|---|
| JumpCloud | `baton-jumpcloud` | users, user groups, applications, directories | no |
| Microsoft Entra ID | `baton-ms365`, plus Microsoft Graph for managers and profiles | users, groups, directory roles, licences | group and role members, when enabled |
| Slack | `baton-slack` | users with guest and admin flags, workspace, user groups, workspace roles | no |
| Knocknoc | `baton-knocknoc` | users, groups, knocs with their targets, agents; a network control | no |
| Demo | `baton-demo` | a fabricated tenant | no |

Setup for each, including the permissions to grant and the pitfalls, is
in [docs/connectors.md](docs/connectors.md) and in the source form
itself. Any other Baton connector can be added under Admin, Connectors
by describing its binary and the variables it reads; the source form
then follows that description. See ADR-0013.

## Configuration

Admin, Settings holds the base URL, the mail server (so reviewers,
approvers and owners are told when something waits on them) and single
sign-on (issuer, client id and secret, and the groups claim that maps
to whomay's roles). Each takes effect without a restart.

The environment is a fallback for deployments that prefer it. See
[.env.example](.env.example) for the variables: the database URL, the
listen address, the data directory and secret key, and optional
fallbacks for every console setting and connector variable.

## API

Everything the console does goes through the HTTP API, described at
`/api/v1/openapi.json`. The routes worth knowing are listed in
[docs/api.md](docs/api.md). Every route but health, version, the OpenAPI
document and login needs a session cookie.

## Supporting whomay

whomay is free software and Sol1 means to keep building it. The console
asks each installation's admins for $50, once, for life, and gives a
key in return that makes the ask go away. You can also choose to be
reminded in a month, or never asked again; both are honoured, and both
can be changed later under Admin, Settings. A quiet line under the
Admin heading stays whatever you answered, with a link to help from
Sol1 and a way back to paying. The key is checked offline
against a public key in the build, so nothing phones home and nothing
stops working without one. ADR-0017 explains. Keys come from
[whomay.dev/support](https://whomay.dev/support).

## Documentation

- [docs/concepts.md](docs/concepts.md): how whomay thinks: sources,
  accounts and grants with history, people, apps and backings, owners,
  evidence.
- [docs/workflows.md](docs/workflows.md): the work: joiner, mover,
  leaver and suspension cases, bundles, reviews, requests, reports.
- [docs/administration.md](docs/administration.md): running it: the
  first admin, roles and sign-in, mail, sources, secrets and backups,
  upgrades, the command line.
- [docs/connectors.md](docs/connectors.md): setting up JumpCloud, Entra
  ID, Slack and Knocknoc.
- [docs/api.md](docs/api.md): the API routes.
- [docs/support-keys.md](docs/support-keys.md): the honesty box.
- [docs/support-keys.md](docs/support-keys.md): issuing support keys.
- [docs/adr](docs/adr): architecture decision records. Read these before
  changing how something works; they say why it works that way.
- [docs/research](docs/research): the landscape and the design notes the
  project started from.

## Developing

Rust 1.85 or later, Node 22, and Docker for Postgres.

```sh
docker compose up -d db
cp .env.example .env
cargo run -p whomay-server                       # API on 127.0.0.1:8080
cd web && npm install && npm run dev             # console on http://127.0.0.1:5173
```

Before sending a change:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # DATABASE_URL and WHOMAY_BATON_DEMO enable the integration tests
```

After an API change, regenerate the frontend's types and commit both
files; CI checks they match the server:

```sh
cargo run -p whomay-server -- openapi > web/openapi.json
cd web && npm run gen:api
```

[CONTRIBUTING.md](CONTRIBUTING.md) has the rest. Security problems go
through [SECURITY.md](SECURITY.md), not the issue tracker.

## Layout

```
crates/whomay-core       domain model and pure derivations (no I/O)
crates/whomay-db         Postgres pool, migrations, queries, settings, audit hash chain
crates/whomay-api        HTTP API (axum) and OpenAPI document
crates/whomay-connector  connector contract, observation types, Baton gRPC host
crates/whomay-sync       runs connectors, ingests, correlates people, delivers mail
crates/whomay-server     the server binary, also the command line
crates/whomay-agent      the deployable agent binary (placeholder)
migrations/              plain SQL, applied by the server on start
web/                     the console: TypeScript, React, Vite
docs/                    decisions, research, guides
```

## Thanks

Clayton Chin Quan, for his input and inspiration. Mick from
[The Confluencial](https://www.tiktok.com/@the.confluencial), for his
funny TikToks, one of which became the joiner case.

## Licence

GNU Affero General Public License, version 3. See [LICENSE](LICENSE)
and [ADR-0016](docs/adr/0016-licence-agpl.md) for why: whomay is open
source, and anyone who runs a modified copy for others must share
those changes.
