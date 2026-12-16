# ADR-0003: Rust, PostgreSQL, axum, sqlx

Status: Accepted (2026-12-16)

## Context

The system of record for access must be correct, auditable and cheap to run
for years. The team works in Rust. See `docs/research/02-architecture.md`.

## Decision

- Rust, edition 2024, one Cargo workspace.
- PostgreSQL 17+ is the only system of record. No graph database; graph
  queries use recursive CTEs over Postgres and an in-memory projection in
  `whomay-core` for simulation and the explorer.
- HTTP API with axum; gRPC with tonic where a streaming or agent protocol
  needs it; OpenAPI generated with utoipa and used to generate the frontend
  client.
- sqlx with plain SQL migrations. No ORM: the schema is the product.
- Background work with apalis on Postgres. No Redis.
- Tracing with `tracing` and OpenTelemetry.

## Consequences

Contributors need Rust and Docker. Schema changes are explicit SQL and get
reviewed as such.
