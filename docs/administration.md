# Running whomay

## Install

whomay is one container beside a Postgres. The compose file in the
repository starts both and works on its own:

```sh
mkdir whomay && cd whomay
curl -fsSLO https://raw.githubusercontent.com/sol1/whomay/main/docker-compose.yml
docker compose pull
docker compose up -d
```

Open http://127.0.0.1:8080. The first visit asks you to create the
admin login; claim it before you put the console where others can
reach it. The compose file binds to 127.0.0.1 only. To serve it to
others, put a TLS-terminating reverse proxy in front, set the base URL
under Admin, Settings (the links in mail use it), and run the server
with `WHOMAY_COOKIE_SECURE=true` so the session cookie is only sent
over HTTPS.

Upgrading is `docker compose pull && docker compose up -d` again. The
new server applies its migrations on start, and migrations only ever
move forward, so a newer image always upgrades an older database and
an older image must not be started against a newer one. Images are
published for amd64 and arm64 as `ghcr.io/sol1/whomay:<version>` and
`:latest`; `WHOMAY_VERSION` in `.env` picks one.

## Secrets and backups

Everything you type into the console that is secret (connector keys,
the mail password, the single sign-on client secret) is encrypted
before it is stored, under a key the server writes to its data volume
on first start. **Back up that volume together with the database**, or
provide the key yourself as `WHOMAY_SECRET_KEY` (64 hex digits) in
`.env`, so a backup of the database alone is enough. Without the key a
restored database holds secrets nobody can read; you would enter them
again. The API never returns a secret, only whether one is set.

The environment is a fallback for installations that prefer it:
`.env.example` lists the database URL, the listen address, the data
directory and key, and a variable for every console setting and
connector variable. What the console holds wins over the environment.

## Roles, users and sign-in

Three roles: **admin** configures, **operator** runs governance,
**viewer** reads and acts on their own queue. Local users live under
Admin, Users, with a password; link each to the person they are, so
the things that person answers for reach them.

Single sign-on is any OpenID Connect provider: issuer, client id and
secret, and the claim that carries groups, under Admin, Settings. Users
who sign in that way have no password. Groups under Admin, Groups map
the provider's group names to whomay's roles, and a user's role is the
highest of their groups'. Test the provider from the settings page
before you rely on it.

## Mail

Reviewers, approvers and the people handed case items are told by mail
when something waits on them. Admin, Notifications holds the mail
server and the sender; Send a test message checks it. Without mail
configured whomay still records every notification, and Admin,
Notifications shows what would have gone. Every link in mail points
under the base URL.

## Sources and connectors

Add a source under Admin, Sources: pick a connector, and the form asks
for exactly what that connector needs and walks you through the steps
at the provider. Tick "People source" on the one that knows your staff.
Set a schedule, or leave it manual and press Sync now. Each sync is
recorded with its report; a failed sync says why on the source's page.
Setup for the shipped connectors, the permissions to grant and the
pitfalls, is in [connectors.md](connectors.md).

Provisioning is per source and off by default. With it on, whomay can
grant and revoke through the connector: fulfil approved requests,
revoke what reviews remove and what leavers still hold. Turn it on for
a source once you trust what whomay shows for it.

Any other Baton connector works: under Admin, Connectors describe its
binary and the variables it reads, and the source form follows that
description. The console tells you whether the server has the binary.

Deleting a source takes everything known through it, in order, after a
preview of what goes. Moving a source between two whomay installations
keeps its settings, re-encrypted on arrival:

```sh
docker compose exec -T server whomay-server source export --source slack \
  | ssh other-host 'docker exec -i whomay whomay-server source import'
```

## Owners first

Nothing in the workflows works well until somebody owns things.
Owners come from connectors' ownership grants where there are any; for
the rest, set the owner of each source, app, resource or entitlement
that matters, on its page. The source's owner is the fallback for
everything in it, so one owner per source is a good day one.

## The honesty box

whomay asks each installation's admins for $50, once, for life, at the
top of Admin, and gives a key in return that turns the ask off. Remind
me in a month and never ask again are honoured. A quiet line under the
Admin heading stays whatever you answered, with a link to help from
Sol1 and a way back to paying. The key is checked offline against a
public key in the build; nothing phones home, and nothing stops working
without one. [support-keys.md](support-keys.md) has the details.

## The command line

The server binary has a few subcommands, run inside the container:

```sh
docker compose exec -T server whomay-server --help
docker compose run --rm server sync --source demo --connector baton-demo   # one sync, report on stdout
docker compose exec -T server whomay-server user --help                     # console users
docker compose exec -T server whomay-server source export --source jumpcloud
docker compose exec -T server whomay-server openapi > openapi.json
```

With no subcommand the binary is the server, which is what the
container runs; `--no-scheduler` runs one that never syncs on its own,
for a second replica.

## When something is wrong

- **A sync fails**: the source's page shows the connector's last
  words. The common causes are a key without the right scope, a
  JumpCloud organisation id given alongside an organisation-scoped key,
  and an Entra app without admin consent; [connectors.md](connectors.md)
  lists them per connector.
- **Nobody is handed anything**: either nothing is owned, or users are
  not linked to people. Admin, Users shows the link; the person's page
  shows what they own.
- **People are doubled**: the people source and another source spell
  an email differently. Link the account by hand on its page, or merge
  the two people from either's page.
- **Logs**: `docker compose logs -f server`. `RUST_LOG` in `.env`
  raises the level; `info,sqlx=warn` is the default.
