# ADR-0011: Microsoft Entra ID through baton-ms365, profiles from Graph

Status: Accepted (2026-12-18)

## Context

Entra ID is the second connector in the agreed order (research, section
2) and the directory most organisations evaluating whomay will have.
ConductorOne's connector for it is `baton-ms365`: users, groups and
directory roles, with grant and revoke behind `BATON_PROVISIONING`. Its
user profile carries names, login and email only: no manager, title,
department, employee id or office. The org chart, and so approvals and
reviews, depend on the manager.

## Decision

Ship `baton-ms365` in the image like the others and drive it through the
same host; nothing Entra-specific in the connector layer. After each sync
of a system whose connector is `baton-ms365`, whomay itself calls
Microsoft Graph with the connector's own application credentials (taken
from the same prefixed environment variables) and writes `jobTitle`,
`department`, `employeeId`, `employeeType`, `officeLocation`, `userType`
and the manager's id and email into each user resource's profile, where
correlation already reads them for JumpCloud. The call needs
`User.Read.All`, which the connector requires anyway. A failure to read
Graph is recorded on the sync run and does not fail the sync.
`config.graph_profile = false` turns the step off.

## Consequences

This is the first place whomay talks to a target system other than
through a connector. It is deliberately narrow (one read-only listing,
no writes) and tied to a connector that cannot supply the data; if
`baton-ms365` grows a manager field the step becomes redundant and can
go. Certificate-based connector authentication is not covered by the
enrichment, which needs a client secret; such systems get no manager
from Entra until that is added.
