# Contributing to Agent Caller

Start with a small example of the decision a user needs to make. Which
machine runs the agent? What can the source actually confirm? What should
the inbox do if that machine goes offline?

Follow the [code of conduct](CODE_OF_CONDUCT.md). For a possible security
problem, including an answer reaching the wrong request, use the
[private reporting channel](SECURITY.md#report-a-problem).

## First change with fixtures

From a clone on macOS or Linux, run the following with Rust 1.90 or later.
No live agent, API key, tailnet or app installation is needed.

```sh
cargo test -p acd-protocol --locked --test messages
```

Compare a [snapshot](crates/acd-protocol/examples/server/snapshot.json)
with the [message tests](crates/acd-protocol/tests/messages.rs) and
[wire contract](crates/acd-protocol/PROTOCOL.md). Add a synthetic case
for the behavior you want to change. For a bug, reproduce the failure
before the fix. Keep fixtures free of real commands, prompts, hostnames,
paths and credentials. Use invented values throughout.

For frontend work, use Node 24.15 or later in `app/`. Run `npm ci`,
`npm run check` and `npm test`. For a sample inbox run `npm run dev` and
open `/preview.html?scene=main` on the printed URL.

## Before opening a pull request

Use the checks for the areas you changed. Run commands from the repository
root as an ordinary user. Some tests depend on denied file access.

| Area | Checks |
|---|---|
| Rust workspace on macOS or Linux | `cargo test --workspace --locked` and `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Mac app, including the shared frontend | `cd app && npm ci && npm run verify` on macOS with Rust 1.92+, Node 24.15+ and Xcode. If working on Linux, record the native checks as pending CI. |
| Omarchy | `node --test clients/omarchy/tests/*.test.mjs` and `clients/omarchy/tests/run-qml.sh` with the [Qt packages used in CI](.github/workflows/ci.yml) |
| Android | `just android-test` and the [device guide](docs/android.md) |
| iOS | Follow the [Xcode and device instructions](apps/ios/README.md) |

Keep the diff focused. Avoid formatting the entire workspace. Check the
[project notes](CLAUDE.md) for test helpers and platform limits.
For changes to answers, cover stale requests, retries and terminal
fallback. Preserve request identity and revision checks. For wire changes,
update examples, schema and the compatibility guidance together.

Describe the user-visible change, steps to reproduce it, checks run and
checks skipped. Separate fixture results from real devices and providers.
The [live scenarios](tests/e2e/README.md) make paid model calls. Run them
only in an interactive session with a disposable project.

Before sharing output, remove pairing lines, tokens, private paths, names,
prompts and screenshots of real sessions. Plain `acd status` includes
private details. From a current source build, review `acd status --redacted`
before sharing it. Prefer a synthetic example over a log dump.
