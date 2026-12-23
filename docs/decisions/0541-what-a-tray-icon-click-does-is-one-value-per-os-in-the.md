# ADR-0541: What a tray icon click does is one value per OS in the platform crate, with no fallback

- Status: Accepted (2026-12-24, basis: user 2026-12-24 (「왜 분기 처리를 안했음?」 · 「왜 코드로 하면 되는걸 자꾸 문서로 남겨서 버그의 여지를 남기는거지?」 · 「테스트 후 TRD로 모양을 잡고 진행하면 되긴하는데」) + S72 TRD review passed (full, Claude + Codex) 2026-12-24)
- Related: ADR-0266 (OS branches live in the platform crate) · ADR-0026 (the tray was designed for Windows only) · ADR-0456 (first-hide notice) · ADR-0444 · ADR-0460 (tray menu) · tracking T-174 · T-175 · `docs/process/S72-tray-test-followups/trd.md` D11 · D12

## Context
Tauri registers the tray icon on every OS, so the tray compiles everywhere and none of its differences showed up as something to fill in. They exist: on Linux the crate delivers no click event at all, on macOS a menu bar icon is expected to open its menu. "Implement the empty Linux parts" would have missed it.

## Decision
`engram-dashboard-platform` answers what a click on the tray icon does — `LeftOpensWindow` (Windows), `OpensMenu` (macOS), `MenuOnly` (Linux) — with one arm per OS and no fallback, so another OS does not compile until it answers. The shell reads it for the menu-on-left-click option, for its own click handler and for the wording of the first-hide notice.

## Rejected alternatives
- A tracking item to remember it — a note is only as good as the reader's memory. Rejected directly by the user.
- A `cfg!` in the tray module — ADR-0266 keeps OS branches in the platform crate. Grounds: code.
- Deriving it from `os::host_os()` — that answers Linux for every other OS, a silent fallback. Grounds: code (review).
- macOS: show the window on a left click as Telegram does — Apple's HIG asks for the menu. Grounds: research (weak).

## Rationale
- tray-icon 0.24.1 source, Apple HIG (menu bar extras), Microsoft notification-area guidance, StatusNotifierItem behaviour of KDE and the GNOME extension: `docs/research/tray-followups-band-title-row-tray-clicks-2026-12-24.md` Part C.

## Consequences / invariants
- User-visible text says "click the tray icon" only where the value is `LeftOpensWindow`.
- The first menu item stays the window item: on Linux it is the only way back to the window.
- Not run on macOS or Linux.
