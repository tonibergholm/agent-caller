# Producer receipts across two Linux inboxes

On 2026-12-12 two independent `acd-inbox serve` processes connected to one
`acd run` over local sockets in an isolated Debian 12 x86-64 container.
A synthetic producer used the real external API. Both inboxes used separate
runtime and settings directories. No provider, external network or user
configuration was involved.

The original adapter removed the agent in the same update as an applied
acknowledgement. The losing inbox showed “Another answer is in progress”
and the card disappeared. The regression test also failed on that code.

## Observations after the fix

1. Both inboxes picked different colours for the same request and revision.
   Both saw the answering state before the producer acknowledged anything.
   The producer received exactly one option, Blue. After the applied ack,
   Blue showed “Answer confirmed” and Green showed “Answered from another
   inbox”. Both cards were Done, with no pending request, no reply action
   and zero agents needing attention. Green also won a separate run.
2. The producer reused the agent and question with a fresh item key.
   Both clients showed the new request without a notice or countdown.
3. Blue answered again. After the producer received Blue and before any
   acknowledgement, the daemon stopped. Both clients went offline without
   confirming. The restarted daemon received the same item. Both clients
   reconnected and the producer saw no automatic answer during a three-second
   long poll.
4. Green explicitly answered. The producer received Green and acknowledged
   it. Green showed “Answer confirmed”. Blue showed “Answered. Inbox unknown.”
   because it had no submission for that request in the new daemon epoch.
   The first harness assertion expected attribution here. The corrected
   assertion follows the client’s request-scoped ownership rule.

## Build identity and limits

Workspace 0.10.0 development builds from base `24835d2b` with external
adapter state source blob `23bb6dc76c92145e9aed4b196fe934c76099fe74`.

| Debug executable | SHA-256 |
|---|---|
| acd | `e12f720cfec7e53c2388987961413a677908036731b99971302374848c604211` |
| acd-inbox | `a0da12644c7a350c71106de3233082f3488b91d548f2920ecb31ceeb3ab3fa48` |

This run observed service views. Separate Svelte and headless Qt tests
checked that a temporary notice remains visible in collapsed Done.
Physical hosts, sleep, terminal races, native shells and release builds
remain unverified by this run.

## Replaying both inboxes through the desktop panels

On 12 December 2026 we repeated the race and restart above in an offline
Debian 12 x86-64 container using combined development tree
`a340ff5ee01a9aa81c1398dcd5cc457e805f00a5`. The release-profile 0.10.0
executables had these SHA-256 digests.

- `acd` — `fec68e1c9db2f4a14e89a43fa8542dbb283bf546a88bce456d85c9841aa2ef3c`
- `acd-inbox` — `51a56b8363116b336c492b965dc94c2927b241bfb1fe5382df310a89a8993baf`

We recorded eight service views per inbox and replayed each sequence in
order through the Svelte panel in Vitest and the Omarchy panel in
offscreen Qt 6.4.2. Done started collapsed. Both panels showed the
following receipts and offered options only on the open requests.

| View | Blue inbox | Green inbox |
|---|---|---|
| Open, then answering | No receipt | No receipt |
| Producer acknowledged Blue | Answer confirmed | Answered from another inbox |
| Replacement request, then answering | No receipt | No receipt |
| Offline before acknowledgement | No receipt | No receipt |
| Reconnected with a fresh request | No receipt | No receipt |
| Producer acknowledged Green | Answered. Inbox unknown. | Answer confirmed |

Neither panel issued a pick during replay. The producer received no
automatic answer in the three-second poll after restart. The capture
used two running inbox services. Replay used test doubles for the shell
and service connections. It did not exercise a live Mac or Omarchy
desktop, physical sleep or a competing terminal.

## Paired Claude hook check

The default hook-only filter also hid a receipt. After a denial and a
matching Stop event, the inbox showed no card. Enabling Show hook-only
agents revealed “Answer confirmed”. The client now keeps that card
visible while the notice lasts.

On the same Linux runner, an isolated inbox paired with a second daemon
over loopback TLS. The installed Claude shim received synthetic
`PermissionRequest` and `Stop` events from the
[hook fixtures](../../tests/fixtures/hooks/claude). The view included the
exact test command `printf sample` and directory `/private/tmp/acp0/claude1`.
The driver used the displayed key, request ID and revision. No command ran.

| Inbox choice | Shim decision | Done notice after Stop without a tool result |
|---|---|---|
| Deny | deny | Answer confirmed |
| Allow once | allow with no saved rule | Answered in the terminal |

Both runs showed Answering before Stop. Neither Done card offered an
answer or reply. Both disappeared after the ten-second notice expired
with the default filters. These were synthetic events, with no live
Claude session or desktop notification service.

The build used base `2b2e17b3` and client view blob
`50342b39a44f976fe37236c5e93905ac19aa1a27`. The SHA-256 digests were
`c274f5010983588674c3541f5ad548bed55f4de16f306d7af42c4033909a032f` for
`acd` and `3fdfd74eb53c0e87fb14c274763604d965af51d1325261855d88b5b8b9dcd179`
for `acd-inbox`.

## Upgrade order over Tailscale IPv6

On 12 December 2026 the demo received Green and the daemon accepted
the receipt in all five runs. **Upgrade the daemon to retain the receipt.**
Updating only the inbox left no card in the first settled service view.

| Omarchy daemon | VM inbox | First view after the choice was no longer actionable, counting down or busy |
|---|---|---|
| Dependencies | v0.10.0 | No card |
| v0.10.0 | Dependencies | No card |
| Dependencies and receipts | Dependencies and receipts | One card with “Answer confirmed” |
| Dependencies and receipts | v0.10.0 | One card with “Answer confirmed” |
| v0.10.0 | Dependencies and receipts | No card |

The daemon listened on its Tailscale IPv6 address on Omarchy (Linux
7.3.6-arch1-4-t2, Tailscale 1.104.7). The Linux VM (7.0.0-1021-gcp,
Tailscale 1.106.5) ran a non-root inbox service with a disposable keyring.
Each run paired over TLS, waited for Online and selected Green through
the service socket with the displayed request ID and revision. The demo
producer used the development CLI in each pair, including when the
daemon was v0.10.0. These checks cover service views, not graphical
visibility, notice duration or execution of a provider command.

Both hosts used Linux x86-64. The development builds used the debug
profile. We stripped the daemon copies before transferring them.

| Build | acd SHA-256 | acd-inbox SHA-256 |
|---|---|---|
| Published v0.10.0 | `f0a7a1ff3358a5eed2965187121e42ee0a3519efebac127fb78acec18aa16fbf` | `08b71f7456158ae5028785196c4209b7e22ee3a4517dff740b74219166290a16` |
| Dependencies (f70c7cff) | `c72a6d870dde1b666cf195a67cc19cf54d18e153083230e37144b6cb273c3a57` | `2d56ce686d6f4fa81d5a9bebd9b3461d72b2316110c856e1c42cd173657bf008` |
| Dependencies and receipts (f70c7cff plus ded69382, tree `dea5b19fa0f64a79c68031f0d0d07117fe52f5f3`) | `b3a05b04afecff4034fbe619daa25ad1382aefe84489710635c6d46609544535` | `07a442cd48b1dbfd24547b5d932bc74577df445a3e0365dcd91bd18750ef791b` |
