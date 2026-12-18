# ADR-0005: Licence

Status: Superseded by ADR-0016 (2026-12-18)

## Context

Options were Apache-2.0 and AGPL-3.0. The ecosystem whomay builds on (Baton,
Cedar, Cartography, Syncope) is Apache-2.0; midPoint's EUPL is part of why
it never grew a connector ecosystem. The expected revenue is support, hosting
and integration work rather than a licence moat.

## Decision

Apache-2.0 for the core and connectors. Contributions under the Developer
Certificate of Origin; no CLA.

## Consequences

Anyone may offer whomay as a service. Open-core add-ons remain possible
later without relicensing. If the business later needs the AGPL, that is a
relicensing of future versions only and a new ADR.

The `LICENSE` file is already Apache-2.0; this ADR is Proposed until the
project owner confirms the choice.
