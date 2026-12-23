# S72 TRD — Tray test follow-ups

Status: v2 · Implemented 2026-12-24 · ADRs touched: ADR-0306 (decision 3 — the title row stays blocked during the restore question — is replaced by D10), ADR-0484 and ADR-0518 (what the modal does with a press outside the box, D9), ADR-0276 · 0277 (notice layer), ADR-0456 (first-hide notice), ADR-0266 (platform boundary), ADR-0444 · 0460 (tray menu).

What to build was decided by the user in the hand test (2026-12-20 – 12-24), so there is no PRD. The quotes below are the requirements. Research: `docs/research/tray-followups-band-title-row-tray-clicks-2026-12-24.md` (R1) · `docs/research/disabled-cursor-modal-title-bar-tray-notice-2026-12-20.md` (R2).

## 1. Scope

| Unit | What | Requirement |
|---|---|---|
| U1 | Shared window, quit and sign-in functions leave `src-tauri/src/tray/`; one log line per show / hide of all windows; a real-daemon test of Quit during the daemon start | 「공용 커맨드? 그게 트레이에 있으면 안될것같은데」 |
| U2 | One band component for every notice band, with a visible edge and a normal button | 「띠와 탭 경계가 뭔가 없어서 그런가」 · 「리커넥트 버튼도 … 뭔가 싼티나고」 |
| U3 | While a modal is open the window can be moved, minimized, maximized and hidden | 「어쨋든 최소화 이동은 되는게 맞음.」 |
| U4 | What a click on the tray icon does is decided per OS in the `platform` crate | 「왜 분기 처리를 안했음?」 · 「왜 코드로 하면 되는걸 자꾸 문서로 남겨서 버그의 여지를 남기는거지?」 |

Out: making the popup itself draggable (moving the window moves it; R1 and R2 found no app that does), the tray launcher topic T-182, running on Linux or macOS (T-174 · T-175).

U1 changes no behaviour and needs no design beyond its module split: `ui_windows.rs` (show, hide, the record of shown windows, usage interest), `app_exit.rs` (quit order), `sign_in/` (start-at-sign-in control). The window order (`core::ui_windows`) moves with the windows. The one flag that ignores further Quit clicks (`ASKING` with `hold` / `rearm`, used by the confirmation, the quit order and `commands/preset_drafts.rs`) moves whole to `app_exit.rs` — split in two, a cancelled held quit would leave Quit dead. Calls that still go from the shared modules into the tray, on purpose, are its own reactions: re-rendering the menu (after main is shown or hidden, after start-at-sign-in is written) and the first-hide notice. The tray keeps icon, menu, liveness, its failure boxes, the Quit confirmation and the first-hide notice.

## 2. U2 — the notice band

- **D1. One component `src/components/layout/NoticeBand.tsx`** draws every band of `NoticeOverlay` (connection, state file, key failures, keybindings file): `severity` (`danger` | `warning`), the text, an optional action (with its busy state), dismiss. The bands keep their own state, role, `data-*` attributes and texts.
- **D2. Tint + a 1px line above and below + a severity icon; no left bar.** The tint and the line are what separate a band from the tab bar in WinUI InfoBar, Fluent MessageBar, Primer Banner (flush) and Firefox; every one surveyed has the icon, none a left bar (R1 Part A).
- **D3. New tokens in `src/styles/theme.css`** (no severity surface exists): `--band-danger-bg` / `-border`, `--band-warning-bg` / `-border`. Dark: `color-mix(in srgb, var(--status-danger) 20%, var(--bg-secondary))`, border 45%; light: 10% and 45%; warning the same from `--status-blocked`; e-ink: `--bg-secondary` and `--border`. The dark danger value lands next to WinUI's #442726. The band stays opaque (the overlay's rule). Stacked bands share one line between them.
- **D4. The action sits right after the text** (WinUI default, Chrome, VS Code) as a bordered button — border `color-mix(in srgb, var(--text) 35%, transparent)`, no fill, `--tab-button-hover-bg` on hover. ✕ is an icon button at the far right.
- The connection texts do not change: 「데몬 연결이 안된거니깐 그쪽으로 문구 통일」 — `connection.head` is already the only head, also after the user stops the daemon.

## 3. U3 — the title row under a modal

- **D5. The title row stays alive under every modal; the tabs, `+` and settings in it do not.** Alive: dragging the window by the row, double-press maximize, minimize, maximize / restore, and main's third button (hide all). A press on a tab head falls through to the row and moves the window — with many tabs there is little empty strip left to grab.
- **D6. A pop-out's ✕ stays blocked while a modal is open in it**, as today. It would end the window with the dialog's typed input, and the leave question would open a second dialog over the first (`docs/reference/settings-ui-conventions.md`, one dialog at a time). VS Code leaves close enabled (R1 Part B); main's third button only hides, so it follows VS Code. Closing by Alt+F4, the taskbar or the tray's Close windows is not changed by this topic.
- **D7. The mechanism is in the modal stack, not in each modal.** `modalStack.ts` marks body children inert; an inert ancestor cannot be undone below it, so for a body child that holds an element marked `data-modal-live` the stack goes down that path and marks the siblings instead. The marker is put on the title row's live parts only. A child added on that path while a modal is open is treated by the same rule (marked, or descended into when it holds a live element), as body children are today.
- **D8. The modal overlay starts below the title row**, so the row takes the pointer; the dimming still covers the row through a strip of the same overlay with `pointer-events: none` (VS Code dims its window buttons by the same 30% and keeps them working — microsoft/vscode PR 295117). The dialog is centred in the area below the row and capped by it (ADR-0431). The row's height changes under an open modal (34 px, 28 px maximized), so `TitleRow` publishes its current height as a CSS variable on the document element — not on itself: the overlay is a portal in the body and would not inherit it — before paint, and removes it on unmount; `Modal` reads it with a default of 0: a window without a title row (the launch-block window) keeps the full-window overlay, and `components/ui` does not import from `components/layout`.
- **D9. What the overlay did for a press outside the box moves to one place that also covers the row** — the modal stack, while a modal is open, on `mousedown` in the capture phase of the document, for a target outside the top overlay:
  - its default is prevented, so no press takes the focus out of the dialog: the live buttons (their click still runs), a right or middle press on the row, a third press in the same place, the blocked ✕ of a pop-out. Tauri's drag script does not look at `defaultPrevented`, so dragging works on.
  - a primary press closes a modal that closes on an outside press (`lightDismiss`, the agent monitoring picker), as a press on its backdrop does (`settings-ui-conventions.md`, ADR-0518 decision 1).
  - a right press on the row opens no context menu, as on the backdrop today (`contextmenu` prevented by the same rule).
  - The live buttons leave the Tab order while a modal is open: a dialog whose focused button was just disabled has the focus on the body, and Tab would reach them from there.
- **D10. The restore question follows the same rule** — `AppLayout`'s own `inert` wrapper blocks the whole window today. That wrapper goes; the modal stack does the blocking for this modal too, with no moment in which the question is due and the window is not blocked. Hiding or minimizing while it asks answers nothing; the question is there when the window comes back, and its guard rearms (ADR-0484).

## 4. U4 — tray clicks per OS

- **D11. `crates/engram-dashboard-platform` gets `tray::icon_click()`**, one value per OS with no fallback arm, so a new OS does not compile until it answers:

| OS | Value | Why (R1 Part C) |
|---|---|---|
| Windows | `LeftOpensWindow` | Microsoft: a left click shows what the user most likely wants, the right click the menu. Today's behaviour |
| macOS | `OpensMenu` | Apple HIG: a menu bar extra shows its menu on click |
| Linux | `MenuOnly` | The crate delivers no click event; the panel opens the menu |

- **D12. The shell reads it in one place each:** `tray/mod.rs` for `show_menu_on_left_click` and for whether a left click shows the windows, `ui_text.rs` for the first-hide notice, which says "click the tray icon" only where a click opens the window. The other text: "Engram is still running in the tray. To open it again, choose Open main window from the tray menu. To quit, choose Quit from the same menu." / 「Engram이 트레이에서 계속 실행 중입니다. 다시 열려면 트레이 메뉴에서 메인 창 열기를 선택하세요. 종료하려면 같은 메뉴에서 종료를 선택하세요.」 (Qt's systray example names the menu entry the same way, R2 Q4).
- The value is passed in as an argument where it decides something, so all three are tested on Windows. The real tray on Linux and macOS stays unverified until T-174 / T-175; the checklist row for those desktops names the click.

## 5. Test plan

- U1: existing tests move with their functions (0 lost); the real-daemon quit test in `stop_smoke`.
- U2: component tests per band (role, texts, action, dismiss memory unchanged); GUI scene in dark: band under the tab bar with the daemon stopped.
- U3: `modalStack` tests (path marking, added children, unmarking, nested modals, the four presses of D9, Tab from the body, the picker closing on a press on the row); `Modal` tests stay green; the tests that assert `AppLayout`'s wrapper (`AppLayout.test.tsx`, `RestoreModal.test.tsx`) assert the blocked parts instead; GUI scene with real input: with the restore question or a PC dialog open — drag the window by the empty strip and by a tab head, minimize, maximize, hide; a tab press switches nothing; Tab stays in the dialog; Esc and buttons work after a caption press.
- U4: unit tests over the three values.
- QA rows = frontend + Rust source rows of the qa binding.

## 6. Units and order

U1, then U4 (both `src-tauri` and `platform`); U2 and U3 in `src/`, in parallel with them. Build and tests are green after each.

## 7. Risks

- D7 changes who is inert for every modal; a gap leaves something under a modal clickable. The tests assert the whole tree, not a sample.
- The tints of D3 were chosen from the sources' values, not seen; the user looks at them in the morning (cheap to change).

## 8. Reference

`docs/reference/ui-conventions.md` and `ui-rules.md` rows for the band, the title row under a modal, held buttons and the tray click · `settings-ui-conventions.md` dimming line (the row is dimmed but alive) · `architecture.md` where it says what a modal blocks · head comments of `Modal.tsx`, `modalStack.ts`, `AppLayout.tsx`, `RestoreModal.tsx`.

## 9. Review record

PRD+TRD review passed 2026-12-24 · full (Claude lead, Codex on the first round; re-review by the lead) · PASS · reviewed version f58df905, with its three remaining recommendations taken in.

