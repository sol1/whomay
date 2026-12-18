# ADR-0016: Licence is AGPL-3.0

Status: Accepted (2026-12-18)

Supersedes ADR-0005.

## Context

ADR-0005 proposed Apache-2.0, to match the ecosystem whomay builds on
and because the expected revenue is support, hosting and integration
work. Before the first public release the project owner set a second
requirement: whomay must be open source, and a cloud provider must not
be able to take it and sell it as a hosted service without giving
anything back.

No licence the Open Source Initiative approves can forbid a field of
use, hosting included. The licences that do forbid it (the Business
Source License, Sentry's Functional Source License, the Elastic License,
the SSPL) are source-available, not open source: distributions will not
package them and many organisations will not adopt them. The one open
source licence written for the hosted case is the GNU Affero General
Public License: anyone who runs a modified whomay for others over a
network must offer those users its complete source under the same
licence. It does not stop a provider hosting an unmodified copy, but a
provider cannot build a differentiated service on it without publishing
the differentiation, and the large clouds exclude AGPL code as policy.

## Decision

whomay is licensed under the GNU Affero General Public License, version
3 only (`AGPL-3.0-only`). The `LICENSE` file is the licence text as
published by the Free Software Foundation.

Contributions are accepted under the same licence with a Developer
Certificate of Origin sign-off, as ADR-0005 intended. There is no
contributor licence agreement.

Sol1 may host whomay for others, as may anyone, under the licence's
terms.

## Consequences

- The project can call itself open source, be packaged by
  distributions, and take contributions on the usual terms.
- The licence is compatible with the project's dependencies: the Rust
  crates are MIT or Apache-2.0 licensed, which AGPL-3.0 may incorporate.
  Baton connectors are separate programs talking to whomay over gRPC,
  and their Apache-2.0 licence is untouched by this decision.
- A future proprietary edition or dual licence would need the copyright
  in every contribution, which the DCO does not give. Choosing it later
  would mean introducing a contributor licence agreement from that
  point, and it would not cover earlier contributions.
- Organisations with a blanket ban on AGPL will not run whomay. That
  is the trade accepted here.
- The protection is an obligation to share, not a prohibition. If a
  prohibition turns out to be needed, the move is to a source-available
  licence by a new ADR, which only the copyright holders can make, so
  the DCO-only policy is what keeps that door open as long as Sol1 and
  its contributors hold the copyright between them.
