# Troubleshooting

Every message below is copied from the code. Start with `acd status` on the
machine that runs the agent, and `acd hooks status` if hooks are involved.

How to read a machine's state: the panel, the settings list and the dot
tooltip show `<kind>` or `<kind>: <reason>`. Kinds that are normal are
`online`, `connecting` and `syncing`. The others raise a banner.

## Machine states

Reconnect timing: after a drop the client waits 1 s, then 2, 4, 8, 16, and
30 s at most, doubling each time. Reaching `online` resets it. **Retry** in
settings reconnects at once. A connect attempt gives up after 8 s; an idle
connection is pinged after 15 s and dropped after 10 s more without reply.

| State and text | Cause | Fix |
|---|---|---|
| `offline: acd is not running on this machine` | The local `acd.sock` is missing or refuses. | `acd service install`, or `acd run`. |
| `offline: connection refused. Is acd running on that machine?` | The remote host answers but nothing listens on the port. | Start `acd` there; check `port` in its `config.toml`. |
| `offline: cannot reach that machine. Is Tailscale on?` | No route. | Start Tailscale on both machines. |
| `offline: connection timed out` | No answer in 8 s. | Same; check the firewall and that the host is online. |
| `offline: handshake timed out`, `write timed out`, `no reply to ping`, `closed`, `dropped by request` | The link broke or the peer stalled. | Wait for the retry. If it repeats, check the network and `acd` logs. |
| `offline: cannot resolve <host>` | The name does not resolve. | Use the machine's Tailscale name or IP. |
| `offline: <host> resolves to [...]; none is a Tailscale or loopback address` | The client refuses non-Tailscale addresses. | Re-pair with `acd pair --host <tailscale name or IP>`. |
| `offline: HTTP error: 503 Service Unavailable` | Pre-auth refusal, see below. | Wait, close extra clients. |
| `auth failed: The token was rejected. Re-pair this machine.` | The client token changed (`acd token rotate client`, close code 4401) or the line was wrong. | Run `acd pair`, remove the machine, add the new line. |
| `auth failed: acd rejected client.token; re-reading it` | The local app's token file changed. | Wait: it re-reads the file. |
| `identity changed: Verify the change on the host before pairing again.` | The server's public key does not match the pin after `acd tls rotate`, a reinstall or a change of host. The inbox retries every 30 s. | Confirm the change on the host before running `acd pair` and adding the machine again. If the change is unexplained, [do not re-pair](security-for-users.md). |
| `incompatible: Update the inbox and daemon together, then reconnect.` | The inbox and `acd` do not share a protocol version. Older clients may say `unsupported protocol`. | Update both, restart the service and press Retry. Android shows `attention` and has no Retry button. Save any drafts before restarting. If the app is still running, use **Force stop** in Android settings and reopen it. |
| `local unavailable: <reason>` | The local socket or token is unusable (next table). | Fix the file named. |
| `local unavailable: the local acd.sock endpoint is unavailable on this platform; pair a remote machine instead` | Windows and Android have no local endpoint. | Pair a remote machine. |

If you see **A Claude question has no linked herdr pane in the inbox**, answer
in Claude's terminal. The inbox sees the question through hooks alone.
For future key replies, check the herdr source with `acd status` on that
machine and run Claude inside herdr. Even with a linked pane, a clipped
question or a multi-select prompt still needs the terminal.

### Local file errors (`local unavailable`)

| Text | Fix |
|---|---|
| `acd is not set up on this Mac (<path> is missing)` | `acd init`. |
| `<path> is a symlink; refusing it`, `... is not a regular file or directory as expected`, `... is not owned by you` | Replace it with a real file you own. |
| `<path> has mode <m>, which other users can read. Fix with: chmod <want> <path>` | Run the chmod it prints (0700 for the directory, 0600 for `client.token`). |
| `<path> does not hold a valid token` | `acd token rotate client`. |

## Close codes and 4408

| Code | Meaning | What the client does |
|---|---|---|
| 4400 | Unsupported protocol. | Shows `incompatible`, waits for Retry. |
| 4401 | No valid `hello`, invalid token, or `token rotated`. | Shows `auth failed`. A paired remote waits for Retry; the local app retries with backoff. |
| 4408 | `client too slow`: the client queued over 1000 events. | Shows `connecting`, reconnects with the backoff above, resumes where it left off, or gets a fresh snapshot if it fell too far behind. If it repeats, the client or link is too slow. |
| anything else | Normal close. | `offline: closed`, then backoff. |

## Pre-auth refusals (HTTP 503)

The daemon limits connections that have not authenticated yet: 32 in total,
2 per source IP, 8 past the upgrade on the network pool (the last 2 slots only
for a source that holds none), and 8 on the local socket. A third connection
from one IP is closed before TLS and looks like a reset or EOF. A full pool
answers the upgrade with HTTP 503. `hello` must arrive within 5 s and the
whole login within 10 s.

Fix: wait a few seconds; close extra tabs, apps or scripts that connect from
the same machine. A stuck client from the same IP holds a slot until it times
out. A request that carries a browser `Origin` header gets HTTP 403 unless
the origin is in `allowed_origins` (empty by default).

## Pairing lines

| Text | Cause |
|---|---|
| `That is not an acd pairing line. Run \`acd pair\` on the machine and copy its output.` | The text is not `acd://<host>:<port>?pin=sha256:<43 chars>#<token>`: bad scheme, host, port, pin or token. Copy the whole line. |
| `The clipboard does not hold an acd pairing line.` | The clipboard is empty. |
| `That address is not a Tailscale or loopback address. Use the machine's Tailscale name or address.` | The host in the line is not on the tailnet. Use `acd pair --host`. |
| **Pair this machine again.** Run `acd pair` there and import the line in this inbox. | The machine is listed but has no saved secret. On Mac or iOS, choose **Add from clipboard**, verify the preview and choose **Add machine**. On Android, use **Paste** then **Pair**. On Omarchy, paste the line and press **Add**. |
| `stored credentials unreadable` / `The stored credentials for this machine cannot be read. Remove it and add it again to re-pair.` | The Keychain item is damaged. Remove and re-add. |
| `Could not read machine credentials`, `Could not save machine credentials`, `Could not read saved machine credentials` | The Keychain or keyring refused. Unlock it and retry. |
| `acd: could not find a Tailscale host; pass --host` | `acd pair` could not ask Tailscale. Pass `--host`. |
| `acd: pass --host with a non-empty host` | `--host ""`. |
| `acd: invalid pairing host` | The host is not a valid name or IP. |
| `acd: <dir> not initialized; run \`acd init\`` | Run `acd init`. |

## Answer notices on a card

| Notice | Meaning |
|---|---|
| Sent. Waiting for the agent to confirm. | The answer is on its way. The card waits for the source to say it landed. |
| Answer confirmed | The source confirmed the answer this inbox sent. |
| Answered from another inbox | The source confirmed an answer from another client. |
| Answered. Inbox unknown. | The source confirmed an inbox answer, but this client lacks the history to identify it. This can happen after a restart. |
| Answered elsewhere | Someone answered first (terminal, another client). Nothing to do. |
| Answered in the terminal | You answered in the terminal. |
| Not confirmed. Check the terminal. | The answer may or may not have reached the agent. Look at the agent. |
| Check the terminal | The request ended and acd cannot tell how (lost, unknown). Look at the agent. |
| A stray keystroke may be in the input box | A key was sent and may have landed in the agent's input. Check and clear it. |
| The source rejected the answer | The producer refused it. |
| Offline. Nothing was sent. | The machine is not `online`. |
| The request changed. Nothing was sent. | The request was updated; review it and answer again. |
| Not ready yet. Enlarge the pane to answer here. | The dialog is not confirmed on screen yet. Enlarge the herdr pane, wait. |
| The terminal shows a different dialog. Nothing was sent. | The screen check failed (`screen_mismatch`). Answer in the terminal. |
| Another answer is in progress | Another claim is in flight. |
| Answer in terminal / Answer in T3 / Answer in <producer> | The card is read-only (no-answer state). See [herdr-and-t3.md](herdr-and-t3.md). |
| The agent is gone | Check whether the agent exited or another agent took its place. If a herdr follow-up fails with the agent still present, [check the running versions](#check-the-running-versions-on-linux). |
| The agent is busy. Try again when it is idle. | A reply to an agent that is working. |
| The source is unavailable. Nothing was sent. | The adapter (hooks, herdr, T3) is disconnected. Check `acd status`. |
| Not supported for this agent | The action is not offered for this source. |
| Hidden. Nothing was sent. | The agent is hidden by a filter. |
| Could not send: <reason>. | Any other daemon error (`bad_request`, `duplicate_mismatch`, `unauthorized`). |

Daemon text does not appear in these notices; only the code does. One exception: an external producer's own message (at most 500 bytes) replaces the generic notice on a resolved card.

### Check the running versions on Linux

On the Omarchy machine, run `acd-inbox --version` for the installed binary
and `acd-inbox status` for the running service. Read the service version on
the `socket:` line. If the socket does not answer, the running version is
unknown.

On the agent host, run `acd --version` for the installed binary. For the
systemd user service, check the executable of its running process too.

```sh
pid=$(systemctl --user show acd.service --property=MainPID --value)
if [ "$pid" -gt 0 ]; then
    "/proc/$pid/exe" --version
    sha256sum "$(command -v acd)" "/proc/$pid/exe"
else
    systemctl --user status acd.service
fi
```

Two builds can report the same version. If the hashes differ, check
which executable the service starts with `systemctl --user cat acd.service`.
After upgrading that executable, restart the service and check again.

Compare the running versions with the [tested pairs](../research/2026-12-12-paired-versions.md).
The 0.9.0 inbox can answer a question yet fail to send a follow-up to a
herdr agent on 0.10.0. Upgrade both ends together and restart the services.
Reopen the card and verify the target before replying.

## Source states (`acd status`)

| Source | State and message | Fix |
|---|---|---|
| herdr | `unconfigured` "no herdr socket found" | Start herdr, or set `herdr.extra_sockets`. |
| herdr | `degraded` `<socket>: <reason>` | Check that herdr is 0.9.3 or newer (below 0.10). |
| T3 | `unconfigured` "set t3.url in config.toml", token errors | See the table in [herdr-and-t3.md](herdr-and-t3.md). |
| hooks | no agents appear | `acd hooks status`; start new agent sessions. |

If Tailscale is missing, the daemon logs `Tailscale CLI not found; Tailscale
addresses unavailable` and listens on loopback only.

## Hooks

| Text | Fix |
|---|---|
| `<path> is tracked by Git, and the hook token would be committed. Untrack it, or pass --allow-tracked` | Untrack the file. |
| `cannot tell whether <path> is tracked by Git (...). Fix Git, or pass --allow-unknown-git` | Fix Git, or pass the flag. |
| `hook token rotation incomplete: fix the file(s) and run \`acd hooks install claude\`` | Fix the file named, then reinstall. |
| `<path> still has the Claude http hook, which holds the hook token; run \`acd hooks install claude\` to replace it with the socket hook, which stores no token` (`acd status`, `acd hooks status`) | Run `acd hooks install claude`. If the file was readable by others, also run `acd token rotate hook --revoke`. See [hooks-claude-code-and-codex.md](hooks-claude-code-and-codex.md). |
| A client cannot answer after you updated `acd` to 0.10.0 | 0.10.0 requires the request revision on answers. Update the Mac app, `acd-inbox` and the Omarchy plugin together with `acd`. |
| An agent shows its own dialog and nothing in the inbox | By design when acd is down, slow or undecided. Check `acd status`. |

## Omarchy

| Text | Fix |
|---|---|
| Agent inbox unreachable (bar icon) | `acd-inbox status`. |
| The inbox service is not running. Start it with: systemctl --user start acd-inbox | Run it. |
| The inbox service did not understand that. Update the plugin or the service. | Run `acd-inbox install` again, then `omarchy-restart-shell`. |
| Check keyring | Make sure Secret Service is running and the keyring is unlocked. Press **Retry** for the machine in Settings. If the keyring works but this entry remains unreadable, pair the machine again. |
| The keyring is locked. Unlock it and try again. / The keyring could not be used. / The keyring is not responding. Press Retry on the machine once it answers. / Keyring state unknown. Retry | Unlock the Secret Service keyring (press **Unlock keyring**), then **Retry**. |
| This machine is not paired. Paste its pairing line. | Add the line in settings. |
| Answer this one in the terminal. / Too long to show here. Answer it in the terminal. / Scroll the whole card into view to answer it, or answer in the terminal. | Read-only or partly hidden card. |
| That agent is gone. / The agent is hidden now. Nothing was sent. / The request changed. Your answer was not sent. / The request changed. Review it again. / That was already sent. | Re-read the card; nothing was delivered. |
| Type something first. / That is too long to send. / The text has characters that cannot be sent. | Fix the text (answers: 16 KiB; replies: 64 KiB). |
| Names are 1 to 64 characters. | Enter a nonblank name of at most 64 characters. |
| Could not save the settings. | A failed visibility change leaves the previous setting in effect. Press Esc immediately to undo the newest pending action if needed. Finish any machine edit and retry the setting. If it still fails, check that the inbox can write its settings file. |
| `another acd-inbox is running (<path> is locked)` | One service per user. |
| `<path>: the runtime directory must be a directory you own, mode 0700, and not a symlink` | Fix `XDG_RUNTIME_DIR`. |
| `XDG_RUNTIME_DIR is not set; acd-inbox runs inside a user session` | Run it from a user session. |
| `<unit> exists and was not written by acd-inbox; remove it first` | Move the file, run install again. |
| `omarchy plugin enable ... failed` | Run `omarchy plugin enable tonibergholm.agentcaller` by hand. |

## Android

| Text | Fix |
|---|---|
| The saved pairing cannot be read here. Remove this machine and pair it again. | Remove and re-pair. |
| The phone's secure key was lost and has been replaced. These machines must be paired again: <names>. | Pair them again. |
| The phone's secure storage could not be reset. Try again later. | Retry. |

## Mac voice

If Settings says **Could not refresh voice status**, click **Retry voice
status**. When the English model is missing, click **Download speech
model**. Settings shows the download in progress until macOS reports a
result. If installation fails or its result is unknown, check the current
status by reopening Settings and retry if the model is still missing.

Shown on the HUD or in settings: "Microphone access is off for Agent Caller."
and "Speech Recognition is off for Agent Caller." (System Settings → Privacy &
Security); "The hold key needs Input Monitoring." (grant it, or use the toggle
shortcut); "Quit and reopen Agent Caller to use the hold key."; "The English
speech model is not installed. Download it in Settings."; "Recording stopped
after 60 seconds. Nothing was sent."; "Apple Intelligence is off. Simple
commands still work." and its variants (free-form phrases need macOS 26 and
Apple Intelligence; "approve", "deny", "yes always", "option N", "cancel",
"next", "previous" always work); "Not sure which agent. Nothing was sent."
(say the agent or machine name); "That agent is filtered out. Say its
machine."; "Could not register Control+Alt+M: in use. The previous shortcut
stays active." (pick another shortcut).
