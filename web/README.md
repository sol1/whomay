# Web frontend

The whomay console: TypeScript, React, Vite (ADR-0007). It talks only to
the server's `/api/v1` and is served by the server itself in production.

## Develop

```sh
# in one terminal, the API:
cargo run -p whomay-server
# in another:
cd web && npm install && npm run dev      # http://127.0.0.1:5173, proxies /api to 8080
```

## After changing the API

```sh
cargo run -p whomay-server -- openapi > web/openapi.json
cd web && npm run gen:api                 # regenerates src/api/schema.d.ts
```

Commit both files; CI checks they match the server.

## Build

`npm run build` type-checks and writes `dist/`. Point the server at it with
`WHOMAY_WEB_DIR=web/dist` (the Docker image does this already).

## Pages

- `/` the question, and every system with its last sync
- `/systems/:slug` accounts, resources, grants and sync runs of one system
- `/accounts/:id` what an account holds, how (direct or through which
  memberships), and the same as a graph
- `/resources/:id` who may do each thing on a resource, and how
- `/search?q=` accounts and resources by name, identifier, login or email
