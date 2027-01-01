# implement binding — engram-dashboard

## Task document folder

- One topic = one `docs/process/S<n>-<slug>/` folder. `S<n>` is that topic's number, set by CLAUDE.md 「Branches and commits」.
- Inside the folder = `README.md` · `prd.md` · `trd.md`. If one topic has several PRDs · TRDs, use `prd-<subtitle>.md` · `trd-<subtitle>.md`.
- `README.md` = one paragraph on what it is · the canonical ADRs · tracking numbers · the list of that folder's TRD files (one status line per file). Per-stage status lives in the parent TRD's item and is not repeated in README.
- If `README.md` is missing, create it in the next hardening commit.

## PRD — what · why

Sections:
1. What · why
2. Scope / non-goals
3. Requirements — numbered (`R1` …). Before requiring a data format or a migration, check the file name the code uses now and which `v*` tag shipped it.
4. Acceptance criteria — sentences verified by live measurement (screen · CLI). Numbered (`AC1` …).
5. Open decisions — items for the user to decide (tradeoffs and missed alternatives for each option) · main's default. Search `docs/conventions/` (its `README.md` says which file covers what) and the existing screens for the element first — what they settle is not listed (the same for a question that comes up in the TRD).
6. Risks

## TRD — how

- Head 「Status」 line = version · date · canonical ADRs.
- Write only the sections the task needs — scope and relation to the PRD · module boundaries · data shape (wire · persistent) · concurrency · test plan · implementation units · decisions · risks · review record.
- Test plan = what is verified by what — point to the rows of the qa binding table · local lanes · GUI scenes.
- Implementation units = units whose files overlap go sequentially. Build · tests must be green at the end of each unit.
- For a format that has never shipped in any `v*` tag, do not design migration · old-shape readers · compatibility (ADR-0398). Main does not raise such an item as a user decision.
- Each constant, default and user-facing policy value carries its basis: a research report section, a user decision, or `unverified`.
- If you design a path that reports failure, follow `docs/conventions/failure-reporting-conventions.md` — to decide against it, write the reason in the TRD decision and raise it to the user.
- 「Review record」 section = a single line that PRD+TRD review passed — date · intensity · verdict · commit of the reviewed version. Do not write the review course (rounds · findings · fixes).
- Parent TRD (a TRD that bundles several stages) = one item per stage. If a stage TRD exists separately, that item is one status line + a link, and does not copy the stage TRD's content.
- Hardened marker = `Implemented` · re-review marker = `Re-review needed` (TRDs are in English).
- What is handed to a later stage is written once, in the receiving stage's TRD (the stage TRD file if there is one, otherwise that item of the parent TRD) — main writes it in the hardening commit, without a commit number.
- If the receiving stage changes, write it in the newly receiving stage's TRD (the file if there is one, otherwise that item). Old mentions in a hardened TRD stay as record.
- If a stage whose item holds handed-over content later creates a stage TRD file, move that content to the file and leave only a status line + link in the item.
- Of the TRD's decisions, those that later work relies on (the targets of implement flow §0-1) are written as ADRs after PRD+TRD review passes and before coding — the coder attaches them as anchors in new comments (code-conventions binding).
- Of the decisions made during coding, those that later work relies on are written as ADRs before that piece's commit.
- After writing the TRD, show a chat summary (HTML only on request) and go to PRD+TRD review without waiting for an answer. Stop only when the user said to stop at the TRD.

## Reference

- Convention docs (`docs/conventions/` — logging · LLM commands · debugging · failure reporting) are outside the 「Place」 rule below — they are documents that state rules to follow, not current behavior, and are not per-topic structure docs.
- Place = `docs/architecture.md` only — an outline: connections between processes and crates · which folder to open · a one-line index of the runtime invariants (I1…), each pointing at the comment that states it in full. Do not create per-topic docs (`structure/`).
- The only reader is AI agents (coders · reviewers). It is for work, not for the record. Agents read code quickly, so do not write what shows when the code is opened (structure · files · flow · constant values).
- **Write a promise that other code relies on in the comment directly above the code that would break it** — on the function · type · constant to be edited, in 1~2 lines with the rule and the opposite place (file · symbol · ADR). If both sides are places to edit, on both sides. A missing comment is the defect (2026-12-02 A/B measurement: a rule written at the place being edited was kept even without docs, while a rule found only in another file · an ADR was missed).
- A crate's `lib.rs` head comment · promise comments are current-behavior docs — fix them in the same commit as the change that made them wrong.
- `architecture.md` changes only when a process, a crate, a connection or a folder's job changes, or an invariant is added, dropped or moved. Every rule and detail goes in the code's comment. For 「why」, link the ADR. Do not write dates · history · line numbers.
- Picture pages for people (`docs/human/`) are drawn or redrawn only when the user requests it, from the current code (`architecture.md` only tells where to look) — rules = `docs/README.md` 「For people」.

## User-facing HTML — only on request

- Korean HTML of the PRD · TRD is made only when the user requests it — write it with `/engram-explain` and follow the explain binding for the place. The md (English) is canonical.
- Each time, redraw it from the current md.
- PRD HTML = what is being built and why · how it looks on screen.
- TRD HTML (first explanation) = the upper layer is mostly figures: the overall structure + block-level code structure (module · type blocks) + main flows only; the key details are folded below it (`<details>` — the user expands them). Do not copy decisions · tables into the upper layer. Reference example = `docs/process/S37-multi-daemon/trd.html` (branch `v0.5.0/feat/multi-daemon`).

## Decision ledger

- Where decisions are read when picking material for the coder brief = ADR (`docs/decisions/`) · this task's PRD 「Open decisions」 · the 「Decisions」 of an unhardened TRD (this stage's TRD · the parts of the parent TRD that are not `Implemented`) · `docs/tracking.md` (held items).
- Hold-record location = `docs/tracking.md` — write here the recommendations the user decided "later" and left unfixed, and the decisions still open at hardening time (held · conditional). Number a new item and close one by the rules at the head of that file.

## Coder checks before hand-over

The checks implement flow §2 asks the binding to name:

- The gates-job block of `qa-verify.md`, after the `$QA_TMP` and `fp.idx` lines of `qa.md` ("Temp folder" · "Changed part = local, everything = CI"). It includes `cargo fmt --check`. Unless the change touches `Cargo.lock` · `package-lock.json` or another input of `scripts/runtime-bundle-cache-key.mjs`, add `'runtime bundle: '` and `'Gate: third-party license'` to `skip` in that block — those steps do a release build and download about 120 MB. When the results are written up, move the log of your last test run out of your `$QA_TMP` to `$QA_TMP-tests.log`, return that path (qa reads it, main deletes it after qa), and delete `$QA_TMP` with `rm -rf`.
- If a test gained, lost or moved an OS `cfg` or `std::os` use, update the file lists of platform gates 4 · 6 in `ci.yml` in the same change — a failing gate prints the difference. Production OS code goes into `platform` instead.
- If the change alters what a screen shows or does, bug fixes included: a list in the result, one line per alteration — what is different · its basis. A basis is a user decision, an existing screen of this app, or a product with a link to its source or official doc. A rule of `docs/conventions/` or an ADR counts through the one of these it cites; "own technique" is none. An alteration without a basis is left out of the change and reported.
- If a changed file contains `ts(export`, that crate's tests ("Per-module commands") — the `bindings/*.ts` they regenerate go into the same change.

## Without QA

- No — this project runs `/engram-qa`. If the qa binding (`.claude/skill-bindings/qa.md`) is missing, stop and report.

## User checklist

- File = `docs/unverified-tests.md` — format · sections (To test · Done · Not testing) · `Where` values follow the head of that file.
- This project adds rows even in piece commits — checks QA could not run go in when that piece lands, as in the qa binding 「사용자 체크리스트 — 못 돈 확인」 (user checklist — checks not run) (this changes the flow's 「Earlier pieces' commits add no rows」).
- If the walkthrough rows of a feature finish (the commit that hardens the topmost TRD) overlap rows that already exist, do not add new ones; rewrite those rows — so the same check does not become two rows.

Former section names (cited elsewhere): Reference = 「레퍼런스」, User-facing HTML — only on request = 「사용자용 HTML — 요청할 때만」, Without QA = 「QA 없이」.
