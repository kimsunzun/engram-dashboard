# ADR-0437: Chat mode runs every agent harness over ACP v1 through our own bridge; per-harness overrides only fill what the base cannot do

- Status: Accepted (2026-12-03 after the Windows spike `docs/process/S52-agent-harness-plugins/spike-2026-12-02.md` — user: 「어쨋든 진행하면 되긴하는데」; proposed 2026-12-02, basis: user leaning 「ACP로 바꾸는건 거의 확정」 in the 2026-12-01/02 design conversation · deep report `docs/research/acp-chat-backend-unification-2026-12-01.md` with a Codex cross-family review, FIX applied ) · partly replaced by ADR-0449 (terms check before shipping)
- Related: ADR-0436 (agent harnesses as plugin modules) · ADR-0044 / ADR-0045 (stream-json chat channel and typed OutputEvent) · ADR-0187 / ADR-0189 (codex app-server channel) · ADR-0194 (terminal vs JSON axis) · ADR-0231 (mid-turn input queue) · `docs/tracking.md` T-134 · `docs/process/S52-agent-harness-plugins/` · Amended by ADR-0449 (terms check before shipping)

## Context
Chat mode today talks to each vendor in its own format: a claude stream-json decoder with stdin envelopes and an MCP-config file writer, and a codex app-server transport (~3,900 non-test lines) with its own decoder and protocol. Every vendor format change is ours to chase. The Agent Client Protocol (ACP) now has community adapters for both under the `agentclientprotocol` org (claude-agent-acp, codex-acp), released weekly, and they cover what our chat mode relies on: MCP over HTTP (our mail), system-prompt append (our priming), session load/resume, cancel, prompt queueing, image input (report, from source at release tags — not run end to end by us). The user's main criterion is low long-term maintenance: 「나중에 지나면 신경 안쓰게 될테니 다른 라이브러리 의존이 중요함」.

## Decision
1. **Chat mode runs every agent harness over ACP.** Claude Code and Codex go through the community adapters, pinned to a version and upgraded on purpose; harnesses that speak ACP natively are used as they are.
2. **Our own bridge wraps ACP** (user: 「ACP는 브릿지로 감싸는게 좋으려나?」 — yes). It maps ACP sessions onto our neutral spine (manager, session-id latch, OutputCore, daemon fanout, renderers), which stays.
3. **Per-harness overrides only fill what the base cannot do** (「오버라이드 하는건 말그대로 안되는것들에 대해서임」), including usage. Base behaviour, such as the claude adapter's 30 s cancel floor, is not changed.
4. **ACP v1, not v2** (Claude decided). Our own `_engram/*` `_meta` keys only when a need appears.
5. **Terminal mode keeps its features** for claude and codex (PTY path unchanged), and gets a plain "run a terminal program" entry (「터미널 실행 입구는 당연히 있어야지」) — the Shell backend exists but has no UI or LLM entry today.

## Rejected alternatives
- **Hybrid: keep our direct claude/codex translators, ACP only for other harnesses** (report candidate B; Claude's recommendation in the conversation) — we keep two vendor translators that break silently on vendor format changes. Rejected directly by the user (「ACP로 바꾸는건 거의 확정」, reason quoted in Context). The report's reviewer ranked B as better evidenced for shipping on Windows today; the user chose A for maintenance.
- **Running the adapters through unpinned `npx`** — version drift and a first-run network fetch; no surveyed peer does it for claude/codex (report F5, review).
- **Forking the adapters to change their behaviour** — contradicts the low-maintenance criterion and decision 3.
- **Depending on ACP v2 now** — Preview since 2026-11-20 and not frozen; the spec suggests clients keep v2 opt-in (migration.mdx:20, documents).
- **Depending on the ACP client `fs/*` / `terminal/*` APIs** — removed in v2 (documents).

## Rationale
- Peer precedent: emdash (production, Apache-2.0) runs claude and codex chat through the same two adapters with a generic ACP runtime plus a small per-agent hook object; Zed installs claude/codex only from the ACP Registry (report F5, from source).
- Our side shrinks: one ACP client replaces the claude stream-json decoder, stdin envelopes, MCP-config writer and transcript reader, and the codex app-server transport, decoder and protocol (report F7, from today's code).
- Known gaps (report F2, re-checked after review): codex live rate limits are not surfaced (codex-acp issue #227 — our 5h/weekly probes are separate processes and stay); per-turn token split comes outside the v1 schema and we map it; mid-turn steering is a vendor extension; some permission requests still arrive under bypass.

## Consequences / invariants
- The Windows spike (2026-12-02) passed on runtime, MCP http + bearer, permissions under full access, terminal ↔ chat resume and token usage. Gaps the host fills (spike record): claude drops ACP-given MCP servers when user settings carry `allowedMcpServers: []` (pass `settingSources`); claude keeps the first systemPrompt on load/resume; claude merges a mid-turn prompt into the running turn (hold input in our queue until turn end); a cancelled codex turn leaves its shell child alive (keep the leftover-process cleaner); codex gives no live rate limits (keep the probes).
- Before shipping: a terms check on redistributing the Claude CLI and offering Claude.ai login through the app (not a legal conclusion here); a choice on where the MCP bearer token sits if `CLAUDE_CODE_EXECUTABLE` is used (it lands on the CLI command line).
- When accepted, the chat-channel ADRs for claude stream-json and the codex app-server (ADR-0044, ADR-0045, ADR-0187, ADR-0189 and their amendments) get superseded or amended in the same step — not before.
- The PTY path and ADR-0194's terminal/JSON axis are untouched.
