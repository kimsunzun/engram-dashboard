# ACP for the chat-mode backends — adapters, gaps and structure

- **Status:** final for this round — cross-family review FIX applied (see "Review result"). No decision recorded yet. Feeds the decision recorded in conversation 2026-12-01: the user's leaning is "chat mode unified on ACP; claude and codex through the community adapters; a thin per-backend layer only adds what the base lacks; terminal (PTY) mode stays".
- **Date:** 2026-12-01
- **Method:** `/engram-research` deep, design-decision mode. 5 collectors in parallel (peers · spec + Rust SDK · the two adapters · native ACP agents and local LLM · our own chat-mode inventory), main grounding of the load-bearing claims against sources (npm metadata, the adapter clones at their release tags, the spec repo, crates.io, the ACP registry, our code), then one cross-family review (codex, effort high, level 4).
- **Confidence legend:** certain = grounded on the source and independently confirmed · likely = grounded on one source, or main's interpretation · uncertain = not grounded / hypothesis · contested = a source-backed refutation exists.
- **Prior research this builds on:** `docs/research/reference-implementations.md` (ACP entry, 2026-09-19), `docs/research/claude-interrupt-hook-hang-2026-09-29.md`, `docs/research/codex-mid-turn-input-peer-implementations-2026-09-26.md`, `docs/research/mid-turn-input-display-2026-09-25.md`. **Three of their ACP facts are now outdated** — see F1 and F2.

## Bottom line

1. **The adapter route is viable today, and better than our 2026-09 notes said.** Both adapters now live under the `agentclientprotocol` org, ship releases weekly, and cover the features our chat mode relies on: MCP over HTTP (our mail), system-prompt append (our priming), session load/resume/list, cancel, prompt queueing plus a steering extension, image input. codex-acp tracks the latest codex (0.172.0) with a daily bump job, so the "pinned to an old codex core" problem is gone. (likely — grounded per item below; not run end to end by us)
2. **Gaps are smaller than first thought, but vendor-specific.** Per-turn input/output tokens come back in the prompt response `usage` from both adapters (outside the stable v1 response schema, so we map it ourselves). Live rate limits come through for claude (`usage_update._meta["_claude/rateLimit"]`) but not for codex (open issue #227); our 5h/weekly probes are separate processes and survive either way. A permission policy must be chosen, and some claude permission requests still arrive even under bypass. (likely — corrected by review, re-checked in the adapter source)
3. **The biggest new costs are distribution on Windows and licensing, not protocol code.** Both adapters are Node packages (Node >= 22); claude-agent-acp also ships standalone archives that contain the Claude CLI itself (a report from v0.106.0 says the unsigned Windows binary was blocked by Smart App Control; v0.113.0 not checked), codex-acp ships npm only. Upstream CI runs on Linux only. Redistributing the Claude CLI binary needs a terms check (the registry lists that distribution as "proprietary"; Anthropic's SDK terms apply). Pointing the adapter at the user's own CLI (`CLAUDE_CODE_EXECUTABLE`) avoids redistribution but puts the session's MCP servers — our bearer token — on the CLI command line. (certain on the facts; the cost judgment is main's)
4. **Our side shrinks:** one ACP client replaces the claude stream-json decoder and stdin envelopes, the codex app-server transport/decoder/protocol, the claude MCP-config file writer and the claude transcript reader. The neutral spine (manager, session-id latch, OutputCore, daemon fanout, frontend renderers) stays. Several `AgentBackend` trait methods become generic or unnecessary. (certain on today's code; the mapping is likely)
5. **Peers split into two camps.** emdash (production, Apache-2.0) runs claude and codex chat through the same two adapters with a generic ACP runtime plus a small per-agent hook object — the shape the user asked for. Zed installs claude/codex only from the ACP Registry. t3code, paseo and Orca keep direct claude-SDK / codex-app-server integrations and use ACP for the long tail. (certain for the files cited)

## F1. The two adapters — current state (grounded)

| | claude-agent-acp | codex-acp |
|---|---|---|
| Repo / package | `agentclientprotocol/claude-agent-acp`, npm `@agentclientprotocol/claude-agent-acp` (old `@zed-industries/*` deprecated) | `agentclientprotocol/codex-acp`, npm `@agentclientprotocol/codex-acp` |
| Version read | v0.113.0, commit `764fb84f`, 2026-11-26 | v2.12.1, commit `5fa267a0`, 2026-11-26 |
| Cadence | ~40 releases 2026-10-01..11-26 | 25 releases 2026-09-01..11-26 |
| What it wraps | `@anthropic-ai/claude-agent-sdk` 0.3.331 (npm metadata, grounded) — the collector reports the SDK bundles Claude Code 2.1.331 incl. a Windows `claude.exe`, overridable by `CLAUDE_CODE_EXECUTABLE` (likely) | starts `codex app-server` from dependency `@openai/codex ^0.172.0` (npm metadata, grounded), overridable by `CODEX_PATH`; daily codex bump workflow → lag to latest codex = 0 |
| Runtime / distribution | Node >= 22 via npm; also bun-compiled standalone binaries incl. windows-x64/arm64 | Node via npm only (GitHub release has 0 binary assets) |
| License | npm: Apache-2.0. **ACP Registry entry: `"license": "proprietary"`** for the binary distribution (authors listed: Anthropic, Zed Industries, JetBrains). Main's reading: the standalone binary bundles Claude Code — not a legal conclusion | Apache-2.0 (LICENSE "Copyright 2025 JetBrains s.r.o.") |
| Windows | CI tests ubuntu only; open issue #1617 (unsigned Windows binary blocked by Smart App Control) | CI ubuntu only; open issue #602 (`CODEX_PATH` with a space fails on Windows); uses cross-spawn |

Sources: npm view (both packages at those versions), `gh api` of the registry `claude-acp/agent.json`, adapter clones at the tags.

## F2. Adapter coverage of what our chat mode does

Rows = our features (inventory from our code at `8843aa2c`, collector 5). Adapter cells grounded in the adapter clones unless marked.

| Our feature (today) | claude-agent-acp | codex-acp | Verdict |
|---|---|---|---|
| MCP mail injection (claude: `--mcp-config` file with a plaintext token; codex: `-c mcp_servers.engram=...`) | `mcpCapabilities {http, sse, acp}` (acp-agent.ts:1984). **With `CLAUDE_CODE_EXECUTABLE` the session's MCP servers go on the CLI command line** (README:51-52, "where other users of the machine can read" them); the bundled CLI gets them over stdin | `http: true, sse: false` (CodexAcpServer.ts:919-920) | Covered by `session/new.mcpServers` with an http entry and the bearer token in `headers`. Where the token ends up depends on how claude is launched (review finding, re-checked). |
| Priming (claude `--append-system-prompt-file`; codex `developerInstructions`) | `systemPrompt` append and override (client-system-prompt.ts:25) | append only — "systemPrompt requires append mode and text content" (ClientSystemPrompt.ts:16) | Covered with `mode: "append"`. ACP stabilized `systemPrompt` on 2026-11-06. codex-acp passes it as `developerInstructions` on load/resume too (CodexAcpClient.ts:730, :796 — review finding, re-checked); the effect on a reopened thread is not measured. (certain on code) |
| Session id | = Claude Code session uuid (random on new, = resume id on load/resume) | = codex `thread.id` (CodexAcpClient.ts:1006) | Agent-issued, like codex today. Ids equal the vendor ids, so a session made in terminal mode is likely resumable in chat mode and back (not tested). |
| Resume + history replay (claude: we read `~/.claude/projects/*.jsonl`; codex: we page `thread/items/list`) | `loadSession: true`, resume, list | `loadSession: true`, resume, list | Covered by `session/load` replay. Our transcript reader and history pager go away. (certain on capabilities) |
| Mid-turn input (ADR-0231 queue with per-item delivery/cancel) | queues (`_meta.claudeCode.promptQueueing: true`, acp-agent.ts:1972) + `_session/steering` extension | v1 queues behind the running turn; v2 steers on ordinary `session/prompt`; `_session/steering` too | Mostly covered, but the steering path is a vendor extension (`_`-prefixed), not base ACP. Our per-item delivery ack/cancel would need mapping onto it — **uncertain**. The 2026-09 note "external ACP agents cannot steer" is outdated. |
| Interrupt | `query.interrupt()`; a 30 s force floor only if the SDK is wedged (acp-agent.ts:527 + doc) — on fire it closes the turn and kills nothing | `turn/interrupt` with retry; drops queued v2 prompts | Covered by `session/cancel`. Peers (paseo) still add grace + kill; our claude leftover-process cleaner (ADR-0262) may stay as an add-on. (likely) |
| Turn start/end | prompt request lifetime + `stopReason` | same | Becomes generic. (likely) |
| Tool call / result / category / error | `tool_call`/`tool_call_update` with kind + status + diff | same | Covered; ends the frontend parsing of claude `tool_result`. (likely) |
| Thinking | `agent_thought_chunk` | `agent_thought_chunk` | Behaviour change: codex reasoning is **dropped today** (decoder.rs `reasoning_delta_is_dropped_but_observed`) and would become visible. (certain on our code) |
| Usage tokens (`OutputEvent::Usage{input, output}`) | `usage_update {used, size}` (+ `_meta`); per-turn tokens possibly in the prompt response — uncertain | `usage_update {used, size}` only (CodexEventHandler.ts:1441-1466) | **Mostly covered** (review correction): both put per-turn `usage` (input/output, cache read/write, thought tokens) on the `session/prompt` response — claude accumulates per turn (acp-agent.ts ~:11630), codex maps via `TokenCount.ts` (fresh input = input − cache reads − cache writes). The field is outside the stable v1 response schema → our own mapping. |
| Usage limits 5h/weekly | not surfaced | not surfaced (open issue #227) | Probes are separate short-lived processes → unchanged. Live pickup: **claude kept** via `usage_update._meta["_claude/rateLimit"]` (acp-agent.ts:3854, :7535 — review finding, re-checked); **codex lost** (issue #227). emdash fills codex with a side call (`account/rateLimits/read`). |
| Permission policy (claude `bypassPermissions`; codex `on-request` + every approval refused with METHOD_NOT_FOUND — transport.rs:3109) | modes `default, acceptEdits, plan, auto, bypassPermissions` (bypass can be hidden by a flag — condition unknown) | modes `read-only, workspace-write, agent, agent-full-access`, `permission-profile:<id>`, env `INITIAL_AGENT_MODE` | Choose a mode at session start (claude `bypassPermissions`, allowed when not root or `IS_SANDBOX` is set — permissions/modes.ts:8-9, so open on Windows; codex `agent-full-access`) **and** decide what to answer for requests that still arrive — under bypass these can be safety checks or explicit ask rules (review finding). Auto-allowing them is a policy choice, not a given. (likely) |
| Model selection | config options (model, effort, fast mode) | session options (model, reasoning effort, approval, sandbox) | New feature for us — today both report `ModelCaps{select:false}`. |
| Per-backend env (`DISABLE_AUTOUPDATER`, `MAX_THINKING_TOKENS`) | reads `MAX_THINKING_TOKENS` and many env vars; `_meta.claudeCode.options.extraArgs` | `CODEX_CONFIG` JSON merged into session config | Add-on via spawn env / `_meta` (likely). |

## F3. The spec — what matters for us

- **Two protocol majors.** v1 is stable (schema 1.35.0, 2026-11-23). v2 is Preview since 2026-11-20: "ready to build on, and it is not frozen" — the spec suggests clients keep v2 opt-in (migration.mdx:20, grounded). → target **v1** now.
- v1 does not define a prompt during a running turn (grep of the v1 prompt-turn page only — hypothesis); v2 allows it: "Clients MAY send session/prompt in any state … Agents MUST NOT reject a prompt only because foreground work is active". Explicit queue/steer capabilities are "left to a later RFD".
- `session/cancel` (v1): agent SHOULD stop "as soon as possible" and MUST answer `cancelled`; no kill expectation. The 30 s floor is adapter behaviour, not spec.
- `systemPrompt`: stable since 2026-11-06 (announcement, grounded); `{mode: append|override, content}` on new/load/resume.
- MCP: stdio mandatory for agents; http/sse optional with a `headers` array.
- Extensibility: `_meta` and `_`-prefixed custom methods — this is where both adapters put steering and vendor options.
- v2 removes `session/load` (folded into `session/resume`) and the client `fs/*`/`terminal/*` APIs. We should not depend on `fs/*`/`terminal/*`.

## F4. Rust SDK

`agent-client-protocol` 5.6.1 (2026-11-25), Apache-2.0, client role supported, runtime-neutral (tokio only as a dev-dependency). **Churn is high:** majors 1.0.0 (2026-06-24), 2.0.0 (07-23), 3.0.0 (10-06), 5.0.0 (11-02) — grounded on crates.io. A types-only crate `agent-client-protocol-schema` exists. Choice: pin the full crate and migrate periodically, or take the schema types and keep our own thin JSON-RPC stdio client (we already run one for codex app-server). (certain on facts; choice open)

## F5. Peers

| Peer | claude / codex chat path | Structure | Gap filling |
|---|---|---|---|
| **emdash** (generalaction/emdash, Apache-2.0, v1.2.13 2026-11-19) | **both via the adapters**. `main` declares `^0.113.0` / `^2.12.1`; the **released tag v1.2.13 declares `^0.81.2` / `^1.13.1`** (review correction, re-checked via gh) — the shipped product validates older adapter majors | generic ACP runtime `packages/core/src/runtimes/acp/node/` + per-agent hook object `acp.{buildSpawn, connect, enrich, forgetSession, newSessionDefaults, isSessionNotFound}` + `usageLimits.probe` | side channels outside ACP (usage via SDK / codex account RPC; status via CLI hooks); overrides only claude-acp's default mode `auto` → `default`; never auto-answers permission; runs the adapters with Electron's own Node and passes `CLAUDE_CODE_EXECUTABLE` / `CODEX_PATH` |
| **Zed** | ACP Registry only; no claude/codex code (`crates/agent_servers` = acp.rs, custom.rs) | generic client | registry-managed install |
| **Jockey** (Tauri + Rust, small) | both via adapters, pinned `0.94.0` / `2.2.2`, installed into app data `node_modules` | `src-tauri/src/acp/adapter.rs` | — |
| **t3code**, **paseo**, **Orca** | direct (Claude Agent SDK; codex app-server); ACP for the long tail | paseo: base `ACPAgentClient` + thin subclasses | paseo: cancel grace 10 s + kill 2 s, retires the process |

Recurring patterns: generic ACP core + small per-agent hooks; side channels for what ACP lacks; pin and bundle the adapters and point them at the user's CLI; never trust cancel alone. Mid-turn steer over ACP: emdash queues; the reviewer points to ACP Pro (VS Code extension) documenting mid-turn injection with Claude ACP (not re-checked). Unpinned `npx` exists as a precedent (OpenHands docs, per reviewer — not re-checked); it stays rejected for us for drift reasons.

## F6. Native ACP agents and local LLM

Native ACP servers in-tree: Gemini CLI (`gemini --acp`), Qwen Code (`qwen --acp`), OpenCode (`opencode acp`), Goose, Cline (`cline --acp`), Mistral Vibe (`vibe-acp`). Kimi CLI is archived. Local models (Ollama / LM Studio / OpenAI-compatible): documented for Qwen Code, OpenCode, Goose (also in-process), Cline; Gemini CLI has no first-party local backend found (hypothesis). Candidates for "local LLM through ACP": OpenCode, Goose, Qwen Code (collector judgment). Windows support documented only for Cline and Vibe. (certain for code presence; the rest as marked)

## F7. Our code — what goes, what stays (structure)

```
frontend  RichSlot → structuredAccumulator → StructuredTextView          STAY (claude tool_result parsing REMOVED)
daemon    connection_core / agent_conn fanout                          STAY
          control: provision                                           STAY (shrinks)
             mcp_config.rs (claude mcp-config + --settings file)       REPLACED by session/new.mcpServers (http + headers)
             priming.rs (path provider)                                STAY (content source → systemPrompt append)
          usage_service                                                STAY
agent     AgentManager.spawn_agent → SessionIdLatch                     STAY
          backend_for dispatch
             claude JSON: build_spec argv, ClaudeStreamDecoder,
               stdin envelopes, interrupt line, transcript reader      REPLACED by the ACP client
             codex JSON: app-server transport (~3,900 non-test lines),
               decoder, protocol, thread_open, -c mcp override         REPLACED by the ACP client
             (new) backend/acp: initialize, session/new|load|cancel,
               session/prompt, session/update → OutputEvent,
               request_permission policy                               NEW (one, generic)
             per-backend add-ons: usage probes, env, leftover cleaner,
               resume-failure text                                     ADD-ON (only what ACP lacks)
             PTY mode (all backends), codex thread_lock (PTY only)     STAY
          transport/{pty, stdio, spawn, process_group}                 STAY
          OutputCore · turn · queued_input · inputs_pending            STAY
```

Trait (22 methods): unnecessary under ACP — `writes_mcp_config_file`, `wrap_input_turn`, `resume_transcript_events`, likely `session_id_source`; generic — `assigns_session_id` (false), `capabilities` (from `initialize`), `transport_shape`, `declares_link`, `output_decoder`, `input_encoder`, `turn_classifier`, `build_spec`; still per backend — `resume_failure_kind` (adapter error text unknown), mail membership flags. Leaks outside `backend/` that ACP removes: claude `tool_result` parsing (StructuredTextView.tsx), claude replay dedup (structuredAccumulator.ts), `mcp_config.rs`, `InputEncoder::ClaudeStreamJson`. Not removed by ACP: `SlotContent::Usage{show_claude, show_codex}` (usage is per vendor account) and `AgentCommand::{Claude, Codex}` (still selects adapter + PTY CLI; changing it is a disk/wire migration).

Doc drift found: `docs/reference/structure/agent-backend.md` claude argv row misses 6 flags + 1 env; the trait doc for `capabilities` says stream-json reports resume=false while the code returns true.

## Constraint fit (design-decision mode)

Candidates: **A** = chat mode all on ACP (claude/codex via adapters, others native) + thin add-on layer · **B** = hybrid (claude/codex keep our direct translators; ACP for every other agent).

| Constraint | A | B |
|---|---|---|
| Low long-term maintenance by us (user's main criterion) | ○ vendor protocol churn absorbed upstream (codex lag 0, weekly releases); we own one ACP client + add-ons. But we own adapter/runtime packaging and SDK/spec churn | △ we keep two vendor translators that break silently when vendors change formats |
| Backend extension (ADR-0004) / plugins | ○ a new agent = manifest (command line) | ○ same for non-claude/codex |
| Feature parity with today | △ per-turn token split and live rate-limit pickup lost; steering via vendor extension | ○ unchanged |
| Windows (primary platform) | △ upstream CI Linux-only; known Windows issues; we ship a Node runtime or binaries | ○ unchanged |
| Licensing | △ claude standalone binary listed "proprietary" in the registry — needs a check before we redistribute it | ○ we redistribute nothing |
| Peer precedent | emdash, Zed, Jockey | t3code, paseo, Orca |

Main's reading (interpretation, one level less sure than the facts): A fits the user's criterion; its real costs are packaging on Windows and two parity gaps, not protocol coverage.

## Omissions raised by the review (not re-checked by main — minority notes until checked)

- **Claude Agent SDK terms:** Anthropic applies its Commercial Terms to SDK use and requires prior approval for third-party products offering Claude.ai login or rate limits; no express redistribution grant for the Claude executable was found (reviewer, https://code.claude.com/docs/en/agent-sdk/overview). Our app would let users sign in with their own Claude account through the adapter — this needs a terms check before shipping. Not a legal conclusion.
- **Windows npm install failure mode:** Microsoft intelligent-terminal issue #640 — an optional native dependency missing after npm install; `initialize` succeeded and `session/new` failed; their fix uses the detected CLI.
- **Adapter breaking changes:** codex-acp 2.0 changed the tool-call and diff contract; claude-agent-acp 0.103 restricted package exports and replaced its v2 bridge; codex-acp warns that `CODEX_PATH` overrides can be incompatible. Release cadence is not the same as low integration cost — pin and upgrade deliberately.

## Rejected candidates (for the ADR)

- **Unpinned `npx` at run time** — no surveyed peer does it for claude/codex; version drift and first-run network fetch. (peers F5)
- **Forking the adapters to change their behaviour** — contradicts the low-maintenance criterion; the user ruled that add-ons only add, never change base behaviour.
- **DLL / WASM backend plugins for chat** — superseded: ACP already is the out-of-process plugin contract, and Zed itself moved agents from extensions to the registry.
- **Depending on ACP v2 now** — Preview, not frozen; the spec itself suggests opt-in.
- **Depending on client `fs/*` / `terminal/*`** — removed in v2.

## Open questions — to settle by a spike before the TRD

1. Runtime packaging on Windows: bundle a Node runtime + pinned npm packages in app data (Jockey/emdash pattern) vs claude standalone binary + Node only for codex. Does Smart App Control block our users?
2. Does an http MCP entry with a Bearer header reach our daemon `/mcp` through both adapters, on Windows?
3. `systemPrompt` append honoured on `session/load` / `session/resume` (codex) — or must priming be re-sent?
4. Mapping ADR-0231 per-item queue/cancel onto `_session/steering` — or accept "queue until turn end".
5. Per-turn token split: present in the prompt response / `_meta`?
6. Permission: what to answer for requests that still arrive under claude `bypassPermissions` / codex `agent-full-access` (the claude bypass gate is "not root or IS_SANDBOX" — open on Windows).
7. Resume a session created in terminal mode through ACP and back (ids are shared — likely).
8. Rust: pinned `agent-client-protocol` vs `agent-client-protocol-schema` + own JSON-RPC.
9. Terms: redistributing the Claude CLI (standalone archive or npm platform package) and offering Claude.ai login through our app — check Anthropic's SDK terms first (not a legal conclusion here).
10. Token exposure: with `CLAUDE_CODE_EXECUTABLE` the MCP bearer token sits on the CLI command line — compare with today (plaintext `--mcp-config` file) and pick.

## Limits

- Nothing was run end to end; every adapter statement is from source at the release tags and package metadata.
- JetBrains AI client internals, the claude-agent-acp ACP-v2 path, and Windows behaviour of Gemini/Qwen/OpenCode/Goose were not checked.
- Collector budgets: collector 1 hit its budget (peers list partly from the ACP clients page text only).

## Review result

- **Reviewer:** codex CLI, model `gpt-6.2-sol`, reasoning effort high (CLI header), session `01a22da2-a9c1-74a1-b62d-92304ef5e3a6`. Level 4 (lenses + alternative ranking + omission probe). Verdict **FIX**.
- **Refutations re-checked by main against the adapter source and gh (upheld):** MCP servers on the command line under `CLAUDE_CODE_EXECUTABLE` (README:51-52) · per-turn usage on the prompt response (claude accumulation ~:11630; codex TokenCount.ts) · claude live rate limit in `_meta` (:3854, :7535) · codex priming on resume (CodexAcpClient.ts:730, :796) · emdash released tag uses older adapter majors (gh, ref v1.2.13). The bypass gate (modes.ts:8-9) was re-read; the claim that some requests still reach the callback under bypass was not re-read (kept as the reviewer's finding). Applied above.
- **Omissions (not re-checked):** listed in "Omissions raised by the review".
- **Reviewer's ranking:** B (hybrid) has the stronger evidence for shipping on Windows today; A has enough evidence for a Windows spike and a credible maintenance upside. For the spike: ACP v1 before v2; pinned npm packages before bundling the Claude executable while redistribution is unresolved.
- **Reviewer's independent spot checks confirmed:** both adapter release dates (2026-11-26), codex-acp on core 0.172.0, `systemPrompt` stabilization 2026-11-06, v2 Preview 2026-11-20, v1 cancel answering `cancelled`.

## Sources

- Adapter clones at tags: claude-agent-acp v0.113.0 `764fb84f` (src/v1/acp-agent.ts:527, :1972, :1984; src/client-system-prompt.ts:25), codex-acp v2.12.1 `5fa267a0` (src/CodexAcpServer.ts:919-920; src/ClientSystemPrompt.ts:16; src/CodexAcpClient.ts:1006).
- npm: `npm view @agentclientprotocol/codex-acp@2.12.1 dependencies`, `npm view @agentclientprotocol/claude-agent-acp@0.113.0`.
- ACP registry: https://github.com/agentclientprotocol/registry/blob/main/claude-acp/agent.json
- Spec repo agentclientprotocol/agent-client-protocol: docs/protocol/v2/migration.mdx:20, docs/protocol/v2/prompt-lifecycle.mdx, docs/protocol/v1/prompt-turn.mdx, docs/announcements/client-system-prompt-stabilized.mdx:7, docs/protocol/v1/session-setup.mdx, docs/protocol/v1/extensibility.mdx.
- crates.io: https://crates.io/crates/agent-client-protocol
- emdash: https://github.com/generalaction/emdash (packages/plugins/package.json, packages/plugins/src/agents/impl/{claude,codex}/index.ts, packages/core/src/runtimes/acp/node/)
- paseo: https://github.com/getpaseo/paseo (packages/.../providers/acp-agent.ts:347-348)
- Zed: https://github.com/zed-industries/zed (crates/agent_servers/src), https://zed.dev/docs/ai/external-agents
- Native agents: google-gemini/gemini-cli docs/cli/acp-mode.md; QwenLM/qwen-code docs/users/configuration/model-providers.md; opencode.ai/docs/acp; aaif-goose/goose crates/goose/src/acp/server.rs; cline/cline apps/cli/src/commands/program.ts; mistralai/mistral-vibe docs/acp-setup.md.
- Our code at `8843aa2c`: crates/engram-dashboard-agent/src/backend/{mod.rs, claude/mod.rs, codex/{transport.rs, decoder.rs, mod.rs}}, crates/engram-dashboard-daemon/src/control/{mcp_config.rs, priming.rs}, src/components/slot/{StructuredTextView.tsx, structuredAccumulator.ts}.
- Collector raw notes (outside the repo, session scratchpad): acp-collect-1..5.md.
