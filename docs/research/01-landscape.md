# 01 — Open source landscape (as of 2026-12-16)

Question: is there anything open source like a full enterprise AGS (automated
governance system): inventory of systems + people + access, synced from IdPs,
updated by webhooks and agents, with audit trails, reporting, permission
simulation and graphical mapping, upstream and downstream APIs, deployable
agents?

**Short answer: no.** There is no Rust project in this space at all, and no
open source project of any language combines a cross-system access inventory,
governance workflows (requests, approvals, certification), simulation and a
graph explorer on a modern stack. The one serious comparator is Evolveum
midPoint, which is a previous generation of software (Java/Spring, EUPL
licence, ConnId connectors, dated UI). Everything else is a component, a
single-vendor portal, or a hobby project.

## Comparison table

Licence, stars and activity were read from the GitHub API on 2026-12-16.

| Project | Language | Licence | What it covers | Gap against the brief |
|---|---|---|---|---|
| [Evolveum midPoint](https://github.com/Evolveum/midpoint) | Java | EUPL-1.2 (code), CC BY-NC-ND (docs) | Full IGA: provisioning, roles, org structure, policy rules, SoD, access certification campaigns, **simulations** (since 4.7), **role mining and outlier detection** (4.8/4.9), audit, reporting. 4.10 released Nov 2025. | Heavy Java stack, EUPL copyleft, ConnId (Java) connectors, limited graph visualisation. Vendor-maintained with a commercial edition. The feature checklist to steal, not the code. |
| [Apache Syncope](https://github.com/apache/syncope) | Java | Apache-2.0 | Provisioning, reconciliation, workflow, reports, audit, self-service. v4.x. | Provisioning-first, not governance-first. No certification campaigns, simulation or graph. |
| OpenIAM Community Edition | Java | Unclear. OpenHub says GPLv3; download is registration-gated; no official GitHub repo found. | IGA suite. | Effectively source-available. Not a base to build on. |
| Soffid IAM | Java | Claims open source; code not on mainstream GitHub. | Converged IAM/IGA/PAM. | Same concern as OpenIAM. |
| [OpenUnison](https://github.com/TremoloSecurity/OpenUnison) | Java | Apache-2.0 | Identity management focused on Kubernetes. | Narrow. |
| [Discord Access](https://github.com/discord/access) | Python (FastAPI) + React/TS | Apache-2.0 | Okta group and app portal: discover, request, approve, ownership, deletion requests, conditional-access plugins, JSON audit log, OIDC login, and an MCP server. Actively maintained (494 stars). | Okta only. No cross-system inventory, no certification campaigns, no simulation, no graph. Best reference for request/approval UX and for the "MCP as an upstream API" idea. |
| [ConductorOne Baton](https://github.com/ConductorOne/baton-sdk) | Go | Apache-2.0 | Connector SDK plus **160 `baton-*` connector repos** (Okta, Entra, Google, GitHub, AWS, Slack, Jira, databases, SaaS). Each extracts resource types, resources, entitlements and grants into a `.c1z` file (SQLite inside) and can provision (grant/revoke) and open tickets. | It is only the connector layer; the server is ConductorOne's SaaS. See `02-architecture.md` for how to reuse it. |
| [Veza OAA community](https://github.com/Veza/oaa-community) | Python | MIT | JSON schema and SDK to push identities, permissions and resources into Veza's graph. | Schema only. Useful as a second ingest format and as a model reference. |
| [Cartography](https://github.com/cartography-cncf/cartography) | Python | Apache-2.0 (CNCF) | Neo4j graph of assets and relationships across AWS, GCP, Azure, Kubernetes, GitHub, Okta, Entra, CrowdStrike and more. 4.2k stars, very active. | Inventory and graph only. No workflows, no desired-state, Neo4j dependency. Good source of "what to collect" per platform. |
| [BloodHound CE](https://github.com/SpecterOps/BloodHound) | Go | Apache-2.0 | Attack-path graph for AD and Entra (Enterprise edition adds Okta and GitHub). | Security research tool, not governance. Reference for graph UI and path queries. |
| [Permguard](https://github.com/permguard/permguard) | **Rust** | Apache-2.0 | Policy-as-code ledger (Cedar and Rego), signed policy versions, "decisions as evidence". | Runtime authorisation, not governance. Interesting prior art for evidence-grade audit of decisions. Small (72 stars). |
| [Project Kessel](https://github.com/project-kessel/inventory-api) | Go | Apache-2.0 | Red Hat's inventory plus relations (SpiceDB) service for its console. | Internal to Red Hat's platform. |
| Netflix ConsoleMe | Python | Apache-2.0 | AWS IAM self-service. | Archived March 2026. |
| Teleport (open source edition) | Go | AGPL | Infrastructure access with access requests. | An access proxy, not a governance system. |
| 2026 hobby projects: [IdentityAtlas](https://github.com/Fortigi/IdentityAtlas) (role mining + access review for Entra, JS), [openrevoke](https://github.com/Take-Group/openrevoke) (who has which account, Python), [keyclerk](https://github.com/keyclerk/keyclerk) (Keycloak access governance), [Privattice](https://github.com/Parsa-Emami/Privattice) (access graph review, Go) | mixed | MIT/EUPL/Apache | Small slices of the problem. | All under 10 stars. Evidence of demand, not competition. |

Commercial products for feature reference only: SailPoint, Saviynt, Omada,
Okta Identity Governance, Entra ID Governance, Veza, ConductorOne, Lumos, Opal,
Zilla (now CyberArk), Entitle (now BeyondTrust).

## Adjacent building blocks worth knowing

- **Authorisation engines** (not governance): OpenFGA, SpiceDB, Cerbos, Casbin,
  Cedar. Cedar is Rust and ships a symbolic analyser (`cedar-policy-symcc`)
  that can prove two policy sets equivalent or find conflicts. That is the
  basis for real permission simulation rather than "run it and see".
- **Rust IdPs**: Kanidm (MPL-2.0) and Rauthy. Kanidm publishes `scim_proto`,
  the most actively maintained SCIM crate.
- **Rust webhooks**: Svix server (MIT, Rust, Postgres) if outbound webhook
  delivery is to be delegated rather than written.
- **SQL over cloud APIs**: Steampipe and StackQL (MIT, Go) for ad-hoc
  collection; CloudQuery has moved its main plugins to open-core and premium
  tiers, so do not depend on it.

## What the gap looks like

Nobody open source has all five of these together:

1. cross-system access inventory (identity, account, entitlement, grant) with
   provenance and history;
2. governance workflows: requests, approvals, time-bound access, certification;
3. simulation ("what changes if I add this role / remove this group");
4. a graph you can explore and explain ("why does this person have this");
5. a modern, deployable stack with agents and both API directions.

midPoint has 1 to 3 in Java and little of 4. Cartography and BloodHound have
1 and 4 without 2 or 3. Discord Access has 2 for Okta alone. Baton has the
connectors for 1 and the provisioning calls for 2 but no server. The project
is the server that ties them together.

## Sources

- https://github.com/Evolveum/midpoint (LICENSE file: EUPL-1.2)
- https://docs.evolveum.com/midpoint/release/ and the midPoint 4.8/4.10 datasheets
- https://github.com/discord/access and https://discord.com/blog/access-a-new-portal-for-managing-internal-authorization
- https://github.com/ConductorOne/baton-sdk and https://www.conductorone.com/docs/baton/connectors
- https://github.com/Veza/oaa-community
- https://github.com/cartography-cncf/cartography
- https://github.com/SpecterOps/BloodHound
- https://github.com/permguard/permguard
- https://github.com/project-kessel/inventory-api
- https://www.cloudquery.io/blog/announcing-open-core-plugins
- https://docs.rs/cedar-policy-symcc
- https://startwithidentity.com/articles/top-5-open-source-iga-tools.md (vendor-leaning overview)
- https://www.zluri.com/eye-on-identity/open-source-user-access-review-tools-sailpoint-zilla-security
