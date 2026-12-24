# ADR-0449: No Claude terms gate before shipping; chat mode uses the user's own installed Claude CLI

- Status: Accepted (2026-12-04, basis: user 「야 우리같은 앱이 얼마나 많은데 그런 실없는 소리를」 when asked who confirms the terms question before release)
- Related: Amends ADR-0437 (terms check before shipping) · `docs/process/S52-agent-harness-plugins/spike-2026-12-02.md` (Terms) · `docs/process/S52-agent-harness-plugins/trd.md`

## Context
ADR-0437 (chat mode over ACP) listed, before shipping, a check of the Claude terms on redistributing the Claude CLI and on offering Claude.ai sign-in through the app, and the S52 TRD kept it as an open "terms gate" (who confirms). The spike text: Claude Code may be run by other products if the binary is unmodified and each end user signs in with their own account; the Agent SDK overview does not allow third parties to offer claude.ai login without approval; whether an SDK-based adapter running against the user's own signed-in CLI counts is not stated.

## Decision
1. No terms gate before shipping S52's chat mode. The question is closed.
2. Chat mode keeps using the Claude CLI the user installed and signed in to; we do not ship the CLI binary (the adapter's standalone archives that contain it are not bundled).

## Rejected alternatives
- A release checklist item where the user confirms the terms (Claude's proposal) — many apps of this kind ship the same shape, e.g. Zed runs Claude Code through the ACP adapter with the user's own sign-in (rejected directly by the user).

## Rationale
Peers ship it; the remaining distinct risk (redistributing the CLI binary) is avoided by Decision 2. Not a legal conclusion.

## Consequences / invariants
- S52.5 (chat) points the adapter at the installed CLI; packaging must not add the Claude executable.
- The MCP bearer placement question of ADR-0437 (`CLAUDE_CODE_EXECUTABLE` puts it on the CLI command line) stays open for S52.5.
