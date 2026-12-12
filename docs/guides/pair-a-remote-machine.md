# Pair a remote machine over Tailscale

You end up with a second machine's agents in your inbox. Both machines must
be on the same tailnet. Run `acd` on the remote machine; the app or inbox
runs on the machine you sit at.

## On the remote machine

```sh
cargo install --path crates/acd --locked   # or install a release
acd init
acd service install
acd pair
```

`acd pair` prints one line:

```text
acd://<host>:47800?pin=sha256:<43 characters>#<client token>
```

- `acd` asks the Tailscale CLI for this machine's DNS name
  (`tailscale status --json`) and falls back to its first Tailscale address.
  If the CLI was missing when `acd` started, the default configuration
  listens only on loopback. Restore the CLI on the service's PATH, check
  that `tailscale ip` shows the machine's addresses and restart `acd`
  before pairing.
- If the name doesn't resolve on the inbox machine, run
  `acd pair --host 100.101.102.103`, replacing the example address
  with the remote machine's Tailscale IP. This changes only the address
  in the pairing line. It cannot change where the daemon listens.
- The port is `port` in `config.toml` (default 47800).
- The **pin** is the SHA-256 digest of the certificate's DER-encoded
  SubjectPublicKeyInfo (SPKI). The client connects over TLS 1.3 and
  refuses a different server key.
- The part after `#` is the **client token**. The line is a secret: anyone
  with it can answer your agents. `acd pair` says so on stderr.

`acd` listens only on loopback and its own Tailscale addresses
(`listen = ["loopback", "tailscale"]`). On a remote Mac, allow incoming
connections for `acd` if the firewall asks.

## On your machine

- **Mac app:** copy the line, open settings, click **Add from clipboard**,
  check the address and certificate pin prefix against the terminal output,
  then click **Add machine** without changing the clipboard.
- **Omarchy:** paste the line into the panel's settings and press Add.
- **iOS and Android:** see [ios-and-android.md](ios-and-android.md).

The client accepts only a Tailscale or loopback address. Anything else fails
with "That address is not a Tailscale or loopback address. Use the machine's
Tailscale name or address." A malformed line fails with "That is not an acd
pairing line. Run `acd pair` on the machine and copy its output."

The token is stored in the Keychain (Mac, iOS), the Secret Service keyring
(Omarchy) or a Keystore-wrapped file (Android). The Mac and iOS apps try to
clear the clipboard after saving. A failed import leaves the line available
for another try. Clear it yourself if it remains when you're done.

## Rotate the token

Do this if you lose a paired device or think the line leaked. Removing a
machine from one inbox only forgets it there. Every inbox paired to that
host shares the same token. Repeat rotation on each host the lost device
could reach. Keep the new token and pairing line private.

```sh
acd token rotate client     # prints the new token (not a pairing line)
acd pair
```

The daemon re-reads `client.token` every 2 seconds. It closes every client
that used the old token (close code 4401, "token rotated"). Those clients
show **auth failed: The token was rejected. Re-pair this machine.** Remove the
machine in each client and add the new line. Those clients stay disconnected until you re-pair.

## Rotate the certificate (the pin)

```sh
acd tls rotate
```

This replaces the TLS key and certificate. The old pin no longer matches, so
each paired client reports an identity change on its next connection
and retries every 30 seconds without connecting. Verify the rotation on
the host, run `acd pair` there and re-add the machine. If you rotated because the key
may be compromised, also run `acd token rotate client`.

A changed pin on a machine you did not rotate is a warning sign: do not
re-pair until you know why. See [security-for-users.md](security-for-users.md).

## Rotate the hook token

`acd token rotate hook` is separate. It protects the local Claude hooks, not
paired clients: see [hooks-claude-code-and-codex.md](hooks-claude-code-and-codex.md).

See the [Linux pairing and recovery check](../research/2026-12-12-linux-pairing.md)
for the observed service states and [troubleshooting](troubleshooting.md)
for recovery steps.
