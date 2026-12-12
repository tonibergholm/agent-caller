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

Physical hosts, Tailscale routing, real herdr sessions, graphical panels
and packaged 1.0 candidates remain outside this check.
