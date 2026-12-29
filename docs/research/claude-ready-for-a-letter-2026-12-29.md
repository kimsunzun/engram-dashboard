# When does a freshly started claude terminal take a letter?

Measured 2026-12-29 for tracking T-28. claude 2.1.354, `--model haiku`, Windows 11 build 26200, in-box ConPTY at 80×24, 20 model turns. Our MCP server, hooks, prompt file and daemon were left out. Letters were written with the daemon's bytes: the text, then `\r` 500 ms later.

## Conclusion

The first title that starts with `✳ ` (U+2733 and a space, OSC 0) says that claude takes input. A letter written then was submitted in 7 of 7 runs; a letter written at process start, as today, in 0 of 4. It is also the only sign tested that stays away while a start dialog is open.

## Letters

| The letter is written at | Runs | Submitted | Otherwise |
|---|---|---|---|
| process start (today) | 4 | 0 | the text stands whole in the input box; a second Enter at 4.5 s submitted it (tried once) |
| first title `claude` | 3 | 2 | same |
| `CSI ?2004h` | 4 | 4 | |
| input box drawn (`❯`) | 1 | 1 | |
| first `✳ ` title | 7 | 7 | 3 plain, 2 resumed, 1 with an MCP server that takes 3 s, 1 with a 2.3 KB letter |
| claude's OSC 7501 probe, 1 - 8 ms after `✳` | 1 | 1 | |
| `✳` + 1 s, + 3 s | 2 | 2 | |
| process start, Enter 500 ms after the text shows on the screen | 2 | 2 | a long letter shows only as `[Pasted text #1 +41 lines]`, so this is no general rule |

Cause (inference, fits every run): claude reads no input until about when it sends `?2004h`. Text and Enter that wait until then arrive in one read, and the Enter counts as pasted text. An Enter 104 ms or more before `?2004h` failed every time, one 15 ms before it or later worked every time.

`✳` came 841 to 1,615 ms after the start in normal starts. An MCP server that takes 3 s did not delay it.

## Start dialogs

While the trust question or the bypass-permissions warning is open, `?2004h`, the probe and a `❯` all appear, but the title stays `claude` (no `✳` in 8 s and 6 s). A letter written 1 s after `?2004h` met the trust question: the text was ignored and the Enter took the default, "No, exit", so claude ended. **So Enter sent blindly after a time limit can end the agent.** A letter at process start left the question open.

A new folder below an already trusted one showed no trust question.

## What the reader of ADR-0579 would need

It reads the title already, but only tells "working" from "not working", and "not started yet" is "not working" too. For a letter it needs a second sign list for "ready", a mark per session that it was ready once, a way to wake the waiting letter, and a rule for when no sign comes.

## Addition of 2026-12-30: settings, and codex

Same PC, claude 2.1.354, codex-cli 0.180.0 (low effort), 11 model turns.

**claude, what switches the sign off.** With `CLAUDE_CODE_DISABLE_TERMINAL_TITLE=1` in the process environment (2 runs) or in the `env` block of a settings file (2 runs), and with the built-in plugin `cc-plugin-title-mark@builtin` disabled in the settings (2 runs), no `✳ ` title comes, and with the variable no other escape sequence tells a ready claude from an open start question. The variable is documented (https://code.claude.com/docs/en/env-vars), the plugin only as "the tab title's busy mark" (https://code.claude.com/docs/en/changelog, 2.1.333). A name, less traffic, the screen reader mode and reduced motion leave the sign (1 to 2 runs each).

**claude, order of the signs.** The working sign (◐ to ◓) never came before the first `✳ `: 27 older recordings, 2 starts with a first prompt, 1 resumed start with one. With a first prompt `✳ ` stands 73 to 107 ms before the turn starts; a letter written then was not tried.

**codex, letters.**

| The letter is written at | Runs | Submitted |
|---|---|---|
| first `state=idle` without an id (1.9 to 2.2 s after the start) | 4 | 4 |
| process start | 4 | 4, and then `working` comes first, no idle before it |

**codex, start dialogs.** No Enter was pressed; the last column is the highlighted choice.

| Dialog | Runs | OSC 7501 | What an Enter would take |
|---|---|---|---|
| trust in a folder (a new git repository) | 3 | `blocked` with an id | "Trust and continue", saved |
| update notice | 2 | `blocked` with an id | "Update now", runs npm |
| hooks to review | 1 | `blocked` with an id | "Review hooks" |
| sign-in | 1 | nothing | "Sign in with ChatGPT" |
| Windows sandbox setup (no `windows.sandbox` setting, folder not trusted) | 2 | **`idle` without an id** | "Set up default sandbox", asks for administrator rights |

A letter written at codex's process start is kept until codex is ready (by its source, `tui/src/startup_draft.rs` at 0.180.0, and 4 of 4 runs without a dialog). One that arrives while a question is open can answer it; one written at the first idle report can only meet the sandbox setup, which came 8 ms after that report. OSC 7501 exists since codex 0.163.0 (source tags compared).

**claude with only the mark switched off.** The title still goes from `claude` to `Claude Code` at 0.9 and 1.3 s, and stays `claude` for 6 s while the trust question is open (2 runs each). No letter was tried at that title.

## Not verified

- claude with the title or the mark switched off: no letter was tried.
- codex: long letters, resumed sessions, a first prompt.
- Our real daemon, MCP server and hooks; a loaded PC; other claude versions; a title switched off by the user; other start dialogs.
- Later `✳` titles: claude also shows `✳` while a question waits for the person, so only the first one after a start means "ready".

Scripts and recordings are on the measuring PC only: `.claude/handoff/attachments/t28-claude-ready` of worktree wt2 (not tracked).
