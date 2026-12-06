# ADR-0002: Output seam = OutputEvent (no terminal assumption)

- Status: Accepted (S10 backend abstraction)
- Related: CLAUDE.md 「백엔드 확장」 · `types.rs::OutputEvent` · `Capabilities.output`

## Context
What should the output of multiple backends (claude/codex console + API) be modeled as? A console produces terminal bytes, but an API produces structured text/usage/tool calls.

## Decision
`OutputEvent` is an **extensible enum** — terminal bytes are just one variant, and the API uses `TextDelta`/`Usage`/`ToolCall` and so on. The kind of output is distinguished by `capabilities.output` (terminal_bytes/markdown/tool_events/usage), and the slot picks the renderer that fits it (terminal = xterm / API = structured/markdown view).

## Rejected alternatives
- **"Attach the API to a virtual terminal too and use the same byte stream"** — the assumption before S10. **Withdrawn.** An API may not be a terminal, so forcing bytes cannot express structured output (usage/tool call).

## Rationale
The premise is a long-term multi-backend design (§0 low risk, long term → lay it down in advance). If the seam is tied to the terminal, introducing an API model means a full redesign.

## Consequences / invariants
- **Output does not assume its kind (forcing a terminal is forbidden).**
- The body of the API variants (TextDelta/Usage etc.) is filled in when an API model appears (for now, only the enum slot).
