# Phone and tablet UI elements: what other apps do

- **Status**: survey, no decision
- **Date**: 2026-12-27
- **Method**: source read of three phone apps in local clones (Paseo `bbe3f173`, 2026-08-25; Orca `df7460af`, 2026-08-20; T3 Code `5378f87f`, 2026-09-18), official docs of Herdr, Moshi, Orca, Claude and Codex, help pages or posts of mainstream apps, and Android, Material and Apple guidance. Nothing was run on a device and no screenshot was opened for this report. One collector, no cross-review.
- **Confidence**: certain = read in source or official text · likely = follows from what was read, not traced end to end · uncertain = second-hand, old, or a search summary only
- **Limits of the clones**: they are 3 to 4 months old. Orca's current docs already differ (see E1, E6); where they differ, both are given with their date.
- **Not covered here**: breakpoints and narrow desktop windows (separate worker). First screens, status grouping, approvals, terminal width: `mobile-usage-patterns-2026-12-22.md`.

## Conclusion

Fairly uniform across the apps read:

1. A list is the home screen; opening an item shows one thing at a time; a wide screen docks the same list beside the content.
2. The open item's title or a tab count opens a full list of open things.
3. Long press opens the menu that right click opens on the PC. Apple says the same actions must also be in the main interface; Orca and Paseo show a visible "⋮".
4. The software keyboard's Enter makes a new line; a button sends.
5. Settings and list-detail screens become drill-down with a back button.
6. Deleting asks for confirmation; stopping a turn does not.
7. Pairing is a QR scan with "paste the code" as the second way.

Apps split on:

- **Bottom bar or not**: mainstream apps have one; Paseo and T3 Code do not; Orca added one after the clone was taken.
- **Stop button**: shares the send spot in Paseo and T3 Code; separate in Orca and Moshi.
- **What a sideways swipe does**: next pane or tab (Herdr, Moshi, Obsidian, Chrome) or open the list (Paseo, Slack, Obsidian on the content).
- **Tool detail**: sheet (Paseo) or expand in place (T3 Code, Orca, Moshi).

Thin evidence: user-made splits on a tablet. None of the three source-read apps offers them in its native tablet app; Obsidian is the only close match read.

## E1. Top-level navigation

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo | No bottom bar. The agent list is a panel to the left of the content, opened by a swipe; a second panel (file explorer) is on the right | [gestures.ts:37](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/mobile-panels/gestures.ts#L37) | certain |
| T3 Code | No bottom bar. Thread list is Home; thread, terminal and settings are pushed screens. In the split layout the thread list is a permanent sidebar | [Stack.tsx:580](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/Stack.tsx#L580) · [AdaptiveWorkspaceLayout.tsx:257](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/layout/AdaptiveWorkspaceLayout.tsx#L257) | certain |
| Orca, Aug clone | Host list is home, gear at top right; wide screen docks the workspace list in a resizable, hideable sidebar | [index.tsx:675](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/index.tsx#L675) · [_layout.tsx:97](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/_layout.tsx#L97) | certain |
| Orca, current docs | Home has a customizable tab bar: "By default, Activity is the fourth tab. Open More to see Usage or customize the tab bar." Sessions, Workspaces and Feed are named as parts of Home; the exact tab list is not stated | [Orca mobile docs](https://orca.dev/docs/mobile) | certain (text), exact tabs uncertain |
| Herdr | Inbox (all agents by need) plus Spaces. Foldable or iPad: "the sidebar and the terminal side by side". Whether these are bottom tabs is not stated | [herdr.dev/mobile](https://herdr.dev/mobile/) | certain |
| Moshi | Home, and a sidebar with a Workspaces / Agents switch. On iPad it "docks as its own column" | [Moshi sidebar](https://getmoshi.app/docs/sidebar) | certain |
| Slack | Moved from a sidebar to a bottom tab bar because the old navigation was "confusing and unconventional"; Home, DMs, You are named | [Slack 2020 post](https://slack.com/blog/productivity/simpler-more-organized-slack-mobile-app) (2020; today's tabs unconfirmed) | certain for 2020 |
| Telegram Android | Four bottom tabs since Feb 2026: Chats, Contacts, Settings, Profile. The hamburger menu was removed | [9to5Google](https://9to5google.com/2026/02/07/telegram-for-android-redesign-goes-all-in-on-liquid-glass-rolling-out-now/) | likely (press) |
| GitHub Mobile | Has a bottom bar with Profile; long-pressing Profile switches accounts | [GitHub docs](https://docs.github.com/en/get-started/using-github/github-mobile) | certain |
| Material | Bottom bar: "three to five destinations" on compact and medium windows. Rail: three to seven. Navigation drawer "is being deprecated", use the expanded rail | [MDC BottomNavigation](https://github.com/material-components/material-components-android/blob/3271f491bca411ef2945b1187f0dba2bb32e89d0/docs/components/BottomNavigation.md) · [MDC NavigationRail](https://github.com/material-components/material-components-android/blob/3271f491bca411ef2945b1187f0dba2bb32e89d0/docs/components/NavigationRail.md) · [MDC NavigationDrawer](https://github.com/material-components/material-components-android/blob/3271f491bca411ef2945b1187f0dba2bb32e89d0/docs/components/NavigationDrawer.md) | certain |
| Android | Bar when width or height is compact; "Navigation rail for everything else" | [Adaptive navigation](https://developer.android.com/develop/ui/compose/layouts/adaptive/build-adaptive-navigation) | certain |
| Apple | "Consider using a tab bar first"; avoid a More tab; on iPad a tab bar can turn into a sidebar | [HIG sidebars](https://developer.apple.com/design/human-interface-guidelines/sidebars) · [HIG tab-bars](https://developer.apple.com/design/human-interface-guidelines/tab-bars) | certain |

**Common pattern:** list as home; the same list docked on a tablet. **Split:** bottom bar (Slack, Telegram, GitHub, current Orca) against none (Paseo, T3 Code).

## E2. Many open things

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo | Below the header, one row shows the active tab with a down arrow; tapping it opens the list of tabs. The switcher has no search | [workspace-screen.tsx:736](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/screens/workspace/workspace-screen.tsx#L736) | certain |
| Orca, Aug clone | Sideways-scrolling tab strip with "+"; long press (400 ms) on a tab opens its menu | [[worktreeId].tsx:4417](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/session/%5BworktreeId%5D.tsx#L4417) · [[worktreeId].tsx:4449](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/session/%5BworktreeId%5D.tsx#L4449) · [[worktreeId].tsx:4498](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/session/%5BworktreeId%5D.tsx#L4498) | certain |
| Orca, current docs | "Tap the tab count in the session header to open the sidebar", grouped by needs you / working / idle; New tab is there. Tap the title or long-press a row for Close, Close others, Close left / right | [Orca mobile docs](https://orca.dev/docs/mobile) | certain |
| T3 Code | No tabs: the thread list is the switcher | [Stack.tsx:580](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/Stack.tsx#L580) | likely |
| Chrome Android | Switch-tabs button right of the address bar opens a grid; drag in the grid to reorder. New tab is in the More menu | [Chrome help](https://support.google.com/chrome/answer/2391819?hl=en&co=GENIE.Platform%3DAndroid) | certain |
| Obsidian phone | Tabs button in the bottom bar opens a switcher. Close by swiping a card left or right, or X. Long press for more. Long press on the button: new tab, undo close, close all | [Obsidian help: Mobile/Navigation](https://github.com/obsidianmd/obsidian-help/blob/e985dd640686d3bc88bb70b7ed2a788b72eb38e4/en/Mobile/Navigation.md) | certain |
| Obsidian tablet | "On tablets, tabs are at the top of the screen, like on desktop" | [Obsidian help: User interface/Tabs](https://github.com/obsidianmd/obsidian-help/blob/e985dd640686d3bc88bb70b7ed2a788b72eb38e4/en/User%20interface/Tabs.md) | certain |
| Moshi | Sidebar list of every workspace, tab and agent; long press → Close (after confirmation), Reorder, Move to | [Moshi sidebar](https://getmoshi.app/docs/sidebar) | certain |

**Common pattern:** a button showing the current tab or the count opens a full list (Paseo, current Orca, Chrome, Obsidian phone, Moshi). Orca went from a strip to count plus grouped list. Tablets keep the strip (Obsidian).

## E3. Moving to the neighbour

| App | What it does | Source | Confidence |
|---|---|---|---|
| Herdr | "swipe the header to go to the next pane of its tab, or tap the tab's map to see all of its panes" | [herdr.dev/mobile](https://herdr.dev/mobile/) | certain |
| Chrome | Swiping the toolbar switches tabs. The help page describes only the button | [ToolbarSwipeLayout.java](https://github.com/chromium/chromium/blob/93067c0b85f44f34d48a67ebe0d94593f9079ecd/chrome/android/java/src/org/chromium/chrome/browser/compositor/layouts/ToolbarSwipeLayout.java) | likely (class read, not run) |
| Obsidian phone | Swiping the bottom bar moves to the next or previous tab; swiping the content opens the left or right sidebar | [Obsidian help: Mobile/Navigation](https://github.com/obsidianmd/obsidian-help/blob/e985dd640686d3bc88bb70b7ed2a788b72eb38e4/en/Mobile/Navigation.md) | certain |
| Moshi | Content: one finger = next tab, two fingers = next pane; dragging the header right opens the sidebar. All remappable | [Moshi gestures](https://getmoshi.app/docs/gestures) · [Moshi sidebar](https://getmoshi.app/docs/sidebar) | certain |
| Blink (iOS) | Swipe the content to switch shells; two-finger tap makes a new one | [Blink docs](https://docs.blink.sh/) | certain |
| Paseo | Content swipe opens the agent list (right) or explorer, not the next tab. Needs 15 px sideways, and does not start while something is scrolled to the right. On mobile web it starts only within 32 px of the edge | [gestures.ts:87](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/mobile-panels/gestures.ts#L87) · [gesture-intent.ts:4](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/mobile-panels/gesture-intent.ts#L4) | certain |
| Slack | Swipe right for workspaces or back, left for the last conversation; "all actions that are available via swipe gesture are also accessible by visible onscreen buttons" | [Slack 2020 post](https://slack.com/blog/productivity/simpler-more-organized-slack-mobile-app) | certain for 2020 |
| Android | Back is "an inward swipe from either the left or the right edge" and may interfere with app elements there; apps can exclude rectangles | [Gesture navigation](https://developer.android.com/develop/ui/views/touch-and-input/gestures/gesturenav) | certain |
| Apple | Page dots suit an ordered list of peers, at most about 10, not hierarchy. Gestures supplement buttons and do not replace them | [HIG page-controls](https://developer.apple.com/design/human-interface-guidelines/page-controls) · [HIG gestures](https://developer.apple.com/design/human-interface-guidelines/gestures) | certain |

**Split:** on a bar (Herdr, Chrome, Obsidian) or on the content (Moshi, Blink). A swipe on a bar does not compete with sideways-scrolling code (inference). Page dots: none found in the peer apps' docs read.

## E4. Right click, double click, hover, drag

| App | What it does | Source | Confidence |
|---|---|---|---|
| Orca | Long press (400 ms) on a host card opens actions, and the card also has a visible "⋮"; docs: "long-press still works as a shortcut". Workspace rows: long press only in the clone | [MobileHostCard.tsx:72](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/components/MobileHostCard.tsx#L72) · [MobileHostCard.tsx:117](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/components/MobileHostCard.tsx#L117) · [Orca mobile docs](https://orca.dev/docs/mobile) · [index.tsx:1198](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/index.tsx#L1198) | certain |
| Paseo | The "⋮" shows on hover on the PC and always on touch. Menus set to sheet mode become bottom sheets when compact. Tooltips open on press where enabled for mobile | [sidebar-workspace-row-content.tsx:378](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/sidebar/sidebar-workspace-row-content.tsx#L378) · [menu-context.ts:112](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/ui/menu/menu-context.ts#L112) · [tooltip.tsx:251](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/ui/tooltip.tsx#L251) | certain |
| Paseo, long press and drag on one row | Holding still 180 ms arms drag; holding still 450 ms opens the menu; clear vertical or sideways movement cancels both. Haptic tick at each | [use-long-press-drag-interaction.ts:71](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/sidebar/use-long-press-drag-interaction.ts#L71) · [sidebar-gesture-arbitration.ts:8](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/utils/sidebar-gesture-arbitration.ts#L8) | certain |
| T3 Code | Tap opens; long press opens the row menu; swipe shows two actions | [thread-list-v2-items.tsx:1071](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/thread-list-v2-items.tsx#L1071) · [thread-swipe-actions.tsx:60](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/home/thread-swipe-actions.tsx#L60) | certain |
| Moshi | Long press on a sidebar row for everything; moving to another workspace is a "Move to…" menu item, reordering a "Reorder…" item | [Moshi sidebar](https://getmoshi.app/docs/sidebar) | certain |
| Orca, reorder | A dedicated drag handle ("Drag to reorder"), used for the shortcut key list only | [DragReorderList.tsx:299](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/components/DragReorderList.tsx#L299) · [TerminalShortcutSettings.tsx:231](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/components/TerminalShortcutSettings.tsx#L231) | certain |
| Apple | "Always make context menu items available in the main interface, too"; "Offer alternative ways to accomplish drag-and-drop actions", such as menu commands; prefer undo for drops | [HIG context-menus](https://developer.apple.com/design/human-interface-guidelines/context-menus) · [HIG drag-and-drop](https://developer.apple.com/design/human-interface-guidelines/drag-and-drop) | certain |
| Android | Floating context menu opens on touch and hold | [Menus](https://developer.android.com/develop/ui/views/components/menus) | certain |
| Material 1 (old) | "Long press is not used to display a contextual menu"; it selects | [M1 gestures](https://m1.material.io/patterns/gestures.html) | certain, superseded |

**Common pattern:** long press = right click, tap = open (no double tap found), plus a visible button in Orca and Paseo. Reparenting by drag inside a tree on touch: no example found; Moshi uses a menu item.

## E5. Splits on a tablet

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo | User-made splits exist only in the web / desktop build: `supportsDesktopPaneSplits` returns `isWeb`; the comment says touch tablets get the desktop shell without that code | [layout.ts:47](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/constants/layout.ts#L47) | certain |
| Orca, T3 Code | Only fixed columns (list + content, optional side panel) with a draggable divider. No user-made slots found | [_layout.tsx:117](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/_layout.tsx#L117) · [workspace-pane-divider.tsx:21](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/layout/workspace-pane-divider.tsx#L21) | likely |
| Obsidian tablet | Tabs and splits as on desktop. Documented ways to split: right-click a tab → Split right / down, or drag a tab to the edge of another. The touch form of right-click is not documented | [Obsidian help: User interface/Tabs](https://github.com/obsidianmd/obsidian-help/blob/e985dd640686d3bc88bb70b7ed2a788b72eb38e4/en/User%20interface/Tabs.md) | certain (docs), touch form uncertain |
| Obsidian, resizing | A plugin added touch resizing ("Hold down on a line for a brief moment then move as it lights up"); its README says this is built in since 1.13 | [resize-mobile-split-view](https://github.com/churnish/resize-mobile-split-view/tree/21be903498b38bac2901bd60135dd4b51fc3740d) | likely |
| Moshi | tmux / Herdr splits stay in the terminal; with "touch mouse" on, hold then drag moves the divider and a two-finger tap is a right-click. Pinch can zoom one pane | [Moshi gestures](https://getmoshi.app/docs/gestures) | certain |
| Termius | A Workspace shows sessions one at a time (Focus mode) or all at once (Split view); the page does not say how this works on touch | [Termius docs](https://docs.termius.com/) | certain (text) |
| Android split screen | Drag the divider to resize; drag it to the screen edge to leave | [Multi-window](https://developer.android.com/develop/ui/compose/layouts/adaptive/support-multi-window-mode) | certain |
| iPadOS 26 | Free windows: drag the bottom-right handle, or Window → Move & Resize → Left & Right | [iPad guide](https://support.apple.com/guide/ipad/ipad08c9970c/ipados) | certain |
| VS Code for the Web | Runs on iPad; "smaller screens may have certain limitations". Nothing on split gestures | [VS Code docs](https://code.visualstudio.com/docs/remote/vscode-web) | certain |

Touch area of a divider: T3 Code 44 pt (visible line 1 px, 2 px while dragging, [source](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/layout/workspace-pane-divider.tsx#L68)); Orca 24 ([source](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/_layout.tsx#L18)); Paseo a 24 × 88 grip in the middle on touch against 10 px for a mouse ([source](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/resize-handle.tsx#L334)). All certain.

**Split / thin:** no common way to make a split by touch was found. Resizing by dragging a widened divider is common; leaving by dragging to the edge is the Android system behaviour.

## E6. Chat input

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo | Enter sends only in a wide web window (`isWeb && !isCompact`); otherwise it makes a new line | [input.tsx:1588](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/composer/input/input.tsx#L1588) | certain |
| T3 Code, Orca | Multiline field with a send button; no send-on-Enter wiring found for the software keyboard. T3 Code has a hardware-keyboard submit on iOS | [MobileNativeChatComposer.tsx:215](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/session/MobileNativeChatComposer.tsx#L215) · [T3ComposerEditorView.swift:128](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/modules/t3-composer-editor/ios/T3ComposerEditorView.swift#L128) | likely |
| Moshi | "Type a prompt and tap send"; Command-Enter on a hardware keyboard; swipe down on the composer hides the keyboard | [Moshi chat view](https://getmoshi.app/docs/chat-view) | certain |
| KakaoTalk, Telegram, Slack | Kakao and Telegram offer "Enter sends" as a setting; Slack mobile makes a new line | search summaries only, no official page opened | uncertain |
| Send / stop: shared spot | Paseo and T3 Code: with text the button sends; empty while the agent runs it is Stop | [input.tsx:811](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/composer/input/input.tsx#L811) · [ThreadComposer.tsx:304](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/ThreadComposer.tsx#L304) | certain |
| Send / stop: separate | Orca: Stop with a label in a row above the input. Moshi: Stop on the "Working" row, turning to "Interrupting…" | [MobileNativeChatView.tsx:407](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/session/MobileNativeChatView.tsx#L407) · [Moshi chat view](https://getmoshi.app/docs/chat-view) | certain |
| Queued messages | Paseo: rows with Edit and Send now. T3 Code: shown in the conversation as "Pending" with a pencil; the send label becomes "Queue" when offline or when others wait | [index.tsx:662](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/composer/index.tsx#L662) · [ThreadFeed.tsx:1640](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/ThreadFeed.tsx#L1640) · [ThreadComposer.tsx:320](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/ThreadComposer.tsx#L320) | certain |
| Offline | Orca clone: typing stays possible, sending is locked, placeholder "Reconnecting…". Orca docs now: sends queue on the phone and go in order on reconnect | [MobileNativeChatView.tsx:443](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/session/MobileNativeChatView.tsx#L443) · [Orca mobile docs](https://orca.dev/docs/mobile) | certain |
| Codex mobile | Users report that sending during a run did nothing (May 2026) or always queued instead of steering (iOS, open) | [#22746](https://github.com/openai/codex/issues/22746) · [#24128](https://github.com/openai/codex/issues/24128) | user reports |
| Tool detail: sheet | Paseo: compact screens open a bottom sheet; wide ones expand in place | [message.tsx:3070](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/message.tsx#L3070) | certain |
| Tool detail: in place | T3 Code: one line, tap to expand, long press to copy. Orca: a run folds to one line, plus a global "Tools / Collapse" toggle. Moshi: tap a card; a setting chooses how much is shown | [thread-work-log.tsx:773](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/thread-work-log.tsx#L773) · [MobileNativeChatMessage.tsx:183](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/session/MobileNativeChatMessage.tsx#L183) · [Moshi chat view](https://getmoshi.app/docs/chat-view) | certain |

**Common pattern:** Enter = new line, button = send; tool output collapsed to one line; waiting messages visible and editable (Paseo, T3 Code). **Split:** Stop shares the spot 2 : 2; details in a sheet 1, in place 3.

## E7. Three-pane and tab-list screens

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo settings | Phone: the section list is a screen and a section is pushed on top; wide: list left, content replaced | [settings-screen.tsx:1330](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/screens/settings-screen.tsx#L1330) | certain |
| T3 Code settings | A grouped list of rows, each opening its own titled screen | [SettingsRouteScreen.tsx:139](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/settings/SettingsRouteScreen.tsx#L139) · [Stack.tsx:169](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/Stack.tsx#L169) | certain |
| Orca files | File list and preview are separate routes | [routes](https://github.com/stablyai/orca/tree/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/files) | likely (file layout) |
| Android list-detail | Compact and medium: list or detail, and back returns to the list. Expanded: both. When narrowing, the detail stays | [Canonical layouts](https://developer.android.com/develop/ui/compose/layouts/adaptive/canonical-layouts) | certain |
| Android settings | Overview list → subscreens; the row label "must match the subscreen title"; 15 or more settings → subscreens; add search when deep | [Settings pattern](https://developer.android.com/design/ui/mobile/guides/patterns/settings) | certain |
| Apple | A split view belongs in a regular, not a compact, environment; people expect a Back button in the top toolbar | [HIG split-views](https://developer.apple.com/design/human-interface-guidelines/split-views) · [HIG gestures](https://developer.apple.com/design/human-interface-guidelines/gestures) | certain |

**Common pattern:** drill-down, one level per screen, title = the row tapped, back button plus system back. No app read shows a folder tree, list and detail as three phone levels; that case is an extension of the two-level rule.

## E8. Terminal

| App | What it does | Source | Confidence |
|---|---|---|---|
| Paseo | Two fixed rows: Esc Tab Ctrl ↑ Shift keyboard / Alt Paste ← ↓ → Enter | [terminal-virtual-keyboard.ts:25](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/terminal/runtime/terminal-virtual-keyboard.ts#L25) | certain |
| T3 Code | One row: esc, modifiers (ctrl + alt or cmd + ctrl), tab, paste, clear, arrows, ~ \| / -. A modifier arms for one key. Font by A- / A+ in a menu, range 8 to 20 | [ThreadTerminalRouteScreen.tsx:568](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/terminal/ThreadTerminalRouteScreen.tsx#L568) · [ThreadTerminalRouteScreen.tsx:123](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/terminal/ThreadTerminalRouteScreen.tsx#L123) · [settings.ts:145](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/packages/contracts/src/settings.ts#L145) | certain |
| Orca | Sideways-scrolling key row, reorderable, custom keys; compose box by default, "Live" sends each character. Pinch snaps to a text size; when text is wider than the screen, drag sideways to pan. Display only, the PC does not change | [terminal-accessory-keys.ts:202](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/terminal/terminal-accessory-keys.ts#L202) · [Orca mobile docs](https://orca.dev/docs/mobile) · [terminal-settings.tsx:311](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/terminal-settings.tsx#L311) · [terminal-webview-html.ts:1717](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/terminal/terminal-webview-html.ts#L1717) | certain |
| Herdr | Esc, Ctrl, Tab, arrows, editable; a separate compose for longer text, images and dictation, sent "as one paste, then Enter" | [herdr.dev/mobile](https://herdr.dev/mobile/) | certain |
| Moshi | Ctrl, Esc, Tab, D-pad, Sidebar, Paste, History + dictation, Chat View, keyboard toggle; editable. Pinch = font size; Ctrl double tap locks | [Moshi keyboard](https://getmoshi.app/docs/keyboard) · [Moshi gestures](https://getmoshi.app/docs/gestures) | certain |
| Blink | Pinch = size | [Blink docs](https://docs.blink.sh/) | certain |

**Common pattern:** Esc, Tab, Ctrl, arrows in all five; Paste in four (Paseo, T3 Code, Orca, Moshi). Pinch zoom in Orca, Moshi, Blink. **Split:** compose box (Orca, Herdr) against typing straight in (Paseo, T3 Code; Herdr has both).

## E9. Connecting to and choosing a PC

| App | What it does | Source | Confidence |
|---|---|---|---|
| Orca | Camera scan with steps; "Paste code instead" on the same screen, also when the camera is refused | [pair-scan.tsx:230](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/pair-scan.tsx#L230) | certain |
| T3 Code | "Add Environment": host and code fields, scan button in the header | [ConnectionsNewRouteScreen.tsx:192](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/connection/ConnectionsNewRouteScreen.tsx#L192) | certain |
| Paseo | A choice of methods: scan QR, paste link | [add-host-method-modal.tsx:95](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/components/add-host-method-modal.tsx#L95) | certain |
| Codex | PC shows the QR; each phone is paired with each host | [Codex remote docs](https://learn.chatgpt.com/docs/remote-connections) | certain |
| Host place | Orca clone: host cards are the home. T3 Code: one mixed list with an environment filter in the header menu. Moshi: a rail of hosts at the left edge of the sidebar with green / orange / gray dots, hidden with one host. Herdr: one list across machines | [index.tsx:799](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/index.tsx#L799) · [HomeHeader.android.tsx:31](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/home/HomeHeader.android.tsx#L31) · [Moshi sidebar](https://getmoshi.app/docs/sidebar) · [herdr.dev/mobile](https://herdr.dev/mobile/) | certain |
| T3 Code, reconnecting | After 800 ms the brand in the header is replaced by the status, so nothing shifts. A screen without data says "Cached data remains available" and offers "Retry now" | [WorkspaceConnectionTitle.tsx:18](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/home/WorkspaceConnectionTitle.tsx#L18) · [EnvironmentConnectionNotice.tsx:42](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/connection/EnvironmentConnectionNotice.tsx#L42) | certain |
| Paseo, reconnecting | A delayed "Reconnecting" toast that stays until connected, over the conversation | [agent-panel.tsx:909](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/panels/agent-panel.tsx#L909) | certain; that the chat stays readable: likely |
| Orca, reconnecting | Dot + text under the title, tap to retry; wording hardens from "Reconnecting…" to "Can't connect" to "Can't reach desktop". Docs: recent chat messages appear after a relaunch | [[worktreeId].tsx:4366](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/session/%5BworktreeId%5D.tsx#L4366) · [connection-health.ts:94](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/transport/connection-health.ts#L94) · [Orca mobile docs](https://orca.dev/docs/mobile) | certain |

**Common pattern:** QR first, paste or type second; short drops hidden, then a small status near the title or a toast, not a blocking screen, while something is loaded. **Split:** hosts as home (Orca clone) against one mixed list with a filter (T3 Code, Herdr).

## E10. Destructive actions

| App | What it does | Source | Confidence |
|---|---|---|---|
| T3 Code | Delete is in the long-press menu and always asks ("will be permanently deleted, including its terminal history"). Newer list: swipe gives settle and snooze, and a full swipe runs the primary action. Older list: the second swipe button is Delete | [useThreadListActions.ts:200](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/home/useThreadListActions.ts#L200) · [thread-list-v2-items.tsx:529](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/thread-list-v2-items.tsx#L529) · [thread-swipe-actions.tsx:281](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/home/thread-swipe-actions.tsx#L281) | certain |
| Orca | Menu → red Delete → confirm dialog. No row swipe found | [index.tsx:1358](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/app/h/%5BhostId%5D/index.tsx#L1358) | certain |
| Moshi | Close "after a confirmation" | [Moshi sidebar](https://getmoshi.app/docs/sidebar) | certain |
| Paseo | Closing a terminal tab asks first; archive has a warning listing uncommitted changes | [workspace-screen.tsx:2468](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/screens/workspace/workspace-screen.tsx#L2468) · [en.ts:851](https://github.com/getpaseo/paseo/blob/bbe3f173275fe9ba6cf78c9695939003fa57b39c/packages/app/src/i18n/resources/en.ts#L851) | certain |
| Herdr | Swipe left on an inbox row sends Esc; swipe right pins or marks read | [herdr.dev/mobile](https://herdr.dev/mobile/) | certain |
| Claude app | A user reports that swiping a session archives it at once and is triggered by accident while scrolling; asks for a confirmation or a setting. Closed as not planned | [#106366](https://github.com/anthropics/claude-code/issues/106366) | user report |
| Stopping a turn | One tap, no confirmation, in Paseo, T3 Code, Orca and Moshi | see E6 | likely |
| Material | Snackbars can offer undo for an action just taken; dialogs interrupt and "should be used sparingly" | [MDC Snackbar](https://github.com/material-components/material-components-android/blob/3271f491bca411ef2945b1187f0dba2bb32e89d0/docs/components/Snackbar.md) · [MDC Dialog](https://github.com/material-components/material-components-android/blob/3271f491bca411ef2945b1187f0dba2bb32e89d0/docs/components/Dialog.md) | certain |
| Apple | Destructive choice at the top of an action sheet, Cancel at the bottom; an alert with a destructive action needs Cancel | [HIG action-sheets](https://developer.apple.com/design/human-interface-guidelines/action-sheets) · [HIG alerts](https://developer.apple.com/design/human-interface-guidelines/alerts) | certain |

**Common pattern:** menu + confirm for delete (4 of 4 terminal / agent apps that document it: T3 Code, Orca, Moshi, Paseo for terminals). Swipe is used for reversible actions, except T3 Code's older list. Swipe with undo: no example found in the peer apps; Obsidian has "undo closing a tab".

## E11. Touch target and text size

| App | What it does | Source | Confidence |
|---|---|---|---|
| Android | At least 48 × 48 dp, 8 dp or more apart; about 9 mm. The icon may be 24 dp with padding | [Android Accessibility Help](https://support.google.com/accessibility/android/answer/7101858?hl=en) · [Compose defaults](https://developer.android.com/develop/ui/compose/accessibility/api-defaults) | certain |
| Apple, controls | iOS / iPadOS: default 44 × 44 pt, minimum 28 × 28 pt | [HIG accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility) | certain |
| Apple, text | iOS / iPadOS: default 17 pt, minimum 11 pt; let text grow by at least 200 percent | [HIG typography](https://developer.apple.com/design/human-interface-guidelines/typography) · [HIG accessibility](https://developer.apple.com/design/human-interface-guidelines/accessibility) | certain |
| Material, text | No minimum text size found in the pages opened | — | not found |
| Practice | T3 Code: 44 pt divider area, but a 28 pt pencil with 8 extra around it. Orca: small icons with 8 extra around them | [workspace-pane-divider.tsx:68](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/layout/workspace-pane-divider.tsx#L68) · [ThreadFeed.tsx:1647](https://github.com/pingdotgg/t3code/blob/5378f87f99175bded2b9241876319567875aca03/apps/mobile/src/features/threads/ThreadFeed.tsx#L1647) · [MobileHostCard.tsx:118](https://github.com/stablyai/orca/blob/df7460af41b15ed5a93d789ea65677756b9eab3d/mobile/src/components/MobileHostCard.tsx#L118) | certain |

**Common pattern:** 48 dp meets both platforms' default.

## Gaps

- **Not opened:** m3.material.io and m2.material.io return only a title without scripts, so Material facts come from Google's component docs on GitHub and developer.android.com. Discord's help page and blog did not answer; its layout (bottom tabs, swipe a message to reply) was seen in a search summary only: uncertain.
- **KakaoTalk:** no official page describing its tabs or Enter setting was found; the help centre page opened held only menus.
- **Enter key in Slack, Telegram, KakaoTalk:** search summaries only.
- **Tablet splits:** how a touch user opens the split menu in Obsidian is not documented. Termius and Blink split gestures were not found in the pages opened.
- **Google's end-user help on split screen:** two addresses returned 404; developer docs were used instead.
- **Claude app and Codex phone screens:** docs describe little of the layout; the first report's screenshots remain the best source.
- **Tree reparenting by touch:** no example in the apps read; file managers and note apps other than Obsidian were not searched.
- **Android back-gesture exclusion limits:** the page allows excluding rectangles; a size limit was not read and is unconfirmed.
- Clones are 3 to 4 months old; Paseo and T3 Code were not checked against their current heads.
