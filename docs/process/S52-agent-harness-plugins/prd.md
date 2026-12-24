# S52 PRD — agent harnesses as plugin modules, chat mode on ACP

- Status: approved 2026-12-03 (user: 「쭉 진행하면 될것같은데」, D1–D4 below as recommended) · canon ADR-0436 (plugin modules), ADR-0437 (chat over ACP v1) · tracking T-134 · spike `spike-2026-12-02.md`

## 1. What · why

Engram runs Claude Code and Codex as compiled-in backends. Each vendor format (claude stream-json, codex app-server) is ours to chase, and adding Gemini, OpenCode or an API harness means editing Engram's source. The user wants harnesses others can add and low long-term maintenance (「나중에 지나면 신경 안쓰게 될테니 다른 라이브러리 의존이 중요함」).

This topic turns every agent harness into a plugin module the daemon finds by a folder scan (ADR-0436), and moves chat mode for all harnesses onto ACP v1 through community adapters and our own bridge (ADR-0437). Terminal mode stays as it is.

## 2. Scope / non-goals

In scope:
- The interface crate `agent-harness-api`, the WASM runtime and module loader in the daemon, the harness registry.
- The built-in module `builtin-agent-harnesses` (claude-code + codex) — today's per-backend knowledge moves there.
- The ACP bridge for chat mode; removal of the claude stream-json chat path and the codex app-server chat path.
- The profile change from `AgentCommand::{Claude, Codex, Shell}` to a harness id (no migration — see R10).
- A plain "run a terminal program" entry (UI + LLM command).
- Distribution of the adapters and their runtime (decision D1).

Non-goals (later steps, user 2026-12-02): module activation UI, plugin permission limits, command/event extension, frontend and shell plugin parts, ACP v2, a plugin store, shipping harnesses beyond the two built-ins (a manifest-only module must work, shown with a test module).

## 3. Requirements

- **R1** The concept is called agent harness everywhere — 「에이전트 하네스」 in UI and docs, `AgentHarness` in code (replaces `AgentBackend`).
- **R2** A new crate `agent-harness-api` holds the harness trait, its types and the versioned WIT world; it builds for the host and for `wasm32-wasip2`.
- **R3** At start the daemon scans the built-in plugin folder and the user plugin folder (D4), reads each manifest, loads the optional WASM component, and registers the harnesses it declares. A broken module is skipped with an error the user and the LLM can see; the daemon keeps running.
- **R4** A plugin can never take the daemon down: memory cap, execution time bound, a trapped instance is replaced (spike W3).
- **R5** No harness id is written in the daemon or the manager; claude-code and codex arrive only through the built-in module.
- **R6** Chat mode runs every harness over ACP v1 through our bridge: claude via claude-agent-acp, codex via codex-acp, a native ACP agent as is.
- **R7** Chat keeps what users have today: mail (MCP over HTTP with the bearer), priming, resume (including terminal ↔ chat on the same session), cancel, per-turn token usage, the 5h/weekly usage display, one turn per queued input, full-access permissions by default. Gaps the spike found are filled by the host or the harness module, not by the user (ADR-0437 Consequences).
- **R8** Terminal mode for claude and codex behaves as today.
- **R9** A plain terminal program can be started in a slot (program, arguments, working folder) from the UI and from an LLM command.
- **R10** ~~Existing agents in `agents.json` load after the update~~ — corrected 2026-12-03 by the TRD survey: v0.4.0's `agents.json` is already dropped (ADR-0314 decision 5) and the current `agent-profiles.json` is unreleased, so no migration (ADR-0398).
- **R11** ~~The usage display lists the harnesses that report usage~~; what claude and codex show stays the same. — amended 2026-12-17 (user decision): S52 keeps the claude and codex usage display as before (AC5); listing the harnesses that report usage is deferred to tracking T-263 (`docs/tracking.md`), "when API-billed or Gemini harnesses are added".
- **R12** LLM control: list harnesses and module errors, and start agents by harness id, through the existing bus (no second surface).

## 4. Acceptance criteria

- **AC1** On Windows, a new claude chat agent answers; a second agent receives mail from it through `engram` mail.
- **AC2** The same for a codex chat agent.
- **AC3** A chat agent restarted (and the app restarted) continues its conversation; a session started in terminal mode opens in chat mode and the reverse.
- **AC4** Cancelling a running turn stops it within a few seconds and leaves no child process of that turn running (claude and codex).
- **AC5** Per-turn tokens and the 5h/weekly usage show as before for both.
- **AC6** Input sent during a running turn is answered as its own turn (claude and codex).
- **AC7** A test plugin module copied into the user plugin folder shows up in the harness list (UI and LLM command) after a daemon restart, with no daemon code change. A test module that panics, loops forever or allocates without bound shows an error while the daemon and other agents keep running.
- **AC8** (dropped with R10 — see R10.)
- **AC9** `pwsh` (or any program) runs in a slot from the UI and from an LLM command.
- **AC10** Mail still works when the user's `~/.claude/settings.json` has `"allowedMcpServers": []`.
- **AC11** The existing terminal-mode tests stay green.

## 5. Decisions

Decided 2026-12-03:
- D1 → A, plus: the daemon (not the app) downloads and manages Node + adapters, prefetches them in the background when it starts, and reports progress to whoever is waiting (the slot in the UI, the reply of an LLM command); the daemon log keeps start, retry, failure and finish (user: 「그러면 되긴한데 딜레이 기간동안 유저는 버그라고 생각할텐데?」 → progress display; 「데몬만 뜨면 잠수함이란거지?」 → status to the caller and the log). Log level follow-up: T-250.
- D2 → A, D3 → A, D4 → A (approved with the PRD, recommendations as written).
- Structure briefing `spec-brief.html` (rounds 1–3): one host-side `PluginHarness` class with defaults from the manifest; a `.wasm` overrides only the functions it implements. The harness answers "how to run / what to send", the ACP bridge does all talking with the adapter.

Options as presented:
- **D1 Adapter runtime and CLIs.** The adapters are Node packages (Apache-2.0); the app has no Node.
  - A ★ The app downloads and manages a Node runtime and the pinned adapters at first use (JetBrains: "Downloads and manages a Node.js or Python runtime if required"; Zed manages its own Node), and the adapters run the user's installed `claude` / `codex` (`CLAUDE_CODE_EXECUTABLE` / `CODEX_PATH`; emdash detects the installed CLIs). Same CLI as terminal mode, nothing of Anthropic's redistributed. Cost: first-use download, a runtime folder to manage.
  - B Bundle Node + adapters in the installer. Larger installer (Node alone tens of MB), works offline.
  - C Require the user to install Node. Fewer moving parts for us, one more install step for the user.
  - Claude terms text (spike record) is silent on whether an app running an adapter against the user's own signed-in CLI counts as "offering claude.ai login"; A keeps today's position (Engram already runs the user's CLI).
- **D2 Adapter update policy.** ADR-0437 says pinned and upgraded on purpose; the user said 「업데이트는 최신으로 받고」 (2026-12-02, about the spike).
  - A ★ Pinned per Engram release, upgraded on purpose — adapter breaking changes are known (codex-acp 2.0 changed the tool-call contract). Cost: we bump versions each release.
  - B Follow the latest adapter release automatically. No bump work; a breaking adapter release can break chat for every user at once.
- **D3 Priming changes on a resumed claude session.** Today a changed priming applies when a claude agent resumes; through the adapter the first priming stays (spike Q3). Codex is unaffected.
  - A ★ The TRD looks for a way through the adapter (`_meta` options) and keeps today's behaviour if one exists; otherwise changes apply to new sessions only, shown to the user.
  - B Accept "new sessions only" now.
- **D4 Plugin folder name and place.** User-visible.
  - A ★ `plugins` — `<install>/plugins/` for built-ins, `<data>/plugins/<id>/` for user plugins, one folder read by both processes (Obsidian, Grafana, Stream Deck call them plugins; VS Code and Zed say extensions).
  - B `modules` (the word used in ADR-0436 drafts).

Main defaults (TRD settles): manifest in TOML, our fields (Zed `extension.toml` precedent); WIT version chosen from a custom section (Zed pattern, spike W5); `concurrency_support(false)`, memory cap and epoch bound in the runtime; Rust toolchain bumped to ≥ 1.97 for wasmtime 51 or wasmtime 48 kept on 1.95; claude MCP passed with explicit `settingSources`; mid-turn input held in our queue until the turn ends; codex leftover children cleaned by the existing cleaner; ~~usage slot becomes a list~~ (deferred with R11, 2026-12-17).

## 6. Risks

- Adapter churn: weekly releases, past breaking changes — pinning and a regression lane per bump.
- Windows distribution: upstream CI is Linux-only; Smart App Control was off in the spike, so a blocked binary was never seen.
- Terms: see D1; not a legal conclusion.
- Size: the codex app-server chat path (~6,500 non-test lines) and the claude stream-json path are removed — staged so each step builds and tests green.
- Toolchain: wasmtime 51 needs rustc ≥ 1.97 (repo pins 1.95).
- Parent env leak: a Claude Code parent's env flows into the adapter unless stripped (spike).
