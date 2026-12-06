You are a subagent — this brief is the canonical instruction. You write ONE explanatory HTML page (Korean) that teaches the user the overall structure of the Engram Dashboard.
Repo: I:/Engram/apps/engram-dashboard-wt3/ (git worktree, branch v0.5.0/feat/agent-harness-plugins). A coder is editing Rust code in this tree at the same time — you only READ the repo and WRITE one new file: I:/Engram/apps/engram-dashboard-wt3/.claude/explain/2026-12-06-system-overview.html. No other edits, no git commands that change state, no subagents.

## Reader and goal
- Reader = the user: a game programmer with 12 years' experience (UI and content), knows C++, UE5, UI implementation, git. Knows the product from using it, but has skimmed the internals while the work moved fast; wants an "education mode" overview so they can hold the whole picture in their head.
- The user's correction from an earlier page: structure first (units = processes, crates, major types/modules, and how they relate); function level ONLY for the few core interfaces. Short, figure-first.
- Arrival sentence (do not print it): after reading, the user can say which three processes exist and why the daemon owns agents; what each crate does and which way dependencies point; how one agent launch flows from a click to text in the terminal and back; where the harness plugin system (S52) sits in that flow — terminal mode through the built-in wasm plugin, chat mode through native chat.legacy — and what is still native.
- Content type: background explanation (explain flow §4). Reference-style detail (crate table, file paths) goes in collapsed <details> or a later section.

## Must read
- C:/Users/kimsunzun/.claude/skills/engram-explain/references/flow.md — writing discipline; follow it.
- C:/Users/kimsunzun/.claude/rules/user-facing-rules.md §독자 (dark theme default) if present; otherwise: dark theme default.
- Load the skills artifact-design and artifact-diagramming (Skill tool) before writing HTML and follow their design guidance; write the file directly, do not publish. If a skill is unavailable, continue and say so in the return.
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (modules section, design principles).
- I:/Engram/apps/engram-dashboard-wt3/docs/reference/architecture.md (connection diagram, modules, invariants).
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c6-handoff.md (current routing after chunk 6).
## Reference (open as needed; facts must be checked against the code — docs are claims)
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/structure-s523b.html — the earlier, S52.3b-focused structure page; reuse its visual style (palette: steel blue = host-native, amber = wasm guest) and LINK to it for plugin internals instead of repeating them.
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/trd-harness-id.md, s523b-plan.md (what chunk 7 removes: native terminal policy; what stays: mechanisms pid-json / held-file-thread-id / turn-leftover-sweep and chat.legacy until S52.5).
- Cargo.toml workspace members, crates/*/src/lib.rs headers, src/ (frontend agentClient, __engramCmd), src-tauri/.

## Content guidance
- Start: 1–2 lines on what the app is, then one big figure: app (shell + frontend) ↔ daemon ↔ agents, with the WS link, the control plane (HTTP /mcp + /control/*) used by spawned agents through engram.exe, and the plugin registry inside the daemon.
- Then: why three processes (agents survive app restarts), with one concrete scene.
- Then: crate map figure — boxes per crate with dependency arrows (leaf crates base/platform at the bottom; protocol shared by shell and daemon; agent crate knows no Tauri; plugin-host → agent edge). One line per crate on its job.
- Then: one launch flow as a numbered sequence figure (click in UI → __engramCmd / agentClient → shell → WS → daemon AgentManager → harness lookup (registry) → RoutedHarness → plugin (wasm, terminal) or native chat.legacy → transport (PTY/stdio) → output pump → back through daemon → shell → frontend). Name the real types at each hop (verify names in code).
- Then: "what is native vs plugin today" table and what chunk 7 deletes, S52.5/S52.6 next.
- Where the reader knows a counterpart with the same role, compare briefly and state the difference (e.g. a UE plugin's .uplugin descriptor vs plugin.toml; only real counterparts, no invented metaphors).
- Collapsed details: crate table with key types and paths; invariants that matter for reading the code.
- Korean text; code names, paths and type names in English. Include a [hidden]{display:none!important} reset. Keep it to one page that reads in ~10 minutes.

## Return (English)
1. file path; 2. section list (one line each); 3. facts you verified in code vs took from docs only (list the doc-only ones); 4. skills you could not load, if any; 5. most expensive step (one line).
