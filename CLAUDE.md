# Engram Dashboard

A **native agent-management dashboard** built on Tauri v2 + React 19 + Rust (portable-pty). It launches multiple agents (claude · codex · gemini) and manages them on one screen through terminals, trees, and diffs.

Guide to the project docs (status · decisions · timeline · to-dos · user checklist): `docs/README.md` — open it when needed.

## Development order

- Work that needs a new decision: user decision → TRD → user decision → implementation. Before a user decision, do not finalize the design or start implementing.
- Make code changes with `/engram-implement`.
- Record significant decisions as an ADR (`/engram-adr`) the moment they are made.
- Keep how each task got to its result, so that a person can follow the work later: entries under 「How it was decided」 in the task's `docs/process/<task>/README.md`, for every kind of work — behaviour, structure, wording, screens, a cause that was found — small choices too. Example: `docs/process/S92-stop-asks/README.md`.
  - One entry per question, written when it is settled: the problem → what was looked at or tried → what changed on the way (a wrong turn, a correction by the user) → what was chosen and why. Quote the user and link the sources; link an ADR that holds the decision instead of repeating it. A step that settled nothing gets no entry.
  - Save every page the user is shown for it (explanation, figure, mock) in that folder, not in `.claude/explain/`, and commit it with the entry. Drop what was only passing: earlier versions of the same page, captures taken to check the work.
  - The repository is public: no real names, paths, accounts, device IDs or company marks on a page. A picture of another app may stay, with the app's name and its source.

## Conventions first

- The user should never have to ask for a convention or doubt one: anything user-facing you present already carries its convention and source.
- Base every PRD · TRD decision — frontend and backend — and every user-facing choice made while implementing (screens and how they look — grouping, size, colour, spacing · behavior · text) on researched industry and open-source conventions, not on your own guess.
  - Check order = `docs/conventions/` rules → this app's existing screens → `docs/research/` reports (index = its `README.md`) → open-source primary sources. Follow what `docs/conventions/` rules or the app's existing screens settle without asking; when they disagree, the `docs/conventions/` rule wins.
  - Research once per PRD · TRD, before showing it to the user: give one research worker every decision and user-facing element in it, and have it research them thoroughly.
  - Collect questions that come up later into one more batch — not one research per question.
  - One research worker is the default; run `/engram-research` only when conventions diverge or the decision is significant.
  - Every convention carries a source — a link or repo path to source code or an official doc. A convention without one is unverified: research it again before using it.
  - Keep the UI knowledge as it is found: add each researched UI convention to `docs/conventions/ui-conventions.md`, and each settled UI rule to `docs/conventions/ui-rules.md` — a rule that departs from a convention says why.
  - Change how a screen looks or behaves only on an outside basis (a named product with its source). With one, go ahead without asking; without one, leave it as it is and list it for the user; where products split or an earlier user decision would change, ask, with mocks.
  - Before coding a new or reworked screen, show the user rendered mocks of it, several alternatives beside the screens of well-known apps — procedure = `docs/conventions/ui-rules.md` 「How a screen change is worked」.
  - Save the result as a `docs/research/` report, add its line to `docs/research/README.md`, and cite it per decision in the PRD · TRD.
- Before asking the user anything (options · review holds · defaults), give every option its basis and offer the convention as the default proposal.
  - Basis = apps of the same kind first (agent-management desktop apps), then mainstream apps the user knows, with a source. Other kinds of apps and small open-source clones are supporting evidence only, labeled as such. For an option specific to this project, the repo path or ADR it rests on.
  - Leave out an option with no basis, unless no option has one — then the next line applies.
  - Write "convention unverified" only after looking and finding none, with where you looked; then offer the options under that label. Re-check a worker's "convention unverified" the same way.
  - When the same kind of UI question comes up a second time, write a `docs/conventions/<area>-ui-conventions.md` rule; from then on follow it without asking.
- Do not offer a policy that works around a bug as an option. Raise the root-cause fix as a separate item.

## Branches and commits

- One branch = one topic, branched from master. Collect minor changes in a single `v<next release>/chore/misc` branch.
- Branch name = `v<version>/<type>/<slug>` — the version is the next release this work ships in. Commit title = `S<n>: <type>(<scope>): <summary>` — get a fresh `S<n>` for each topic. Do not prefix merge commits.
- Do not commit directly to master. Integration = push → full CI run started by hand, its `full suite` job green → `--no-ff` merge, and never check out master.
- Open `docs/workflow/branch-commit.md` when starting a topic (getting `S<n>`) and when integrating.
- Tags are for versions only. Pushing a `v*` tag publishes a release — it cannot be undone.

## Language

- Write in Korean only what the user reads directly — conversation reports · HTML reports.
  - Exception: the picture pages in `docs/human/` are in English and Korean, English by default, with a switch at the top. Agents write them only on request and never use them as a source (ADR-0545).
- English is the original for app UI text (`src/i18n/en.ts` · shell `src-tauri/src/ui_text.rs`, for texts only the PC has `src-tauri/src/pc/ui_text.rs`). Korean is a translation under the same keys (`ko.ts`), switched by the setting `ui.language`. Add new text in both languages together (ADR-0372 · 0373).
- Write everything else in English — instruction files (CLAUDE.md · `.claude/worker-rules.md` · skills · skill bindings) · code comments · log messages · md docs under `docs/` (including research reports · ADRs · step-log) · commit messages (title · body · merge commits). The same holds even if the request · surrounding text · old history is in Korean.
- English UI copy follows conventions — check how named apps or style guides (Microsoft, Apple, GNOME) word the same thing and name them; no drafted or AI-sounding wording. Korean translations may lag and be redone in one batch (user 2026-12-09).
- Keep log messages short and recognizable to anyone, not narrated — format = `docs/conventions/logging-conventions.md`.
- When you edit a comment or paragraph, rewrite the whole of it in English. Leave a paragraph in its original language if only names · paths · referenced section names changed.

## Design principles

- **Abstract interfaces** — Build features on abstract interfaces and keep implementations swappable. Decide abstraction by risk × duration: lay down now the boundaries · seams · types that are expensive to change later, and leave only a stub for internals not yet measured.
- **Core isolation** — The agent runtime (agent crate) knows neither Tauri nor the transport mechanism. Output · state flow only through contracts the core defines. (ADR-0003)
- **Backend extension** — Knowledge specific to an agent backend (claude's `--session-id` · `--resume`, etc.) lives only in the agent crate's `backend`. The manager calls only dispatch, and transport does not know backends. (ADR-0004)
- **Platform neutrality** — Keep OS branches in production code only inside the `platform` crate, and do not scatter `cfg!(windows)` across callers (ADR-0266). Do not gate a whole test file with `#![cfg(windows)]` (ADR-0230 decision 2).
- **Block only the minimum** — Block only what breaks execution or opens a security hole.
- **LLM-first control** — Every feature must be controllable by an LLM. (ADR-0055 · 0307)
  - Build on the existing surfaces (daemon bus · frontend `__engramCmd`) and do not create a second surface.
  - Build the LLM path together with any new UI, and follow `docs/conventions/llm-command-conventions.md` for its shape.
  - Record each exception (a feature deliberately not opened to the LLM — daemon shutdown ADR-0451 · emptying the trash ADR-0322/0419) as an ADR and add it to that document's exception list.

## Modules

Three processes — app (shell + frontend) · daemon · agent. The daemon owns the agents, so agents survive the app being closed and reopened.

- **Frontend** (`src/`, React) — Renders only. Agent · daemon communication goes through the shell via the single `agentClient` (Tauri invoke · event · Channel). For state the shell owns (layout · windows · settings), the frontend calls shell commands directly. Control surface = the `window.__engramCmd` registry.
- **Shell** (`src-tauri`) — The daemon's resident client. Windows · tray · layout authority · screen-state persistence · finding/launching/stopping the daemon. Talks to the daemon over one WS connection and relays output per window. Does not own agents and does not depend on the agent crate. One window (main); pop-outs are created at runtime.
- **daemon** — Owns `AgentManager`. Accepts the shell over WS and runs command-bus delivery · mail host · control plane (one HTTP server with MCP `/mcp` + CLI `/control/*`, identity = Bearer token). Connects to daemons on other PCs through a peer link (`link/peer/`, transport `iroh`).
- **agent** — Agent runtime (no Tauri). Session · pump · transport (PTY · piped spawn for ACP adapters) · backend (the native Program (shell) + plugin harnesses (claude · codex) that run over ACP).
- **plugin-host** — Loads and runs the harness plugins (wasm, wasmtime) and fills the harness port the agent crate defines.
- **agent-harness-api** — The contract between the host and a harness plugin (WIT + mirrored Rust types, zero workspace dependencies).
- **cli** — `engram.exe`. A spawned agent attaches to the daemon's control routes over HTTP (auth + delivery only).
- **protocol** — Shell ↔ daemon wire contract + codec + ts-rs bindings (zero workspace dependencies).
- **command** — Command-bus tooling (zero commands — commands are declared next to their producer).
- **messaging** — Inter-agent mail kernel (zero workspace dependencies, joined only through port traits).
- **asset-library** — Preset library. Under named mount folders (one virtual root), reads, validates, and resolves instruction · skill · setting · preset files to build the materials for running an agent (no Tauri · no network).
- **tray-launch** — `engram-tray.exe`. Launches the neighboring app exe with `--hidden` and exits immediately (std only · zero dependencies · failure = exit 1).
- **base** · **platform** — Leaf crates. General-purpose helpers · production code that differs by OS.
- **transport** — Reusable transport lib. The shell's daemon connection (`daemon_client/link/` · driver = `daemon_client/connection.rs`), the daemon's connection acceptance (`daemon/src/link/` · connection port = `daemon/src/conn_port.rs`), and the daemon ↔ daemon peer link (`daemon/src/link/peer/` · `iroh` adapter) run on top of it.

Report to the user when adding or changing crates · packages.

Map (processes · crate dependencies · main flows · which folder to open · index of the runtime invariants) = `docs/architecture.md` — open it when touching or designing the runtime.

## Former section names

Other files may still point here by the former Korean names: 「개발 순서」 = Development order · 「브랜치·커밋」 = Branches and commits · 「언어」 = Language · 「설계 원칙」 = Design principles · 「모듈」 = Modules · 「코어 격리」 = Core isolation · 「백엔드 확장」 = Backend extension · 「플랫폼 중립」 = Platform neutrality · 「최소한만 막기」 = Block only the minimum · 「LLM-우선 제어」 = LLM-first control.