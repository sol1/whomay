# Joiner cases: sort out a new starter's access before day one

A proposal written outside the repository on 2026-12-23 and brought in
verbatim; ADR-0020's joiner section follows it. Inspired by "Pitching
employee onboarding" by Mick from The Confluencial (@the.confluencial
on TikTok), with thanks.

## Problem

New starters often arrive with no accounts, then discover which
systems they need over their first weeks through ad hoc requests.
IT hears about the start date late or not at all. whomay covers
the leaving end (leaver cases) but has no counterpart for arrivals.

## Proposal

A fourth built-in workflow, the joiner case, in the ADR-0012 shape:

- Opens when a sync sees a new person in the source with a future
  start date, or when an admin opens one by hand (name, manager,
  start date).
- Items: one per proposed grant, drawn from a peer baseline, i.e.
  what people with the same manager, department or title hold now.
  Show the evidence ("8 of 9 peers have this").
- Assigned: entitlement owner, then resource owner, then system
  default, then admins, as for leaver cases. The manager can add
  or drop items before the start date.
- Actions: approve (grant through the connector where supported),
  granted by hand, not needed (with a reason).
- Closes on evidence: a later sync shows the grant on the person's
  account. The case closes when every item is granted or declined.
- Notifies: owners when the case opens; manager and admins N days
  before start if items are still open; a day-one summary of
  anything outstanding.

## Follow-ups (possibly separate issues)

- 30/90-day joiner check: list access the person picked up by
  request after starting that wasn't in the baseline, with one
  action to add it to the baseline for that peer group.
- Org chart staleness: flag people whose manager is deprovisioned
  or missing, since assignment and baselines both depend on it.
- First-credential item: a manual item confirming the initial
  password went somewhere other than the mailbox it unlocks.

## Out of scope

Laptops, compliance training, buddy assignment.

## Acceptance

- A person starting in 7 days has a case with proposed items.
- On day one the case shows granted vs outstanding from observed
  state.
- Nothing depends on the new starter knowing what to ask for.

## Open questions

- Which source field carries start date for JumpCloud and Entra
  (employeeHireDate?), and does the people layer store it?
- Peer group: manager, department, title, or configurable?
- Does this need its own ADR?
