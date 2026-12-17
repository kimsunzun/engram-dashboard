# S37 TRD — Localized refusal lines on the PC connection surfaces (T-225)

- Status: draft 2 · 2026-12-17 (review round 1 fixes: operation carried with the refusal, the leave prompt on the same shape, `applied_failed` for every code, the two link-not-running refusals, the re-ask outcomes, input-only actions) · canonical ADRs: ADR-0373 (UI text in en + ko), ADR-0446 (failure reporting), S38 TRD D1 (English cause inside a translated head), command crate `CommandError` (`{code, args}` is the material wording is rebuilt from — `crates/engram-dashboard-command/src/error.rs`).
- Research: `../../research/error-message-wording-2026-12-17.md` (wording conventions). Code facts: survey of 2026-12-17 (this file §2 keeps only what the design needs).
- Tracking: T-225. Not in scope: T-204 / T-205 (own topic), the observed "Failed: INTERNAL: …" on the Remove confirm whose origin is unknown (§6 R1).

## 1. Scope

Every PC-link place that shows a daemon or bus refusal as text (survey table — Add, redial, Add-Cancel, Edit Save, Remove confirm and section line, the network switch, the LAN name, the methods card, the leave prompt, request cards and system questions, knock Ignore, Make a new ID key, the main-window approval popup). Today each shows `peers.failed` = "Failed: <CODE>: <detail>" (the leave prompt shows "<CODE>: <detail>"). After: a translated sentence that says which action did not happen and, where the code tells it, what to do; the daemon's English detail follows as the cause (no code prefix).

Non-goals: translating daemon detail texts; other surfaces (agent rows, chat, bands) — they already follow S38 D1; a frontend → app-log bridge.

## 2. Facts the design rests on

- The peer surfaces keep `BusCommandError` (`src/api/agentClient.ts`) — `code`, `retry`, `args` — until `useDaemonWait` / `useHumanAct` flatten it to `{kind:'failed', message}` (`src/components/ui/daemonWait.tsx` `WaitFailure`, `src/slots/settings/pcLink/peerUi.tsx` `act`). The leave path flattens again into `RunResult{message, label}` (`daemonWait.tsx` `runResult`), the methods card's `SaveResult` (`PcConnectionTab.tsx`) and the prompt's stored `phase.text` (`LeavePrompt.tsx` `failureText`). None of these carries which operation failed.
- The reply deadline (`CommandDeadlineError`) already ends on the no-answer lines. Frontend-made coded texts that do reach the failed line: `protocolClient.ts` `new Error('INTERNAL: a command reply with no outcome')` and `agentClient.ts` (a reply with no code becomes `INTERNAL`).
- `CONFLICT` covers unrelated causes. Two of them are "the link is not running" with different recoveries: `NOT_RUNNING` (`commands.rs` — the peer link was never installed: still starting, or failed to start; no switch turns it on) and `LINK_NOT_RUNNING` (`runtime.rs` — the switch or every connection method is off; folded into `CONFLICT` through `PeerError::Blocked`). `CommandError.args` exists for telling such cases apart ("the human wording is rebuilt from code + args"); the peer handlers set none today. Another code already uses args (`CONFLICT` `reasons` in the agent launch refusal) — args keys are per use.
- `peer.approve` whose apply failed after the request was consumed wraps any code (`INVALID_ARGUMENT` / `NOT_FOUND` / `CONFLICT` / `INTERNAL`) in "the request was approved and is used up, but applying it failed: …" (`commands.rs`). The UI shows it as a failed answer with a retry hint, or as `noLongerWaiting` for `NOT_FOUND` — both wrong: the answer was recorded and there is nothing to retry.
- A T-221 re-ask has three outcomes (`reasked_message`): asked again as a new request, the same change already waiting as another request, not asked again (refused).
- An approval answered in the OS dialog that ends as a re-ask or an apply failure is only logged (`approvals.rs` `answer_question`).
- A shown mutation refusal is not logged on the frontend (`peer.list` failures and late wait outcomes already are).
- The Edit dialog's Save sends `peers.rename` then `peers.setAddress`; a refusal of the second comes after the first was saved.

## 3. Design

### 3-1. Line shape (D1)
`<head> <action> <cause>` as one line, built **at render time** from structured data (ADR-0373 — a language switch re-renders it):
- head = which action did not happen, per operation (§3-5 map), in the UI language.
- action = by `code` + `args.reason` (§3-3); omitted when the code says nothing useful.
- cause = the daemon's detail text without the `CODE: ` prefix, inside the existing `bdi data-outside` (English in both languages — S38 D1). A frontend-made coded error is built as a coded error at its source (§3-2), so no `INTERNAL: ` prefix reaches the screen.
- The leave prompt renders the same line from the same data (today a raw string).
- A refusal is `console.warn`ed once, where it is first stored (not on each render, not again when the leave prompt re-shows it): `[pcLink] <op> refused: <CODE>: <detail>`.

### 3-2. Data shape (D2)
One type, `PeerRefusal = {op: PeerOp, code?: string, reason?: string, outcome?: string, detail: string}`, built once from the rejection by one converter used by both `useDaemonWait` and `useHumanAct`:
- `op` = the operation the caller named when it started the run (`PeerOp` — the §3-5 rows).
- `code` = `BusCommandError.code`; `reason` / `outcome` = `args.reason` / `args.outcome` when strings; `detail` = the message text after the `CODE: ` prefix.
- A plain `Error` with no code: `code` absent, `detail` = its text. The two frontend-made coded texts (§2) throw `BusCommandError` instead.
- `WaitFailure`'s failed kind, the peer `Notice`'s failed kind and `RunResult` / `SaveResult` carry `PeerRefusal` instead of a message string; the leave prompt's `phase` keeps the `PeerRefusal` (or the existing line key) and renders it. Callers that branched on message text branch on `code` / `reason`.

### 3-3. Action table (D3)
| code (reason) | head / action (en) |
|---|---|
| any code (`applied_failed`) | head replaced: "Your approval was recorded, but the change couldn't be applied." No action. Wins over every row below, in both NOT_FOUND branches (`act`'s `notFound`, `runResult`'s label). |
| `CONFLICT` (`reasked`, outcome `asked`) | head replaced: "Nothing was changed — this request would now do something else, so it was asked again." |
| `CONFLICT` (`reasked`, outcome `pending`) | head replaced: "Nothing was changed — the same change is already waiting as another request." |
| `CONFLICT` (`reasked`, outcome `not_asked`) | head replaced: "Nothing was changed — this request would now do something else, and it couldn't be asked again." |
| `CONFLICT` (`link_starting`) | "PC connection is starting or couldn't start — see the state at the top of this page." |
| `CONFLICT` (`link_off`) | "Turn on Connect with other PCs and a connection method, then try again." |
| `CONFLICT` (no reason) | none (the cause explains) |
| `INVALID_ARGUMENT` on an input surface (Add, Edit, LAN name, methods card) | "Check the value and try again." Elsewhere none. |
| `NOT_FOUND` where the operation has no own line | "It's no longer in the list." |
| `INTERNAL` | "Try again." |
| `TIMEOUT` / `OUTCOME_UNKNOWN` | unchanged — the existing no-answer lines |
| any other / no code | none |
Operation-specific lines that exist today (`noLongerWaiting`, `ignoreGone`, `alreadyRemoved`, `staysListed`, `removeNotSaved`) stay, except where `applied_failed` wins.

### 3-4. Daemon reasons (D4)
Peer refusals may carry `args: {reason: <word>, …}`. Vocabulary (documented in one comment on `refused()` in the daemon peer commands, mirrored as a TS union next to `PeerRefusal`):
- `link_starting` — the `NOT_RUNNING` refusal.
- `link_off` — `LINK_NOT_RUNNING`.
- `reasked` + `outcome` (`asked` | `pending` | `not_asked`) + `request` (the request id when there is one) — the T-221 re-ask.
- `applied_failed` — `peer.approve` whose apply failed after the request was consumed; on whatever code `refused()` gives.
No other refusal gets a reason in this stage. Wire: `args` is already in the contract; no protocol version change. The bus caller (an LLM) receives the same args (rule e).

### 3-5. Operation → head map (D5)
| `op` | head (en) | where shown |
|---|---|---|
| `add` | "Couldn't add the PC." | Add dialog |
| `redial` | "Couldn't try again." | Add dialog |
| `addCancel` | "Couldn't cancel adding the PC." | Add dialog |
| `rename` | "Couldn't rename the PC." | Edit dialog (first command) |
| `setAddress` | "Couldn't change the address." (when a rename was sent first and succeeded: "The name was saved, but the address couldn't be changed.") | Edit dialog |
| `remove` | "Couldn't remove the PC." | Remove confirm, Other PCs section line |
| `network` | "Couldn't change the setting." | the switch, LAN name, methods card, leave prompt |
| `answer` | "Couldn't send your answer." | request cards, system questions, approval popup |
| `ignore` | "Couldn't ignore the PC." | knock rows |
| `newKey` | "Couldn't make a new ID key." | This PC |
Korean under the same keys (ADR-0373).

### 3-6. OS-dialog approver (D6)
A question re-asked with outcome `asked` carries one leading sentence in its text: "Asked again — approving the earlier question would have done something else, so nothing was changed." (the daemon's question text, built like the other question texts). Outcomes `pending` / `not_asked` and an apply failure after an OS-dialog approval stay log-only in this stage (no question to carry it; hold H1).

## 4. Units
- U1 (daemon): `args.reason` vocabulary (§3-4); the re-ask sentence (§3-6). Tests assert the args per refusal and the sentence.
- U2 (frontend, after U1): `PeerRefusal` and its converter, the frontend-made coded errors (§3-2), the leave path, line rendering (§3-1), the tables (§3-3, §3-5), en + ko keys, the console line. Tests: the tests that assert raw "Failed:" text change to the new line; table tests per row; a language switch re-renders a stored refusal (incl. the leave prompt).
Build and tests green at the end of each unit.

## 5. Test plan
- Full regression (qa binding) for each unit; GUI measurement for U2 (a refusal on the Remove confirm, the Edit dialog, a request card and the leave prompt, in en and ko, and a switch between them).
- Mutation: drop `applied_failed` precedence → a test fails; drop the `reasked` outcome mapping → a test fails.

## 6. Risks
- R1: the observed Remove "INTERNAL" has no known source; candidates include the two frontend-made coded errors (§2). After U2 it shows "Couldn't remove the PC. Try again. <detail>" and the console line keeps code and detail; finding the source stays on T-225's tracking row.
- R2: the Korean screen still shows English causes (accepted default, S38 D1); the causes are written for agents (they name bus commands) — hold H2.

## 7. Decisions
- D1 line = translated head + action + English cause, built at render; code not shown (Win32 error-message guideline, Apple HIG Alerts; the app's own S38 D1 head + cause pattern). Rejected: hiding the cause behind a Details expander (no such control in the app) — the cause is the person's only diagnosis, since the frontend does not log to a file. This brings forward, for the PC-link surfaces only, what S38 D1 rejected as "not now" (per-code translation): here `code` + `args` already reach the frontend, so no new IPC seam is needed.
- D2 one `PeerRefusal` shape carried to every place that shows or stores a refusal, including the leave path (error.rs: never branch on message).
- D3 action table per code + reason; operation lines that exist stay; `applied_failed` wins.
- D4 four daemon reasons; others wait for a need.
- D5 head per operation, the Edit dialog's two commands told apart.
- D6 re-ask sentence only on a new question.
- Out of scope, tracked: the requesting agent has no path to read an approval's outcome (exists today; a new bus surface).

### Holds (default built, user asked at the closing report)
- H1 an OS-dialog approval that applied nothing or failed stays log-only (default) vs a visible outcome (a band or the next question). ADR-0446 rule a would call for feedback where the person acted.
- H2 the daemon's agent-oriented detail is shown as the cause as is (default) vs filtered or replaced on the person's screen.

## 8. Review record
