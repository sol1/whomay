# Support keys: Sol1's side

This is for whoever issues keys. The console side is in ADR-0017.

## The signing secret

One file of 64 hex digits, made once with:

```sh
whomay-server support keygen --out support-signing.key
```

It prints the public key as a Rust array, which goes at the top of
`PUBLIC_KEYS` in `crates/whomay-core/src/support.rs`. Keep the secret in
the password manager, never in the repository or on a shared machine.
If it is lost, run keygen again, add the new public key to the list
above the old one, and release: keys already issued keep working.

## Issuing a key

Most keys are sold and recorded by Sol1's licence server
(`whomay-license`, which takes the payment, signs the key with this same
secret and keeps the ledger). The command below is for a key issued by
hand, against an invoice or as a gift; register it in the licence
server's admin page afterwards so the ledger stays complete.

```sh
whomay-server support issue --signing-key support-signing.key --note "Example Pty Ltd, invoice 123"
```

The key goes to the customer; the ledger line on stderr (key id, date,
note) goes into the ledger. One key per installation, for life. There is
nothing to revoke and no expiry.

## Checking a key

```sh
whomay-server support verify WHOMAY-…
```

Exit status 0 and the key's id and date, or 1 and the reason.
