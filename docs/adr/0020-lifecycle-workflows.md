# ADR-0020: Lifecycle workflows, driven from whomay

Status: Accepted (2026-12-23; proposed 2026-12-22)

## Context

Whomay's value is operational: the work that keeps access right. Today
that work is three workflows (ADR-0012) and only one of them, the leaver
case (ADR-0009), is about a person's lifecycle, and it opens only when
the people source has already dropped someone. Nothing in whomay starts
a lifecycle. Nobody can tell whomay "Sam starts on the 5th", "Sam moves
to support", "Sam is on leave", or "Sam's last day is Friday" and have
it hand out the work. New starters show the cost most plainly: they
arrive with no accounts and find out what they need over their first
weeks through ad hoc requests, and IT hears of the start date late or
not at all. `docs/research/joiner-cases.md` is the proposal the joiner
below follows.

Apps (ADR-0018) are what people get, and ADR-0019 gave each a login and
a connect layer. Leaver items now say which app they lead to, but the
items themselves are still grants and accounts, so an app with no live
backing, such as the VPN certificates, never appears in a case: the one
place a checklist matters most is where whomay is silent. ADR-0018
promised that the lifecycle workflows would be where manual apps get
their holders recorded.

Suspension is a third state the model does not have. An account the
source marks suspended is not a leaver (whomay must not open a case for
someone on leave), yet nothing today says what should happen to their
network access while they are away.

The console's front page shows the apps table and headline numbers; the
work sits one click away under Workflows, and sources, which are
plumbing, still read as a peer of the work.

## Decision

**Four lifecycle workflows, one table.** Joiner, mover, leaver and
suspender are kinds of one `lifecycle_case`, with one `lifecycle_item`
table, because they share everything but the verbs: a person, a date,
items per app, an assignee per item, actions recorded, closure on
evidence. Leaver cases migrate into it (the migration renames
`leaver_case` and `leaver_item`, adds `kind` with the default `leaver`,
and keeps every id so the links in people's mail still resolve). A case
has: `kind`; the person; `status`; `opened_by`, null when whomay opened
it from an observation; `effective_at`, the start date, last day or
first day away; `until`, for a suspension; a template reference (a
bundle, or a person to clone from) where the kind takes one; and the
close fields as today.

**Items are per app, on a layer.** Every item names the app it is about
and the layer it is on, and holds the grant, account or entitlement that
is its evidence target. Item kinds: `remove` (a held grant or account
goes), `add` (the person is to get this), `disable` (the account stays
but must not work) and `check` (a step only a person can confirm). Items
list connect before login (ADR-0019), then by app. An item whose grant
backs no app sits under "Not in any app yet", with the way to define
one. A manual app yields `check` items; ADR-0012's rule 5 allows a
person to close what no evidence can close, and the item says so.

**Leaver, driven from whomay.** An operator opens a leaver case for a
person with their last day. Items: `remove` per backing the person
holds, as the observation-driven case builds them today, plus `check`
per manual app whomay has recorded them holding through an earlier case.
When the people source later drops the person, the observation attaches
to the open case (sets `left_at`) rather than opening a second one; the
automatic opener remains for people whomay never heard were leaving.
The case page keeps "Revoke everything whomay may"; whomay does not
revoke on a date by itself.

**Joiner.** A joiner case exists before day one, so nothing depends on
the new starter knowing what to ask for. Whomay points at people the
people source lists who have not started, on the joiner tile: Entra's
`employeeHireDate` ahead, or a JumpCloud user in the `STAGED` state
(JumpCloud has no hire date field; when the organisation keeps one as a
custom attribute, the source's config names it). The operator opens the
case from that prompt; whomay does not open it alone, because a case
with no items is not yet work (amended 2026-12-23, with decision 7's
"copy first"). An operator also opens one by hand with the name, email,
manager and start date, and whomay creates the person, whom correlation
links to accounts as the sources produce them (decision 2). Items are proposed from a template:
first a **person to clone** or a **bundle**, and, once the sources give
whomay an org chart worth reading, a **peer baseline**: what the people
who share the new starter's manager hold now, one item per app and
entitlement, each with its evidence ("8 of 9 peers have this"), with
department and title narrowing the peers when the source gives them
(decision 7). The manager or the operator adds and drops items before
the start date. Per app: a backed app with a specific
entitlement gives an `add` item that opens an access request (ADR-0008:
the manager and the owners approve; whomay grants through the connector
where the source provisions, else a person records it granted by hand)
and clears when a sync shows the grant; a source-backed app gives an
`add` item that clears when an account for the person appears in that
source; a manual app gives a `check` item. "Not needed", with a reason,
closes an item without a grant. The case closes when every item is
granted or declined. Owners hear when the case opens; the manager and
the admins hear a set number of days before the start (a setting, three
by default) while items are open; day one brings a summary of what is
outstanding. The joiner tile lists people a source began listing with
no case, as prompts. Done means: a person starting in seven days has a
case with proposed items, and on day one the case shows granted against
outstanding from observed state.

Later, not in this ADR: a 30- and 90-day check listing what the person
picked up by request after starting that the baseline lacked, with one
action to add it to the bundle for that peer group; a flag on people
whose manager is missing or deprovisioned, since assignment and the
baseline both rest on the org chart; a standing `check` item that the
first credential went somewhere other than the mailbox it unlocks.

**Bundles.** A bundle is a named set of apps, each with an optional
entitlement: tables `bundle` and `bundle_item`, maintained by operators
beside the apps. "Clone" is the bundle implied by what a named person
holds now, taken from the derived holders with their exact entitlements,
and can be saved as a bundle. Bundles are groups of apps and may be
matched to roles: a bundle can name the title it suits, and a joiner
case for someone with that title proposes it (decision 4). Bundles are
the first place a later birthright or separation-of-duties rule can
attach.

**Mover.** An operator opens a mover case with a target template. Items
are the difference between what the person holds and the target: `add`
where the target has more, as for a joiner; `remove` where the person
holds what the target lacks, handed to the owner with keep or remove,
because movers legitimately keep things; what both have is listed with
no item. Title and manager changes the source reports appear on the
mover tile as prompts, not as cases.

**Suspender.** An operator opens a suspension with a first day away and
an optional return. In this cut the suspender is a checklist (decision
6): per app the person holds, connect layer first, a `check` item handed
to the app's owner, else the operators, saying what to do (revoke the
connect grant, disable the account at the source), cleared by the person
who did it or by observation when a sync shows the grant gone or the
account's `suspended` attribute true. Login-layer grants are left in
place: that is what makes a suspension not a leaver. Reinstating closes
the case and opens the reverse checklist. "Not coming back" converts the
case to a leaver. Later, whomay revokes connect grants itself where it
may and records them as `intended` to restore, the first writer of
ADR-0006's `intended` status.
`suspended` is a normalised account attribute each connector's profile
mapping or enrichment sets (JumpCloud `state`, Entra `accountEnabled`,
Slack `deleted`). Accounts suspended at the source with no case appear
on the suspender tile as prompts.

**Reports.** A fixed list at `/reports`, each a table with a CSV export
and an as-of stamp, exports written to the audit log: who holds what,
per app with layers; privileged accounts and their people; accounts with
no person; leavers and what was removed when; sources and sync health;
review outcomes. The front page's headline numbers move here.

**The front page is the work.** Search first. Then five tiles, each an
icon, a verb and a live count: Joiner, Mover, Leaver, Suspender,
Reports. Then "Waiting on you", pooled across every workflow. Reviews
and requests stay as Workflows tabs and feed that pool; the apps table
leaves the front page for Apps. The top bar becomes Workflows, Apps,
People, Reports, Admin, each with an icon. Sources stay an Admin tab.

**API.** `/api/v1/cases?kind=…`, `/api/v1/cases/{id}`, item actions as
the leaver routes have them; the `/api/v1/leavers…` routes stay as
aliases for one release. `/api/v1/bundles…`. `/api/v1/reports/{name}`
with `?format=csv`.

**Order of work.** Cases generalised, leaver driven from whomay, the
front page and reports first; then the joiner from a clone or a bundle,
with bundles; then the start and profile signals from the sources
(consequences below) and the peer baseline; then the mover; then the
suspender as a checklist, whose evidence needs the `suspended`
attribute in the connectors' mappings.

## Decisions taken (2026-12-23)

1. No revoke on the last day without a click. The operator presses the
   button; a scheduled revoke can be a setting later, off by default.
2. A joiner case can be opened by hand for a person no source lists
   yet, because IT often hears of a start before the directory does.
   Whomay creates the person with a manual link, correlation attaches
   accounts by email as they appear, and a person still unlinked a week
   after the start date is flagged on the tile.
3. For now the operator records the manager's approval once for a
   joiner case; owners still approve their own apps. ADR-0008 otherwise
   stands.
4. Bundles live beside Apps. They are groups of apps and may be matched
   to roles.
5. The top bar becomes Workflows, Apps, People, Reports, Admin, each
   with an icon, and the front page is redesigned around search and the
   tiles. Search stays first.
6. The suspender stays in the plan as a checklist for an app's owner or
   the operators to follow. Whomay neither disables nor revokes for a
   suspension yet: the shipped Baton connectors cannot disable an
   account, and the automatic connect-layer revoke and restore waits.
7. The joiner starts from a copy of a named person, or a bundle. The
   peer baseline follows once the sources give whomay an org chart
   worth reading: at Sol1 four of twenty-one people have a manager and
   none a department or title, because `baton-jumpcloud` emits neither
   and the Entra profiles are blank. Peers will be the manager's other
   reports, narrowed by department and title when present.

## Consequences

- The leaver tables and routes change names; a new migration does it
  and the console redirects.
- `access_grant.status = 'intended'` still has no writer; the
  suspender's automatic revoke and restore will be the first, later.
  The mover and joiner write grants through requests as today.
- Manual apps get holders: every closed `add` or `check` item records
  that the person holds the app, and every closed `remove` that they no
  longer do, which is what ADR-0018 left to workflows.
- The sources must say who has not started and who the peers are.
  `baton-jumpcloud` emits only status and emails, so the JumpCloud
  enrichment grows from the administrators endpoint to
  `GET /api/systemusers`: state, manager, department, title, employee
  type and the configured start-date attribute, written into the same
  profile correlation reads. The Entra enrichment adds
  `employeeHireDate` to its `$select`. `identity` gains `starts_at`.
- A person can exist before any source lists them (decision 2);
  correlation and merge must treat such a person as the one to keep.
- A fixed set of reports is a stop-gap for an organisation's own
  questions; the saved-query engine ADR-0012 mentions would replace it.
- Every tile on the front page is an entry point for operators and a
  count for everyone; viewers see the tiles but can only open what they
  are handed.

## Alternatives considered

- **Separate tables per workflow.** Honest about today's differences
  but four copies of the same lifecycle code, and the engine ADR-0012
  points to would have to unify them anyway.
- **Build the workflow engine first.** Still premature; the four kinds
  here are the cases that tell us which knobs the engine needs.
- **Treat suspension as a leaver with a return date.** Loses the
  distinction people care about: a leaver loses everything, someone on
  leave keeps their logins and loses their network reach.
- **Keep the front page as the apps list.** Apps are the vocabulary, not
  the work; the work is what a person opens whomay for.
