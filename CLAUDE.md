# agent-caller

An open-source inbox for coding agents. A Rust daemon (`acd`) collects
permission requests and questions from Claude Code, Codex, herdr and T3
Code on local and remote machines. Clients answer them over the acd/1
protocol. The reference client is a Tauri menubar app for macOS.

## Layout

- `crates/acd-protocol`: acd/1 wire types, JSON schema, pairing strings.
- `crates/acd-core`: request engine, registry, server, TLS, idempotency.
- `crates/acd-adapters`: sources. `herdr/` (screen and keys), `t3/` (T3
  Code), `hooks/` (Claude Code and Codex hooks).
- `crates/acd-client`: client library used by the app and `acd-inbox`.
- `crates/acd-app-core`: app core shared by the Mac app and the iOS shell (inbox setup, pairing import, Keychain store, commands). No Tauri.
- `crates/acd-voice`: voice command rules (routing, safety, recording,
  HUD states). No platform code.
- `crates/acd-voice-client`: the voice controller that ties those rules to
  `acd-client`.
- `crates/acd-inbox`: the Omarchy `acd-inbox` service, socket protocol and
  installer. Linux only at runtime.
- `clients/omarchy/`: the Omarchy shell plugin (Quickshell QML) and its
  Node tests.
- `crates/acd-securefs`: owner-only file access.
- `crates/acd-relay`: the wake-up relay that turns a content-free wake into a
  phone push. `docs/push.md` covers the acd side.
- `crates/acd`: the `acd` binary: daemon, CLI, hook shim, service
  install, secrets and the hook token store.
- `app/`: Svelte frontend and `app/src-tauri` backend, with the Swift
  speech bridge in `app/src-tauri/swift`. It is excluded from the Cargo
  workspace.
- `apps/ios/`: iOS shell (`apps/ios/src-tauri`) for the foreground inbox over Tailscale. Own Cargo workspace, like `app/src-tauri`.
- `apps/android/`: Android shell (Rust + JNI + a Java activity, no Tauri) for the foreground inbox over Tailscale. Own Cargo workspace. See `docs/android.md`; its tests are `just android-test`, not part of the root workspace.
- `fuzz/`: cargo-fuzz targets for the parsers that read untrusted bytes (CI type-checks them but does not run them).
- `tests/fixtures/`: recorded herdr screens and other fixtures.
- `tests/redteam/`: Python reproducers for the red-team findings (not run in CI).
- `scripts/`: install, version check, release notes and `portability-check.sh`.
- `docs/`: start at `docs/README.md`. `docs/windows.md` is the Windows groundwork (type-checked only), `docs/release.md` the release steps.
- `SECURITY.md`: threat model and how to report.

## Docs

- Design and review decisions: `docs/superpowers/specs/2026-10-07-agent-inbox-design.md`
- Roadmap: `docs/superpowers/plans/2026-10-07-roadmap.md`
- Deferred items and known flakes: `docs/superpowers/plans/2026-10-07-p1-followups.md`
- Historical per-phase plans: `docs/superpowers/plans/` (do not replay their task lists)
- Live check records and research: `docs/research/`

Read the relevant spec section, current code and follow-ups before changing
an area. The protocol guide is the wire contract; phase plans and research
are historical evidence. Report discrepancies and explicitly document
intentional behavior changes; do not restore obsolete plan snippets.

## Commands

Rust workspace, from the repository root:

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D warnings
```

App, from `app/` (macOS only, because it builds the bundle):

```sh
npm ci && npm run verify
```

Plugin tests, from `clients/omarchy/`: `node --test tests/*.test.mjs`.
Swift bridge tests, from `app/src-tauri/swift/`: `swift test`.
`npm run verify` runs them with `--skip LiveTests`; the live tests need a
granted microphone and the speech model, so run them by hand. On a Mac,
Linux-only code builds and tests in Docker: run
`docker run --rm --platform linux/amd64 -v "$PWD":/w -w /w rust:1-bookworm`
with `libdbus-1-dev` and `pkg-config` installed (`apt-get`), then
`cargo test -p acd-inbox`. The `inbox-linux` recipe in the `justfile` only
builds the release binary.

CI runs the workspace tests and clippy on Ubuntu and macOS, and the app
on macOS. The CI `portability` job (`just portability-check`) type-checks the client
crates for Windows and Android; a unix-only call on their paths fails it.
The `android-apk` job runs the Android shell's tests and clippy, builds the
debug APK and starts it on an x86_64 emulator. The `tools` job type-checks `fuzz/`
and runs the `tools/loadtest` tests; both are outside the root workspace.
A workspace change is ready when both workspace commands pass.
A change under `app/` also needs `npm run verify`. On Linux, report that
check as pending for CI.

## Rules

- T3 message text never reaches logs. Log tags, lengths and hashes only.
- Fail closed. If the daemon cannot prove which agent and screen an
  answer belongs to, it does not deliver the answer.
- Secrets and tokens never go to stdout in tests. Capture the output in
  the test harness.
- Do not run `cargo fmt` on the workspace. The tree is not formatted
  yet, and a full format pass is its own change. Keep diffs to the lines
  you need.
- Hook endpoint tests use the `settle` and `hold_and_close` helpers in
  `crates/acd-adapters/tests/hooks_endpoint.rs`.
- CLI tests get ports from `free_port` in `crates/acd/tests/common/mod.rs`.
- Add a test for every behavior change. A test for a fix must fail
  without the fix.

## Platform limits

Service install uses launchd on macOS and systemd user units on Linux.
The Keychain and reference app (bundle, hotkey, notifications) are verified
only on macOS. A Linux session can verify the Linux daemon and service,
but cannot verify macOS integration. Live integration checks require
herdr, T3 Code, Tailscale and the actual target machines; report any
checks you could not run.

The tests below fail in sandboxes that ignore special file mode bits or
restrict `ps`, and pass outside them:

- `secrets::tests::repair_mode_clears_special_bits_and_reports_them`
- `init_repairs_a_setuid_secret_and_a_loose_t3_token`
- `hooks::claude_sessions::tests::the_system_check_recognises_this_process`

Tests that expect a permission error also fail when run as root. Check
`id -u` before you treat such a failure as a regression.
