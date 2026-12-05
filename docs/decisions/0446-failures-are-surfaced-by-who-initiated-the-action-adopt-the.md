# ADR-0446: Failures are surfaced by who initiated the action — adopt the failure-reporting conventions

- Status: Accepted (2026-12-03, basis: user decision 2026-12-03 D11 on placement (decisions file of the S53 TRD review), the ADR and research inventory in the conventions document)
- Related: ADR-0134 (decision 4) · ADR-0138 · ADR-0180 (decisions 2 and 8) · ADR-0231 (decision 6, open point) · ADR-0270 (decision 4) · ADR-0276 · ADR-0277 · ADR-0281 (exception) · ADR-0283 (decisions 4 and 5, open points) · ADR-0287 · ADR-0302 (decisions 1 and 5) · ADR-0341 (decision 5) · ADR-0342 · ADR-0344 · ADR-0345 · ADR-0346 · ADR-0350 · ADR-0356 · ADR-0361 (decision 1) · ADR-0387 (decision 3, open point) · ADR-0443 (launcher exception) · `docs/reference/failure-reporting-conventions.md` · `docs/README.md` · `.claude/skill-bindings/implement.md` · `.claude/skill-bindings/review.md` · TRD `docs/process/S53-tray-only-launch/trd.md` §5-7 · §16

## Context
How a failure is shown to the person or the LLM was decided case by case, ADR by ADR — about fifteen decisions (ADR-0134, 0138, 0158, 0178, 0180, 0231, 0270, 0276, 0277, 0287, 0281, 0283, 0302, 0341, 0342, 0344, 0345, 0346, 0350, 0356, 0361, 0387). S53 added several new failure paths at once — a tray Start that fails, a setting write that fails, a launch start nobody waits for, a runtime UI build that fails because of a person's click or an LLM's request, the `engram-tray.exe` launcher — and each needed the same question answered. The decisions so far mostly agree on one split by who initiated the action; written down as one rule it can be followed instead of re-decided.

## Decision
1. **`docs/reference/failure-reporting-conventions.md` is the rule for how a failure is surfaced, decided by who initiated the action**:
   - a. A person who acted and is waiting (tray click, menu item, button, launching the app) → at that spot: no UI → a native OS box; UI → a band (`NoticeOverlay`) in the window in use.
   - b. An LLM or bus caller (`__engramCmd`, the daemon bus, the `engram` CLI) → an error reply to that caller + a log line; never a box, never focus.
   - c. Nobody waits (boot, sign-in autostart, reconnects) → a log line + a lasting signal (tray icon state, band) + the reason shown when the person next opens the UI; no box.
   - d. A modal or box only when the state never recovers without the user acting — necessary, not sufficient: with a window, such a state still goes on the band with its action there.
   - e. The person and the LLM get the same information, and a band button runs the same command the LLM calls.
   - A failure first caused by an LLM or background request is shown to the person on their next own open, not when the earlier request failed.
2. **Out of scope** (still decided case by case): the wording, whether and how to retry, and which recovery path a surface offers.
3. **Exceptions are listed in the document, each with its ADR**: ADR-0281 (with ADR-0270 decision 4 — the shell's registration refusal box) and the `engram-tray.exe` launcher (exit code only — ADR-0443). Known limit: framework-owned dialogs that cannot be suppressed (Tauri's release WebView2 modal). A new departure is added there with its ADR.
4. **Open points stay open**, recorded in the document: ADR-0231 decision 6, ADR-0283 decisions 4 and 5, ADR-0387 decision 3.
5. **Placement** (user decision): the document lives in `docs/reference/` and is linked from `docs/README.md`; `.claude/skill-bindings/implement.md` (TRD authoring) and `.claude/skill-bindings/review.md` (TRD and code review) point to it when a change touches a failure path; `CLAUDE.md` gets no per-rule line (its convention-check line already sends readers to `docs/reference/` first). A design that departs from it writes the reason in the TRD decision and goes to the user.

## Rejected alternatives
- **A per-rule line in `CLAUDE.md`.** The user chose the placement above with no `CLAUDE.md` line (D11, 2026-12-03 — no verbatim words recorded); `CLAUDE.md`'s existing line already makes `docs/reference/` the first place to check. weak — rejected directly by the user.
- **A modal or box for failures the person did not start at that moment** (background or LLM-caused). VS Code UX guidelines, Notifications: "Don't: Show a modal dialog for actions that are not explicitly initiated by the user"; "Do: Only use modal dialogs if you need immediate user interaction"; NN/g (show the error near its source, modals only for severe errors) in `docs/research/blocked-launch-error-display-practice-2026-10-18.md`. **weak** (convention only; applied by S2-D9, which was decided by this convention rather than by the user directly).

## Rationale
- User decision on placement (`user-decisions-2026-12-03.md` D11) and the one-ADR instruction there.
- Inputs: the ADR decisions listed in 「Context」 (per-rule evidence in the document's 「Evidence」), the research reports `docs/research/blocked-launch-error-display-practice-2026-10-18.md`, `multi-failure-problem-display-practice-2026-10-21.md`, `relink-and-error-popup-practice-2026-10-18.md`, `state-file-error-notice-practice-2026-10-05.md`, and the VS Code UX guidelines (Notifications).
- S53 applied it: S2-D9 (no box for an LLM-caused UI build failure), H3 (launch start failure = log + gray icon + reason on the next open), M27 (tray Start and setting write failures).

## Consequences / invariants
- A TRD that designs a failure path follows the document; a departure is a recorded TRD decision raised to the user, then an exception entry with its ADR.
- The document is the canonical text; this ADR records the adoption. The document's status line still reads "draft — ADR pending"; it is to be pointed at this ADR in a separate docs change.
- The existing ADRs keep their decisions; where they depart (the open points) the departure is listed, not reversed, until a decision is made for each.
