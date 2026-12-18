# Contributing

Thanks for looking. whomay is young, so the most useful contributions
right now are bug reports with the sync report or error attached,
connector setups that did not go as documented, and small, focused
pull requests.

## Before you start

Read the architecture decision records in `docs/adr`. They say why
things are the way they are; a change that reverses one needs a new ADR
that supersedes it, not an edit. `CLAUDE.md` at the root is the short
map of the codebase and its rules, and applies to people as much as to
tools.

## Setting up

Rust 1.85 or later, Node 22, Docker.

```sh
docker compose up -d db
cp .env.example .env
cargo run -p whomay-server
cd web && npm install && npm run dev
```

## Checks

Every pull request must pass:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cd web && npm run typecheck && npm run build
```

Set `DATABASE_URL` to a scratch Postgres to run the integration tests,
and `WHOMAY_BATON_DEMO` to a `baton-demo` binary for the connector host
test. CI runs all of them.

## Rules of the road

- Migrations are numbered plain SQL in `migrations/`. Never edit one
  after it is merged; add a new one.
- Fact tables are bitemporal. Never delete fact rows; close their
  validity. Deleting a system is the one hard delete.
- Secrets never go in `system.config` or in the API's responses.
- API handler functions need unique names across modules, and after any
  API change regenerate `web/openapi.json` and `web/src/api/schema.d.ts`
  and commit both.
- UI copy is sentence case with plain verbs. "Whomay" in prose, never
  "WhoMay".
- One change per pull request, with a commit message that says what
  changed and why.

## Sign-off

Add `Signed-off-by: Your Name <you@example.com>` to each commit
(`git commit -s`) to certify the Developer Certificate of Origin
(https://developercertificate.org): that you wrote the change or have
the right to submit it under the project's licence, the GNU Affero
General Public License version 3. There is no contributor licence
agreement.
