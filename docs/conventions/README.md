# Conventions — which rule file to read

The shared rules of this repository. Read the file for what you are touching before you design, write or review it. Code comments cite rules by file name and number, so keep both when editing.

| You are touching | Read |
|---|---|
| Any dialog or popup | `settings-ui-conventions.md` rules 7, 11, 12 (what leaving asks, one at a time, a press outside does nothing) · `ui-rules.md` R7, R15, R16, R18–R25, R28, R29, R34 |
| A small window of its own (a light window) | `ui-rules.md` R60 |
| A new or reworked screen, or how one looks | `ui-rules.md` 「How a screen change is worked」 first, then R26, R27, R30, R34, R56, R57 |
| A settings page | `settings-ui-conventions.md` · `ui-rules.md` R26, R31–R33, R37, R38, R47, R53–R58 (shared pieces `src/components/ui/SettingsParts.tsx`) |
| A control that waits for the daemon, on any screen | `settings-ui-conventions.md` rules 3, 5, 6 (shared pieces `src/components/ui/daemonWait.tsx`; for a setting `src/slots/settings/useSettingSend.ts`) — a failure is said by them, write no words of your own |
| A notice band | `ui-rules.md` R14 (shared piece `src/components/layout/NoticeBand.tsx`) |
| Telling someone that something failed, or anything in passing | `ui-rules.md` R63 (popup, band, field or dialog; shared piece `src/components/ui/PassingNotice.tsx`, raised through `noticeQueue.ts`) · `failure-reporting-conventions.md` |
| A time on the screen ("3 minutes ago", a countdown, a clock) | `ui-rules.md` R64 (shared pieces `src/components/ui/TimeText.tsx`, `src/lib/timeWords.ts`) |
| Any other UI behaviour | `ui-rules.md` (what Engram settled) → `ui-conventions.md` (what other apps do, with sources) |
| UI wording | `CLAUDE.md` 「Language」 — no rule file yet |
| A log line | `logging-conventions.md` |
| A command agents call | `llm-command-conventions.md` |
| A flaky, slow, racing or leaking defect | `debugging-conventions.md` |
| Code and comments in general | `../../.claude/skill-bindings/code-conventions.md` |

A new rule goes into the file of its area; a new area gets its own file and a line here.
