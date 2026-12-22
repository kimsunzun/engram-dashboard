# S70 — QA binding gaps

The qa bindings (`.claude/skill-bindings/qa.md` · `qa-verify.md`) and `scripts/launch-detached.ps1` had instructions that QA runs hit more than once: a gate that misses untracked files, commands that fail as written, and rules missing where the damage happened. This topic fixes those lines (user approval 2026-12-22), and the same kind of recurring gap in the implement · review · code-conventions bindings, the tracking-number rule and `CLAUDE.md` "Conventions first". No product behavior changes.

- Canonical ADR: none new · ADR-0451 (`daemon.stop` removed) is the basis for the restart-scene line.
- Tracking: T-217 (the `v0.5.0/feat/agent-harness-plugins` master merge re-applies its own binding edits on top of these files).
- PRD · TRD: none — wording and one script option pair, no new decision.
