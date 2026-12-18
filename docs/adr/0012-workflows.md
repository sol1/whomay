# ADR-0012: Workflows are one kind of thing

Status: Accepted (2026-12-18)

## Context

Access reviews (ADR-0008), access requests (ADR-0008) and leaver cases
(ADR-0009) were built one after another, each with its own page and its
own entry in the top bar. Put side by side they have the same shape:
something opens, it breaks into items, each item is handed to a named
person, that person acts, and the whole thing closes. The console did not
say so. Three top-level entries for three instances of one idea would
become six when the next three arrive, and organisations will eventually
want to define workflows of their own (a privileged-account attestation,
a contractor end-date check, a "grant appeared outside a request"
follow-up) without whomay growing a page for each.

## Decision

**One section.** The console groups reviews, requests and leaver cases
under **Workflows**, at `/workflows/<kind>`, as tabs of one page with one
head. The top bar carries a single entry with one badge: everything
waiting on the signed-in person, across workflows. The section's overview
pools those items in one list, grouped by workflow, and describes each
workflow in a row: what starts it, who acts, how many are open. The old
addresses redirect, query string and all, because notification mail sent
before this change points at them.

**One shape.** Every workflow in whomay, built in or (later) defined by
an organisation, keeps to this:

1. It **opens on an event**: an admin's action (a campaign), a person's
   ask (a request), or an observation from a sync (a leaver).
2. It breaks into **items**, one per thing to decide about: a grant, an
   account, an approval.
3. Each item is **handed to a named person** resolved from the org
   layer: the holder's manager, the owner of the thing, the system's
   default owner. Nobody resolved means admins. The assignee is recorded
   on the item, not computed on the fly, so a later org change does not
   silently move work.
4. The assignee has a **small fixed set of actions**, each recorded with
   who, when and why, and each with a clear meaning for the connector
   (revoke this, grant this, nothing).
5. It **closes on evidence** where evidence exists: a sync shows the grant
   gone, the account gone, the person back. Where no evidence can exist
   (a campaign's "keep"), a person closes it and the note says why.
6. Handing out items and settling them **notifies** through the outbox
   (ADR-0010), never from a request handler.

A new built-in workflow that cannot keep to this shape needs an ADR
saying which rule it breaks and why.

**Not yet: a workflow engine.** Organisation-defined workflows are the
direction, not this change. Three instances are enough to see the shape
and not enough to know which knobs matter. When the engine comes it will
need, at least: a vocabulary of triggers whomay already observes (person
deprovisioned, account classified privileged, grant appeared with no
request behind it, campaign due date passed); an item source, which is a
query over grants and accounts; an assignee rule from the list in point
3; the allowed actions and their connector meaning; a closure rule; and
the notification texts. The built-ins should be expressible in it, which
is why they must keep to the shape above now.

## Consequences

- `web/src/pages/Workflows.tsx` owns the section head, tabs, badges and
  overview; the three workflow pages render inside it and lost their own
  `h1`. Their detail pages (a campaign, a request, a case) sit outside
  the tabs with crumbs back to the section.
- Notification paths written by `whomay_db::notify` point under
  `/workflows/`; the console redirects the old paths.
- The overview is where a catalogue of organisation-defined workflows
  would appear; nothing about it is special to the three built-ins beyond
  the three queries it runs.
- Counts and badges are computed in the browser from the lists each
  workflow already serves. A single "what waits on me" endpoint can
  replace them when the lists grow.

## Alternatives considered

- **Keep the flat top bar.** Honest for three; wrong for six, and it hides
  that these are one kind of thing.
- **Build the engine now.** Premature: the three built-ins differ in
  details (who may close, whether evidence exists) that a general design
  would have to guess at.
- **A sidebar with sections.** More room, but the console is a few pages
  wide and the top bar still fits; revisit if a second section appears.
