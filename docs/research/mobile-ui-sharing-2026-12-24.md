# Sharing UI between desktop and phone: how other products divide it

- **Status**: survey, no decision
- **Date**: 2026-12-24
- **Method**: read source of 10 apps (7 fresh shallow clones on 2026-12-23/24 heads, 3 local clones), plus first-hand posts, PR and commit text, and the Android and Apple guidelines. Links are pinned to the commit read, except T3 Code docs (`main`).
- **Confidence**: certain = read in source or in the team's own text · likely = follows from what was read, not traced end to end · uncertain = second-hand or not confirmed
- **Counting**: "n of 10" means the 10 apps in the table. They were picked for relevance, so the counts are not market shares.

## Conclusion

A separate mobile UI is not required, and an identical UI is not what anyone ships. The usual cut is by layer.

1. **The frame always changes on a phone (10 of 10).** No app read keeps its desktop sidebar and panes unchanged on a phone. Five do it by branching inside one app (Readest, Standard Notes, Home Assistant, Bluesky, Paseo). Five have a separate mobile frame (HuLa, Logseq, Joplin, Spacedrive, T3 Code).
2. **Tokens and state or data logic are shared at least in part (10 of 10).** This holds even where every screen is separate.
3. **When the phone runs a WebView, content components are shared (5 of 5):** Readest, HuLa, Standard Notes, Home Assistant, and Logseq's Capacitor app. Both apps that share no content components (Spacedrive, T3 Code) use React Native on the phone and web React on the desktop, so they could not reuse DOM components directly.
4. **Whole screens split the WebView group: 3 of 5 share them** (Readest, Standard Notes, Home Assistant). HuLa and Logseq write separate phone screens that embed shared content.
5. **Sharing has a known cost.** Notion moved its busiest screens from WebView to native for speed. Logseq moved phone chrome to native in 2025 and now has a separate native app. Standard Notes went the other way, from two codebases to one, and says parity was the gain.

## App by layer

S = shared · V = shared, with a compact or platform variant · X = separate · M = mixed

| App (phone technology) | a tokens | b basic | c content | d screens | e frame | f input | g state/data | Switch |
|---|---|---|---|---|---|---|---|---|
| Readest (Tauri) | S | V | S | V | V | V | S | width, plus platform flags |
| HuLa (Tauri) | S | M | V | X | X | V | S | OS check picks the route table |
| Standard Notes (web app in a React Native WebView) | S | V | S | V | V | V | S | width, plus native flag |
| Home Assistant (web frontend in native companion apps) | S | V | S | V | V | V | S | width (870px) |
| Logseq, Capacitor app | S | M | V | M | X | M | S | separate entry point, plus checks inside |
| Joplin (React Native) | S | X | M (editor and renderer S) | X | X | X | S | separate app |
| Bluesky (React Native for all) | S | V | S | V | V | V | S | width, plus `.web.tsx` files |
| Paseo (Expo for all) | S | V | S (platform files for a few) | V | V | V | S | width, plus platform files |
| Spacedrive (Expo; desktop is Tauri) | S | X | X | X | X | X | M | separate app |
| T3 Code (Expo; desktop is Electron) | S | X | X | X | X | X | S | separate app |

Cells are certain where the app section below cites a file, otherwise likely. Joplin's web app is its mobile app compiled for web, so it is a second kind of sharing next to the desktop split.

## WebView phone apps (closest to our case)

### Readest: one Tauri app, one React tree

- **Frame**: the sidebar is one component. Below 640px it is a full-width fixed sheet with a drag handle. Above that it is docked when pinned and an overlay when not. [SideBar.tsx:262](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/app/reader/components/sidebar/SideBar.tsx#L262), lines 49, 262-264, 309-318 (certain).
- **One bar is split in two**: `FooterBar` renders both `MobileFooterBar` and `DesktopFooterBar` and lets CSS choose. [FooterBar.tsx:396](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/app/reader/components/footerbar/FooterBar.tsx#L396) (certain). These two are the only component pair found split by the name "Mobile".
- **Basic**: one `Dialog` is a draggable bottom sheet when width or height is under 640px, and a centred box otherwise. [Dialog.tsx:121](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/components/Dialog.tsx#L121) (certain).
- **Input**: one hook takes tap, long press and context menu together. [useLongPress.ts:3](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/hooks/useLongPress.ts#L3). A library item long-presses to select; right click opens the native menu only where `hasContextMenu` is true. [BookshelfItem.tsx:431](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/app/library/components/BookshelfItem.tsx#L431) (certain).
- **Extent**: 79 of 446 `.tsx` files outside tests mention a mobile or width check. The count is a text match over `.ts` and `.tsx`, so read it as "under a fifth" (likely).
- **Trap, tablets**: width alone picked the wrong bar. The commit says a portrait tablet "can exceed the Tailwind `sm:` breakpoint (640px), causing the desktop footer bar to show and hiding the brightness / font size / color / progress panels that only exist in the mobile layout" ([8b10e7fb1](https://github.com/readest/readest/commit/8b10e7fb1)). A first fix was reverted. Later the header and footer disagreed until both used one helper; its comment says "Every bar must answer this the same way" ([mobileLayout.ts](https://github.com/readest/readest/blob/f35874ef4df6758e2b26167d60191000e41d4ad6/apps/readest-app/src/app/reader/utils/mobileLayout.ts)) (certain).

### HuLa: one Tauri repository, two sets of screens

- **Switch**: the router reads the OS once and loads common routes plus either mobile or desktop routes. [index.ts:617](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/router/index.ts#L617) (certain). The build scans an extra component folder on mobile: [components.ts](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/build/config/components.ts) (certain).
- **Separate**: `src/mobile/` holds 68 `.vue` files (about 11,800 lines) with its own layouts, tab bar and views; 129 `.vue` files live outside it (certain). The conversation list exists twice: [index.vue](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/mobile/views/message/index.vue) (700 lines) and [index.vue](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/views/homeWindow/message/index.vue) (455 lines) (certain).
- **Shared**: the phone chat screen supplies its own header and footer around the desktop's `ChatMain`. [MobileChatMain.vue:32](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/mobile/views/chat-room/MobileChatMain.vue#L32) (certain). Mobile files import the same `@/stores`, `@/hooks` and `@/services` (certain).
- **Cost inside shared parts**: 41 files call `isMobile()`. The message input alone has over ten such branches: [MsgInput.vue:15](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/components/rightBox/MsgInput.vue#L15) (certain). The context menu keeps two templates in one file: [ContextMenu.vue:83](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src/components/common/ContextMenu.vue#L83) (certain).
- An OS check cannot react to a resized or folded window (inference).

### Standard Notes: the web app is the phone app

- **Structure**: the build copies `packages/web/dist` into the phone bundle ([package.json:25](https://github.com/standardnotes/app/blob/9cd8ddcf6aca08cca504310ad3b3aa144dc93079/packages/mobile/package.json#L25)), and one React Native component shows it in a WebView ([MobileWebAppContainer.tsx:483](https://github.com/standardnotes/app/blob/9cd8ddcf6aca08cca504310ad3b3aa144dc93079/packages/mobile/src/MobileWebAppContainer.tsx#L483)) (certain).
- **Frame**: one pane system for navigation, list and editor. Desktop is a three-column grid, tablet is two columns (`1fr 2fr`), and phone stacks full-width panes that slide in. [PanesSystemComponent.tsx:179](https://github.com/standardnotes/app/blob/9cd8ddcf6aca08cca504310ad3b3aa144dc93079/packages/web/src/javascripts/Components/Panes/PanesSystemComponent.tsx#L179) (certain). The tag tree is the same component in each.
- **Basic**: one `Popover` picks positioned or full-screen content by width. [Popover.tsx:129](https://github.com/standardnotes/app/blob/9cd8ddcf6aca08cca504310ad3b3aa144dc93079/packages/web/src/javascripts/Components/Popover/Popover.tsx#L129) (certain). `Modal` works the same way.
- **Made separately**: a small web folder for the native bridge, Android back and downloads (`NativeMobileWeb/`), a swipe hook (`usePaneGesture.ts`), and native keychain, biometrics and storage code (certain).

### Home Assistant: one web frontend inside native companion apps

- **Frame**: a single media query, `max-width: 870px`, sets `narrow`, which is passed down or read from context. The same `ha-sidebar` is docked when wide and a modal drawer when narrow. [home-assistant-main.ts:120](https://github.com/home-assistant/frontend/blob/32c9da8f076f81f0b94d3a96995111272db21bd6/src/layouts/home-assistant-main.ts#L120) (certain).
- **Tabs**: page tabs sit in the toolbar when wide and in a bottom bar when narrow, from the same tab list. [hass-tabs-subpage.ts:105](https://github.com/home-assistant/frontend/blob/32c9da8f076f81f0b94d3a96995111272db21bd6/src/layouts/hass-tabs-subpage.ts#L105) (certain).
- **Basic**: `ha-adaptive-dialog` is a dialog or a bottom sheet by width and height. By default the mode is "determined once at mount time and is then kept stable to avoid state loss (like form resets)". [ha-adaptive-dialog.ts:79](https://github.com/home-assistant/frontend/blob/32c9da8f076f81f0b94d3a96995111272db21bd6/src/components/ha-adaptive-dialog.ts#L79) (certain). It was added late, in [PR 28344](https://github.com/home-assistant/frontend/pull/28344) (December 2025), as a wrapper over the two existing components.
- **Native replacement by declaration**: the companion app reports what it provides. If it reports `hasSidebar`, the web page asks the app to show its own sidebar. [external_messaging.ts:454](https://github.com/home-assistant/frontend/blob/32c9da8f076f81f0b94d3a96995111272db21bd6/src/external_app/external_messaging.ts#L454), [external bus doc](https://github.com/home-assistant/developers.home-assistant/blob/master/docs/frontend/external-bus.md) (certain). Which released apps set it was not checked.

### Logseq: shared outliner, separate phone shell, then a separate native app

- **Capacitor app**: its own entry point (`mobile.core/init` in [shadow-cljs.edn:95](https://github.com/logseq/logseq/blob/c3470ebf10900344e92bbcabc0fc01b56672cce4/shadow-cljs.edn#L95)) and its own shell of about 3,200 lines in [src/main/mobile/](https://github.com/logseq/logseq/blob/c3470ebf10900344e92bbcabc0fc01b56672cce4/src/main/mobile/components/app.cljs). The shell mounts the desktop's journal, page, quick-add and flashcard components (certain).
- **Sidebar**: on the phone its favourites and recent pages become a tab, built from the same functions as the desktop sidebar. [favorites.cljs](https://github.com/logseq/logseq/blob/c3470ebf10900344e92bbcabc0fc01b56672cce4/src/main/mobile/components/favorites.cljs) (certain).
- **Chrome went native in steps**: [PR 12225](https://github.com/logseq/logseq/pull/12225) (merged 2025-11-27) "makes almost everything "native" on iOS": navigation, tabs, top bar, bottom sheets and selection bar. The [changelog](https://discuss.logseq.com/t/logseq-db-changelog/30013?page=2) gives the gains as "smooth native animations, improved gesture handling ... and significantly better performance" (certain).
- **Then a split**: [logseq/mobile](https://github.com/logseq/mobile) (created 2026-08-14) is SwiftUI and Jetpack Compose over a shared OCaml core. [PR 13942](https://github.com/logseq/logseq/pull/13942) removes the Capacitor packaging, but it was merged into the `refactor/lui` branch; the default branch still holds the Capacitor app (certain). No stated reason for this second step was found.

### Obsidian: closed source, public API only

- The developer says the app "shares much of the code with our desktop app. We're using Capacitor" ([HN comment, 2021](https://news.ycombinator.com/item?id=27808133)) (certain that it was said; may be dated).
- The plugin API shows the cut. Side areas are `WorkspaceSidedock | WorkspaceMobileDrawer`, and "On desktop, a leaf is always a child of a `WorkspaceTabs` component. On mobile, a leaf might be a child of a `WorkspaceMobileDrawer`" ([obsidian.d.ts](https://github.com/obsidianmd/obsidian-api/blob/master/obsidian.d.ts)). So the same view (leaf) sits in a different container (likely). The API also separates `isPhone` from `isTablet` (certain).
- It is not in the table because its source cannot be read.

## Other apps

### Paseo: one Expo app for phone, web and desktop

- **Sidebar**: `MobileSidebar` and `DesktopSidebar` are separate wrappers, and both render the same `SidebarWorkspaceList`. `I:/Engram_Workspace/opensource/paseo/packages/app/src/components/left-sidebar.tsx:271,723,930` (certain).
- **Panes**: compact shows a tab switcher and one pane; wide shows `SplitContainer`. `I:/Engram_Workspace/opensource/paseo/packages/app/src/screens/workspace/workspace-screen.tsx:3891,3968-3977` (certain). Compact is below 720px, by the breakpoints in `styles/unistyles.ts:7-10` (certain). A native tablet gets the wide shell without pane splits, because splits depend on DOM libraries: `constants/layout.ts:47-52` (certain).
- **Menus**: "`MenuRoot` picks one from form factor, never from platform" (`I:/Engram_Workspace/opensource/paseo/docs/menus.md:13`). If the items differ, it uses "one component per surface, not one component with `isMobile` branches inside it", with common items shared (same file) (certain).
- **Few platform files**: 17 `.web.tsx` and 13 `.native.tsx` among 469 `.tsx` files. The terminal emulator is one of them (certain).

### Bluesky: one React Native codebase for phone and web

- 70 `.web.tsx` files among 1,401 `.tsx` files (certain). Screens are mostly single files.
- The shell has two files, [index.tsx](https://github.com/bluesky-social/social-app/blob/3556c0549f548e3ce8b90d3c23cde2f72bcdc8ac/src/view/shell/index.tsx) and [index.web.tsx](https://github.com/bluesky-social/social-app/blob/3556c0549f548e3ce8b90d3c23cde2f72bcdc8ac/src/view/shell/index.web.tsx). On web, width picks a bottom bar or a left nav: [createNativeStackNavigatorWithAuth.tsx:189](https://github.com/bluesky-social/social-app/blob/3556c0549f548e3ce8b90d3c23cde2f72bcdc8ac/src/view/shell/createNativeStackNavigatorWithAuth.tsx#L189) (certain).
- `Dialog` is a "Bottom sheet on native, modal on web", and `Menu` a "Dropdown on web, bottom sheet dialog on native", each behind one import: [AGENTS.md:266](https://github.com/bluesky-social/social-app/blob/3556c0549f548e3ce8b90d3c23cde2f72bcdc8ac/AGENTS.md#L266) (certain).

### Joplin: separate UIs, shared core and editor

- The architecture doc says the apps "have the same architecture and mostly the same backend. The main difference is for the UI": [architecture.md](https://github.com/laurent22/joplin/blob/46a239878ef7d240f3676bbe6736aea8f5240137/readme/dev/spec/architecture.md) (certain).
- **Merged later**: the mobile editor was moved into a common package and then used on desktop. [PR 8793](https://github.com/laurent22/joplin/pull/8793) (2023): "The CodeMirror 6 editor in the mobile app is factored out into a separate `@joplin/editor` package" (certain).
- **Tree**: each app draws its own rows, but the folder-tree logic is one file, `side-menu-shared.ts`, imported by the [desktop sidebar](https://github.com/laurent22/joplin/blob/46a239878ef7d240f3676bbe6736aea8f5240137/packages/app-desktop/gui/Sidebar/hooks/useSidebarListData.ts) and the [mobile side menu](https://github.com/laurent22/joplin/blob/46a239878ef7d240f3676bbe6736aea8f5240137/packages/app-mobile/components/SideMenuContent/SideMenuContent.tsx) (certain).

### Spacedrive: Tauri desktop, separate Expo phone app

- Tauri and web both mount `@sd/interface`. The phone app does not import it; it uses `@sd/ts-client`, `@sd/assets` and `@spacedrive/tokens`: `I:/Engram_Workspace/opensource/spacedrive/apps/mobile/package.json`, `I:/Engram_Workspace/opensource/spacedrive/apps/tauri/package.json:26` (certain).
- Basic components, explorer and sidebar are rewritten in `I:/Engram_Workspace/opensource/spacedrive/apps/mobile/src/` (certain).

### T3 Code: separate phone app, shared logic with a parity rule

- "Non-rendering logic (derivation, sorting, filtering, parsing, formatting, gating, drafts ...) lives in `packages/client-runtime`" ([18_client-parity.md](https://github.com/pingdotgg/t3code/blob/main/docs/internals/18_client-parity.md)) (certain).
- The same page names the cost: "The most common defect in this repo is a change that reaches one client and leaves the others behind" (certain).
- Palettes are shared: web and mobile theme code both refer to `packages/shared/src/themePalettes.ts` (`apps/web/src/themePalette.ts`, `apps/mobile/src/lib/mobileTheme.ts` in the local clone) (certain).
- Inside the phone app, only the shell knows the width: "A feature screen never asks which platform or window width it is on" ([11_mobile-layout.md](https://github.com/pingdotgg/t3code/blob/main/docs/internals/11_mobile-layout.md)) (certain).

## Where the list or tree goes

| App | Phone | Tablet | Desktop | Same list component? |
|---|---|---|---|---|
| Readest | bottom sheet, full width | docked or overlay, as desktop | docked or overlay | yes |
| Standard Notes | full-screen pane in a stack | column beside the next pane | resizable column | yes |
| Home Assistant | modal drawer | drawer to 870px, then docked | docked | yes |
| Paseo | left panel over the chat | docked at 720px and wider | docked | yes, inside two wrappers |
| Logseq (Capacitor) | a tab | not checked | left sidebar | partly (favourites, recents) |
| HuLa | first tab, full screen | same as phone (OS check) | middle column | no |
| Joplin | side menu | side menu | sidebar | no, only the logic |

The list component is the same in 4 of these 7.

## Reasons teams gave

- **Merging, Standard Notes** (2022): "orchestrating new UI features for two codebases with a small team is still a doubling of effort", and now "Our mobile app is just our web app with access to native mobile functionality ... It sports 1:1 feature parity with our desktop app" ([post](https://standardnotes.com/blog/react-native-is-not-the-future), read through the [archive copy](https://web.archive.org/web/2024/https://standardnotes.com/blog/react-native-is-not-the-future)).
- **Splitting, Notion**: the apps "used to be simple wrappers that opened the web app in a WebView". The native Home tab "delivered a 3x improvement to perceived app startup", and native Search "improved loading time by more than 80 percent" ([post](https://www.notion.com/blog/notion-on-android-is-now-more-than-twice-as-fast-to-launch)).
- **Separate from the start, Linear**: "built with native Swift and Kotlin code to guarantee a fast and fluid user experience" ([page](https://linear.app/mobile)). This is marketing text.
- **Sharing logic can fail too, Slack** (2019): a shared C++ library ended up used only by iOS and Android, and "the overhead of developing the library outweighed the benefits" ([post](https://slack.engineering/client-consistency-at-slack-beyond-libslack/)). It was a second language added to mature apps, which differs from one React codebase.

## Platform guidance

- **Android**: "Instead of just stretching or shrinking UI elements in response to different window sizes, adaptive apps replace layout components and show or hide content", for example a bottom bar on phones and a rail on large screens ([adaptive apps](https://developer.android.com/develop/ui/compose/layouts/adaptive)). In list-detail, "Medium- and compact-width displays show either the list or the detail" ([canonical layouts](https://developer.android.com/develop/ui/compose/layouts/adaptive/canonical-layouts)).
- **Apple**: "Prefer using a split view in a regular — not a compact — environment" ([split views](https://developer.apple.com/design/human-interface-guidelines/split-views)).

Both describe one app whose layout changes with the window. Neither page asks for a second app.

## What this suggests for a Tauri + React app with slots (inference)

This section is reasoning from the evidence, not a finding or a decision.

| Layer | Suggested cut | Closest precedent |
|---|---|---|
| Tokens, theme | share; add touch-size values | all 10 |
| State, protocol, commands | share | all 10 |
| Slot content (chat message, markdown, tree row, usage, library) | share | 5 of 5 WebView apps |
| Dialog, menu, popover | one API, sheet on compact | Readest, Home Assistant, Paseo |
| Slot as a screen | share the slot; let it take a compact variant | Standard Notes, Paseo |
| Frame (tabs, splits, tree placement) | write a phone frame that hosts the same slots | Paseo, HuLa, Logseq |
| Input | one hook for right click and long press; no hover-only controls | Readest, Paseo |
| Terminal | share the emulator; expect separate keyboard and touch work | Paseo treats it as a platform file |

- **On the tabs question**: the agent tree can stay the same component and change place. On a phone it can be a tab (Logseq, HuLa) or a left panel (Paseo, Home Assistant). Split panes collapse to one visible pane with a switcher (Paseo).
- **Six slots are one more than the 3 to 5 destinations** Android suggests for a bottom bar, so at least one, probably settings or usage, would sit elsewhere.
- **Decide the layout once, in the frame**, from window width, and pass it down. Readest's tablet bugs came from separate checks. Use the OS only for abilities such as haptics or the back button.
- **Check height for dialogs.** Readest and Home Assistant both do, for phones in landscape.
- **Keep slot state alive across a layout change.** Home Assistant freezes the dialog mode to avoid losing form input; rotation and folding raise the same risk for a chat draft.
- **Watch start-up time and gestures.** Those are the reasons Notion and Logseq gave for going native. Keeping the frame separate from slot content leaves that option open.

## Gaps

- No measurements were made. Whether a WebView is fast enough for our chat and terminal on a real phone is unknown.
- No reason was found for Logseq's move to a separate native app, or in the Standard Notes PRs (their bodies are internal links).
- HuLa's reason for separate screens was not found.
- T3 Code: the local clone does not contain the two docs quoted, so they were read from upstream `main`.
- Tablet behaviour was read from code, not seen on devices.
- Discord: press reports from November 2026 describe a move off Electron and React Native to shared Rust with native mobile UI. No first-hand text was opened, so it is not used (uncertain).
- Mattermost has a separate mobile repository ([mattermost-mobile](https://github.com/mattermost/mattermost-mobile)); its layers were not read. Element was not read.
