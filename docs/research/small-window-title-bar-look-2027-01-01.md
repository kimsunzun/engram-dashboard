# Title row of small tool windows, panels and dialogs: how well-made apps draw it

Date: 2027-01-01. Status: research only, no decision (unreviewed).

Question: a dark desktop app's small windows (title left, close right, one content below) have a flat grey title strip with small text that looks plain. How do well-made apps draw this row, with values that can be drawn? Behaviour is out of scope.

Every value below was read from the linked source on 2027-01-01 (moving branches, not pinned). "unverified" means not opened now. "px" covers WinUI/Chrome device-independent units.

## Values

| App, surface | Row height | Bar colour / separator | Title | Before title / second text | Close button | Frame |
|---|---|---|---|---|---|---|
| Windows 11 TitleBar control | 32, 48 expanded ([theme][w1], [guide][w2]) | backdrop (Mica) shows through the title bar ([Mica][w3]); no separator seen in the theme (unverified for the whole template) | caption 12/16 ([ramp][w4]), primary #FFFFFF | icon max 16x16, 16 gap; 14 left header padding; title then 8 gap then subtitle at #FFFFFF 77% | system caption button, "full bleed backplate"; 46x32 and red hover: unverified | window radius 8 ([geometry][w5]) |
| Windows 11 ContentDialog | no bar; title inside 24 padding, 12 below title | upper area #FFFFFF 5% over #202020, 1px line #000000 10% under it ([theme][w6]) | size/weight unverified | none | no X in the control template lines read (unverified) | radius 8, 1px border #757575 40% |
| VS Code modal editor | 32 ([css][v1]) | own colour, titleBar #181818 over content #1F1F1F; 1px #2B2B2B ([Dark Modern][v2]) | 12, 600, #CCCCCC; left padding 10, right 8 | file icon inside the title label | toolbar action; button size unverified | radius 8 ([sizes][v3]), 1px border, shadow 0 0 20px rgba(0,0,0,.15) ([css vars][v4]); dimmer 50% black |
| Chrome side panel | 40 ([header][c1]) | toolbar colour (title background = kColorToolbar) ([controller][c2]); separator unverified | 14 medium, label foreground ([typography][c3]) | 16 icon; icon and title each 8 from what precedes ([metrics][c4]) | X, min 20, 16 vector icon, icon colour unchanged on hover, circle highlight | content radius from "small" shape token (px unverified) |
| Chrome dialog | no bar; 20 insets, 0 below title ([insets][c4]) | runs into content | 15, line 22 ([chrome typography][c5]) | optional | vector X with circle highlight ([bubble frame][c6]) | radius/shadow unverified |
| Chrome picture in picture | 34 ([frame view][c7]) | own colour kGoogleGrey900 (#202124, hex unverified) ([mixer][c8]) | omnibox primary style | 16 origin/window icon | in the top bar; size unverified | inactive foreground grey500 (#9AA0A6, hex unverified) |
| JetBrains new UI tool window | 41 ([JBUI][j1]) | header #2B2D30 = panel colour ([dark theme][j2]); header border colour unverified | label font, regular; inset left 12, right 16 ([JBUI][j1]) | none | toolbar buttons, right inset 8 | floating window border 1px #5A5D63; popup border #43454A, unfocused #393B40; unfocused popup header text #6F737A |
| JetBrains dialog title pane | 40x40 caption buttons, 40x30 compact | OS-like title pane (colour unverified) | unverified | unverified | hover #FFFFFF 6% ([dark theme][j2]) | as above |
| Zed modal | no bar; padding x12, top 8, bottom 4 (unit is a density-scaled token, px assumed) ([modal.rs][z1]) | none | small headline, muted | optional icon, gap 4; muted description line | small X icon button | footer only has a 1px top line |
| opencode dialog (v2) | about 52 (16 + 20 + 16, computed) ([css][o1]) | none, same layer as content | 15, weight 530, line 20 | description 13, weight 440, muted, 4 below | 20x20, radius 4, muted icon, overlay on hover | radius 12, elevation shadow; width 480 |
| goose dialog | no bar; padding 24 ([dialog.tsx][g1]) | none | text-lg (18) medium | description text-sm (14) secondary | 16 X, 4 padding, round, 70% to 100% opacity, at 16/16 | radius lg, 1px border, shadow-lg |
| macOS panel (HIG) | title bar required; no numbers ([panels][a1]) | HUD variant is dark and translucent | short noun title | none stated | close; minimize discouraged | no values |

### Focused against unfocused

- WinUI: title goes to #FFFFFF 53% (tertiary), subtitle too; the guide says all title bar elements dim; TitleBarDeactivatedOpacity 0.5 exists ([theme][w1], [guide][w2]).
- VS Code Dark Modern: bar #181818 to #1F1F1F, text #CCCCCC to #9D9D9D ([theme][v2]). The modal header CSS read uses only the active colours.
- Chrome picture in picture: a separate inactive foreground ([mixer][c8]).
- JetBrains popup: border and header text one step dimmer ([theme][j2]).

## Directions

Shared by several apps: the title is told apart by weight or size and a brighter text colour, the second text is the same or smaller size in a muted colour, the close button is transparent until hovered. Heights are compared with a 32 row (the app's current height was not measured).

### 1. "VS Code": a banded bar with a crisp line

32 high; bar one step darker than the body (#181818 on #1F1F1F); 1px #2B2B2B below; 12px 600 #CCCCCC; inset 10; 16px icon before the title; radius 8, 1px border, soft 20px shadow. Looks good because the depth steps (dimmer, border, shadow, band) make the window read as an object and semibold lifts the small text without growing it. Cost: none. Closest to what exists, so the smallest change.

### 2. "Windows 11": seamless bar, mark + title + quiet subtitle

32 high (48 roomy); no bar colour, no line; 16px icon; 12px title #FFFFFF, 8 gap, item name or kind at #FFFFFF 77%; inset 14; window radius 8; everything dims to 53% when unfocused. Looks good because the grey strip disappears and the hierarchy comes from two text strengths and one mark. Cost: none. Needs the body to start cleanly, or a scrolled list will slide under an unmarked edge.

### 3. "Chrome side panel": taller row, icon and 14px title

40 high; same colour as the surrounding toolbar/window; 16px icon, 8 inset, 8 gap; 14px medium title; 20px buttons with circular hover. JetBrains agrees on the flat same-colour header and is 41 high, inset 12. Looks good because of air around a larger title, with the icon giving the window an identity. Cost: +8 to +9.

### 4. "opencode / Zed": headline header, no bar at all

No band, no line; 16 padding; 15px 530 title over a 13px muted description; 20x20 close with radius 4 at the top right corner; window radius 12, shadow. ContentDialog, Chrome dialogs and goose share the shape. Looks good because it reads as a heading, not window chrome. Cost: about +20 (52), about +24 more with the description. Suits the "launch blocked" notice; poor for a docked graph, where the row is the drag handle and height is scarce.

## Unverified / not covered

- PowerToys and Windows Settings: only MainWindow.xaml was grepped, no title bar values found.
- Figma, Linear, Raycast: no panel values found (Linear's redesign article gives none; Figma not opened; Raycast page fetched but not read).
- Unity and Unreal floating windows: not read (the Unreal source is not public; Unity not opened).
- Anything marked unverified in the table; VS Code floating (auxiliary) and compact windows themselves (only the modal editor, dialog radius 12 in [dialog.css][v5]).

[w1]: https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/TitleBar/TitleBar_themeresources.xaml
[w2]: https://learn.microsoft.com/en-us/windows/apps/design/basics/titlebar-design
[w3]: https://learn.microsoft.com/en-us/windows/apps/design/style/mica
[w4]: https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/typography
[w5]: https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/geometry
[w6]: https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/CommonStyles/ContentDialog_themeresources.xaml
[v1]: https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/editor/media/modalEditorPart.css
[v2]: https://github.com/microsoft/vscode/blob/main/extensions/theme-defaults/themes/dark_modern.json
[v3]: https://github.com/microsoft/vscode/blob/main/src/vs/platform/theme/common/sizes/baseSizes.ts
[v4]: https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/media/style.css
[v5]: https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/dialog/dialog.css
[c1]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/side_panel/side_panel_header.cc
[c2]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/side_panel/side_panel_header_controller.cc
[c3]: https://github.com/chromium/chromium/blob/main/ui/views/style/typography_provider.cc
[c4]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/chrome_layout_provider.cc
[c5]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/chrome_typography_provider.cc
[c6]: https://github.com/chromium/chromium/blob/main/ui/views/bubble/bubble_frame_view.cc
[c7]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/views/frame/picture_in_picture_browser_frame_view.cc
[c8]: https://github.com/chromium/chromium/blob/main/chrome/browser/ui/color/chrome_color_mixer.cc
[j1]: https://github.com/JetBrains/intellij-community/blob/master/platform/util/ui/src/com/intellij/util/ui/JBUI.java
[j2]: https://github.com/JetBrains/intellij-community/blob/master/platform/platform-resources/src/themes/expUI/expUI_dark.theme.json
[z1]: https://github.com/zed-industries/zed/blob/main/crates/ui/src/components/modal.rs
[o1]: https://github.com/anomalyco/opencode/blob/dev/packages/ui/src/overlays/dialog/dialog.css
[g1]: https://github.com/block/goose/blob/main/ui/desktop/src/components/ui/dialog.tsx
[a1]: https://developer.apple.com/design/human-interface-guidelines/panels
