# Linux pairing and recovery check

On 12 December 2026 one Linux inbox service answered two identical
questions from separate daemons. A disposable driver used the same
Unix socket commands as the Omarchy panel. One daemon used the local
socket. The other used the paired TLS connection on loopback.

## What ran

- Debian 12 x86_64, Linux 7.0.0-1021-gcp, GNOME Keyring 42.1-1+b2,
  dbus-daemon 1.14.10-1~deb12u2. A non-root container had a fresh home,
  private session bus, unlocked disposable keyring and no external network.
- Both daemons, the inbox service, hook shims and demo producers came
  from [5c1ed9da](https://github.com/tonibergholm/agent-caller/commit/5c1ed9da1f1fee6a408bd9b2190050463f81c9ae).
  Local dev builds used Rust 1.100.1, the committed lockfile and no debug info.
- SHA-256 for `acd` was `520dee352fa1e0500f81edcb48ccf7f61722a967cc26465a9ba571ade8073c0a`.
  For `acd-inbox` it was `dcee186a27071071d21e6fe35bb0a88585e17376ec806cfc57fb87d7ea13a91f`.

## Procedure and results

Repeat only in an isolated test environment. Each daemon needs its own
`ACD_CONFIG_DIR`. Initialize both, set loopback ports 47800 and 47802,
disable T3, and start `acd run` for each. Start `acd-inbox serve` with
the first configuration. Use the second for pairing and rotation.

| Action | Required and observed outcome |
|---|---|
| Import the output of `acd pair --host 127.0.0.1` through the inbox's `pair` command. | The second machine became `online`. |
| Start `acd demo` on both. Pick Blue on the paired card, cancel by action ID, then pick Blue locally. Use each card's own key, request ID and displayed revision. | Cancel returned true. The local producer received Blue and its acknowledgement was accepted. The paired producer was still waiting. |
| Pick Green using the original paired card identifiers. | The paired producer received Green and its acknowledgement was accepted. |
| Stop the inbox service and restart it with the same home and keyring. | The same paired machine came online without entering another pairing line. |
| Run `acd token rotate client` on the second daemon while connected. | The paired machine entered `auth_failed`. A local demo still received Green and acknowledged it. |
| Remove the paired machine and import a fresh line. | The machine came online and a new demo received Green and acknowledged it. |
| Run `acd tls rotate` on the second daemon, stop it and start it again. | The inbox showed `offline`, then `identity_changed` on reconnect. After removal and fresh pairing, a new demo received Green and acknowledged it. |

In a third configuration with no daemon running, each of Claude and Codex
had an unrelated `Stop` command. After hook installation, the installed
`PermissionRequest` shim received a synthetic Bash payload, exited zero
and wrote nothing to stdout. Uninstall restored the original JSON content
for both tools. No real agent dialog was present.

## Still open

This run exercised one inbox service and two daemon processes on the
same kernel. It did not exercise the graphical panel, keyboard focus,
sleep, a locked keyring, actual Tailscale routing, a terminal race or
live providers. Repeat on separate hosts with candidate artifacts before
claiming those paths work.
