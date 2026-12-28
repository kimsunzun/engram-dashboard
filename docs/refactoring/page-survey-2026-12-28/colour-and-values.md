# Page survey: colour tone and visual values (origin/master 6b576e2ba)

Basis labels: [measured] = script over the sources (inv.py, lit.py, con.py, dup.py in this folder); [read] = opened in this run; [inferred]. No test, build or app was run. "Would fail" comes from a Python port of the main pairs of contrast.test.ts, not from vitest. Counts exclude tests and src/lab.

## Verdict
One token system, well guarded: 98 themed tokens, each defined in all three themes, none unused; no component has a Tailwind palette colour. The missing piece is a palette layer: in dark only 2 tokens follow --bg, so a new tone means editing about 18 greys by hand, and a forgotten one mostly passes the tests. One copy has already drifted: Android's page_background is still #0A0A0A.

## 1. Inventory [measured]
- 114 custom properties in theme.css: 98 themed + 16 theme-independent (11 chat, 3 radii, 2 scrollbar). Outside it: 13 --code-* (chat.css:11-12), --rich-* (richBranding.css), 3 fonts (font.css).
- Layers: role (--bg, --text, --border, --accent, --status-*) and part (--tab-*, --caption-*, --usage-*, --graph-*, --row-*, --button-*, --band-*). No palette layer.
- Dark: 44 literal uses, 40 distinct; light 43 / 31; e-ink 31 / 7.
- 53 of 98 have the same declaration text in dark and light; 18 the same in all three.
- Same value and meaning under two names: --bg / --bg-secondary (kept on purpose, contrast.test "only the agent tree paints --bg-secondary"); --cue-blocking = --status-danger; --cue-warning = --usage-warn = --status-blocked; --usage-vendor-* = --vendor-*; --cue-edited #4daafc is nearly --accent #4a9eff.
- Tokens written through a template string (--usage-X-fill, --graph-kind-X) look unused to a grep; they are used (UsageSlot.tsx:779, GraphNode.tsx).

## 2. What a change of tone touches today
### Dark bluer or lighter
theme.css, 5 lines, 18 values:
| line | tokens |
|---|---|
| 1 | --bg --bg-secondary --surface-elevated --text --text-muted --border |
| 29 | --tab-bar-bg --tab-text-inactive |
| 40 | --chrome-inactive-fg |
| 66 | --elevated-border --field-border --button-bg --button-border --button-bg-raised --button-border-raised |
| 96 | --row-selected-bg --row-selected-inactive-bg --row-selected-muted-fg |

Copies: index.css:36 (guarded by contrast.test), TerminalSlot.tsx:16-17 (guarded by TerminalSlot.test:495), src-tauri/src/theme.rs page_background (guarded by the_page_background_is_the_themes_bg_token_in_theme_css), webview_env.rs:416 (test literal), gen/android colors.xml:4 (NOT guarded, already wrong).
Follow by themselves: --tab-active-bg, --graph-edge (from --bg); 9 more from --text; bands from --surface-elevated.
Keep the old tone on purpose or by omission: code colours chat.css:11, graph kinds :85, ANSI colours (xterm defaults), scrollbar and scrim (black/white alpha).
Simulation: only the three surfaces made blue (#1a1f2b, #252b38): 1 failing pair, --field-border on elevated 2.99 < 3; every other forgotten grey stays silent. Surfaces lightened to #2a2a2a / #353535: muted 4.17 and danger 4.05 on a hovered popup row, accent 4.45 on elevated and 4.16 on a hovered row, field line 2.59; silent: tab bar step 1.30 -> 1.14, button 1.32 -> 1.15, raised button 1.26 -> 1.08. Unfocused selection 1.19 -> 1.04, under the 1.05 of the "row states" test.

### Another accent
Dark: --accent (1), --on-accent (66, if the new one is dark), --row-selected-accent-fg, --row-selected-bg (blue-tinted #3d4654), --cue-edited (96). Light: --accent (2), --row-selected-bg #edf2fa, --cue-edited #005fb8 (97); --on-accent for a pale one. Follow: focus line, graph selection and flash, drop marks, search hit, slot ring; light also --row-selected-accent-fg. Changing --accent alone to purple, orange or green in dark: 0 failing pairs, and selected rows, links in them and "edited" names stay blue.

### A fourth theme
1. theme.css: 98 declarations in 11 blocks. 2. chat.css:11-12: 13 code colours; the selector names themes, so a new one gets none and nothing errors. 3. Rules by theme name: uiParts.css (18, mostly e-ink; one names light and e-ink: .ui-dialog-block), rowStates.css:94, chat.css del, richBranding.css, ConnectionNotice.tsx:87, ReorderHandle.tsx:179. 4. themeStore.ts:3 and :5. 5. theme.rs: enum, ALL, as_wire, from_wire, page_background (ALL and from_wire are not compiler-forced). 6. settings/registry.rs:79. 7. Texts: window_verbs.rs:113, 134; layout/commands.rs:509, 522. 8. UiPartsPage.tsx:15. 9. Own theme lists in contrast, theme, uiParts, chatCss, UsageSlot, TitleRow and bootTheme tests: a theme missing there is simply not checked. No test comparing themeStore.ts with the Rust enum was found.

## 3. Findings

### F1. Give the greys and the accent family one palette block
- Where: theme.css:1-3, 29-31, 40-42, 66-68, 96-98.
- Evidence: section 2. theme.css:47-48 already states the intent "a color preset swaps only the base tokens"; it holds for the usage tokens only.
- Change: per theme one block of anchors at the top (surfaces, grey steps, text steps, accent, accent on selection, selection fill); role and part tokens point at them. Same values, so no pixel changes. Keep --bg, --text and --surface-elevated as hex: theme.rs's test, TerminalSlot.test and chatCss.test read those literally. Literal steps rather than oklch or relative colours: contrast.test parses only hex and srgb color-mix.
- Add a test: no colour literal in theme.css outside the palette block (allow list: vendor, graph kinds, shadows, close red).
- Gain: a tone = one block per theme; a mock of alternatives = swapping one block. Size M. Risk low: compare computed values before and after; contrast.test, theme.test, chatCss.test, theme.rs test.
- Internal only. Holds whatever look is chosen. No user decision.

### F2. Android's copy of the page colour is stale
- Where: src-tauri/gen/android/app/src/main/res/values/colors.xml:4 page_background #FF0A0A0A, used by values/themes.xml and values-night/themes.xml windowBackground; MainActivity.kt pads the content away from the system bars, "the bars lie on the dark window background".
- Evidence: its comment says it is the dark --bg, which is #1f1f1f since S79. The file dates from 2026-12-27 (S75), before the merge with S79.
- Cost: start screen and bar areas darker than the page; in light and e-ink the bars stay dark by construction. [inferred from code, not seen on a device]
- Change: #FF1F1F1F and extend the theme.rs test to this file. Size S. Visible, phone only; restores ADR-0546 decision 3. No decision for the value; whether the bars follow light and e-ink is the user's.

### F3. A fourth theme or a variant: declare aliases once
- Where: the 11 x 3 blocks of theme.css; the lists in section 2.
- Change: (a) aliases equal in all three themes (18) go to one :root block; those equal in dark and light (53 in total) can be stated once with an e-ink override; (b) code colours: base on :root, dark overrides; (c) tests import one theme list, and a Rust test compares UiTheme::ALL with themeStore.ts.
- Gain: a variant of dark needs its palette, not 98 lines. Size M, best with F1. Risk: contrast.test rootOf, theme.test and UsageSlot.test read the per-theme blocks and must learn the :root block; row-selected-look redefines tokens lower down and is not affected.
- Internal only. Do (a) and (b) only if themes or variants are really wanted; (c) is worth it anyway.

### F4. One meaning, two colours: "it failed"
- Amber (--cue-warning): PresetEditor.tsx:434-473 (save, read, check failed), EditorSection.tsx:43 FIELD_ROW_FAILURE, AgentTargetEditor.tsx:364-374, DetailFlyout.tsx:244, 547, LibraryDetailPane.tsx:201, 314, 510, LibraryListPane.tsx:718, UnsavedDrafts.tsx:169-198, LibraryTreePane.tsx:300. Red (--status-danger): RestoreModal.tsx:102, peerUi.tsx:184, 468, ConnectionNotice.tsx:97, .ui-field-error, .ui-settings-error, chat errors.
- docs/conventions/failure-reporting-conventions.md: a search for colour words found no rule.
- Names mislead too: --status-blocked is amber and mostly means "warning"; --cue-blocking is red. "Blocked" is amber in the agent tree (statusGlyph.ts:124, 251; ADR-0173) and red in the preset problem list (ProblemList.tsx:28).
- Change: now, rename --status-blocked to --status-warning (10 direct uses outside theme.css plus aliases, rowStates.css, tests). Later, one colour for "failed" in the shared failure line. Size S + S.
- Rename internal only; the colour is visible and the user's: red everywhere, or amber where the user's work is still safe?

### F5. Dimming by opacity has seven strengths and no token
- Where: 0.4 uiParts.css:373, 407, 659; 43% text mix uiParts.css:120, 191, 264, 445; 0.5 --row-dimmed-opacity, LayoutLeaf.tsx:351, RichSlot.tsx:473-474; 0.55 referenceGraph.css:176; 0.6 AgentList.tsx:444, ReorderHandle.tsx:179; 0.65 uiParts.css:124; 0.2 --rg-dim-opacity.
- Cost: disabled is said in two ways (0.4 and 43%); e-ink needs an exception at each place, and T-340 (4) lists places that lack one.
- Change: --disabled-opacity / --disabled-text and --waiting-opacity beside --row-dimmed-opacity, e-ink = 1. Size S. Same values = internal; closing the T-340 places is visible on e-ink only.

### F6. Type sizes and monospace fonts are not in the system
- Sizes: 86 px literals, 12 values: 8, 9, 10 (8), 11 (7), 12 (26), 12.5 (4), 13 (27), 13.5, 14 (7), 15.5, 16, 20. 12.5, 13.5 and 15.5 are the settings and field text of uiParts.css and look intended (the drawn Chrome page).
- Mono: --font-terminal (Cascadia Code), --font-code (Fira Code; library file view) and Tailwind's --font-mono (chat code, IDs, .ui-input mono), never set by us. Fira Code is not a Windows font [from memory], so the file view probably falls to the generic monospace. chat.css:138 repeats Tailwind's stack as its fallback.
- Change: --text-* steps for caption, small, body, title; --font-mono defined in font.css. Size M (sizes), S (font). Sizes internal if values stay; one mono font is visible. Wait for the rework: sizes are likely to change there, on the phone above all.

## 4. Other bypasses [measured]
- Hex outside theme.css is only code colours, terminal, mascots (#c97b5c, #10a37f twice: CodexMascot.tsx:36 and richBranding.css:26, tied by a comment only), and fallbacks.
- Radii: 37 of 62 use the tokens; the rest are 2, 4, 6, 9, 10 px, pills and circles. TabBar.tsx:636 '6px' and dragImage.ts:19 '10px' equal tokens.
- Durations: a handful, local, no system needed. z-index: another investigator's.
- contrast.test's "requests card" pair (12% of --status-blocked) guards a fill I could not find in any shipped file: probably stale.

## 5. Contrast [measured]
contrast.test.ts covers over 80 pairs per theme at 4.5 / 3; not run here. Pairs outside it or under the floor:
| pair | dark | light | e-ink | |
|---|---|---|---|---|
| disabled text 43% on page | 3.69 | 2.66 | 3.14 | disabled, exempt in WCAG |
| disabled menu row 0.4 | 3.23 | 2.45 | n/a | exempt |
| dimmed row, text / muted 0.5 | 4.50 / 2.79 | 3.23 / 2.52 | not dimmed | muted text in a dimmed row is readable content |
| waiting agent 0.6 | 5.86 | 4.38 | T-340 | just under |
| tab text, inactive window | 4.49 | 3.08 | 7.80 | declared intended (theme.css, 3:1) |
| slot focus ring, accent 40% | 2.04 | 1.94 | 2.85 | intended (ADR-0168) |
| scrollbar thumb | 2.20 | 1.99 | 2.23 | not declared |
| card edge / button fill / divider | 1.15 / 1.32 / 1.45 | 1.00 / 1.12 / 1.32 | lines | intended (R34, ADR-0546) |
| graph node dimmed 0.2 | 1.80 | 1.51 | 1.61 | intended dimming; T-340 (7) |
| terminal ANSI red / blue / magenta | 2.80 / 2.78 / 2.50 (were 3.36 / 3.34 / 3.01 on #0a0a0a) | same | same | side effect of S79; what a CLI prints in basic ANSI colours only |
Code colours all pass, tightest 4.50 (comment on the light codex block).

## 6. Shell and page
theme.rs page_background holds --bg per theme and a test keeps it equal. Window caption buttons are HTML with tokens; caption_style.rs holds no colour. tauri conf files and index.html: none. Tray and OS dialogs: the OS's look. Android: F2.

## 7. The user's decisions
Failure red or amber (F4) · phone bars follow light and e-ink (F2) · terminal stays dark in light and e-ink, and its ANSI palette (R27: no decision exists) · one mono font (F6) · whether more themes or variants are wanted (scope of F3).

## 8. Fine
Selected-row token redefinition (rowStates.css) · vendor and graph-kind literals (own hues on purpose, ADR-0145 for the mascot) · codex tint · three warning or running aliases per part (cheap, let a part differ) · first-paint chain shell -> init script -> index.css.

## 9. Not looked at / unverified
No screen seen, no test run; Tailwind's emission of --font-mono unverified; the Android effect unverified on a device; spacing values counted only (217 utilities, Tailwind's scale, few odd ones); src/lab; icon and tray image colours.
