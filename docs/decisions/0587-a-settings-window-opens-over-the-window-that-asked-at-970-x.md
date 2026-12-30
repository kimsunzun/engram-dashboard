# ADR-0587: A settings window opens over the window that asked, at 970 x 750 or the size the person gave it, whole on that monitor

- Status: Accepted (2026-12-30, basis: user 2026-12-30 「디폴트 설정화면 나올때 크기가 좀 작은? 것같은데」, 「그냥 가운데? 뜨게 하는게 좋을텐데」, then on the mocks 「970 × 750 가 좋아보이고」 and 「ㅇㅇ 다시 가운데로 열고」; S100 TRD review PASS 2026-12-30)
- Related: Amends ADR-0303 (decision 9 on the cap of the minimum) · ADR-0462 (one settings slot, how it opens) · ADR-0578 (zoom) · ADR-0580 (full screen) · `docs/process/S100-pc-connection-page/trd.md` part B · `docs/research/settings-window-and-blocked-page-2026-12-30.md` A

## Context
Settings opened as any pop-out: 720 x 500, at a staircase place counted from the corner of the desktop. The user moves the main window about and makes it small, and the settings came up small and away from it, by the code even on another monitor.

## Decision
A **settings window** is a pop-out whose only tab holds only the settings slot; nothing here applies to settings docked elsewhere.
1. **Size 970 x 750** (logical) the first time: the settings page grows no wider than that.
2. **Place: centred on the window that asked** (the bus: main), 45 % of the free height above it, then whole inside the work area of the monitor that window is on now, cut to it if larger. The main window's size never limits it.
3. **The size a person gave it is remembered, the place is not.** A size the shell gave (cutting, minimum, restore) is not a person's.
4. **Pressing the gear while it is open brings it forward and does not move it**; only one whose place is on no monitor is placed anew.
5. **However it comes back** (restart, Close windows, the restore question) it is pulled in and cut the same way.
6. **Minimum 580 x 480** page pixels, never larger than the work area.

## Rejected alternatives
- **Remember size and place** (PowerToys, JetBrains) — with a main window that moves a lot it comes up where main used to be. rejected directly by the user (「ㅇㅇ 다시 가운데로 열고」).
- **Make it an owned window of main** (JetBrains pinned, Notepad++) — our settings are a tab that can be dragged into main, and Windows gives a window no new owner later. Grounds: platform.
- **Shrink it to a small main window** — no product read does this with a separate window. Grounds: survey.
- **Collapse the list at the left when narrow** (VS Code, Chrome) — the minimum keeps room for it, as in Zed and OBS. weak.

## Rationale
Seven products read from source; JetBrains 900 x 700, Zed 900 x 750, OBS 981 x 730; Qt, JetBrains and Microsoft's guide centre on the owner and pull it into the monitor; all five that can be asked again come forward without moving.

## Consequences / invariants
- The asking window's label comes from the webview that called, never from the page's arguments.
- The place is computed by one pure function in `state/landing.rs`; window and monitor reads stay outside the layout lock.
- Other pop-outs keep the staircase.
- At a default zoom (ADR-0589) of 173 % or more the page's minimum is larger than 970 x 750: the window is widened after it opened and may sit off the middle. Accepted; a size that follows the zoom needs a new decision.
