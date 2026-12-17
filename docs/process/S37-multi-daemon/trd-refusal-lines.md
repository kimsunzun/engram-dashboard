# S37 TRD — Localized refusal lines on the PC connection surfaces (T-225)

- Status: Implemented · draft 4 · 2026-12-17 (review round 3 fixes: link_off from the saved settings, one log owner per path, `peerCall` keeps the rejection; draft 3: review round 2 fixes: the op tagged at the command call, network ops split, line keys instead of translated labels, a neutral failure in the shared wait, the link-down reasons from a typed source, a reply with no outcome as no answer, one logger; draft 2: round 1 fixes).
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
`<head> <action> <cause>` as one line, built **at render time** from structured data (ADR-0373 — a language switch re-renders it, including in the leave prompt):
- head = which action did not happen, per operation (§3-5), in the UI language.
- action = by `code` + reason (§3-3); omitted when the code says nothing useful.
- cause = the daemon's detail text without the `CODE: ` prefix, inside the existing `bdi data-outside` (English in both languages — S38 D1).
- A refusal is `console.warn`ed once, by one owner per path: the shared wait logs when a run goes through it (`useDaemonWait.run` — every `act` with a wait does); `act` logs only on its direct path (no wait). Line: `[<tag or wait>] refused: <CODE>: <detail>` — the prefix comes from the tag, so the shared wait prints no pcLink word. The unmount logger (`logLate`) no longer repeats a refusal already logged, and keeps logging a late no-answer with its cause (timeout or transport text) as today.

### 3-2. Data shape (D2)
- **Shared wait stays neutral.** `src/components/ui/daemonWait.tsx` is app-wide; its failed kind carries `Refusal = {code?: string, args?: Record<string, unknown>, detail: string, tag?: string}`, not a pcLink type. One converter builds it from a rejection: `BusCommandError` → `code`, `args`, `detail` = message without the prefix; a plain `Error` → `detail` = its text; `tag` = the tag the rejection carries (below).
- **The op is tagged at the command call, not at run start.** PC-link code calls each peer command through one wrapper, `peerCall(op, () => …)`, which rethrows **the same rejection object** (same class and values — `BusCommandError`, `OutcomeUnknownError` and the `instanceof` / `code` branches keep working) with a `tag` property added; a non-object rejection is wrapped in an `Error` with the same text. `act` / `ActOn` take the op as an argument (one `peer.setNetwork` serves three ops). Call sites: 6 direct (Add ×3, Edit ×2, Remove confirm) and 7 through `act`. A run that sends two commands (Edit Save) therefore reports the one that failed; Edit tags its second call `setAddressAfterRename` when its first call (rename) succeeded.
- **Labels are line keys.** `RunLabels`, `RunResult.label` and `SaveResult.label` hold i18n keys (e.g. `pcLink.noAnswerRemove`), not translated strings; `RunResult` / `SaveResult` failures hold the `Refusal`. The leave prompt's `phase` keeps the key or the `Refusal` and renders it.
- **pcLink reads it.** A pcLink renderer turns `Refusal` into the line: `tag` as `PeerOp` (§3-5), `args.reason` / `args.reask` checked against the known vocabulary (§3-4); an unknown op, reason or pair renders as "no reason" with the generic head `Couldn't finish that.` and keeps the cause.
- **A reply with no outcome is no answer.** `protocolClient.ts`'s reply that holds neither `Ok` nor `Err` rejects with `OutcomeUnknownError` (the existing no-answer path) instead of a plain `INTERNAL` error — the command may have been applied. `agentClient.ts`'s code-less `Err` stays `INTERNAL` (a refusal did arrive).

### 3-3. Action table (D3)
| code (reason) | head / action (en) |
|---|---|
| any code (`applied_failed`) | head replaced: "Your approval was recorded, but the change couldn't be applied." No action. Wins over every row below, in both NOT_FOUND branches (`act`'s `notFound`, `runResult`'s label). |
| `CONFLICT` (`reasked`, reask `asked`) | head replaced: "Nothing was changed — this request would now do something else, so it was asked again." |
| `CONFLICT` (`reasked`, reask `pending`) | head replaced: "Nothing was changed — the same change is already waiting as another request." |
| `CONFLICT` (`reasked`, reask `not_asked`) | head replaced: "Nothing was changed — this request would now do something else, and it couldn't be asked again." |
| `CONFLICT` (`link_off`) | "Turn on Connect with other PCs and a connection method, then try again." |
| `CONFLICT` (`link_down`) | "PC connection isn't running right now." |
| `CONFLICT` (no reason) | none (the cause explains) |
| `INVALID_ARGUMENT` on an input op (`add`, `rename`, `setAddress`, `setAddressAfterRename`, `lanName`, `methods`) | "Check the value and try again." Other ops: none. |
| `NOT_FOUND` where the op has no own line | "It's no longer in the list." |
| `INTERNAL` | "Try again." |
| `TIMEOUT` / `OUTCOME_UNKNOWN` / no outcome | unchanged — the existing no-answer lines |
| any other / no code | none |
Operation-specific lines that exist today (`noLongerWaiting`, `ignoreGone`, `alreadyRemoved`, `staysListed`, `removeNotSaved`) stay, except where `applied_failed` wins.

### 3-4. Daemon reasons (D4)
Peer refusals may carry `args: {reason: <word>, …}`, set from typed sources only (never from message text — error.rs). Vocabulary (one comment on `refused()` in the daemon peer commands; a TS union next to the pcLink renderer):
- `link_off` — the link is not running and the **saved settings** have the switch off or every connection method off.
- `link_down` — the link is not running for any other reason while the saved settings would run it: never installed (`NOT_RUNNING`, built directly as a `CommandError` in the peer commands — the args go on there), endpoint in error, stopped by the peer status, restarting after a settings change, the actor gone, or the link stopping (`refuse_if_stopped`). `LINK_NOT_RUNNING` and the stopping refusal today travel as `PeerError::Blocked(String)` shared with unrelated refusals; they become one `PeerError` variant whose kind (off / down) is decided from the saved settings where it is raised (not from `EndpointView`, whose `Off` also covers status stops and restarts). Order: the link stopping or the actor gone → `link_down` whatever the settings; no saved settings (`Published.network` is `None`) → `link_down`; only then the settings decide. The English detail of the two kinds differs the same way — the down text does not tell the caller to turn the switch on.
- `reasked` + `reask` (`asked` | `pending` | `not_asked`) + `request` (the request id when there is one) — the T-221 re-ask, one per `reasked_message` branch.
- `applied_failed` — `peer.approve` whose apply failed after the request was consumed; on whatever code `refused()` gives.
No other refusal gets a reason in this stage. Wire: `args` is already in the contract; no protocol version change. The bus caller (an LLM) receives the same args (rule e).

### 3-5. Operation → head map (D5)
| `op` | head (en) | first shown at |
|---|---|---|
| `add` | "Couldn't add the PC." | Add dialog |
| `redial` | "Couldn't try again." | Add dialog |
| `addCancel` | "Couldn't cancel adding the PC." | Add dialog |
| `rename` | "Couldn't rename the PC. Nothing was changed." | Edit dialog |
| `setAddress` | "Couldn't change the address." | Edit dialog |
| `setAddressAfterRename` | "The name was saved, but the address couldn't be changed." | Edit dialog |
| `remove` | "Couldn't remove the PC." | Remove confirm, Other PCs section line |
| `networkSwitch` / `lanName` / `methods` | "Couldn't change the setting." | the switch / LAN name / methods card |
| `answer` | "Couldn't send your answer." | request cards, system questions, approval popup |
| `ignore` | "Couldn't ignore the PC." | knock rows |
| `newKey` | "Couldn't make a new ID key." | This PC |
The leave prompt shows the line of whatever run it waited for, any op. Korean under the same keys (ADR-0373).

### 3-6. OS-dialog approver (D6)
A question re-asked with reask `asked` carries one leading sentence in its text: "Asked again — approving the earlier question would have done something else, so nothing was changed." (the daemon's question text, built like the other question texts). `pending` / `not_asked` and an apply failure after an OS-dialog approval stay log-only in this stage (no question to carry it; hold H1).

## 4. Units
- U1 (daemon): the `PeerError` variant for the link-not-running refusal and the `args` vocabulary (§3-4); the re-ask sentence (§3-6). Tests assert the args per refusal (incl. off vs down by endpoint state) and the sentence.
- U2 (frontend, after U1): the neutral `Refusal` and its converter, `peerCall` tagging, line keys for labels, the no-outcome reply as no answer (§3-2), the leave path, line rendering (§3-1), the tables (§3-3, §3-5), en + ko keys, the console line. Tests: the tests that assert raw "Failed:" text change to the new line; table tests per row; a language switch re-renders a stored refusal (incl. the leave prompt).
Build and tests green at the end of each unit.

## 5. Test plan
- Full regression (qa binding) for each unit; GUI measurement for U2 (a refusal on the Remove confirm, the Edit dialog, a request card and the leave prompt, in en and ko, and a switch between them).
- Mutation: drop `applied_failed` precedence → a test fails; drop the `reasked` outcome mapping → a test fails.
- `protocolClient`: a reply with no outcome rejects with `OutcomeUnknownError` and keeps its message text; a valid `Err` still gives `BusCommandError` (shared decoder; `agentClient.ts`'s list of `OutcomeUnknownError` sources gains the case).
- Daemon: link_off vs link_down by saved settings, including a restart and a status stop with the switch on (→ down).

## 6. Risks
- R1: the observed Remove "INTERNAL" has no known source; candidates include the two frontend-made coded errors (§2; the no-outcome one becomes no answer). After U2 it shows "Couldn't remove the PC. Try again. <detail>" and the console line keeps code and detail; finding the source stays on T-225's tracking row.
- R2: the Korean screen still shows English causes (accepted default, S38 D1); the causes are written for agents (they name bus commands) — hold H2.

## 7. Decisions
- D1 line = translated head + action + English cause, built at render; code not shown (Win32 error-message guideline, Apple HIG Alerts; the app's own S38 D1 head + cause pattern). Rejected: hiding the cause behind a Details expander (no such control in the app) — the cause is the person's only diagnosis, since the frontend does not log to a file. This brings forward, for the PC-link surfaces only, what S38 D1 rejected as "not now" (per-code translation): here `code` + `args` already reach the frontend, so no new IPC seam is needed.
- D2 a neutral `Refusal` in the shared wait, the op tagged at each command call by pcLink, labels as line keys; carried to every place that shows or stores a refusal, including the leave path (error.rs: never branch on message). A reply with no outcome is no answer.
- D3 action table per code + reason; operation lines that exist stay; `applied_failed` wins.
- D4 four daemon reasons from typed sources (a `PeerError` variant for link-not-running); others wait for a need.
- D5 head per operation; the three network controls and the Edit dialog's two commands are separate ops.
- D6 re-ask sentence only on a new question.
- Out of scope, tracked: the requesting agent has no path to read an approval's outcome (exists today; a new bus surface).

### Holds (default built, user asked at the closing report)
- H1 an OS-dialog approval that applied nothing or failed stays log-only (default) vs a visible outcome (a band or the next question). ADR-0446 rule a would call for feedback where the person acted.
- H2 the daemon's agent-oriented detail is shown as the cause as is (default) vs filtered or replaced on the person's screen.

## 8. Review record

- PRD+TRD review passed 2026-12-17 · full (Claude lead + Codex) · round 4 PASS on d649d472 (round-4 recommendations R4-1 / R4-2 applied by main after).
