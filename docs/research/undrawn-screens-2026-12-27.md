# Undrawn screens: what well-known products do (2026-12-27)

Scope: library, agent chat, usage limits popup, reference graph, light theme, high contrast and e-ink, status colours. Values come from sources opened in this run; anything else is marked "unverified". Colours marked * were flattened for this report. Nothing here is a recommendation where products split.

## Summary

| Question | Verdict | Shortest useful answer |
|---|---|---|
| A. Library list, tree, search | basis found | Chrome's bookmarks manager is a folder tree beside a list: tree at least 256 wide, 40 px rows, 15 px indent, a three-dot button at the right end of each row |
| A. Column header | split | Chrome's web lists have none. Chrome's native table and the ChromeOS Files app do |
| A. Detail pane beside the list | basis found (ChromeOS Files, Windows guidance) | Files: 320 wide, titled groups of label and value |
| A. Tags | basis found for shape, split on size | Chrome chip 28 high, radius 8 |
| A. "Add" picker | no basis | Not found in the sources opened |
| B. Chat | basis found (VS Code, Zed), split on details | User message has its own surface; tools and thinking are one quiet collapsed line |
| B. Chrome's own Gemini panel | no basis | The panel's page content is not in the Chromium files opened; only the AI search composer is |
| C. Usage popup | basis found; split on "used" or "left" | VS Code's Codex popup has the same content: label and reset time, percent, 4 px bar |
| D. Graph | basis found (React Flow) | Two official looks with different values |
| E. Light theme | basis found | Chrome light table below |
| F. High contrast | basis found | No shadow, no tint, borders carry the shape |
| F. E-ink | basis found, thin | One first-party guide (Onyx BOOX) |
| G. Status colours | basis found | Chrome dark: green #6dd58c, yellow #fdd663, red #f2b8b5. All pass 4.5:1 |

### Things that may surprise the implementer

1. **Chrome does not tint warnings yellow in its downloads UI.** A "warning" download uses the ordinary secondary text colour; only "dangerous" is red ([mixer](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_chrome_color_mixer.cc#L431)).
2. **Chrome's bookmark rows have no hover fill.** Only selection and focus are drawn ([item.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/item.css#L28)).
3. **Chrome's bookmarks list and native table keep the same selection fill when focus leaves.** VS Code and the ChromeOS Files app change it. The app's two selection tokens (focused, unfocused) rest on those two, not on Chrome.
4. **The app's present danger text #f85149 is 4.28:1 on #2a2a2a**, under 4.5:1. It passes on #1f1f1f (4.92:1).
5. **In Chrome light, the settings card is white on a white page** and is separated by a shadow, not by a grey step. That is the opposite of dark, where the card is lighter than the page.
6. The chat spacing values in `theme.css` carry comments saying the user tuned them live. This report lists outside values but those comments mean a change there overrides a user choice.

## A. Library

### Chrome's list pages

| Part | Bookmarks manager | History | Downloads | Side panel bookmarks |
|---|---|---|---|---|
| Left pane | 256 minimum and default, up to 40%; 15 px splitter, invisible until hover | side bar 256 | none | none; folders expand in the list |
| Content | card, max width 960, side padding 32, 24 above and below; card padding 8 0 | max width 960 | card width 80%, between 550 and 680 | full width |
| Toolbar | 56 high; title at the left, search in the middle, three-dot menu at the right | same element | same element | search field, margin 8 |
| Row height | 40 | 36 | card, min 75 | compact 36, medium 48, large 68 |
| Icon | 20 (site icon 16 with 2 margin); 20 before it and 20 to the title | 24 | 32 | compact: 16 in a 24 box |
| Text | title in the text colour, rest secondary; address shown only on the selected row | time column 96 wide | name weight 500 | 12, weight 500; second line 11 |
| Row menu | three-dot button, right end, 12 from the edge, always visible | right end | icon buttons at the top right | 24 button, shown on hover or focus |
| Hover | none | state-hover | none on the card | state-hover |
| Selected | fill only, no colour change of text | not read | none | not read |
| Focus | 2 px ring, inside (offset -2) | 2 px, offset 2 on the link | not read | pressed fill, no ring in that file |

Colours for these parts, dark stable palette and light:

| Part | Dark | Light |
|---|---|---|
| Tree row text, selected text | #e3e3e3, #a8c7fa | #1f1f1f, #0b57d0 |
| Tree row selected fill | #282828 | #edf2fa* |
| Tree row hover | #e3e3e3 at 8%: #2e2e2e* on #1f1f1f | #ededed* on white |
| List row selected fill | #fdfcfb at 10%: #363635* on #1f1f1f, #403f3f* on #2a2a2a | #f2f2f2* on white |
| Row title, other text | #e3e3e3, #c7c7c7 | #1f1f1f, #474747 |
| Focus ring | #a8c7fa | #0b57d0 |
| Search field fill | #3c3c3c | #ffffff by token |

Sources: [bookmark sizes](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/shared_vars.css#L11), [page layout](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/app.css#L26), [list](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/list.css#L12), [row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/item.css#L13), [toolbar height and shared sizes](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_shared_vars.css#L154), [history sizes](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/history/shared_vars.css#L10), [history row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/history/history_item.css#L130), [downloads page](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/downloads/manager.css#L38), [downloads card](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/downloads/item.css#L41), [side panel row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_url_list_item/cr_url_list_item.css#L21), [colour mapping](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_chrome_color_mixer.cc#L65).

### Search field

Pill, 36 high, padding 0 6, default max 680 wide, text 12 at weight 500, leading icon 20 in a 28 button, clear button on the right once there is text, focus ring 2 px at offset 2 ([source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_toolbar/cr_toolbar_search_field.css#L164)).

### Folder tree

| | Chrome bookmarks | ChromeOS Files | Chrome native tree | VS Code (already known) | GitHub Primer |
|---|---|---|---|---|---|
| Row height | 40 | 40, 8 between rows | font height + 6 | 22 | 32 (44 touch) |
| Indent per level | 15, plus 4 at the start | 20 | 20 | 8 | half the 16 toggle = 8 |
| Arrow | 40 button; points right when closed, down when open, 150 ms | 20 | 12 region | 16 box | 16 column |
| Icon | 20 in a 24 column; the selected folder shows as open | 20 | set by caller | 16 (unverified) | muted colour |
| Row shape | right end fully round; when focused the left corners are 10 | radius 20 | square | square | radius token "medium" |
| Selected | #282828 fill, blue text | filled with the primary colour | item-selection colour (value not resolved) | see section 8 of the earlier report | not read |
| Focus | 2 px inside | 2 px, offset 2 | ring | 1 px | 2 px in forced colours |

Sources: [folder_node.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/folder_node.css#L15), [shared nav row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_nav_menu_item_style_lit.css#L11), [Files tree row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/widgets/xf_tree_item.ts#L15), [native tree](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/tree/tree_view.cc#L65), [Primer TreeView](https://github.com/primer/react/blob/4dca8fd23d53c4b5686ac9302d999750942f2590/packages/react/src/TreeView/TreeView.module.css#L45).

### Column header

| | Chrome native table (class `TableView`) | ChromeOS Files | VS Code ports (already known) | Primer DataTable |
|---|---|---|---|---|
| Header height | text + 8 | 49 with its line | 22 | text + 16 (normal), + 8 (condensed) |
| Row height | the control height for the font | 48 | 22 | same padding as header |
| Header text | same colour as rows | same colour, button font | bold | semibold, muted; sorted column in the text colour |
| Sort mark | 8 px arrow | 16 icon in a 32 round button, hidden when not sorted | not read | hidden until hover; stays on the sorted column |
| Lines | vertical line between headers, 4 px short at each end | one line under the header | columns at 13% | every cell has a bottom line, outer border |
| Column resize | drag; 5 px grab padding, minimum 10 | drag | not read | not read |
| Selected row | tonal container: #004a77 dark, #d3e3fd light; same with and without focus | focused list: secondary container; otherwise surface variant | known | not read |

Sources: [table_header.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/table/table_header.cc#L41), [table colours](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L153), [Files header](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/css/file_manager.css#L1489), [Files rows](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/css/file_manager.css#L1810), [Files selection](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/css/file_manager.css#L1282), [Primer table](https://github.com/primer/react/blob/4dca8fd23d53c4b5686ac9302d999750942f2590/packages/react/src/DataTable/Table.module.css#L91).

### Empty state

| Product | Look |
|---|---|
| Bookmarks | centred text, 14, weight 500; no picture |
| Downloads | centred, picture 144 high, 32 below it, text in the secondary colour |
| History | picture 130 x 130, gap 14, text 14 / 20 |
| Side panel | picture 288 x 144, heading 16 / 24 at 500, body 13 / 20 secondary, max 229 wide |
| VS Code customizations | centred, padding 48 24, heading 16 semibold, body 13 secondary, max 250 wide |

Sources: [bookmarks](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/list.css#L37), [downloads](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/downloads/manager.css#L61), [history](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/history/history_list.css#L21), [side panel](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/side_panel/shared/sp_empty_state.css), [VS Code](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L411).

The earlier report's "one row in the secondary colour, no icon" is for lists inside settings. These are whole pages.

### Section titles

- Side panel heading: 36 high, 14 / 20, weight 500, buttons 24 with 16 icons at the right, side text 11 secondary ([sp_heading.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/side_panel/shared/sp_heading.css)).
- VS Code customization groups: 36 high (40 when not first), semibold label, count in a 16 px pill after it, chevron at the far right ([css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L447), [heights](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/aiCustomizationListWidget.ts#L93)).

### The closest match to the whole page: VS Code's agent customizations editor

It lists agents, skills, instructions and hooks, which is what this library holds.

- Section list on the left: 200 wide, 150 to 350; rows padding 4 8, icon gap 10, radius 4 ([widths](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/aiCustomizationManagement.ts#L211), [rows](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L162)).
- Items 44 high: name 13 semibold / 18, description below, 11 / 14, secondary, one line. Actions at the right are 24 px and appear on hover, focus or open menu ([item](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L903), [actions](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L963)).
- A disabled item is shown at 50% opacity ([css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L678)).
- Opening an item **replaces** the list with a detail view (max 840 wide, 40 padding) rather than showing it beside ([css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L1848)). Its section titles are semibold with 8 below, sections 16 apart ([css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/aiCustomization/media/aiCustomizationManagement.css#L1479)).

### Detail pane beside a list

| Product | Pane | Title and groups |
|---|---|---|
| ChromeOS Files (Quick View) | right side, 320 wide, page background; the content gives up 320 | "General info", then a line, then "Image info", "Audio info" or "Video info" |
| Its rows | label 88 wide, gap 24, value 160 wide, 10 above and below, 32 at the left; both in the text colour; empty values are hidden | group title padding 16 above and below |
| Windows guidance | side by side from 641 wide, one pane at a time from 320 to 640 | no title rule found |
| Chrome bookmarks, history, downloads | no detail pane; editing a bookmark opens a dialog with name and address | dialog title |
| VS Code customizations | replaces the list | see above |
| Windows File Explorer | has a details pane; no Microsoft design page with values found | not found |

Sources: [metadata box](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/elements/files_metadata_box.html), [metadata row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/elements/files_metadata_entry.html), [pane position](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/file_manager/file_manager/foreground/elements/files_quick_view.css#L73), [Windows list/details](https://learn.microsoft.com/en-us/windows/apps/design/controls/list-details), [bookmark edit dialog](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/edit_dialog.html.ts).

Quick View shows the pane beside a file preview, not beside the file list itself.

### Tags and add pickers

| | Chrome chip | Chrome filter chip | Material input chip | Primer token |
|---|---|---|---|---|
| Height | 28 | 28 | 32 | 16, 20, 24, 32 |
| Radius | 8 | 8 | "corner small" token | full |
| Padding | 0 8, gap 4 | 0 8 | not read | 4, 6, 8, 12 |
| Text | 12, weight 500 | 12, weight 500 | not read | semibold |
| Icon | 16 | 16 check when on | trailing remove icon | remove button |
| Border | 1 px: #047db7 dark, #a8c7fa light | same | 1 px outline | not read |
| Selected | fill #004a77, text #c2e7ff dark; #d3e3fd, #041e49 light; border same as fill | same | not read | not read |
| Hover | 10% overlay | - | - | - |
| Disabled | 38% opacity | - | - | - |

Chips sit 8 apart and wrap. Sources: [cr_chip.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_chip/cr_chip.css#L11), [chip colours](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L67), [filter row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/history/history_filter_chips.css#L16), [Material input chip](https://github.com/material-components/material-web/blob/86a9ab8b346eb38c333f1fa81d870ef52587fc12/tokens/versions/v0_192/_md-comp-input-chip.scss), [Primer token](https://github.com/primer/react/blob/4dca8fd23d53c4b5686ac9302d999750942f2590/packages/react/src/Token/TokenBase.module.css).

Chrome's chip is a toggle; it has no remove button. A removable tag has a basis only in Material and Primer.

### Not found (A)

A picker popup that adds several items at once; a drag handle for reordering rows (bookmarks drag the whole row and show a line, [css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/shared_style_lit.css#L26)); a Microsoft page with File Explorer sizes.

### Leave as is (A)

Drag handle, multi-select add popover, unsaved dot, "edited" colour, problem marks on rows, search hit highlight, the draft questions.

## B. Agent chat

| Part | VS Code | Zed |
|---|---|---|
| Content width | max 950 | max 850, centred |
| Message padding | 12 16 | answers 6 20; user block 12 below |
| User message | bubble: fits its text, max 90%, at the right; padding 8 12, radius 6, white 7% (#303030* on #1f1f1f) | full-width box: editor background, 1 px border, radius "md", padding 12 8, shadow; border turns blue on hover |
| Answer | no bubble | no bubble |
| Tool call | one quiet line with a 12 px icon at the left, text 0.923 em in the secondary colour; a thin rail joins consecutive ones | plain line for simple tools; a bordered card (header tinted 2.5%, radius "md") for edits, terminal and approval; failed or cancelled = dashed border |
| Collapsed group label | button, padding 2 6 2 2, radius 4, same small text; text brightens on hover | chevron at the right |
| Thinking | same line as tools; the text sits under the rail when open | muted line with an icon; open: 1 px left line, 14 px in, height capped while constrained with a fade at the top |
| Code block | 1 px border, radius 6 | not read |
| Copy button | toolbar floating on the top right edge (-15 px), 26 high, 24 buttons; shown on hover or focus | copy button in the block's corner, tooltip "Copy Code" |
| Composer | input background, 1 px border, radius 8, padding 0 6 6; outer margin 12; border turns to the focus colour | same width as the messages |
| Jump to bottom | 24 x 24, radius 8, shadow; **bottom right**, 12 from the edge and 8 above the input | not confirmed |
| Message actions | on hover or focus | not read |

VS Code dark values: input fill #191a1b, input border #333536, bubble hover white 13%, code block (text) #242526.

Sources: [message](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L184), [bubble](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L4698), [composer](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L1342), [jump button](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L4604), [tool line](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/chatContentParts/media/chatThinkingContent.css#L45), [collapsed label](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L3805), [code block](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/chatContentParts/media/codeBlockPart.css#L7), [radii](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/platform/theme/common/sizes/baseSizes.ts#L88), [colours](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/extensions/theme-defaults/themes/2026-dark.json#L264), [Zed user message](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/agent_ui/src/conversation_view/thread_view.rs#L7918), [Zed answer](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/agent_ui/src/conversation_view/thread_view.rs#L8082), [Zed thinking](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/agent_ui/src/conversation_view/thread_view.rs#L9217), [Zed tool card](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/agent_ui/src/conversation_view/thread_view.rs#L10660), [Zed tint](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/agent_ui/src/conversation_view/thread_view.rs#L13133), [Zed width](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/assets/settings/default.json#L1225).

**opencode** (terminal UI): messages and tools are inset 3 cells; open thinking has a left line in a faint colour; the label goes from a spinner with "Thinking" to "Thought" ([source](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/tui/src/routes/session/message-parts.tsx#L80)). Its graphical chat was not found in the repository folders opened.

**Chrome.** The AI search composer is a pill-like box: radius 26 to 30, 60 high at rest, grows to 422, text area max 190, text 16 to 18, submit area 40 ([composebox.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_components/composebox/composebox.css#L13)). It is a start-page search box, not a chat panel. Its dark fill was not confirmed.

### Split

- User message: right-aligned bubble (VS Code) or full-width bordered box (Zed).
- Tool calls: always quiet lines (VS Code) or cards for the important ones (Zed).

### Leave as is (B)

Queued input list, the waiting line above the input, jump button position centred at the bottom (VS Code puts it right; no other basis found), chat spacing values marked as tuned by the user, company markers.

## C. Usage limits popup

| | VS Code, Codex popup | VS Code, Copilot popup | Codex CLI | opencode | Chrome progress bar | Primer bar |
|---|---|---|---|---|---|---|
| Counts | used | used | **left** | used | - | - |
| Text | "42%" then "used" | same | "28% left (resets 3:14 AM)" | "42% used", "resets ..." | - | - |
| Label | window name, 13 semibold, left | same | "5h limit:", "Weekly limit:" | window name | - | - |
| Reset | same line, right, 12, secondary: "Resets {date} at {time}" | same | in brackets after the percent | description | - | - |
| Percent size | 20 / 24 bold | 20, compact 14 | text | text | - | - |
| Bar | under the text, full width, 4 high, radius 4 | same | 20 cells | none seen in `/usage` | 4 high, square ends in the web element; radius up to 3 in the native one | 8 (5 small, 10 large) |
| Bar colours | fill = focus colour, track = widget border #2a2b2c | same | terminal colours | - | downloads: fill #a8c7fa, track #202124 | - |
| Colour by level | **none** in the popup's styles | none on the bar | not read | red text at the limit only | - | - |
| Old data | not seen | not seen | marked stale after 15 minutes | keeps old values while reloading | - | - |

Popup frame in VS Code: padding 8, 320 to 360 wide, header 13 with a line below, 14 between limits.

Sources: [Codex popup](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/chatStatus/codexStatusDashboard.ts#L122), [styles](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/chatStatus/media/chatStatus.css#L257), [Copilot reset text](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/chatStatus/chatStatusDashboard.ts#L796), [Codex rows](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/tui/src/status/rate_limits.rs#L26), [Codex sample](https://github.com/openai/codex/blob/2c3aa99b28a441c46d5ccff3deb0e794d7cef93b/codex-rs/tui/src/status/snapshots/codex_tui__status__tests__status_snapshot_includes_reasoning_details.snap), [opencode usage](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/tui/src/component/usage.tsx#L83), [Chrome bar](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_progress/cr_progress.css#L13), [downloads bar](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/downloads/item.css#L191), [Chrome progress spec](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/agents/projects/chrome-design-system/skills/chrome-components/references/component-specs/Desktop/ProgressLoader_Spec.md#L62), [Primer bar](https://github.com/primer/react/blob/4dca8fd23d53c4b5686ac9302d999750942f2590/packages/react/src/ProgressBar/ProgressBar.module.css#L62).

Claude Code exposes the same two windows as **used** percentages with reset times ([status line fields](https://code.claude.com/docs/en/statusline)). The documentation text read does not describe the look of `/usage`.

Native Chrome bar colours: fill #a8c7fa dark, #0b57d0 light; track #757575 dark, #c7c7c7 light ([source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L126)).

**Not found:** Windows storage page sizes or colours from Microsoft. Microsoft's progress page only says a determinate bar shows the percentage completed of a task ([page](https://learn.microsoft.com/en-us/windows/apps/design/controls/progress-controls)).

### Leave as is (C)

Three colour bands for the remaining amount, the narrow one-line summary and its stages, hourglass mark, refresh button, company icons.

## D. Reference graph

React Flow is the library this screen already uses. It ships two looks. The app loads the base file and sets its own colours.

| Part | Default look, dark | Newer theme file, dark | Default look, light |
|---|---|---|---|
| Canvas | #141414 | #101012 | none (transparent) |
| Node fill | #1e1e1e | #1a1b1e | #ffffff |
| Node border | 1 px #3c3c3c | 1 px #303238 | 1 px #1a192b |
| Node radius | 3 | 8 | 3 |
| Node text | #f8f8f8, 12, centred; padding 10; 150 wide | same size | system text |
| Hover | glow 0 1 4 1, white 8% | border #7a7d86 | black 8% glow |
| Selected | 0.5 px extra ring #999 | border turns to the theme's primary (#ff0073) | ring #1a192b |
| Focus | same as selected | 4 px ring #4b4e57, border #5f6470 | same as selected |
| Edge | 1 px #3e3e3e | same variable | #b1b1b7 |
| Selected edge | #727272 | #f6f7f5, also on hover | #555555 |
| Edge label | 10, #f8f8f8 on #141414 | 10, #e6e7ea | 10 on white |
| Dots | #555555, gap 20 | same | #91919a |
| Minimap | 200 x 150, fill #141414, nodes #2b2b2b radius 5, mask #3c3c3c at 60% | same | white, nodes #e2e2e2 |
| Zoom buttons | 26 square, icon 12, fill #2b2b2b, hover #3e3e3e, icon #f8f8f8, line #5b5b5b between | same | #fefefe, hover #f4f4f4, line #eeeeee |

Sources: [variables](https://github.com/xyflow/xyflow/blob/69efc8ec49fd8521326898377a568ece0870da7b/packages/system/src/styles/init.css#L3), [default look](https://github.com/xyflow/xyflow/blob/69efc8ec49fd8521326898377a568ece0870da7b/packages/system/src/styles/style.css#L1), [newer theme](https://github.com/xyflow/xyflow/blob/69efc8ec49fd8521326898377a568ece0870da7b/packages/system/src/styles/xy-theme.css#L16), [minimap size](https://github.com/xyflow/xyflow/blob/69efc8ec49fd8521326898377a568ece0870da7b/packages/react/src/additional-components/MiniMap/MiniMap.tsx#L27). Read from the repository head; the version installed in the app was not compared.

**GitHub Actions graph:** each job is a box, a status icon stands to the left of the job name, lines show dependencies, and clicking opens the log ([docs](https://docs.github.com/en/actions/how-tos/monitor-workflows/use-the-visualization-graph)). No sizes or colours are published.

**Dimming unrelated nodes:** no basis found for an opacity value. **Chrome and VS Code:** no node graph found in the files opened.

### Leave as is (D)

Seven colours by node kind, colour bar at the left of a node, dimming to 20%, kind toggles with strike-through, problem badge, update flash, dashed box for a missing item.

## E. Chrome light

Baseline palette, no user colour chosen. White page.

| Part | Light value | Token and source |
|---|---|---|
| Page surface | #ffffff | surface, [L181](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L181) |
| Settings card | #ffffff, radius 8, shadow `0 1px 2px` 30% + `0 2px 6px 2px` 15% black | surface-section, [L399](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L399); [shadow](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_shared_vars.css#L110) |
| Raised strip, side panel, selected nav fill | #edf2fa* | base-container = surface 4, [L247](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L247) |
| Neutral container | #f2f2f2 | [L240](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L240) |
| Text | #1f1f1f | [L157](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L157) |
| Secondary text and icons | #474747 | [L221](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L221) |
| Separator, native | #d3e3fd | divider, [L242](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L242) |
| Row line, web pages | black 6%: #f0f0f0*; hairline black 14%: #dbdbdb* | [css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_shared_vars.css#L135) |
| Menu | fill #ffffff, text #1f1f1f, hover #f2f2f2* native, #ededed* web, line #d3e3fd | [menu](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L121) |
| Text field, native | fill #ffffff, border #c7c7c7, focus #0b57d0 | [field](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L164) |
| Text field, web | fill #e1e3e1, underline #747775 (fill and underline tokens) | [field](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L167) |
| Outline of checkbox, radio | #747775 | [L161](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L161) |
| Hover | #1f1f1f at 6%: #f2f2f2*; web pages 8%: #ededed* | [L275](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L275), [L407](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L407) |
| Pressed | 12%: #e5e5e5* | [L411](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L411) |
| Selected (tonal) | #d3e3fd, text #041e49 | [L228](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L228) |
| Selected nav text | #0b57d0 on #edf2fa* | [nav](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_chrome_color_mixer.cc#L112) |
| Disabled | text #1f1f1f at 38%: #ababab*; fill 12%: #e5e5e5* | [L298](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L298) |
| Link, accent, main button | #0b57d0, text on it #ffffff | [L121](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L121) |
| Outlined button border | #a8c7fa | [L236](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L236) |
| Error | #b3261e | [L150](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L150) |
| Infobar | fill #ffffff, text #1f1f1f, icons #474747 | [infobar](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_chrome_color_mixer.cc#L444) |
| Toast, web | fill #303030, text #f2f2f2, button #a8c7fa | [L171](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L171) |
| Toast, native | fill #062e6f, text #f2f2f2, button #a8c7fa | [L177](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L177), [toast](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L195) |
| Tab strip | #d3e3fd; window not in front #dde3e9* | header, [L252](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L252) |
| Active tab and toolbar | #ffffff | [tabs](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_tab_strip_color_mixer.cc#L23) |
| Hovered tab | #a8c7fa | [L316](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L316) |
| Inactive tab text | #474747 (contrast-adjusted at run time; expected unchanged) | [tabs](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_tab_strip_color_mixer.cc#L62) |
| Focus ring | #0b57d0 | [L287](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L287) |

Raw palette: [ref_color_mixer.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/ref_color_mixer.cc#L28).

**A neutral strip instead of the blue one.** Chrome's own "grayscale" mode uses #e3e3e3 for the tab strip and #c7c7c7 for a hovered tab ([source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L88)). The app's present light tab bar is already #e3e3e3.

**Contrast in light:** error #b3261e 6.54:1 on white; link 6.39:1; secondary text 9.29:1; field border #c7c7c7 only 1.69:1; outline #747775 4.53:1.

## F. High contrast and e-ink

### Windows and Chromium

| Rule | Source |
|---|---|
| Browsers force `box-shadow`, `text-shadow` and gradient images to none, and replace text, fill and border colours with system ones | [MDN forced-colors](https://developer.mozilla.org/en-US/docs/Web/CSS/@media/forced-colors) |
| Contrast is typically 7:1 or more | [Microsoft](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes) |
| Pages, panes, popups and bars share one background; add a border only where a boundary would be lost; 2 px for flyouts and dialogs | same page |
| Hovered, pressed and selected rows use the highlight pair; text inside must switch with it | same page |
| Grey text is for disabled content only, not for secondary text or hints | same page |
| Do not mix colour pairs, do not hard-code colours | same page |
| Chrome draws focus as an outline, 2 px, because fills are lost | [shared vars](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_shared_vars.css#L357) |
| Chrome: hovered or selected nav row = highlight fill and highlight text | [nav row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_nav_menu_item_style_lit.css#L96) |
| Chrome bookmarks: selected folder also gets an outline | [folder](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/bookmarks/folder_node.css#L92) |
| Chrome side panel: hovered row = 1 px outline; icon boxes get a border | [row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_url_list_item/cr_url_list_item.css#L81) |
| VS Code high contrast adds a border to parts: #6fc3df dark, #0f4a85 light; active #f38518, #006bbd | [base colours](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/platform/theme/common/colors/baseColors.ts#L37) |

The present e-ink theme uses grey (#444) for secondary text. That goes against the Microsoft rule if the theme is treated as a contrast theme.

### E-ink

First-party source found: [Onyx BOOX developer guide](https://github.com/onyx-intl/OnyxAndroidDemo/blob/ec512c79c0d39c1e294214d36580ce4c914bbea6/doc/Eink-Develop-Guide.md) (a demo repository; age not checked). It asks for:

1. Black and white, 16 grey levels, as the main colours.
2. No transparent layers over text or images.
3. Paging instead of continuous loading.
4. No animation, including scrolling and dragging.
5. Text at least 14 sp, bold where possible.
6. Buttons at least 36 dp in the middle, 48 dp at the edges.

reMarkable: a developer page about its drawing framework came up in search, no look guideline. Android: no official e-ink guidance came up. Both are search results, not proof of absence.

Against rule 2, the present e-ink theme mixes row fills with transparency and dims rows by opacity.

## G. Status colours on dark

Text needs 4.5:1, shapes 3:1.

| Meaning | Colour | Where Chrome uses it | On #1f1f1f | On #2a2a2a |
|---|---|---|---|---|
| Success | #6dd58c | tertiary role, [L140](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L140) | 9.06 | 7.89 |
| Success | #81c995 | "low severity" alert, [source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/core_default_color_mixer.cc#L35) | 8.42 | 7.33 |
| Success, bar | #34a853 | default fill of the web progress bar | 5.39 | 4.70 |
| Warning | #fdd663 | "medium severity" alert, icon and text, [source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/core_default_color_mixer.cc#L37) | 11.75 | 10.24 |
| Danger | #f2b8b5 | error role, [L150](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L150) | 9.65 | 8.41 |
| Danger | #f28b82 | "high severity" alert, [source](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/core_default_color_mixer.cc#L33) | 6.90 | 6.01 |
| Accent | #a8c7fa | primary role | 9.59 | 8.35 |
| Field border | #757575 | neutral outline | 3.58 | 3.12 |

Chrome has two sets: the newer role set (#6dd58c, #f2b8b5) has **no warning colour**; the older alert set (#81c995, #fdd663, #f28b82) has all three.

Present app colours, for comparison:

| Token | On #1f1f1f | On #2a2a2a |
|---|---|---|
| running #3fb950 | 6.49 | 5.65 |
| blocked #d29922 | 6.53 | 5.69 |
| danger #f85149 | 4.92 | **4.28, fails for text** |
| accent #4a9eff | 5.99 | 5.21 |

Light counterparts in the alert set: green #188038 (5.02 on white), yellow icon #f29900 (2.25, below 3:1), warning text #b06000 (4.65), red #d93025 (4.77).

## Cautions

- Sizes are from the source at the commits linked, not from a running product. Chrome sizes are from trunk; an optional 2026 refresh of the history page (side bar 262, larger pills) was left out.
- Dark values are the stable palette (#1f1f1f). The newer palette, on by default at this commit, is in section 8 of the earlier report. It changes dark only.
- Chrome's native table and tree values are constants from the code; heights that depend on the font were not measured.
- VS Code sizes given through tokens were resolved from its size table.
- Zed values are written in its own units (for example `py_3`) and converted at 4 px per step, assuming a 16 px base (unverified).
