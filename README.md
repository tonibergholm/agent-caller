# agent-caller

[![CI](https://github.com/tonibergholm/agent-caller/actions/workflows/ci.yml/badge.svg)](https://github.com/tonibergholm/agent-caller/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![CodeRabbit Pull Request Reviews](https://img.shields.io/coderabbit/prs/github/tonibergholm/agent-caller?utm_source=oss&utm_medium=github&utm_campaign=tonibergholm%2Fagent-caller&labelColor=171717&color=FF570A&link=https%3A%2F%2Fcoderabbit.ai&label=CodeRabbit+Reviews)

An inbox for coding agents. When Claude Code asks for a permission, Codex
waits on a question, or an agent in herdr or T3 Code finishes, the request
shows up in one place, on whichever machine the agent runs. You answer it
there, with a 2-second undo, without hunting for the terminal.

agent-caller has four parts:

- **`acd`**, a Rust daemon that runs on every machine with agents. It
  collects requests from Claude Code and Codex hooks, from herdr, and from
  T3 Code, and serves them over a documented WebSocket protocol, `acd/1`.
- **Agent Caller**, a macOS menu bar app built with Tauri. It connects to
  the local daemon and to remote daemons over Tailscale, and takes spoken
  commands.
- **The Omarchy inbox**, a bar icon and panel for the Omarchy shell on
  Linux, served by a small user service, `acd-inbox`.
- **Agent Caller for iOS**, a foreground inbox for remote machines over
  Tailscale. It is built from source and has no push notifications: see
  [iOS](#ios-foreground-only).

The Mac app is the reference client. Any other client can speak `acd/1` to
the same daemon. The protocol is in
[`crates/acd-protocol/PROTOCOL.md`](crates/acd-protocol/PROTOCOL.md).

> **Status: pre-release (0.11.0).** Each release is published on
> [GitHub Releases](https://github.com/tonibergholm/agent-caller/releases)
> as a pre-release. The macOS binaries are ad-hoc signed, and the Mac app is
> not notarized, so macOS asks you to confirm its first launch. The Linux
> binaries are unsigned. From 0.10.0, every release file carries a GitHub
> build attestation, which `scripts/install.sh` checks when `gh` is installed and
> signed in.
> Check the [support table and upgrade window](docs/support.md) before
> choosing a platform. You can also build from source.
> Expect breaking changes to the config and protocol before 1.0.

## Try it without a coding agent

For a sample inbox, run `cd app && npm ci && npm run dev` from the
repository root. Open `/preview.html?scene=main` on the URL Vite prints.
This preview uses sample data and never sends an answer to a daemon.

For a real round trip, install v0.11.0 or later from a
[release](#install-a-release) or [source](#install-the-daemon) and connect
an inbox. Run `acd demo` on the daemon host. No hooks or model calls are
needed.

In the **Agent Caller demo** card, choose **Green** within 60 seconds.
The terminal should print

```text
Demo received Green.
Receipt accepted by acd. No command was run.
```

After confirmation, the card stays in Done for 15 seconds so each inbox
can show its receipt. A timeout removes the unanswered card. If interrupted,
its lease expires automatically within 90 seconds of startup.

See [setup recipes](docs/guides/setup.md) for a single Mac, a remote Linux
host or the same repo on two machines. For help, share `acd status --redacted`
from the agent host. Plain `acd status` can include private requests and paths.

## Screenshots

The current Svelte UI, rendered with sample agents through the development
preview. These screenshots contain fixture data, not live sessions.

![Agent Caller inbox with local and remote approvals and a typed T3 question](docs/images/inbox.png)

![Agent Caller settings with machine pairing and visibility controls](docs/images/settings.png)

## What it does

- Answers permission prompts and single-question, single-select
  questions, including typed answers for T3 questions that allow custom
  text. Multi-question and multi-select requests are shown read-only.
- Filters the inbox by machine and optionally shows idle agents, T3
  subagent threads and agents known only through hooks.
- Sends free-text follow-ups to idle or finished agents.
- Shows the agent's directory on Mac and Omarchy request cards when
  supplied, so you can tell worktrees apart without hovering. On Mac,
  a separate `cwd` beside a command identifies where that command runs
  when the source provides matching evidence.
- Offers "Yes, always" for Claude `Bash` permissions, showing the exact
  rule it will save.
- Says whether an answer landed: "Sent. Waiting for the agent to confirm.",
  then "Answer confirmed", "Answered from another inbox", "Answered.
  Inbox unknown." or "Not confirmed. Check the terminal."
- For T3 threads, the Mac card offers **Open in T3** (`O`) when a link
  is available. If a background task needs a sign-in, the Mac app
  notifies you and the card says why and where to continue.
  `acd status` and the Mac panel warn a week before the T3
  token expires.
- Shows any other agent that herdr detects, with its state and a screen
  preview when it is blocked. These agents are read-only.
- Reaches remote machines over Tailscale, with a pinned TLS certificate
  per machine.
- On the Mac, takes spoken commands: hold a key and say "approve",
  "deny" or "yes always". See [Voice](#voice-macos).
- On Omarchy, shows the same inbox in the shell bar. See
  [Omarchy](#install-the-inbox-on-omarchy).

| Source | Agents | How acd answers |
|---|---|---|
| Claude Code hooks | Claude Code | Permissions: replies to the held `PermissionRequest` hook. Questions: one key through herdr. |
| Codex hooks | Codex | One key through herdr |
| herdr | Claude Code, Codex, others read-only | One option key, after checking the dialog on screen |
| T3 Code | T3 threads | T3 RPC commands |
| [Local producer API](crates/acd-protocol/PROTOCOL.md#8-producer-api-external-source) | Local programs such as [acd demo](crates/acd/src/demo.rs) | The producer fetches the answer and acknowledges the outcome |

Answering through herdr needs the agent to run in a herdr pane that acd
can identify. When it cannot, the request is shown read-only and you
answer in the terminal. Follow-ups go through herdr or T3, so an agent
that acd sees only through hooks cannot receive one.

## How it stays safe

The daemon sits between you and agents that can run commands, so a few
rules are fixed:

- **Fail open.** If acd is down, slow or undecided, the agent's own
  terminal dialog still works. acd never makes an agent hang.
- **Fail closed on delivery.** If acd cannot prove which agent and which
  dialog an answer belongs to, it does not deliver it. Before it sends a
  key through herdr, it re-reads the screen and compares a fingerprint of
  the dialog.
- **Bounded input paths.** Terminal delivery sends one option key for a
  matching dialog, or a follow-up that herdr accepts only when the agent
  is not blocked. Typed question answers go through T3 RPC only, when
  the request explicitly supports them.
- **First answer wins.** For hook and T3 answers, the agent accepts
  exactly one answer and the late one gets "Answered elsewhere". Key
  answers through herdr are best effort: a terminal answer can land
  between acd's screen check and its keystroke. acd never retries. It
  reports who answered when the screen shows it, and "uncertain"
  otherwise.
- **Narrow network exposure.** acd listens only on loopback and on its
  own Tailscale addresses. TCP connections use TLS 1.3 with a pinned
  certificate. Tokens are 32 random bytes in owner-only files and never
  reach the logs.

Known limit: Claude HTTP hooks from installs before 0.10.0 cannot
authenticate the daemon, so another local user who binds the hook port
while acd is stopped could answer a Claude permission. `acd hooks install
claude` replaces them with the socket hook, which checks the socket's
owner, and `acd status` warns while any remain. v1 targets a personal,
trusted machine. See spec §9, "Hook endpoint trust", for details.

## Requirements

- Rust 1.90 or newer for the daemon. The macOS and iOS apps require Rust 1.92 or newer.
- macOS or Linux for the daemon. Service install uses launchd on macOS and
  a systemd user unit on Linux.
- macOS 13 or newer and Node.js 24.15 or newer for the app. CI builds
  with Node 24. Voice needs macOS 26 (on-device speech recognition).
- Omarchy 4 on x86_64 Linux for the Omarchy inbox. Docker builds it from
  a Mac.
- [Tailscale](https://tailscale.com) for remote machines.
- Optional sources: [herdr](https://github.com/herdrdev/herdr)
  0.9.3 or newer (below 0.10), and T3 Code.

## Install a release

Each pre-release ships `acd` for macOS (Apple silicon and Intel) and for
Linux (x86_64 and arm64). The Linux archives also contain `acd-inbox`.
The Mac app is a `.dmg` for Apple silicon. `scripts/install.sh` downloads
the archive for your machine, checks its SHA-256 against `SHA256SUMS`, checks
its build attestation with `gh attestation verify` when `gh` is installed, and
installs the binaries into `~/.local/bin`:

```sh
curl -fsSLO https://raw.githubusercontent.com/tonibergholm/agent-caller/v0.11.0/scripts/install.sh
sh install.sh --tag v0.11.0
```

Open the `.dmg` and drag the app to Applications. Because the app is not
notarized, follow the first-launch steps in [docs/release.md](docs/release.md).
The iOS app is not in the release files. Build it from source and install it
with a free personal team: see [apps/ios/README.md](apps/ios/README.md). It
shows requests while the app is open and has no push notifications.

The sections below build from source.

## Install the daemon

On each machine that runs agents:

```sh
git clone https://github.com/tonibergholm/agent-caller.git
cd agent-caller
cargo install --path crates/acd --locked

acd init                # config, tokens, TLS key in ~/.config/acd/
acd service install     # start at login (launchd or systemd --user)
acd status              # sources, agents and open requests
```

Use `acd run` instead of `acd service install` to run it in the
foreground. `acd service install --print` shows the service file without
writing it. The daemon reads its config at startup. After you edit it,
run `acd service install` again to restart the service.

### Connect the sources

**Claude Code and Codex.** Install the hooks once per machine:

```sh
acd hooks install claude
acd hooks install codex
acd hooks status
```

Start new agent sessions afterwards. Running Claude sessions keep the
hook config they started with. On a machine that had Claude hooks before
0.10.0, run `acd hooks install claude` again: it replaces the old HTTP
hook entries, which held the hook token, with the socket hook. `acd status`
warns while any remain. `acd hooks uninstall claude` and
`acd hooks uninstall codex` remove the entries acd manages and leaves your other hooks alone. Codex may ask
you to review the hooks the first time it runs them.

**herdr.** No setup. acd checks `$HERDR_SOCKET_PATH`, or
`~/.config/herdr/herdr.sock` when that is unset, plus the session
sockets under `~/.config/herdr/sessions/`, every 30 seconds. Add other
sockets with `herdr.extra_sockets` in the config.

**T3 Code.** Issue a token and set the server URL:

```sh
(umask 077; t3 auth session issue --token-only --label acd \
  --scope orchestration:read --scope orchestration:operate \
  > ~/.config/acd/t3.token)
```

Then set the T3 server address in `~/.config/acd/config.toml`:

```toml
[t3]
url = "http://127.0.0.1:3773"
```

Use the port your T3 server listens on. The URL is scheme, host and port only. The host must be `localhost`, a
loopback IP or a Tailscale IP, because the token travels over plain
`ws://`. MagicDNS names are refused here.

## Install the app (macOS)

From the repository root, with [`just`](https://github.com/casey/just) installed:

```sh
just app-install
```

This builds the app, replaces `/Applications/Agent Caller.app` and opens
it. It lives in the menu bar and adds the local machine on its own.
The build uses ad-hoc signing by default. Set `APPLE_SIGNING_IDENTITY` to
your stable signing identity before running the command to keep Keychain
and privacy grants across rebuilds. Ad-hoc rebuilds can prompt for
Keychain access again.

To build without installing, run `npm ci` and
`npm run tauri build -- --bundles app` from `app/`; the bundle is in
`app/src-tauri/target/release/bundle/macos/`.

To add a remote machine, run this on that machine and copy the line it
prints:

```sh
acd pair --host <machine>.<tailnet>.ts.net
```

Then click **Add from clipboard** in the app's settings. Verify the host
and certificate pin, then click **Add machine** before changing the clipboard.
The line carries the client token and the certificate pin. The
app stores remote credentials in the Keychain; the local connection uses
`acd.sock` and reads the local token from the daemon config directory.
After `acd tls rotate`, pair remote machines again. On a remote Mac,
allow incoming connections for `acd` if the macOS firewall prompts.

### Using the app

The menu bar icon shows the most urgent state (amber: needs you, blue:
working, green: done) and how many agents need you. Press
**Control+Option+Space** for the panel. Focus stays in the app you were
using.

| Key | Action |
|---|---|
| `J` / `K`, arrow down / up | Move between cards |
| `1`–`9` | Pick an option and start the countdown |
| `T` | Focus the typed answer field for a T3 question |
| `R` | Reply to an idle or finished agent |
| `E` | Mark the agent seen |
| `Enter` | Send the reply or typed answer (in its text field) |
| `Esc` | Undo during the countdown, or close the panel |

The app waits 2 seconds before it sends an answer or reply. Press `Esc`
or click the countdown button to cancel. `Shift+Enter` adds a line in a
text field. Drag the panel header to move it and its edges to resize it;
the app remembers its position and size.

Settings lets you change the hotkey and show idle agents, subagent threads
and hook-only agents (all off by default). Hook-only agents still appear
when they have a pending request, are waiting on you or have a temporary
delivery notice. Hidden subagent
threads are excluded from counts, the tray badge and notifications.

Notifications appear for new requests while the panel is closed. The app
asks macOS for notification permission at launch and Settings shows the
state. If macOS does not show them, enable Agent Caller in System Settings →
Notifications. This has not been checked on a bundled build yet.

### Voice (macOS)

Voice is off by default. Turn on **Voice control** in the app's settings;
the app then asks for Microphone, Speech Recognition and Input Monitoring
(the last one only for the hold key).

- Hold **Right Option** and speak, then release. Or press
  **Control+Option+V** to start and again to stop. Both can be changed in
  settings. Esc cancels a recording while the inbox or the voice HUD has
  focus; otherwise just release the key (a very short recording is
  ignored).
- Say "approve", "deny", "yes always", "option 2", "cancel", "next" or
  "previous": these work without a model.
- Say anything else in your own words, such as "tell the minos Claude to run
  the tests", "read me the build request", "what's waiting on studio" or
  "show the docs agent". An on-device Apple model (Apple Intelligence, macOS 26
  or later) turns it into one step; nothing leaves the Mac. Anything it asks
  to send or to answer is always confirmed on the HUD first. Reading,
  summaries and selecting a card run at once and change nothing. The request,
  target and option are checked by the app, not the model. Expect about two
  seconds, and up to four for the first phrase after a pause. If Apple Intelligence is off
  or not ready, Settings and the HUD say why and the phrases above still work.
- Replies you ask for are spoken ("read it", "what's blocked"): the text is
  built from templates, never taken from a model. Stop it with the HUD's Stop
  button or Esc; pressing the hold key, locking the screen, turning voice off
  and quitting also stop it. In Settings you can choose the voice and the
  speed, and turn on **spoken alerts**: one short alert per new request that
  needs you, at most one every 5 seconds, never while you are talking or the
  screen is locked, and nothing for requests that were already waiting.
- Speech is recognised on the Mac. Only English is supported. A recording
  stops at 60 seconds, and one under 0.3 seconds or without speech is
  ignored.
- A spoken answer goes through the same path as a typed one: the HUD shows
  what it understood, some answers (for example "yes always") are
  confirmed first, and the 2-second undo applies. Pressing the key again
  cancels a running countdown. Locking the screen or sleeping stops the
  microphone.

If the hold key does nothing, check System Settings → Privacy & Security
→ Input Monitoring. The toggle shortcut does not need it.

## Install the inbox on Omarchy

From a Mac with Docker, on the repository root:

```sh
just inbox-install you@omarchy
```

This builds `acd-inbox`, copies it to `~/.local/bin`, installs and starts
the user service, and installs the shell plugin. It never restarts the
shell: run `omarchy-restart-shell` once so the bar icon appears. To
install on the machine itself, run `acd-inbox install` there.
`acd-inbox status` shows the service, the socket, the keyring and the
plugin. `acd-inbox uninstall` removes the service and the plugin. It removes the
binary only when it also found the unit it installed. It leaves a keybinding
you added and prints how to remove it.

The bar icon opens the panel, which shows the same cards and has the same
2-second undo as the Mac app. It reads the local `acd` and any remote machines you
pair in its settings. Remote tokens go to the Secret Service keyring.
New requests raise a desktop notification while the panel is closed.

To open it with a key, add this line to `~/.config/hypr/bindings.lua`
yourself (the installer prints it and only adds it when you say yes):

```lua
o.bind("SUPER + ALT + A", "Agent inbox", "omarchy-shell tonibergholm.agentcaller toggle")
```

## iOS (foreground only)

The iOS app is a Tauri shell around the same client library and Svelte UI.
It reaches remote machines over Tailscale (pair with the same pairing line)
and shows requests only while the app is open. The local machine is never
offered. There is no push notification, no relay, no background refresh, and
no panel, hotkey or voice. It is not in the release files: build it from
source and install it with a free personal team, which expires the install
after 7 days and allows 3 devices. TestFlight distribution and push wait for
the signed-release step. A debug build was checked on one iPhone on
2026-10-13 (pairing, answering, relaunch); a release build was not.
See [apps/ios/README.md](apps/ios/README.md).

## Configuration

`~/.config/acd/config.toml`. Set `ACD_CONFIG_DIR` to use another
directory.

| Key | Meaning | Default |
|---|---|---|
| `machine_name` | Name shown in the app | host name |
| `port` | `acd/1` WebSocket port | 47800 |
| `listen` | Addresses to bind: loopback and the machine's own Tailscale addresses only | `["loopback", "tailscale"]` |
| `hook_port` | Listener on `127.0.0.1` for the Claude HTTP hooks of installs before 0.10.0, kept for sessions that still use them. Do not change it after installing hooks. | random in a config created by `acd init`, 47801 when the key is absent |
| `allowed_origins` | Browser origins allowed to connect | none |
| `claude.permission_hold` | Seconds to hold a Claude permission hook | 3600 |
| `ignored_entrypoints` | Claude entry points to ignore | `["sdk-ts"]` |
| `herdr.enabled`, `herdr.extra_sockets` | herdr source | enabled |
| `t3.enabled`, `t3.url` | T3 source. Needs `t3.url` and `t3.token`. | enabled, no URL |

Other commands:

- `acd token rotate client` replaces the client token. Pair the apps again.
- `acd token rotate hook` replaces the hook token. Running Claude
  sessions keep working with the old one until it is retired.
  Add `--revoke` to drop the old one at once (after a leak); sessions
  still using it lose acd until restarted.
- `acd tls rotate` replaces the TLS certificate.

## Repository layout

| Path | Contents |
|---|---|
| `crates/acd-protocol` | `acd/1` wire types, JSON schema, pairing strings, `PROTOCOL.md` |
| `crates/acd-core` | Request engine, agent registry, server, TLS, idempotency |
| `crates/acd-adapters` | Sources: `hooks/` (Claude Code, Codex), `herdr/`, `t3/` |
| `crates/acd-client` | Client library used by the clients |
| `crates/acd-app-core` | App core shared by the Mac app and the iOS shell: inbox setup, pairing import, Keychain store, commands |
| `crates/acd-voice` | Voice command rules: routing, safety, recording, HUD states |
| `crates/acd-voice-client` | Voice controller that connects those rules to the inbox |
| `crates/acd-inbox` | The Omarchy `acd-inbox` service and installer |
| `crates/acd-securefs` | Owner-only file access |
| `crates/acd` | The `acd` binary: daemon, CLI, hook shim, service install |
| `crates/acd-relay` | Wake-up relay for phone pushes ([docs/push.md](docs/push.md)) |
| `app/` | Svelte frontend and Tauri backend (`app/src-tauri`), including the Swift speech bridge |
| `apps/ios/` | iOS shell (foreground inbox), its own Cargo workspace |
| `apps/android/` | Android shell (foreground inbox, Rust + JNI + a Java activity), its own Cargo workspace ([docs/android.md](docs/android.md)) |
| `clients/omarchy/` | Omarchy shell plugin (Quickshell QML) |
| `tests/` | Recorded fixtures, the live end-to-end harness and the red-team reproducers |
| `scripts/` | Install, version check, release notes and the Windows/Android type-check |
| `fuzz/` | cargo-fuzz targets for the parsers that read untrusted bytes |
| `docs/` | User guides, design spec, plans, research and live check records: start at [docs/README.md](docs/README.md) |

The design spec,
[`docs/superpowers/specs/2026-10-07-agent-inbox-design.md`](docs/superpowers/specs/2026-10-07-agent-inbox-design.md),
records the design and review decisions. For shipped behavior, check the
implementation and the [protocol guide](crates/acd-protocol/PROTOCOL.md);
historical plans are not instructions to reimplement completed phases.
Known gaps and deferred work are in
[`docs/superpowers/plans/2026-10-07-p1-followups.md`](docs/superpowers/plans/2026-10-07-p1-followups.md).

## Development

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings

cd app && npm ci && npm run verify   # macOS only
```

CI runs the workspace on Ubuntu and macOS, the Windows and Android
type-check (`just portability-check`) on Ubuntu, the Android shell's tests
with a debug APK started on an emulator (`android-apk`), a type-check of the
fuzz targets and the load tester's tests (`tools`), and the app on macOS.

To preview the UI with sample data, run `npm ci` and `npm run dev` in
`app/`, then open `/preview.html?scene=main` or
`/preview.html?scene=settings` on the URL Vite prints. This development
preview is excluded from the production build. See
[the screenshot guide](docs/images/README.md) for capture instructions.

`just e2e` runs real Claude Code, Codex and T3 agents against a scratch
daemon under `/tmp/ace2e`. It makes model calls, so run it only from an
interactive session. Read [`tests/e2e/README.md`](tests/e2e/README.md)
first.

See [Contributing](CONTRIBUTING.md) for a first change using fixtures,
platform checks and how to share a safe reproduction. Follow the
[code of conduct](CODE_OF_CONDUCT.md) and
[report security problems privately](SECURITY.md#report-a-problem).

## Not in v1

Voice on Linux and Windows, push notifications (the iOS client
is foreground only), a self-hosted relay, starting new agents, transcript
browsing, multi-select answers, a released Android app, and a Windows desktop
client. The Android shell in `apps/android` is absent from the release files.
Its debug APK [answered a demo request over Tailscale](docs/android.md#oneplus-pad-go-check)
on an Android 14 tablet. The
client crates are type-checked for Windows, nothing more; see
[docs/windows.md](docs/windows.md). The protocol advertises
`capabilities` so these can arrive without breaking clients.

## License

[MIT](LICENSE)
