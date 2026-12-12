# herdr and T3 Code

What each source can answer, what it can only show, and how to set it up.
Hooks (Claude Code, Codex) are in
[hooks-claude-code-and-codex.md](hooks-claude-code-and-codex.md).

## What can be answered

| Source | You can answer | Shown read-only |
|---|---|---|
| Claude Code hooks | Permission prompts (reply to the held hook). Single-question, single-select questions, when the agent runs in a herdr pane acd can identify. | Multi-question and multi-select questions. A question whose dialog on screen does not match. |
| Codex hooks | Permission prompts and single-select questions, by one key through herdr. | The same shapes as above. No "Yes, always" for Codex. |
| herdr | Claude Code and Codex dialogs (one option key, after acd re-reads the screen). | Every other agent herdr detects: you see its state and, when blocked, a screen preview. |
| T3 Code | Approvals, single-select questions, and typed answers where the question allows custom text. Follow-ups to idle threads. | Multi-select and multi-question requests. |

Cards are whole or read-only. acd never offers a part of a request:

- A permission whose text is over the display limit (a detail cut at the
  display limit of 4000 characters, or a request over 40 KiB) has no options. The card says to
  answer in the terminal.
- "Yes, always" appears only when the whole rule it will save can be shown.
- A read-only card names where to answer: **Answer in T3** for T3 agents,
  **Answer in terminal** for the rest, **Answer in <producer>** for an
  external producer.
- If acd cannot prove which agent and screen an answer belongs to, it does
  not deliver it. The card says "Not ready yet. Enlarge the pane to answer
  here." or "The terminal shows a different dialog. Nothing was sent."

Answers through herdr are best effort: a terminal answer can land between
acd's screen check and its keystroke. acd never retries. The card then says
"Check the terminal" or "A stray keystroke may be in the input box".
Follow-ups go through herdr or T3. An agent acd sees only through hooks cannot
receive one.

A `Bash` permission card from the Claude or Codex hooks shows the command
with the directory it runs in.

When the daemon supplies both the environment and thread IDs, the Mac
card offers **Open in T3** (`O`). If the button is missing or your T3 app
isn't linked to that environment, open the T3 environment configured
by `t3.url` and find the thread by its title and worktree. The machine
name on the card identifies the daemon. T3 can run on another host.

When a background task needs you to sign in or take another action,
the card shows **Waiting on you** and the reason. It says **Continue in T3**
when the button is available. Otherwise, look for the thread by title.
If the title is missing or matches several threads, compare the waiting
task and any worktree path shown on the card. The Mac app sends a
notification. A wait alone offers no reply. An ordinary background task
stays in Working.

## herdr

Needs herdr 0.9.3 or newer (below 0.10). No setup. acd looks for
`$HERDR_SOCKET_PATH`, or `~/.config/herdr/herdr.sock`, plus the session
sockets under `~/.config/herdr/sessions/`, every 30 seconds. Add other
sockets in `config.toml`:

```toml
[herdr]
enabled = true
extra_sockets = ["/path/to/herdr.sock"]
```

On herdr 0.9.5 and later, follow-ups go to the agent's herdr name when it has
one, so herdr refuses one that would reach a replaced agent.

A socket that is not owned by you or can be changed by others is refused
(a warning in the daemon log). Source status, in `acd status`: `unconfigured`
with "no herdr socket found" when none exists; `degraded` with
`<socket>: <reason>` when one is down or incompatible.

## T3 Code

1. Issue a token and keep it private:

   ```sh
   (umask 077; t3 auth session issue --token-only --label acd \
     --scope orchestration:read --scope orchestration:operate \
     > ~/.config/acd/t3.token)
   ```

   `--token-only` matters: without it T3 prints a multi-line message, and
   acd reads that file as `t3.token is not a valid token`. The token expires
   after 30 days by default (`--ttl` changes that). `t3 auth session list`
   shows when it expires, without showing the token. acd re-reads the file
   on every connect, so a new token takes effect without a restart.

2. Set the server address in `~/.config/acd/config.toml`:

   ```toml
   [t3]
   url = "http://127.0.0.1:3773"
   ```

   Use the port your T3 server listens on. The URL is scheme, host and port.
   The host must be `localhost`, a loopback IP or a Tailscale IP, because the
   token travels over plain `ws://`. MagicDNS names are refused. When
   the host is loopback or this machine's own Tailscale or LAN address, acd sends the token only after it proves the T3 process
   holding that connection runs as your user (`/proc/net/tcp` on Linux,
   `lsof` on macOS); run T3 as the same user, or use its Tailscale address.
   `100.64.0.0/10` is also carrier-grade NAT space, so a Tailscale address
   over plain `ws://` is only as private as that network path.

3. Run `acd service install` again (or restart `acd run`). The daemon reads
   its config at start.

Source status messages and what to do:

| Message | Fix |
|---|---|
| `set t3.url in config.toml` | Add `[t3] url`. |
| `T3 token missing: save t3 auth session issue --token-only --scope orchestration:read --scope orchestration:operate output to <path> with mode 0600` | Create the token file (step 1). Without the two `--scope` flags T3 issues its full default set, terminal access included. |
| `t3.token must be mode 0600` | `chmod 600 ~/.config/acd/t3.token`. |
| `t3.token cannot be read`, `t3.token is not a valid token` | Re-issue the token. |
| `T3 rejected the token` | The token expired or was revoked. Issue a new one with both scopes (step 1). |
| `T3 does not speak orchestration protocol 2` | Update T3 or acd. |
| `cannot reach T3` | Start T3, check the URL and port. |
| `the T3 token expires in N days, on <date>; issue a new one before then` | A warning a week ahead, while T3 still works; the Mac panel shows it too. Issue a new token (step 1) and replace the file: the warning clears within seconds, and acd uses the new token on its next connect. Dates are UTC. |
| `the T3 token expired on <date>; issue a new one (...)` | Issue a new token (step 1). |
| `could not prove the T3 port belongs to this user; token not sent` | The daemon could not show that your own T3 holds the port, so it sent no token. Another user's process may hold it: stop it, or run T3 as your user. If T3 is yours and only slow to start, the next retry connects. |
| `N T3 items could not be read (see the debug log)` | Some items are skipped. Update acd. |

T3 message text never reaches the acd logs, only tags, lengths and hashes.
