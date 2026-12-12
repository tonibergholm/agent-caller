# Documentation index

Start with the [1.0 plan](superpowers/plans/2026-12-12-open-source-1.0.md) for status
and the [known gaps](superpowers/plans/2026-10-07-p1-followups.md) for open
work. The wire contract is
[`crates/acd-protocol/PROTOCOL.md`](../crates/acd-protocol/PROTOCOL.md). Specs
say what was decided. Older phase plans are historical briefs.
Research files are dated evidence.

## Status

- [Platform support and upgrade window](support.md)
- [Contributing and fixture tests](../CONTRIBUTING.md)
- [1.0 proposal and qualification gates](superpowers/plans/2026-12-12-open-source-1.0.md)
- [Agent interoperability research](research/2026-12-12-agent-interoperability.md)
- [Mixed-version Linux answer checks](research/2026-12-12-mixed-versions.md)
- [Roadmap and status](superpowers/plans/2026-10-07-roadmap.md): what merged, what is next, what only the owner can do.
- [Known gaps](superpowers/plans/2026-10-07-p1-followups.md): open items by area, owner decisions, 1.0 triage.
- [Threat model and reporting](../SECURITY.md).

## User guides (`guides/`)

- [Try a local demo and set up one or two hosts](guides/setup.md)
- [Install and pair on a Mac](guides/install-and-pair-mac.md)
- [Pair a remote machine over Tailscale](guides/pair-a-remote-machine.md)
- [Install on Omarchy (Linux)](guides/install-omarchy.md)
- [iOS and Android](guides/ios-and-android.md)
- [Claude Code and Codex hooks](guides/hooks-claude-code-and-codex.md)
- [herdr and T3 Code](guides/herdr-and-t3.md)
- [Security for users](guides/security-for-users.md)
- [Troubleshooting](guides/troubleshooting.md)

## Specs (`superpowers/specs/`)

- [Agent inbox v1](superpowers/specs/2026-10-07-agent-inbox-design.md): the design and review decisions.
- [Voice control](superpowers/specs/2026-10-11-voice-design.md): spoken commands on macOS.
- [Omarchy inbox](superpowers/specs/2026-10-12-omarchy-inbox-design.md): `acd-inbox` and the shell plugin.
- [External source](superpowers/specs/2026-10-13-external-source-design.md): local programs publish cards.
- [Relay and push](superpowers/specs/2026-11-03-relay-push-design.md): wake-up relay design. `crates/acd-relay` and the acd wake sender are on main; see [push.md](push.md).
- [Linux voice backend](superpowers/specs/2026-11-04-linux-voice-design.md): design draft for the Omarchy side; the owner decisions in its section 1 are open.

## Plans (`superpowers/plans/`, historical)

- [P1 protocol and core](superpowers/plans/2026-10-07-p1-protocol-core.md)
- [P2 herdr adapter](superpowers/plans/2026-10-08-p2-herdr-adapter.md)
- [P3 hooks](superpowers/plans/2026-10-09-p3-hooks.md)
- [P4 T3 adapter](superpowers/plans/2026-10-08-p4-t3-adapter.md)
- [P5 Mac app](superpowers/plans/2026-10-08-p5-mac-app.md)
- [P5 answer revisions](superpowers/plans/2026-10-08-p5-answer-revision.md)
- [Cloud session batch](superpowers/plans/2026-10-11-cloud-batch.md)
- [Voice step 1](superpowers/plans/2026-10-11-voice-step1.md)
- [Omarchy inbox](superpowers/plans/2026-10-12-omarchy-inbox.md)
- [Voice step 2](superpowers/plans/2026-10-12-voice-step2.md)
- [Voice steps 3 and 4](superpowers/plans/2026-10-13-voice-step3-4.md)

## Research (`research/`, dated evidence)

Live checks:

- [P0 checks](research/2026-10-07-p0-checks.md)
- [herdr gate 6](research/2026-10-08-herdr-gate6.md)
- [T3 gate 3](research/2026-10-08-t3-gate3.md)
- [Claude Code gates 2, 5, 7](research/2026-10-09-p3-gates-claude.md)
- [Codex gate 4](research/2026-10-09-p3-gate4-codex.md)
- [P3 live checks 1 to 14](research/2026-10-09-p3-live.md)
- [End-to-end run](research/2026-10-11-e2e-run.md)
- [iOS spike](research/2026-10-12-ios-spike.md)
- [Omarchy plugin API and live check](research/2026-10-12-omarchy-plugin-api.md)
- [Voice step 2 spike](research/2026-10-12-voice-step2-spike.md)
- [Voice model contract](research/2026-10-13-voice-model-contract.md): includes the 16-item live check list, not yet run.
- [Voice model quality](research/2026-10-13-voice-model-quality.md)

Reviews and feasibility:

- [Landscape](research/2026-10-07-landscape.md)
- [Voice backend B (Linux, Windows)](research/2026-10-12-voice-backend-b.md)
- [Security review: protocol, core, client](research/2026-11-03-security-review-core.md)
- [Security review: local attack surface](research/2026-11-03-security-review-local.md)
- [Windows and Android feasibility](research/2026-11-03-windows-android-feasibility.md)
- [Red team against a running acd](research/2026-11-04-red-team-acd.md): attack table, two findings, hour-long soak.
- [Red team against a running acd-relay](research/2026-11-04-red-team-relay.md)
- [Security review: voice, Mac app, app-core, iOS, frontend](research/2026-11-04-security-review-apps-voice.md)
- [Linux voice backend](research/2026-11-04-linux-voice-backend.md)
- [Fuzz campaign](research/2026-11-04-fuzz-campaign.md)
- [Mutation testing](research/2026-11-04-mutation-testing.md)
- [Load and soak](research/2026-11-04-soak-load.md)
- [Bug hunt](research/2026-11-05-bug-hunt.md)
- [Coverage-driven security tests](research/2026-11-05-coverage.md)
- [User guides validation](research/2026-11-05-user-guides-validation.md)
- [herdr agent names as prompt targets](research/2026-11-20-herdr-name-target.md)

## Release and platforms

- [Releases](release.md): cutting a release, secrets, what the binaries mean.
- [Linux packaging](packaging.md): Arch packages and the Linux release workflow.
- [Android](android.md): the Android shell, how it is built and what has run.
- [Wake pushes](push.md): the acd side of the relay.
- [Windows](windows.md): client groundwork, type-checked only, with the owner's checklist.
- [Screenshots](images/README.md): how the README images are made.
- [Obsidian Cockpit](design/obsidian-cockpit.md): the visual language.
- [Archive](archive/): the original roadmap and the P1 review ledger.
