You are a subagent — this brief is the canonical instruction. You write ONE explanatory HTML page (Korean, dark theme) for the user about the structure being built in stage S52.3b of the Engram Dashboard.
Repo: I:/Engram/apps/engram-dashboard-wt3 (branch v0.5.0/feat/agent-harness-plugins, HEAD 70c8a896). READ-ONLY on everything except the one output file. Another coder is surveying the same code in this tree right now — do not edit, build or run tests (cargo would fight over the target lock); reading files and git commands that do not write are fine.

## Must read first
- C:/Users/kimsunzun/.claude/skills/engram-explain/references/flow.md — follow it (kind = background explanation; HTML document rules in §4).
- Load the skills artifact-design and artifact-diagramming with the Skill tool and follow their design / diagram guidance (write the file directly; do NOT publish). If a skill cannot be loaded, continue and say so in the return.
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (§모듈: process and crate roles).
- docs/reference/architecture.md (crate connections), .claude/handoff/attachments/20261204-s523b/c5-handoff.md (chunk 5 module map), .claude/handoff/attachments/20261204-s523b/s523b-contract.md (TRD §3.7 + plan).
- docs/process/S52-agent-harness-plugins/s523b-plan.md (rows A-I and chunk table).
Design docs are claims — confirm every type/trait/file name you show against the code (rg / read). Show only names that exist now; for things chunk 6+ will add, say "청크 6에서" and do not invent names.

## Reader
The user: a game programmer with 12 years' experience (UI / content), knows C++, UE5, UI implementation, git. Not a Rust specialist. They asked: "짜고있는 시스템 dll 이나 클래스 위주로 브리핑 — 구조 어떤식으로 하고 있나 궁금해서". So lead with units (crates ≈ modules/DLLs) and main types (traits ≈ abstract interfaces, structs implementing them), then one end-to-end flow.
You may relate to what they know (a Rust crate vs a UE module / DLL; a trait object vs a pure-virtual interface pointer; a wasm plugin vs a runtime-loaded DLL but sandboxed; WIT vs an interface header shared by host and plugin) and must state where it differs. Do not coin new names or metaphors.

## Content (arrival point: after reading, the user can say which crate owns what, which interface the daemon calls for a harness, how a terminal-mode claude/codex launch will flow through the plugin after the switch-over, and why the policy moved into a wasm guest)
1. Top line: what S52.3b builds, in one or two sentences.
2. Why (short): agent harness policy (how to launch claude/codex, read their settings, probe usage) moves out of native code into a plugin module so new harnesses come as plugins (ADR-0436), with a secret rule so tokens never enter the guest.
3. Unit map diagram (SVG): processes (app / daemon / agent) and the crates relevant here — agent-harness-api (WIT), plugin-host, plugins/builtin-agent-harnesses (guest, wasm32-wasip2, outside the workspace), agent (AgentHarness trait, mechanisms, usage probe runner, manager), daemon (harness registry), asset-library (Backends / SettingsView), platform (ConPTY spawn, shell constants), protocol. Arrows = dependency direction. Mark host-native vs wasm guest. Caption = the claim the picture makes.
4. Key types table/diagram: the main traits and structs with "who implements / who calls / file". Include AgentHarness and its implementers (native today, PluginHarness from chunk 5), HarnessLookup / the daemon registry, CallCtx + HarnessCallError, SettingsView, the probe spec runner, the secret rule type, mechanisms (pid-json, held-file-thread-id). Use the real names found in code.
5. One flow diagram (sequence): a terminal-mode codex (or claude) launch after the switch-over — daemon → registry → PluginHarness → guest materialize (returns fs-ops) → host applies fs-ops → guest terminal-launch (sees placeholders only) → host substitutes the bearer → platform ConPTY spawn with the raw console line. Note which steps run inside the sandbox.
6. Status strip: chunks 1-5 done (what each added in one line), chunk 6 = switch-over (in progress, survey stage), 7 native shrink, 8 UI. Today terminal mode still runs the native code; the plugin is built and tested but not yet routed.
7. Collapsed reference section (<details>): per-crate file list of the main files touched by S52.3b with one line each.
Keep it scannable; Korean text; code names / paths in English. Dark theme default. Include a basic CSS reset incl. [hidden]{display:none!important}.

## Output
Write the file: I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/structure-s523b.html (new file). Do not commit.
Then do the flow §3 check yourself (arrival sentence; can the unit map answer "which crate would I open to change how codex is launched?").

## Return (in English)
File path; section list; which skills loaded or not; names you could not confirm in code (and what you did); the most expensive step (one line).