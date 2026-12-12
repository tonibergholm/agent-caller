# Mixed-version answer delivery on Linux

On 12 December 2026, [the compatibility test](../../tests/e2e/mixed_versions.py)
ran six pairs of locally built binaries on Debian 12 x86_64 in a container
with external networking disabled. Builds used Rust 1.100.1, the dev
profile with debug info disabled and each revision's committed lockfile.
Both the v0.10.0 tag and the later main build report version 0.10.0.

| Daemon | Inbox service | Observed producer outcome |
|---|---|---|
| 5c1ed9da | v0.10.0 | Green received and acknowledged |
| v0.10.0 | 5c1ed9da | Green received and acknowledged |
| 5c1ed9da | v0.9.0 | Green received and acknowledged |
| v0.9.0 | 5c1ed9da | Green received and acknowledged |
| v0.10.0 | v0.9.0 | Green received and acknowledged |
| v0.9.0 | v0.10.0 | Green received and acknowledged |

The producer was always `acd demo` from 5c1ed9da. Each real inbox service
received the external request over local acd/1. The test selected Green
using the card key, request ID and displayed revision. It required the
producer to print the chosen option and report acceptance of its acknowledgement.

The v0.9.0 inbox [already sends a revision](https://github.com/tonibergholm/agent-caller/blob/0d7f85a2/crates/acd-client/src/commands.rs)
when the daemon advertises `answer.revision`. This explains why its answer
worked with v0.10.0. Keep upgrading both ends together. A client that
omits the revision receives `bad_request` from v0.10.0. A v0.9.0 client
cannot echo the newer incarnation field required for certain follow-ups.
These are separate rules in the [protocol](../../crates/acd-protocol/PROTOCOL.md).

This run did not exercise follow-ups, the graphical shell, remote TLS,
live providers or release archives. It establishes one option-answer path.

## SHA-256 of locally built binaries

| Source | acd | acd-inbox |
|---|---|---|
| 5c1ed9da | `520dee352fa1e0500f81edcb48ccf7f61722a967cc26465a9ba571ade8073c0a` | `dcee186a27071071d21e6fe35bb0a88585e17376ec806cfc57fb87d7ea13a91f` |
| v0.10.0 (52602636) | `919eb95bf07c5a6b27704138781c887b3a38adb61bc5bd6494c03d0375316560` | `31a1cdb43e983f48b65acf78b0ebb4dca8883cbf9dae9a63fa7ab7e9012d9e19` |
| v0.9.0 (0d7f85a2) | `8c0028b97c59135242faaa7d89c8a1bfd841f91faa92973ac163cfa3bf1383e8` | `bdc476e099ccd486fd62b20566c10aff9a0ab093273816f31c07d76afae56aae` |
