# Agent interoperability across machines

2026-12-12. First-party documentation review only. All four sources were
reachable. No live sessions were exercised.

[Agent Caller](../../README.md) combines requests from several tools and
machines in one inbox. Each machine runs `acd`. Its [acd/1 protocol](../../crates/acd-protocol/PROTOCOL.md)
separates delivery of an answer from confirmation that it took effect.

## What each interface exposes

- [Claude Code Remote Control](https://code.claude.com/docs/en/remote-control.md)
  syncs a conversation across the terminal, browser and phone. Execution
  stays on the host. Anthropic routes messages over outbound HTTPS and
  stores the transcript. The guide documents a Claude client workflow
  and gives no third-party API for listing pending approvals.
- [Codex App Server](https://developers.openai.com/codex/app-server.md)
  lets a remote CLI drive a server on another machine. A client on the
  JSON-RPC connection receives command and file approvals and user input
  requests. The default transport is stdio. OpenAI marks TCP WebSocket
  transport experimental and unsupported. A thread listing alone does
  not establish access to prompts in an independently running CLI.
- [Codex hooks](https://developers.openai.com/codex/hooks.md#permissionrequest)
  support allow, deny and deferral **before** the ordinary prompt. Another
  hook's denial takes precedence. [Agent Caller's shim](../guides/hooks-claude-code-and-codex.md)
  budgets 800 ms for this event. Waiting there for a human could delay
  terminal fallback. A hook response alone also cannot prove the final
  outcome. Keep the existing path until a versioned live test proves both.
- [OpenCode Server](https://opencode.ai/docs/server/) exposes experimental
  HTTP routes to list pending permissions by location
  (`GET /api/permission/request`) and reply by session and request
  (`POST /api/session/{sessionID}/permission/{requestID}/reply`).
  Pending forms have a separate list at `GET /api/form`.
- [Agent Client Protocol tool calls](https://agentclientprotocol.com/protocol/tool-calls.md)
  let an agent ask its connected client for permission through
  `session/request_permission`. The client returns a supplied option ID
  or a cancelled outcome. This exchange assumes an existing session
  and provides no machine discovery.

## Implications for Agent Caller

1. Keep Claude hooks as the inbox source. Offer Remote Control as a way
   to resume the full conversation without copying transcripts into cards.
2. Try OpenCode permissions first. A local adapter can rebuild pending
   cards after reconnect from the location list. Check the installed
   server supports both routes before enabling answers.
3. Use Codex RPC only where the adapter participates in the session.
   Close the card on `serverRequest/resolved`. Codex also sends that
   event on interruption, so it alone cannot confirm an inbox answer.
4. For an ACP client integration, preserve each option ID and its scope.
   If the turn is cancelled during the undo window, discard the queued
   answer and return `cancelled` as ACP requires.
