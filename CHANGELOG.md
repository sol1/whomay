# Changelog

Notable changes, newest first. whomay is pre-alpha: until 1.0 a minor
version may change the schema, the API and the console. Migrations only
move forward.

## 1.0.0 (2026-12-23)

The first release with the whole shape in it: sources and apps, people
and owners, the four lifecycle workflows as cases, reviews, requests
and reports. In daily use at Sol1 against JumpCloud, Microsoft Entra ID
and Slack. From here the console and the API grow between minor
versions; migrations only ever move forward. Thanks to Clayton Chin
Quan for his input and inspiration, and to Mick from The Confluencial
for his funny TikToks.

- **Lifecycle cases** (ADR-0020). Leaver cases become one kind of
  lifecycle case, in tables that will also hold joiner, mover and
  suspender cases; every id is kept. An operator can open a leaver case
  before the last day, with the date, a note and the manual apps the
  person holds, each a step for the app's owner to confirm; when the
  people source later drops the person, that attaches to the open case
  instead of opening a second. API: `/api/v1/cases…`; the
  `/api/v1/leavers…` routes stay as aliases for one release.
- **Joiner cases, from a copy of a colleague.** An operator opens one
  before the start date, for a person the people source lists or for one
  it does not yet (whomay makes the person and adopts them by email when
  a source lists them), and ticks what to copy from a colleague's
  access. Each entitlement opens an access request for its owners, with
  the manager's approval recorded once for the case; an account waits
  for the source to show it; a manual app is a step for its owner. Items
  clear when a sync shows the grant or account, and the case closes when
  everything is in place. Doing a manual app's step records the person
  as holding the app, so manual apps now have recorded holders.
- **Bundles.** Named sets of apps a joiner starts from, kept beside the
  apps (`/bundles`): each line an app and, for a backed app, the
  entitlement to grant, named by external id like a backing; a bundle
  may name the title it suits. A colleague's access can be saved as a
  bundle from the joiner form, and a joiner case can start from one.
  API: `/api/v1/bundles…`, `/api/v1/apps/{slug}/choices`.
- **Start dates and the peer baseline.** People carry a start date:
  Entra's `employeeHireDate`, a JumpCloud custom attribute named in the
  source's config, or the date on a joiner case. After each JumpCloud
  sync whomay now lists the directory users for title, department,
  manager, employee type and state, so the org chart fills in from
  JumpCloud as it does from Entra. The joiner tile points at people
  with a start date ahead, and the joiner form can start from what the
  new starter's peers hold, each line saying how many of them have it.
- **Mover cases.** The difference between what someone holds and the
  new role, copied from a colleague, a bundle or their new peers:
  additions go through requests with the manager's approval recorded
  once, removals to the owners who keep or remove, what both have is
  left alone.
- **Suspensions**, as a checklist for the owners (ADR-0020, decision
  6): cut each connect-layer grant and disable each account at its
  source; logins stay. A step clears when the person who did it records
  it, or when a sync shows the grant gone or the account disabled. "Back
  at work" closes the suspension and opens the reverse checklist as a
  joiner-shaped case; "Not coming back" opens a leaver case for today.
- **The front page is the work.** Search, then a tile per workflow
  (Joiner, Mover, Leaver, Suspender) and Reports with live counts, then
  what waits on you. The headline numbers moved to Reports. The top bar
  is Workflows, Apps, People, Reports, Admin, each with an icon. The
  joiner, mover and suspender pages list the people whomay would point
  at until those cases open by hand.
- **Reports.** Who holds what, privileged accounts, accounts with no
  person, leavers and what was removed, sources and sync health, review
  outcomes: each a table with an as-of stamp and a CSV download that is
  written to the audit log. Operators only.
- Workflow items say which app they lead to. A leaver item, a review
  item and a request each carry the apps defined over the grant or
  account, through group memberships, with the layer (login or
  connect); the console shows them after the item.
- `whomay-server source export` and `source import` move a source between
  instances, connector settings included, through a pipe.
- Wording: the last places that said "system" to people now say source.
- **Who may connect** (ADR-0019). A source can be a network control
  (Knocknoc, a VPN, a zero-trust product): its resource types take the
  `network` trait, from the source's "Network resource types" or from
  the connector's own marking. A backing on such a resource is on the
  connect layer; an app with one is gated, and its page separates who
  can log in, who can connect, and who can do both. The person page
  lists what each person can reach, with the targets the control
  publishes. Leaver cases list network items first. Resources show the
  address a source publishes for them.
- Knocknoc is a built-in connector type (`baton-knocknoc`, in its own
  repository), waiting on Knocknoc's `directory.read` API-key scope. App
  holders, suggestions and reach now follow grants through group
  memberships the way effective access always has.
- **Apps** (ADR-0018). What people get access to, as the organisation
  names it, backed by what the sources show: an SSO application or a
  licence, a group's membership, every account in a source, or nothing
  at all for the things nobody syncs. Holders are derived from the
  backings; owners, a description and by-hand instructions sit on the
  app. Sources show their applications and licences as suggestions,
  accepted in one click. The person page lists the apps they hold.
- **Sources** is the word for what were systems, in the console, the API
  (`/api/v1/sources…`) and the command line (`--source`; `--system`
  still works). The top bar is Apps, People, Workflows, Admin; sources
  live under Admin. `/systems/…` addresses redirect.
- Entitlements in the API carry the source's own `external_id`.
- JumpCloud: console administrators who are not directory users used to
  appear as accounts with nothing but an id. After each sync whomay now
  asks JumpCloud who they are and records email, name, role and state;
  they are classified privileged, so they never make a person of their
  own, and the unmatched-accounts list names them. `admin_profile:
  false` in the system's config turns it off.
- Admin keeps one quiet line under its heading whatever the answer to
  the support ask: a link to help from Sol1, and a way to bring the ask
  back for anyone who decides to pay after dismissing it. The support
  state gains `help_url`.
- The top bar no longer shifts between the home page and the others:
  the account links stay at the right edge whether or not the search
  form is shown.
- Settings says on screen why "Send me a test message" is unavailable:
  settings not saved yet, or a login without an email address.
- Single sign-on tolerates an issuer that differs from the provider's
  only by its trailing slash, and the issuer hint names JumpCloud's.
- Single sign-on can send the client secret in the token request body
  (`client_secret_post`, JumpCloud's default) as well as in the
  Authorization header: Settings, Client authentication, or
  `WHOMAY_OIDC_AUTH_METHOD`.
- Auto-create makes a viewer login for anyone the identity provider
  signs in, tied to their person when the people source knows the email
  and left for an admin to tie otherwise. It used to turn away anyone
  the people source did not know yet, which made the first sign-in
  impossible before the first sync.
- A single sign-on that matches no login is logged with the email and
  subject the provider sent, so an admin can see what to fix. A sign-in whose groups map
  nowhere, or whose token carried no groups claim, is logged too.
- Signing out shows the login page again. The console's handling of a
  lost session fought its own session refetch and never settled.

## 0.1.1 (2026-12-18)

First public release, under the GNU Affero General Public License
version 3 (ADR-0016).

- Syncs any Baton connector over gRPC into Postgres with history:
  resource types, resources, accounts, entitlements, grants. JumpCloud,
  Microsoft Entra ID, Slack and the Baton demo ship in the image.
- People from a people-source system, accounts elsewhere matched by
  email, reporting lines from the source's manager field with manual
  overrides, merge of duplicates, privileged accounts folded into the
  person behind them, service accounts classified apart.
- Entra ID: managers, titles, departments and user type read from
  Microsoft Graph after each sync, because the connector leaves them
  out.
- Owners of systems, resources and entitlements, from ownership grants
  or set by hand.
- Workflows: access review campaigns by manager or by owner; access
  requests with manager and owner approval and fulfilment through the
  connector; leaver cases that hand what a departed person still holds
  to the people who can remove it and close on evidence from later
  syncs.
- Effective access for any account or resource with every path, direct
  and through groups, as a table and a graph.
- Console with local login, three roles (admin, operator, viewer),
  groups mapped to identity-provider groups, single sign-on through
  OpenID Connect, email notifications.
- Settings in the console with secrets encrypted at rest; the
  environment as fallback. A connector catalogue that builds the system
  form from the connector chosen, with setup steps and pastes, and
  custom types for other Baton connectors.
- System deletion with typed confirmation, written to the append-only,
  hash-chained audit log.
- Account status follows the connector's resource status, so
  deactivated Slack users are recorded as deleted.
- The honesty box: the console asks admins for a one-off $50 and takes
  a support key, signed by Sol1 and verified offline, or a "later" or
  "never" answer. `whomay-server support` issues and checks keys.
