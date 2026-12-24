# Research: tray follow-ups conventions (2026-12-24)

Read-only on the repo. "certain" = original source opened this session; "likely" = read indirectly or inferred from source; "unverified" = not sourced or not run. Repo paths are relative to I:/Engram/apps/engram-dashboard-wt2. Fetched copies: C:/Users/kimsunzun/AppData/Local/Temp/claude/84f3b99300f99da6/3dfc8206-7d7a-4a05-a835-0917d6364a6f/scratchpad/fetch-conv/.

## 0. Brief facts that differ from the files (certain)
- "Band and active tab have nearly the same background": the CSS says this depends on the theme (src/styles/theme.css). Band = --surface-elevated, active tab = --tab-active-bg = --bg. Dark (app default, src-tauri/src/settings/registry.rs theme.default): #262626 vs #0a0a0a = 1.31:1, and band vs tab BAR #242424 = 1.03:1. Light: #ffffff vs #f5f5f5 = 1.09:1. e-ink: #f0f0f0 vs #ffffff = 1.14:1. So in dark the band merges mainly with the bar (--tab-bar-edge is transparent, so no line). Ratios computed by me from the hex values (likely). Which theme the user was on: unknown.
- src/themes.ts does not feed the CSS: no import of it was found in src, and its values differ from theme.css. Tokens live in src/styles/theme.css (Tailwind mapping in src/index.css).
- --border in dark is #242424, so the band's current border-b and the button's border are nearly invisible on #262626.

## Part A: connection band

### Current
src/components/layout/ConnectionNotice.tsx: bg-elevated, border-b border-border, 3px left edge --status-danger, no icon, button "border-border bg-surface" before the x. Siblings with the same classes: StateFileNotice.tsx (--status-blocked), KeybindingNotices.tsx (KeyFailureNotices danger, KeybindingsFileNotice warning; BAND_CLASS). All are drawn inside NoticeOverlay.tsx (drop-shadow-md, gap-px bg-background between bands). Users of the overlay: AppLayout.tsx, PopoutPage.tsx. One shared band component would fix all four.

### Findings
| App | Background | Boundary | Icon | Action button | Close | Source (confidence) |
|---|---|---|---|---|---|---|
| WinUI InfoBar | severity tint (critical #442726 dark / #FDE7E9 light) | 1px CardStrokeColorDefault border | severity glyph, left | standard Button, directly right of the message by default; may be right-aligned next to close | far right, 38x38 | [themeresources](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/InfoBar/InfoBar_themeresources.xaml), [colors](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/Common_themeresources_any.xaml), [template](https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/InfoBar/InfoBar.xaml), [doc](https://github.com/MicrosoftDocs/windows-dev-docs/blob/docs/hub/apps/develop/ui/controls/infobar.md) (certain) |
| Fluent v9 MessageBar | colorStatusDangerBackground1 | 1px colorStatusDangerBorder1 all round; "square" shape exists | colored, left | actions right, dismiss last | last column | [styles](https://github.com/microsoft/fluentui/blob/master/packages/react-components/react-message-bar/library/src/components/MessageBar/useMessageBarStyles.styles.ts) (certain) |
| Primer Banner | --bgColor-danger-muted | 1px --borderColor-danger-muted; data-flush drops left/right border and radius, keeping top and bottom lines | severity icon, left | trailing; primary = default (bordered), secondary = invisible | far right | [css](https://github.com/primer/react/blob/main/packages/react/src/Banner/Banner.module.css), [tsx](https://github.com/primer/react/blob/main/packages/react/src/Banner/Banner.tsx) (certain) |
| VS Code banner part (under title bar) | strong banner.background (= list active selection); "neutral" variant uses sidebar bg | color contrast; contrastBorder bottom only in neutral/high contrast | yes, left | underlined links right after the message | far right | [css](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/banner/media/bannerpart.css), [ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/banner/bannerPart.ts), [theme.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/common/theme.ts) (certain) |
| Chrome InfoBar (under toolbar, which is under the tab strip) | same color as toolbar | a separator LINE between top container and infobar (top_container_separator = has_infobar in normal layout branch), 1dip between stacked bars, shadow below | yes | after the label; default = prominent, others = tonal (filled) | far right | [infobar_view.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/infobars/infobar_view.cc), [confirm_infobar.cc](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/infobars/confirm_infobar.cc), [container](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/infobars/infobar_container_view.cc), [layout](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/frame/layout/browser_view_tabbed_layout_impl.cc), [color mixer](https://github.com/chromium/chromium/blob/main/chrome/browser/ui/color/chrome_color_mixer.cc) (certain; which platforms take that branch: likely) |
| Firefox message bar (notificationbox "infobar") | severity tint (flat box color under the "nova" pref) | 1px border, icon color at 20% alpha | circled, left | small buttons in the content row | at the end | [css](https://github.com/mozilla-firefox/firefox/blob/main/toolkit/content/widgets/moz-message-bar/moz-message-bar.css), [tokens](https://github.com/mozilla-firefox/firefox/blob/main/toolkit/content/widgets/moz-message-bar/moz-message-bar.tokens.css) (certain for the widget; infobar-specific browser overrides not read) |

VS Code "editor-level warnings" were not researched (no source opened).

What decides it: every surveyed one has a severity icon; all put close at the far right; the boundary comes from a severity tint + border line (WinUI, Fluent, Primer, Firefox), a line (Chrome) or a strong color (VS Code). None of the surveyed sources draws a left accent bar (certain for the files read).

### Recommended default
1. New tokens in theme.css (none fits: no severity background or severity border token exists):
   - dark: --band-danger-bg: color-mix(in srgb, var(--status-danger) 20%, var(--bg-secondary)) (about #42201f, close to WinUI #442726)
   - light: same with 10% (about #fae9ea)
   - --band-danger-border: color-mix(in srgb, var(--status-danger) 45%, var(--bg-secondary))
   - --band-warning-bg / --band-warning-border: same formulas with --status-blocked
   - e-ink: bg = var(--bg-secondary), border = var(--border) (shape over color; icon shape carries severity)
   Percentages are my choice, not from a source; check on screen.
2. 1px top AND bottom line in --band-*-border (Primer flush, Chrome). The top line separates band from the active tab and the bar.
3. Severity icon (lucide, already imported in TabBar.tsx) in --status-danger / --status-blocked, replacing the 3px left bar. Text stays --text.
4. Reconnect: directly after the message, not pushed to the far edge (WinUI default, Chrome, VS Code; Fluent and Primer do right-align, so either is conventional). A visible secondary button: 1px color-mix(in srgb, var(--text) 35%, transparent), transparent bg, hover --tab-button-hover-bg, about 22px high, px about 10. Disabled/busy behaviour unchanged (settings-ui-conventions rule 6 already tracks moving it to the shared wait piece).
5. Close: lucide X icon button about 22px, far right, hover --tab-button-hover-bg.
6. Apply in one shared band component to all four bands.
Unverified: how this looks in the three themes (nothing run); contrast of the tints is estimated only.

## Part B: title row while an in-app modal is open

### How the row is built (certain, from the repo)
- WindowLayout.tsx: column = TitleRow, then a relative area (NoticeOverlay + tab canvases).
- TitleRow.tsx: div[data-testid=title-row] with data-tauri-drag-region > TabBar, title-grab-gap (drag region), NumberMarker, CaptionButtons.
- TabBar.tsx: root has no drag attribute; inner tab-strip-row has it (empty strip drags); heads, +, settings gear are children.
- CaptionButtons.tsx: three buttons that run window.minimize / maximize / unmaximize / close registry commands (main window's third = hide all, EyeOff).
- Drag: Tauri drag.js on document mousedown; a bare data-tauri-drag-region drags only when that element itself is the target (dragRegion.ts).
- Modal.tsx: portal to body, position fixed inset 0, zIndex 50, background rgba(0,0,0,0.3): it covers the row.
- modalStack.ts: sets inert on every other child of body, which includes #root and therefore the whole row. AppLayout.tsx additionally wraps everything in inert={awaiting} for RestoreModal (its comment says the title bar is deliberately blocked; that now conflicts with the decision).
- Consequence (likely): a descendant cannot opt out of an inert ancestor ([HTML inert](https://html.spec.whatwg.org/multipage/interaction.html#inert-subtrees), not reopened this session: unverified), so the marking must move down to the parts to block (canvas area, TabBar, LeavePrompt etc.) or the row must live outside the inert subtree; and the overlay must not capture pointer events over the row.
- Pitfall (unverified, test it): if TabBar is inert, a press over a tab head may hit-test to the drag-region ancestor and start a window drag / double-press maximize. The inert seam must also be re-checked for the Tab focus trap (stays in the dialog, so caption buttons are mouse-only) and for RestoreModal.

### Findings
- VS Code: custom dialog block is fixed, full window, z-index 2575, 0.5 dim in base CSS ([dialog.css](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/dialog/dialog.css)); window-controls container z-index 3000 ([titlebarpart.css](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/titlebar/media/titlebarpart.css)). With the OS-drawn overlay controls, the buttons stayed bright and working; [issue 159671](https://github.com/microsoft/vscode/issues/159671) asked to dim them, and [PR 295117](https://github.com/microsoft/vscode/pull/295117) (merged 2026-02-13) dims their colors by 30% ("match the dimming overlay of rgba(0,0,0,0.3)") while leaving them functional: dimmed AND enabled, all three including close (certain). A maintainer comment there: the non-dimmed controls showed "these buttons are still functional, unlike the rest of the title bar".
- Same issue, user comment: Windows Terminal dims caption buttons under popups and they still work (likely: a user report, code not read).
- GitHub Desktop (Electron): dialogs use showModal() with ::backdrop rgba(0,0,0,0.4); the title bar is not raised, so its window buttons are in the inert document ([dialog.tsx](https://github.com/desktop/desktop/blob/development/app/src/ui/dialog/dialog.tsx), [title-bar.tsx](https://github.com/desktop/desktop/blob/development/app/src/ui/window/title-bar.tsx), [_variables.scss](https://github.com/desktop/desktop/blob/development/app/styles/_variables.scss)): buttons blocked (likely, inferred; not run).
- Yaak (Tauri v2): backdrop covers the whole window, plus a transparent data-tauri-drag-region strip on top of it so the window can be moved; its window buttons stay under the backdrop ([Overlay.tsx](https://github.com/mountain-loop/yaak/blob/main/packages/ui/src/components/Overlay.tsx), [WindowControls.tsx](https://github.com/mountain-loop/yaak/blob/main/packages/ui/src/components/WindowControls.tsx); code comment "TODO ... make clickable still") (certain source; behaviour likely).
- No Tauri app found that keeps the buttons usable under a modal (searched tauri issues and Yaak only).

### Recommended default
Dim the whole row with the same 30% as the body (VS Code after PR 295117), visual only (a pointer-events:none layer over the row, or a backdrop starting below the row plus that layer). Keep minimize / maximize / close(hide) enabled with their normal hover, and keep drag and double-press maximize. Tabs, +, settings stay inert. Unverified: whether VS Code's title bar stays draggable under its dialog.

## Part C: tray icon per OS

### What tray-icon 0.24.1 delivers (certain; ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tray-icon-0.24.1/src)
- Windows: Click (Left/Right/Middle, Down and Up), DoubleClick, Enter, Move, Leave; menu opens on button-up according to the two flags (platform_impl/windows/mod.rs about 385-505).
- macOS: Click (L/R/M, Down and Up), Enter, Move, Leave; no DoubleClick (lib.rs "Windows Only"); menu opens on mouse DOWN via performClick if the flag for that button is on (platform_impl/macos/mod.rs about 327-505).
- Linux: no events at all ("event is not emitted even though the icon is shown", lib.rs about 550); platform_impl/gtk/mod.rs only sets an AppIndicator + menu. It loads libayatana-appindicator3, else libappindicator3 (libappindicator-sys-0.9.0/src/lib.rs).
- show_menu_on_left_click(false): works on Windows and macOS; a no-op on Linux (lib.rs set_show_menu_on_left_click is cfg-gated; docs "Linux: Unsupported").
- Our shell: src-tauri/src/tray/mod.rs about 282-305: false + show on Left/Up. No cfg split.

### Linux: what a left click does (the panel decides)
- SNI has Activate, SecondaryActivate, ContextMenu and ItemIsMenu ([spec](https://specifications.freedesktop.org/status-notifier-item/latest-single/)) (certain).
- Ayatana answers Activate with UNKNOWN_METHOD when no handler is connected, "so the panel falls back to showing the context menu" ([app-indicator.c](https://github.com/AyatanaIndicators/libayatana-appindicator/blob/main/src/app-indicator.c) about 1390) (certain for main; distro versions and classic libappindicator not checked). tray-icon connects none.
- KDE Plasma: left click calls Activate; on error opens the context menu ([systemtray.cpp](https://github.com/KDE/plasma-workspace/blob/master/applets/systemtray/systemtray.cpp) about 514) (certain).
- GNOME: needs the [AppIndicator extension](https://github.com/ubuntu/gnome-shell-extension-appindicator) (certain that the extension provides it; that stock GNOME shows none: unverified). Primary click toggles the menu; while it believes Activate is supported it waits the double-click time first, and double-click calls Activate ([indicatorStatusIcon.js](https://github.com/ubuntu/gnome-shell-extension-appindicator/blob/master/indicatorStatusIcon.js), [appIndicator.js](https://github.com/ubuntu/gnome-shell-extension-appindicator/blob/master/appIndicator.js)) (certain source, not run).
- Electron docs: on Linux activation may be a left click or a double click ([tray.md](https://github.com/electron/electron/blob/main/docs/api/tray.md)) (certain).

### Platform conventions
- macOS, Apple HIG "Menu bar extras": "Display a menu, not a popover, when people click your menu bar extra" (punctuation adapted; unless too complex for a menu) ([HIG](https://developer.apple.com/design/human-interface-guidelines/the-menu-bar), JSON opened) (certain).
- Windows: left single-click shows what users most likely want (flyout, window, ...); menu only if nothing else applies; double-click = default command; right-click = context menu with the default command in bold; act on mouse up ([UX guide](https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/uxguide/winenv-notification.md), [notification area](https://github.com/MicrosoftDocs/win32/blob/docs/desktop-src/shell/notification-area.md)) (certain). Today's behaviour conforms; the bold default item is not done.
- GNOME / KDE HIG guidance on tray clicks: no source found (develop.kde.org/hig index showed no tray page to my grep; GNOME HIG not opened).

### What apps do
- Telegram Desktop: Windows and Linux: any non-context activation = show window; macOS: left click shows the window, but opens the menu when the app is already active; right click = menu. Separate platform files behind one Tray interface ([tray.cpp](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/tray.cpp), [win](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/platform/win/tray_win.cpp), [linux](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/platform/linux/tray_linux.cpp), [mac](https://github.com/telegramdesktop/tdesktop/blob/dev/Telegram/SourceFiles/platform/mac/tray_mac.mm)) (certain).
- Syncthing Tray (Qt): left = toggle popup, double/middle = web UI, right = menu ([trayicon.cpp](https://github.com/Martchus/syncthingtray/blob/master/tray/gui/trayicon.cpp)) (certain).
- Tailscale Linux systray: menu only, no icon-click handler; OS differences via runtime.GOOS ([systray.go](https://github.com/tailscale/tailscale/blob/main/client/systray/systray.go)) (certain). Its Windows/macOS GUIs: not opened.
- Rancher Desktop (Electron): setContextMenu only, no click handler ([tray.ts](https://github.com/rancher-sandbox/rancher-desktop/blob/main/pkg/rancher-desktop/main/tray.ts)) (certain).
- Tauri docs: menu shows on left and right by default; show_menu_on_left_click(false) to stop left; Linux emits no tray events ([system-tray.mdx](https://github.com/tauri-apps/tauri-docs/blob/v2/src/content/docs/learn/system-tray.mdx)) (certain).

### Recommended default
- Windows: keep as is.
- macOS: left click opens the menu (show_menu_on_left_click(true), and skip the click-to-show handler), per HIG. Alternative with precedent: Telegram.
- Linux: no code path for clicks; keep the window item first in the menu (it is the only guaranteed way; note it reads "Hide main window" while main is shown, ADR-0460). Do not word UI text as "click the tray icon to open" on Linux (and on macOS with the menu default).
- Keep the difference in one place: a cfg-based policy value in the tray module (e.g. left_click_opens_menu = cfg!(target_os = "macos")) read by both the builder call and the click handler; pure, so testable on Windows.
Unverified: nothing was run on macOS or Linux.
