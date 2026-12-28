# Narrow desktop windows and phone/tablet breakpoints: what other products do

- **Status**: survey, no decision
- **Date**: 2026-12-27
- **Method**: read source of 12 desktop apps (5 local clones, 7 fresh shallow clones), then checked the 5 local clones' key numbers against upstream on 2026-12-26. Official text from Apple, Microsoft, Android, Tailwind and Bootstrap. Web search for closed products. No app was run.
- **Confidence**: certain = read in source or official text · likely = follows from what was read, not traced end to end or not seen running · uncertain = old, second-hand or not confirmed
- **Counting**: the 12 apps were picked for relevance, so the counts are not market shares.

## Conclusion

**Q1. Does a narrow desktop window become the phone layout?** Practice is split, and most apps read do not do it.

- **9 of 12 do not use a phone layout on the desktop.** Six keep their normal frame (Orca, vibe-kanban, VS Code, Windows Terminal, Zed, Signal). One turns only its side panels into overlays (T3 Code). Two fall back to a one-column form of the desktop UI (Telegram, HuLa).
- **3 of 12 do switch by width, desktop included** (Paseo, Readest, Herdr).
- **User-made splits are not thrown away.** Of 8 apps with user-made splits, 7 keep every pane on screen. Paseo shows one pane and keeps the split layout in its store.
- **The closest precedent chose "phone only on a phone".** VS Code's Agents window (chat sessions in a grid) says the phone layout "is only applied on actual mobile devices so that resizing a desktop window below 640px does not switch the agents workbench into phone mode".
- **The counter-example is just as close.** Paseo switches at any narrow width, but lowered its limit after half-screen windows fell into the phone layout: 768, then 720, now 600.

**Q2. Is there a standard rule?** Yes for the method, no for the number.

- **Method**: Apple, Android and Microsoft all say to decide by the space the window has, not by the device type or screen. That guidance is about choosing a layout; it does not say a desktop app must have a phone layout.
- **Number**: there is no shared one. The phone limit is 600 on Android and 640 on Windows. Apple's pages give none; the system reports compact or regular. Real apps read here use 600, 640, 767 and similar.

## Q1: desktop window made narrow

| Product | Min window size | Behaviour when narrow | User splits kept? | Switch by | Confidence |
|---|---|---|---|---|---|
| Paseo (Electron) | none set | below 600: phone layout, one pane plus tab switcher | hidden, layout kept, returns when wide | width | certain; return likely |
| T3 Code (Electron) | 400x360 (was 840x620) | below 768 the sidebar is an overlay sheet; at 980 and below the right panel is too | yes (terminal splits) | width | certain |
| Orca (Electron) | 600x400 | no phone layout found; right sidebar width is clamped | yes | none (phone app is separate) | likely |
| vibe-kanban (Tauri) | 800x600 | phone layout exists at 767 and below, but the minimum blocks it | no user splits | width, not reachable | certain |
| Herdr (terminal UI) | not a window | at 64 columns or fewer: one-column frame, sidebar and tab bar gone | yes, drawn in the smaller area | width in columns | certain; splits likely |
| VS Code, main window | 400x270; 600 wide if the panel is at the side | normal frame stays | yes, 220 minimum per editor group | none | certain; overflow not traced |
| VS Code, Agents window | same app | desktop layout at any width | yes | mobile OS **and** width under 640 | certain |
| Windows Terminal | 460 wide | window stops shrinking at the panes' combined minimum | yes | none | certain; combined minimum likely |
| Zed | 360x240 | normal frame stays | yes, 80 wide minimum when dragging | none | likely |
| Telegram Desktop | 380x480 | below 640 of body width: one column, list or chat | no user splits | width | certain |
| Signal Desktop | 300x200 | two columns stay; no width-driven collapse found | no user splits | none | likely |
| Readest (Tauri) | none set on main window | below 640 (some bars also by height): phone bars and sheets | yes, books stay in a grid | width; plus platform for tablets | certain |
| HuLa (Tauri) | 330x480 | below about 824: list only, chat area removed; still desktop screens | no user splits | OS for phone screens, width for the collapse | certain |

VS Code is one product with two rows, so the table has 13 rows for 12 products.

### Agent-management apps

- **Paseo**. The Electron window sets no minimum: [main.ts:869](https://github.com/getpaseo/paseo/blob/cfb8720f6f19a78a293ef10ac76c9467bf28b037/packages/desktop/src/main.ts#L869) (certain). The limit is `COMPACT_VIEWPORT_MAX_WIDTH = 600`: [viewport-model.ts:17](https://github.com/getpaseo/paseo/blob/cfb8720f6f19a78a293ef10ac76c9467bf28b037/packages/app/src/shell-layout/viewport-model.ts#L17). The mode is compact, single pane (touch tablets) or split panes: [layout-mode.ts](https://github.com/getpaseo/paseo/blob/cfb8720f6f19a78a293ef10ac76c9467bf28b037/packages/app/src/shell-layout/layout-mode.ts) (certain). Going compact changes only the mode value in the store, so the split layout is untouched: [workspace-layout-store.ts:1458](https://github.com/getpaseo/paseo/blob/cfb8720f6f19a78a293ef10ac76c9467bf28b037/packages/app/src/stores/workspace-layout-store.ts#L1458) (certain; the return to splits was not seen running).
  - History: [PR 1983](https://github.com/getpaseo/paseo/pull/1983) (July 2026) "Half-screen desktop windows now keep the pinned desktop layout instead of switching to the compact mobile shell". It moved 768 to 720 because 320 of sidebar plus 400 of content fits. [ce412d04c3](https://github.com/getpaseo/paseo/commit/ce412d04c3) (October 2026) aligned the styles to 600 (certain).
- **T3 Code**. Minimum 400x360: [DesktopAppSettings.ts:62](https://github.com/pingdotgg/t3code/blob/63ee0d0e57116d1c63e2fb371797b7371b193326/apps/desktop/src/settings/DesktopAppSettings.ts#L62). [PR 28223](https://github.com/pingdotgg/t3code/pull/28223) (November 2026) lowered it because 840x620 "doesn't fit a half or quarter screen tile". The sidebar becomes a sheet at 767 and below: [sidebar.tsx:128](https://github.com/pingdotgg/t3code/blob/63ee0d0e57116d1c63e2fb371797b7371b193326/apps/web/src/components/ui/sidebar.tsx#L128). The right panel limit is 980: [rightPanelLayout.ts](https://github.com/pingdotgg/t3code/blob/63ee0d0e57116d1c63e2fb371797b7371b193326/apps/web/src/rightPanelLayout.ts#L1). Terminal splits are equal grid tracks with no narrow branch: [ThreadTerminalDrawer.tsx:1604](https://github.com/pingdotgg/t3code/blob/63ee0d0e57116d1c63e2fb371797b7371b193326/apps/web/src/components/ThreadTerminalDrawer.tsx#L1604) (certain). The phone app is separate code.
- **Orca**. Minimum 600x400: [main-window-visual-lifecycle.ts:103](https://github.com/stablyai/orca/blob/392dfc48ba07cee8aadec3bd084bc99389529d92/src/main/window/main-window/main-window-visual-lifecycle.ts#L103) (certain). In the local clone (`df7460af`) the right sidebar is clamped to leave 320 for the rest (`I:/Engram_Workspace/opensource/orca/src/renderer/src/components/right-sidebar/right-sidebar-width.ts:2`), and panes have a 50 minimum when dragged (`src/renderer/src/lib/pane-manager/pane-divider-drag.ts:15`). A search of `src/renderer` for media queries and width hooks found no frame switch (likely).
- **vibe-kanban**. Minimum 800x600: [main.rs:385](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/tauri-app/src/main.rs#L385). Phone limit 767: [useIsMobile.ts:3](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/packages/web-core/src/shared/hooks/useIsMobile.ts#L3) (certain). So the phone layout serves browsers, not the desktop window (inference). It keeps hidden tabs mounted "to preserve WebSocket connections and scroll positions" (`I:/Engram_Workspace/opensource/vibe-kanban/packages/web-core/src/pages/workspaces/WorkspacesLayout.tsx:207-209`, `78580443`).
- **Herdr**. The narrow frame drops sidebar and tab bar and gives the rest to the pane area: [config.rs:416](https://github.com/herdrdev/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/src/client/shell/config.rs#L416) (certain). The default of 64 columns is a user setting. No code that hides or zooms panes when narrow was found in `src/app`, `src/server` or `src/ui` of the local clone (`2ecf19a9`), so splits stay (likely).

### Apps with user-made splits

- **VS Code, main window**. Minimum sizes: [window.ts:23](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/platform/window/common/window.ts#L23). The 600 applies when the panel is left or right: [window.ts:628](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/electron-browser/window.ts#L628). Editor group minimum 220x70: [editor.ts:29](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/browser/parts/editor/editor.ts#L29) (certain). What happens when groups need more than the window has was not traced.
- **VS Code, Agents window**. The rule and its reason are in [layoutPolicy.ts:36](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/sessions/browser/layoutPolicy.ts#L36): "desktop browsers and Electron always report `desktop` regardless of width". On phones it shows one session "while retaining the desktop split topology", and "Phone dimensions do not overwrite desktop geometry": [MOBILE.md:71](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/sessions/MOBILE.md#L71) (certain). Its limits are under 640 phone and under 1024 tablet.
- **Windows Terminal**. Minimum width 460: [IslandWindow.h:158](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/WindowsTerminal/IslandWindow.h#L158). The minimum handed to Windows passes through the pane tree, whose minimum adds up side-by-side panes: [IslandWindow.cpp:469](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/WindowsTerminal/IslandWindow.cpp#L469), [Pane.cpp:2858](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/TerminalApp/Pane.cpp#L2858) (code certain, combined effect likely).
- **Zed**. Minimum 360x240: [zed.rs:413](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/zed/src/zed.rs#L413). Pane minimum 80x100: [pane_group.rs:23](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/workspace/src/pane_group.rs#L23) (certain). No narrow branch was seen in the pane code (likely).
- **Obsidian** (closed). No official minimum or narrow rule found. A user asks for foldable splits because in a half-width window they "get too narrow" ([forum, 2025](https://forum.obsidian.md/t/temporarily-fold-split-screen-sections/106651)), which suggests splits stay (likely). Its API defines `isPhone` as "a mobile app that has very limited screen space" and `isTablet` as one with enough ([obsidian.d.ts](https://github.com/obsidianmd/obsidian-api/blob/master/obsidian.d.ts)), so phone and tablet are cases of the mobile app only (certain).
- **JetBrains**. Only [size guidance for dialogs and tool windows](https://plugins.jetbrains.com/docs/intellij/window-sizes.html) was found, such as 200x500 for a vertical tool window. Nothing on narrow main windows.

### Mainstream apps with a phone sibling

- **Telegram Desktop**. Minimum 380x480: [window.style:13](https://github.com/telegramdesktop/tdesktop/blob/ee5819bf3913f9e61cb4135c07bb37f58798711e/Telegram/SourceFiles/window/window.style#L13). One column when the body is narrower than 260 + 380 = 640: [window_session_controller.cpp:2925](https://github.com/telegramdesktop/tdesktop/blob/ee5819bf3913f9e61cb4135c07bb37f58798711e/Telegram/SourceFiles/window/window_session_controller.cpp#L2925) (certain).
- **Signal Desktop**. Minimum 300x200: [main.main.ts:619](https://github.com/signalapp/Signal-Desktop/blob/2ad75a9dd52da7ff64b042232400183c406ed4a3/app/main.main.ts#L619). The left pane has a 97-wide icon form, chosen from the user's preferred width and not from the window: [leftPaneWidth.std.ts:10](https://github.com/signalapp/Signal-Desktop/blob/2ad75a9dd52da7ff64b042232400183c406ed4a3/ts/util/leftPaneWidth.std.ts#L10) (certain). Message styling changes at 606 and 514 (`ts/util/timelineUtil.std.ts:211`).
- **Discord** (closed). 940x500 in a [2019 reading of the app's code](https://dev.to/essentialrandom/adventures-in-hacking-electron-apps-3bbm) and a [2024 bug report](https://github.com/BetterDiscord/BetterDiscord/issues/1773). Current value unconfirmed (uncertain).
- **Slack** (closed). No first-hand text on narrow windows; two blogs contradict each other, so neither is used. Slack does have a [simplified layout mode](https://slack.com/help/articles/41214514885907-Use-simplified-layout-mode-in-Slack) that shows "one section of Slack at a time", and the user turns it on in settings (certain).
- **Notion, WhatsApp**: nothing first-hand found.

### Tauri apps on desktop and phone

- **Readest**. The main window sets a size but no minimum: [lib.rs:1055](https://github.com/readest/readest/blob/1e3c5014b3458509ed26dd2603632bdf74050d87/apps/readest-app/src-tauri/src/lib.rs#L1055). Phone bars appear when `window.innerWidth < 640`, on any platform: [FooterBar.tsx:287](https://github.com/readest/readest/blob/1e3c5014b3458509ed26dd2603632bdf74050d87/apps/readest-app/src/app/reader/components/footerbar/FooterBar.tsx#L287), [HeaderBar.tsx:197](https://github.com/readest/readest/blob/1e3c5014b3458509ed26dd2603632bdf74050d87/apps/readest-app/src/app/reader/components/HeaderBar.tsx#L197). Books opened side by side stay; two are stacked when the area is taller than wide: [grid.ts:3](https://github.com/readest/readest/blob/1e3c5014b3458509ed26dd2603632bdf74050d87/apps/readest-app/src/utils/grid.ts#L3) (certain). Width alone was not enough on tablets, so the mobile app adds its own rule: [mobileLayout.ts](https://github.com/readest/readest/blob/1e3c5014b3458509ed26dd2603632bdf74050d87/apps/readest-app/src/app/reader/utils/mobileLayout.ts) (certain).
- **HuLa**. The home window opens at 960x720 with a 330x480 minimum: [useLogin.ts:358](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/hooks/useLogin.ts#L358). The phone screens load only on a phone OS: [index.ts:617](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/router/index.ts#L617). The desktop collapses by width when 64 + 160 + 600 no longer fits: [center/index.vue:221](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/layout/center/index.vue#L221), and then removes the chat area: [layout/index.vue:15](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/layout/index.vue#L15) (certain).

## Q2: rules and numbers

| Source | Limits (width) | Decide by |
|---|---|---|
| Android / Material window size classes | 600 · 840 · 1200 · 1600 dp; height 480 · 900 | window |
| Microsoft, Windows apps | 640 · 1008 effective px | window |
| Apple, iOS and iPadOS | no numbers; compact or regular, set by the system | size class |
| Tailwind | 640 · 768 · 1024 · 1280 · 1536 px | viewport |
| Bootstrap | 576 · 768 · 992 · 1200 · 1400 px | viewport |
| Paseo | 600 (720 until October 2026, 768 until July 2026) | window |
| VS Code Agents window | 640 · 1024 | mobile OS, then window |
| Readest | 640, some parts also height 640 | window, plus platform on tablets |
| Telegram Desktop | 640 one column · 932 three columns | window |
| T3 Code (web and desktop) | 768 sidebar · 980 right panel | window |
| vibe-kanban | 768 | window |
| Orca phone app | [700 wide layout](https://github.com/stablyai/orca/blob/392dfc48ba07cee8aadec3bd084bc99389529d92/mobile/src/layout/responsive-layout-metrics.ts#L31) | width plus a tablet check |
| Home Assistant (12-24 report) | 870 | window |

- **Apple**: "Determine layout based on size classes, not device type or orientation" ([HIG, Layout](https://developer.apple.com/design/human-interface-guidelines/layout)). WWDC26 is blunter: the idiom trait "is no longer meaningful for any kind of layout decision" ([session 278](https://developer.apple.com/videos/play/wwdc2026/278/)). iPhone apps are now resizable on iPad and in iPhone Mirroring. For iPad split views: "Account for narrow, compact, and intermediate window widths" ([HIG, Split views](https://developer.apple.com/design/human-interface-guidelines/split-views)). A column split view collapses when the class turns compact ([UISplitViewController](https://developer.apple.com/documentation/uikit/uisplitviewcontroller)) (certain).
- **Apple, Mac**: a window's minimum size can be set through [sizeRestrictions](https://developer.apple.com/documentation/uikit/uiwindowscene/sizerestrictions) (certain). How size classes behave in Mac Catalyst was not confirmed.
- **Microsoft**: "design for the amount of screen space available to your app (the app's window), not the physical screen size" ([breakpoints](https://learn.microsoft.com/en-us/windows/apps/design/layout/screen-sizes-and-breakpoints-for-responsive-design)). This is guidance for desktop windows: NavigationView shrinks to a menu button at 640 and below ([NavigationView](https://learn.microsoft.com/en-us/windows/apps/design/controls/navigationview)), and list/details shows one pane at a time from 320 to 640 ([list/details](https://learn.microsoft.com/en-us/windows/apps/design/controls/list-details)) (certain).
- **Android**: classes are "not intended for *isTablet*-type logic" and follow the window "regardless of the type of device" ([window size classes](https://developer.android.com/develop/ui/compose/layouts/adaptive/use-window-size-classes)) (certain). The compact limit covers 99.96% of phones in portrait. Height under 480 covers 99.78% of phones in landscape, where "two pane layouts are not practical".
- **Where they differ**: a 600 to 640 wide window is medium on Android and small on Windows. The next step is 840 on Android, 1008 on Windows, 768 in Tailwind and Bootstrap. The 768 step is a web habit; none of the three platforms uses it.
- **Tension with VS Code**: it gates on the OS first, which the platform texts advise against for layout. Its stated reason is to protect the desktop window. Inside the mobile OS it still decides by width.

## Corrections to earlier findings

1. **Paseo is 600 now, not 720.** The 12-24 report read the local clone (`bbe3f173`, August 2026).
2. **T3 Code's desktop minimum changed.** The local clone (`5378f87f`) says 840x620, which kept the narrow layout out of reach; upstream is 400x360 since November 2026.
3. **HuLa does react to width on the desktop.** The OS check picks the screens, but the desktop layout also drops the chat area when narrow.

## What this suggests (inference, not a decision)

- "Phone layout only in the mobile build, by window size inside it" has a direct precedent in VS Code's Agents window.
- That choice needs a minimum window size or pane minimums on the desktop. The apps that keep panes rely on one or both.
- Two teams got complaints about half-screen use: Paseo (switched too early) and T3 Code (could not shrink enough). Half of a small laptop screen is the width to test.
- Keep the split layout stored when one pane is shown. Paseo and VS Code both do.

## Gaps

- Nothing was run, so behaviour is read from code. Overflow with many panes in VS Code and Zed was not traced.
- Closed products: no first-hand source for Notion, WhatsApp, Slack or Obsidian minimum sizes; Discord's is old.
- The Material 3 site did not render as text, so Material numbers come from the Android page.
- Apple's pages read give no point value for compact or regular. iPad Split View sizes per device were not found in them.
- Upstream was checked for key numbers only. For Orca, vibe-kanban and Herdr the other details come from the older local clones.
