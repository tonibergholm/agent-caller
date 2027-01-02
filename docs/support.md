# Platform support

This table covers v0.11.0. During the pre-release period, target the
latest published version for fixes. Report older versions when an upgrade
fails. There is no separate backport branch. Features on `main` appear in
the [unreleased changelog](../CHANGELOG.md) before they ship.

| Component | Available today | Limits |
|---|---|---|
| Agent host | [Daemon archives](release.md#artifacts) for macOS and Linux, arm64 and x86_64 | One trusted user per host. Local sockets or paired Tailscale connections. Containers and WSL are unqualified. |
| Mac inbox | Apple silicon disk image, macOS 13+ | Ad-hoc signed. Intel app bundle unverified. Voice needs macOS 26 and separate live checks. |
| [Omarchy](guides/install-omarchy.md) | Linux inbox service and shell plugin for Omarchy 4 on x86_64 | Limited live checks. Remote pairing, keyring recovery and focus still need qualification. |
| [iOS](../apps/ios/README.md) | Foreground source build | No release archive or background alerts. |
| [Android](android.md) | Foreground development build for Android 14+ | [Pairing, relaunch and demo answers](android.md#oneplus-pad-go-check) tested on one Android 14 tablet. |
| [Windows](windows.md) | Client crates type-checked | No released client or daemon. |
| [Push](push.md) | Optional relay and daemon support | No first-party device registration. |

Upgrade the daemon and inboxes together, including the Omarchy plugin.
Daemons from v0.10.0 on refuse answers without a request revision. The
v0.9.0 inbox [passed an option-answer check](research/2026-12-12-mixed-versions.md),
but cannot send the agent incarnation required for some follow-ups.
Keep the original terminal available during upgrades. Check
[troubleshooting](guides/troubleshooting.md) for a disconnected or
incompatible peer.

The [source table](../README.md#what-it-does) describes which actions
each integration can perform. The [1.0 proposal](superpowers/plans/2026-12-12-open-source-1.0.md)
sets out qualification work for a future release.
The [proposed compatibility policy](compatibility.md) lists the commands,
configuration and pairing format that would be supported from 1.0.
