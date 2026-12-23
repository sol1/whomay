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
| `GET /api/v1/apps`, `POST`, `GET`/`PUT`/`DELETE /apps/{slug}` | apps (ADR-0018) with backings, owners and holder counts; define, rename, remove them (operator) |
| `GET /api/v1/apps/suggestions` | resources and sources that look like apps and back none yet |
| `POST /api/v1/apps/{slug}/backings`, `DELETE /apps/{slug}/backings/{id}` | attach or detach an access path: a resource, one entitlement, or a whole source (operator) |
| `GET /api/v1/sources`, `POST`, `PUT /sources/{slug}` | sources with counts and last sync; register and change them (admin) |
| `GET /api/v1/sources/{slug}/removal`, `DELETE /sources/{slug}` | what deleting a source would take with it; delete it, with its slug typed back as confirmation (admin) |
| `GET`/`PUT /api/v1/sources/{slug}/settings` | a source's connector variables held in the console, secret values withheld (admin) |
| `POST /api/v1/sources/{slug}/sync`, `GET /sources/{slug}/syncs` | run a sync in the background (operator); sync runs with their reports or errors |
| `GET /api/v1/sources/{slug}/accounts`, `/grants?limit=`, `/resources?type=` | current accounts, grants and resources of a source |
| `GET /api/v1/accounts/orphans` | accounts linked to nobody |
| `PUT /api/v1/accounts/{id}/identity`, `/accounts/{id}/classification` | link or unlink an account by hand; set regular, privileged or service (operator) |
| `GET /api/v1/people`, `/people/{id}`, `/people/duplicates` | people and their accounts across sources; `?status=deprovisioned` for leavers; likely duplicates |
| `PUT /api/v1/people/{id}/manager`, `POST /people/{id}/merge` | set a reporting line by hand; merge two people (operator) |
| `GET /api/v1/org-chart` | the reporting tree |
| `GET`/`PUT`/`DELETE /api/v1/owners` | owners of sources, resources, entitlements and apps |
| `GET`/`POST /api/v1/reviews`, `GET /reviews/{id}`, `/reviews/mine`, `POST /reviews/decide`, `/reviews/items/{id}/revoke`, `/reviews/{id}/close` | access review campaigns, the signed-in user's items, decisions |
| `GET`/`POST /api/v1/requests`, `GET /requests/{id}`, `/requests/awaiting`, `/requests/preview`, `POST /requests/{id}/approve`, `/cancel`, `/fulfil` | access requests and approvals |
| `GET`/`POST /api/v1/cases`, `GET /cases/{id}`, `/cases/mine`, `/cases/summary`, `/cases/prompts?kind=`, `/cases/proposal?template=\|bundle=\|peers=\|under=[&person=]`, `POST /cases/items/{id}/act`, `/revoke`, `/cases/{id}/revoke-all`, `/cases/{id}/close`, `/cases/{id}/reinstate`, `/cases/{id}/leaver` | lifecycle cases (ADR-0020: `?kind=joiner\|mover\|leaver\|suspender`), their items, the items waiting on the signed-in user, the tile counts, the people a kind may be about, what a joiner or mover would list (with `person`, as a diff), and settling a suspension; `/api/v1/leavers…` stays as an alias for one release |
| `GET`/`POST /api/v1/bundles`, `POST /bundles/from-person`, `GET`/`PUT`/`DELETE /bundles/{slug}`, `POST /bundles/{slug}/items`, `DELETE /bundles/{slug}/items/{id}`, `GET /apps/{slug}/choices` | bundles, the named sets of apps a joiner starts from, and what an app offers a bundle line (operator to change) |
| `GET /api/v1/reports`, `/reports/{name}`, `?format=csv` | the fixed reports; the CSV download is written to the audit log (operator) |
| `GET /api/v1/notifications` | what has been sent, or would be with mail configured |
| `GET`/`PUT /api/v1/settings`, `POST /settings/mail/test`, `/settings/oidc/test` | base URL, mail and single sign-on; secrets as whether set; send a test message; run provider discovery (admin) |
| `GET /api/v1/connectors`, `/connectors/check`, `POST /connectors`, `PUT`/`DELETE /connectors/{id}` | the connector catalogue, what the server has installed, and an organisation's own types (admin) |
| `GET`/`POST /api/v1/users`, `PUT /users/{id}`, `/users/{id}/identity` | console logins (admin) |
| `GET`/`POST /api/v1/groups`, `PUT`/`DELETE /groups/{id}`, `GET /groups/{id}/members`, `PUT`/`DELETE /groups/{id}/members/{user_id}` | groups, their role and identity-provider names, and their members (admin) |
