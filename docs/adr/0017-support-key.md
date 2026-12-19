# ADR-0017: The honesty box, and the key that closes it

Status: Accepted (2026-12-18)

## Context

whomay is free software under the AGPL (ADR-0016) and Sol1 means to keep
building it. The licence protects against a cloud provider selling it
as a service; it does nothing to pay for the work. Sol1 wants to ask
each installation for a one-off contribution, $50 once, for life, and
to stop asking once it is paid, without turning whomay into something
that phones home, checks a licence server, or stops working.

## Decision

The console shows the ask to admins, at the top of Admin, until it is
answered one of three ways: by saving a key, by asking to be reminded
in a month, or by asking never to be asked again. All three are kept in
the `setting` table (`support.key`, `support.decision`,
`support.snoozed_until`). Admin, Settings shows where things stand and
lets any of the three be changed later, so "never" is not final and a
key can be entered after the fact.
Whatever the answer, one quiet line stays under the Admin heading:
a link to help from Sol1 (`whomay_core::support::HELP_URL`) and, until
a key is saved, a way to bring the ask back for anyone who decides to
pay after dismissing it. Dismissing the ask must never hide the way to
pay or to reach Sol1.

A key is an Ed25519 signature. The payload is a format version, a
random eight-byte id and the day of issue; the signature is Sol1's,
made with a secret that never enters the repository. The public key is
compiled into `whomay_core::support::PUBLIC_KEYS`, a list, so the
secret can be rotated by adding a public key without the keys already
sold going bad. The server verifies a key offline when it is saved and
every time the state is read; nothing is sent anywhere. The id is the
handle Sol1 keeps in its ledger of who paid for which key.

`whomay-server support keygen` makes a signing key, `support issue`
signs a key and prints the ledger line, `support verify` checks one
against the build. The payment itself happens outside whomay, at the
address the panel links to; the key is sent back by hand.

## Consequences

- Under the AGPL anyone may remove the ask or replace the public keys,
  and a fork with its own honesty box is expected to. The key is a
  receipt, not a lock, and the code says so.
- No network dependency, no licence server, no expiry, nothing that
  fails. A lost signing secret means a new public key in the next
  release and the old one staying in the list.
- The ask is a cost to the admin's attention, once. It is one panel,
  shown to admins only, with the two ways to decline as visible as the
  way to pay.
- Payment and key delivery are manual for now. If that becomes a
  burden, a page that takes the payment and issues the key with the
  same `issue` code is the next step, and a new ADR.
