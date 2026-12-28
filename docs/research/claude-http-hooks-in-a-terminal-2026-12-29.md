# Do claude's http hooks tell that a terminal agent works? Measured 2026-12-29

- **Question:** can "Stop" ask first for a claude terminal agent (S92 stage B), by hooks in the `--settings` file we already pass?
- **How:** claude 2.1.354 (`--model haiku`) in a ConPTY (portable-pty 0.8.1, Windows build 26200), `--permission-mode bypassPermissions --session-id ... --system-prompt-snapshot off --settings <file>`, a local HTTP server logging every post. 13 short turns, each case once. One worker, no second reviewer.

**Verdict: yes, as advice.** No approval, no visible line. A turn that starts from a queued prompt or from a background shell that ended sends no start event.

## Results

| Point | Result |
|---|---|
| Fires in the terminal | Yes, for every event used but `SessionStart` (debug log: "HTTP hooks are not supported for SessionStart") |
| Variable in a header, listed in `allowedEnvVars` | Filled (`$VAR` and `${VAR}`); not listed = empty |
| Variable in the url | Never filled; in the port it makes the url invalid and a "Settings Warning" dialog blocks the start |
| Prompt | `UserPromptSubmit` about 50 ms after Enter |
| End | `Stop`; an API error sends `StopFailure` and no `Stop` |
| Esc during a command | `Interrupt` after 0.1 s (`source: user`), no `Stop`. One raw 0x1b byte is enough |
| Question to the person | `PreToolUse`, `PermissionRequest`, `Notification` about 6 s later, then `Stop` |
| Prompt queued during a turn | `UserPromptSubmit` at once with the old `prompt_id`. It is then either taken into the running turn (one `Stop`) or becomes a turn of its own with **no** `UserPromptSubmit`; its first event is `PreToolUse` (1.3 s later here) |
| Background shell ends | A new turn with **no** start event; `PostToolUse` and then `Stop` |
| `/exit` | `SessionEnd`, the process is gone 0.5 s later |
| Process killed | Nothing |
| Server answers after 2 s | Claude waits each time and shows "running ... hook"; nothing lost |
| Server down | The turn goes on, each failed hook prints an error line in the terminal, the event is lost |
| Child `claude -p` | Posts nothing: it does not get the parent's `--settings`. It sees the token in its environment |

`PostToolUse` and `SubagentStop` can come after `Stop`, so neither may mean "working". `MessageDisplay` came only 5 to 12 ms before `Stop`. Default timeouts by the documentation: 30 s for `UserPromptSubmit`, 600 s for most others.

## The terminal title says the same, and more

The raw output of the same runs holds claude's titles (OSC 0, rewritten by ConPTY). First character, in every run:

| State | Title starts with |
|---|---|
| Idle, after `Stop`, after Esc, after an API error | `✳` (U+2733) |
| Working | `◐` and `◑` (U+25D0, U+25D1) in turn |
| A question waits for the person | `✳` |
| A turn from a queued prompt, a turn after a background shell ended | `◐`, `◑`: both gaps of the hooks are covered |
| Before the first prompt line | `claude`, `Claude Code` without a sign |
| Exit (not when killed) | empty title |

Read from the raw stream in order, without times; claude's documentation does not name the glyphs. herdr's rule for claude (`claude.toml` at `fc0f99a5c`) matches U+25D0 - U+25D3, and braille for versions up to 2.1.227; orca and agent-deck read them too (stop-confirmation report, §4 and §5).

## Settings that worked (the same block for each event)

```json
{"hooks":{"UserPromptSubmit":[{"hooks":[{"type":"http","url":"http://127.0.0.1:<port>/hook","timeout":5,
  "headers":{"Authorization":"Bearer $HM_TOKEN"},"allowedEnvVars":["HM_TOKEN"]}]}]}}
```

An empty 200 answer is accepted.

Changelog: http hooks 2.1.63, `StopFailure` 2.1.78, `Interrupt` 2.1.335 (https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md); hooks: https://code.claude.com/docs/en/hooks

## Not measured

A real permission prompt · Esc while text streams, at a question or with a prompt queued · `/clear`, `/resume`, `--resume` · our mail arguments and the real daemon · proxy variables and managed hook policies.
