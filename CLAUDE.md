# Engram Dashboard

A native dashboard (Tauri v2 + React + Rust) that launches agents (claude · codex · gemini) and manages them on one screen.

Guide to the project docs (status · decisions · timeline · to-dos): `docs/README.md` — open it when needed.

## Development order

- Work that needs a new decision: user decision → TRD → user decision → implementation. Before a user decision, do not finalize the design or start implementing.
- Make code changes with `/engram-implement`.
- Record significant decisions as an ADR (`/engram-adr`) the moment they are made.

## Conventions first

- Base every PRD · TRD decision — frontend and backend — on researched industry and open-source conventions, not on your own guess.
  - Research once per PRD · TRD, before showing it to the user: give one research worker every decision and user-facing element in it, and have it research them thoroughly.
  - Collect questions that come up later into one more batch — not one research per question.
  - One research worker is the default; run `/engram-research` only when conventions diverge or the decision is significant.
  - Every convention carries a source — a link or repo path to source code or an official doc. A convention without one is unverified: research it again before using it.
  - Save the result as a `docs/research/` report and cite it per decision in the PRD · TRD.
- Before asking the user anything (options · review holds · defaults), give the convention with its apps · projects and source, and offer it as the default proposal.
  - Check order = `docs/reference/` rules → `docs/research/` reports → open-source primary sources. Follow what the `docs/reference/` rules settle without asking.
  - Write "convention unverified" only after looking and finding none, with where you looked. Re-check a worker's "convention unverified" the same way.
- Do not offer a policy that works around a bug as an option. Raise the root-cause fix as a separate item.

## Branches and commits

- One branch = one topic, branched from master. Collect minor changes in a single `v<next release>/chore/misc` branch.
- Branch name = `v<version>/<type>/<slug>` — the version is the next release this work ships in. Commit title = `S<n>: <type>(<scope>): <summary>` — get a fresh `S<n>` for each topic. Do not prefix merge commits.
- Do not commit directly to master. Integration = push → CI green → `--no-ff` merge, and never check out master.
- Open `docs/handbook/branch-commit.md` when starting a topic (getting `S<n>`) and when integrating.
- Tags are for versions only. Pushing a `v*` tag publishes a release — it cannot be undone.

## Language

- Write in Korean only what the user reads directly — conversation reports · HTML reports.
  - Exception: the public page the README points to (`docs/reference/architecture.html`) is English by default, with a toggle at the top that also shows Korean.
- English is the original for app UI text (`src/i18n/en.ts` · shell `src-tauri/src/ui_text.rs`). Korean is a translation under the same keys (`ko.ts`), switched by the setting `ui.language`. Add new text in both languages together (ADR-0372 · 0373).
- Write everything else in English — instruction files (CLAUDE.md · `.claude/worker-rules.md` · skills · skill bindings) · code comments · log messages · md docs under `docs/` (including research reports · ADRs · step-log) · commit messages (title · body · merge commits). The same holds even if the request · surrounding text · old history is in Korean.
- Keep log messages short and recognizable to anyone, not narrated — format = `docs/reference/logging-conventions.md`.
- When you edit a comment or paragraph, rewrite the whole of it in English. Leave a paragraph in its original language if only names · paths · referenced section names changed.

## Design principles

- **Abstract interfaces** — Build features on abstract interfaces and keep implementations swappable. Decide abstraction by risk × duration: lay down now the boundaries · seams · types that are expensive to change later, and leave only a stub for internals not yet measured.
- **Core isolation** — The agent runtime (agent crate) knows neither Tauri nor the transport mechanism. Output · state flow only through contracts the core defines. (ADR-0003)
- **Backend extension** — Knowledge specific to an agent backend (claude's `--session-id` · `--resume`, etc.) lives only in the agent crate's `backend`. The manager calls only dispatch, and transport does not know backends. (ADR-0004)
- **Platform neutrality** — Keep OS branches in production code only inside the `platform` crate, and do not scatter `cfg!(windows)` across callers (ADR-0266). Do not gate a whole test file with `#![cfg(windows)]` (ADR-0230 decision 2).
- **Block only the minimum** — Leave what a backend (claude · codex) handles itself to its own rules, and block only what breaks execution or opens a security hole.
- **LLM-first control** — Every feature must be controllable by an LLM. (ADR-0055 · 0307)
  - Build on the existing surfaces (daemon bus · frontend `__engramCmd`) and do not create a second surface.
  - Build the LLM path together with any new UI, and follow `docs/reference/llm-command-conventions.md` for its shape.
  - Record each exception (a feature deliberately not opened to the LLM — daemon shutdown ADR-0451 · emptying the trash ADR-0322/0419) as an ADR and add it to that document's exception list.

## Modules

Three processes — app (shell + frontend) · daemon · agent. The daemon owns the agents, so agents survive the app being closed and reopened.

- **Frontend** (`src/`) renders only — agent · daemon traffic goes through the shell via the single `agentClient`.
- **Shell** (`src-tauri`) is the daemon's client — it does not own agents and does not depend on the agent crate.
- Crate list = the root `Cargo.toml` members (one comment each). Each crate's role, boundary and gates = the header of its `lib.rs` (bin-only packages: their `main.rs` / `src/bin/`). Cross-crate wiring and runtime invariants = `docs/reference/architecture.md` — open it when touching or designing the runtime.

Report to the user when adding or changing crates · packages.

## Former section names

Other files may still point here by the former Korean names: 「개발 순서」 = Development order · 「브랜치·커밋」 = Branches and commits · 「언어」 = Language · 「설계 원칙」 = Design principles · 「모듈」 = Modules · 「코어 격리」 = Core isolation · 「백엔드 확장」 = Backend extension · 「플랫폼 중립」 = Platform neutrality · 「최소한만 막기」 = Block only the minimum · 「LLM-우선 제어」 = LLM-first control.
