# ADR-0015: Three roles, and groups that carry them

Status: Accepted (2026-12-18)

## Context

Whomay had two roles. An admin could do everything; everyone else could
read everything and act on what was assigned to them. That left no room
for the people who run governance without running the deployment: the
security or IT team that starts review campaigns, chases leaver cases,
sets owners and decides what nobody else is set to decide, but should
not be editing settings or creating logins. Single sign-on (ADR-0010)
also had no way to say who is what: every login arrived as a viewer and
an admin promoted people by hand, which is the kind of standing access
the product exists to question.

## Decision

**Three roles.** `admin` configures: settings, systems, connectors,
users, groups. `operator` runs governance: syncs, campaigns, leaver
cases, owners, manual links and classifications, and the review items,
approvals and leaver items nobody is set to handle. `viewer` reads
everything and acts on what is assigned to them. Notifications that went
to admins (the items nobody is set to decide) go to operators too.

**Groups carry roles.** A group has a name, a role, and the names the
identity provider sends for it. A user's effective role is the highest of
their own role and their groups'; the console shows both. Membership has
a source: `manual`, added by an admin, or `idp`, set at sign-in.

**The provider decides membership at sign-in.** The ID token's groups
claim (`groups` by default; the claim name is a setting, as is whether to
ask for the `groups` scope, which JumpCloud and Okta want and Entra does
not) is read after the token is verified. The user's provider-sourced
memberships are replaced by the groups that name one of the claims, case
ignored; manual memberships stay. A setting turns away anyone no group
maps, which makes the provider's groups the gate as well as the role.

**Nothing is pulled from the provider between sign-ins.** A role change
in the provider reaches whomay at the person's next sign-in. Sessions
last a day; an admin can disable a login sooner.

## Consequences

- `migrations/0011_groups_roles.sql`: the `operator` value, `app_group`,
  `app_user_group`. `whomay_db::groups` manages them; `UserRow.role` is
  the effective role, `own_role` the stored one, `groups` the names.
- Handlers that run governance take the `Operator` extractor; handlers
  that configure keep `Admin`. In-handler checks use `Role::operates`.
  The console uses `canOperate` and `isAdmin` the same way.
- The groups claim is read from the verified token's payload directly,
  not through the library's typed claims, so any claim name works.
- An admin who is an admin only through a group cannot remove themselves
  from that group; another admin's login must.

## Alternatives considered

- **Permissions instead of roles.** A matrix of rights per group is more
  precise and much more to explain. Three roles cover the deployments we
  know of; a fourth can be added where the three prove wrong.
- **Map provider groups straight to roles, without whomay groups.** It
  saves a table and loses the manual memberships, the member list, and a
  name for the thing the provider's group means here.
- **Sync groups from the provider as a system.** The people source already
  syncs groups as resources; those are the organisation's groups, not
  console roles. Keeping console groups separate keeps "who may use
  whomay" out of "who may do what" in the systems it watches.
