# ADR-0436: Agent harnesses are plugin modules: WASM on one interface crate, found by a folder scan, the built-ins shipped as one module

- Status: Accepted (2026-12-02, basis: user decisions in the 2026-12-01/02 design conversation · naming survey `docs/research/agent-kind-naming-survey-2026-12-02.md` · deep report `docs/research/acp-chat-backend-unification-2026-12-01.md`) · partly replaced by ADR-0438 (agents.json migration in Consequences) · partly replaced by ADR-0439 (decision 4 host placement)
- Related: Amends ADR-0060 (no plugin extension premise of the P2 rejection) · Amends ADR-0004 (command assembly in backend/ as the one home of backend knowledge) · ADR-0437 (chat mode over ACP) · ADR-0367 (backend words as strings through one registry seam) · ADR-0334 (launch materials through a port) · `docs/tracking.md` T-134 · `docs/process/S52-agent-harness-plugins/` · Amended by ADR-0438 (agents.json migration in Consequences) · Amended by ADR-0439 (decision 4 host placement)

## Context
Claude Code and Codex are compiled into Engram: per-backend knowledge sits in the agent crate `backend/claude` and `backend/codex` behind ports (ADR-0004, ADR-0334, ADR-0367), so adding Gemini, Grok, OpenCode or an API harness means editing Engram's source. The user asked twice for backends others can add (T-134: 「나중에는 백엔드만 모듈로 빼서 다른사람도 확장할 수 있게 지원해주면 좋을듯?」, 「결국 유저가 스스로 모델을 dll 로 추가할 수 있는? 시스템을 가지면 좋을것같은데.」). ADR-0060 had rejected a view-type registry on the premise "no plugin extension"; that premise has no user source, and the user said 「항상 확장을 생각했었는데」.

## Decision
1. **Name.** The kind of agent program (Claude Code, Codex, OpenCode) is an **agent harness**, always the full name: 「에이전트 하네스」 in docs and UI, `AgentHarness` in code (replaces `AgentBackend`). Vendor = display only; model = a choice inside the harness; agent = a running instance.
2. **Every agent harness is a plugin module** = a manifest (TOML, fields ours to define) plus optional WASM implementing one interface. A manifest-only module is allowed (e.g. OpenCode through `opencode acp`).
3. **Built-ins are plugins too.** Claude Code and Codex ship as one module, `builtin-agent-harnesses`, built to `.wasm` and not linked into the app. The daemon finds modules by scanning the module folders (the install folder and the data folder); there is no per-harness registration code in the daemon.
4. **Crates.** One new crate, `agent-harness-api` (trait + types + WIT, buildable to wasm). The host base stays in the agent crate: the ACP bridge (ADR-0437), the PTY path, the tuning points, the WASM runtime (wasmtime), host functions, the registry and the manager. The manager calls the harness's functions for small answers (spawn spec, `_meta`, failure text, permission answer); the base does the heavy work natively.
5. **Interface** (Claude decided): a WIT-based versioned interface, the pattern Zed extensions use.
6. **Permissions.** Plugins are allowed everything (user: 「우리가 유저를 제약해야되는 이윳가 있음?」, 「우리는 그냥 모두 허용으로 하면 되잖아」). Blocking and a permission UI are a later step.
7. **Scope now** = the daemon part of a plugin only. Module activation UI, command/event extension and frontend plugins are later steps (「모듈 활성화는 다음스탭」, 「프론트엔드는 나중에 다시 얘기해야되니」).

Settled in PRD/TRD, not here: the trait function list, the host function list, the manifest fields, the folder layout, the `AgentCommand` migration.

## Rejected alternatives
- **Native DLL plugins** — Rust has no stable ABI, so a DLL is rebuilt for every app release; a crash takes the daemon down; one file per OS. The user chose WASM after the comparison (「무조건 WASM이 좋긴하네」) — rejected directly by the user.
- **Built-ins compiled into the daemon, each harness registered in code** — every new harness means a daemon change. Rejected directly by the user (「너 내가 모델 하나하나 추가할때마다 데몬에 등록할거?」).
- **Isolated or limited plugin permissions** — Claude's first recommendation; rejected directly by the user (quotes in decision 6).
- **Several new crates for the host pieces** — rejected directly by the user (「크레이트는 많을 필요없는데」).
- **The names "backend", "provider", "agent kind"** — "backend" is used by one surveyed product (AionUi); "provider" means the model vendor in Zed, VS Code and Warp; plain "agent" collides with our running instance (survey, documents). The user chose 「에이전트 하네스로 하던지. 이게 맞다는거잖아.」.

## Rationale
- "Agent harness" is the only surveyed term defined as "not the model": VS Code ("the software layer that runs an agent session. It turns a language model into an agent") and Warp ("Choose the Warp Agent, Claude Code, Codex, or Pi") — naming survey, grounded against the raw docs.
- Shipping the built-ins through the same module path as third-party harnesses keeps one discovery and one call path; a third-party harness is never a second-class route.
- The deep report listed "DLL / WASM backend plugins for chat" as rejected because ACP already is the out-of-process contract. This decision does not put the chat transport in WASM: chat runs over ACP (ADR-0437); the WASM part only answers per-harness questions on top of it. The report's rejection is answered by that split, and the user decided on plugin modules after reading it.
- WIT gives a versioned contract a plugin is checked against at load time (Zed precedent); the exact version policy is a TRD item.

## Consequences / invariants
- ADR-0060: the P2 rejection loses its "no plugin extension" premise. The `SlotContent` enum itself stays until frontend plugins are designed.
- ADR-0004: the transport seam stays; per-harness knowledge moves from `backend/` source files into plugin modules, with the generic part in the agent crate host base. CLAUDE.md 「백엔드 확장」 points to ADR-0004 and needs rewording when the code moves.
- No harness id may be hard-coded in the daemon or manager; a harness is known only through the registry the folder scan fills.
- `AgentCommand::{Claude, Codex}` becomes `{harness id, mode, extra args}` with an `agents.json` migration (disk and wire change) — designed in the TRD.
- Open before the TRD: a Windows spike and the Claude CLI redistribution terms check (T-134).
