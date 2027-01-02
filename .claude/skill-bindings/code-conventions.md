# code-conventions binding — engram-dashboard

## 바꾸는 규칙

- **「Follow the conventions of surrounding code」** (§Coding > Design)
  - 대신:
    - For newly written code (new functions · new types), §Coding takes precedence over existing conventions. For names · patterns · style that §Coding does not set, follow the surrounding conventions.
    - If you rewrite an existing function whole, follow §Coding. If you change only part of it (including adding lines to an existing function), follow that function's names · patterns · style — but follow §Coding's other rules (errors · resources · external input, etc.) regardless of size. If the existing way differs from §Coding, report it.
    - For structure (file · module layout, type splits), follow the existing one unless the task says to change it.
  - 이유: in this project the shared convention outranks existing code (user decision). But mixing styles inside one function is hard to read, and matching structure too would bloat the task diff with changes outside the task.

## Coding

### Design

- **Do not fix a non-obvious technical defect (concurrency · timing · flaky · performance · memory) by guessing or by tuning magic numbers · timing constants** — follow `docs/conventions/debugging-conventions.md` for when it applies and the procedure. (ADR-0038)
- **Before building UI that another screen probably has too — a time, a popup, a button, a failure notice — look for it in the table of `docs/conventions/README.md`, then in `src/components/ui/` and `src/lib/`.** If you build a shared part of a kind the table lacks, add a row in the same change.
- **A change to what a screen shows or does needs a basis, bug fixes included. Without one, leave the change out and report it.**
  - A basis is one of: the user's words that settle this look or behaviour · a screen of this app that does it in the same situation · a product that does it, with a link to its source or official doc · the settled behaviour this fix restores, with the place that settles it. An order to fix a fault does not settle how the fix looks. "Own technique" is no basis.
  - Coder: report one line per change — what is different · the words, screen or link itself. An ADR or rule number alone is not enough.
  - Reviewer: find these changes in the diff yourself. One that the coder's list lacks, or whose basis does not hold, is a finding.
- **Borrow only the pattern from external code.** If it must be copied as is, report the source and license before copying.
- **A third-party library goes behind a purpose interface if any one of the three below is "yes"; if all three are "no", just use it** — ① does it touch the outside (disk · network · process · OS · external service)? ② is it likely to change (RC · few maintainers · unsure of the choice)? ③ does its type spread to many places · many crates? The unit to wrap is the purpose, not the library — do not make a 1:1 thin wrapper. Do not wrap language standards · foundations (serde · tokio · React · Zustand) · pure helpers used in one place only. (`docs/tracking.md` T-61)

### Tests

- **A module cuts its external dependencies (Tauri · network · real processes) at a seam and has tests that run on their own** — a new module is built together with those tests. Code that calls an external dependency directly and blocks standalone runs is cut at a seam. (ADR-0012)
- **When you meet a structure that is hard to test, examine a plan to split it so it is testable and report it** — the user decides whether to split. (ADR-0012)

## Comments

### Criteria

- **Put an ADR anchor on code that breaks a decision (ADR) if edited without knowing it** — from newly written or edited code onward. The next session finds decisions from code with `rg "ADR-"`.
- **A new comment does not point to a TRD section (`TRD S<n> §…`)** — attach decisions as ADR anchors. Leave existing TRD references as they are (a hardened TRD does not change in content).

### Format

- **If a file as a whole has an invariant or responsibility boundary that the code does not show (automatic vs caller's responsibility, guaranteed vs best-effort), write it in the file head comment (Rust `//!`, TS: the first `//` comment of the file)** — when creating the file or changing that invariant. A contract that applies to one declaration only goes in that declaration's doc comment (Rust `///`, TS `/** */`), not the file head.
- **Write an ADR anchor at the start of a comment as `// ADR-NNNN` (4 digits)** — `: reason` may follow. The orphan-anchor check of `/engram-adr lint` catches only `ADR-NNNN` that follows `//` with only whitespace between.

### Protected items

- **Anchor forms** — in addition to the convention's criteria, treat `ADR-NNNN` (dashboard `docs/decisions/`), `FIX <number>` (review finding number) and step labels that `docs/` cites (`3-3 U4`) as anchors. Before deleting a step label, run `git grep -nF '<label>' -- docs`.

Former section names (cited elsewhere): Design = 「설계」, Comments = 「주석」.
