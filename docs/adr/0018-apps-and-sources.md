# ADR-0018: Apps, and Sources where there were Systems

Status: Accepted (2026-12-19)

## Context

whomay's top-level object has been the **system**: a connector run, with
the resource types, resources, entitlements, accounts and grants it saw.
That is the right unit for syncing and the wrong unit for governance.
Nobody asks "who has what in JumpCloud"; they ask "who has GitHub",
"who still has Slack", "who holds the VPN certificate". Those are
**apps**, and in the data they take four shapes:

- a resource with the `app` trait (a JumpCloud SSO application) or the
  `license_profile` trait (an Entra licence), with grants on its
  entitlements;
- a group whose membership *means* access to something (an Entra group
  that gates a VPN);
- a whole system: having an account in Slack is having Slack;
- nothing whomay watches at all: a VPN certificate issued by hand, a
  phone system, the building alarm. Those exist only as a line on an
  onboarding checklist, and that checklist is exactly what the starter
  and leaver workflows (ADR-0020) need to run.

Sol1's own data shows the spread: 40 JumpCloud apps, 7 Entra licences,
one Slack workspace, and certificates nobody syncs.

## Decision

**Source** is the word for what was a system: a connector and what it
observes. It is plumbing, and the console moves it under Admin beside
Connectors. The database tables keep their names (`system`,
`system_setting`, `system_id` columns) and so do the Rust types; the API
paths, the console, the command line and the documentation say Source.
Renaming the tables buys nothing while only Sol1 and its canary run
whomay, and would cost a migration of every fact table.

An **App** is something an organisation names and people get access to.
It carries a name, a description, owners (the `owner` table gains the
subject kind `app`), and **instructions**: how access is given and taken
away by hand, which is what a checklist item will say when no connector
can do it.

An App has zero or more **backings**, the access paths that mean "has
this app":

- `resource`: any current grant on any entitlement of a resource in a
  source (an SSO app, a licence);
- `entitlement`: a current grant on one entitlement of a resource (a
  group's membership);
- `source`: a current account in a source.

A backing names its resource and entitlement by the source's external
ids, not by row ids, because resource and entitlement rows are
incarnations (ADR-0006): a thing that vanishes and reappears is a new
row, and the backing must follow it. An App may have backings in several
sources: the Slack app is both the Slack source's accounts and the
JumpCloud SSO binding that lets people into it. An App with no backing
is a **manual** app; whomay knows nothing about who holds it beyond
what workflows and people record, and says so.

**Holders** are derived, never stored: the accounts, and through them
the people, that any backing reaches now, with the backing named as the
reason. The People page lists the apps a person holds; the App page
lists holders, owners and backings.

**Suggestions**: whomay proposes an App for every current resource with
the `app` or `license_profile` trait that backs nothing yet, and for
every source that is not a people source and backs nothing yet. A
suggestion is accepted in one click, which makes the App with that one
backing; it can be renamed, merged into an existing App by adding it as
a backing instead, or ignored. Groups are never suggested, because
groups are many and most are not apps, but any group's membership
entitlement can be attached as a backing.

Reviews, requests and leaver cases keep working on grants and accounts as
before, and now say which app each item leads to. ADR-0020 puts the
starter, leaver and mover workflows on top of
Apps, and gives the `intended` grant status of ADR-0006 its first
writer.

## Consequences

- The console's top bar becomes Apps, People, Workflows, Admin. Home is
  the Apps list with the headline numbers. Sources are a tab of Admin
  and keep their detail pages at `/sources/<slug>`; `/systems/<slug>`
  redirects there for the links already in people's hands.
- The API moves `/api/v1/systems…` to `/api/v1/sources…`. The command
  line takes `--source`; `--system` stays as an alias.
- Manual apps have holders only as far as workflows record them. That is
  a true statement about the organisation's knowledge, and the reason to
  connect more sources, not a gap to paper over.
- Deleting a source deletes its backings; an App left with none becomes
  manual, and the console says so rather than losing the App.
