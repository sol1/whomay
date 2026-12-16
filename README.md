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
- A web console: systems and their syncs, accounts, resources, grants, and
  for any account or resource the answer to "who may, and how", every path
  direct and through groups, as a table and as a graph.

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
cp .env.example .env            # put JUMPCLOUD_BATON_API_KEY=... in it
docker compose up --build -d    # Postgres + whomay on http://127.0.0.1:8080
docker compose run --rm server sync --system jumpcloud --name JumpCloud --connector baton-jumpcloud
open http://127.0.0.1:8080      # or: curl -s localhost:8080/api/v1/systems | jq
```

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
| `GET /api/v1/search?q=` | accounts and resources by name, identifier, login or email |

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
