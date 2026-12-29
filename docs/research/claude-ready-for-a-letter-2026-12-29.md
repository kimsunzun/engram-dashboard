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

## Not verified

- codex: it sends `OSC 7501;state=idle` by itself (`osc-7501-through-conpty-2026-12-28.md`, S92); whether a letter written then is submitted was not tried.
- Our real daemon, MCP server and hooks; a loaded PC; other claude versions; a title switched off by the user; other start dialogs.
- Later `✳` titles: claude also shows `✳` while a question waits for the person, so only the first one after a start means "ready".

Scripts and recordings are on the measuring PC only: `.claude/handoff/attachments/t28-claude-ready` of worktree wt2 (not tracked).
