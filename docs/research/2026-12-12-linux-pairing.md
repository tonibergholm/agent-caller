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

## Upgrading Claude hooks from v0.9.0

In another disposable Linux home, the v0.9.0 build at `0d7f85a2`
(`acd` SHA-256 `8c0028b97c59135242faaa7d89c8a1bfd841f91faa92973ac163cfa3bf1383e8`)
ran `acd init` and `acd hooks install claude` alongside an unrelated
`Stop` command. It wrote seven HTTP hooks. With the same home and
configuration, the 5c1ed9da build above passed these checks.

1. `acd hooks status` recommended reinstalling. The reinstall replaced
   the HTTP entries with seven commands, removed the `X-Acd-Token` header
   and left the settings file at mode 0600. The warning cleared.
2. The installer recommended `acd token rotate hook --revoke`. That
   command succeeded. Reinstalling again produced no duplicate commands
   or repeat rotation advice.
3. `acd hooks uninstall claude` restored the original JSON content.

This checked the [migration procedure](../guides/hooks-claude-code-and-codex.md#upgrading-from-the-http-hooks)
without a running Claude session or daemon.

## Published downloads, upgrade and rollback

In a separate run on the same platform, both Linux archives from
[v0.10.0](https://github.com/tonibergholm/agent-caller/releases/tag/v0.10.0)
matched the published SHA256SUMS. GitHub CLI 2.107.0 verified each public
attestation bundle against the archive, repository, signer workflow
`.github/workflows/release.yml`, ref `refs/tags/v0.10.0` and source digest
`5260263616334639a0b9ce8e9f1689ac6ee63689`. Only x86_64 was executed.

| Linux archive | SHA-256 |
|---|---|
| x86_64 | `4d3c5e2d31e96f2ab3ad663fd927eccc6b306cf0650d1d930816bbb2af23902c` |
| aarch64 | `c17bd0a686c9df1b172dcf1a809b782f23b6ede3bb529d95e29130f94ac27593` |

1. In a fresh non-root home, install the verified archive with
   `sh scripts/install.sh --version 0.10.0 --from-dir DIR`. The offline
   installer checked the checksum. Attestation verification ran separately
   before installation. Initialize and pair the two daemons as above.
2. Stop both daemons and the inbox. Replace both executables with the
   locked development build of [063070b7](https://github.com/tonibergholm/agent-caller/commit/063070b7de968e3005f005d83a6e5313d34b38a0)
   and restart them. Keep the same home, keyring and configuration.
3. Stop all three processes again. Reinstall the original archive with
   the same command and restart. Compare both installed hashes to step 1.

| Stage | acd SHA-256 | acd-inbox SHA-256 |
|---|---|---|
| Clean and rollback | `f0a7a1ff3358a5eed2965187121e42ee0a3519efebac127fb78acec18aa16fbf` | `08b71f7456158ae5028785196c4209b7e22ee3a4517dff740b74219166290a16` |
| Upgrade | `628eb095e08e5996660351b6c3009997e13e66f2eb99ef597ee1e8f4b36a017a` | `903a6b2a75ce47e336137fe71de929bef91083fdbec0b9a134c3e80b59c5ac95` |

At each stage the same paired machine came online. Cancelling Blue on
the paired machine succeeded. The local producer received Blue and the
paired producer received Green, both with accepted acknowledgements.
The producer was always `acd demo` from 063070b7 because the published
version lacks that command. This tests a development upgrade, not a
packaged 1.0 candidate or a systemd service upgrade.

## Two Linux hosts over Tailscale

A separate run on 12 December used an Omarchy host (Linux
`7.3.6-arch1-4-t2`, Tailscale 1.104.7) and a Linux VM
(`7.0.0-1021-gcp`, Tailscale 1.106.5). Both were x86-64.
The VM ran a local daemon and inbox in a Debian 12.15 container with
a private session bus and disposable keyring. The Omarchy daemon
listened on its Tailscale IPv4 address. Both used temporary homes
with herdr and T3 disabled. No hooks were installed.

The binaries reported 0.10.0 but came from a locked development build
of integration tree `40044c2002f6a1567a40aaefd3d6cbc81dfc0799`.
It combined `fa07ec96` with #161 `aa543598`, #176 `b165967a`,
#181 `7dc32c37`, #182 `dfb36af1`, #183 `f57c6afc`, #184 `2eaa3bc3`,
#185 `379cf761`, #186 `a9b47bf2` and #187 `b3b89972`.

- Both copies of `acd` had SHA-256 `778e0245982698477a87da4c04f9a9062a701264046d664510c3ed87826ed006`.
- The VM's `acd-inbox` had SHA-256 `5d86a9efe5c7ea3ffcce6e3fdc15271e78cefef96ebfb2931bd9306f60cd1185`.

1. Import the remote pairing line into the VM inbox service. The
   remote machine came online. Run `acd demo` on both hosts.
2. With both identical questions visible in the service snapshot,
   pick Blue remotely and cancel by action ID. Cancellation succeeded.
   Pick Blue locally. The local demo acknowledged Blue and the remote
   question remained answerable.
3. Pick Green on the original remote card using its request ID and
   revision. The Omarchy demo received Green, its daemon accepted the
   acknowledgement and the VM inbox showed “Answer confirmed”.

## Still open

The cross-host run covered the service and demo producer. Repeat with
candidate artifacts, graphical panels, keyboard focus, sleep, keyring
unlock, a terminal race and live providers. Rotation and rollback above
ran on loopback only.
