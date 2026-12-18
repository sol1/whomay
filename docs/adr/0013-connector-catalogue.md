# ADR-0013: A connector catalogue

Status: Accepted (2026-12-18)

## Context

Registering a system meant typing a binary name, remembering which
`BATON_*` variables that connector reads, and finding out at the first
sync whether they were set. The console knew nothing about connectors
beyond a hint under the binary field that grew a clause per connector.
Whomay ships four connectors and ConductorOne publishes well over a
hundred more; organisations will also want sources that have no Baton
connector at all, reached through their own REST APIs.

## Decision

**Connector types.** A type says how a connector runs and what it needs:
a binary, whether it can be the source of people, whether it can grant
and revoke, and its settings. A setting has a kind: a secret or a plain
value in the environment (`BATON_X`, read under the system's prefix), an
option or a switch on the command line (kept in `config.baton.args`), or
a boolean in `system.config` that whomay itself reads (Entra's
`graph_profile`). A type never holds a secret, only the name of the
variable that does. The built-in types are code (`whomay_db::connectors`),
so they update with the image; an organisation defines its own in the
`connector_type` table for any other Baton binary.

**The form follows the type.** The system form offers the types in a
dropdown. Environment settings are shown, not typed: the console asks the
server whether each variable is set, names only, and shows set or
missing. Options and switches become inputs, config switches checkboxes.
Provisioning is offered only where the type allows it. "Another Baton
connector" keeps the old free-form entry for a binary with no type yet.

**The machine is checked.** `GET /api/v1/connectors` says for each type
whether its binary is present, what version it answers with, and which
systems use it. `GET /api/v1/connectors/check` answers for one system's
binary and prefix. Version probes run the binary with `--version` once
per process and are cached. Values from the environment never leave the
server; only the names of variables that exist under a prefix do, and
only to admins.

**Not yet: whomay's own connectors.** A type has a `kind`, and the only
kind is `baton`. The next kind is a connector whomay implements itself,
configured rather than compiled: a REST client told where to list users,
groups and memberships, how to page, how to authenticate, and how to map
fields of each response onto whomay's accounts, resources, entitlements
and grants. It would implement the same `Connector` trait the Baton host
does, so everything after the observation sink is unchanged. The mapping
is the hard part and deserves its own ADR when it comes.

## Consequences

- Adding a built-in connector means a Dockerfile entry, a type in
  `builtin()`, and a README section; the form and the readiness checks
  come for free.
- `system.config` is unchanged: the type only decides how the form reads
  and writes `baton.args` and the config switches. Systems registered
  before this change show up under their type, matched on the binary's
  file name.
- Deleting an organisation's type does not touch its systems; they keep
  running as plain Baton connectors and the form falls back to "another
  Baton connector" for them.
- The check endpoint lets an admin learn which `BATON_*` names exist
  under any prefix. That is names of connector settings, not values, and
  admins already configure the deployment; it is accepted.

## Alternatives considered

- **Keep the free-form field.** It works for someone who has read the
  connector's README and `.env.example`. It does not scale to a hundred
  connectors or to admins who did not write the deployment.
- **Store secrets through the console.** It would make the form complete
  but needs a secret store, encryption at rest and an audit of who read
  what. Environment variables are crude and honest; a secret store is a
  separate decision.
- **Discover settings from the binary.** Baton connectors print their
  flags with `--help`, but not which are required or what they mean, and
  parsing help text is fragile. A declared type is small and reliable.
