# When a scroll bar stays in view and when it hides (2027-01-01)

- Status: used for ADR-0602 and ui-rules R61.
- Question: per kind of surface, do well-known products keep the scroll bar in view while there is more, or show it only while scrolling?
- Answer: a pane hides it (VS Code, GitHub Desktop's lists, macOS, Windows' controls), a menu or drop-down keeps it (VS Code), and for a small box or a dialog the guidance asks for a sign that there is more. Settings pages and the terminal split.
- Research by one worker, web pages and source files only; nothing was run.

Legend for states: **AV** always visible while content overflows · **HV** visible while the pointer is over the surface (also flashes on scroll) · **SO** only while scrolling · **TG** thin line that grows under the pointer · **FS** fade / shadow / border at the edge · **OS** follows the system setting · **NF** not found / not opened · **unv** unverified (memory).
[S#] = source list at the end. "inf" = my inference from a source, not a stated rule.

## 0. Headline findings
- "Show while scrolling, then gone" as a *universal* rule matches Apple's overlay default (with a system override) and nothing else opened here. VS Code (the closest desktop analogue) uses **HV**: it shows on pointer-over and on scroll, and hides 500 ms after only when the pointer is not over the area [S1][S2].
- VS Code's deliberate exceptions to auto-hide are **context menus and select drop-downs: always visible** [S5][S6].
- Toasts in VS Code show **no** scroll bar: capped at 3, scrollbar hidden [S7].
- Chrome settings and Chrome dialogs add an **edge border/shadow** that appears only when more content exists in that direction [S9][S10][S11].
- Every official guideline opened says: when the bar is not visible, something else must say there is more (partial items, shadow, fade) [S14][S22][S23]; Windows 7 guidance says size controls so that small ones do not need to scroll [S17].
- Every desktop platform/product with a documented policy exposes or follows a user/system "always show" switch: Windows [S18][S24], macOS [S15][S16], Zed (auto/system/always/never) [S12], VS Code editor only [S3], Windows Terminal (visible/hidden/always) [S13].

## 1. Table: surface x product

### (a) Main content / long document / chat
| Product | State | Source |
|---|---|---|
| VS Code editor | HV by default (`auto`); `visible`=AV, `hidden`. Also shadow at top (useShadows: true) | [S1][S3][S4] |
| VS Code chat list | list widget on the same scroll component -> HV (inf; no override found in chatListWidget.ts) | [S1][S8] |
| Windows 11 / WinUI | TG: 2 px panning indicator that morphs into the bar under the pointer; AV if the OS "Always show scrollbars" is on | [S19][S24] |
| macOS | SO by default with gestures; AV when a mouse requires it or the user picks Always | [S15][S16] |
| Chrome pages | page scrolls with the platform bar; FS shadow under the header | [S10][S11] |
| Zed (editor) | `show: auto` default (important markers or system behaviour); system/always/never | [S12] |
| GitHub Desktop (Windows) | custom ::-webkit-scrollbar, AV while overflowing (not fading), thin thumb that widens on hover/press | [S20] |
| Claude desktop / Codex app | no documented policy. NF | |
| Cursor | no documented policy; users report thin, hover-faded bars in sidebars/chat | [S25][S26] |

### (b) Terminal
| Product | State | Source |
|---|---|---|
| Windows Terminal | `scrollbarState`: "visible", "hidden", and "always" (1.17+). Default not stated on the opened page. That "visible" means OS-style auto-hide and "always" pins it: unv | [S13] |
| VS Code terminal (xterm.js) | same visible/invisible + 800 ms fade classes as the workbench -> HV (inf) | [S21] |
| Zed terminal | `scrollbar.show: null` = inherit editor (auto) | [S12] |
| macOS Terminal | NF | |

### (c) Side tree / explorer list
| Product | State | Source |
|---|---|---|
| VS Code explorer | HV; no setting to change it (editor.scrollbar.* does not reach it) | [S1][S8][S25] |
| Zed project / outline / git panel | inherits editor (`null` -> auto); may be set to always | [S12] |
| GitHub Desktop lists (Windows) | native bar hidden, a fake overlay bar is shown only on `:hover` of the list -> HV | [S27] |
| WinUI ListView | built-in ScrollViewer -> as (a) | [S19] |
| Slack | NF (no official statement) | |
| Discord | NF (official pages did not load; search hits show user complaints that the channel-list bar is hard to see: not opened) | |

### (d) Large list or table
| Product | State | Source |
|---|---|---|
| VS Code lists/tables | list widget: vertical `Auto` + top shadow -> HV | [S8][S1] |
| Windows (Win32 guidance) | bar shown; avoid horizontal scrolling; show at least 5 rows | [S17] |
| macOS | system setting; HIG lists page adds no scroll-bar rule that I found | [S15] |
| NN/g (web) | offer a visible bar if an area scrolls | [S22] |

### (e) Settings page
| Product | State | Source |
|---|---|---|
| Chrome settings | main container `overflow:auto; scrollbar-gutter: stable` (room is reserved) + FS top shadow while scrollable upward | [S10][S11] |
| Chrome settings side menu | own scroll, `overscroll-behavior: contain` | [S10] |
| VS Code Settings UI | tree on the same component -> HV (inf; no override found) | [S1] |
| Windows 11 Settings app | bar hidden/thin when not in use unless "Always show scrollbars" | [S24][S18] |

### (f) Dialog body with overflow
| Product | State | Source |
|---|---|---|
| Chrome cr-dialog | `.body-container` is `overflow:auto` + FS 1px border top/bottom only while scrollable that way | [S9][S11] |
| GitHub Primer | body scrolls; "a divider should be added between the footer and content area" | [S28] |
| Windows (Win32) | "Don't use dialog boxes that require the use of a scroll bar to be viewed completely during normal usage." | [S17] |
| VS Code dialogs | NF (dialog.ts has no scroll component) | |

### (g) Context menu / drop-down list
| Product | State | Source |
|---|---|---|
| VS Code menu | **AV** (`vertical: ScrollbarVisibility.Visible`, 7 px) + shadows | [S5] |
| VS Code select drop-down | **AV** (`verticalScrollMode: Visible`) | [S6] |
| VS Code suggest (completion) widget | list default -> HV; shadows off | [S29] |
| Zed completion menu | `completion_menu_scrollbar: never` by default in docs | [S30] |
| NN/g | users "were unable to predict the end of the list because there was no scroll bar" | [S31] |

### (h) Small max-height box (5-row list, multiline field)
| Product | State | Source |
|---|---|---|
| VS Code growing input box | `vertical: Auto` on the shared component -> HV | [S32] |
| Windows (Win32) | list boxes show 3-20 items without scrolling; many items: at least 5; make it slightly longer if that removes the bar; no horizontal bar on multiline text boxes | [S17] |
| WinUI | TextBox/RichEditBox/ListView carry a ScrollViewer -> as (a) | [S19] |
| Baymard (research) | hidden bars in inline scroll areas made people think options did not exist | [S23] |

### (i) Code / text editor
| Product | State | Source |
|---|---|---|
| VS Code | HV (`auto`), 14 px, user may set AV/hidden | [S3][S1] |
| Zed | `auto`, carries git/search/diagnostic markers; system/always/never | [S12] |
| Visual Studio | has a Scroll Bars options page (not opened) | |

### (j) Toast / notification stack
| Product | State | Source |
|---|---|---|
| VS Code toasts | **no bar** (`ScrollbarVisibility.Hidden`), max 3 toasts | [S7] |
| Others | NF | |

### (k) Horizontal bars
| Product | State | Source |
|---|---|---|
| VS Code editor | `horizontal: auto` -> HV | [S3] |
| VS Code editor tabs / breadcrumbs | `auto` default (visible/hidden selectable); wheel Y scrolls X | [S33] |
| VS Code menu | horizontal Hidden | [S5] |
| WinUI ScrollViewer | horizontal scrolling is `Disabled` by default | [S19] |
| Win32 | "Avoid horizontal scrolling"; lists/drop-downs cannot scroll sideways | [S17] |
| Chrome web guidance | horizontal strips (tabs, chips): default hint is a FADE; vertical: SHADOW | [S14] |

## 2. Agree or split, per surface
| Surface | Verdict |
|---|---|
| (a) content/chat | Split. Auto-hiding family (VS Code HV, WinUI TG, macOS SO) vs. always-there (GitHub Desktop Windows; NN/g). Agreement: none of the auto-hiding ones removes it outright, and OS/user override exists. |
| (b) terminal | Split/thin evidence: a per-profile setting (Windows Terminal), inherit-editor (Zed), HV (VS Code, inf). |
| (c) side tree | Agree on HV (VS Code, GitHub Desktop, Zed auto). Users of Cursor/VS Code complain it is hard to find/grab. |
| (d) list/table | Loose agreement: same as the app default, plus horizontal avoided. No source says tables must be AV. |
| (e) settings | Behaves like a page: platform default. Chrome adds reserved gutter + top shadow. |
| (f) dialog body | Agree that an **edge line/shadow** is the cue (Chrome, Primer). Win32 says avoid scrolling dialogs at all. Nobody opened says AV. |
| (g) menu/drop-down | VS Code AV for menus and selects; NN/g supports a visible bar; completion popups differ (Zed never). Lean: AV. |
| (h) small box | Guidance (Win32, Baymard, Apple "avoid nesting") says avoid or make obvious; VS Code leaves it HV. Platforms split, research leans AV or a visible cut-off cue. |
| (i) editor | Agree: auto by default, user-configurable; the bar doubles as a map (markers). |
| (j) toast | Only one data point: no bar, cap the count. |
| (k) horizontal | Agree: avoid horizontal scrolling; where unavoidable, thin auto bar or fade. |

## 3. Official and research guidance (quoted)
- Apple HIG, Scroll views [S15]: "Make it apparent when content is scrollable. Because scroll indicators aren't always visible, it can be helpful to make it obvious when content extends beyond the view. For example, displaying partial content at the edge of a view indicates that there's more content in that direction." · "Avoid putting a scroll view inside another scroll view with the same orientation." · macOS: "If necessary, use small or mini scroll bars in a panel."
- Apple Mac Help [S16]: "If your device allows gestures, scroll bars are hidden until you start scrolling." "Otherwise, they're visible."
- Apple UIKit [S34]: flashScrollIndicators() "Displays the scroll indicators momentarily." "You should call this method whenever you bring the scroll view to front." (iOS, not macOS)
- Microsoft, Scroll viewer controls [S19]: "The scrollbar is conscious of the user's input method and uses it to determine which visualization to display." · Visible: "A scrollbar always appears. (In current UX designs, the scrollbar appears only when the mouse cursor is over it unless the viewport cannot display all of the content. )" (wording as published, ambiguous) · "When the scrollbar is visible it is overlaid as 16px on top of the content ... leave 16px of padding".
- Microsoft Win32 UX guide (Windows 7 era, marked not updated) [S17]: "Lists with potentially many items should display at least five items to facilitate scrolling by showing more items at a time and making the scroll bar easier to position." · "Consider making a list box slightly longer if doing so eliminates the vertical scroll bar." · "Make controls slightly larger if doing so eliminates a scrollbar." · "Avoid putting crucial information ... at the bottom of a long scrollable control or page." · "Don't use dialog boxes that require the use of a scroll bar to be viewed completely during normal usage."
- NN/g, Scrolling and Scrollbars (Nielsen, 2005) [S22]: "Offer a scrollbar if an area has scrolling content." · "Hide scrollbars if all content is visible."
- NN/g, Scrolling and Attention [S35]: "Include signifiers (such as cut-off text) to tell people that there is content below the fold."
- NN/g, Illusion of Completeness [S36]: "Show additional content bleeding off screen."
- Chrome Modern Web Guidance [S14]: "If the scrollbar is hidden, the hints are the only cue that the region scrolls, so you MUST use a fallback." · removing the scrollbar "is not recommended for many usability reasons".
- GNOME: design wiki (old, not the HIG) [S37]: Pointer: "Show a simple handle for view position and for direct manipulation." "Should focus on indication when not being manipulated." GTK docs [S38]: with no mouse, "scrollbars will overlaid as narrow, auto-hiding indicators".

**When must a person be told there is more?** Per these: whenever the bar is not permanently visible (Apple, Chrome guidance), especially for small inline scroll areas holding choices (Baymard [S23], Win32 [S17]) and content below the fold (NN/g [S35][S36]).

## 4. Looked for and not found
- Material Design 3 / M2 guidance on scroll-bar visibility (only Android `fadeScrollbars`: "Defines whether to fade out scrollbars when they are not in use." [S39]).
- A current GNOME HIG page on scrolling.
- Official Microsoft support article text for "Always show scrollbars" (the support page opened does not mention it; used a university KB and Q&A [S18][S24]).
- Slack, Discord, Claude desktop, Codex app, Conductor scroll-bar policy. Discord post timed out; claudeissues.com did not resolve.
- Chrome's own statement of when its pages' scrollbar hides (Fluent overlay scrollbar is a flag; current default unconfirmed).
- A VS Code setting for explorer/workbench scroll-bar visibility (none in listService.ts beyond scrollByPage).
- Any source stating a rule "tables/terminals must be always visible".
- WinUI auto-hide delay, macOS overlay fade delay (unv).

## 5. Inference for the app's rule (mine, not a source)
1. Keep the shared overlay bar, but consider VS Code's variant: also show while the pointer is over the area (same 500 ms), which costs no room.
2. Always visible: context menus, drop-down/select lists, small max-height boxes with choices.
3. Edge border/shadow: dialog bodies and settings pages.
4. Toasts: cap the count, no bar.
5. Offer (or follow the OS) "always show".

## Sources (opened this run)
VS Code = github.com/microsoft/vscode main, raw files under src/vs/
- [S1] base/browser/ui/scrollbar/scrollableElement.ts — `HIDE_TIMEOUT = 500`; `_onMouseOver` reveals; `_hide` only if `!_mouseIsOver && !_mouseIsOverEdge && !_isDragging`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/scrollbar/scrollableElement.ts
- [S2] base/browser/ui/scrollbar/media/scrollbars.css — visible `transition: opacity 100ms`; `.invisible.fade { transition: opacity 800ms linear }`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/scrollbar/media/scrollbars.css
- [S3] editor/common/config/editorOptions.ts — `vertical/horizontal: Auto`, `verticalScrollbarSize: 14`; "The vertical scrollbar will be visible only when necessary." https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/editor/common/config/editorOptions.ts
- [S4] same file, `useShadows: true`.
- [S5] base/browser/ui/menu/menu.ts — `vertical: ScrollbarVisibility.Visible, horizontal: Hidden, verticalScrollbarSize: 7, useShadows: true`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/menu/menu.ts
- [S6] base/browser/ui/selectBox/selectBoxCustom.ts — `verticalScrollMode: ScrollbarVisibility.Visible`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/selectBox/selectBoxCustom.ts
- [S7] workbench/browser/parts/notifications/notificationsToasts.ts — `verticalScrollMode: ScrollbarVisibility.Hidden`, `MAX_NOTIFICATIONS = 3`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/browser/parts/notifications/notificationsToasts.ts
- [S8] base/browser/ui/list/listView.ts — `verticalScrollMode: ScrollbarVisibility.Auto`, `useShadows: true`. https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/list/listView.ts
- [S9] https://raw.githubusercontent.com/chromium/chromium/main/ui/webui/resources/cr_elements/cr_dialog/cr_dialog.css and cr_dialog.html.ts (`body-container cr-scrollable`, `cr-scrollable-top/bottom`)
- [S10] https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/settings/settings_ui/settings_ui.css and settings_ui.html.ts (`scrollbar-gutter: stable`, `cr-scrollable-top-shadow`)
- [S11] https://raw.githubusercontent.com/chromium/chromium/main/ui/webui/resources/cr_elements/cr_scrollable_lit.css — "show either a border or a shadow when the cr-scrollable element is scrollable in their respective directions."
- [S12] https://raw.githubusercontent.com/zed-industries/zed/main/assets/settings/default.json ; https://zed.dev/docs/reference/all-settings ; https://zed.dev/docs/visual-customization
- [S13] https://learn.microsoft.com/en-us/windows/terminal/customize-settings/profile-appearance — "Accepts: "visible", "hidden", (Beginning in release 1.17, "always" will be included)"
- [S14] https://developer.chrome.com/docs/modern-web-guidance/guides/ui-atoms/scrollability-affordance-hints.md.txt
- [S15] https://developer.apple.com/design/human-interface-guidelines/scroll-views.md ; https://developer.apple.com/documentation/appkit/nsscroller/preferredscrollerstyle.md
- [S16] https://support.apple.com/guide/mac-help/change-appearance-settings-mchlp1225/mac
- [S17] https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-list-boxes ; /ctrl-list-views ; /ctrl-text-boxes ; /win-dialog-box ; /vis-layout ; /ctrl-drop
- [S18] https://td.wku.edu/TDClient/34/Portal/KB/ArticleDet?ID=4040 — "Toggle Always Show Scrollbars to On."
- [S19] https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/scroll-controls
- [S20] https://raw.githubusercontent.com/desktop/desktop/development/app/styles/ui/_scroll.scss — "slim scroll bar with a bigger hit area ... appears as if it's actually only 4px"; hover expands to 8px; no opacity transition.
- [S21] https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminal/browser/media/xterm.css
- [S22] https://www.nngroup.com/articles/scrolling-and-scrollbars/
- [S23] https://baymard.com/blog/inline-scroll-areas — test subjects left sites "thought certain options simply weren't offered ... due to disappearing scrollbars".
- [S24] https://learn.microsoft.com/en-us/answers/a/7960404 (community Q&A, secondary) — in Settings "the scroll bar is a LINE ... when you move your mouse over it, it expands"
- [S25] https://forum.cursor.com/t/add-global-scrollbar-size-and-visibility-settings/154938.md (user post)
- [S26] https://forum.cursor.com/t/bigger-scrollbar-in-ai-sidebar/2396.md (user post)
- [S27] https://raw.githubusercontent.com/desktop/desktop/development/app/styles/ui/_list.scss — "Show the scroll bar when users hover the list"
- [S28] https://primer-docs-preview.github.com/product/components/dialog/guidelines (a preview deployment)
- [S29] https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/editor/contrib/suggest/browser/suggestWidget.ts
- [S30] https://zed.dev/docs/visual-customization — `"completion_menu_scrollbar": "never"`
- [S31] https://www.nngroup.com/articles/drop-down-menus/
- [S32] https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/base/browser/ui/inputbox/inputBox.ts
- [S33] .../workbench/browser/workbench.contribution.ts and parts/editor/multiEditorTabsControl.ts — `workbench.editor.titleScrollbarVisibility` default `auto`
- [S34] https://developer.apple.com/tutorials/data/documentation/uikit/uiscrollview/flashscrollindicators().md
- [S35] https://www.nngroup.com/articles/scrolling-and-attention/
- [S36] https://www.nngroup.com/articles/illusion-of-completeness/
- [S37] https://wiki.gnome.org/Design/OS/Scrolling
- [S38] https://docs.gtk.org/gtk4/class.ScrolledWindow.html
- [S39] https://developer.android.com/reference/android/view/View
