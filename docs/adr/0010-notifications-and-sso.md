# ADR-0010: Notifications by email, sign-in through the identity provider

Status: Accepted (2026-12-18)

## Context

Reviews, approvals and leaver cases only work if the people they wait on
hear about them and can get in. Until now the console told nobody
anything, and every user needed a local password set by an admin.

## Decisions

**An outbox, not direct sending.** Wherever something comes to wait on a
person (a campaign opens, a request needs approving or is settled, a
leaver's things are handed out) a row is written to `notification` in the
same code path, with who, what, and the console path to go to. A
background task delivers the outbox by SMTP every twenty seconds and
records the outcome on the row; five failures give up. Without an SMTP
URL the rows are marked skipped, so a deployment without mail still shows
under Admin what would have gone out. Request handlers never wait on a
mail server.

**Recipients are people first.** A person is written to at their primary
email from the people source. A console user is written to at their own
email, else their person's; the console user email is mainly for admins
without a person.

**Sign-in through the organisation's provider**, by OpenID Connect
authorization code with PKCE, discovered from the issuer URL. The state,
nonce and verifier of an attempt live in a table for fifteen minutes; the
provider's subject is stored on the user. A verified sign-in finds the
user by subject, else by email (and ties them), else, when auto-create is
on, makes a viewer for whoever the provider vouches for, tied to the
person the people source knows by that email when there is one and left
for an admin to tie otherwise. Who may use whomay is then the provider's
application assignment plus the group requirement (ADR-0015); an earlier
rule that the people source had to know the person first made the first
sign-in impossible before the first sync and added nothing the group
requirement does not do better. Anyone else is turned away with a reason
the login page explains. Roles are never taken from the provider: whomay's admins
decide who is an admin. Users made this way have no usable password; local
password sign-in remains for break-glass and for installations without a
provider.

## Consequences

Notification text is plain and short, one message per event per
recipient, with a link; digests and reminders (a review due tomorrow) are
the obvious next step and belong in the same outbox. Group claims from the
provider could one day set roles; until then the mapping is explicit. Only
one provider per deployment, which matches single-tenant use.
