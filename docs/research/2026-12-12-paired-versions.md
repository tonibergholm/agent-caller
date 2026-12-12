# Paired Linux inboxes across versions

On 12 December 2026 a v0.9.0 inbox could answer a question from the
published v0.10.0 daemon but could not send a follow-up to an idle herdr
agent on that daemon. Upgrade the inbox and daemon together.

The [daemon checks the agent incarnation](../../crates/acd-core/src/registry.rs)
to stop a reply reaching a replacement agent in the same pane. A v0.9.0
inbox cannot echo that field. The daemon returned `agent_gone` even though
the fixture still reported the original agent. No prompt reached the
fixture. A working option answer alone does not establish compatibility.

## Results

Each row used two daemons of the indicated version and one inbox service.
The first daemon connected over a local socket. The second used paired
TLS on loopback. Each test ran in a fresh non-root Debian 12 x86-64
container with no external network, a private D-Bus session and a disposable
GNOME keyring.

| Daemon | Inbox | Local and paired option answers | Paired herdr follow-up |
|---|---|---|---|
| v0.9.0 | v0.10.0 | Blue and Green | Delivered once |
| v0.9.0 | Development | Blue and Green | Delivered once |
| v0.10.0 | v0.9.0 | Blue and Green | Rejected, zero prompts |
| v0.10.0 | Development | Blue and Green | Delivered once |
| Development | v0.9.0 | Blue and Green | Rejected, zero prompts |
| Development | v0.10.0 | Blue and Green | Delivered once |

1. Initialize separate configurations on loopback ports 47800 and 47802.
   Disable T3. Start both daemons and the local inbox service. Import the
   second daemon's pairing line using its loopback address. Wait for Online.
2. Run the development `acd demo` against each configuration. Use each
   card's own key, request ID and displayed revision. Pick Blue remotely,
   cancel that action by ID, then pick Blue locally. Verify that only the
   local producer finishes. Pick Green remotely. Both producers must print
   the expected colour and report that the acknowledgement was accepted.
3. In a separate run, enable herdr only on the paired daemon. Use a Unix
   socket fixture reporting herdr 0.9.3 protocol 22 with one idle Claude
   pane, an empty untruncated screen and a stable terminal ID. Show idle
   cards and send a follow-up through the service's `reply` command.
   Check the final action outcome and count `agent.prompt` calls with the
   exact test text and pane ID. Delivered means the fixture accepted the
   prompt. No model ran.

## Executable SHA-256

The v0.9.0 binaries were built from `0d7f85a2`. The v0.10.0 binaries came
from the [published Linux archive](https://github.com/tonibergholm/agent-caller/releases/tag/v0.10.0).
Development used base `24835d2b` with the external adapter state change
from `7b1ca4d7`. Both newer builds report 0.10.0.

| Build | acd | acd-inbox |
|---|---|---|
| v0.9.0 | `8c0028b97c59135242faaa7d89c8a1bfd841f91faa92973ac163cfa3bf1383e8` | `bdc476e099ccd486fd62b20566c10aff9a0ab093273816f31c07d76afae56aae` |
| v0.10.0 | `f0a7a1ff3358a5eed2965187121e42ee0a3519efebac127fb78acec18aa16fbf` | `08b71f7456158ae5028785196c4209b7e22ee3a4517dff740b74219166290a16` |
| Development | `e12f720cfec7e53c2388987961413a677908036731b99971302374848c604211` | `a0da12644c7a350c71106de3233082f3488b91d548f2920ecb31ceeb3ab3fa48` |

## Combined Linux build and rollback

On 12 December 2026 we repeated the checks with an unpublished x86-64
build from tree `a340ff5ee01a9aa81c1398dcd5cc457e805f00a5`. It combined
`3e7834dc` with the changes from `ab3294df`, `099b8155`, `75c4b6f7`,
`9cd5ac08`, `0112bb7f`, `e9d7851b`, `9979ead2` and `57eb10bf`.
Rust 1.100.1 built both programs with the release workflow's locked
commands. The version remained 0.10.0.

| Artifact | SHA-256 |
|---|---|
| acd | `fec68e1c9db2f4a14e89a43fa8542dbb283bf546a88bce456d85c9841aa2ef3c` |
| acd-inbox | `51a56b8363116b336c492b965dc94c2927b241bfb1fe5382df310a89a8993baf` |
| Local tar archive | `6fc88fb962688d5be00dffdd7cc91d670468402fac243484861bcc5f41d03c1f` |

- The [local socket test](../../tests/e2e/mixed_versions.py) received
  Green and an accepted receipt in all six ordered pairs across this
  build, v0.9.0 and published v0.10.0.
- All four paired rows involving Development gave the same results
  with this build substituted. The v0.9.0 inbox's follow-up was rejected
  with zero prompts. Each other follow-up reached the fixture once,
  including a separate run with both sides on the combined build.
- We installed published v0.10.0, upgraded from the local archive and
  rolled back to published v0.10.0 in one disposable home. Each stage
  passed the checksum check, reused the original pairing after setup,
  cancelled paired Blue and acknowledged local Blue and paired Green.
  Rollback restored both published executable hashes. The container
  lacked `gh`, so the installer skipped attestation verification.

### Running and installed versions

On systemd 259 we started the v0.9.0 daemon under a temporary user unit
on loopback. We replaced its executable with published v0.10.0, then
the combined build, then published v0.10.0 again. Before the first
restart, the installed executable reported 0.10.0 while the running one
reported 0.9.0. Before the next two restarts, both reported 0.10.0 but
their SHA-256 hashes differed. After each restart, the PID changed,
`/proc/<pid>/exe` matched the installed file byte for byte and the
development CLI connected with `acd status --redacted`. We removed the
unit and temporary configuration. This did not test login or reboot.

## Linux architectures

The published v0.10.0 binaries also passed the same three steps across
architectures. The x86-64 programs ran natively. The aarch64 programs
ran under QEMU user mode 10.2.1 with the Ubuntu arm64 cross libraries
(glibc 2.43 and libgcc). The separate demo producer came from `5c1ed9da`
(`acd` SHA-256 `520dee352fa1e0500f81edcb48ccf7f61722a967cc26465a9ba571ade8073c0a`).

| Daemons | Inbox | After cancelling the paired Blue choice | Paired herdr fixture |
|---|---|---|---|
| aarch64 | x86-64 | Local Blue, paired Green, both acknowledged | One matching prompt |
| x86-64 | aarch64 | Local Blue, paired Green, both acknowledged | One matching prompt |

The aarch64 SHA-256 digests were
`713c3bd93117aeb1ac7ce493cefa49bdcbe90eb16ff78d62bb4fd18f30854428` for
`acd` and `7f32d2554563d1d22f600ea1b55f74bfd9643d139c4ac3d1bc0b9b9767814419`
for `acd-inbox`. The x86-64 digests are in the v0.10.0 row above.
`readelf -d` showed that all four binaries require `libgcc_s.so.1`.
The highest glibc symbol version in `readelf --version-info` was
`GLIBC_2.34`. This does not establish a minimum supported glibc version.

Native ARM hardware, physical hosts, Tailscale routing, real herdr sessions, graphical panels
and packaged 1.0 candidates remain outside this check.
