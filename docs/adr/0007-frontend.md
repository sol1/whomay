# ADR-0007: Frontend in TypeScript

Status: Accepted (2026-12-16)

## Context

The console needs a graph explorer, large data grids and the usual
enterprise forms. Those libraries live in JavaScript. Pure-Rust options
(Leptos, Dioxus, Topcoat) exist and would wrap the same JavaScript graph
libraries anyway.

## Decision

TypeScript: React with Vite, TanStack Query and Table, Cytoscape.js for the
graph, and an API client generated from `/api/v1/openapi.json`. The backend
never renders HTML; the frontend is a static bundle served by the server.

## Implementation notes (2026-12-16)

Built as decided, with these specifics: React 19, Vite 8, react-router 8,
TanStack Query 5, `openapi-typescript` for the types and `openapi-fetch`
for the client, Cytoscape 3 for the graph, Public Sans bundled through
Fontsource so builds need no network. Plain CSS with a small token set, no
component framework. TanStack Table is deferred until a table needs
sorting or virtual scrolling. The Rust server serves `web/dist` when
`WHOMAY_WEB_DIR` is set, with `index.html` for unknown paths so the app can
route; the Docker image does this by default.

`web/openapi.json` is a committed copy of the server's document and
`src/api/schema.d.ts` is generated from it. CI fails when either is stale.

## Consequences

Two languages in the repository. Frontend contributors do not need Rust. If
the team prefers single-language Rust, Leptos is the fallback and this ADR
is superseded.
