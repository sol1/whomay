# ADR-0008: The people layer: org chart, owners, classification, reviews, requests

Status: Accepted (2026-12-17)

## Context

Everything that makes governance more than inventory needs two answers:
who is responsible for this person, and who is responsible for this
thing. Approvals and access reviews are routed to those two. Sol1's own
directory also shows a pattern common everywhere: one human holds a
regular account and a privileged one (`jane@` and `jane+admin@`), and
the two must be the same person without being the same account.

## Decisions

**Reporting lines** come from the identity source's user profile
(JumpCloud's manager field; Entra's manager relationship later) and are
stored as holding periods in `reports_to`, with `identity.manager_id`
mirroring the current one, so "who was X's manager when this was
approved" keeps an answer. A line set in the console wins over the
source until it is handed back. Loops and self-reporting are rejected.

**Owners** are holding periods on a system, resource or entitlement.
Resolution walks up: the entitlement's owners, else the resource's, else
the system default. Connectors' ownership-purpose grants produce owner
rows automatically; everything else is set by hand.

**Account classification**: every current account is `regular`,
`privileged` or `service`. A per-system regular expression
(`config.privileged_pattern`, default: a plus tag containing `admin`)
matched against login, email and name marks privileged accounts; the
connector's account type marks service accounts; a classification set
by hand wins. A privileged account never creates a person: it joins the
person behind the regular account with the same base email, and a
person created from one earlier is folded in. Reviews can be scoped to
privileged accounts; a request names which of a person's accounts the
access is for, and the person page tells them apart.

**Reviews**: a campaign turns every current account grant in scope into
an item with one reviewer, the holder's manager or the owner that
answers for the entitlement (an owner's own grants go to their
manager). Nobody to ask means admins decide. Non-admins decide only
their own items. Decisions to remove are checked against later syncs
and shown as still held until the grant goes; where the system allows
provisioning, an admin can have whomay revoke it.

**Requests**: the target's manager and the owners of what is asked for
must approve; nobody approves their own request, and a requester who is
one of the approvers has approved by asking. When nobody can be asked,
admins decide. An approved request is fulfilled by whomay through the
connector when the system has `provisioning` on, otherwise by hand and
recorded. Either way the next sync is the proof.

**Provisioning** is off per system until an admin turns it on. The
connector is started with `BATON_PROVISIONING=true` only then, asked
once, and stopped.

## Consequences

Merging people stays for true duplicates (same name, or a plus tag the
rule does not know), and is a manual act. Multiple owners of one thing
get one reviewer per item (the first by name) in owner reviews; anyone
owning it can still be given the item by an admin. Request approval is
"everyone named must agree"; richer policies (any one owner, extra
approvers for privileged access) are the obvious next step and belong
in a policy table rather than in code.
