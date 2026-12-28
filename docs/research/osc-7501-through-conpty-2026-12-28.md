# Does OSC 7501 (program status) reach us through ConPTY? Measured 2026-12-28

- **Question:** can our app learn from the terminal stream that claude or codex is working, waiting or idle (S92: "Stop agent" asks only while the agent works)? Which apps use it = `stop-confirmation-and-working-signal-2026-12-28.md`.
- **How:** throw-away programs and the real CLIs (claude 2.1.354, codex 0.177.4) in a ConPTY opened with the flags of `pty.rs`, Windows build 26200, one or two short prompts per CLI. One worker, no second reviewer.

**Verdict**
- **Codex: usable now.** It needs no probe reply, and its reports pass our ConPTY unchanged.
- **Claude: not usable by simply answering the probe.** Windows' built-in ConPTY discards the reply and answers claude's follow-up query first. Two workarounds worked in tests: an early, re-encoded reply, or a newer `conpty.dll`.
- **Not confirmed live:** Esc for either CLI, and a real permission wait for either CLI.

**What did not go as planned**
- The one Esc I sent to claude did not interrupt the turn.
- Codex never showed an approval prompt. Its rollout says `approvals_reviewer: auto_review`, and I found no such key in `config.toml`.
- The codex 0.177.4 TUI attached to your already running 0.180.0 app-server daemon (its rollout says `cli_version 0.180.0`). My two codex prompts therefore ran inside that daemon. I did not stop or change it.

## 1. Format
Sources: [spec](https://www.superlogical.com/rex/docs/build/program-status), [codex](https://github.com/openai/codex/blob/50c90d2e9294930c2a5ee77eb106498f1e2a096e/codex-rs/tui/src/terminal_program_status.rs), [orca](https://github.com/stablyai/orca/blob/110fced48ef0f76cd26c84dee6c302b863ac9751/src/main/agent-hooks/README.md), [herdr](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/src/pane/osc.rs#L592), [claude docs](https://code.claude.com/docs/en/terminal-config), [changelog](https://github.com/anthropics/claude-code/blob/83819c4d3b6d1bb188b5056a7e06dd41c49e0fdf/CHANGELOG.md) (2.1.295, 2.1.326).

- **Report:** `ESC ] 7501 ; key=value:key=value ST`, where ST is `ESC \` or BEL.
- **States:** `idle|working|done|blocked|error`, plus `clear`, which removes the record and its children.
- **Other keys:** `kind=permission|question|auth`, `id` (a path; absent means the root record), `app`, `progress`, and `title`/`msg` in base64.
- **Rules:** each report replaces its whole record. The limit is 4096 bytes.
- **Probe:** `ESC]7501;?ST`. **Reply:** `ESC]7501;?:states=…:kinds=…ST`. The spec suggests sending `CSI c` right after the probe; if that is answered first, the protocol counts as unsupported.

## 2. ConPTY (Windows build 26200, same flags 0x2|0x4 as `pty.rs`)

| Direction | Sequence | Result |
|---|---|---|
| Out | OSC 7501, OSC 9;4 | Unchanged: both terminators, split writes, alt screen, 2.7 KB body |
| Out | OSC 0/2 (title) | Rewritten as `OSC 0…BEL`; quick successive titles are merged |
| Out | `CSI c` | Not passed on; conhost answers the child itself in about 1 ms (`ESC[?61;6;7;…c`) |
| In | Raw OSC 7501 or OSC 11 reply | **Discarded; the child gets nothing** |
| In | Reply as win32-input-mode keys, `ESC[0;0;<char>;1;0;1_` then `…;0;0;1_` per character | Arrives intact |

With key-down records only, repeated letters merge into repeat counts for a child that reads key events, so send down and up.

VS Code's bundled ConPTY 1.25 passes raw replies in, and passes `CSI c` and titles out unchanged.

## 3. The real CLIs

**Claude 2.1.354**
- It sends `ESC]7501;?BEL` about 1 s after start.
- These replies all gave `programStatus=no` in its debug log, and no reports: none, raw, encoded at 0 ms, encoded at 200 ms. An encoded reply at 2.5 s also gave no reports (no debug log for that run).
- An encoded reply sent **before** the probe, on seeing `ESC[?2004h` or the first `Claude Code` title, worked 5 of 5 times. Sent at spawn or at cmd's title it failed 6 of 6.
- On ConPTY 1.25 a raw reply at 0 ms worked. At 200 ms it failed, because the `CSI c` answer got there first.
- Sequence, all with `app=claude-code`:
  - `idle` → `working` → `done`
  - next prompt: `working` → `blocked:kind=question:msg=<base64 question text>` → `working`
  - `clear` when the console closes
- A tool also appeared as a child record (`id=xnqs7war3:title=…`).

**Codex 0.177.4**
- It sends no probe. Reports look like `ESC]7501;state=idle:app=codex ESC\`.
- Sequence: `idle` → `working` → `done` → `idle` at the next key press → `working` → `done`.
- The update dialog gives `blocked:…kind=question:id=startup/update`, then `clear` for that id.
- It sent no `clear` when the console closed.

## 4. What the person sees
Once the probe is answered, claude's title goes from `✳ Claude Code` to `Claude Code`; the docs confirm this. I saw no other visible change, and no reply text leaked into the input box. Anything that reads that glyph would stop working.

## What is lost in which state

| State | Claude | Codex |
|---|---|---|
| Esc | Unknown: a lone ESC does reach a test child, but claude kept working. Cause not found | Source and its tests say `idle`; not run |
| Crash or kill | Nothing sent; stays `working` | Nothing sent; stays `blocked` |
| Background work | Changelog: shows as `working`, with children listed | Source test: `done` while a background terminal still runs |
| Permission wait | We launch with `bypassPermissions`, so expect mostly `question` | Source: `blocked:permission`; orca saw it live on 0.179.0. Auto-review shows only `working` |

## What we need to build
- **Parser, in the daemon on raw PTY bytes:** handle chunk splits, both terminators and the 4096-byte cap. Keep records per id, ignore unknown keys, strip control characters, and treat `msg` as untrusted. Drop all records when the process exits.
- **Probe reply, also from the daemon:** a viewer may not be attached, and xterm would send it raw.
  - **Option A:** the early encoded reply. It is small, but relies on undocumented timing.
  - **Option B:** ship `conpty.dll` and `OpenConsole.exe`. The 7501 reply must go in before the `CSI c` answer. Our npm-shim path calls `CreatePseudoConsole` through the `windows` crate, so portable-pty's sideloading would not cover it.

## 5. Hooks fallback (read only)
- **Claude:** `type:"http"` takes `url`, `headers` and `allowedEnvVars`, and a failed connection does not block.
  - **Events:** `UserPromptSubmit`, `PermissionRequest`, `Notification`, `Stop`, `StopFailure`, and `Interrupt` (2.1.335 or later).
  - **Our side:** `materialize` already merges hook layers into the per-agent `--settings` file. We would add a built-in layer, a daemon endpoint and a token variable. I did not check that `hooks.rs` carries `http` handlers.
- **Codex:** I saw `command` and `mcp_tool` handlers and no `http` in the part of the enum I read, so it needs a small command that posts to the daemon. `hook_assembly.rs` already writes `-c hooks.*` with trust hashes, including `Interrupt`, but its rules are copied from codex 0.171.0.

## Not measured
- Esc → `idle` for both CLIs, and a live `blocked:permission`
- `error`, `auth`, subagents, background work, and `/exit`
- Launches with our mail/MCP arguments, `--resume`, or the real daemon
- The early reply on a loaded PC
