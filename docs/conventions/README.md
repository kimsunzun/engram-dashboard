# Conventions — which rule file to read

The shared rules of this repository. Read the file for what you are touching before you design, write or review it. Code comments cite rules by file name and number, so keep both when editing.

| You are touching | Read |
|---|---|
| Any dialog or popup | `settings-ui-conventions.md` rules 7, 11, 12 (asks before leaving, one at a time, a press outside does nothing) · `ui-rules.md` R7, R15, R16, R18–R23 |
| A settings page | `settings-ui-conventions.md` |
| A control that waits for the daemon, on any screen | `settings-ui-conventions.md` rule 6 (shared piece `src/components/ui/daemonWait.tsx`) |
| A notice band | `ui-rules.md` R14 (shared piece `src/components/layout/NoticeBand.tsx`) |
| Telling someone that something failed | `failure-reporting-conventions.md` |
| Any other UI behaviour | `ui-rules.md` (what Engram settled) → `ui-conventions.md` (what other apps do, with sources) |
| UI wording | `CLAUDE.md` 「Language」 — no rule file yet |
| A log line | `logging-conventions.md` |
| A command agents call | `llm-command-conventions.md` |
| A flaky, slow, racing or leaking defect | `debugging-conventions.md` |
| Code and comments in general | `../../.claude/skill-bindings/code-conventions.md` |

A new rule goes into the file of its area; a new area gets its own file and a line here.
