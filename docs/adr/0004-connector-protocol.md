# ADR-0004: Drive Baton connectors over gRPC

Status: Accepted (2026-12-16, revised the same day: gRPC first, c1z dropped)

## Context

Connectors are the largest cost in any governance product. ConductorOne's
Baton SDK and its 160 connector repositories are Apache-2.0. Each connector
is a Go binary built on `baton-sdk` that walks a target system and emits
resource types, resources, entitlements and grants, and can provision
(grant and revoke), create accounts, open tickets and run actions.

A Baton connector can be consumed two ways:

1. **One-shot file.** The binary writes `sync.c1z`. The `baton` CLI
   (`cmd/baton` in `baton-sdk`; the old `ConductorOne/baton` repo is
   retired) reads it and prints resources, entitlements, grants and
   principals, with `-o json` for machine output.
2. **gRPC service.** The SDK can run any connector as a long-lived server.
   The parent spawns the binary, passes a base64 protobuf `ServerConfig`
   with TLS material on stdin, hands it a listener as an inherited file
   descriptor (`BATON_CONNECTOR_SERVICE_LISTENER_FD`), and dials it with
   mTLS. The service is `ConnectorService` in `proto/c1/connector/v2/`.
   This is how ConductorOne's own platform drives connectors
   (`pkg/cli/commands.go`, `internal/connector/connector.go`).

The first version of this ADR chose path 1 first because a c1z was a
zstd-compressed SQLite database that Rust could read with `rusqlite`. That
is no longer true. SDK PR #874 (2026-05-27) introduced the v3 format: magic
`C1Z3\0`, a protobuf manifest, and a zstd tarball of a Pebble checkpoint
directory. Pebble is a Go-only storage engine. The SDK now returns
`ErrV1Unsupported` for v1 files and tells users to convert with
`baton to-pebble`. Every connector built on a current SDK writes v3.

Coverage for the first five target systems, checked 2026-12-16:

| Target | Baton connector | Syncs |
|---|---|---|
| JumpCloud | `baton-jumpcloud` | users, groups, apps, roles |
| Entra ID | none dedicated | `baton-azure-infrastructure` covers Entra users, groups, enterprise applications and directory roles alongside Azure subscriptions and RBAC; needs a Graph app registration with `Directory.Read.All`, PIM data needs a P2 licence |
| Authentik | none | |
| AWS | `baton-aws` | IAM users, groups, roles, policies; Identity Center users, groups, permission sets and assignments; Organizations accounts; role trust |
| Active Directory | `baton-ldap` | users and groups; reads `userAccountControl` for enabled state; only its create-group action refuses AD |

## Decision

whomay drives Baton connectors over the gRPC service and never parses c1z.

- `whomay-connector` vendors `proto/c1/connector/v2/*.proto` from a pinned
  `baton-sdk` tag, with their LICENSE and NOTICE, and builds them with
  `tonic-build` behind a `baton` cargo feature.
- A Baton host in `whomay-connector` implements `Connector`: it spawns the
  connector binary the way the SDK does, pages `ListResourceTypes`,
  `ListResources`, `ListEntitlements` and `ListGrants`, and emits the same
  `Observation`s a native connector does. Provisioning, ticketing, actions
  and event feeds use the same channel later.
- c1z is accepted only as an offline import, by shelling out to
  `baton -o json` on the file. No c1z reader is written in Rust.
- Native Rust connectors implement `Connector` directly. They are used where
  Baton has no connector (Entra ID over Microsoft Graph, Authentik over its
  REST API) and where whomay wants more than Baton's full-sync polling, such
  as webhook or delta-driven updates from a primary IdP.
- Connector order: JumpCloud (Baton), Entra ID (native), Authentik (native),
  AWS (Baton), Active Directory (`baton-ldap`, then native `ldap3` in the
  agent for Windows-side deployment).

Baton's data model (resource type with traits, resource, entitlement,
grant, principal that may itself be a resource) is therefore also whomay's.
The deployable agent is the same connector host, run out-of-band and
connecting outbound to the server over mTLS gRPC.

## Consequences

- The Go toolchain is not needed to build whomay. Connector binaries are
  shipped alongside the agent or fetched as pinned releases from the
  connector repos or their container images. Each release of whomay names
  the connector versions it was tested with.
- The gRPC mode and its spawn handshake are ConductorOne's internal
  contract, not a published stability promise, and the file format has
  already changed once. The SDK tag is pinned, Baton stays behind the
  connector trait, and CI runs the host against pinned connector binaries.
  If Baton became unusable whomay would lose the long tail of connectors,
  not the product.
- The listener handoff is Unix file-descriptor passing. The SDK has a
  Windows service path too; what the agent must do to host a Baton
  connector on Windows is unverified and is a task for the agent milestone.
- Every sync carries `source`, `sync_id` and `observed_at`, so a bad run
  from either kind of connector can be rolled back as a unit.
