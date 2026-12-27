# Mobile: the PC screens on Android and the phone's link to the PC - what other products do

- **Status**: survey, no decision. Feeds S75 stage 2 (the PC screens run on Android) and stage 3 (the phone connects to the daemon).
- **Date**: 2026-12-27
- **Method**: source read in fresh shallow clones of 2026-12-27 (commits are in the links), files of VS Code, Chromium and Signal at their main branch, older local clones of tmux, ttyd and Syncthing, issue trackers, and Android, Tauri and product documentation. Nothing was run on a device and no app was started. One collector, no cross-review.
- **Confidence**: certain = the fact was read in source or official text · likely = follows from what was read, not traced end to end or not seen running · uncertain = thin or conflicting. The mark on a **recommendation** also covers how well it fits Engram.
- **Builds on, not repeated**: `mobile-client-survey-2026-12-13.md` (framework, iroh, signing), `mobile-usage-patterns-2026-12-22.md` (terminal width, situations), `mobile-ui-elements-2026-12-27.md` (navigation, long press, input, touch sizes), `narrow-desktop-window-and-breakpoints-2026-12-27.md`, `pc-link-copy-2026-12-14.md` (wording), `ui-conventions.md` C1 - C40.
- **Fixed by the user before this survey**: the phone opens with the PC's screens; connects from the settings by pasting the PC's ID and pressing Add on the PC (no QR yet); long press = right click; one tap = double click; phone access off by default; registering a phone only on the PC; one PC at a time.

## Conclusion

**Stage 2**

1. Handle long press as the `contextmenu` event the engine already sends; do not run an own timer on Android. (likely)
2. HTML5 drag is the wrong base for touch. dockview, the closest library, turns it off on phones and drags with pointer events after a 250 ms hold. (certain for dockview)
3. Back closes one layer at a time, newest first; the last back leaves the app and Android keeps it. Tauri has the event for it. (certain)
4. The keyboard is an open Tauri problem at target SDK 35 and up: the inset has to be applied in the app's own `MainActivity`. (certain that it is open)
5. The Tauri template sets no `allowBackup`, and Android's default is on. Apps that hold a private key turn it off. (certain)

**Stage 3**

6. T3 Code is the closest precedent for "asked, not yet accepted": the phone says "Waiting for approval on the host" and retries by itself every 4 seconds for about 10 minutes. The PC shows the device's name and a code, with Deny and Approve. (certain)
7. No product read has a phone switch beside a PC-to-PC switch; one switch for "others may connect" is the norm. A separate one is Engram's own choice and is reasonable. (likely)
8. Products still split on terminal width (question 14). It is the one item here where the user will notice the choice and no majority decides it.
9. A version mismatch names the side that has to update; three of four agent apps accept a range of versions. Engram compares for equality today.

## Stage 2

### 1. Long press, haptics, text selection, scrolling

| Product | Hold | Movement that cancels | Haptic | Source |
|---|---|---|---|---|
| Android | 400 ms (`DEFAULT_LONG_PRESS_TIMEOUT`) | 8 dp (`TOUCH_SLOP`) | - | [ViewConfiguration.java](https://github.com/aosp-mirror/platform_frameworks_base/blob/master/core/java/android/view/ViewConfiguration.java#L82) |
| Chromium on Android | takes both values from Android | same | not read | [gesture_configuration_android.cc:45](https://github.com/chromium/chromium/blob/main/ui/events/gesture_detection/gesture_configuration_android.cc#L45) |
| Radix context menu | 700 ms | any pointer move | none | [context-menu.tsx:202](https://github.com/radix-ui/primitives/blob/fb7f2bc1c312640e07843c5ed49ab9c4b0dea6e7/packages/react/context-menu/src/context-menu.tsx#L202) |
| react-aria | 500 ms; suppresses the browser's own `contextmenu` on touch | - | none | [useLongPress.ts:57](https://github.com/adobe/react-spectrum/blob/5b5b089cd856dbf76a2b893fb75a588fb381838c/packages/react-aria/src/interactions/useLongPress.ts#L57) |
| dockview | 500 ms; turns the hold into a `contextmenu` event, swallows a second one and the click after release | 8 px | none | [longPress.ts:14](https://github.com/mathuo/dockview/blob/4fc11e2f9bec09dedf95819a14b921a0a1dc92ea/packages/dockview-core/src/dnd/pointer/longPress.ts#L14) |
| VS Code | 700 ms | 30 px | none seen | [touch.ts:73](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/touch.ts#L73) |
| Paseo | 450 ms menu, 180 ms arms a drag | 6 px, 4 px | selection tick | [use-long-press-drag-interaction.ts:66](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/components/sidebar/use-long-press-drag-interaction.ts#L66) |
| Orca | 400 ms | - | medium impact | [MobileActivityRow.tsx:176](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/activity/MobileActivityRow.tsx#L176) |
| T3 Code | system menu | - | medium impact | [Menu.android.tsx:25](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/components/ui/Menu.android.tsx#L25) |

- **Chromium's own path**: a long press runs the drag check, then text selection, then sends the `contextmenu` event ([gesture_manager.cc, HandleGestureLongPress](https://github.com/chromium/chromium/blob/main/third_party/blink/renderer/core/input/gesture_manager.cc#L495)). So the right-click handlers of the PC screens should fire on Android without new code (likely; in the Tauri WebView not tried).
- **Selection**: chat text stays selectable in Paseo ([message.tsx:411](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/components/message.tsx#L411)); long press there selects and does not open an app menu. zedra's terminal does the same: long press on output selects, on an empty cell it offers paste ([view.rs:1257](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/crates/zedra-terminal/src/view.rs#L1257), test names).
- **Scrolling**: every implementation drops the hold once the finger moves past the tolerance; the browser takes the scroll.

**Recommendation.** On rows, tabs and slot heads use the native `contextmenu` event, so time and tolerance are the phone's own. Do not cancel it on chat text and terminal output: selection wins there, and the menu stays reachable from a visible "⋮" (C37). Mark rows `user-select: none` on touch so that no selection starts with the menu. One haptic tick when the menu opens (three of three native agent apps do). iOS later needs a timer; dockview's shape (500 ms, 8 px, dispatch `contextmenu`) fits. **likely**

### 2. One tap where the PC needs a double click

- VS Code lists: a tap runs the same handler as a click, sets focus **and** selection, then opens ([listWidget.ts:724](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/list/listWidget.ts#L724), [listService.ts:720](https://github.com/microsoft/vscode/blob/main/src/vs/platform/list/browser/listService.ts#L720)). With `workbench.list.openMode` = double click, that opening is skipped for a tap too.
- Orca, Paseo, T3 Code: tap = open, long press = menu; no double tap found (`mobile-ui-elements` E4).

**Recommendation.** On touch, one tap selects the row and opens it, so the selection still shows where one is. The expand arrow keeps its own hit area and only expands. Commands that need a selection without opening go through the long-press menu, which selects its row first. Multi-select by touch: leave out for now. **likely**

### 3. Dragging by touch

- **Do HTML5 drag events fire from touch?** In Chromium on Android the feature is on by default, and a hold on a draggable element can both start a drag and open the context menu (comments in [runtime_enabled_features.json5:7946](https://github.com/chromium/chromium/blob/main/third_party/blink/renderer/platform/runtime_enabled_features.json5#L7946)). dockview reports what this means in practice: "Android Chrome launches a system drag with its half-transparent thumbnail, and the long-press context menu never opens" ([dndCapabilities.ts:35](https://github.com/mathuo/dockview/blob/4fc11e2f9bec09dedf95819a14b921a0a1dc92ea/packages/dockview-core/src/dockview/dndCapabilities.ts#L35)). The two statements disagree about the menu; only a device test settles it for the WebView.
- **dockview**: on a phone (coarse pointer, no fine one) HTML5 is off and pointer events do everything; with a mouse HTML5 stays ([dndCapabilities.ts:41](https://github.com/mathuo/dockview/blob/4fc11e2f9bec09dedf95819a14b921a0a1dc92ea/packages/dockview-core/src/dockview/dndCapabilities.ts#L41)). Touch needs a 250 ms hold ([pointerDragSource.ts:39](https://github.com/mathuo/dockview/blob/4fc11e2f9bec09dedf95819a14b921a0a1dc92ea/packages/dockview-core/src/dnd/pointer/pointerDragSource.ts#L39)). It closed a two-year request ([dockview#696](https://github.com/dockview/dockview/issues/696)).
- **VS Code web**: tabs are HTML5-draggable; the touch handlers next to them are tap, scroll and menu, no touch drag ([multiEditorTabsControl.ts:1160](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/editor/multiEditorTabsControl.ts#L1160)). Splitter bars do take touch ([sash.ts:456](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/sash/sash.ts#L456)).
- **JupyterLab (Lumino)**: tab bar, dock and split panel listen to pointer events, not HTML5 drag ([tabbar.ts:659](https://github.com/jupyterlab/lumino/blob/6586ee6a167e39a2fb8e1e0a0056919fd0e65044/packages/widgets/src/tabbar.ts#L659), [splitpanel.ts:205](https://github.com/jupyterlab/lumino/blob/6586ee6a167e39a2fb8e1e0a0056919fd0e65044/packages/widgets/src/splitpanel.ts#L205)). Whether a tab drag completes by touch was not traced.
- **Obsidian**: documents dragging and the menu's "Split right / down"; the touch form is not documented (`mobile-ui-elements` E5).

**Recommendation.** Stage 2: turn HTML5 dragging off when the pointer is coarse and nothing finer exists, so the hold belongs to the menu, and give every drag result a menu item ("Move left / right", "Split right / down", "Move to tab"). Splitter bars: pointer events with `touch-action: none` and a touch area of at least 24 px (Orca 24, T3 Code 44). Stage 4: pointer-event dragging after a 250 ms hold, as dockview. **likely**; that HTML5 drag misbehaves in our WebView is **uncertain** until tried.

### 4. Android back

- **Order**: VS Code's phone layout keeps one stack: "Platform back navigation dismisses the top layer before leaving the current session" ([MOBILE.md:86](https://github.com/microsoft/vscode/blob/main/src/vs/sessions/MOBILE.md#L86)). Orca: newest claim first, then the first tab, then out ([use-back-claim.ts:10](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/navigation/use-back-claim.ts#L10), [MobileHomeScreen.tsx:102](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/home/MobileHomeScreen.tsx#L102)). T3 Code: a visible keyboard first, then one screen back ([useAndroidWorkspaceNavigation.ts:21](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/layout/workspace/useAndroidWorkspaceNavigation.ts#L21)). Paseo: full-screen composer first ([hardware-back-exit.android.ts:4](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/composer/input/hardware-back-exit.android.ts#L4)).
- **Last back**: on Android 12+ "The system moves the activity and its task to the background instead of finishing the activity"; before that it finishes ([Tasks and the back stack](https://developer.android.com/guide/components/activities/tasks-and-back-stack)).
- **Target SDK 36+**: `onBackPressed` and `KEYCODE_BACK` are no longer delivered; the callback API is required ([Android 16 changes](https://developer.android.com/about/versions/16/behavior-changes-16)).
- **Tauri**: goes back in the page history, else hands back to the system; if the page listens for the back event, the page decides ([AppPlugin.kt:26](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri/mobile/android/src/main/java/app/tauri/AppPlugin.kt#L26)). Open problems: back exits the app in some set-ups ([tauri#14406](https://github.com/tauri-apps/tauri/issues/14406)), and after Android recreates the activity back no longer reaches Tauri ([tauri#16668](https://github.com/tauri-apps/tauri/issues/16668)).

**Recommendation.** One "open layers" stack: keyboard → menu, tooltip or picker → dialog (as [Cancel]) → full-screen page such as settings → out. Do not walk through tabs. Listen only while something is open, so the last back stays the system's and its animation works. No "press again to exit". A dialog that must be answered stays, as it does for Esc. **certain** for the order, **likely** for our dialogs.

### 5. Software keyboard and system bars

- Edge to edge is forced at target 35 on Android 15, and the opt-out is gone at 36 ([15](https://developer.android.com/about/versions/15/behavior-changes-15), [16](https://developer.android.com/about/versions/16/behavior-changes-16)). The Tauri template targets 37 and calls `enableEdgeToEdge()` ([build.gradle.kts:26](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri-cli/templates/mobile/android/app/build.gradle.kts#L26), [MainActivity.kt:8](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri-cli/templates/mobile/android/app/src/main/MainActivity.kt#L8)).
- **WebView**: `safe-area-inset-*` works for full-screen WebViews from version 136 and for all from 144; from 139 the keyboard shrinks the *visual* viewport ([Insets in WebView](https://developer.android.com/develop/ui/views/layout/webapps/understand-window-insets)).
- **Tauri issues**: [tauri#7868](https://github.com/tauri-apps/tauri/issues/7868) (keyboard sometimes covers, sometimes pushes; open), [tauri#10631](https://github.com/tauri-apps/tauri/issues/10631) (`visualViewport` wrong with the keyboard; open; a comment says `adjustResize` no longer works at SDK 35+), [tauri#11475](https://github.com/tauri-apps/tauri/issues/11475) (safe area control; open), [tauri#14240](https://github.com/tauri-apps/tauri/issues/14240) (insets were 0 before WebView 140; closed). The working answers in the threads are an inset listener in `MainActivity.kt`.
- **Capacitor** does that natively: bottom padding = keyboard height while it is visible; on WebView 140+ the bar insets go through to CSS, on older ones it pads for the bars as well. Its comment says WebView ignores `interactive-widget=overlays-content` ([SystemBars.java:212](https://github.com/ionic-team/capacitor/blob/3172354ac115f0adeedf6bc1b2465f18b7bd4c0b/android/capacitor/src/main/java/com/getcapacitor/plugin/SystemBars.java#L212)).

**Recommendation.** Follow Capacitor: in our `MainActivity` pad the bottom by the keyboard inset, so the page simply gets shorter and the PC layout, the terminal included, reflows as on a window resize; bars through `viewport-fit=cover` and `env(safe-area-inset-*)`, with native padding below WebView 140. Do not rely on `interactive-widget`, and do not also move things by `visualViewport`, or the inset may count twice. Keep `gen/android` in the repository, because the change lives there. **likely**; test on one old and one new WebView.

### 6. Controls that appear on hover

- Paseo: the "⋮" shows on hover on the PC and always on touch (`mobile-ui-elements` E4). Tailwind 4 applies `hover:` only where the main input can hover (`@media (hover: hover)`) and calls hover "an enhancement" ([upgrade guide](https://tailwindcss.com/docs/upgrade-guide)). Radix tooltips and react-aria hover ignore touch ([tooltip.tsx:470](https://github.com/radix-ui/primitives/blob/fb7f2bc1c312640e07843c5ed49ab9c4b0dea6e7/packages/react/tooltip/src/tooltip.tsx#L470), [useHover.ts:59](https://github.com/adobe/react-spectrum/blob/5b5b089cd856dbf76a2b893fb75a588fb381838c/packages/react-aria/src/interactions/useHover.ts#L59)).

**Recommendation.** `@media (hover: none)`: controls that appear on hover are always visible; where a row would get crowded, only "⋮" shows and holds the rest. Whatever only a tooltip says must also stand in the menu or on the page. **certain**

### 7. Zoom, text size, touch size

- VS Code web locks page zoom (`user-scalable=no`, [workbench.html:17](https://github.com/microsoft/vscode/blob/main/src/vs/code/browser/workbench/workbench.html#L17)). wry sets no zoom or text-size option on the WebView ([RustWebView.kt:21](https://github.com/tauri-apps/wry/blob/135609ef42eaa1a8b4a68805447625215b09231a/src/android/kotlin/RustWebView.kt#L21)).
- Size: Android 48 dp (`mobile-ui-elements` E11); WCAG 2.2 AA asks at least 24 × 24 CSS px or equal spacing, 44 in the stricter rule ([2.5.8](https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum.html)).
- An app that shows its desktop layout shrunk on a phone as a first step was not found. Agents Window, Paseo and Readest all change the layout (`narrow-desktop-window` report).

**Recommendation.** Width = device width at scale 1, no page pinch zoom; never shrink the whole page to fit. As the interim step raise rows and icon buttons under a coarse pointer: 48 px where it costs only padding, never below 24. The app's own text size setting stays the way to enlarge. Android's system font size is not passed on by wry as far as read; check on a device. **likely** (size), **uncertain** (zoom: one direct precedent, and locking zoom is an accessibility cost)

### 8. When Android ends the app in the background

- Android: after a system-initiated end the user expects the same screen; the app must save and restore, "transparent to the user" ([Save UI states](https://developer.android.com/topic/libraries/architecture/saving-states)).
- Orca: chat drafts, attachments and unsent messages survive an app restart; it "offers to restore unsaved file and Markdown edits after the app is killed" ([docs](https://orca.dev/docs/mobile)). Paseo opens the last workspace (`mobile-usage-patterns`).
- Tauri: a recreated activity loads the page again while the old page keeps running and can take answers ([tauri#16668](https://github.com/tauri-apps/tauri/issues/16668), open; the reported fix is to destroy the old WebView in `onDestroy`).

**Recommendation.** Save tabs, the open item and drafts as they change, not on exit, and restore without asking. The PC's "restore the last session?" question must not come up on the phone: being ended is normal there, not a crash. Show the last screen at once and reconnect behind it. **certain** (restore), **likely** (no question)

### 9. Android project facts

| App | minSdk | allowBackup | Key or token | Source |
|---|---|---|---|---|
| Tauri template | 24 | **not set, so on** | - | [AndroidManifest.xml:12](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri-cli/templates/mobile/android/app/src/main/AndroidManifest.xml#L12), [Tauri docs](https://v2.tauri.app/distribute/google-play/) |
| Readest (Tauri) | 26 | not read | - | [tauri.conf.json:98](https://github.com/readest/readest/blob/351ce19a7f3ed8dc84f4be297affe334adf48397/apps/readest-app/src-tauri/tauri.conf.json#L98) |
| HuLa (Tauri) | 26 | no such line found | - | [tauri.android.conf.json:38](https://github.com/HuLaSpark/HuLa/blob/a709cab0be564625667bd76bbc4132f2521f3dbc/src-tauri/tauri.android.conf.json#L38) |
| zedra (iroh) | 23, arm64-v8a only | on | plain file | [build.gradle:59](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/android/build.gradle#L59) |
| Syncthing-Fork | 23 | off | app folder | [AndroidManifest.xml:56](https://github.com/Catfriend1/syncthing-android/blob/581a252fd26a1ff6f540852a68214c2e48a3f86f/app/src/main/AndroidManifest.xml#L56) |
| Tailscale | 26 | off, device transfer too | question 19 | [build.gradle.kts:23](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/build.gradle.kts#L23) |
| KDE Connect | 23 | off | app preferences | [build.gradle.kts:43](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/build.gradle.kts#L43) |
| WireGuard | 24 | off | app folder | [AndroidManifest.xml:43](https://github.com/WireGuard/wireguard-android/blob/e7b3a3c118836e112620b1302a8ba1873ad4daac/ui/src/main/AndroidManifest.xml#L43) |
| Happy | not read | off | Keystore | [AndroidManifest.xml:55](https://github.com/slopus/happy/blob/b03b80afe708d0e17ef08e6cd93f194c8436f5d7/packages/happy-android/app/src/main/AndroidManifest.xml#L55) |
| Moonlight | 21 | on | file | [AndroidManifest.xml:46](https://github.com/moonlight-stream/moonlight-android/blob/62914d51e639a63c39520e325eef7fd23f10a793/app/src/main/AndroidManifest.xml#L46) |

- **Backup**: on by default; `allowBackup="false"` does not stop device-to-device transfer on some phones ([Auto Backup](https://developer.android.com/identity/data/autobackup)). Tailscale adds data extraction rules for that ([data_extraction_rules.xml:2](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/res/xml/data_extraction_rules.xml#L2)).
- **ABIs**: iroh's CI builds arm64, armv7 and x86_64 and tests x86_64 ([ci.yml:106](https://github.com/n0-computer/iroh/blob/main/.github/workflows/ci.yml#L106)). Tauri builds all four by default. Readest publishes arm64, armv7 and "legacy" APKs; Syncthing-Fork one universal APK and one per ABI ([Readest](https://github.com/readest/readest/releases/latest), [Syncthing-Fork](https://github.com/Catfriend1/syncthing-android/releases/latest)).
- **Cleartext**: Tauri's template turns it off in release and on in debug ([build.gradle.kts:23](https://github.com/tauri-apps/tauri/blob/3da58562fd5bf671610d2d71d169665b44710498/crates/tauri-cli/templates/mobile/android/app/build.gradle.kts#L23)).
- **Notifications**: off until asked on Android 13+; "let them familiarize themselves with your app" first ([docs](https://developer.android.com/develop/ui/views/notifications/notification-permission)).
- **Signing**: the keystore is a base64 CI secret; the job writes `keystore.properties`, which stays out of the repository ([Tauri](https://v2.tauri.app/distribute/sign/android/)). Readest does exactly this and uploads APKs with a `.sig` to GitHub Releases ([nightly.yml:282](https://github.com/readest/readest/blob/351ce19a7f3ed8dc84f4be297affe334adf48397/.github/workflows/nightly.yml#L282), [release.yml:534](https://github.com/readest/readest/blob/351ce19a7f3ed8dc84f4be297affe334adf48397/.github/workflows/release.yml#L534)). HuLa's latest release holds no APK.

**Recommendation.** minSdk 26 (both Tauri apps read; Tauri allows 24), target as the template gives it, arm64-v8a for release and x86_64 only for the emulator, backup off with extraction rules, cleartext left off, no notification permission until the first feature that needs one, signing as Readest does, APK on GitHub Releases. **certain** (backup, signing), **likely** (minSdk, ABI)

## Stage 3

### 10. "Connect to your PC" on the phone

| Product | Fields, button | Not accepted yet | Refused | Removed later |
|---|---|---|---|---|
| T3 Code | Address, Code; "Add environment" ([ConnectionsNewRouteScreen.tsx:252](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/connection/ConnectionsNewRouteScreen.tsx#L252)) | "Waiting for approval on the host" ([presentation.ts:124](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/packages/client-runtime/src/connection/presentation.ts#L124)); retries every 4 s, 150 times, then more slowly ([supervisor.ts:59](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/packages/client-runtime/src/connection/supervisor.ts#L59)) | not read | not read |
| Paseo | Pairing link; [Cancel] [Pair] → "Pairing..." ([en.ts:2682](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2682)) | no such step | "Connection refused by {host}" | "Device access revoked" ([en.ts:2509](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2509)) |
| Orca | scan or paste a code | no such step; "Your computer didn’t answer in N seconds." ([pairing-failure-message.ts:18](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/pairing/pairing-failure-message.ts#L18)) | code expired or used | "Pairing invalid — re-pair with your desktop", no more retries ([connection-health.ts:136](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/transport/connection/connection-health.ts#L136)) |
| KDE Connect | "Request pairing" | "Pair requested", [Cancel pairing]; gives up after 30 s with "Timed out" ([PairingHandler.kt](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/PairingHandler.kt#L24)) | "Canceled by other peer" | "Unpair" ends it on both sides |
| RustDesk | ID | "Please wait for the remote side to accept your session request..." ([template.rs:392](https://github.com/rustdesk/rustdesk/blob/ed3a5708764a053edf9906800aafa23fe88a3288/src/lang/template.rs#L392)) | not read | - |
| LocalSend | - | "Waiting for response…" | "The recipient has rejected the request." ([en.json:265](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/assets/i18n/en.json#L265)) | - |
| Moonlight | address; "Add PC Manually" | PIN to type on the PC | "Incorrect PIN" | "PC not paired" ([strings.xml:5](https://github.com/moonlight-stream/moonlight-android/blob/62914d51e639a63c39520e325eef7fd23f10a793/app/src/main/res/values/strings.xml#L5)) |
| Syncthing | Device ID, name; "Add Device" | plain "Disconnected"; help text: "this device must be added on the other side too" | silent | "Disconnected" |

Tailscale signs in with an account, so it has no matching screen.

**Recommendation.** Keep the PC's dialog: "Add PC", field "PC ID", optional name, button [Add]. Close it at once and show one row: the PC's name, "Waiting for the PC to add this phone", [Cancel]. Under it: "On the PC, open Settings › PC connection and press Add next to this phone", and this phone's own ID (question 11). Retry by itself every 4 s for 10 minutes while the app is open, then slowly; [Try again] restarts the quick phase (T3 Code). A PC that pressed Ignore looks like waiting, as in Syncthing; do not invent a refusal. If a phone that was connected is refused, say so: "This phone was removed on the PC", stop retrying, offer [Ask again] and [Remove]. **certain** (waiting and retry), **likely** (rest). Note: the shell stops for good on a refusal today, so this needs a change in the driver.

### 11. On the PC: a phone asks; the list of phones

- **Asking**: T3 Code, desktop: "A device wants to connect to {host}" / "{device}. Approve only if it shows code {code}.", [Deny] [Approve] ([ConnectDeviceApprovalCoordinator.tsx:304](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/web/src/components/ConnectDeviceApprovalCoordinator.tsx#L304)). KDE Connect: "Pairing request from '{name}'" with an 8-character key shown on both sides, [Accept] [Reject] ([Device.kt:318](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/Device.kt#L318)). Syncthing: 'Device "{name}" ({ID} at {address}) wants to connect. Add new device?', [Add Device] [Ignore] [Dismiss]. RustDesk: name and ID, [Accept] [Dismiss] ([server_page.dart:488](https://github.com/rustdesk/rustdesk/blob/ed3a5708764a053edf9906800aafa23fe88a3288/flutter/lib/desktop/pages/server_page.dart#L488)).
- **Comparing**: T3 Code and KDE Connect show the same short code on both screens; Syncthing and RustDesk show the ID.
- **List**: Orca "Paired phones": name, "Paired {date}", key fingerprint, Remove ([MobilePairedDevicesSection.tsx:22](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/src/renderer/src/components/settings/mobile/pairing/MobilePairedDevicesSection.tsx#L22)). Syncthing: "Last seen" with a date, and "Disconnected (Inactive)" for old ones. Paseo: device, app, connection, "Connected", "Last online", [Revoke] with "This device disconnects and loses its access." ([en.ts:2300](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2300)).
- Renaming a phone from the PC was not found in Orca's list; Syncthing lets each side name the other.

**Recommendation.** Use the section that exists for PCs, with the kind on the row: a phone icon, the phone's name in quotes (it is what the phone claims), "Phone", then its ID; [Add] [Ignore]. No extra code: the ID is the phone's proven key, so show the same grouped ID on the phone's waiting row and say "Check that the phone shows this ID". A few leading characters are not enough to compare, because a matching start can be searched for (inference). List "Phones": name, "Connected" or "Last connected: {when}", ⋮ with Rename and Remove; Remove asks once and cuts the link at once. **certain** (name + ID or code, two buttons), **likely** (ID instead of a code)

### 12. An own switch for phones

| Product | Switch | What the other device sees when off |
|---|---|---|
| T3 Code | "Network access"; asks "Enable network access?" "Let your other devices connect to T3 Code over the network. Pair devices to give them access." ([ConnectionsSettings.tsx:1338](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/web/src/components/settings/ConnectionsSettings.tsx#L1338)) | devices "will disconnect"; no special message found |
| VS Code | "Turn on Remote Tunnel Access" ([docs](https://code.visualstudio.com/docs/remote/tunnels)) | not read |
| Tailscale | "Allow incoming connections" ([docs](https://tailscale.com/kb/1072/client-preferences)) | still visible, accepts nothing |
| Orca | no main switch found in the texts read; pairing a phone is the act | - |
| Paseo | per way of connecting (Relay, Tailscale) | - |

**Recommendation.** An own switch "Allow phones to connect", off, on the PC connection page under "Connect with other PCs". Reason to depart: a phone can do everything the app does, a PC only exchanges mail and agent lists. Off cuts connected phones but keeps the list. A phone already on the list is told "Phone access is turned off on {PC}"; an unknown one gets nothing and sees "Could not connect to the PC". Telling even the known phone needs the daemon to answer it, since an ALPN that is not offered looks the same as a PC that is off. **likely** (own switch), **uncertain** (message: no precedent found)

### 13. Relay default for a new phone

- On: Syncthing (`relaysEnabled` default true, [optionsconfiguration.go:32](https://github.com/syncthing/syncthing/blob/ed2e0fd441cf4ed797f6dee6e3db4d1a6ddb82f5/lib/config/optionsconfiguration.go#L32)). Orca "Prefer[s] Orca Relay for pairing when it is available"; it needs a sign-in ([docs](https://orca.dev/docs/mobile)).
- Asked at the moment of need: Paseo, "Relay access is opt-in when you pair a device" ([CHANGELOG.md:2910](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/CHANGELOG.md#L2910)): "Enable relay?" "Relay lets this device connect from anywhere. Pairing traffic is end-to-end encrypted." [Enable relay] [Not now] ([en.ts:2718](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2718)). Its config code has a fallback for an unset value that was not traced.

**Recommendation.** Off, as the user decided for PCs (R31), and offered where it matters, as Paseo does: on the PC, when a phone is added or phones are switched on while the relay is off, one line "Away from this network, phones need the relay server" with the switch beside it, and what the operator sees (IDs and IPs, not the content). Both ends must use the same relay while lookup is off, so the phone needs the same setting; it is the likeliest reason for "works at home, not outside". **likely**

### 14. One terminal, two screen sizes

| Rule | Who | Source |
|---|---|---|
| Last active viewer | tmux default `latest` (others: largest, smallest, manual) | [man page](https://man.openbsd.org/tmux.1), [options-table.c:1549](https://github.com/tmux/tmux/blob/5eaf5570c41b5d57cb8fb6400f720c2bf12f7b14/options-table.c#L1549) |
| Last to interact | Herdr between PC clients | local clone, `CHANGELOG.md:189` |
| Last to claim by focus | Paseo; PC can stay narrow until clicked ([paseo#6421](https://github.com/getpaseo/paseo/issues/6421), open) | [terminal-size-ownership.ts:11](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/server/src/terminal/terminal-size-ownership.ts#L11) |
| Smallest viewer | T3 Code: "so a narrow client still sees the whole TUI" | [Manager.ts:214](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/server/src/terminal/Manager.ts#L214) |
| Viewer's switch | zellij web: "Fit to my screen"; on in the one-pane view, off in the full view while a PC is attached | [mobile-ui.js:572](https://github.com/zellij-org/zellij/blob/main/zellij-client/assets/mobile-ui.js#L572) |
| Phone takes over | Orca: PC shows "Phone driving", [Take back]; stays at phone size by default until [Restore] | [en.json:6912](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/src/renderer/src/i18n/locales/en.json#L6912), [global-settings-types.ts:428](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/src/shared/settings/global-settings-types.ts#L428) |
| Phone never resizes | Herdr phone app | `mobile-usage-patterns-2026-12-22.md` |
| One size set by anyone | sshx | [socket.rs:196](https://github.com/ekzhang/sshx/blob/3604e8ec5ce0e741bd4a7de2e339b980ca8a2d40/crates/sshx-server/src/web/socket.rs#L196) |
| No rule, clients fight | wezterm ([wezterm#8358](https://github.com/wezterm/wezterm/issues/8358), open) | issue |
| Not shared | ttyd keeps the process in the connection's own state (likely one shell each) | [protocol.c:320](https://github.com/tsl0922/ttyd/blob/2922cb89f518bae4d0fcf4d757a7419638fc71fc/src/protocol.c#L320) |

VS Code's shared terminals: a fixed-size option exists in the code; its rule with two viewers was not traced.

**Recommendation.** Smallest *visible* viewer, given back as soon as the phone leaves or hides the terminal (T3 Code; tmux `smallest`). Reasons: the daemon already has this rule built and tested; the whole screen is always readable on both; and it undoes itself, where "last one wins" leaves the PC narrow, the complaint found for Paseo. Say it on the PC while it lasts ("Sized for your phone"). This **departs** from the proposal of 2026-12-22 (the phone never resizes), which needs sideways panning on the phone; that belongs to stage 4 as a "Fit to phone" switch. Products split, so the user should see this one. **likely**

### 15. Picking a folder on the PC

| | Orca phone | T3 Code phone | VS Code remote | Paseo |
|---|---|---|---|---|
| Layout | sheet: folder name, "On {host}", path with `~`, list | path field over a list | path field over a list | search box; tab for a new folder |
| Start | home, or the form's current value | the base-folder setting, then the last one used per host | home | recent parents |
| Up | arrow button; Windows shows the drives above a root | ".." row | ".." row | - |
| Typing a path | no | yes, filters the list | yes, `~` works | yes, "Use this folder" |
| Hidden folders | hidden | hidden until "." is typed | shown, with a button to hide | not read |
| New folder | no | in "New project" | offers to create a missing one | yes |
| Pick | "Select folder" at the foot | button | OK | row |

Sources: [HostFolderBrowserPage.tsx:38](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/host-folders/HostFolderBrowserPage.tsx#L38); [AddProjectScreen.tsx:1177](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/projects/AddProjectScreen.tsx#L1177), [filesystem.ts:109](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/packages/client-runtime/src/state/filesystem.ts#L109); [simpleFileDialog.ts:146](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/services/dialogs/browser/simpleFileDialog.ts#L146); [location-field.tsx:29](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/add-project-flow/location-field.tsx#L29). JetBrains asks to "Specify a project directory" ([docs](https://www.jetbrains.com/help/idea/remote-development-starting-page.html)). Termius' SFTP page gave no usable text.

**Recommendation.** Orca's sheet plus a typed path: title = the folder, "On {PC}" under it, an editable path, an "up" row, folders only, dot folders hidden until "." is typed, the button "Select folder" fixed at the foot. Start at the field's current value, else the last folder used on that PC, else home; above a drive root list the drives. New folder later. Use it on the PC too when the daemon is not local. **certain** (layout), **likely** (start order)

### 16. Opening a file that lies on the PC

- All three show it inside the app over the link, never as a path for the phone to open. T3 Code: a preview of up to 1 MB, then a full download on demand; "Preview unavailable", "Open in file viewer" ([useFullFileText.ts:46](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/files/useFullFileText.ts#L46), [WorkspaceFilePreviewError.tsx:50](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/files/WorkspaceFilePreviewError.tsx#L50)). Paseo: "This file is too large to display", "Binary preview unavailable", "Download" ([en.ts:2838](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2838)). Orca: "search workspace files, preview them, or edit and save text files", share and upload ([docs](https://orca.dev/docs/mobile)).

**Recommendation.** Stage 3: a read-only text and image preview in the app with a size limit (1 MB as T3 Code), plus "Copy path". Hide "Open" and "Show in folder" on the phone, because they would act on the wrong machine; if one stays, name it "Open on the PC". Download and share later. **certain** (preview in the app), **likely** (rest)

### 17. Version mismatch

| Product | Tolerated | Words |
|---|---|---|
| Orca | a range, by a minimum on each side ([protocol-compat.ts:14](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/transport/connection/protocol-compat.ts#L14); phone protocol 3, PC from 2) | phone old: "Update Orca Mobile" / "This host needs a newer Orca Mobile app. Update Orca Mobile from GitHub Releases, then try this host again."; PC old: "This phone needs a newer Orca there. On the computer, open Orca and check for updates." ([ProtocolBlockScreen.tsx:101](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/components/host-connection/ProtocolBlockScreen.tsx#L101)) |
| T3 Code | exact protocol number, with features negotiated apart ([compatibility.ts:14](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/packages/client-runtime/src/connection/compatibility.ts#L14)) | "This client requires a newer server. Update T3 Code on {host} to connect." |
| Paseo | older hosts connect; a missing feature says "Update the host to use this." ([en.ts:453](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L453)) | "Update Paseo to connect" / "This host requires a newer version of Paseo." ([en.ts:2492](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2492)) |
| zedra | the host serves the current and the previous protocol ([proto_v3.rs:2](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/crates/zedra-rpc/src/proto_v3.rs#L2)) | "Protocol mismatch, Update App or CLI" ([state.rs:157](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/crates/zedra-session/src/state.rs#L157)) |
| KDE Connect | older ones, except a device that used a newer version before ([LanLinkProvider.kt:314](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/backends/lan/LanLinkProvider.kt#L314)) | "This device uses a newer protocol version" |

**Recommendation.** Compare the two numbers and always name the side: "Update Engram on this phone" or "Update Engram on the PC". Stop retrying quickly, but look again when the app comes to the front. A phone and a PC update at different times (the APK by hand), so equality will hurt soon: move to a minimum on each side, raised only when the meaning changes (Orca). Until then ship both from one release. **certain** (name the side; range 3 of 4), **likely** (timing)

### 18. Connection states on the phone

| Product | Timing | Place |
|---|---|---|
| T3 Code | hidden for 800 ms ([WorkspaceConnectionTitle.tsx:19](https://github.com/pingdotgg/t3code/blob/9849e2f6d355b2852246b7f99d305a4089dc7cd3/apps/mobile/src/features/home/WorkspaceConnectionTitle.tsx#L19)) | replaces the header title |
| Orca | "Reconnecting…"; from the 3rd failed try "Can't connect"; from the 12th, and 60 s after the last connection, "Can't reach desktop" ([connection-health.ts:9](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/transport/connection/connection-health.ts#L9)) | dot and text under the title |
| zedra | full screen on the first connect; later a 32 px band at once, "Reconnecting in {n}s", "Connected" for 1 s, then gone ([workspace_connection_banner.rs:29](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/crates/zedra/src/workspace_connection_banner.rs#L29)) | band under the header, with a refresh button |
| Paseo | "Connecting", "Reconnecting", "Offline"; refusals have own titles ([en.ts:2468](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/i18n/resources/en.ts#L2468)) | toast, host list |

**Recommendation.** Use the app's notice band; it does not block the screen, and what was loaded stays readable.

| State | Shown | Words |
|---|---|---|
| No PC set | at once, in the empty screen | "No PC added yet" [Add PC] |
| First connect | at once | "Connecting to {PC}…" |
| Short drop | nothing for 800 ms | - |
| Reconnecting | after 800 ms | "Reconnecting…" |
| PC off or unreachable | after 3 failed tries | "Could not connect to {PC}. Check that it is on and Engram is running." [Try again]; keeps trying |
| Phone has no network | at once | "No internet connection" |
| Not added yet | at once | "Waiting for the PC to add this phone" [Cancel] |
| Removed | at once, no retry | "This phone was removed on the PC" [Ask again] |
| Versions differ | at once | question 17 |

Coming back from the background starts the 800 ms anew. **certain** (hide, then escalate), **likely** (our limits)

### 19. Where the phone keeps its private key

| App | Where | Source |
|---|---|---|
| Signal | AES-GCM key in Android Keystore seals the secret | [KeyStoreHelper.java:44](https://github.com/signalapp/Signal-Android/blob/main/core/util/src/main/java/org/signal/core/util/crypto/KeyStoreHelper.java#L44) |
| Happy | AES-256 GCM key in Android Keystore | [ExpoSecureStore.kt:39](https://github.com/slopus/happy/blob/b03b80afe708d0e17ef08e6cd93f194c8436f5d7/packages/happy-android/app/src/main/kotlin/com/slopus/happy/auth/ExpoSecureStore.kt#L39) |
| Orca | expo-secure-store, this device only; can start a new store when the keystore entry breaks | [pairing-keychain.ts:6](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/host-credentials/pairing-keychain.ts#L6) |
| Tailscale | EncryptedSharedPreferences; a hardware-key class exists beside it | [App.kt:312](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/java/com/tailscale/ipn/App.kt#L312) |
| zedra | plain 32-byte file, mode 0600 | [signer.rs:51](https://github.com/deltaqdev/zedra/blob/809a12dee561175af93379d34599e2511a1ccf64/crates/zedra-session/src/signer.rs#L51) |
| WireGuard | plain file in the app's folder | [FileConfigStore.kt:49](https://github.com/WireGuard/wireguard-android/blob/e7b3a3c118836e112620b1302a8ba1873ad4daac/ui/src/main/java/com/wireguard/android/configStore/FileConfigStore.kt#L49) |
| KDE Connect | plain app preferences | [RsaHelper.kt:48](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/helpers/security/RsaHelper.kt#L48) |
| Paseo | AsyncStorage, one key per host | [device-key-store.ts:189](https://github.com/getpaseo/paseo/blob/239d9547c0938959bb15efb14d9f3b668695e3eb/packages/app/src/devices/device-key-store.ts#L189) |
| Syncthing-Fork | `key.pem` file | [Constants.java:214](https://github.com/Catfriend1/syncthing-android/blob/581a252fd26a1ff6f540852a68214c2e48a3f86f/app/src/main/java/com/nutomic/syncthingandroid/service/Constants.java#L214) |

- `EncryptedSharedPreferences` is deprecated ("in favour of existing platform APIs and direct use of Android Keystore", [release notes](https://developer.android.com/jetpack/androidx/releases/security)); iroh's Kotlin page still names it as an example ([docs](https://docs.iroh.computer/languages/kotlin)). The app's folder is closed to other apps and encrypted from Android 10 ([docs](https://developer.android.com/training/data-storage/app-specific)).

**Recommendation.** Signal's way: the node key sealed with a non-exportable AES-GCM key from Android Keystore, stored in the app's private folder, backup off. It is the counterpart of DPAPI on the PC. If unsealing fails for good, say so, make a new key and ask to be added again (Orca). A plain private file is common (five of nine) and good enough for a first build that is not handed out. Do not use EncryptedSharedPreferences. **certain** (deprecation, practice), **likely** (choice)

### 20. Default device name

- Tailscale: `Settings.Global.DEVICE_NAME`, else maker + model ([App.kt:338](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/java/com/tailscale/ipn/App.kt#L338)). Orca: the device name, else the model, else "Android", 64 characters at most ([mobile-device-label.ts:9](https://github.com/stablyai/orca/blob/6a8f7575584d3f2b2806c15626bb690859077f2f/mobile/src/host-credentials/mobile-device-label.ts#L9)). expo-device reads `DEVICE_NAME` too ([DeviceModule.kt:117](https://github.com/expo/expo/blob/main/packages/expo-device/android/src/main/java/expo/modules/device/DeviceModule.kt#L117)).
- `Build.MODEL` only: zedra, Syncthing-Fork, KDE Connect, which then looks up a friendlier name on the internet and lets the user change it ([DeviceHelper.kt:66](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/helpers/DeviceHelper.kt#L66)). LocalSend makes up a random one ([persistence_provider.dart:173](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/provider/persistence_provider.dart#L173)), also changeable.

**Recommendation.** `DEVICE_NAME`, else maker + model; editable on the phone ("Phone name") and separately on the PC (Rename). It often holds the person's own name, so send it only to the PC being asked, and do not announce it on the network. **certain** (source), **likely** (rest)

### 21. Wording

Style: `pc-link-copy-2026-12-14.md` (say "add" and "connect", not "pair"; 합니다체, "~하는 중"). "Existing" = already in the app or adapted from it. The Korean is proposed here; where a product's Korean was read it is named.

| Use | English | From | Korean |
|---|---|---|---|
| Phone: open the dialog, button | Add PC / Add | existing; Moonlight "Add PC Manually", Syncthing "Add Device" | PC 추가 / 추가 |
| Phone: field | PC ID | Syncthing "Device ID" | PC ID |
| Phone: waiting | Waiting for the PC to add this phone | existing; T3 Code "Waiting for approval on the host" | PC에서 이 휴대폰을 추가하기를 기다리는 중 |
| Phone: what to do | On the PC, open Settings › PC connection and press Add next to this phone. | T3 Code's hint | PC의 설정 › PC 연결에서 이 휴대폰 옆의 [추가]를 누르세요. |
| Phone: stop waiting | Cancel | KDE Connect "Cancel pairing" | 취소 |
| Phone: retry | Try again | existing | 다시 시도 |
| Phone: ask again | Ask again | own | 다시 요청 |
| PC: section | Phones asking to connect | own, after existing "PCs that tried to connect" | 연결을 요청한 휴대폰 |
| PC: row | “{name}” wants to connect | Syncthing, T3 Code | 「{name}」에서 연결을 요청했습니다 |
| PC: compare | Check that the phone shows this ID. | T3 Code "Approve only if it shows code" | 휴대폰에 같은 ID가 표시되는지 확인하세요. |
| PC: answers | Add / Ignore | Syncthing; existing | 추가 / 무시 |
| PC: list | Phones | Orca "Paired phones" | 휴대폰 |
| PC: empty list | No phones added yet. | Orca "No phones paired yet." | 아직 추가한 휴대폰이 없습니다. |
| PC: state | Connected / Last connected: {when} | existing; Syncthing "Last seen" (최근 연결) | 연결됨 / 최근 연결: {when} |
| PC: menu | Rename / Remove | Paseo "Rename"; Orca "Remove" | 이름 바꾸기 / 제거 |
| PC: confirm | Remove “{name}”? It disconnects and can no longer use this PC. | Paseo "This device disconnects and loses its access." | 「{name}」 제거 / 이 휴대폰의 연결이 끊기고 더 이상 이 PC를 사용할 수 없습니다. |
| PC: switch | Allow phones to connect | Orca "Allow phone connections", Tailscale "Allow incoming connections" | 휴대폰 연결 허용 |
| PC: switch line | A phone you add can do everything this app does. | own; Orca docs "Access and trust" | 추가한 휴대폰에서 이 앱의 모든 기능을 쓸 수 있습니다. |
| Phone: switch off | Phone access is turned off on the PC. | own | PC에서 휴대폰 연결이 꺼져 있습니다. |
| PC: relay | Away from this network, phones need the relay server. | Paseo "lets this device connect from anywhere" | 다른 네트워크에서는 릴레이 서버를 켜야 휴대폰을 연결할 수 있습니다. |
| Connecting | Connecting to {PC}… | Paseo, Orca | {PC}에 연결하는 중… (Paseo) |
| Reconnecting | Reconnecting… | T3 Code, Orca, Paseo, zedra | 다시 연결하는 중… (Paseo) |
| Unreachable | Could not connect to {PC}. Check that it is on and Engram is running. | existing; Orca "Check it's awake, Orca is running" | {PC}에 연결하지 못했습니다. PC가 켜져 있고 Engram이 실행 중인지 확인하세요. |
| Removed | This phone was removed on the PC. | Paseo "Device access revoked" | PC에서 이 휴대폰을 제거했습니다. |
| Phone too old | Update Engram on this phone to connect. | Paseo "Update Paseo to connect" | 연결하려면 이 휴대폰의 Engram을 업데이트하세요. (Paseo) |
| PC too old | Update Engram on the PC to connect. | T3 Code "Update T3 Code on {host} to connect." | 연결하려면 PC의 Engram을 업데이트하세요. |
| Terminal width, on the PC | Sized for your phone | Orca "Still sized for your phone" | 휴대폰 화면 크기에 맞춰져 있습니다 (Orca) |
| Folder | Select folder / On {PC} | Orca | 폴더 선택 / {PC}의 폴더 |
| File | This file is too large to display. / Open on the PC | Paseo / own | 파일이 너무 커서 표시할 수 없습니다. / PC에서 열기 |
| This phone | Phone name | LocalSend, KDE Connect "Device name" | 휴대폰 이름 |

Korean word for the device: Orca says 휴대폰, Paseo and Syncthing 기기, KDE Connect 장치. 휴대폰 is used here because the list holds phones; a tablet makes 기기 the safer word later. **likely**

## For the user to see before it is built

1. Terminal width (question 14): products split, and this differs from the 2026-12-22 proposal.
2. The separate phone switch (question 12): no direct precedent.
3. The PC compares the phone's whole ID instead of a short code (question 11): Syncthing's and RustDesk's way, not T3 Code's or KDE Connect's.

## Gaps

- **Nothing was run.** To try first on a device: the `contextmenu` event and HTML5 drag from touch in the Tauri WebView, the keyboard inset on WebView below 139 and above 144, back after an activity is recreated.
- Not found: a product that tells the phone "access is turned off"; an app that ships its desktop layout on a phone as a first step.
- Not read: Readest's `allowBackup`, Happy's minSdk, T3 Code's words after a denial, RustDesk's documentation (the page was empty), Termius' SFTP text, Steam Remote Play, VS Code's rule for shared terminals, Paseo's relay default when nothing is set.
- Lumino (JupyterLab) uses pointer events, but a touch drag was not traced; Obsidian is closed source.
- Chromium, VS Code, Signal, expo, iroh and zellij links point to the main branch, so line numbers will move. GitHub's search returned few issues per query; missing ones prove nothing.
- Statements about Engram's own code rest on a read-only map made for this topic and on the texts in `src/i18n`, not on a new trace.
