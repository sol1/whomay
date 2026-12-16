# ADR-0002: The project is called whomay

Status: Accepted (2026-12-16)

## Context

The name had to embody "who has access to what". Candidates and availability
checks are in `docs/research/03-name.md`. "Whocan" was rejected because
WhoCan (whocan.cloud) is a commercial AWS IAM query tool in the same space.

## Decision

**whomay.** *May* is permission; *can* is ability. Governance asks who is
permitted, which is the more accurate verb and distinguishes the project from
WhoCan. Said quickly it echoes "human", which the product earns: every
account resolves to a person or a person who owns it, and every grant records
who asked and who approved.

Spelling: `whomay` in code, crates, org and domain; "Whomay" in prose; never
"WhoMay". Crates are prefixed `whomay-`. GitHub org: `whomay-project`.
Domain: whomay.dev.

Tagline: "Who may do what, and why."

## Consequences

Trademark registers were not searched; do so before public launch.
