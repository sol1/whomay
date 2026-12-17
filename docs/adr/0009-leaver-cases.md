# ADR-0009: Leaver cases

Status: Accepted (2026-12-18)

## Context

The point of the product is the question "should they still have this".
The sharpest form of it is the leaver: the people source stops listing
someone, and whatever they still hold anywhere is access nobody intends.
Until now whomay counted those people and listed their accounts, but
nothing turned the count into work, and nothing said when the work was
done.

## Decision

When a correlation marks a person deprovisioned and they still hold a
current account anywhere (a second account in the source system, such as
a privileged twin, counts), a **leaver case** opens for them. The case
holds one **item** per current account and one per direct grant on those
accounts. Access through group membership is not an item of its own: it
goes when the membership grant does.

Each item is handed to the owner that answers for the thing: the
entitlement's owners, else the resource's, else the system's default, and
for the account itself the system's default owner. Nobody means admins.

An item is **cleared** only by observation: a later sync closes the
account or grant, whoever removed it. People record what they did, not
what is true: an admin can have whomay **revoke** a grant through the
connector where the system allows provisioning; anyone the item is
assigned to can say they **removed it by hand**; and they can decide it
is **kept** on purpose, with a reason. Revoked and manual items wait for
the sync that confirms them. A case closes itself when every item is
cleared or kept, or when the person is back in the source; an admin can
close one earlier with a note. A later case for the same person does not
relist what an earlier case kept.

Reconciliation runs at the end of every correlation, so a sync of any
system can open a case, add to one, clear items or close it.

## Consequences

Accounts cannot be removed through the connector yet, only grants: Baton
has resource deletion, but no connector whomay ships supports it, so the
account item is always handwork or a decision to keep. The list of what a
leaver held is frozen at what whomay had observed; access whomay never
saw is not in the case, which is an argument for connecting more systems,
not for trusting the case as complete.
