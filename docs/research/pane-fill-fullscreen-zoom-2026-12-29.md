# Fill a pane, focus marks, full screen and app zoom: what known products do

Read on 2026-12-29. Everything below was read in source or docs opened in this run. Nothing was run on screen. Rows marked **[inference]** follow from the code but no line states the behaviour. Nothing rests on memory.

## Sources (line numbers are for these commits)

| Short name | Where |
|---|---|
| WT | https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/ (TerminalApp/ unless a folder is given) |
| WT docs | https://github.com/MicrosoftDocs/terminal/blob/886e4d1083adcf5d0ea6bd80a33d499a87b01da0/TerminalDocs/ |
| tmux | https://github.com/tmux/tmux/blob/3.6/ (release tag 3.6) |
| tmux master | https://github.com/tmux/tmux/blob/85f6027346562fc930e1f0a4588e684f07f57ede/ |
| iTerm2 | https://github.com/gnachman/iTerm2/blob/7eacc6e434946f904e5fa4d6a286ede484f15085/sources/ |
| WezTerm | https://github.com/wezterm/wezterm/blob/5bd1a6af071cb65279e1bd0bd2aa2b455adb0050/ |
| Zed | https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/ |
| VS Code | https://github.com/microsoft/vscode/blob/97b635a8255ca02a193f0b871d14739430fa1589/src/vs/ |
| Konsole | https://github.com/KDE/konsole/blob/1271a4918c5e43ebb9ab17cb760e45f9d95c1688/src/ |
| Chromium | https://github.com/chromium/chromium/blob/main/ (main on the read date, no commit pinned) |
| Orca, herdr, herdr-app | local clones under C:/Users/kimsunzun/AppData/Local/Temp/claude/s/574354876898/scratchpad/fs/ . Orca paths "tp/" = orca/src/renderer/src/components/terminal-pane/ |

herdr (terminal UI) and herdr-app (desktop app) are separate code and differ in places, so they have separate rows.

tmux master is being rewritten: any number of panes may be zoomed at once (tmux master tmux.1:4127). The rows use release 3.6.

## 1. Fill: ends or stays

### Overview

| Product | (a) split | (b) filled pane closes | (c) focus by key | (d) pane opened by script/CLI | (e) tab away and back | (f) restart | (g) one pane |
|---|---|---|---|---|---|---|---|
| Windows Terminal | ends | ends | direction key: **moves** to the new pane; focusPane by id: ends | ends | stays | saved | nothing happens |
| tmux 3.6 | ends (-Z: new pane filled) | ends | ends (-Z: moves) | ends, same command | stays | no save | nothing happens |
| iTerm2 | ends | ends | **moves** | ends [inference] | stays | saved | menu item disabled |
| WezTerm | ends | ends | ends (option false: key does nothing) | ends | stays | not found | no guard: marks it filled |
| Zed (ToggleZoom) | ends | ends | ends | see row | not comparable | centre pane no, docks yes | no guard: also covers the docks |
| VS Code (editor group) | ends | ends | ends | ends if the editor is shown in another group | not comparable | saved | nothing happens |
| Konsole | ends | ends | no exit call; hidden pane is not shown [inference] | ends | stays | not saved | action disabled |
| Orca | ends | ends | ends | reveal: ends; CLI split: **stays** [inference] | stays | saved | nothing happens |
| herdr | ends | ends | **moves** | ends; tab-move into a filled tab refused | stays | saved | nothing happens |
| herdr-app | ends | ends | **moves** | with focus: ends; without focus: **stays** | stays | saved | nothing happens |

### Evidence

| Product | Behaviour | Source | Quote |
|---|---|---|---|
| WT | (a) ends; (d) a command-line split runs the same split action [inference for the CLI route] | TerminalPage.cpp:2152-2159, 2942 | "Anything that modifies the state of the pane tree should probably un-zoom the focused pane first, so that the user can see the full pane tree again." |
| WT | (b) ends, and so does the close of any other pane of the tab | Tab.cpp:1479-1488; TabManagement.cpp:820 | "If the pane closes out from underneath us, and it's zoomed, we want to be able to make sure to update our state accordingly to un-zoom that pane." |
| WT | (c) direction key moves the fill. The older comment at TerminalPage.cpp:2158 still lists "Moving focus between panes" as an exit; the code does not do that | Tab.cpp:918-920; 2008 | "if (_zoomedPane) { UpdateZoom(newFocus); }" / "Updates the zoomed pane when the focus changes" |
| WT | (c) focusPane by id ends it | AppActionHandlers.cpp:1163 | "_UnZoomIfNeeded(); args.Handled(activeTab->FocusPane(paneId));" |
| WT | (e) state is a member of the tab | Tab.h:168 | "std::shared_ptr<Pane> _zoomedPane{ nullptr };" |
| WT | (f) saved with the layout | Tab.cpp:634-640 | "we start without any panes zoomed so toggle zoom will enable zoom." |
| WT | (g) | AppActionHandlers.cpp:311 | "Don't do anything if there's only one pane. It's already zoomed." |
| tmux | (a)(d) ends; -Z fills the new one | cmd-split-window.c:109; tmux.1 split-window | "window_push_zoom(wp->window, 1, args_has(args, 'Z'));" / "zooms if the window is not zoomed, or keeps it zoomed if already zoomed." |
| tmux | (b) ends on the exit of any pane | server-fn.c:373 | "server_unzoom_window(w);" |
| tmux | (c) default keys carry no -Z, so it ends; -Z moves it | key-bindings.c:394,408; cmd-select-pane.c:231,240; tmux.1:3459 | "bind -N 'Select the pane above the active pane' -r Up { select-pane -U }" / "keeps the window zoomed if it was zoomed." |
| tmux | (g) | window.c:661 | "if (window_count_panes(w) == 1) return (-1);" |
| tmux | (f) state is a flag in the server's memory (window.c:674); it ends with the server [inference] | window.c:674 | "w->flags \|= WINDOW_ZOOMED;" |
| iTerm2 | (a) | TerminalView/PTYTab.m:3483 | "if (isMaximized_) { [self unmaximize]; }" (in splitVertically:newSession:before:targetSession:) |
| iTerm2 | (b), also for any hidden pane | PTYTab.m:3285, 3294-3296 | "Unmaximize if the session's view is in idMap_ (the normal maximized case, where every pane's view is in idMap_)." |
| iTerm2 | (c) moves: the next pane's view replaces the shown one | PTYTab.m:1541-1546 | "if (isMaximized_ && ![self sessionIsFloating:session]) { [root_ replaceSubview:[[root_ subviews] objectAtIndex:0] with:session.view]; }" |
| iTerm2 | (f) saved and restored | PTYTab.m:4907 | "if ([root[TAB_ARRANGEMENT_IS_MAXIMIZED] boolValue]) { [self maximize]; }" |
| iTerm2 | (g) enabled only when filled or with several panes | AppKit/iTermApplicationDelegate.m:517-522 | "hasMaximizedPane]) { return YES; } else if (... hasMultipleSessions]) { return YES; } else { return NO; }" |
| WezTerm | (a)(d) ends | mux/src/tab.rs:1925-1927 | "Ensure that we're not zoomed, otherwise we'll end up in a bogus split state (https://github.com/wezterm/wezterm/issues/723)" |
| WezTerm | (b) ends | tab.rs:1635 | "If we removed the zoomed pane, un-zoom our state!" |
| WezTerm | (c) ends by default | docs/config/lua/config/unzoom_on_switch_pane.md:5-9 | "If false, the ActivatePaneDirection command will have no effect if the active pane is zoomed. If true, the active pane will be unzoomed first and then switched." |
| WezTerm | (g) no pane count check | tab.rs:905-908 | "pane.set_zoomed(true); pane.resize(size).ok(); self.zoomed.replace(pane);" |
| Zed | (a) the new pane takes the focus, which ends it | crates/workspace/src/workspace.rs:5185, 5131-5134 | "window.focus(&pane.focus_handle(cx), cx);" / "If a center pane is zoomed, unzoom it." |
| Zed | (b) | crates/workspace/src/pane.rs:2228 | "if self.zoom_out_on_close && self.items.is_empty() && close_pane_if_empty && self.zoomed { cx.emit(Event::ZoomOut); }" |
| Zed | (c) and focus into a dock | workspace.rs:6423, 5133 | "if pane != &self.active_pane \|\| dock_to_reveal.is_some() { pane.update(cx, \|pane, cx\| pane.set_zoomed(false, cx)); }" |
| Zed | (d) showing a covered panel ends it. An item added without focus: no exit call seen | workspace.rs:5077-5078 | "Open the panel of the given type, dismissing any zoomed items that would obscure it (e.g. a zoomed terminal)." |
| Zed | (f) docks have a saved zoom field; the saved centre pane has none | crates/workspace/src/persistence/model.rs:201, 391-395 | "pub zoom: bool" / "pub struct SerializedPane { active: bool, children: Vec<SerializedItem>, pinned_count: usize }" |
| VS Code | (a)(b) the grid leaves it before any add or remove | base/browser/ui/grid/gridview.ts:1237-1239, 1293-1295 | "if (this.hasMaximizedView()) { this.exitMaximizedView(); }" |
| VS Code | (c) and (d) | workbench/browser/parts/editor/editorPart.ts:858; editorGroupView.ts:1325-1328 | "if (this.hasMaximizedGroup() && !this.isGroupMaximized(group)) { this.unmaximizeGroup(); }" / "If preserveFocus is enabled, we only restore but never activate the group." (restore also runs the exit) |
| VS Code | (d) exception: an editor opened as inactive in another group neither activates nor restores it, so the fill stays [inference] | editorGroupView.ts:1322 | "else if (openEditorOptions.active)" |
| VS Code | (f) saved in the grid state | grid.ts:805; gridview.ts:1872 | "else if (node.maximized) { serializedLeafNode.maximized = true; }" |
| VS Code | (g) | editorPart.ts:507 | "return; // need at least 2 groups to be maximized" |
| VS Code, maximized panel | opening an editor ends it; an automatic open does not end a maximized secondary side bar | workbench/browser/layout.ts:459-466 | "Only an explicit user action should disrupt the chosen layout." |
| Konsole | (a), and D-Bus createSplit (ViewManager.cpp:1635-1639) uses the same split | widgets/ViewContainer.cpp:452 | "viewSplitter->clearMaximized();" |
| Konsole | (b), also for any pane of the tab | ViewManager.cpp:714 | "Before deleting the view, let's unmaximize if it's maximized." |
| Konsole | (c) focusNext only sets the focus | widgets/ViewSplitter.cpp, focusNext | "targetTerminal->setFocus(Qt::OtherFocusReason);" |
| Konsole | (f) saved per pane: id, columns, lines, folder, command; per splitter: orientation and widgets | ViewManager.cpp:1250-1278 | no field for the fill |
| Konsole | (g) action enabled only with a split | ViewManager.cpp:414-415 | "action->setEnabled(splitCount > 1);" |
| Orca | (a) | tp/layout/split/use-terminal-pane-split-actions.ts:53 | "Splitting exits the expanded view so the new pane is visible, like the keyboard split." |
| Orca | (b) ends when the filled pane is gone or one pane is left; stays when another hidden pane closes | tp/layout/expand/expanded-pane-layout.ts:177-179 | "if (panes.length <= 1 \|\| !panes.some((pane) => pane.id === paneId)) { setExpandedPane(null)" |
| Orca | (c) | tp/input/keyboard/terminal-keyboard-action-dispatch.ts:148-159 | "if (expandedPaneIdRef.current !== null) { setExpandedPane(null); restoreExpandedLayout()" |
| Orca | (d) going to a hidden pane from elsewhere ends it | tp/input/focus/focus-terminal-pane-event.ts:59 | "Toggling the expanded pane collapses it, as moving to another pane does." |
| Orca | (d) a pane activated by a host layout update ends it | tp/layout/reconciliation/use-host-terminal-layout-reconciliation.ts:165 | "An expanded sibling would keep the activated pane hidden" |
| Orca | (d) the local CLI split route calls splitPane with no exit, and the layout code puts the fill back [inference: stays] | tp/mounting/terminal-pane-mount-events.ts:66-97; expanded-pane-layout.ts:185-193 | "zoom's override must be lifted while the tree reshapes, then re-applied" |
| Orca | (f) | tp/layout/terminal-pane-layout-restore.ts:39-43 | "deps.setExpandedPane(restoredExpandedPaneId)" |
| Orca | (g) | terminal-keyboard-action-dispatch.ts:186 | "if (panes.length < 2) { return }" |
| herdr | (a)(d) every split clears it, with or without focus; (b) so does the close of any pane | herdr/src/workspace/tab.rs:408-412, 512 | "if focus_new_pane { self.layout.focus_pane(new_id); } ... self.zoomed = false;" |
| herdr | (c) moves | herdr/src/app/actions.rs:4401-4425 | "fn navigate_pane_changes_focus_while_zoomed()": "assert!(state.workspaces[0].zoomed);" |
| herdr | (d) moving a pane into a filled tab is refused | herdr/src/app/api/panes.rs:1041-1065 | "PaneMoveReason::ZoomedTab" |
| herdr | (f) / (g) | herdr/src/persist/snapshot.rs:398; herdr/src/app/actions.rs:831-835 | "zoomed: tab.zoomed" / "PaneZoomNoopReason::SinglePane" |
| herdr-app | (a)(d) ends only when the new pane takes the focus | herdr-app/src/model.rs:353-356 | "if focus { c.zoomed = None; c.focus(&new_pane); }" |
| herdr-app | (b) stays when another hidden pane closes and two or more are left | model.rs:416-418 | "One pane left is all there is to show: the zoom ends with the split." |
| herdr-app | (c) moves. Released change: "Pane navigation keys work while a pane is zoomed; the zoom follows you to the next pane." (CHANGELOG.md:125) | model.rs:128-133 | "A zoomed tab shows the pane it focuses, never a hidden one." |
| herdr-app | (f) / (g) | herdr-app/src/mirror.rs:53-58, 210; model.rs:501 | "zoomed: Option<String>" / "A tab with one pane doesn't zoom." |

**Agreed**
- (a) A split the user makes ends the fill: 10 of 10.
- (b) Closing the filled pane ends it: 10 of 10.
- (c) No product read lets the keyboard focus go to a pane that stays hidden on purpose. Konsole is the one with no code for the case.
- (e) The state belongs to the tab: 8 of 8 that have tabs with panes. Two (Zed, VS Code) put the tabs inside the pane, so the case does not arise.
- (g) One pane: nothing happens or the action is disabled in 8 of 10.

**Split**
- (c) Ends: tmux default, WezTerm default, Zed, VS Code, Orca. Moves with the focus: Windows Terminal, iTerm2, herdr, herdr-app.
- (d) Ends whatever the focus: Windows Terminal, tmux, WezTerm, Konsole, herdr. Stays when the new pane does not take the focus: herdr-app. Orca's CLI split appears to stay.
- (f) Saved: Windows Terminal, iTerm2, VS Code, Orca, herdr, herdr-app. Not saved: Konsole, Zed's centre pane, tmux.
- Another (hidden) pane closes: ends in Windows Terminal, tmux 3.6, iTerm2, VS Code, Konsole, herdr. Stays in Orca, herdr-app and, by its code, WezTerm.

**No precedent found**: new content arriving in an already existing hidden pane by script. No exit code was found in the terminals, and none documents the case. VS Code's rule for editors is the nearest.

## 2. Mark, mouse exit, key, menu

| Product | Mark | Mouse exit | Default key | Menu item | Source | Quote |
|---|---|---|---|---|---|---|
| WT | magnifier icon in the tab header, before the title | pane right-click menu (setting off by default) or the command palette; the icon has no click handler | none | "Toggle pane zoom" in the pane menu, only with 2+ panes | TabHeaderControl.xaml:35-40; TerminalPage.cpp:5647,5685; TerminalSettingsModel/MTSMSettings.h:111; WT docs panes.md:195 | "The togglePaneZoom action is not bound to any keys by default, but it can be accessed through the command palette" |
| tmux | "Z" after the window name in the status line | right-click pane menu: Zoom/Unzoom (mouse mode) | prefix z | same menu | tmux.1:6642; key-bindings.c:70,403 | "The window's active pane is zoomed." / "#{?window_zoomed_flag,Unzoom,Zoom}" |
| iTerm2 | symbol in the corner of the pane | View menu item | Cmd+Shift+Enter | "Maximize Active Pane", with a check mark while on | Drawing/iTermIndicatorsHelper.m:426; MainMenu/Base.lproj/MainMenu.xib:1319-1323; iTermApplicationDelegate.m:737 | "This is a maximized split pane." |
| WezTerm | "[Z] " in the window title | none found | Ctrl+Shift+Z | command palette entry "Toggle Pane Zoom" | wezterm-gui/src/termwindow/mod.rs:2059; docs/config/default-keys.md:89; commands.rs:1593 | "if pos.is_zoomed { "[Z] " }" |
| Zed | Maximize button in the pane's tab bar turns into Minimize | the same button | Shift+Escape | tooltip "Zoom Out"; no menu bar item found | pane.rs:4397-4407; assets/keymaps/default-windows.json:26 | "if zoomed { "Zoom Out" } else { "Zoom In" }" |
| VS Code | icon button in the group's title, shown only while filled | the same button; double click on a tab if set to maximize | Ctrl+K Ctrl+M | editor title "..." menu: "Maximize Group" / "Unmaximize Group" | editorActions.ts:1220-1240; editor.contribution.ts:518-519; multiEditorTabsControl.ts:1286 | "title: localize('unmaximizeGroup', "Unmaximize Group")" |
| Konsole | checked button in the pane header | the same button | Ctrl+Shift+E | View > Split View > Toggle maximize current view | widgets/TerminalHeaderBar.cpp:182-188; ViewManager.cpp:323; doc/manual/index.docbook:948 | "Restore terminal" |
| Orca | Minimize button in the tab, shown only while filled; in the title bar when there is no tab bar | the same button | **Mod+Shift+Enter** | pane menu "Expand Pane" / "Collapse Pane" | orca/src/renderer/src/components/tab-bar/terminal-tabs/SortableTab.tsx:285-301; orca/src/shared/keybindings/definitions-core-4.ts:24-29; tp/context-menu/TerminalContextMenu.tsx:301-308 | "title={t(..., 'Collapse pane')}" / "defaultBindings: platformBindings(['Mod+Shift+Enter'])" |
| herdr | "Z" after the tab name; optional ZOOM label | pane right-click menu "Zoom" | prefix+z | same menu | herdr/src/client/shell/tabs.rs:375; context_menu.rs:69; src/config/model.rs:1176 | "format!("{} Z", tab.label)" |
| herdr-app | "Z" after the tab name | pane header button (on hover) "unzoom", or the pane menu | Ctrl+Shift+Z | pane menu "Zoom" | herdr-app/defaults/mods/tabs/main.js:121; defaults/mods/pane/main.js:90; defaults/keys.json:58 | "child(c.zoomed ? ... Z : name)" |

**Agreed**
- Every product shows a mark while filled.
- A mouse way out exists in 9 of 10; only WezTerm has none that was found.
- Ctrl/Cmd+Shift+Enter has two direct precedents: iTerm2 and Orca.

**Split**
- Place of the mark: in the tab (Windows Terminal, tmux, herdr, herdr-app, Orca), in the pane (iTerm2, Zed, VS Code, Konsole), in the window title (WezTerm).
- The mark is also the exit button in Orca, Zed, VS Code and Konsole. It is only a sign in Windows Terminal, tmux and herdr.

**No precedent found**: nothing open here.

## 3. Terminals of the hidden panes

| Product | Behaviour | Source | Quote |
|---|---|---|---|
| tmux master | left as they were, stated in the manual | tmux master tmux.1:4129 | "Applications in panes covered by a zoomed pane keep their terminal size until they become visible again." |
| tmux 3.6 | left: hidden panes lose their layout cell. A window resize while filled unzooms, resizes every pane, and zooms again | window.c:667-670; resize.c:40-59 | "If the window is zoomed, unzoom." ... "Restore the window zoom state." |
| WezTerm | left; only the filled pane is resized, also on a window resize | tab.rs:1145-1147 | "if let Some(zoomed) = &self.zoomed { self.size = size; zoomed.resize(size).ok(); }" |
| herdr | left; only the focused pane is resized | herdr/src/ui/panes.rs:386-416 | "if tab.zoomed { let focused_id = tab.layout.focused(); ... rt.resize(" |
| Konsole | left; hidden views do not count for the size | session/Session.cpp:900-902 | "select largest number of lines and columns that will fit in all visible views": "if (!view->isHidden() &&" |
| WT | left [inference]: the other panes are taken out of the UI tree, so they get no size change | Pane.cpp:2374-2376 | "we'll need to remove it from our UI tree. Easy way: just remove both children." |
| iTerm2 | left [inference]: only the maximized view goes into the new root; the old size is kept for the return | PTYTab.m:7706-7729, 7808 | "savedSize_ = [temp frame].size;" |
| Orca | left [inference]: siblings are hidden with style.display and the fit cannot measure them. It does call the fit for every pane | expanded-pane-layout.ts:28, 151-154 | "for (const p of panes) { safeFit(p) }" |
| Zed, VS Code, herdr-app | not settled in this run | - | - |

**Agreed**: hidden terminals keep their size and get the real one when shown again. Stated or explicit in tmux, WezTerm, herdr and Konsole; inferred for three more. No product was found that resizes them on fill.
**Split**: on a window resize while filled, tmux 3.6 resizes the hidden panes at once; WezTerm and herdr wait.
**No precedent found**: none for resizing hidden terminals to the filled size.

## 4. Focus mark of a tree beside panes (F6)

| Product | Behaviour | Source | Quote |
|---|---|---|---|
| VS Code | F6 goes round the parts (editor, panel, secondary side bar, status bar, activity bar, side bar, chat) and skips hidden ones | workbench/browser/actions/navigationActions.ts:318-341, 384 | "primary: KeyCode.F6" |
| VS Code | the side bar itself gets no frame. The mark is on the tree row: focused row outlined, selected row in the active colour; without focus the selected row turns to the inactive colour | base/browser/ui/list/listWidget.ts:939, 980, 1007-1008; platform/theme/common/colors/listColors.ts:25-47 | "An active list/tree has keyboard focus, an inactive does not." (dark: #04395E active, #37373D inactive) |
| VS Code | high contrast only: a frame round a focused tree that has no focused row | workbench/browser/media/style.css:319-333 | "we still need to handle the empty tree or no focus item case" |
| VS Code | the last active editor keeps its **full** mark. The tab colour follows the active *group*, not the keyboard focus | multiEditorTabsControl.ts:1853, 1935, 1950 | "this.redrawTabSelectedActiveAndDirty(this.groupsView.activeGroup === this.groupView, ...)" |
| VS Code | dimming what has no focus is an option, off by default. It covers editors and terminals | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/accessibility/browser/unfocusedViewDimmingContribution.ts | "ensureBoolean(configurationService.getValue(AccessibilityWorkbenchSettingId.DimUnfocusedEnabled), false)" |
| Zed | F6 = next part. It skips closed docks | assets/keymaps/default-windows.json:643; workspace.rs:9250-9254 | "title bar, left dock, editor, right dock, bottom dock, status bar. Closed docks are skipped." |
| Zed | tree: a border on the active row, only while the panel has the focus and the mouse is not down | crates/project_panel/src/project_panel.rs:6216-6218 | "let show_focused_border = !self.mouse_down && is_active && self.contains_focus(window, cx);" |
| Zed | the active tab of a pane without the focus is **dimmed**, also when a dock has the focus | pane.rs:2871 | "deemphasized: !self.has_focus(window, cx)," |
| Orca | no F6 binding found in the shortcut table; Ctrl+Shift+0 focuses the worktree list | orca/src/shared/keybindings/definitions-core-1.ts:271-277 | "platformBindings(['Mod+Shift+0'])" |
| Orca | sidebar row: a ring on the focused row, by :focus-visible | orca/src/renderer/src/components/sidebar/threads/unified/ThreadRowFrame.tsx:66 | "focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-worktree-sidebar-ring" |
| Orca | active tab is dimmed in an unfocused *split group*. The flag compares groups; no line was found that dims it because the sidebar has the focus | orca/src/renderer/src/components/emulator-pane/EmulatorPaneOverlayLayer.tsx:113 (same rule in BrowserPaneOverlayLayer.tsx:261) | "unfocusedSplitGroup={groups.length > 1 && tab.groupId !== focusedGroupId}" |

**Agreed**: all three mark the focused **row** of the tree and draw no frame round the whole tree. In VS Code and Zed the mark depends on the keyboard focus.
**Split**: the last active editor keeps its full mark in VS Code and is dimmed in Zed. Orca: unknown for the sidebar case.
**No precedent found**: a frame round the whole side bar as the normal mark. VS Code's high contrast frame for an empty tree is the closest.

## 5. Full screen

| Product | Behaviour | Source | Quote |
|---|---|---|---|
| WT | F11 while maximized covers the monitor and remembers that the window was maximized | WindowsTerminal/IslandWindow.cpp:1097 | "_fWasMaximizedBeforeFullscreen = IsZoomed(hWnd);" |
| WT | leaving returns to **maximized**, not to the normal size | IslandWindow.cpp:1119-1125 | "If the window was previously maximized, re-maximize the window." |
| WT | from a normal window: old position and size, adjusted for a changed DPI or monitor and kept inside the work area | IslandWindow.cpp:1111-1112, 1159 | "The window is restored to its previous position, migrating that previous position to the window's current monitor" |
| WT | the system Restore command also leaves full screen | IslandWindow.cpp:707-710 | "if (wparam == SC_RESTORE && _fullscreen) { ShouldExitFullscreen.raise();" |
| WT | tabs are hidden in full screen, unless the user turned full screen tabs on | WindowsTerminal/NonClientIslandWindow.cpp:1182-1190 | "return !_borderless && (!_fullscreen \|\| _showTabsFullscreen);" |
| WT, dialog open | F11 does **not** act [inference]. The page's key handler is attached to the tab row, the command palette, suggestions and pane contents. None is on the dialogs, and the direct key path handles Alt+Space only | TerminalPage.xaml:26,148,156; TerminalPage.cpp:1898-1919 | "if (vkey == VK_SPACE && modifiers.IsAltPressed() && down)" |
| VS Code, custom dialog open | F11 does **not** act: the dialog stops every command not on a short list (quit, reload, copy, cut, paste, select all); toggleFullScreen is not on it | workbench/browser/parts/dialogs/dialog.ts:18-27, 41-43 | "if (!allowableCommands.has(resolved.commandId) && ...) { EventHelper.stop(event, true); }" |
| VS Code, native dialog (the default) | the system message box has the keyboard, so F11 does not reach the window [inference] | workbench/electron-browser/desktop.contribution.ts:292-295 | "'window.dialogStyle' ... 'default': 'native'" |
| Chrome, dialog open (Windows) | F11 **acts** for a browser-drawn dialog that does not use the key: the shortcut goes on to the parent window [inference from the route; no line names F11] | ui/views/focus/focus_manager.cc:558, 659-687 | "return RedirectAcceleratorToParentWidget(accelerator);" |
| Chrome | full screen is never disabled as a command while full screen is on | chrome/browser/ui/browser_command_controller.cc, UpdateCommandEnabled(IDC_FULLSCREEN) | "const bool fullscreen_enabled = is_fullscreen \|\| profile()->GetPrefs()->GetBoolean(prefs::kFullscreenAllowed);" |
| Chrome | a modal dialog drops *page* full screen by itself, for security; the function leaves F11 full screen alone | chrome/browser/ui/views/frame/browser_view.cc:6141; content/browser/web_contents/web_contents_impl.cc:8395-8396 | "Unlike modal dialogs (which drop fullscreen via SetWebContentsBlocked)" / "ignoring browser fullscreen and fullscreen-within-tab modes" |

**Agreed**: only Windows Terminal was asked about the maximized case: maximized comes back as maximized.
**Split**: with a dialog open, F11 is blocked in VS Code and, by its code, in Windows Terminal. In Chrome the route lets it through.
**No precedent found**: nothing open here. The dialog rows for Windows Terminal, VS Code's native dialog and Chrome were read, not seen; a 1-minute try of each on Windows would settle them.

## 6. Zoom of a whole app window (VS Code)

| Case | Behaviour | Source | Quote |
|---|---|---|---|
| Zoom In / Out | applies to the active window only, by default | workbench/electron-browser/desktop.contribution.ts:211-214 | "'window.zoomPerWindow': { 'type': 'boolean', 'default': true" |
| New window from a zoomed one | does **not** take over the zoom. It starts at the window.zoomLevel setting | platform/windows/electron-main/windowsStateHandler.ts:452-456; windowImpl.ts:1752-1758 | "zoomLevel: undefined, // do not inherit zoom level" |
| Editor moved into its own window | **takes over** the zoom of the active window | workbench/services/auxiliaryWindow/electron-browser/auxiliaryWindowService.ts:179-187 | "Zoom level (either explicitly provided or inherited from main window)": "windowZoomLevel = getZoomLevel(getActiveWindow());" |
| Restart | each window's own zoom is saved with it | windowImpl.ts:1594, 1637, 1651; auxiliaryWindowService.ts:267 | "zoomLevel: this.customZoomLevel" |
| zoomPerWindow = false | the level is written to the setting and applied to all windows, so new windows have it | workbench/electron-browser/actions/windowActions.ts:135-139 | "await configurationService.updateValue(BaseZoomAction.ZOOM_LEVEL_SETTING_KEY, level);" |

**Agreed / split**: one product asked, so there is nothing to compare. Inside VS Code the rule is: a part torn off a window keeps that window's zoom, an independent new window starts at the default.
**No precedent found**: nothing open here.

## Not settled

- Hidden terminals in Zed, VS Code and herdr-app (question 3).
- Orca: whether a CLI split really leaves the new pane hidden, and what the active tab shows while the sidebar has the focus.
- F11 with a dialog open, on screen, in all three products.
- WezTerm: whether anything saves the fill over a restart. No such code was looked for beyond the mux and docs folders.
