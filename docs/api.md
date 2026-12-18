# API

`GET /api/v1/openapi.json` describes everything; the console is built
from that document. Every route but health, version, the OpenAPI
document and login needs the session cookie `POST /api/v1/auth/login`
sets. Roles: viewer routes are open to every login, operator routes to
admins and operators, admin routes to admins.

| Route | What |
|---|---|
| `GET /healthz`, `GET /api/v1/version` | liveness with database state; name and version |
| `POST /api/v1/auth/setup` | the first admin, while no user exists |
| `POST /api/v1/auth/login`, `/auth/logout`, `GET /auth/me`, `PUT /auth/password` | sessions and the signed-in user |
| `GET /api/v1/auth/config`, `/auth/oidc/start`, `/auth/oidc/callback` | single sign-on |
| `GET /api/v1/overview` | headline numbers |
| `GET /api/v1/search?q=` | people, accounts and resources by name, identifier, login or email |
| `GET /api/v1/systems`, `POST`, `PUT /systems/{slug}` | systems with counts and last sync; register and change them (admin) |
| `GET /api/v1/systems/{slug}/removal`, `DELETE /systems/{slug}` | what deleting a system would take with it; delete it, with its slug typed back as confirmation (admin) |
| `GET`/`PUT /api/v1/systems/{slug}/settings` | a system's connector variables held in the console, secret values withheld (admin) |
| `POST /api/v1/systems/{slug}/sync`, `GET /systems/{slug}/syncs` | run a sync in the background (operator); sync runs with their reports or errors |
| `GET /api/v1/systems/{slug}/accounts`, `/grants?limit=`, `/resources?type=` | current accounts, grants and resources of a system |
| `GET /api/v1/accounts/{id}/access` | direct grants plus effective access with every path, direct and through groups |
| `GET /api/v1/resources/{id}` | a resource's entitlements and who holds each, with every path |
| `GET /api/v1/accounts/orphans` | accounts linked to nobody |
| `PUT /api/v1/accounts/{id}/identity`, `/accounts/{id}/classification` | link or unlink an account by hand; set regular, privileged or service (operator) |
| `GET /api/v1/people`, `/people/{id}`, `/people/duplicates` | people and their accounts across systems; `?status=deprovisioned` for leavers; likely duplicates |
| `PUT /api/v1/people/{id}/manager`, `POST /people/{id}/merge` | set a reporting line by hand; merge two people (operator) |
| `GET /api/v1/org-chart` | the reporting tree |
| `GET`/`PUT`/`DELETE /api/v1/owners` | owners of systems, resources and entitlements |
| `GET`/`POST /api/v1/reviews`, `GET /reviews/{id}`, `/reviews/mine`, `POST /reviews/decide`, `/reviews/items/{id}/revoke`, `/reviews/{id}/close` | access review campaigns, the signed-in user's items, decisions |
| `GET`/`POST /api/v1/requests`, `GET /requests/{id}`, `/requests/awaiting`, `/requests/preview`, `POST /requests/{id}/approve`, `/cancel`, `/fulfil` | access requests and approvals |
| `GET /api/v1/leavers`, `/leavers/{id}`, `/leavers/mine`, `POST /leavers/items/{id}/act`, `/revoke`, `/leavers/{id}/revoke-all`, `/leavers/{id}/close` | leaver cases, their items, and the items waiting on the signed-in user |
| `GET /api/v1/notifications` | what has been sent, or would be with mail configured |
| `GET`/`PUT /api/v1/settings`, `POST /settings/mail/test`, `/settings/oidc/test` | base URL, mail and single sign-on; secrets as whether set; send a test message; run provider discovery (admin) |
| `GET /api/v1/connectors`, `/connectors/check`, `POST /connectors`, `PUT`/`DELETE /connectors/{id}` | the connector catalogue, what the server has installed, and an organisation's own types (admin) |
| `GET`/`POST /api/v1/users`, `PUT /users/{id}`, `/users/{id}/identity` | console logins (admin) |
| `GET`/`POST /api/v1/groups`, `PUT`/`DELETE /groups/{id}`, `GET /groups/{id}/members`, `PUT`/`DELETE /groups/{id}/members/{user_id}` | groups, their role and identity-provider names, and their members (admin) |
