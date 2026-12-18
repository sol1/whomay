# Security

whomay holds the record of who may access what across an organisation,
and the credentials it uses to read that from identity providers. Take
problems in it seriously and report them privately.

## Reporting

Use GitHub's private vulnerability reporting: the Security tab of
https://github.com/sol1/whomay, then "Report a vulnerability". Do not
open a public issue or pull request for a security problem.

Say what you found, how to reproduce it, and what you think it allows.
You will hear back within a week, and we will agree a disclosure date
with you once it is fixed. Fixes are released as a new version with a
changelog entry naming the problem.

## Supported versions

Pre-alpha: only the latest release gets fixes.

## What whomay does to protect itself

- Secrets entered in the console (connector credentials, the SMTP
  password, the OIDC client secret) are encrypted at rest with
  XChaCha20-Poly1305 under a key the server keeps outside the database.
  The API never returns a secret, only whether one is set.
- Passwords are hashed with argon2id. Sessions are cookies whose hash is
  stored; the cookie is marked Secure when the base URL is https.
- The audit log is append-only, enforced by a database trigger, and
  hash chained.
- Connectors run as child processes and talk to whomay over gRPC on
  localhost with mutual TLS, so a connector never sees the database.
- The container runs as an unprivileged user; the compose file binds to
  127.0.0.1 only.
