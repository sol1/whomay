# ADR-0014: Settings live in the console

Status: Accepted (2026-12-18)

## Context

Until now everything but the database lived in the server's environment:
the base URL, the mail server, the identity provider, the first admin's
password, and every connector's API key. ADR-0013 built a catalogue that
could say which variables a connector needs, but still sent the admin to
`.env` and a restart to set them. The product is a console; its own
settings should be in it, and the environment should carry only what the
process needs before it can reach the database.

## Decision

**The environment carries the process, the console carries the rest.**
`DATABASE_URL`, where to listen, where the web files are, whether to run
the scheduler, and a data directory. Everything else is a setting: the
base URL, mail, single sign-on, and each system's connector variables.
The first admin is created from the console on a fresh install, not from
a bootstrap variable.

**Secrets are encrypted at rest.** Values the console takes that are
secrets (an SMTP password, an OIDC client secret, a connector's API key)
are stored with XChaCha20-Poly1305 under one key. The key comes from
`WHOMAY_SECRET_KEY` when set, else from `secret.key` in the data
directory, generated on first start. A copy of the database alone reveals
no secret; the key file lives on the server's volume. Losing the key loses
the stored secrets and nothing else: they are entered again. The console
never shows a secret back, only that it is set; a plain value (a tenant
id, an organisation id) is shown.

**The environment stays a fallback.** A server setting without a row is
read from its old variable; a connector variable not held in the console
is read from the environment under the system's prefix. The console says
where a value comes from. Deployments that keep secrets in Kubernetes or
a vault keep working with no change, and nothing is imported or copied:
the environment is consulted on every read.

**Settings take effect without a restart.** Mail delivery reads the
settings every tick and rebuilds its transport when they change. Sign-in
reads them on every attempt and caches provider discovery until they
change. The session cookie is Secure when the base URL is HTTPS.

## Consequences

- `migrations/0010_settings.sql`: `setting` (org, key, plain value or
  encrypted value) and `system_setting` (system, key, encrypted value,
  whether secret). `whomay_db::secrets` holds the key and the cipher;
  `whomay_db::settings` reads and writes both tables.
- The CLI's `sync` command loads the same key, so it decrypts the same
  secrets; run it with the same data directory (in compose, the same
  volume).
- `WHOMAY_BOOTSTRAP_ADMIN_PASSWORD`, `WHOMAY_SMTP_URL`, `WHOMAY_MAIL_FROM`
  and `WHOMAY_OIDC_*` are no longer documented as the way to configure
  whomay, though the last three still work as fallbacks.
- `GET /api/v1/connectors/check` counts a variable held in the console as
  set, and says whether it came from the console or the environment.
- The data directory needs a volume. The image sets `WHOMAY_DATA_DIR` to
  `/var/lib/whomay` and the compose file mounts one there.

## Alternatives considered

- **Keep everything in the environment.** Honest and simple, and it is
  what ADR-0013 chose a day earlier. It makes the console a viewer of a
  configuration kept elsewhere, which is not what the product is.
- **Store secrets in plain text.** A database copy would then be a
  credential dump for every connected system. The cipher costs little.
- **An external secret store.** Right for some deployments, which is why
  the environment fallback stays; wrong as a requirement for a small team
  running one container.
