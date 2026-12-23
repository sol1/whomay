# How whomay thinks

whomay is a record of who may access what, kept honest by the systems
it reads. This page is the vocabulary: what each thing in the console
is, where it comes from, and what whomay will and will not do with it.

## Sources

A **source** is a system whomay reads through a connector: JumpCloud,
Microsoft Entra ID, Slack, Knocknoc, or any other
[Baton](https://github.com/ConductorOne/baton-sdk) connector. A sync
asks the connector for everything it knows and records it. Sources
sync on a schedule you set, or when you press Sync now. Sources live
under Admin, because they are plumbing; what people see of them is the
accounts, groups and grants they produce.

One source is the **people source**: the system that knows who your
staff are, usually the directory. Its human accounts become people.
Every other source's accounts are matched to those people.

A source can also have **provisioning** on, which lets whomay grant and
revoke through the connector where the connector supports it. It is off
by default; whomay reads first and writes only when told to.

## Accounts, resources, entitlements and grants

A source shows **resources** (users, groups, applications, roles,
licences, repositories: whatever that system has), the
**entitlements** on them (membership of a group, a role on a project,
assignment of a licence) and the **grants** that give an account an
entitlement. Human resources are **accounts**.

whomay keeps all of it with history. Each resource, account and
entitlement is a row that stays the same thing while the source keeps
showing it; one that vanishes is closed with the time it was last seen,
and one that reappears is a new row. A grant is one holding period,
from the sync that first saw it to the sync that first saw it gone.
Nothing is deleted. The one exception is deleting a source itself,
which takes everything known through it.

Access through a group counts. When a grant goes to a group and the
group's members hold it in turn, whomay expands that, to any depth, so
"who may" always includes the people who may because of what they are
in.

## People

A **person** is created from their account in the people source and
linked to their accounts everywhere else by email. A person carries
what the source says about them: title, department, employee type and
id, location, manager and, when the source has one, start date. The
org chart is the managers, from the source or set by hand in whomay;
a line set by hand is never overwritten by the source.

An admin's second account, the one with elevated rights, is the same
person. A per-source pattern (`admin-` prefix, a `+admin` tag) marks
such accounts **privileged**; they join the person behind the matching
regular account and never create a person of their own. Service
accounts and bots are classified as such and stay accounts.

Accounts whomay could not match are listed as **accounts with no
person**, to be linked by hand or left as the service accounts they
are. A person the source stops listing is a **leaver**; everything they
still hold becomes a leaver case. A person the source marks suspended
is suspended, which is not the same thing. Two people who turn out to
be one can be merged, and everything that pointed at the duplicate
follows the survivor.

## Apps and backings

An **app** is what people get access to, named the way your
organisation names it: Droids, Slack, the VPN. Apps are the vocabulary
of the workflows; nobody wants to review "membership of
grp-droids-users in JumpCloud".

Each app is **backed** by what the sources show about it: a resource
(an SSO application, a licence, a group, with any entitlement on it), a
specific entitlement on a resource (one role on a project), or a whole
source (every account there is the app). An app can have several
backings across several sources: Slack is the Slack source's accounts
and the JumpCloud SSO binding. whomay derives who holds the app from
its backings, every sync, and never stores holders. After a sync, the
applications and licences a source shows that no app covers yet appear
as **suggestions**, one click to accept.

A **manual app** has no backing: the VPN certificates somebody issues
by hand, say. No source can show who holds it, so the cases record it:
a joiner's step done, and the person holds it; a leaver's step done,
and they no longer do. The app carries instructions for the steps.

### Login and connect

A source can be a **network control**: Knocknoc, a VPN, a zero-trust
product, anything that decides who may reach a thing rather than who
may log in to it. Its resource types carry the `network` trait, from
the source's configuration or from the connector's own marking. A
backing on such a resource is on the **connect** layer; every other
backing is on **login**. An app with a connect backing is **gated**,
and its page separates who can log in, who can connect, and who can do
both, which is who can actually use it. A person's page lists what they
can reach. Sessions on the control are usage of a standing grant, not
grants of their own, so whomay records the grant and leaves the
sessions to the control.

## Owners

An **owner** is who answers for a thing: a source, a resource, an
entitlement, an app. Owners come from the connectors' ownership grants
(the owner role on a project) or are set by hand. When something needs
a decision about an entitlement, whomay asks its owner, else its
resource's, else its source's, and the operators when nobody owns it.
Reviews, requests and the items of every case are handed out this way,
so the first thing to do with a new installation is to say who owns
what matters.

## Evidence, not declarations

whomay records what the sources show. When somebody removes a grant at
the source, whomay sees it gone at the next sync and clears the item;
it does not take anyone's word for it. When whomay itself revokes or
grants through a connector, it records that it asked, and the next sync
confirms. The two exceptions are honest about being exceptions: a step
on a manual app can only be cleared by the person who did it, and an
operator can close a case with a note saying why, with things still in
it.

Every change in whomay, by a person or by a sync, is a row in an
append-only, hash-chained audit log: who, when, what, and the detail.
Exports of reports are written there too.
