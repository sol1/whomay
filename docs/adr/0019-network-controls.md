# ADR-0019: Network controls, and who may connect

Status: Accepted (2026-12-20)

## Context

Every source so far answers "who may log in": an account, an SSO
binding, a licence, a group that grants a role. Knocknoc answers a
different question. A knoc is an ACL on one enforcement point (an
HAProxy frontend, an ipset, a cloud security group, a firewall), a user
who may open it has their IP let through for a while, and whether they
also have an account behind it is somebody else's business. VPNs, and
zero-trust products such as Zscaler and Netskope, are the same shape:
a person may *reach* a target, and reaching is not using.

Whomay has to carry that distinction rather than flatten it, because
the sharpest leaver question is "can they still get to it", and because
a knoc that admits someone with no account behind it is exposure that
no per-app review would ever list.

Knocknoc's own model (read from its source): users, groups, knocs with a
name, URL, category, grant type and maximum duration, standing
assignments from users and groups to knocs, and **grants**, which are
sessions: a user's IP on a knoc from a start to an expiry. Its admin API
is session-bound; API keys are scoped to allowlist reads, agent
registration and user sessions only.

## Decision

A network control is a **source** like any other. What is new is a
dimension on access, not a new kind of thing.

- **The `network` trait.** Baton has no such trait, so whomay derives it
  at ingest: a resource type is marked `network` when the source's
  config lists its slug in `network_types`, or when any of its
  resources carries `profile.network = true`, which is how connectors
  Sol1 writes say it themselves. Everything downstream tests the trait
  only.
- **Targets.** A network resource's profile may carry `url` and
  `targets` (hosts, CIDRs, ports) in the source's words. Whomay stores
  them as they come and reads them for display and for matching; it
  does not normalise addressing beyond that.
- **Layers on backings.** An app's backing has a layer: `connect` when
  it points at a network resource or one of its entitlements, `login`
  otherwise. The layer is derived from the trait, never chosen by hand.
  An app with a connect backing is **gated**.
- **Effective access is both.** For a gated app, holders are counted by
  person on each layer, and the app shows who can log in and connect,
  who can log in but not connect, and who can connect but has no login.
  The third set is the one worth looking at.
- **Sessions are usage.** Knocknoc's grants, and their like elsewhere,
  are never grants in whomay's sense. They become last-used evidence on
  the standing assignment when a connector supplies it; this ADR
  reserves the place, the connector fills it.
- **Leaver cases cut the network first.** Items on network resources
  are listed before the rest, because they are the quickest to remove
  and the most consequential.
- **A person can reach.** The person page lists the network resources
  their accounts may open, by control, with the targets, beside the
  apps they hold. The app page shows the layer of every backing and
  every holder.

The Knocknoc connector is `baton-knocknoc`, a Go connector on the Baton
SDK (ADR-0004), which keeps whomay's one protocol and gives Sol1
something publishable. It needs a read scope on Knocknoc's API key that
exposes users with memberships, groups, knocs and the two assignment
tables; a write scope comes later for revocation from a leaver case.
Both are a feature request against Knocknoc, which Sol1 also owns.

## Consequences

- Nothing changes for sources without network resources.
- `network_types` is one more non-secret config key on a source, set in
  the source form; connectors Sol1 writes need no config because they
  mark their resources.
- Matching a knoc's URL to an SSO application's URL to suggest a connect
  backing is desirable and not done yet; the data is stored so it can
  be.
- The starter, leaver and mover workflows (ADR-0020) inherit layers
  without further design: a starter's connect items are provisioned
  through the control where it allows it, and a leaver's come first.
