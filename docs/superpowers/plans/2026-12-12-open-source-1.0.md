# Agent Caller 1.0 proposal

12 December 2026 · Decision draft · Baseline [v0.10.0](https://github.com/tonibergholm/agent-caller/releases/tag/v0.10.0)
and [main at 662b3dd8](https://github.com/tonibergholm/agent-caller/tree/662b3dd8).
[The Tauri update](https://github.com/tonibergholm/agent-caller/pull/157) has its own verification.
This plan proposes a narrower release than the [October roadmap](2026-10-07-roadmap.md).
It leaves the existing commitments visible until the maintainer adopts the change.

## What a stranger should be able to do

Run Claude on a laptop and Codex or T3 on a Linux machine. Start two tasks
in different worktrees of the same repo. When one needs input, identify
the machine, worktree, agent and exact decision without opening either
terminal. Answer once from a connected inbox. Know what the source
confirmed, including after a dropped connection. If the inbox cannot
deliver safely, continue at the source. Keep working if the inbox is gone.

Ship this for **one person on machines they control**. No Agent Caller
account, central transcript store or hosted coordinator. Keep local-only
use independent of Tailscale. Document Tailscale as the supported remote path.

## Progress since the baseline

- [#158](https://github.com/tonibergholm/agent-caller/pull/158) merged
  request-bound receipts. Desktop recovery still needs a live run.
- [#159](https://github.com/tonibergholm/agent-caller/pull/159) merged
  `acd demo`, `acd status --redacted` and the [setup recipes](../../guides/setup.md).
  Independent onboarding trials remain open.
- [#160](https://github.com/tonibergholm/agent-caller/pull/160) merged
  visible agent directories for Mac and Omarchy request cards. Reordering
  identical prompts and undoing a choice were checked with fixtures.
  The [two-host offscreen run](#qualification-matrix) also passed. Physical
  keyboard focus remains open.
- [Private reporting](../../../SECURITY.md#report-a-problem) is enabled.
  The [contributor guide](../../../CONTRIBUTING.md) covers fixture-only
  and platform checks. This tree includes a [code of conduct](../../../CODE_OF_CONDUCT.md),
  [issue forms](../../../.github/ISSUE_TEMPLATE), a [PR checklist](../../../.github/pull_request_template.md)
  and the [support table and upgrade window](../../support.md).
  The October roadmap now archives the December dependency batch.
- [Mixed-version checks](../../research/2026-12-12-mixed-versions.md)
  passed for one external option on Linux in both directions between
  v0.9.0, v0.10.0 and 5c1ed9da.

### Qualification matrix

On December 12, [#190](https://github.com/tonibergholm/agent-caller/pull/190)
merged as [2e819a0c](https://github.com/tonibergholm/agent-caller/commit/2e819a0c).
Its tree matches `7746ef4e`, which passed both
[push](https://github.com/tonibergholm/agent-caller/actions/runs/49014753291) and
[PR](https://github.com/tonibergholm/agent-caller/actions/runs/49014758155) CI.
The [run notes and executable hashes](https://github.com/tonibergholm/agent-caller/pull/190)
identify the Linux debug builds from `fa35ead8`. Only Mac voice files and
documentation changed between that build and `7746ef4e`.

The [packaging rehearsal on 8d10ad1c](../../research/2026-12-12-packaging-rehearsal.md)
used the merged source and verified the dry-run artifacts against the signed
checksum manifest. The Mac builds still used ad-hoc signing.

| Scenario | Evidence through #191 and its dry run | Still required for acceptance |
|---|---|---|
| Identical prompts | An older VM prompt appeared above the selected Omarchy card during undo. Escape cancelled Blue. Only Green reached the local producer. The remote prompt stayed pending until a separate Blue answer. Both showed confirmation. | Repeat with real worktrees and physical keyboards on Mac and Omarchy. QtTest sent the keys to an offscreen panel with a simulated shell host. |
| Agent decisions | Disposable Claude profiles retained unrelated hooks through migration and removal. The [T3 races](#t3-approval-races-with-a-simulated-provider) used a simulated provider. | Exercise real Claude permissions, Codex in herdr, unsupported dialogs and terminal fallback with the daemon stopped. Check all three T3 wait states and linked and unlinked threads. |
| Recovery | [Two packaged inbox services](../../research/2026-12-12-packaging-rehearsal.md#restart-before-acknowledgement) recovered across a daemon restart over Tailscale IPv6. Neither run showed a false confirmation or an automatic retry during observation. | Put the laptop to sleep after sending. Race the terminal and two graphical inboxes. Check both receipt histories after reconnect and daemon restart. |
| Pairing and upgrades | Linux x86-64 passed fresh install, upgrade, rollback, rotation and re-pairing. [Seven version pairs](../../research/2026-12-12-packaging-rehearsal.md#mixed-versions-on-linux-x86-64) answered options. Both incompatible follow-ups sent zero prompts. | Check interactive keyring recovery and repeat the upgrade and rollback checks on clean accounts with final candidate artifacts. |
| Mac voice and shortcuts | The [Mac job](https://github.com/tonibergholm/agent-caller/actions/runs/49014758155/job/150762219780) exercised overlapping downloads and delayed results after retry with controlled inputs. | Run [checks 1–16 and 8a](../../research/2026-10-13-voice-model-contract.md#live-checks-voice-steps-3-and-4-plan-task-12) on the signed app. Check real download failure and retry, shortcut registration failure and display removal. |
| Mobile | The [OnePlus Pad Go check](../../android.md#oneplus-pad-go-check) covered Tailscale pairing, relaunch, Undo, demo answers and daemon restart on Android 14. An [iPad mini answer](../../../apps/ios/README.md#ipad-mini-check) reached the producer after relaunch and the OnePlus showed the other-inbox receipt. | Verify a live provider answer on Android and the [signed iOS checks](2026-10-07-p1-followups.md#10-triage) for clipboard clearing, Keychain replacement and relaunch. |
| First use and daily use | No independent trials or candidate days recorded here. | Record both [onboarding trials](#2-make-a-clean-install-diagnosable) and [seven days](#5-ship-a-candidate-and-decide) across two hosts and two inboxes. |

For each candidate run, record the date, build digest, platform and provider
versions, expected result, observed result and a redacted evidence link.
For each answer, compare the source's action count with what each inbox
reported. Record a skipped case and its reason separately from a pass.

### Linux evidence from the December 12 branches

The [two-host runs](https://github.com/tonibergholm/agent-caller/blob/e015a882e0c4b71fbe2d429b747d2f04d7e5b3f9/docs/research/2026-12-12-linux-pairing.md#two-linux-hosts-over-tailscale)
used Linux inbox services on Omarchy and a VM over Tailscale. Each inbox
won one race. In a separate run, the daemon stopped after delivery and
before acknowledgement. The restarted daemon did not replay the answer
during observation. The suspended VM inbox resumed with a read-only card.
Repeat with graphical inboxes, physical sleep and candidate artifacts.

The [IPv6 pairing run](../../research/2026-12-12-linux-pairing.md#answering-across-two-hosts-over-tailscale-ipv6)
confirmed an answer across two hosts. In [five upgrade combinations](../../research/2026-12-12-producer-receipts.md#upgrade-order-over-tailscale-ipv6),
the daemon needed the receipt change to retain the confirmed card, even
when the inbox had already been upgraded.

The following checks ran on one host.

| Check | Observed | Still to prove |
|---|---|---|
| [Pairing and recovery](https://github.com/tonibergholm/agent-caller/pull/181) | Two daemons asked identical questions. Cancelling the paired answer left the local one intact. The inbox recovered after restart and re-pairing. Upgrading v0.9.0 Claude hooks preserved unrelated settings. | Interactive keyring unlock, desktop focus and real terminal fallback. |
| [Two inboxes](https://github.com/tonibergholm/agent-caller/pull/184) | The producer received one choice. After acknowledgement the winner saw “Answer confirmed” and the other inbox saw “Answered from another inbox”. Restarting the daemon before acknowledgement caused no automatic resubmission. | Race the terminal and both graphical inboxes. Check sleep and reconnect. |
| [Paired versions](https://github.com/tonibergholm/agent-caller/pull/185) | All six Linux pairs answered options over loopback TLS. Four herdr fixture follow-ups arrived once. Both newer daemons refused the v0.9.0 inbox's follow-up and sent no prompt. The v0.10.0 cross-architecture checks used emulated ARM. | Native ARM, real herdr sessions and remote clients on candidate builds. |

### T3 approval races with a simulated provider

On December 12 we ran the two opt-in T3 tests against FakeT3 with a
fresh synthetic command approval per case. Two direct responses with
opposite decisions produced one winner. When the direct client went
first, the daemon attributed the decline to the terminal. When the inbox
went first, it attributed the acceptance to the inbox. In one simultaneous
run, attribution matched the winning decision. We still need a real T3
approval and a check of the linked environment and thread.

The offline, non-root container ran Debian 12 x86-64 on Linux
7.0.0-1021-gcp with rustc 1.100.1. The test binary used the real daemon
over its Unix socket.

| Binary | Commit | SHA-256 |
|---|---|---|
| `t3_live` | `f19fd3e60db5a8649ddaa9a13b7c31118a26ac9f` | `7031adc8b3a8c426e4559dfce3bbb66b387db4ca4984df31ded64b39d6ff1c17` |
| Debug `acd` | `6427cb696db29f9535df865174d757f1596ba63a` | `ae3d1115dcaae04a1e1da7223451c74ed3d6ed00867cb63f6b3babfd1a7bd1c6` |

## What existed at the baseline and what evidence was missing

| Area | Implemented | Gap to close |
|---|---|---|
| Agents | [Claude and Codex hooks](../../guides/hooks-claude-code-and-codex.md), [herdr and T3](../../guides/herdr-and-t3.md). Claude permissions can use a held hook. Codex replies and Claude questions need a matching herdr dialog. T3 has structured replies. | Make these distinctions visible before setup and on each read-only card. Verify T3 input waits and deep links live. Keep multi-select and multi-question read-only. |
| Decisions | The [card](../../../app/src/components/Card.svelte) had machine and project labels and matched command evidence. [T3](../../../crates/acd-adapters/src/t3/map.rs) could indicate an input wait without a request. | Two worktrees could share a project label. #160 made the supplied agent directory visible without hover. Never infer a branch, environment or evidence from a hostname. |
| Delivery | The client retained recent answer IDs in memory. | The [baseline record](https://github.com/tonibergholm/agent-caller/blob/662b3dd8/docs/superpowers/plans/2026-10-07-p1-followups.md#delivery-attribution) described lost results overwriting confirmation and mistaken attribution after restart. Both were fixed in #158. |
| Connections | [Pairing](../../../crates/acd/src/pair.rs) uses a pinned certificate and a shared client token. [Rotation](../../guides/security-for-users.md) disconnects all clients. | Document recovery at pairing time. Removing a machine on one client does not revoke a lost device. Individual device revocation needs a separate design. |
| Extensibility | The [local producer API](../../../crates/acd-adapters/src/external/mod.rs) supported leases, queued answers and acknowledgements. | The missing [source table entry](../../../README.md#what-it-does) and [runnable example](../../../crates/acd/src/demo.rs) shipped on main in #159. |
| Operations | [CI](../../../.github/workflows/ci.yml), [live scenarios](../../../tests/e2e/README.md), [load work](../../research/2026-11-04-soak-load.md), [release checks](../../release.md) and an MIT [license](../../../LICENSE) exist. | [Past live runs](../../research/2026-10-11-e2e-run.md) demonstrate feasibility on older builds. Repeat the supported paths using candidate binaries. |

## Proposed support contract

| Tier | Scope | Release rule |
|---|---|---|
| Stable | macOS and Linux agent hosts, macOS inbox, documented Claude, Codex, herdr and T3 capabilities, local socket and paired Tailscale connections | Every advertised action has an end-to-end pass or is disabled with an explanation. Prove a second answering client with Omarchy before calling the release cross-client. |
| Supported Linux client after qualification | Omarchy panel and service | Require the [manual cases](2026-10-07-p1-followups.md#omarchy-inbox), remote pairing, keyring recovery, focus and whole-card checks. Avoid claiming generic Linux desktop coverage. |
| Preview | [iOS](../../../apps/ios/README.md) and [Android](../../android.md) foreground clients, voice until signed-app validation, external producer interface | Publish exact tested versions and limitations. Promote each separately. |
| Experimental or deferred | [Windows groundwork](../../windows.md), [wake relay](../../push.md), additional native adapters | No Windows client or phone push promise at 1.0. No automatic host file reads or remote evidence fetching. |

The original roadmap includes daily iOS use, push and broader platforms.
The trade-off is explicit. Desktop stability can ship earlier, while a
mobile user still has to open a foreground app. If background phone alerts
are essential, add a separate device release gate and keep the stable tag
on hold until it passes.

## Ordered work

### 1. Delivery receipts — implementation merged, live recovery open

The [shared client](../../../crates/acd-client/src/commands.rs) now binds
an answer to its machine session, request and answer ID. Submission still
uses the request revision. The history stays in memory. Preserve these
invariants from the [client tests](../../../crates/acd-client/tests).

- A matching source confirmation survives a late lost-result notification.
- An unrecognised ID after restart or eviction yields neutral wording such
  as “Answered. Inbox unknown.” Only name another inbox with positive evidence.
- A new request on the same agent never inherits a prior notice. A new
  daemon epoch never causes automatic resubmission. Preserve same-epoch
  protocol recovery and the terminal key path's single attempt.

**Remaining checks.** Exercise both result orders, reconnect, restart, ID
reuse and eviction through the macOS and Omarchy views. Race two live
clients and the terminal. Structured paths must accept at most one decision.
The key path must report uncertainty when attribution is impossible.
Never equate transport success with source acceptance.

### 2. Make a clean install diagnosable

The [quick start](../../../README.md#try-it-without-a-coding-agent) now
includes the sample preview and acknowledged demo. The three setup recipes
cover a Mac, remote Linux over Tailscale and identical repos on two hosts.
[Redacted status](../../../crates/acd/src/status.rs) reports local source
states, input waits and a protocol upgrade hint without private text.
Since [#167](https://github.com/tonibergholm/agent-caller/pull/167), a Claude
question with hooks alone gets a specific missing-pane hint. Other read-only
hook requests retain their own pane and dialog guidance in the same report.

**Remaining diagnostics.** Verify the next steps for unavailable sources and
incompatible or disconnected peers in each inbox. Remote connectivity
belongs in the client because local status cannot observe other hosts.

**Exit test.** Two people unfamiliar with the project follow the public
guide independently. Record time to first confirmed answer, help needed
and failure reasons. Target under ten minutes locally after prerequisites.
Both recover from an offline second machine without losing local work.

### 3. Prove real multi-environment use

Use the existing harness and a disposable project. Record OS, agent, adapter,
daemon and client versions, artifact digest, expected and actual state, and
redacted evidence for every run. Mark skips explicitly. Run synthetic cases
on PRs and live provider cases for release candidates.

| Scenario | Must observe |
|---|---|
| Same repo, two hosts, two worktrees, identical prompt | Keyboard focus and the two-second undo stay bound to the selected request during reorder. Only the intended source receives the choice. |
| Claude permission, Codex in herdr, unsupported dialog | Exact command and directory when supplied. A changed, clipped or ambiguous dialog stays read-only. Terminal fallback still works with acd stopped. |
| T3 ordinary wait, input wait, real question | Working, needs you without reply, and answerable respectively. Open the correct linked environment and thread. Give a clear fallback when unlinked. |
| Laptop sleeps after sending, Linux daemon restarts, second client answers | Reconnect reconciles the snapshot, no duplicate execution or stale approval, honest outcome on both clients. |
| Pair, rotate, re-pair, uninstall | Old sessions lose access, new pairing works and unrelated user hooks survive uninstall. |

### 4. Freeze the public surface and make contributions practical

- The [proposed compatibility policy](../../compatibility.md) names the CLI
  flags, config, pairing format and [acd/1](../../../crates/acd-protocol/PROTOCOL.md).
  Confirm that scope before tagging 1.0. The producer API remains experimental.
- Repeat the mixed-version checks on candidate artifacts and include
  follow-ups and remote clients. Keep the [upgrade boundary](../../support.md)
  explicit. The [schema](../../../crates/acd-protocol/schema/client.schema.json)
  can parse an omitted revision while the modern daemon rejects that
  answer. [The example test](https://github.com/tonibergholm/agent-caller/pull/187)
  checks advertised capabilities, request identity, revision, option and
  resolution together. Show an upgrade
  hint instead of offering a known-incompatible action. Never weaken request binding.
- [Tauri checks](../../release.md#updating-tauri) landed in #162, including
  the final native packaging check. [The first Dependabot group](https://github.com/tonibergholm/agent-caller/pull/176)
  included both shells, the shared frontend and unrelated updates.
  Check root and Android locks after shared crate changes and run `npm ci`
  to catch incompatible TypeScript upgrades.

### 5. Ship a candidate and decide

Apply the [existing 1.0 triage](2026-10-07-p1-followups.md#10-triage).
Close or explicitly reclassify each item, including installer and pairing
messages, idle settings, timing-dependent tests, legacy hook migration,
voice checks and documented owner decisions. Record owner, rationale,
affected users and revisit condition for each deferral.

The [Linux packaging rehearsal](https://github.com/tonibergholm/agent-caller/blob/e015a882e0c4b71fbe2d429b747d2f04d7e5b3f9/docs/research/2026-12-12-linux-pairing.md#linux-packaging-rehearsal)
restored both original executable hashes after a local development upgrade.
All six published v0.10.0 assets passed GitHub attestation verification.
The Mac builds used ad-hoc signing.

Run the [release procedure](../../release.md) with signed and notarized Mac
artifacts, verified Linux downloads and an exercised rollback. Test a fresh
install and an upgrade from 0.10.0 on clean accounts. Require both push
and PR CI on the exact candidate source. Keep a seven-day daily-use log
across two hosts and two inboxes. Block on any wrong-target answer, false
confirmation, silent loss of terminal fallback or unexplained duplicate.
Publish limitations and the evidence matrix beside the release.

## What to build next, if the core passes

The [source comparison](../../research/2026-12-12-agent-interoperability.md)
suggests **OpenCode permissions** as the first additional adapter. Begin
read-only, verify reconnect and cancellation on a pinned version, then
enable replies only when request identity and outcomes can be demonstrated.
Test whether the producer API is sufficient before adding a native adapter.
Do not treat a producer acknowledgement as proof of upstream execution.

For general Linux and SSH users, trial a keyboard-only terminal inbox built
on the existing client library before building a second graphical desktop.
Prioritize per-device revocation before promoting phones. Defer voice on
more platforms, multi-select, full chat, team routing and cloud sync until
there is a demonstrated need. Measure unresolved decisions and recovery
failures during the trial, with no background telemetry.
