# Agent Caller packaging rehearsal, 12 December 2026

[Post-merge CI](https://github.com/tonibergholm/agent-caller/actions/runs/49017373648)
and [Release dry run](https://github.com/tonibergholm/agent-caller/actions/runs/49017475798)
passed on `8d10ad1cee1f5d0c23b66897eecb477f010e2aa6`. The branch dispatch skipped the draft release.
The build still identifies itself as 0.10.0. Use the hashes to distinguish it from published v0.10.0.

## Provenance

The downloaded `dist-all` zip matched GitHub's SHA-256 `19b28f5b8899fd2b7df2caece122e329bd9a7618deb7a0f09201dcda0c938fce`.
GitHub CLI verified the attestation for `SHA256SUMS` against the `release.yml` workflow,
`refs/heads/main` and that commit. Its signed statement named all five files in
`SHA256SUMS` and the manifest itself. All five hashes matched.
The offline installer used the documented provenance skip after independent verification.

```text
fddec609139197bd7372779cb023d61469c8559ec37c06f8346d9992dfe65393  acd-0.10.0-aarch64-apple-darwin.tar.gz
474e2830a060a38d545a4c7b1e69a9a2634011e4a00117ae918268930d80de61  acd-0.10.0-aarch64-unknown-linux-gnu.tar.gz
c7b585a6f4e1ebb0ddf59aaed70896f4db4ad713ce8afa3993099b56cedac260  acd-0.10.0-x86_64-apple-darwin.tar.gz
3b1ddd880a242fe41b3517a21e23a2dc14bebcba38d519a1bc8f1139fc49b0e3  acd-0.10.0-x86_64-unknown-linux-gnu.tar.gz
55907e7af889e8a9f33ecf2b99370bde6c237a6a0aa4b6af3560a8b3c41893df  agent-caller-0.10.0-aarch64-apple-darwin.dmg
```

## Linux x86-64

Two disposable non-root Debian 12 containers on Linux 7.0.0-1021-gcp used
private D-Bus and GNOME Keyring sessions and loopback networking only.
One started with a clean dry-run install. The other installed published v0.10.0,
replaced it with the dry run and restored v0.10.0 without re-pairing.
The published build lacks the demo command, so the dry-run executable supplied
the demo producer at every stage. Both daemon and inbox came from the stage's install.

All four stages reached Online. With identical prompts on two daemons,
cancelling the paired Blue choice allowed local Blue to complete while the
paired prompt stayed pending. The paired producer then confirmed Green.
Both original hashes returned on rollback.

| Executable | Published and restored SHA-256 | Dry-run SHA-256 |
|---|---|---|
| acd | f0a7a1ff3358a5eed2965187121e42ee0a3519efebac127fb78acec18aa16fbf | 933b44a546cb3dcc2b69435a87b16d21a2c3c54e5a309040d7cc93bd91a31f1f |
| acd-inbox | 08b71f7456158ae5028785196c4209b7e22ee3a4517dff740b74219166290a16 | 1b672a9fefc75475373903479386d9f259be3d9690b697e21e8fbc1115913c0b |

### Rotation and hook removal

In a separate disposable loopback run, the dry-run inbox reloaded its pairing
from an unlocked GNOME keyring after restart. Rotating the client token on
the paired daemon led to `auth_failed`. The local demo still acknowledged
an answer. Removing the stale pairing and pairing again restored remote
answers. After TLS rotation and daemon restart, the inbox showed
`identity_changed`. A second re-pair restored acknowledged remote answers.

With the daemon stopped, the installed Claude and Codex permission shims
returned empty output for synthetic requests. Uninstall preserved an unrelated
Stop hook in each temporary settings file. No provider session ran.

## Mixed versions on Linux x86-64

The [published v0.9.0](https://github.com/tonibergholm/agent-caller/releases/tag/v0.9.0)
archive matched GitHub's SHA-256 `5aa2350a255b60dac3805764523de60bdfe759c60b70f48e389613d88f8984c1`.
Its daemon digest was `18af5497f456c4eb28857c0af92cee77e135dae9bed904d9e793cbd5540a3ba1`
and its inbox digest was `b0acf3fa72699942121cc01dcd8c471cd6bda69ccf9a705dee43f0a00a10a5e0`.
The other two builds are identified above.

Each row ran twice in fresh containers using the [paired test procedure](https://github.com/tonibergholm/agent-caller/blob/8d10ad1c/docs/research/2026-12-12-paired-versions.md#results).
The option run cancelled paired Blue, confirmed local Blue while the paired
prompt stayed pending, then confirmed paired Green. The second run counted
prompt calls to a simulated herdr 0.9.3 protocol 22 pane over paired loopback TLS.

| Daemon | Inbox | Option run | Follow-up |
|---|---|---|---|
| Dry run | Dry run | Passed | Delivered once |
| Dry run | Published v0.10.0 | Passed | Delivered once |
| Dry run | Published v0.9.0 | Passed | Rejected with `agent_gone`, zero prompts |
| Published v0.10.0 | Dry run | Passed | Delivered once |
| Published v0.10.0 | Published v0.9.0 | Passed | Rejected with `agent_gone`, zero prompts |
| Published v0.9.0 | Dry run | Passed | Delivered once |
| Published v0.9.0 | Published v0.10.0 | Passed | Delivered once |

Upgrade both ends together. The old inbox can answer options but cannot echo
the agent incarnation required for follow-ups on either newer daemon.

## Two Linux hosts over Tailscale IPv6

The dry-run x86-64 daemon ran on Omarchy (Tailscale 1.104.7). Its digest
matched the extracted archive after transfer. A disposable VM inbox service
(Tailscale 1.106.5) using the dry-run binaries paired over IPv6 and showed Online.
Selecting Green with the displayed request ID and revision reached the demo
producer. It acknowledged Green and the inbox retained one confirmed card
with no active choice. This run covered the service socket only.

### Restart before acknowledgement

Both packaged binaries on Omarchy matched the x86-64 hashes above.
In two independent IPv6 runs an isolated producer saw the VM inbox's Green
answer. The test stopped the temporary daemon before the producer acknowledged
it, restarted it with the same configuration and offered the same question.
Neither run returned an answer on registration or during the next four-second
poll. A separate local inbox explicitly selected Blue. The producer acknowledged
Blue and the local inbox showed confirmation.

| VM inbox | Observed result |
|---|---|
| VM inbox process stayed running | The offline card was read-only without confirmation. The new prompt had no inherited action or notice. After Blue, the VM showed “Answered. Inbox unknown.” |
| Process suspended after the answering state and resumed after Blue | The VM reached live Done with no pending request, action or receipt notice. A six-second producer poll returned no duplicate. |

These are bounded observations with a synthetic producer and two inbox
services. Process suspension leaves the host awake. Physical sleep, graphical
focus and a terminal competing with both inboxes remain untested here.

## Limits

Both Linux architectures reference libgcc_s.so.1 and GLIBC symbols through 2.34.
We inspected the Linux ARM64 executables without running them.
Mac CLI signing was ad hoc on both architectures.
The mounted Mac app passed strict signature verification with ad-hoc signing.
The workflow reported no Developer ID certificate configured. No notarization occurred.
Android emulator startup passed. Physical devices, signed-app voice checks,
live providers, remote sleep recovery, independent onboarding and seven days of use remain open.
