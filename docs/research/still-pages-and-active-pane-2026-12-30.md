# S100 research 2: a page that keeps still, the active pane, a word beside a name

2026-12-30. For T-382, T-383, T-384 and the TRD (draft 3). All outside sources were opened on 2026-12-30, on each project's main branch or official page. Nothing was run: heights are calculated from `uiParts.css`, one line per text, and are not measured.

## Answer

| Point | Recommendation | Main basis | Who decides |
|---|---|---|---|
| T-384, texts | A state gets a place that is always there and is as tall as its longest text. Only the words change. Daemon text of unknown length gets one line with an ellipsis, whole in the tooltip and the Edit dialog. | User decision; Angular Material reserves one line by default | Decided. The way to build it is ours |
| T-384, page-wide bar (TRD A1) | Do not insert a bar. The card of the switch "Connect with other PCs" becomes the notice: same card, same height, other words, tint and button. | User decision ("only the words in it change"). No surveyed product reserves the place | **User, with a mock**: it changes what the TRD mock showed |
| T-384, rows that come by themselves | PCs nearby: a box of fixed height with its own scroll. Asking PCs, phones and requests: one row that is always there, with counts and [Review…], which opens a dialog. | ChromeOS pairing list, 200 px with its own scroll. The always-there row has no direct precedent | **User, with a mock**: it changes R31 |
| T-382 | A neutral 1 px line, `#737373` in dark, only while the tab shows two or more content slots. | Blender: neutral line. Blender, kitty, Windows Terminal: no line with one pane | **User, with a mock** |
| T-383 | Symbol, name, then "Starting…" right after the name, dimmed. In a narrow tree the word is cut first, then the name. | VS Code tree description, JetBrains location text | Decided; the cutting order is new |

Later, 2026-12-30: for rows that come by themselves the user rejected both forms, the box and the always-there row; such rows are plain lists and may move the page (ADR-0592).

---

## 1. T-384: a page that keeps still

### How products do it

| Way | Who | What the source says | Keeps length and scroll bar? |
|---|---|---|---|
| Reserved line | Angular Material | `subscriptSizing` is `fixed` by default: it reserves "space for one line of hint/error text". With `dynamic`, "layout shifts will occur when hint/error text changes" ([form-field.ts](https://github.com/angular/components/blob/main/src/material/form-field/form-field.ts)) | Yes, for one line |
| Reserved space in general | web.dev | "layout shifts can be avoided by reserving the space"; content that comes without a user interaction is to be avoided. Shifts within 500 ms of an interaction count as expected ([Optimize CLS](https://web.dev/articles/optimize-cls)) | Yes |
| State word in a place that is always there | Syncthing | The state stands at the right of the device's heading, which is always there; the details are in a panel that opens ([index.html](https://github.com/syncthing/syncthing/blob/main/gui/default/index.html), `panel-status`) | Yes |
| The same, agent product | VS Code agent sessions | The second row of a session always exists; its text becomes "Working...", "Needs input" or "Failed" ([agentSessionsViewer.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/chat/browser/agentSessions/agentSessionsViewer.ts)) | Yes for these words. The same list lets an approval row change the item height |
| Over the content | Windows (Win32 guide) | "Balloons don't require available screen space or the dynamic layout that is required to display in-place messages" ([Error messages](https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error)) | Yes |
| In the flow | WinUI InfoBar, PowerToys | "will take up space in your layout"; a tall one "could dramatically alter the layout", and one that comes and goes quickly may confuse ([InfoBar](https://learn.microsoft.com/en-us/windows/apps/design/controls/infobar)); [MouseWithoutBordersPage.xaml](https://github.com/microsoft/PowerToys/blob/main/src/settings-ui/Settings.UI/SettingsXAML/Views/MouseWithoutBordersPage.xaml) has it between groups | **No** |
| Scroll anchoring | CSS, Chromium | Moves the scroll position to make up for a change outside the view. Suppressed while the scroll offset is zero ([CSS Scroll Anchoring](https://drafts.csswg.org/css-scroll-anchoring/)) | **No**: the view stays, the length changes |

Scroll anchoring is therefore not the fix. Our panel does not turn it off (no `overflow-anchor` in `src`), and the user still saw the bar grow.

### Where a bar for a page-wide cause sits

| Place | Who | Effect |
|---|---|---|
| Inside the scrolled content | PowerToys, WinUI's vertical-stack example | Page longer, everything below moves |
| A strip at the top of the view or window | GNOME: "a strip along the top of a view" for persistent states ([Banners](https://developer.gnome.org/hig/patterns/feedback/banners.html)); VS Code: a window part of its own, 26 px when visible and 0 when not ([bannerPart.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/banner/bannerPart.ts)) | Page length stays, but the visible area shrinks, so the scroll bar's thumb still changes |
| Over the content | No page-wide example found | Nothing moves, but it covers settings |

**None of them meets the user's rule as it stands.** The three ways that do:

| | Form | Gain | Cost |
|---|---|---|---|
| **A (recommended)** | The switch card is the notice. Title stays; its two description lines (today `switchLine`, `switchHow`) become the title and cause of the block; at the right the button, then the greyed switch; warning tint | No new space; the switch's value stays readable; one place, as TRD D3 wants | Not seen when scrolled down (the same as the TRD's bar). The cause must be short. The button needs its width reserved |
| B | A page head above the scrolled part, always there, for example the page title; it turns into the notice | Seen at every scroll position | About 50 px gone for good on the page; all tabs need it to match |
| C | The TRD's bar in the flow | Nothing to redraw | Breaks the decided rule. The 1 s delay stops the flash, not the shift |

### Lists that get rows by themselves

| Product | Form |
|---|---|
| ChromeOS, pairing | Found devices are in the pairing dialog, in a box with `height: 200px` and its own scroll ([bluetooth_pairing_device_selection_page.html](https://github.com/chromium/chromium/blob/main/ash/webui/common/resources/bluetooth/bluetooth_pairing_device_selection_page.html)). The box itself is shown only when there is a device; the dialog's body has a fixed height |
| LocalSend | An empty list shows a dimmed placeholder shaped like a device row, so the first device takes its place; more devices make the page longer ([send_tab.dart](https://github.com/localsend/localsend/blob/main/app/lib/pages/tabs/send_tab.dart), [placeholder](https://github.com/localsend/localsend/blob/main/app/lib/widget/list_tile/device_placeholder_list_tile.dart)) |
| Syncthing | Each asking device gets a panel at the top of the page; everything moves down ([index.html](https://github.com/syncthing/syncthing/blob/main/gui/default/index.html), "New Device") |

Products split, and Syncthing, the closest one, does what the user rejected. A badge alone was not found for this in the sources read.

### One technique for every place whose words change

Put all texts the place can have in the same grid cell and hide all but one with `visibility: hidden`. A hidden box "still affects layout as normal" ([MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/visibility)), so the cell is as tall as the longest text at every window width and in both languages. A fixed pixel height fails here: the window goes down to 580 px and the lines wrap. It suits our own texts only, not daemon text.

Also set `scrollbar-gutter: stable` on `PANEL` in `SettingsSlot.tsx`: a classic scroll bar takes width only when it is there, which can re-wrap lines ([MDN](https://developer.mozilla.org/en-US/docs/Web/CSS/scrollbar-gutter)). This is an addition, not the fix.

### Every moving part of our page

Unit heights: description or note line 18 px; row with name and one description line 63 px; name-only row 44 px; line between rows 1 px; group gap 28 px and head 33 px. A group that appears with one normal row is therefore **124 px**. "Self" = without an act on this page (the link, the daemon, another PC, an agent, another window, a timer).

| # | Part (source) | What makes it change | Self? | Height | Proposal | Basis |
|---|---|---|---|---|---|---|
| 1 | Relay hint in a PC row, `pc-relay-hint` (`otherPcs.tsx`) | That PC goes offline while the relay is off | Self | +18 per offline PC | Remove from the row. One line that always stands in the Relay server row | Decided, T-384; changes R31 |
| 2 | Turn-on hint, `pc-turn-on-hint` (`otherPcs.tsx`) | `pcsMayLink` is false: switch off, every method off, or the endpoint not `up` | Self | +18 | Remove. TRD A4's line takes a place that is always there (row 20) | Decided, T-384 and T-377 |
| 3 | State line of a PC (`PcState`) | Connected, disconnected with time, "Connects once {name} has added this PC too" | Self | 0, or +18 when it wraps | One line, ellipsis; whole in the tooltip and Edit dialog | Syncthing; R36 |
| 4 | Warning of a PC (`pc.warning`; two duplicate-identity texts, English) | The daemon sees two running copies | Self | +18 or more | Take the state line's place, amber dot, short sentence of the page; whole text in the Edit dialog | Syncthing |
| 5 | Endpoint error in both switch rows (`linkError`) | The bind or a server address fails | Self | +18 or more in each | Take the place of the second description line. TRD A3's sentences are known, so they fit the shared cell; an unknown error: one line, tooltip | Decided rule |
| 6 | Page bar, planned (TRD A1) | `state` is a block | Self | about +100 (title and 1 – 2 sentences, padding, gap) | Form A above | Decided rule |
| 7 | State row in This PC | `state` is not `ready` | Self | +45 | Goes with TRD A1 | TRD |
| 8 | System questions in This PC | The list changed outside; adopt | Self | One card, several lines | Goes into the dialog with TRD A1 | TRD D4 |
| 9 | "Make a new ID key" row | `NO_REGENERATE` states | Self | −64 | Keep the row, greyed | C64: greyed, values readable |
| 10 | Name row and Connection methods | `state.network` is null | Self | Whole group | Keep them, greyed and empty | As 9 |
| 11 | PCs asking to connect (`knocks.tsx`) | A PC asks; it is answered or evicted | Self | +124, then +64 each | One always-there group "Waiting for your answer", one row of fixed height: "No one is waiting." or counts and [Review…]; the rows are in the dialog | Decided rule; **no direct precedent** |
| 12 | Phones asking | The same | Self | +124, then +64 each | Same row, own count | As 11; R35 is about nearby PCs and stays |
| 13 | Requests to confirm | An agent asks | Self | More than +124 (IDs, consequence, notes) | Same row, own count. The approval popup exists already | As 11 |
| 14 | "Put off" line on a card | "Later" was chosen, also in another window | Self | about +27 | In the dialog | As 11 |
| 15 | Answered card, kept 3 s (`ANSWERED_MS`); an ignored row kept until the reply, at least 1 s | A timer after the person's answer | Timer | −64 or more, later than the act | In the dialog | As 11 |
| 16 | PCs nearby | Devices come and go | Self | +19 for the first (44 to 63), then +64 each | Box of fixed height, two rows = 127 px, own scroll; the empty and "off" texts stand in it | ChromeOS |
| 17 | "May be stale" line, `pc-read-failed` | A read of the state fails | Self | +32 at the very top | Take the switch card's place as in form A, or a tooltip on it | Decided rule |
| 18 | Loading, then the page | First answer of the daemon | Self, once | Whole page | Leave: nothing can be read or pressed before it | web.dev treats loading apart; our choice |
| 19 | Phone relay hint in the Relay row | Phone access on and the relay off | Act here, or another window | +18 | Join it with 1 in one line that is always there: "Needed when the other PC or phone is on another network." | T-384 |
| 20 | Grey-group lines, planned (TRD A4) | The switch, also from another window | Mostly act | +18 under Other PCs; 0 for the methods note, which is swapped | Other PCs: a line that always stands and is always true: "PCs connect while “Connect with other PCs” and a connection method are on." Nearby: inside its box. Methods: shared cell | T-384: "a hint is either always there or outside the flow" |
| 21 | Busy sign in a switch (`BusySwitch`), "…ing" labels (`daemonWait.tsx`, after 1 s) | A press that waits | Follows an act | 0; it takes width and can wrap the controls in a narrow window | Reserve 16 px for the spinner; give the button the width of its longer label | web.dev; ours |
| 22 | Error under a switch or a method | A refusal, or no answer | Follows an act, may come seconds later | +18 or more | See below | |
| 23 | Error under a field (`SentField`) | The same; the Name while typing | Act | +23 | In the help line's place, for every problem and not only `bad_value` | C67; Angular Material |
| 24 | "Could not copy" beside a button (`CopyButton`), and under Other PCs | A press; with TRD A6 it goes after 1.5 s | Goes by timer | about +28; +18 | Put it in the button's label place, as "Copied" is | C66 (GitLab) |
| 25 | Outcome lines: Remove, new key, "not saved" (`RemovalNotice`, `NoticeLine`) | An act; it stays after that | Act | +18 or more | Leave | Not reached by the rule |
| 26 | Second press of "Start fresh" (`ConfirmButton`) | A press; goes after 4 s | Goes by timer | +20 or more | In the dialog with TRD A1 | TRD |
| 27 | Listed PCs and phones | Add or Remove, here or by an allowed agent or another window | Act of someone | 64 each | Leave: these are entries, not a state | Our reading of the rule |

**Other tabs.** General and Agents: only a refusal line after a press (as 22). The phone's own page has the same kind of parts: the state with its cause, `id_changed`, `phone-problem`, [Ask now], "may be stale". The decision covers "every settings page", so they need the same treatment. They are outside the TRD's scope.

### Do error lines after a press fall under the rule?

- **By its words, no.** The user spoke of a state that changes by itself. web.dev also excludes shifts within 500 ms of an interaction.
- **But ours often come later.** The busy label itself waits 1 s, and a missing answer takes the whole deadline. Some lines also leave by themselves (rows 15, 24, 26, and a held-back line once another field has landed).
- **Windows advises against in-place errors here:** "Don't use in-place errors for settings that are immediately committed" ([Error messages](https://learn.microsoft.com/en-us/windows/win32/uxguide/mess-error)). Our settings are (R33).
- **Proposal:** a line that takes the place of the help or description line, in a shared cell for our texts. A refusal with daemon detail shows the page's sentence and has the detail in the tooltip. If the user does not want this extension, only rows 15, 24 and 26 must change.

### Changes for the TRD

1. A1: replace the bar above the first group by form A, or ask with a mock of A and B.
2. A4: the line under Other PCs must not depend on the switch; PCs nearby gets its box.
3. A3: every sentence goes in the place of an existing line, not under it.
4. A6: "Could not copy" takes no new line.
5. Tests: the page's `scrollHeight` is the same in every link state, block state and with 0, 1 and 5 asking and nearby PCs, at 970 and 580 px, en and ko. This needs a real browser: jsdom has no layout.

---

## 2. T-382: the active pane

### What others do

| Product | Mark | Values | Others dimmed | One pane |
|---|---|---|---|---|
| Windows Terminal | Border | 2 px on each side that touches another pane; Windows accent colour; others `#2e2e2e` dark, `#e8e8e8` light ([Pane.cpp](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalApp/Pane.cpp), [TerminalPage.cpp](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalApp/TerminalPage.cpp), [App.xaml](https://github.com/microsoft/terminal/blob/main/src/cascadia/TerminalApp/App.xaml), [docs](https://learn.microsoft.com/en-us/windows/terminal/panes)) | No | No border. A zoomed pane has one all round |
| VS Code | The title: the active tab | Top line `#0078D4`, in other groups `#2B2B2B` ([dark_modern.json](https://github.com/microsoft/vscode/blob/main/extensions/theme-defaults/themes/dark_modern.json)). Its text: white, in other groups 50 % by the colour's default ([theme.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/common/theme.ts)). No frame around the group; an empty focused group has a 1 px outline | Off by default; the setting gives opacity 0.75 ([setting](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/accessibility/browser/accessibilityConfiguration.ts)); empty groups 0.5 ([css](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/browser/parts/editor/media/editorgroupview.css)) | The tab line stays. No outline for the last empty group: "never show outline for empty group if it is the last" |
| tmux | Pane border | One character; theme green, others theme light grey ([options-table.c](https://github.com/tmux/tmux/blob/master/options-table.c)) | No (`window-active-style` = default) | Not read |
| kitty | Border | 0.5 pt; `#00ff00`, others `#cccccc` ([docs](https://sw.kovidgoyal.net/kitty/conf/)) | No (`inactive_text_alpha` 1.0) | None: "only when more than one window is visible" |
| Ghostty | Dimming | Others at opacity 0.7 over the background colour ([Config.zig](https://github.com/ghostty-org/ghostty/blob/main/src/config/Config.zig)) | **Yes** | Nothing to dim |
| WezTerm | Dimming | Brightness 0.8, saturation 0.9 ([docs](https://github.com/wezterm/wezterm/blob/main/docs/config/appearance.md)) | **Yes** | Nothing to dim |
| Warp | Triangle at the top-left corner; dimming can be turned on ([docs](https://docs.warp.dev/terminal/appearance/pane-dimming)) | Colour and amount not given | Optional | Not stated |
| Zed | Nothing by default | Border 0.0 px and inactive opacity 1.0; both can be set ([default.json](https://github.com/zed-industries/zed/blob/main/assets/settings/default.json), [pane_group.rs](https://github.com/zed-industries/zed/blob/main/crates/workspace/src/pane_group.rs)) | Optional | Drawn only in a split |
| Blender | Neutral line | 1 device px, white at 16 % (`#ffffff2a`); others white at 8 % (`#ffffff15`) ([theme](https://github.com/blender/blender/blob/main/release/datafiles/userdef/userdef_default_theme.c), [screen_draw.cc](https://github.com/blender/blender/blob/main/source/blender/editors/screen/screen_draw.cc)). Follows the mouse, not the keyboard | No | None in a window with one editor and no global bars |

**Where they split:** terminals that draw a line use a strong colour; Ghostty and WezTerm dim instead; editors with titles mark the title; Blender is the only neutral line found. **Where they agree:** those that say anything about one pane draw no frame for it. iTerm2 can also dim inactive panes ([docs](https://iterm2.com/documentation-preferences-appearance.html), default not stated).

### Ours today

- `LayoutLeaf.tsx`, `data-slot-focus-ring`: 1 px inside the slot, `--accent` `#4a9eff` at 40 %. On `#1f1f1f` this shows as `#305279`, **2.05:1**. Every slot also has a 1 px `--border` line, `#3a3a3a`, 1.45:1.
- The ring is drawn for `isFocused` alone. It does not check whether the slot is a content slot, or how many slots there are. That fits what the user saw on the settings window, although the comment there says control slots have no ring. How such a slot becomes the focused one was not traced.
- ADR-0066 rejected 40 % as too weak and cites user complaints about weak marks in VS Code and JetBrains. A quieter colour must therefore not be a weaker one.

### Three alternatives (dark)

| | Active slot | Other slots | Contrast on `#1f1f1f` | After | What the keyboard user loses |
|---|---|---|---|---|---|
| **1 (recommended)** | 1 px `#737373` (`--grey-field-line`), full strength | As today, `#3a3a3a` | **3.48:1** | Blender, made stronger | The colour as a cue: the line is told apart by brightness only. Against the other slots' line it is 2.4:1 |
| 2 | No line | `#1f1f1f` at 25 % over the slot: text `#b9b9b9`, muted `#878787` | Text 8.4:1, muted 4.59:1 | VS Code's setting (0.75), Ghostty (0.7) | With the focus in the tree, which slot "Open" uses shows only by what is not dim; two empty slots hardly differ. Everyone else loses legibility in the agents they are only watching |
| 3 | 2 px `#4a9eff` along the top edge only | As today | 5.99:1 | VS Code's active tab | Little: the strongest cue. The slot's outline is not shown, and it stays blue, which the user dislikes |

**Recommendation: 1.** It is not blue, it takes no legibility from watched agents, and it is clearer than today's line (3.48 against 2.05). It passes the 3:1 that WCAG asks of parts needed to recognise a state ([1.4.11](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html)).

**When to draw it:** only while two or more content slots are visible in the tab. With a tree and one agent there is nothing to tell apart, and a slot that fills the tab is alone. In those cases the ring no longer tells a keyboard user whether the focus is in the tree or in the slot; it does not today either, because it stays on the last content slot (R45). The caret and the list's focus line say that.

**Other themes:** light has `#747775` in the same token (4.53:1 on white). e-ink needs its black line. ADR-0066 decision 4 has to be amended in any case: the code already departs from it.

---

## 3. T-383: "Starting…" beside the name

| Product | State | Place of the word | Narrow |
|---|---|---|---|
| VS Code, tree items | An icon, and a description "rendered less prominent" ([vscode.d.ts](https://github.com/microsoft/vscode/blob/main/src/vscode-dts/vscode.d.ts)) | Right after the name; opacity 0.7, 0.9 em, 0.5 em gap ([iconlabel.css](https://github.com/microsoft/vscode/blob/main/src/vs/base/browser/ui/iconLabel/iconlabel.css)) | Name and description share one box that is cut at its end, so the description goes first (read from the CSS) |
| VS Code, agent sessions | The icon at the left changes to a spinner | "Working..." in a second row ([agentSessionsViewer.ts](https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/chat/browser/agentSessions/agentSessionsViewer.ts)) | The name is not affected |
| JetBrains trees | — | Location text, "usually displayed as grayed text next to the item name" ([ItemPresentation.java](https://github.com/JetBrains/intellij-community/blob/master/platform/core-api/src/com/intellij/navigation/ItemPresentation.java)) | Not read |
| Zed, contacts | A dot on the avatar shows busy | "Calling…" at the right end, muted, in place of the ⋯ button ([collab_panel.rs](https://github.com/zed-industries/zed/blob/main/crates/collab_ui/src/collab_panel.rs)) | Not established |
| Syncthing | — | State at the right end of the heading ([index.html](https://github.com/syncthing/syncthing/blob/main/gui/default/index.html)) | The word goes, an icon stays |

**Split:** right after the name (VS Code, JetBrains) or at the right end (Zed, Syncthing). **Agreement:** no product read puts a word between the symbol and the name.

**Recommendation**

- Order: symbol (turning) · ⚠ · name · "Starting…" · error at the right end.
- Right after the name, not at the end: the right end belongs to the row's error (`ROW_ERROR_STYLE`), and VS Code's trees are the closest known case.
- **Narrow tree: the word is cut first, the name keeps what it had.** Otherwise the name would shorten at the start and grow back at the end, a smaller form of what the user reported. Nothing is lost: the symbol turns and the row's tooltip already says "Starting…".
- In `AgentList.tsx`: while the cue shows, the name `flex: 0 1 auto` (today `flex: 1`); the word after it `flex: 1 1 0; min-width: 0`, with overflow hidden, ellipsis and nowrap. The word then gets only the space the name leaves.
- PRD OD8 ("row cue ⟳ “Starting…” on the item") names no side, so it needs no change.
- Found on the way: the row is at 60 % opacity while waiting, so the word shows as `#727272`, 3.43:1, at 10 px. Below 4.5:1. Left as it is; to be listed for the user.

---

## Not verified

- No product was run and no screenshot was opened; the table of pane marks is from source and documents.
- Our heights are calculated, not measured. Real pages wrap more in narrow windows.
- **Unreal, Visual Studio, JetBrains (active pane):** no source with values was found or opened. Unreal's need an account.
- Warp: colour, dimming amount, and one pane. tmux: one pane. iTerm2: the default.
- GNOME Bluetooth and Wi-Fi panels: the layout files did not load, so they are not used here.
- That WebView2 shows classic scroll bars that take width: assumed from the user's screenshots as described in T-384, not tested.
- Whether `endpoint` leaves `up` for a moment at each restart, which would flash row 2: likely from `pcsMayLink`, not traced in the daemon.
- For the always-there row with [Review…] and for a reserved place for a page-wide bar: convention unverified. Looked at PowerToys, Syncthing, LocalSend, ChromeOS, GNOME's guide, WinUI and VS Code.
