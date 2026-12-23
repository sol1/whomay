# The work

whomay's value is the work that keeps access right. The front page is
that work: a search box, a tile per workflow with what waits, and the
list of everything waiting on you.

![The front page: search, the five tiles, and what waits on you](screenshots/home.png)

Reviews, requests and the four lifecycle cases are one kind of thing.
Each opens on an event, hands items to named people, records what they
did, and closes on evidence. Nothing is cleared by saying so; a later
sync shows it done. The one exception is a manual app, which no source
can show, so the person who did the step records it, and whomay then
records them as holding, or no longer holding, that app.

## Cases

A **case** is about a person and a date. Its items are per app, on a
layer, connect before login, each handed to the person who answers for
it (the entitlement's owner, else the resource's, else the source's,
else the operators) and each naming the app it leads to, so "membership
of grp-vpn in JumpCloud" reads as "VPN, connect". An item is one of:

- **remove**: a held grant or account goes. Clears when a sync shows
  it gone. Whomay revokes it itself where the source has provisioning
  on; otherwise somebody removes it at the source and records that, or
  the owner keeps it on purpose with a reason.
- **add**: the person is to get this. An entitlement is carried by an
  access request its owners approve; an account waits for the source
  to show it. Clears when a sync shows the grant or the account.
- **check** and **disable**: a step a person confirms. On a manual app,
  only they can. On a grant or account in a suspension, the step also
  clears when a sync shows the grant gone or the account disabled.

Operators open cases; everyone else sees the ones they are handed
something in. The person who answers for an item hears by mail when it
is handed to them, with a link to the case.

### Joiner

A joiner case lists what a new starter should get, before day one, so
nothing depends on them knowing what to ask for.

![Opening a joiner case: who, their start, and what to copy](screenshots/joiner-form.png)

Open one for a person the people source already lists, or for someone
it does not yet: give a name, email and manager, and whomay makes the
person now and adopts them by email when a source lists them. Then
choose what to start from:

- **A colleague's access**: what they hold that leads to an app, as a
  list to untick. This is the right first move for most roles.
- **A bundle**: a role's access written down once, kept beside the
  apps.
- **What their peers hold**: everything held by the others who report
  to the same manager, each line saying how many of them have it.

Each entitlement opens an access request for its owners, with the
manager's approval recorded once for the whole case if you say the
manager has given it. An account in a source waits for the source to
show it. A manual app is a step for the app's owner. The case closes
when everything is in place.

![A joiner case: each item, who answers for it, and where it stands](screenshots/joiner-case.png)

The joiner tile points at people the source began listing who have no
case, people with a start date ahead, and people made by hand whom no
source lists a week after their start. A colleague's access can be
saved as a bundle from the form.

### Mover

A mover case is the difference between what someone holds and the new
role, taken from a colleague, a bundle or their new peers. Additions go
through requests, as for a joiner. Removals go to the owners, who keep
or remove, because movers legitimately keep things. What both have is
listed and left alone.

### Leaver

A leaver case is everything a person still holds, tracked to zero.
Open one when a last day is known, with the date and the manual apps
the person holds; when the people source later drops the person, that
observation attaches to the open case instead of opening a second.
A person the source drops with no case open gets one from whomay.

![A leaver case: what they still hold, item by item](screenshots/leaver-case.png)

Every account the person holds, and every direct grant on those
accounts, is a remove item for its owner. Network items come first.
"Revoke everything whomay may" sends every grant whomay can revoke to
its connector; whomay never revokes on a date by itself. The case
closes when nothing is left, or when an operator closes it with a note.
A person the source lists again closes their case as back.

### Suspension

Someone going on leave keeps their logins and loses their reach. A
suspension lists, for the owners, a step to cut each connect-layer
grant and a step to disable each account at its source. Each clears
when the person who did it records it, or when a sync shows the grant
gone or the account disabled. "Back at work" closes the suspension and
opens the reverse checklist as a joiner-shaped case; "Not coming back"
opens a leaver case for today. People the source marks suspended with
no case appear on the tile.

![A suspension: the checklist for the owners](screenshots/suspension-case.png)

### Bundles

A bundle is a named set of apps a joiner or mover starts from: each
line an app and, for a backed app, the entitlement to grant; a
source-backed app means an account there, a manual app a step. A
bundle can name the title it suits. Save one from a colleague's access
on the joiner form, or build one under Apps, Bundles.

## Reviews

An access review asks named people whether each grant should stay. An
operator starts a campaign across every source or one, by **manager**
(each manager certifies what their reports hold) or by **owner** (each
owner certifies who holds what they own), optionally only for
privileged accounts, with a due date. Reviewers see their items under
Workflows, Reviews, decide keep or remove with a note, and whomay
revokes the removes where it may; the next sync confirms.

![A review campaign and its decisions](screenshots/review.png)

## Requests

Anyone can ask for access, for themselves or for a report: pick a
person, an entitlement, and say why. The request goes to the person's
manager and to the owners of what is asked for, each approving or
denying; one denial settles it. Once approved, whomay grants it through
the connector where the source allows, else the owner grants it by hand
and records that. Joiner and mover cases open requests this way for
every entitlement they add.

## Reports

Reports are tables of the current state for operators, each with an
as-of stamp and a CSV download: who holds what per app and layer,
privileged accounts and their people, accounts with no person, leavers
and what was removed, sources and sync health, review outcomes. Every
download is written to the audit log.

![The reports page](screenshots/reports.png)

## Who sees what

Three roles. An **admin** configures: sources, connectors, users,
groups, settings. An **operator** runs the work: opens cases and
campaigns, acts on anything, reads reports. A **viewer** reads, and
acts on what is handed to them: their review items, approvals and case
items. A viewer whose login is not linked to a person has nothing
handed to them; an admin links it under Admin, Users. Groups from your
identity provider map to these roles at sign-in.
