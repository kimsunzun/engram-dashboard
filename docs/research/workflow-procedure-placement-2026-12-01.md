# Where workflow procedures belong in an agent-driven repo

- Status: light research (single collector, main-session grounding; no cross-family review) · 2026-12-01 · question raised while dissolving `docs/handbook/` (S46, `docs/process/S46-docs-cleanup/README.md`). Decision: pending (user).
- Question: a procedure such as `docs/handbook/branch-commit.md` (topic number, branch name, commit title, push → CI green → `--no-ff` merge without checkout) — doc, always-loaded instruction file, on-demand skill, script/hook/CI, or CONTRIBUTING-style guide?

## Conclusion
A multi-step procedure is a workflow, not a document: the vendors place it in an on-demand skill, put its deterministic steps in scripts, and enforce must-hold rules with hooks/CI. The always-loaded file keeps only short rules and the trigger; prose keeps rationale and the manual fallback. Mature OSS projects pair a prose maintainer guide with a tool that performs the routine steps.

## Findings
| # | Claim | Source | Grounding | Confidence |
|---|---|---|---|---|
| 1 | CLAUDE.md is for facts needed every session; "If an entry is a multi-step procedure or only matters for one part of the codebase, move it to a skill or a path-scoped rule instead." | https://code.claude.com/docs/en/memory | supported (raw page re-checked by main) | likely |
| 2 | "Claude treats CLAUDE.md files and auto memory as context. They aren't enforced configuration. To block an action regardless of what Claude decides, use a PreToolUse hook instead." | same | supported (raw re-checked) | likely |
| 3 | Trigger: "You paste the same playbook or multi-step procedure into chat for the third time — Capture it as a skill"; skills = "Reusable content, reference docs, repeatable tasks" (e.g. `/deploy` runs a deployment checklist); hooks = automation that must run on every matching event. | https://code.claude.com/docs/en/features-overview | supported (raw re-checked) | likely |
| 4 | `@import` does not save context (imported files load with the CLAUDE.md); a doc pointer from CLAUDE.md is an accepted but weaker pattern (official example `@docs/git-instructions.md`). | memory page | supported (collector raw) | likely |
| 5 | Skills with side effects (e.g. `/commit`, `/deploy`) can be user-invoked only (`disable-model-invocation: true`). | https://code.claude.com/docs/en/skills | collector saw a summarizer output — original not checked | uncertain |
| 6 | Codex: skills are "the authoring format for reusable workflows"; AGENTS.md is short rules (32 KiB default cap), lint left to CI. | Codex docs (skills, AGENTS.md) | summarizer output — original not checked | uncertain |
| 7 | OSS pattern: prose guide + tool for routine steps — Node.js (`git-node land`, manual fallback documented), Rust (`start-release.py` for production steps), Kubernetes (`krel`). | nodejs/node collaborator-guide.md · forge.rust-lang.org release/process · kubernetes/sig-release | summarizer output — original not checked | uncertain |
| 8 | SRE Workbook: procedure docs are "essentially pseudocode" → automate, but do not transcribe a human workflow literally. | https://sre.google/workbook/eliminating-toil/ | summarizer output — original not checked | uncertain |

In-house precedent: `engram-adr` already splits "deterministic script + thin judgment" — its ADR numbering is the same problem as picking `S<n>`.

## Implication for this repo (main-session inference, one step less certain)
- `branch-commit.md` fits a skill (global skeleton + `.claude/skill-bindings/` project values, the user's skill-format) with scripts for numbering and the checkout-free merge; CLAUDE.md keeps the short rules and when to call it; the merge step is user-invoked.
- `documentation-system.md` is document rules → folds into `docs/README.md`.

## Gaps
No cross-family review (light). Codex skills-vs-AGENTS.md comparison not found. Anthropic blog "Steering Claude Code" not read. Collector notes: C:/Users/kimsunzun/AppData/Local/Temp/claude/84f3b99300f99da6/3fe4016a-7bc1-4f46-9640-3b06b2de6e65/scratchpad/research-workflow/workflow-placement-collect-1.md (scratch).
