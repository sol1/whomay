# ADR-0006: Bitemporal facts, observed versus desired state

Status: Accepted (2026-12-16)

## Context

Auditors ask "who could read the payroll share on 3 March", and the answer
must not depend on when a sync happened to run. Governance means comparing
what systems actually grant with what policy says they should.

## Decision

- Every fact row (identity, resource, account, entitlement, grant) carries
  `validity tstzrange` (business time) and `recorded_at` (transaction time).
  Rows are never deleted; validity is closed. Uniqueness is enforced with
  GiST exclusion constraints over validity.
- Grants have a `status`: `observed` (seen by a sync), `intended` (expected
  by policy or role), `pending`, `revoked`. Observed and intended are kept
  side by side; their difference is drift.
- Grants carry `provenance`: direct, via group, via role, policy, request,
  or unknown. Governance work is largely turning `unknown` into something
  else.
- Effective access is derived, not stored by hand, by `whomay-core`, with
  the path that explains it.
- The audit log is append-only and hash-chained, written in the same
  transaction as the change it records.

## Consequences

Queries carry an "as of" instant. Storage grows with history and is
partitioned when it matters. Simulation is a pure function over an
in-memory graph.

## Clarification (2026-12-16, before first commit)

Versioning every attribute change by replacing the row broke references:
an entitlement pointed at the old row of a renamed group, so the ingest
closed and re-created it and every grant on it, resetting their "since".
Rows in `resource`, `account` and `entitlement` are therefore incarnations:
the id is stable while the thing is continuously observed, attributes are
updated in place with `recorded_at` bumped, a vanished thing is closed, and
a reappearance is a new row. `access_grant` rows are holding periods and
keep the earlier behaviour. Attribute history, if wanted, goes in the audit
log, not in duplicated fact rows.
