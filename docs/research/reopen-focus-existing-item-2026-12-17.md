# Reopening an already-open item — how the focus move should behave

| Field | Value |
|---|---|
| Status | light (read-only survey; no app was run; several peer behaviors are secondary-source only and marked as such) |
| Date | 2026-12-17 |
| Feeds | S25 single-instance items / TRD hold 23 replacement |
| Sources | Win32 docs (SetForegroundWindow, AllowSetForegroundWindow, IVirtualDesktopManager); Tauri v2 JS API source (`packages/api/src/window.ts`); VS Code source (`microsoft/vscode` @ main); Apple `NSDocumentController.h` (MacOSX10.8 SDK header mirror); Obsidian plugin README (Focus Existing Tab); Windows Terminal docs; JetBrains/Obsidian forum results (secondary); this repo's code. Confidence legend: high = primary source quoted; medium = primary source read but behavior inferred, or one primary + secondary; low = secondary/unverified. |

## Conclusion

1. **Same window: just switch (tab visible, slot focused). No notice.** Every peer that has the concept does this (VS Code `revealIfOpen`, Apple `showWindows`, Obsidian plugin). Confidence: high.
2. **Another window: reveal the item there and bring that window forward; never open a second copy.** VS Code does this for any editor with the `Singleton` or `ForceReveal` capability regardless of the user setting, which is the closest analogue of our "one place app-wide" items. Apple's default `openDocument` on an already-open document only sends `showWindows`. Confidence: high.
3. **Window raise: restore if minimized, do not move it to the current monitor (leave its position).** Peer code (VS Code `doFocusWindow`: `if (win.isMinimized()) win.restore(); win.focus()`) restores but does not reposition. Win32/Tauri expose no "move to my monitor" step in this path. Confidence: high for restore, medium for "no monitor move" (absence in peers' code, not a stated rule).
4. **Foreground policy: activate only if our process already holds the foreground, otherwise raise z-order and flash the taskbar button.** Windows forbids a background process from taking the foreground and itself flashes the taskbar button (SetForegroundWindow remarks). VS Code separates "transfer focus" (default) from "notify" (flash) from "force". Our repo already implements the first two (see Repo section). Confidence: high.
5. **Human click vs LLM/CLI command: the same path is correct.** A click happens while our process is foreground, so activation is allowed; an LLM/CLI request usually arrives while another app is foreground, so the same "activate only if ours" rule degrades to raise-only. No origin flag is needed for this. Confidence: high for the rule; medium that this is what users expect (no peer survey found for "automation steals focus").
6. **Target on another virtual desktop: do not switch desktops from the app.** Microsoft's guidance is that apps must not switch virtual desktops on their own; Windows only provides `IVirtualDesktopManager` queries/moves. Expect the call to fail to activate and the taskbar button to flash. Whether `SetForegroundWindow` itself pulls the user to the other desktop is **not verified** (reports conflict). Confidence: medium (guidance) / low (exact OS behavior).
7. **In-window: make the item's tab visible, set the slot as the focused slot (ring), and scroll/keyboard-focus the content only if the user could not otherwise tell.** Peers: VS Code activates the group and the tab; Obsidian `revealLeaf` expands a collapsed sidebar, while `setActiveLeaf` only selects the tab and does not. A transient highlight is used by peers for **positions inside content** (VS Code go-to-line decoration), not for "which pane"; for pane identity peers rely on the persistent focus indicator. Confidence: medium.
8. **Hidden target (inactive tab, collapsed pane): reveal it, do not leave it hidden.** VS Code `revealIfOpen` picks the group where the input is active, else where it is opened, then opens it there (which activates the tab). Obsidian needs `revealLeaf` (not just activation) for collapsed sidebars. Confidence: medium.
9. **Gap in this repo (fact): the reveal sets the focus ring only.** No keyboard-focus move, no scroll, no flash, and no handling of a collapsed pane were found. Whether that is acceptable is a decision for the user. Confidence: high (code read), the sufficiency judgment is open.

## Findings per app

### 1. Peers: what happens on opening an already-open item

**VS Code (editors, groups, auxiliary windows)** — source-read.
- Setting text (`src/vs/workbench/browser/workbench.contribution.ts`, `workbench.editor.revealIfOpen`, default `false`): "Controls whether an editor is revealed in any of the visible groups if opened. If disabled, an editor will prefer to open in the currently active editor group. If enabled, an already opened editor will be revealed instead of opened again in the currently active editor group."
- Per-editor override (`src/vs/workbench/services/editor/common/editorGroupFinder.ts`): reveal happens when `options?.revealIfOpened || configurationService.getValue('workbench.editor.revealIfOpen') || editor.hasCapability(EditorInputCapabilities.ForceReveal) || editor.hasCapability(EditorInputCapabilities.Singleton)`. It then prefers "a target group where the input is visible": `group = groupWithInputActive || groupWithInputOpened`, iterating `groupsByLastActive`. So singleton-type editors are always revealed, which matches our "one place app-wide" items. (high)
- Raising the window of the revealed group (`src/vs/workbench/browser/parts/editor/editorPart.ts`, `activateGroup`): "Ensure window on top unless disabled" calls `hostService.moveTop(getWindow(this.element))`; the Electron side (`nativeHostMainService.ts`) is `window?.win?.moveTop()`. That is a z-order raise without activation. (high; moveTop is Electron API, read as raise-only — medium)
- Explicit focus (`windowImpl.ts`): `FocusMode.Transfer` (default) / `Notify` / `Force`, documented in `src/vs/platform/native/common/native.ts`: "Transfer focus to the target window when the editor is focused." / "Transfer focus to the target window when the editor is focused, otherwise notify the user that the app has activity (macOS/Windows only)." / "Force the window to be focused, even if the editor is not currently focused." Notify = `flashFrame(true)` on Windows/Linux. `doFocusWindow` = `if (win.isMinimized()) win.restore(); win.focus(); win.webContents.focus();`. (high)
- Opening a file already open in another **window** from the CLI/OS: `windowsMainService.ts` `doOpenFilesInExistingWindow` begins with `this.focusMainOrChildWindow(window); // make sure window or any of the children has focus`. (high)
- Docs side: the user-interface page only documents the preview-tab reuse and editor groups; it says nothing on reveal-if-open (checked, "not documented there"). Setting text above is the documentation.

**JetBrains IDEs** — secondary only (JetBrains support/YouTrack pages; the YouTrack article body could not be fetched, only the search summary).
- Reported behavior: opening a file already open in a split or detached window selects the existing tab; Advanced Settings has "When navigating to a file, prefer selecting existing tab in inactive split pane" to turn it off; Alt-Shift-Enter opens in the current window anyway. Registry key `ide.navigate.to.recently.focused.editor` is mentioned. (low — not read from a primary page; versions 2019-2020)
- YouTrack IJPL-187368 reports duplicate Settings tabs opening in the main frame when one is already detached, i.e. the same problem exists there. (low)

**Microsoft Word / Office** — **unverified.** Searches found no statement of what happens when an already-open document is opened again. Word documents only say another document opens in an additional document window and that "Switch Window" lists documents of the same Word instance. Do not cite Word as a precedent.

**macOS NSDocument / HIG** — API header read; HIG page body not retrievable.
- `NSDocumentController.h` (MacOSX10.8 SDK mirror, `openDocumentWithContentsOfURL:display:completionHandler:`): "If the document is already open it is just sent a -showWindows message if displayDocument is YES." and the completion handler receives "whether the document was already open or being opened before this method was invoked." (high for the 10.8 header; current SDK not checked — medium)
- HIG "Windows" page: fetched but no body text returned; no HIG claim is made. (unverified)

**Chrome / Edge "switch to tab"** — secondary only. Search results describe the omnibox "Switch to this tab" suggestion and the `chrome://flags/#omnibox-tab-switch-suggestions` flag; whether choosing it raises the other window was not confirmed. A Chromium source lookup (`singleton_tabs.cc`) only showed `GetIndexOfExistingTabMatchingURL` — the existing-tab-lookup concept, not the window raise. (low)

**Windows Terminal** — docs read. `focus-tab` / `ft` takes `--target, -t tab-index` ("Focuses on a specific tab according to its tab index number"); the window is chosen with `-w`. There is no "focus the tab that already holds X" lookup, and a GitHub issue asks for focus by `WT_SESSION` (microsoft/terminal#19783, search summary only). It is an index-addressed API, not an "already open" convention. (medium)

**Obsidian** — plugin README read; core behavior from forum summaries.
- Core Obsidian does not by default switch to an existing tab (forum requests exist: "Switch to tab when a note is already opened", "Don't open a tab that is already open in a new window"). (medium, forum threads, not an official statement)
- Community plugin *Focus Existing Tab* (README fetched): searches "Current tab group only / Focused window only / All windows and tab groups (the default)", checks the group first, then other groups in the window, then other windows of the vault; "When there is more than one match at the same level, it uses the most recently active tab"; "Explicit new windows are left alone"; heading/block links "scroll to the heading or block"; "If a command or plugin opens a note and explicitly asks not to activate it, the existing tab stays in the background." Marked by the author as using undocumented internals. (medium)
- API: `revealLeaf` = "Bring a given leaf to the foreground"; a plugin PR notes `setActiveLeaf` selects the tab but does not expand a collapsed sidebar, only `revealLeaf` does. (medium, plugin PR summary)
- Popout windows: a plugin page says views opened from a popout "frequently land in the main window, steal focus, or overwrite each other" — a warning for ours, since the request originates in one window and the target is in another. (low)

**Tauri / Electron apps with pop-outs** — no clear public example of "already open → focus the other window" was found beyond VS Code (Electron) above and Obsidian (Electron). Unverified for Tauri apps.

### 2. The window part

- Win32 (`SetForegroundWindow`, learn.microsoft.com, updated 2025-10-07): "The system restricts which processes can set the foreground window." A process can only if, among other conditions, one holds: "The calling process is the foreground process", "The calling process was started by the foreground process", "The calling process received the last input event", or the foreground lock time-out expired. And: "An application cannot force a window to the foreground while the user is working with another window. Instead, Windows flashes the taskbar button of the window to notify the user." (high)
- `AllowSetForegroundWindow`: lets another process (by PID or `ASFW_ANY`) call `SetForegroundWindow`; "The calling process must already be able to set the foreground window." The permission is lost at the next user input. It is for cross-**process** hand-off; all our windows are one process, so it is not needed. (high)
- Tauri v2 JS API (`packages/api/src/window.ts`): `setFocus()`, `unminimize()`, `requestUserAttention()` each require their own permission (`core:window:allow-set-focus`, `allow-unminimize`, `allow-request-user-attention`; none in `core:window:default`). `requestUserAttention` docs: "this has no effect if the application is already focused"; `UserAttentionType.Informational` on Windows "Flashes the taskbar button until the application is in focus"; `Critical` "Flashes both the window and the taskbar button until the application is in focus." Rust `Window::set_focus`: "Bring the window to front and focus." — no platform notes (docs.rs). (high)
- Restore/monitor: VS Code restores a minimized window and focuses it; nothing in the peer code reads the target monitor or moves the window. (medium)

### 3. The in-window part

- VS Code reveal = activate group + open the editor in the group where it is opened (tab becomes active), `activateGroup` also raises the window. Keyboard focus follows the active editor unless `preserveFocus` is set (`editorGroupFinder.ts` references `options.preserveFocus`). (medium)
- Obsidian plugin README: scroll to heading/block; respects "do not activate". (medium)
- Transient highlight example: VS Code go-to-line (`gotoLineQuickAccess.ts`): `editor.revealRangeInCenter(range, ScrollType.Smooth); // Decorate this.addDecorations(editor, range);` — highlights a **range inside** the content and is removed when the picker closes. It is a position cue, not a "which pane" cue. (high for the code; no peer found that flashes a whole pane)
- Hidden targets: VS Code reveals inactive editors by opening them in their group; Obsidian needs `revealLeaf` for collapsed sidebars (see above).

### 4. Edge cases

- Virtual desktop: Microsoft archive blog "Virtual Desktop Switching in Windows 10" (as summarized by search; page not read in full) says apps should not switch desktops themselves. `IVirtualDesktopManager` offers `GetWindowDesktopId`, `IsWindowOnCurrentVirtualDesktop`, `MoveWindowToDesktop` (page read). Whether `SetForegroundWindow` switches desktops: not verified. A reasonable detection path is `IsWindowOnCurrentVirtualDesktop` then flash instead of activate. (medium / low)
- LLM/CLI vs click: no peer documents it. Mechanically the OS rule decides (above); VS Code's `FocusMode.Notify` exists for exactly "focus only if the editor is focused, else notify". (medium)
- Same window: no OS step; only in-window reveal. (high)

## This repo's current behavior (code read, not run)

- Entry: `src/commands/slotContentCommands.ts` ~:64 comment (ADR-0428): the `slot.fill.library1..4` commands run `runLibraryScreenCommand('libraryView.open', { number, view_id, slot_id })`; the comment says it "shows the area already holding that number, or puts the number into the right-clicked area" and is the LLM's bus command too.
- Shell: `src-tauri/src/layout/apply.rs` `open_unique` (header comment: "if a live slot already shows `content` (any window), that slot is shown — its tab made visible, focus on it, its window brought forward; otherwise `content` is written into `target`"). `same_content_slot` searches windows in order (window number, tab row, tree preorder), so **both same-window and other-window cases are already handled**; the check and write share one lock, so two calls never open two. (high)
- `reveal_slot`: `switch_tab` if the slot's tab is not its window's visible tab, `set_focused_slot`, `touch_slot` (find-and-focus recency record, ADR-0493), `subs.resync`. `finish_reveal`: notices, then `control.apply(window, WindowAction::Raise)` — doc comment "the window brought forward (never stealing the foreground from another app)". A raise failure becomes `ShowSlotError::NotRaised` (state change stands). (high)
- `src-tauri/src/layout/window_ctl.rs` `bring_up`: `raise_without_activation`; `show` if hidden; `unminimize` if minimized; `apply_deferred`; then `if focus && ops.foreground_is_ours() { ops.set_focus(label) }`. `foreground_is_ours` (`src-tauri/src/state/placement.rs`) = `foreground_is_current_process()` with a `is_focused()` fallback. A hidden window is shown via `ShowAllThenRaise`; a window before first paint returns `pending` (nothing done). `Applied.focused` reports whether it ended as the OS foreground. So today a click inside our app activates the target window, and an LLM/CLI request while another app is foreground only raises z-order. (high)
- Other helpers: `src-tauri/src/commands/launch_block.rs:272` (`unminimize` + `set_focus`; `launch_block.rs:271` comment: "`true` = a person asked (activated when shown); `false` = an LLM asked — shown without taking the foreground"), `commands/tab_drop.rs:285` (`set_focus`), `first_paint.rs` (`new_window_show`, `raise_and_show`), tray actions (show / unminimize / focus, main last). No `request_user_attention`/`FlashWindow` use found in `src-tauri/src` (grep). No virtual-desktop check found. (high)
- In-window: `src/components/layout/LayoutLeaf.tsx` renders the focus ring only (`isFocused`, 1px inset ring at 40% accent, updated only from the backend snapshot — ADR-0035/0066/0280). No `scrollIntoView`, `.focus()` or flash is triggered by the reveal; library slot `.focus()` calls are internal to list/search interactions. A collapsed pane's handling is not in `reveal_slot`; the library view's collapse state is separate view state. (high for what exists; collapse-interaction not traced — unverified)
- Existing research reused (not redone): `docs/research/multi-window-minimize-survey-2026-09-24.md` (tray restore order, tao activation facts), `layout-pane-focus-rules-survey-2026-09-24.md` (focus-after-close families).

## Open points

1. Do we want a visible cue after a cross-window reveal when the window could not be activated (another app in front)? Today nothing flashes the taskbar; `requestUserAttention(Informational)` is available (needs the permission) but must be chosen deliberately.
2. Keyboard focus into the revealed item (editor/list), scroll position, and a brief highlight are not set today; decide whether the persistent ring is enough.
3. Collapsed pane / inactive tab target: not traced in this repo; needs a test with the real layout before claiming it is handled.
4. Virtual desktop behavior of `set_focus` under tao: not measured. A manual test on two desktops is needed.
5. Unverified peers: Word/Office, HIG window page, Chrome tab-switch window raise, JetBrains primary pages, Tauri-based pop-out apps.
6. Preset editors keyed by path: same code path as `agentPresets.open` would apply, but `agentPresets.open` currently allows more than one slot for an agent (PRD R30 per `apply.rs` comment), so it must change to `open_unique`-like semantics to satisfy "one place app-wide". (code-read, medium)
