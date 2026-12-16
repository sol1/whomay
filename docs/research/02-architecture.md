# 02 — Choices to get there

Recommendations, with the reasoning, for a Rust + PostgreSQL + web AGS.
Crate versions were read from crates.io on 2026-12-16.

## 1. Positioning: governance layer, not another IdP

Be the system of record for *who has what, why, since when, and who said so*
across every system, and the place where that access is requested, approved,
reviewed and revoked. Authentication stays in Okta, Entra, Google, Keycloak,
Kanidm, AD. Do not build login, MFA, or SSO for other apps. midPoint's
breadth is the feature checklist; the IdPs are integration targets.

## 2. Do not write the connectors: drive Baton over gRPC

ConductorOne's Baton is Apache-2.0 and has 160 connector repos, each a Go
binary built on `baton-sdk` that emits resource types, resources,
entitlements and grants. A connector can be consumed two ways:

- **One-shot file.** The binary writes `sync.c1z`; the `baton` CLI
  (`cmd/baton` in `baton-sdk`) reads it and prints resources, entitlements
  and grants with `-o json`. Until May 2026 a c1z was a zstd-compressed
  SQLite database. SDK PR #874 (2026-05-27) replaced it with the v3 format:
  a protobuf manifest plus a zstd tarball of a Pebble checkpoint directory.
  Pebble is Go-only and the SDK now refuses v1 files, so a Rust c1z reader
  is no longer sensible.
- **gRPC service.** Every SDK connector can run as a long-lived server. The
  parent spawns the binary, passes a base64 protobuf `ServerConfig` (TLS
  material) on stdin, hands it a listener as an inherited file descriptor
  (`BATON_CONNECTOR_SERVICE_LISTENER_FD`), and dials it with mTLS. This is
  how ConductorOne's own platform drives connectors (`pkg/cli/commands.go`
  and `internal/connector/connector.go` in the SDK). The service is
  `ConnectorService` in `proto/c1/connector/v2/` (`connector.proto`,
  `resource.proto`, `entitlement.proto`, `grant.proto`, `action.proto`,
  `ticket.proto`, `event_feed.proto`, `config.proto`): list calls for
  resource types, resources, entitlements and grants, plus grant/revoke,
  account creation, actions, ticketing and event feeds.

Decision (ADR-0004): whomay speaks the gRPC service and never parses c1z. A
Baton host in `whomay-connector` spawns the binary, pages the four list
calls and emits the same observations a native connector does. Protos are
vendored at a pinned SDK tag and built with `tonic-build`. c1z files are
accepted only as an offline import by shelling out to `baton -o json`.

Native Rust connectors fill the gaps and go deeper where it matters: Baton
only does full-sync polling, so webhook or delta-driven updates from a
primary IdP are native work. Coverage for the first targets, checked
2026-12-16:

| Target | Path | Notes |
|---|---|---|
| JumpCloud | `baton-jumpcloud` | users, groups, apps, roles |
| Entra ID | native, Microsoft Graph | no dedicated Baton connector; `baton-azure-infrastructure` covers Entra users, groups, enterprise apps and directory roles alongside Azure RBAC and is a fallback |
| Authentik | native, REST API | no Baton connector |
| AWS | `baton-aws` | IAM, Identity Center, Organizations, role trust |
| Active Directory | `baton-ldap` now, native `ldap3` in the agent later | sync reads AD; only its create-group action refuses AD |

Also accept Veza OAA JSON and SCIM 2.0 push as ingest formats so people with
existing feeds can start without a connector.

Risk: the gRPC mode is ConductorOne's internal contract, not a published
stability promise, and the file format has already changed once. Pin the
SDK tag, keep Baton behind the connector trait, run CI against pinned
connector binaries, and own native connectors for whatever is core.

## 3. Domain model (the decision that matters most)

Use the Baton/Veza-shaped model; it is what every commercial product
converged on:

- **Identity**: a person, service account or bot. Lifecycle state
  (joiner/mover/leaver) from the HR or IdP source of truth. Manager, org
  unit, employment dates.
- **System**: an integrated application or platform. Owns **resource types**
  and a tree of **resources** (org, project, repo, database, group).
- **Account**: an identity's presence in a system. Can be orphaned (no
  identity) or unmatched; correlation rules link accounts to identities.
- **Entitlement**: a grantable thing on a resource: group membership, a role,
  a permission, a licence.
- **Grant**: principal (account, group, role) → entitlement. Carries
  **provenance**: direct, inherited via group, via business role, via policy,
  via request #N; and **status**: observed, intended, pending, revoked.
- **Business role**: a bundle of entitlements across systems, assignable by
  policy or request.
- **Policy**: birthright rules, separation-of-duties rules, expiry rules,
  risk rules. Written in Cedar (see section 6).
- **Request**, **approval**, **certification campaign**, **review item**,
  **decision**, **evidence**.

Two properties on top of that model:

- **Observed versus desired.** Every sync produces observations. Policies and
  roles produce the desired state. The diff is drift, and drift drives
  reconciliation, alerts and auto-revoke. midPoint calls the observed side
  "shadows". Keep both; never overwrite one with the other.
- **Bitemporal facts.** Every grant, membership and attribute has
  `valid_from`/`valid_to` (when it was true in the world) and `recorded_at`
  (when the system learnt it). Auditors ask "who could read the payroll
  share on 3 March", and the answer must not depend on when the sync ran.
  Postgres `tstzrange` columns with GiST exclusion constraints do this
  without extensions.

Effective access is derived, not stored by hand: a fixpoint over group
nesting, role bundles and resource hierarchy. Store derived edges with the
path that produced them so the UI can answer "why does Dave have prod DB
admin" with the chain. Options: recursive CTEs in Postgres (fine to tens of
millions of edges) or the `ascent` Datalog crate in-process for simulation.

## 4. Storage: Postgres only

- Postgres 17+ as the single system of record. No Neo4j. Apache AGE is
  optional later (its project velocity is low, so do not depend on it).
- Graph queries: recursive CTEs for the stored graph; an in-memory
  `petgraph` projection per organisation for simulation and for serving the
  explorer. Rebuild from Postgres on start and on change events.
- Audit log: append-only, partitioned by month, hash-chained rows
  (`prev_hash`, `row_hash`), written in the same transaction as the change.
  Every API mutation, every sync observation, every workflow decision.
  Exportable as JSONL and signed.
- Events: transactional outbox table feeding webhooks and internal jobs.
  Not full event sourcing; the bitemporal tables plus the audit log give the
  history without the replay complexity.
- Org trees: `ltree`. Soft-deletes: never; use `valid_to`.
- Multi-tenancy: design for an `org_id` on every row from day one even if the
  first deployments are single-tenant. Adding it later is a rewrite; adding
  row-level security later is not.

## 5. Rust stack

| Concern | Choice | Version (Dec 2026) | Why |
|---|---|---|---|
| HTTP API | `axum` + `tower` | 0.8 | De facto standard; middleware ecosystem. |
| gRPC (agents, connectors) | `tonic` + `prost` | 0.14 | Needed for Baton compatibility anyway. |
| Database | `sqlx` (Postgres) | 0.9 | Compile-time checked SQL. The schema is the product; an ORM hides it. Use `sea-orm` 2.0 only if the team strongly prefers an ORM. |
| Migrations | `sqlx migrate` or `refinery` | 0.10 | Plain SQL files in git. |
| OpenAPI | `utoipa` | 6.0 | Generates the spec the TypeScript client is built from. |
| GraphQL (optional, for the graph explorer) | `async-graphql` | 7.2 | Only if the explorer needs ad-hoc traversal queries. |
| Login | `openidconnect` | 4.1 | OIDC against the customer's IdP; no local passwords. |
| LDAP / AD | `ldap3` | 0.12 | Native AD connector. |
| SCIM | `scim_proto` (Kanidm, MPL-2.0, updated weekly) or `scim-server` (MIT, pre-1.0) | 1.12 / 0.5 | Server endpoint for inbound IdP/HR push; client for outbound provisioning. |
| Policy language | `cedar-policy` + `cedar-policy-symcc` | 4.15 / 0.9 | Birthright, SoD and risk rules as Cedar. SymCC proves equivalence and finds conflicts: the engine behind "simulate this policy change". |
| Jobs and schedules | `apalis` + `apalis-postgres` | 1.4 / 1.2 | Postgres-backed, no Redis. Syncs, campaign timers, reminders, reconciliation. |
| Outbound webhooks | own dispatcher on the outbox, or embed Svix server (MIT, Rust) | 2.11 client | Svix gives signing, retries and a delivery UI for free. |
| Graph in memory | `petgraph` | 0.8 | Simulation and path explanation. |
| Derivation (optional) | `ascent` | 0.8 | Datalog fixpoints for effective access with provenance. |
| Observability | `tracing` + `tracing-opentelemetry` | 0.34 | Traces per sync and per request. |
| TLS, secrets | `rustls`, `argon2`, `jsonwebtoken` | 0.23 / 0.6 / 12 | API keys hashed; agent mTLS. |

Workspace layout:

```
crates/
  whomay-core       domain types, derivation, simulation (no IO; unit-testable)
  whomay-db         sqlx queries, migrations, bitemporal helpers
  whomay-api        axum routes, OpenAPI, auth
  whomay-connector  connector trait, Baton proto bindings and gRPC host
  whomay-agent      the deployable agent binary
  whomay-server     wiring, config, main
web/              TypeScript frontend
connectors/       native Rust connectors, one crate each
```

## 6. Policy and simulation

- Express birthright ("everyone in Engineering gets GitHub org member"),
  SoD ("nobody holds both AP-create and AP-approve") and risk flags as Cedar
  policies over the domain model's entities. Cedar's schema makes policies
  validated at save time.
- Simulation has two halves: (a) structural what-if on the in-memory graph
  (add/remove a grant, role or group edge; recompute effective access; diff;
  evaluate SoD on the result), and (b) policy what-if with SymCC (is the new
  policy set equivalent, more permissive, or conflicting; show
  counterexamples). Both run without touching the database.
- Commercial products call this "impact analysis" and midPoint calls it
  "simulations". Ship (a) first; it is what reviewers want.

## 7. Agents and connectors

- One `whomay-agent` binary. Deployed next to things the server cannot reach
  (AD, on-prem databases, private networks). Outbound-only mTLS gRPC to the
  server; polls for jobs; streams observations back. The server runs the
  same code in-process for SaaS targets.
- Connector kinds behind one trait: native Rust; Baton subprocess (gRPC);
  WebAssembly component via `wasmtime` later, for sandboxed third-party
  connectors.
- Sync strategy: full snapshot and diff on a schedule (this is what Baton
  does and what makes drift detection trustworthy), plus incremental updates
  from source webhooks (Okta event hooks, Entra change notifications,
  Google Workspace push, GitHub org webhooks) applied between snapshots.
- Every observation records `source`, `sync_id`, `observed_at`, so a bad
  sync can be rolled back as a unit.

## 8. APIs, both directions

Upstream (things talking to the AGS):

- REST with OpenAPI, versioned under `/api/v1`. Generated TypeScript client.
- SCIM 2.0 server endpoint so HR systems and IdPs can push identities
  without a connector.
- Ingest endpoints accepting Veza OAA JSON and `baton -o json` exports.
- Webhook receivers for source systems.
- An MCP server (Discord Access added one in 2026); AI agents are now a
  consumer of "who has what" and "request access to X".
- Postgres read-only role with stable views for BI tools (Grafana, Metabase)
  instead of building every report in-house.

Downstream (the AGS acting on the world):

- Provisioning via Baton grant/revoke, SCIM client, LDAP, and native
  connectors.
- Signed webhooks for every event type (grant observed, request approved,
  campaign closed, SoD violation).
- Ticketing adapters (Jira, ServiceNow) for systems that are provisioned by
  humans; the ticket number becomes the grant's provenance.
- Notifications: email, Slack, Teams.

## 9. Governance features (the enterprise checklist)

- Access requests: catalogue of requestable roles and entitlements, approval
  chains (owner, manager, security), SoD pre-check, time-bound and
  just-in-time access with automatic revoke, emergency access with
  post-hoc review.
- Certification campaigns: scoped by application, owner, manager, role or
  risk; reviewer delegation and escalation; bulk decisions with
  justification; auto-revoke on deny; evidence pack export (PDF/CSV/JSONL)
  for auditors.
- Lifecycle: joiner/mover/leaver driven by HR; mover re-evaluation of
  birthright; leaver deprovisioning across every system with a
  completeness report.
- Hygiene: orphan accounts, dormant access (last-used from source logs),
  privileged access inventory, shared accounts, service accounts with
  owners.
- Reporting: who has what, what changed since, SoD violations, campaign
  status, privileged users, access by system. Saved and scheduled.
- Graph explorer: identity → account → entitlement → resource paths with
  "why" explanations; filters by system, risk, provenance.
- Audit trail as in section 4, with retention policy and export.

## 10. Frontend

Recommendation: **TypeScript** (React + Vite, TanStack Query and Table,
Cytoscape.js or Sigma.js for the graph, client generated from the OpenAPI
spec). Reasons: the graph visualisation and data grid libraries that an
enterprise console needs are JavaScript; frontend contributors are easier to
find; Discord Access uses the same split successfully.

If single-language Rust is a hard requirement, Leptos 0.8 (client-side
rendered, calling the same API) is the mature choice; Dioxus 0.7 second.
Topcoat (tokio-rs, server-rendered, 0.12, labelled experimental by its own
README) is worth watching but not for this yet. Any of these would wrap
Cytoscape through `wasm-bindgen` anyway.

## 11. Licence and project governance

- **Apache-2.0** for the core and connectors. It matches Baton, Cedar,
  Cartography and Syncope, so contributions flow both ways. midPoint's EUPL
  is part of why it never grew a connector ecosystem.
- AGPL-3.0 is the alternative if preventing SaaS forks matters more than
  adoption. Open-core (Apache core, commercial add-ons) is viable later
  without relicensing, as long as contributors sign a DCO (not a CLA; CLAs
  depress contributions).
- Assumption behind this: revenue is support, hosting and integration work,
  which fits a services business better than a licence moat.

## 12. Sequencing

1. **Inventory first.** Schema, bitemporal grants, the Baton gRPC host
   driving `baton-jumpcloud`, a native Entra ID connector over Microsoft
   Graph, identity correlation, "who has what" UI and the graph explorer.
   This alone is more than any open source project offers today.
2. **Trust.** Audit log, reporting views, REST API, outbound webhooks, OIDC
   login, RBAC inside the AGS itself.
3. **Act.** Requests and approvals, time-bound access, provisioning through
   Baton grant/revoke and SCIM, ticketing fallback.
4. **Govern.** Certification campaigns, Cedar policies, SoD, structural
   simulation, leaver completeness.
5. **Scale out.** Agent binary, native Rust connectors for AD/LDAP and
   databases, SymCC policy simulation, MCP server, role mining.

Connector order across the phases: JumpCloud, Entra ID, Authentik, AWS,
Active Directory (section 2).

## Open decisions to confirm

- TypeScript frontend versus pure Rust (section 10).
- Apache-2.0 versus AGPL (section 11).
- Whether the first deployments are single-tenant or an MSP-style
  multi-tenant service (section 4). It changes the auth model and the UI.
