# Choose where to run Agent Caller

These recipes use the [source build](../../README.md#install-the-daemon).
The demo and redacted report require a build newer than v0.10.0.
Use one account you control on each host. Containers, WSL and shared-user
setups have not been qualified.

## One Mac

```text
Mac   agent → local hooks or herdr → acd → acd.sock → menu bar inbox
```

1. [Install the daemon](../../README.md#install-the-daemon) and
   [Mac app](../../README.md#install-the-app-macos). The app adds the
   local machine automatically. Local use needs no Tailscale or pairing.
2. Run `acd demo`. Choose Green in the inbox and check for
   `Receipt accepted by acd.` in the terminal.
3. [Connect the sources](../../README.md#connect-the-sources) where you
   run agents. Start fresh sessions. Claude permissions can use the held
   hook. For Codex replies and Claude questions, run the agent inside
   herdr so it can match the dialog. T3 uses its own server connection.

## Mac inbox and remote Linux host

```text
Mac terminal ── SSH ───────────────→ Linux shell → agent → hooks → acd
Mac inbox    ←── pinned TLS over Tailscale ────────────────────────┘
```

1. Start Tailscale on both machines. SSH to Linux as the agent user.
   Install the daemon and sources there. Run `acd status` there and
   check the sources you enabled. The inbox connects independently of SSH.
   To keep the systemd user service running after the last logout, run
   `loginctl enable-linger "$USER"` on Linux.
2. On Linux run `acd pair`. If it can't find the host, follow the
   [manual pairing instructions](pair-a-remote-machine.md#on-the-remote-machine).
   Treat the whole line as a password. Copy it and
   choose **Settings → Add from clipboard** on the Mac. Verify the host
   and certificate pin against the Linux terminal, then click **Add machine**.
   Keep the line on the clipboard until import succeeds. The app tries to
   clear it afterwards.
3. Run `acd demo` on Linux. Check the machine label before choosing
   Green on the Mac. Look for the receipt in the Linux terminal.
4. If Linux goes offline, keep answering local cards. Check Tailscale
   on both ends and `acd status` on Linux, then use **Retry** in settings.
   Check any unconfirmed answer at the source before acting again.

## Same repository on both machines

```text
Mac     ~/work/api      → Mac hooks   → Mac acd   → local socket ─┐
Linux   ~/work/api      → Linux hooks → Linux acd → Tailscale ─────┴→ Mac inbox
```

Set up each host as above. Run `acd init` separately on each host.
Copying the config directory would duplicate the machine identity and
credentials. Run one demo per machine at the same time. Filter by machine,
choose Blue on one and Green on the other, then verify both terminal
receipts. For real work, check the machine and working directory when
supplied. If two worktrees still look alike, answer in the original terminal.

## Diagnose and recover

Run `acd status --redacted` on the **agent host**. It reports the local
daemon only. Check remote connectivity in the inbox's
[machine states](troubleshooting.md#machine-states). Review the counts
and source states before posting them. Keep plain status, logs, pairing
lines and screenshots private.

| What you see | Next step |
|---|---|
| Local status unavailable | Check that the service is running. Inspect plain `acd status` privately for setup or file permission errors. |
| Degraded source | Read the local source message. Check `acd hooks status`, the herdr session or the T3 server and token as appropriate. Disabled and unconfigured sources can be intentional. |
| Waiting for input without a request | Continue in the source app. For T3 use **Open in T3** when available. |
| Read-only hook request | Answer in the terminal. Check the agent runs in a matching herdr pane. Multi-select and multi-question prompts stay read-only even with a match. |
| Incompatible protocol | Upgrade the daemon and inbox together, restart the service and reconnect. A 0.10 daemon refuses answers without revisions and follow-ups missing a published agent incarnation. Reinstall legacy Claude hooks and start fresh sessions. |
| Identity changed | Verify the reason on the host before pairing again. After a known certificate rotation, remove the machine and add a fresh pairing line. |

Removing a machine from one inbox leaves other clients authorized. For a
lost device or exposed pairing line, [rotate the shared client token](security-for-users.md#if-a-token-leaks)
on every affected host and pair each remaining remote client again.
