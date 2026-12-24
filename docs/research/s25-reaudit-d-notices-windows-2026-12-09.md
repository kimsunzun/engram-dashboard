# S25 re-audit, branch D: notices, floating windows and titles

| Status | Date | Feeds |
|---|---|---|
| light | 2026-12-09 | S25 spec-brief re-audit, branch D (items W1, W26, W27, W28, W35) |

Method: each item has 2-4 cases quoted from source code (raw.githubusercontent.com, `main`/`master` as of 2026-12-09) or from an official doc sentence. "No source found" means exactly that. Nothing here is based on memory.

Summary

| id | recommendation | confidence |
|---|---|---|
| W1 | change OS-window titles to `<content> - <agent> - Engram` with " - " (most specific part first, app name last); in-app slot labels: no source found, keep the simplest form | medium-high |
| W26 | keep "next to the row" (user decision) and draw it this way: right of the row, top edges aligned; flip to the left if it does not fit; clamp into the usable area of the main window's monitor; use that monitor if a saved one is gone | medium |
| W27 | keep one bottom-right column (VS Code puts progress and notices in one toast stack); Godot keeps them apart, so this is a choice, not a universal rule | medium |
| W28 | keep: hovering stops the auto-hide | high |
| W35 | keep the layout (title anchored at the bottom, grows upward, one row per op); "7 / 12" text: no source found (Godot draws a step bar instead) | medium |

---

## W1 · Slot / window title form (fig 1, 7, 8)

Current drawing: "정리봇 · Presets", "리뷰봇 · Launch blocked - Engram", "정리봇 · Launch notice".

Cases

1. **VS Code: default window title and separator.** `src/vs/workbench/browser/parts/titlebar/windowTitle.ts`:
   ```ts
   const base = '${dirty}${activeEditorShort}${separator}${rootName}${separator}${folderLocation}${separator}${profileName}${separator}${appName}';
   ...
   export const defaultWindowTitleSeparator = isMacintosh ? ' \u2014 ' : ' - ';
   ```
   The order runs from most specific (the file) through the workspace to the app name, which comes last. On Windows the separator is " - " (space, hyphen, space). Empty parts are dropped.
2. **Godot: floating dock windows.** `editor/docks/editor_dock_manager.cpp`, `_open_dock_in_window`:
   ```cpp
   wrapper->set_window_title(vformat(TTR("%s - Godot Engine"), TTR(p_dock->get_display_title())));
   ```
   A floating sub-window is titled "<panel name> - <app name>", again with " - ".
3. **IntelliJ: frame title.** `platform/platform-impl/src/com/intellij/openapi/wm/impl/ProjectFrameHelper.kt`:
   ```kotlin
   internal fun appendTitlePart(sb: StringBuilder, s: String?) {
     appendTitlePart(sb, s, " \u2013 ")
   }
   ```
   JetBrains joins title parts with an en dash (" – "). `FrameTitleBuilder` / `PlatformFrameTitleBuilder.kt` (`getProjectTitle`, `getFileTitle`) build the parts. This case uses a different separator from the other two.

No case uses " · " as a title separator. No source was found for the label of an **in-app** slot header or tab (the "정리봇 · Presets" form inside a slot). VS Code, Godot and IntelliJ label in-app panels with the panel name alone (in Godot, `EditorDock::get_display_title()` supplies the tab title).

Recommendation
- **OS windows (block window, notice window, popped-out slot): change to `<content> - <agent> - Engram`**, e.g. "Launch blocked - 리뷰봇 - Engram", "Presets - 정리봇 - Engram". Conventions: the VS Code default title (most specific part first, app name last, " - " on Windows) and Godot's "%s - Godot Engine".
- **In-app slot header / tab: no source found — keep the simplest form.** Keep the current label, but use the same parts in the same order as the OS title ("Presets - 정리봇"). A slot that pops out then keeps its title and only gains "- Engram".

Confidence: medium-high. Two sources give the separator and the order; JetBrains uses a different separator; the in-app label has no source.

---

## W26 · Block window placement details (fig 7)

User decision (U14): a separate OS window next to the agent row. This section covers only the details: which side it opens on, and what happens at screen edges and across monitors.

Cases

1. **WinUI `FlyoutPlacementMode` (official doc, learn.microsoft.com, Windows App SDK `Microsoft.UI.Xaml.Controls.Primitives.FlyoutPlacementMode`):**
   - "RightEdgeAlignedTop 11 — Preferred location is to the right of the target element, with the top edge of flyout aligned with top edge of the target element."
   - "Auto 13 — Preferred location is determined automatically."
   Every value is worded as a *preferred* location, so the platform may put the flyout elsewhere when it does not fit. The page does not describe the flip rule itself.
2. **Godot: a floating window opens where the control was.** `editor/gui/window_wrapper.cpp`:
   ```cpp
   // Assume that the control rect is the desired one for the window.
   return wrapped_control->get_screen_rect();
   ```
   and `editor_dock_manager.cpp` opens it on the main window's monitor:
   ```cpp
   wrapper->restore_window(Rect2i(dock_screen_pos, dock_size), EditorNode::get_singleton()->get_gui_base()->get_window()->get_current_screen());
   ```
   On restore, `restore_window_from_saved_position` handles a missing monitor and resolution or DPI changes:
   ```cpp
   if (screen < 0 || screen >= DisplayServer::get_singleton()->get_screen_count()) {
       // Fallback to the main window screen if the saved screen is not available.
   ...
   Rect2i real_screen_rect = DisplayServer::get_singleton()->screen_get_usable_rect(screen);
   ...
   // Adjust the window rect size in case the resolution changes.
   ```
3. **VS Code auxiliary windows: no anchor; centered on the active window and kept on screen.** `src/vs/workbench/services/auxiliaryWindow/browser/auxiliaryWindowService.ts`:
   ```ts
   x: options?.bounds?.x ?? Math.max(activeWindowBounds.x + activeWindowBounds.width / 2 - width / 2, 0),
   ...
   // Offset the new window a bit so that it does not overlap
   // with the active window, unless bounds are provided
   ```
   The same file describes a floating utility window: "on macOS a non-activating panel that also shows over full-screen spaces, elsewhere a window without a taskbar entry."

No source found for owner / z-order rules of an anchored OS window (whether it stays above the main window or moves with it). The budget did not allow more research on this.

Recommendation: **keep "next to the row" and draw these details.** The window opens to the right of the agent row, top edges aligned (WinUI `RightEdgeAlignedTop`). If it does not fit, it flips to the left. It is then clamped into the usable area (Godot `screen_get_usable_rect`) of the monitor the main window is on. If the remembered monitor is gone, it uses the main window's monitor (Godot fallback). It has no taskbar entry (VS Code utility-window comment). The flip-to-left rule is inferred from WinUI's "preferred" wording; no source states it.

Confidence: medium. The side, the clamp and the monitor fallback are quoted; the flip rule and the z-order are not.

---

## W27 · Notice stacks with the background-work popup (fig 8, 9)

Current drawing: one column at the bottom right, shared with the fig 9 background popup.

Cases

1. **VS Code: progress and notices share one toast stack.** `src/vs/workbench/services/progress/browser/progressService.ts`:
   ```ts
   case ProgressLocation.Notification: {
   ...
       return this.withNotificationProgress({ ...options, location, priority }, task, onDidCancel);
   ...
   const notification = this.notificationService.notify({
   ```
   A progress notification is an ordinary notification, so it goes through `notificationsToasts.ts`, which shows at most 3 toasts in one stack: `private static readonly MAX_NOTIFICATIONS = 3;`.
2. **Godot: two separate parts.** Notices use `EditorToaster` (`editor/gui/editor_toaster.cpp`). Background progress uses `BackgroundProgress` (`editor/gui/progress_dialog.cpp`), wired in `editor/editor_node.cpp`:
   ```cpp
   void EditorNode::progress_add_task_bg(const String &p_task, const String &p_label, int p_steps) {
       singleton->progress_hb->add_task(p_task, p_label, p_steps);
   ...
   progress_hb = memnew(BackgroundProgress);
   ```
   These are two separate classes with no shared stack. Where `progress_hb` appears on screen was not checked.
3. **JetBrains (help, jetbrains.com/help/idea/notifications.html):** "Balloon notifications show up in the bottom right corner of the IDE". The background-tasks help page returned 404. No quote was found on where JetBrains shows background tasks relative to balloons. ADR-0452 says "status bar" and cites JetBrains help, but gives no quote.

Recommendation: **keep — one bottom-right column** (in VS Code, progress notifications are ordinary notifications in one stack). Note in the brief that Godot keeps them apart: one major precedent backs this choice, but it is not a universal rule.

Confidence: medium.

---

## W28 · Hover pauses the 12 s timer (fig 8)

Cases

1. **VS Code** `src/vs/workbench/browser/parts/notifications/notificationsToasts.ts`:
   ```ts
   // Track mouse over item
   let isMouseOverToast = false;
   disposables.add(addDisposableListener(notificationToastContainer, EventType.MOUSE_OVER, () => isMouseOverToast = true));
   disposables.add(addDisposableListener(notificationToastContainer, EventType.MOUSE_OUT, () => isMouseOverToast = false));
   ...
   item.sticky ||                    // never hide sticky notifications
   notificationList.hasFocus() ||    // never hide notifications with focus
   isMouseOverToast                  // never hide notifications under mouse
   ) {
       hideAfterTimeout();
   ```
   If the timeout fires while the pointer is on the toast, the timer restarts from zero. The same block also waits while the window is unfocused ("we wait for the window to gain focus again before triggering the timeout again").
2. **Godot** `editor/gui/editor_toaster.cpp`:
   ```cpp
   // Check if one element is hovered, if so, don't elapse time.
   ...
   // Reset the timers when hovered.
   ```
   Godot also resets the timers on hover, for every toast rather than only the hovered one.

Recommendation: **keep — a toast under the pointer (or with keyboard focus) does not auto-hide, and the 12 s start over when the pointer leaves.** Conventions: VS Code `isMouseOverToast` and Godot "Reset the timers when hovered". Optionally, also wait while the app window is unfocused (VS Code).

Confidence: high.

---

## W35 · Shared background-work popup layout (fig 9)

Current drawing: the title row sits at the bottom and expands upward, one row per operation with "7 / 12", and × only hides. ADR-0452 (wt3, `docs/decisions/0452-long-running-background-work-shows-in-one-shared-popup-at.md`) rests on user decisions ("플러그인 준비중이 밑에 잇는게 좋지 않음?", "닫으면 되지 않음? 백그라운드로 계속 될거아냐"). Its convention notes (Unreal forums, JetBrains help, VS Code) quote no lines, so its evidence for the layout is thin.

Cases

1. **Godot toasts grow upward from a bottom anchor.** `editor/gui/editor_toaster.cpp`:
   ```cpp
   // This is kind of a workaround because it's hard to keep the VBox anchored to the bottom.
   void EditorToaster::_update_vbox_position() {
   ...
       pos.y -= vbox_size.y + 5 * EDSCALE;
   ```
   The list sits above its bottom button and grows upward. This matches "title row at the bottom, expands upward".
2. **Godot background progress: one row per task, label + step bar.** `editor/gui/progress_dialog.cpp`, `BackgroundProgress::_add_task`:
   ```cpp
   t.hb = memnew(HBoxContainer);
   Label *l = memnew(Label);
   l->set_text(p_label + " ");
   ...
   t.progress = memnew(ProgressBar);
   ...
   t.progress->set_max(p_steps);
   ```
   Each operation gets one row. Progress is counted in steps and drawn as a small bar, not as "n / m" text.
3. **VS Code: each progress operation is its own notification** (`progressService.ts` `withNotificationProgress` → `notificationService.notify`, see W27). That gives one entry per operation in the shared toast stack.

No source found for the "7 / 12" text form. No source found for "× hides it and the work continues" either; that is a user decision (ADR-0452 item 3).

Recommendation: **keep the layout**: a list anchored at the bottom that grows upward (Godot) and one row per operation (Godot `BackgroundProgress`; VS Code, one notification per operation). For the count: **no source found — keep simplest: "7 / 12" text.** Godot's step bar is the only quoted alternative. The × behaviour stays as the user decided.

Confidence: medium.

---

## Sources fetched

- github.com/microsoft/vscode: `src/vs/workbench/browser/parts/titlebar/windowTitle.ts`, `src/vs/workbench/browser/workbench.contribution.ts`, `src/vs/workbench/browser/parts/notifications/notificationsToasts.ts`, `src/vs/workbench/services/progress/browser/progressService.ts`, `src/vs/workbench/services/auxiliaryWindow/browser/auxiliaryWindowService.ts`
- github.com/godotengine/godot: `editor/docks/editor_dock_manager.cpp`, `editor/docks/editor_dock.cpp`, `editor/gui/window_wrapper.cpp`, `editor/gui/editor_toaster.cpp`, `editor/gui/progress_dialog.cpp`, `editor/editor_node.cpp`
- github.com/JetBrains/intellij-community: `platform/platform-impl/src/com/intellij/openapi/wm/impl/ProjectFrameHelper.kt`, `PlatformFrameTitleBuilder.kt`
- learn.microsoft.com: the Windows App SDK `FlyoutPlacementMode` enum page
- jetbrains.com/help/idea/notifications.html
- Not reachable: intellij `BalloonLayoutImpl.java` and `FloatingDecorator.kt` (404 at the guessed paths), jetbrains.com/help/idea/background-tasks.html (404)
