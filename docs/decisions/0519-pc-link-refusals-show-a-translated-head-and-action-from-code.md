# ADR-0519: PC-link refusals show a translated head and action from code and a typed reason, with the daemon detail as the cause

- Status: Accepted (2026-12-17, basis: T-225 TRD `docs/process/S37-multi-daemon/trd-refusal-lines.md`, PRD+TRD review full PASS) · partly replaced by ADR-0586 (decisions 1 and 3 on reasons and the shown cause)
- Related: ADR-0373 (UI text en + ko, translated at render) · ADR-0446 (failure reporting) · ADR-0394 (humans approve trust changes) · ADR-0518 · S38 TRD D1 · Amended by ADR-0586 (decisions 1 and 3 on reasons and the shown cause)

## Context
Every PC-link place that shows a daemon refusal (Add, Edit, Remove, the network controls, request answers, knock Ignore, new ID key, the approval popup, the leave prompt) showed the raw English text "Failed: <CODE>: <detail>". `CONFLICT` alone covers unrelated causes (link off, link down, already trusted, T-221 re-ask), and an approval whose apply failed after the request was consumed was shown as a failed answer to retry or as "no longer waiting". S38 TRD D1 had kept English causes inside a translated head and rejected per-code translation "not now", because the other surfaces receive plain strings; the PC-link surfaces already receive `BusCommandError` with `code` and `args`.

## Decision
1. A refusal line = a translated head saying which action did not happen (per operation) + an action chosen by `code` and a typed reason + the daemon's English detail as the cause, without the code prefix. It is built at render time from structured data, so a language switch re-renders it (incl. the leave prompt).
2. The shared wait (`src/components/ui/daemonWait.tsx`) carries a neutral `Refusal {code, args, detail, tag}`; PC-link tags the operation at each command call (`peerCall(op, …)`, same rejection object plus `tag`), so a run that sends two commands reports the one that failed. Labels are i18n keys, not translated strings. A reply with no outcome is "no answer", not a refusal.
3. The daemon sets `args.reason` from typed sources only (never from message text): `link_off` (saved settings have the switch or every method off), `link_down` (any other not-running state; the link stopping, the actor gone or no saved settings always count as down), `reasked` + `reask` (`asked` | `pending` | `not_asked`) + `request`, `applied_failed` (on any code). `LINK_NOT_RUNNING` and the stopping refusal become one `PeerError` variant. Other refusals carry no reason for now.
4. `applied_failed` wins over every other mapping: "Your approval was recorded, but the change couldn't be applied." with no retry action.
5. A question re-asked as a new request carries one leading sentence saying it was asked again and nothing was changed. Other OS-dialog outcomes (already pending, not asked again, apply failure) stay log-only (held — tracking).
6. A refusal is logged once per path (the shared wait when a run goes through it, `act` only on its direct path); a late no-answer keeps its cause in the unmount log.

## Rejected alternatives
- Hide the cause behind a Details expander (Chrome's pattern) — the app has no such control and the frontend does not log to a file, so the cause is the person's only diagnosis (code: no file log bridge in `src` / `src-tauri/src`).
- Map by `code` alone — `CONFLICT` covers unrelated causes with different recoveries (code: `commands.rs` `refused()`, `runtime.rs` `LINK_NOT_RUNNING`; review).
- Derive reasons by matching the daemon's message text — `CommandError` forbids branching on `message` (code: `error.rs`).
- Store translated strings (labels, the leave prompt's text) — they keep the old language after a switch (ADR-0373; review).
- Fix the operation when the run starts — the Edit dialog's Save sends two commands in one run (code: `EditPcDialog.tsx`; review).
- Decide `link_off` from `EndpointView::Off` — `Off` also covers status stops and restarts, so a person with the switch on would be told to turn it on (code: `runtime.rs`; review).

## Rationale
Wording conventions: Win32 "Error messages" (problem, cause, solution; no developer codes), Apple HIG Alerts (no "Error N" titles), VS Code and GitHub Desktop (a friendly sentence where known, raw detail kept) — `docs/research/error-message-wording-2026-12-17.md`. The head + cause shape is the app's own S38 D1 pattern; this ADR brings per-code translation forward for the PC-link surfaces only, where `code` + `args` already reach the frontend. Review: full (Claude lead + Codex), four rounds, PASS.

## Consequences / invariants
- New PC-link command calls go through `peerCall(op, …)`; a new `PeerOp` needs a head in en and ko.
- A new reason is added in the daemon vocabulary comment on `refused()` and the TS union together; an unknown reason renders as "no reason" with the cause kept.
- `daemonWait.tsx` stays free of PC-link types.
- The Korean screen still shows English causes (S38 D1); whether to filter the agent-oriented daemon wording is held (tracking).
