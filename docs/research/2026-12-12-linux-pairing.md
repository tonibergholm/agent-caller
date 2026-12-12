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
   before installation. If `gh auth status` succeeds, the installer tries
   to verify online and stops if GitHub is unreachable. For an offline
   install, set `ACD_INSTALL_SKIP_PROVENANCE=1` only after independently
   verifying the exact archive as above. Initialize and pair the two
   daemons as above.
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

### Two inboxes answering the same request

With the same binaries, one inbox on each host selected the same Omarchy
demo request and revision. Both countdowns started. Each run produced one
acknowledged choice and both inboxes stopped offering the request.

| Scheduled picks | Demo acknowledged | Omarchy inbox | VM inbox |
|---|---|---|---|
| Same target time | Blue once | Answer confirmed | Answered from another inbox |
| VM 300 ms earlier | Green once | Answered from another inbox | Answer confirmed |

## Restart before acknowledgement

The next runs used development tree `461d3c175cd937a70baa3f0d27b3a0b1215209d7`.
It combined `fa07ec96` with #161 `68c2947f`, #176 `b165967a`, #181 `67480bae`,
#182 `dfb36af1`, #183 `f57c6afc`, #184 `e1de7884`, #185 `379cf761`,
#186 `50f301a8`, #187 `b3b89972` and #188 `840731f7`. The temporary index
dropped both completed tasks in the overlapping October triage edits.

| Linux x86-64 build | acd SHA-256 | acd-inbox SHA-256 |
|---|---|---|
| Development | `7f5928c0972889d29cf3a1c5f4f0f7068d5310ab3e361ce018f514229b97ae4d` | `238aec786451da3786b791f56a7d58c2d5839a97ba09778b25a8f3aa2adb2f39` |
| Release profile | `fec68e1c9db2f4a14e89a43fa8542dbb283bf546a88bce456d85c9841aa2ef3c` | `af5989a3f017330b74f4c8a0283c0848c577f572efd8f63889947e00fb96cd75` |

Using the development binaries on both hosts, a controlled producer on
Omarchy received Green from the VM. We stopped the daemon abruptly before
the producer acknowledged Green. Neither inbox confirmed it. After restart
the request returned without a countdown. A four-second producer poll
received no replay. A fresh local Blue was acknowledged. Omarchy showed
“Answer confirmed” and the VM showed “Answered. Inbox unknown.”

In a second run we suspended the VM inbox process while it was answering
and resumed it after local Blue was confirmed in the new daemon session.
The VM showed a read-only Done card without a notice or countdown.
A six-second producer poll received no duplicate.

## Linux packaging rehearsal

The release workflow's locked build and packaging commands with Rust
1.100.1 produced a local archive with SHA-256
`c5f4450a01e836b4ea6eff85232d951924cc412b32711badac4006e49fe430a1`.
It still reported 0.10.0. In a disposable Debian container the installer
checked checksums for published v0.10.0, the release-profile upgrade and
rollback. Each stage reused the keyring and configuration, cancelled
remote Blue and acknowledged local Blue and remote Green over loopback.
Rollback restored both original hashes. The container lacked `gh`, so
the installer skipped provenance checks. The local archive was unpublished.

### Fresh home with default settings

In a separate offline, non-root container, the installer verified the
local archive checksum and installed both binaries in `~/.local/bin`.
We ran `acd init` without `ACD_CONFIG_DIR` and left the generated
configuration unchanged. `acd service install --print` printed a unit
without writing it. We ran `acd run` and `acd-inbox serve` in the
foreground without Tailscale. The running daemon's `/proc/<pid>/exe
--version` matched the installed binary's version.

With `acd demo` waiting, plain status included the machine name, request
ID and question. `acd status --redacted` omitted all three and the home
path, and reported one open request. The inbox service selected Green.
The producer received Green and reported an accepted acknowledgement.
Redacted status then showed zero open requests. This automated run
did not exercise systemd startup or independent user onboarding.

### Linux user service recovery

On 12 December 2026, systemd 259 on the Linux runner loaded the unit
printed by `acd service install --print` from the release-profile binary
in the [restart table](#restart-before-acknowledgement). We gave the unit
a temporary name under `$XDG_RUNTIME_DIR/systemd/user`. The configuration
directory contained spaces, a percent sign and a literal dollar sign.
We used loopback, ephemeral ports and disabled T3 and herdr.

`systemd-analyze --user verify` passed. After startup, `acd status --redacted`
connected over acd/1. After SIGKILL to the main process, systemd reported
one restart and a new PID. The same status command connected again.
After SIGTERM, the unit reported success and stayed inactive for three
seconds, beyond its two-second restart delay.

We removed the temporary unit and test directory. The regular
`acd.service` stayed inactive. This run did not exercise persistent
installation, logout, linger or reboot.

### Retry after an unavailable keyring

On 12 December 2026 a Linux inbox restarted without access to its private
D-Bus socket. The paired daemon stayed up. The test ran as a non-root
user in an offline Debian 12.15 x86-64 container on Linux 7.0.0-1021-gcp
with GNOME Keyring 42.1-1+b2 and dbus-daemon 1.14.10-1~deb12u2.

| Development binary | Source | SHA-256 |
|---|---|---|
| acd-inbox | 75c4b6f7ca5286272fc86413faa1220ddde4232f | `140bc8038192b925f103d6f1c084c3d31fa5b80005771a867fc9f772c67c7908` |
| acd | tree 461d3c175cd937a70baa3f0d27b3a0b1215209d7 | `7f5928c0972889d29cf3a1c5f4f0f7068d5310ab3e361ce018f514229b97ae4d` |

With the paired entry unreadable, `acd-inbox status` advised checking
the keyring and retrying. The local demo received Green and confirmed
its acknowledgement. After restoring access to the same unlocked keyring,
the panel's `retry_machine` command brought the original paired machine
online. Status reported `keyring: ok` and the paired demo received Green
and confirmed its acknowledgement. No second pairing was needed.

The test drove the inbox service over its Unix socket. It used loopback
TLS and did not exercise the graphical panel or an interactive unlock.

### Hook behavior when the daemon stops

On 12 December 2026 the release-profile daemon from combined tree
`a340ff5ee01a9aa81c1398dcd5cc457e805f00a5` (SHA-256
`fec68e1c9db2f4a14e89a43fa8542dbb283bf546a88bce456d85c9841aa2ef3c`)
installed Claude and Codex hooks in a fresh Debian 12 x86-64 container.
The test ran as a non-root user without external networking. It invoked
each installed PermissionRequest command with a synthetic Bash fixture
before daemon startup, after SIGTERM and after SIGKILL. All six commands
exited successfully with zero bytes on stdout.

In two further cases the Claude shim was still running and redacted
status reported one open, answerable request. Both SIGTERM and SIGKILL
released it with exit code zero and empty stdout. No shim returned a
decision. A live provider still needs to demonstrate the terminal dialog.

### Choosing the pairing address

On 12 December 2026 we ran the published v0.10.0 Linux x86-64 daemon
and a development build with separate temporary configuration directories.
Their SHA-256 digests were
`f0a7a1ff3358a5eed2965187121e42ee0a3519efebac127fb78acec18aa16fbf`
and `fec68e1c9db2f4a14e89a43fa8542dbb283bf546a88bce456d85c9841aa2ef3c`
(tree `a340ff5ee01a9aa81c1398dcd5cc457e805f00a5`).

On each build, after initialization and again after client token rotation,
`acd pair` printed the same line as explicitly passing the host's MagicDNS
name. Passing the host's Tailscale IPv4 or IPv6 address selected that
address and preserved the port, pin and token for that run.

In a separate offline container without the Tailscale CLI, both builds
failed automatic discovery with empty stdout and suggested `--host`.
The explicit IPv4 example in the [pairing guide](../guides/pair-a-remote-machine.md)
produced a pairing line. These checks cover line generation only. They
did not establish a connection to the example address.

### Answering across two hosts over Tailscale IPv6

On 12 December 2026 the development daemon above listened on the Omarchy
host's Tailscale IPv6 address only (Linux 7.3.6-arch1-4-t2, Tailscale
1.104.7). We passed that literal address to `acd pair --host`. A Linux VM
(7.0.0-1021-gcp, Tailscale 1.106.5) ran the inbox service from the same
tree in a non-root container with a private D-Bus session and GNOME
keyring. Its x86-64 release-profile `acd-inbox` SHA-256 was
`51a56b8363116b336c492b965dc94c2927b241bfb1fe5382df310a89a8993baf`.

The VM inbox paired over TLS and reported the remote machine online.
We selected Green through the inbox service socket using the displayed
request ID and revision. The Omarchy demo printed “Demo received Green.”
and “Receipt accepted by acd.” The VM inbox reported “Answer confirmed”.
We removed the temporary configuration, container and copied daemon.
This exercised the service without a graphical panel or physical keyboard.

## Published v0.10.0 baseline

On 12 December 2026 the four CLI archives and the Mac disk image matched
SHA256SUMS. GitHub CLI 2.107.0 verified all five artifacts and SHA256SUMS
against their GitHub attestation bundles, the release workflow, tag
`refs/tags/v0.10.0` and commit `5260263616334639a0b9ce8e9f1689ac6ee63689`.
All six verified certificates named the exact workflow at that tag.

[Release run 48858144735](https://github.com/tonibergholm/agent-caller/actions/runs/48858144735)
used ad-hoc signing for both Mac CLI builds and skipped notarization.
The app passed strict code signature verification in the mounted image.
Its log reported `Signature=adhoc` and no team identifier. The published
baseline therefore leaves the Developer ID and notarization checks open.

## Still open

The cross-host run covered the service and demo producer. Repeat with
candidate artifacts, graphical panels, keyboard focus, sleep, keyring
unlock, a terminal race and live providers. Rotation and rollback above
ran on loopback only.
