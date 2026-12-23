# Connectors

whomay drives [Baton](https://github.com/ConductorOne/baton-sdk)
connectors: Go binaries that each know one system and speak one gRPC
service. The image ships four. The source form under Admin, Sources is
built from the connector you pick, asks for exactly what it reads, and
repeats the steps below; this page is the long version.

A connector's settings are entered in the console and stored encrypted.
The server's environment is a fallback: a variable named with the
upper-cased source slug as prefix, such as `JUMPCLOUD_BATON_API_KEY`,
reaches `baton-jumpcloud` as `BATON_API_KEY` when the console holds
nothing for it. The form says which it is using.

Every source can be synced on a schedule or by hand. Tick "People
source" on the one source that knows who your people are; accounts in
every other source are matched to those people by email. Tick
"Provisioning" only where whomay should be allowed to grant and revoke.

## JumpCloud

1. In the JumpCloud admin portal, create an API key inside the
   organisation you are syncing, for an administrator with a read-only
   role.
2. Add a source with the JumpCloud connector and paste the key. Leave
   the organisation id empty: naming one alongside a key created inside
   the organisation makes JumpCloud answer 401 and the sync fails at its
   first call, `failed to list directories: authentication failed`.

A multi-tenant portal key can list users once you add
`--arg --org-id=<id>` to the source, but JumpCloud refuses the
admin-user lookup the connector makes for every user when the
organisation comes from a header, so such syncs fail with 403. Use a
key created inside the organisation.

JumpCloud's console administrators are not directory users. One who
also has a directory user comes out as that user's account; one who does
not (the console's own admins, API service accounts) is granted console
administration by id only, so after each sync whomay asks JumpCloud's
administrators endpoint who they are, with the same key, and records
their email, name, role and state. Such an account is classified
privileged, so it never makes a person of its own, and it shows under
unmatched accounts with a name until someone links it to a person or
marks it a service account. Set `admin_profile: false` in the source's
config to leave them as ids.

The connector's user profile is as thin: no title, department, manager
or state. So after each sync whomay also lists the directory users
(`GET /api/systemusers`) with the same key and writes title, department,
employee type and id, location, manager and state (`STAGED` before the
first day) into each user's profile, where correlation reads them for
the person and the org chart. JumpCloud has no start-date field; if the
organisation keeps one as a custom attribute, name it in the source's
config as `start_date_attribute` and whomay reads it as the person's
start (ADR-0020). Set `user_profile: false` to turn the listing off.

From the command line, with the key in the environment:

```sh
JUMPCLOUD_BATON_API_KEY=… docker compose run --rm server sync \
  --source jumpcloud --name JumpCloud --connector baton-jumpcloud --identity-source --every 3600
```

## Microsoft Entra ID

1. In the Microsoft Entra admin center, open App registrations and
   press New registration. Name it whomay, keep it single tenant, and
   leave the redirect URI empty.
2. On the app's Overview page copy the Directory (tenant) ID and the
   Application (client) ID.
3. Under Certificates & secrets, add a client secret and copy its
   Value, not its ID. It is shown once.
4. Under API permissions press Add a permission, choose Microsoft
   Graph, then the **Application permissions** tile (not Delegated),
   and add `User.Read.All`, `Group.Read.All`,
   `RoleManagement.Read.Directory` and `LicenseAssignment.Read.All`.
   The connector lists the tenant's licence SKUs, which is what the
   last one is for; `Organization.Read.All` covers it too. For
   provisioning, use `Group.ReadWrite.All` and
   `RoleManagement.ReadWrite.Directory` instead of the read ones.
5. Press Grant admin consent and confirm. The button is greyed out
   unless the signed-in account is a Global Administrator or
   Privileged Role Administrator; Application Administrator is not
   enough for Graph application permissions. Each row should then show
   Granted in the Status column.
6. Add a source with the Microsoft Entra ID connector and enter the
   tenant id, the client id and the secret's value.

The connector syncs users, groups, directory roles and licences. It
does not report who manages whom, or titles and departments, so after
each sync whomay reads those from Microsoft Graph with the same
credentials and the org chart fills in from Entra's manager field.
Untick "Read managers, titles and departments from Microsoft Graph" on
the source to turn that off.

Guests (users whose login contains `#EXT#`) are synced like members and
appear under People as accounts with no person unless the people source
knows them.

If a sync fails with `Insufficient privileges to complete the
operation`, the credentials are right (a token was issued) and a
permission is missing or not consented. `failed to get users
collection` means `User.Read.All`; `failed to get subscribed skus`
means `LicenseAssignment.Read.All`. Check Enterprise applications,
whomay, Permissions: it lists only what has actually been consented,
with its type.

From the command line:

```sh
ENTRA_BATON_MS365_TENANT_ID=… ENTRA_BATON_MS365_CLIENT_ID=… ENTRA_BATON_MS365_CLIENT_SECRET=… \
docker compose run --rm server sync --source entra --name "Entra ID" --connector baton-ms365 --every 3600
```

## Slack

1. At api.slack.com, press Create New App and choose "From an app
   manifest". Pick the workspace and paste the manifest the source form
   offers (bot scopes `users:read`, `users:read.email`,
   `users.profile:read`, `team:read`, `usergroups:read`,
   `channels:read`, `channels:join`, `groups:read`).
2. Install the app to the workspace.
3. Under OAuth & Permissions copy the Bot User OAuth Token, which starts
   with `xoxb-`, and add a source with the Slack connector.

The connector syncs users, the workspace, user groups (the @handles)
and workspace roles (primary owner, owner, admin), so admins show up as
grants an owner campaign can ask about. Deactivated users are recorded
with the status `deleted`. Single-channel and multi-channel guests who
are not in the people source appear under People as accounts with no
person, which is the list of contractors and clients worth a look.

Channel membership is not synced: the connector's README mentions
channels, but the current release has no channel resource type. On a
Business+ plan, a user token with the admin scopes in the "Business+
user token" field adds Business+ roles and, with SSO, identity-provider
groups.

From the command line:

```sh
SLACK_BATON_TOKEN=xoxb-… docker compose run --rm server sync --source slack --name Slack --connector baton-slack --every 3600
```

## Moving a source between instances

A source's connector settings are encrypted under the server's own key,
so copying database rows between two whomay instances does not work. The
command line moves one source whole, settings included:

```sh
docker compose exec -T server whomay-server source export --source slack \
  | ssh other-host 'docker exec -i whomay whomay-server source import'
```

`source export` prints the source as JSON with its settings decrypted,
so pipe it straight into `source import` on the other side rather than
into a file. `source import` creates or updates the source under the
exported slug (or `--source` for another) and stores the settings under
the receiving instance's key. The first sync there still needs the
connector binary to be in that instance's image.

## The demo connector

`baton-demo` fabricates a small tenant and needs no credentials. Add a
source with it to see the console with data, and delete the source
when you are done: Edit it under Admin, Sources, press Delete source,
and type its slug back.

## Any other Baton connector

Release tarballs for every connector are on the matching
`ConductorOne/baton-*` GitHub repository. Put the binary on the
server's `PATH` (for the image, a derived Dockerfile that copies it
into `/usr/local/bin`), then under Admin, Connectors define a type:
the binary's name, the `BATON_*` variables it reads and which are
secret, any flags, and the steps to take at the provider. Sources using
that type get the same form as the built-in ones. ADR-0013 explains the
catalogue; ADR-0004 explains why whomay drives the gRPC service rather
than reading c1z files.

## Knocknoc

[Knocknoc](https://knocknoc.io) is a network control: a user who may open
a knoc has their address let through an ACL on a firewall, load balancer
or cloud account for a while. whomay reads it with
[`baton-knocknoc`](https://github.com/sol1/baton-knocknoc), which emits
users, groups, knocs and agents, with the standing assignments of users
and groups to knocs as grants. Knocs come out as applications marked as
network controls, with their URL and targets, so an app backed by one is
gated and shows who may connect (ADR-0019). Knocknoc's own grants are
sessions, not access rights, and are not synced.

1. In the Knocknoc admin portal, create an API key with the
   `directory.read` scope. That scope is a feature request against
   Knocknoc at the time of writing; the connector cannot read the
   directory without it.
2. Add a source with the Knocknoc connector, give the server's URL and
   paste the key. Leave "Include hidden knocs" off unless the knocs
   hidden from admins should be governed too.

```sh
KNOCKNOC_BATON_URL=https://knocknoc.example.com KNOCKNOC_BATON_API_KEY=… \
  docker compose run --rm server sync --source knocknoc --name Knocknoc --connector baton-knocknoc --every 3600
```

## Network controls

Some sources answer "who may connect" rather than "who may log in":
Knocknoc, a VPN, a zero-trust product. whomay treats them as sources like
any other and marks their resource types with the `network` trait
(ADR-0019), derived at ingest: name the resource type slugs in the
source's form under "Network resource types" (`network_types` in its
config), or let the connector mark its resources with `network: true`
in their profile, as the connectors Sol1 writes do. A network resource's
profile may also carry `url` and `targets` (hosts, CIDRs, ports) in the
control's own words; the console shows them and the person page lists
what each person can reach.

An app backed by a network resource is gated: its page separates who can
log in, who can connect, and who can do both. Leaver cases list network
items first.

## Removing a source

Edit the source under Admin, Sources and press Delete source. The
console lists what goes with it (its accounts, resources and grants,
the review items, leaver items and requests about them, and the people
it created if it was a people source) and asks for the source's slug
typed back before it does anything. The deletion lands in the audit log
with who asked.
