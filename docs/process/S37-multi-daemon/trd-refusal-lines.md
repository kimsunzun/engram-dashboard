# S37 TRD — Localized refusal lines on the PC connection surfaces (T-225)

- Status: draft 1 · 2026-12-17 · canonical ADRs: ADR-0373 (UI text in en + ko), ADR-0446 (failure reporting), S38 TRD D1 (English cause inside a translated head), command crate `CommandError` (`{code, args}` is the material wording is rebuilt from — `crates/engram-dashboard-command/src/error.rs`).
- Research: `../../research/error-message-wording-2026-12-17.md` (wording conventions). Code facts: survey of 2026-12-17 (this file §2 keeps only what the design needs).
- Tracking: T-225. Not in scope: T-204 / T-205 (own topic), the observed "Failed: INTERNAL: …" on the Remove confirm whose origin is unknown (§6 R1).

## 1. Scope

Every PC-link place that shows a daemon or bus refusal as text (survey table — Add, redial, Add-Cancel, Edit Save, Remove confirm and section line, the network switch, the LAN name, the methods card, the leave prompt, request cards and system questions, knock Ignore, Make a new ID key, the main-window approval popup). Today each shows `peers.failed` = "Failed: <CODE>: <detail>" (the leave prompt shows "<CODE>: <detail>"). After: a translated sentence that says which action did not happen and, where the code tells it, what to do; the daemon's English detail follows as the cause (no code prefix).

Non-goals: translating daemon detail texts; other surfaces (agent rows, chat, bands) — they already follow S38 D1; a frontend → app-log bridge.

## 2. Facts the design rests on

- The peer surfaces keep `BusCommandError` (`src/api/agentClient.ts`) — `code`, `retry`, `args` — until `useDaemonWait` / `useHumanAct` flatten it to `{kind:'failed', message}` (`src/components/ui/daemonWait.tsx` `WaitFailure`, `src/slots/settings/pcLink/peerUi.tsx` `act`). Plain `Error`s (shell link texts, `protocolClient` deadline text) have no code.
- `CONFLICT` covers unrelated causes (link not running, already trusted, name in use, T-221 re-ask, list changed outside); the code alone does not tell them apart. `CommandError.args` exists for that ("the human wording is rebuilt from code + args"); the peer handlers set none today.
- `peer.approve` whose apply failed after the request was consumed returns `refused(e)`'s code — a `NOT_FOUND` there is shown as `noLongerWaiting`, which is wrong (the request was used up).
- An approval answered in the OS dialog that ends as a T-221 re-ask (or an apply failure) is only logged (`approvals.rs` `answer_question`); the re-asked question carries no sign that it is a re-ask.
- A shown refusal is not logged anywhere on the frontend.

## 3. Design

### 3-1. Line shape (D1)
`<head>. <action> <cause>` rendered as one line:
- head = what did not happen, per operation, in the UI language: "Couldn't add the PC." · "Couldn't save the changes." · "Couldn't remove the PC." · "Couldn't change the setting." · "Couldn't send your answer." · "Couldn't ignore the PC." · "Couldn't make a new ID key." · "Couldn't try again." (redial). Korean under the same keys.
- action = by `code` (+ `args.reason`), §3-3; omitted when the code says nothing useful.
- cause = the daemon's detail text without the `CODE: ` prefix, inside the existing `bdi data-outside` (English in both languages — S38 D1). A plain Error's text is the cause as is.
- The leave prompt uses the same line (today raw).
- Each shown refusal is also `console.warn`ed once with code and detail (`[pcLink] <operation> refused: <CODE>: <detail>`).

### 3-2. Data shape (D2)
`WaitFailure` / the peer `Notice` `failed` kind carry `{code?: string, reason?: string, detail: string}` instead of `message`. `code` = `BusCommandError.code`; `reason` = `args.reason` when it is a string; `detail` = the message text after the `CODE: ` prefix. No other consumer of `WaitFailure` loses information (callers that branched on `message` text move to `code`).

### 3-3. Action table (D3)
| code (reason) | action (en) |
|---|---|
| `INVALID_ARGUMENT` | "Check the value and try again." |
| `CONFLICT` (`not_running`) | "Turn on PC connection, then try again." |
| `CONFLICT` (`reasked`) | head replaced: "Nothing was changed — this request now does something else, so it was asked again." |
| `CONFLICT` (no reason) | none (the cause explains) |
| `NOT_FOUND` where the operation has no own line | "It's no longer in the list." |
| `INTERNAL` | "Try again. If it keeps failing, check the daemon log." |
| `TIMEOUT` / `OUTCOME_UNKNOWN` | unchanged — the existing no-answer lines |
| any other / no code | none |
Operation-specific lines that exist today (`noLongerWaiting`, `ignoreGone`, `alreadyRemoved`, `staysListed`, `removeNotSaved`) stay as they are.

### 3-4. Daemon reasons (D4)
The daemon sets `args: {reason: "<word>"}` on: the `NOT_RUNNING` refusal (`not_running`), the T-221 re-ask (`reasked`, plus `request` = the new request id when there is one), and `peer.approve` whose apply failed after the request was consumed (`applied_failed`). The frontend treats `applied_failed` + `NOT_FOUND` as a failure ("Couldn't apply the approved change." + cause), not as `noLongerWaiting`. No other refusal gets a reason in this stage. Wire: `args` is already in the contract; no protocol version change.

### 3-5. OS-dialog approver (D5)
A question re-asked by T-221 carries one leading sentence in its text: "Asked again — approving the earlier question would have done something else, so nothing was changed." (daemon question text, English and Korean per the daemon's existing question text handling). An apply failure after an OS-dialog approval stays log-only in this stage (no channel to the approver; tracked).

## 4. Units
- U1 (daemon): `args.reason` on the three refusals (§3-4); the re-ask sentence (§3-5). Tests: commands.rs / approvals tests assert the args and the sentence.
- U2 (frontend, after U1): data shape (§3-2), line shape (§3-1), table (§3-3), en + ko keys, the `applied_failed` mapping, the console line. Tests: the survey's list of tests that assert raw "Failed:" text change to the new line; new table tests per code.
Build and tests green at the end of each unit.

## 5. Test plan
- Full regression (qa binding) for each unit; GUI measurement for U2 (a refusal on the Remove confirm, the Edit dialog and a request card, in en and ko).
- Mutation: the reason mapping (drop `reasked` → the re-ask head must fail a test).

## 6. Risks
- R1: the observed Remove "INTERNAL" has no known source (the handler cannot answer it). U2's line shows it as "Couldn't remove the PC. Try again. If it keeps failing, check the daemon log. <detail>" — truthful whatever the source; finding the source stays on T-225's tracking row.
- R2: the Korean screen still shows English causes (accepted default, S38 D1).

## 7. Decisions
- D1 line = translated head + action + English cause; code not shown (Win32 error-message guideline, Apple HIG Alerts; the app's own S38 D1 head + cause pattern). Rejected: hiding the cause behind a Details expander (no such control in the app; Chrome's pattern) — the cause is the only diagnosis the person has, since the frontend does not log to a file.
- D2 carry `code` / `reason` / `detail` instead of a flat message (error.rs: never branch on message).
- D3 action table per code; operation lines that exist stay.
- D4 three daemon reasons only; others wait for a need.
- D5 re-ask sentence in the re-asked question; apply failure after an OS-dialog approval stays log-only.

## 8. Review record
