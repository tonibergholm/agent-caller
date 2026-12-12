# Compatibility policy for 1.0

This is the proposed public surface for the first stable desktop release.
The [support table](support.md) describes what has actually shipped.
Until 1.0, upgrade the inbox and daemon together.

From 1.0, follow [Semantic Versioning](https://semver.org/). A change
that breaks an existing supported invocation, configuration or protocol
interaction requires a major release and migration instructions. A minor
release may add commands, optional settings or negotiated capabilities.
Patch releases fix bugs. No client should rely on a bug allowing an
answer that the [protocol](../crates/acd-protocol/PROTOCOL.md) forbids.

## Host interface

The [CLI](../crates/acd/src/main.rs) supports these invocations. Brackets
mean optional. A vertical bar separates alternatives.

| Purpose | Command |
|---|---|
| Initialize and run | `acd init [--force]`, `acd run` |
| Inspect and try | `acd status [--redacted]`, `acd demo` |
| Install a user service | `acd service install [--print] [--force]` |
| Pair a client | `acd pair [--host HOST]` |
| Replace client credentials or the TLS identity | `acd token rotate client`, `acd tls rotate` |
| Manage hooks | `acd hooks status`, `acd hooks install TARGET [--allow-tracked] [--allow-unknown-git]`, `acd hooks uninstall TARGET` |
| Replace the hook token | `acd token rotate hook [--revoke] [--force] [--allow-tracked] [--allow-unknown-git]` |

`TARGET` is `claude` or `codex`. Treat pairing output and the output of
`acd token rotate client` as secrets. Use `--revoke` only for hook tokens.
Client rotation already invalidates the old token. Pair again after
client or TLS rotation. Ordinary status output, logs, service files and
internal state files are not machine-readable APIs.

The [configuration table](../README.md#configuration) names the supported
keys in `config.toml`, including `hook_port` for legacy installs.
`ACD_CONFIG_DIR` overrides the default directory. Unknown keys can be
ignored by older daemons. Verify support before relying on a new setting.

## Pairing and replies

The [pairing parser](../crates/acd-protocol/src/pairing.rs) accepts
`acd://HOST:PORT?pin=sha256:PIN#TOKEN`. Use a DNS name, IPv4 address or
bracketed IPv6 address and a port from 1 through 65535. PIN is the
SHA-256 digest of the server's DER-encoded public key information (SPKI).
PIN and TOKEN each encode 32 bytes as unpadded URL-safe Base64. Never
include a real pairing line in an issue.

For `acd/1`, use the capabilities in the welcome message. Send an answer
only with `answer`, including the displayed revision exactly when
`answer.revision` is advertised. Echo the displayed incarnation on a
follow-up when present. Never retry a rejected answer by dropping a
binding. See the [mixed-version checks](research/2026-12-12-mixed-versions.md)
for the exact combinations exercised and the limits of that evidence.

The local producer interface remains experimental, even though `acd demo`
uses it. The desktop contract excludes push, private inbox IPC, agent
hook payloads, terminal layouts and unreleased platforms. Check each
integration against its own tested versions.
