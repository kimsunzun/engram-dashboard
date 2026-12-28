# Open UI choices: what other products do (2026-12-28)

- **Status:** light survey, 1 research worker, no cross review. The user decides each item; nothing here is decided.
- **Date:** 2026-12-28. Every linked source was opened that day. Code links are pinned to the commit read. Code was read, not run: no product was started, so what a screen looks like is inferred from source or an official page.
- **Order of checking:** `docs/conventions/` rules, the app's existing screens, `docs/research/` reports, then outside sources.
- **Confidence:** certain = source code or first-party page read; likely = one step of inference from it. "Unconfirmed" = memory only.

## Summary

| # | Question | Verdict | Proposed default |
|---|---|---|---|
| 1 | Terminal during a drag | Products split; rule: none | Rows at once, columns 100 ms after the last change (VS Code) |
| 2 | Popup in a low window | R18 settles size and scrolling, not the title row | Start below the title row |
| 3 | Field with an error, no colour | Principle settled (theme rule, R14); the form is open | Error icon in front of the error line |
| 4a | Cover over a terminal, no see-through | See-through ruled out (C30, ADR-0546 decision 8); the replacement is open | Symbol on a solid bordered card, screen left as it is |
| 4b | Unrelated graph nodes, no fading | Same | Mark the related nodes with a heavier line, leave the rest plain |
| 5 | Row between creation and confirmed start | **Settled by an existing screen** (agent tree, double-click start) | The same "Starting…" cue |
| 6 | Error mark after the cause is gone | Two families, by what the mark means | A launch-block mark goes when a re-check passes; a failed run's mark stays until the next start |
| 7 | Focus on coming back to a tab | Convention clear | Back to where it was |
| 8 | Agents after the background service restarts | Agent apps lean to resuming; reverses a user decision of 2026-07-09 | Reopen those that were running, with a setting |
| 9 | Focus after a pick that fills a slot | Convention clear | Into the slot just filled |
| 10 | Slow viewer that keeps reading | Few limits exist, and they protect other viewers | No time limit while it makes progress |

## 1. Terminal while a divider or window edge is dragged

**Rules and screens:** no rule. Today (`src/components/slot/TerminalSlot.tsx`) both rows and columns re-lay out on every size change, and the console is told 50 ms after the last one. So the letters and the console disagree during the drag.

| Product | Letters: rows | Letters: columns | Console behind it | Source | Confidence |
|---|---|---|---|---|---|
| Superset (agent app, xterm.js) | after 75 ms rest | same | told right after the re-layout, if the size changed | [terminal-runtime.ts:220-300](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/apps/desktop/src/renderer/lib/terminal/terminal-runtime.ts#L220-L300) | certain |
| VS Code | at once | 100 ms after the last change once the buffer has 200 lines; at once below that | told together with each of the two | [terminalResizeDebouncer.ts:11-88](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/contrib/terminal/browser/terminalResizeDebouncer.ts#L11-L88), [terminalInstance.ts:841-865](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/contrib/terminal/browser/terminalInstance.ts#L841-L865) | certain |
| Windows Terminal | at once | at once | told in the same step, only when rows or columns changed | [ControlCore.cpp:1337-1395](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/TerminalControl/ControlCore.cpp#L1337-L1395) | certain |
| WezTerm | at once | at once | each tab is resized in the same step | [resize.rs:23-70](https://github.com/wezterm/wezterm/blob/5bd1a6af071cb65279e1bd0bd2aa2b455adb0050/wezterm-gui/src/termwindow/resize.rs#L23-L70) | certain (what happens behind `tab.resize` not read) |
| Tabby (xterm.js) | live, at most every 32 ms | same | at most every 100 ms | [xtermFrontend.ts:338-374](https://github.com/Eugeny/tabby/blob/4f0654da4b95ed5b68a34abd09e15d268535c82d/tabby-terminal/src/frontends/xtermFrontend.ts#L338-L374), [baseTerminalTab.component.ts:726-734](https://github.com/Eugeny/tabby/blob/4f0654da4b95ed5b68a34abd09e15d268535c82d/tabby-terminal/src/api/baseTerminalTab.component.ts#L726-L734) | certain |
| Hyper (xterm.js) | after 500 ms rest | same | with the re-layout | [term.tsx:480-490](https://github.com/vercel/hyper/blob/890a332ed9c35ed87343647d3ec6611b8045b157/lib/components/term.tsx#L480-L490) | certain |
| iTerm2 | set with each size it is given | same | at most every 200 ms; only the newest size waits | [WinSizeController.swift:214-245](https://github.com/gnachman/iTerm2/blob/7eacc6e434946f904e5fa4d6a286ede484f15085/sources/Tasks/WinSizeController.swift#L214-L245) | certain for the console; likely for the letters |
| kitty | not read | not read | asked 0.1 s after the last change; where the OS reports the end of a drag, at the end or after a 0.5 s pause | [definition.py:2141-2158](https://github.com/kovidgoyal/kitty/blob/d6fd641d24725a6bf20475bc08aa771ca3f1b853/kitty/options/definition.py#L2141-L2158) | certain |
| Ghostty | not read | not read | gathered over 25 ms | [Thread.zig:27-34](https://github.com/ghostty-org/ghostty/blob/dfee099cf7a4b4f229bc9ecb1a258bc36c6f2a52/src/termio/Thread.zig#L27-L34) | certain |

Rows and columns are treated apart only in VS Code; its reason in the code is that "vertical resize is cheap and horizontal resize is expensive due to reflow".

**Recommendation: VS Code's way.** It uses the same terminal library, runs on Windows, and is the one the user knows. Superset's single 75 ms delay is the simpler alternative.

**Cost here:** small, in `TerminalSlot.tsx` and its tests. One thing to watch: ADR-0562 relies on a size being sent only after 50 ms at rest (a paused Windows terminal takes 683 resizes, then the next one waits). Rows may be drawn at once, but keep the 50 ms before telling the console, or check that number again. Whether this helps T-348 (overwritten lines after a resize) is unknown.

## 2. A small popup in a very low window

**Rules and screens:** R18 says a popup stays on screen, is capped at the window size and scrolls inside. It does not mention the title row. The shared `FloatingLayer` uses the whole window by default, so today's menus may cover the title row too. R15 keeps the title row usable under a dialog. The usage popup is not on the shared part yet (T-340 (2)).

| Product | What it does | Source | Confidence |
|---|---|---|---|
| VS Code menus and popups | Never over the window buttons if it can be avoided: (1) pushed below the title row if it fits there, (2) else moved sideways clear of the buttons, (3) else as low as possible, and only then may it cover them. The rest of the title row may be covered | [windowControlsOverlay.ts:36-112](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/base/browser/ui/contextview/windowControlsOverlay.ts#L36-L112), used in [contextview.ts:685-697](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/base/browser/ui/contextview/contextview.ts#L685-L697) | certain |
| Windows (WinUI flyouts) | A property says whether a flyout must stay inside the app's area; the pages opened give no rule for the title bar | [ShouldConstrainToRootBounds](https://learn.microsoft.com/en-us/uwp/api/windows.ui.xaml.controls.primitives.flyoutbase.shouldconstraintorootbounds), [Flyouts](https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/flyouts) | certain that the pages are silent |

VS Code's rule applies where the system draws the window buttons over its page. Ours are drawn by the page, so a popup really hides them.

**Recommendation: start below the title row and scroll inside (R18).** This is VS Code's first step; with inner scrolling the later steps are not needed.

**Cost here:** small. Move the usage popup to `FloatingLayer`, which already takes a `boundary`, and pass the area under the title row. Doing it for every menu is a separate, wider change.

**Unverified:** agent apps were not checked for this; Chrome and Slack neither.

## 3. A field with an error, without colour

**Rules and screens:** the principle is settled. `theme.css` says "e-ink separates by shape, not color", and R14 tells severity by icon shape there (octagon = danger). Which mark a field gets is not settled. Today the border and the error line only change colour, so in e-ink both look normal (T-340 (6)).

| Source | What it says or does | Link | Confidence |
|---|---|---|---|
| WCAG 1.4.1 | Marking error fields by colour difference only is listed as a failure (F81); a coloured outline needs another cue | [Use of Color](https://www.w3.org/WAI/WCAG22/Understanding/use-of-color.html) | certain |
| WCAG 3.3.1 | The field in error is identified and the error is described in text | [Error Identification](https://www.w3.org/WAI/WCAG22/Understanding/error-identification.html) | certain |
| Microsoft Fluent | Error icon in front of the message by default; the field gets a red border | [useField.tsx:11-45](https://github.com/microsoft/fluentui/blob/2a7b620d972da33efc97f8f19030cb7d6e41910b/packages/react-components/react-field/library/src/components/Field/useField.tsx#L11-L45) | certain |
| GitHub Primer | Alert icon in front of the message | [InputValidation.tsx:19-66](https://github.com/primer/react/blob/4dca8fd23d53c4b5686ac9302d999750942f2590/packages/react/src/internal/components/InputValidation.tsx#L19-L66) | certain |
| VS Code, high contrast | Field border and message box both take the contrast border; the message box is attached to the field. No icon in the code read | [inputColors.ts:79-89](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/platform/theme/common/colors/inputColors.ts#L79-L89), [inputBox.ts:425-436](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/base/browser/ui/inputbox/inputBox.ts#L425-L436) | certain |
| Chrome settings field | Colour on label, line and message, plus the message text; no icon | [cr_input.css:56-115](https://github.com/chromium/chromium/blob/9187363681abf4d3c9b2a759debdcba8ea17275c/ui/webui/resources/cr_elements/cr_input/cr_input.css#L56-L115) | certain |
| Windows contrast themes | Colour pairs, grey only for disabled, borders where an edge would be lost; no rule for field errors | [Contrast themes](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes) | certain |
| GNOME high contrast | Adds a border to entries; no error rule in the entry style file | [_entries.scss:12-16](https://github.com/GNOME/libadwaita/blob/024633d62896620914a12abc1c7d47e02ef46dd9/src/stylesheet/widgets/_entries.scss#L12-L16) | certain for that file |
| Onyx e-ink guide | Black and white as the main colours, no see-through layers over text; nothing on errors | [Eink-Develop-Guide.md](https://github.com/onyx-intl/OnyxAndroidDemo/blob/ec512c79c0d39c1e294214d36580ce4c914bbea6/doc/Eink-Develop-Guide.md) | certain (age of the guide not checked) |

**Recommendation: R14's danger icon in front of the error line, in every theme** (Fluent, Primer). Leave the field itself alone: a focused field already looks 2 px thick (border plus a 1 px ring), so a thicker error border would look like focus in e-ink.

**Cost here:** very small. One place, `src/components/ui/Field.tsx`, plus its style; the two screens that draw `ui-field-error` themselves (`FolderPickerDialog.tsx`, the library list) need the same icon.

## 4. The same look: a cover and faded nodes

**Rules and screens:** see-through is ruled out by C30 and ADR-0546 decision 8. The replacement was left open (T-340 (4)). ADR-0148 and ADR-0280 also hold: the screen's content stays, and the cover carries one symbol and no text.

| Source | What it does | Link | Confidence |
|---|---|---|---|
| Orca (agent app) | Over a terminal being restarted: a solid card with a border in the middle; the terminal around it is not tinted | [CodexRestartingOverlay.tsx:38-62](https://github.com/stablyai/orca/blob/61b4959fe44ea874430f0443831fa266decd194d/src/renderer/src/components/terminal-pane/account-restart/CodexRestartingOverlay.tsx#L38-L62) | certain (its normal look, not a contrast theme) |
| Superset (agent app) | Session ended: a line with buttons under the terminal, no cover | [TerminalSessionEndedFooter.tsx:47-64](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/apps/desktop/src/renderer/routes/_authenticated/_dashboard/workspace/%24workspaceId/hooks/usePaneRegistry/components/TerminalPane/components/TerminalSessionEndedFooter/TerminalSessionEndedFooter.tsx#L47-L64) | certain |
| Windows | In high contrast, see-through material becomes a solid colour | [Acrylic](https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic) | certain |
| Windows contrast themes | One background; 2 px borders for flyouts and dialogs | [Contrast themes](https://learn.microsoft.com/en-us/windows/apps/design/accessibility/high-contrast-themes) | certain |
| VS Code, unused code | Faded in normal themes; in high contrast it is underlined "instead of fading it out" | [editorColorRegistry.ts:67-68](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/editor/common/core/editorColorRegistry.ts#L67-L68) | certain |

**Recommendation, cover:** in e-ink no tint at all; the same power-off symbol on a solid white card with a 2 px black border, as Orca does. A fully solid cover would hide the content, against ADR-0148.

**Recommendation, graph:** follow VS Code's principle, a line instead of fading. Give the related nodes a 2 px border and leave unrelated nodes and their text at full strength. Do not use a dashed box for "unrelated": it already means a missing item. Edges already differ (`--graph-edge` and `--graph-edge-lit`).

**Cost here:** small, style only (`SlotUnavailableVeil.tsx`, `referenceGraph.css`), with one check that "related" and "selected" stay different.

**Convention unverified for the graph:** no node graph with a high-contrast rule was found. Looked in the React Flow repository file list, `undrawn-screens-2026-12-27.md` D and F, and VS Code's colours. VS Code's text rule is an analogy, not a precedent for nodes.

## 5. Between creation and the confirmed start

**Settled by an existing screen.** A double-click start in the agent tree shows a turning ring with "Starting…" on the row after 300 ms (`LAUNCH_CUE_DELAY_MS`, `src/components/agent/AgentList.tsx`), and the comment there says green comes only after the start succeeded. "Create agent" does not use this cue, so its row can be green too early (T-338 (2)). By R39 and ADR-0550, creating an agent starts it, so the same cue applies. No wider search was made.

Two sources met on the way agree:

| Product | Row | Source | Confidence |
|---|---|---|---|
| claude-squad (agent tool, terminal app) | In the list at once with a spinner; removed with an error if the start fails | [app.go:431-448](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/app/app.go#L431-L448), [list.go:129-136](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/ui/list.go#L129-L136) | certain |
| Podman Desktop (stands in for Docker Desktop, whose code is closed) | "STARTING" state in its own colour, spinner in the button | [ContainerActions.svelte:73-82](https://github.com/podman-desktop/podman-desktop/blob/fabc4fa7aa55c9f1767a2fba14d7c920e962dabe/packages/renderer/src/lib/container/ContainerActions.svelte#L73-L82), [StatusIcon.svelte:18-34](https://github.com/podman-desktop/podman-desktop/blob/fabc4fa7aa55c9f1767a2fba14d7c920e962dabe/packages/ui/src/lib/statusIcon/StatusIcon.svelte#L18-L34) | certain |

**Cost here:** small. The create path has to start and end the cue the double click uses.

## 6. The error mark after the missing file is back

**Rules and screens:** no rule. Our report `validation-status-after-edit-practice-2026-10-18.md` found that keeping a stale result is treated as a bug where a check can be repeated. Today the mark stays until the next start (`activationRejectedIds`, T-340 (8)).

**The premise is narrower now:** since ADR-0374 and ADR-0387 a launch skips a library item that is absent and only blocks on one that exists but cannot be used. A launch "never refuses on a `Missing` row" (ADR-0387 decision 3). So the case is mostly "the broken file was fixed" or "the network share answers again". Whether a missing working folder still blocks was not checked.

| Product | What the mark means | When it goes | Source | Confidence |
|---|---|---|---|---|
| JetBrains run configurations | "this cannot run now" | By itself: the check is repeated when its last result has aged | [RunConfigurationIconAndInvalidCache.kt:47-90](https://github.com/JetBrains/intellij-community/blob/a2b89fd02e7bd5dcb107246bd9fac64158c8082a/platform/execution-impl/src/com/intellij/execution/impl/RunConfigurationIconAndInvalidCache.kt#L47-L90) | certain |
| Kubernetes, image cannot be pulled | "waiting for this" | By itself: it keeps retrying with growing pauses | [Images](https://kubernetes.io/docs/concepts/containers/images/#imagepullbackoff) | certain |
| systemd | "the last run failed" | Stays until stopped, started again or reset by hand | [systemctl reset-failed](https://www.freedesktop.org/software/systemd/man/latest/systemctl.html) | certain |
| Podman Desktop | "the last action failed" | Cleared when the next action starts | [ContainerActions.svelte:53-71](https://github.com/podman-desktop/podman-desktop/blob/fabc4fa7aa55c9f1767a2fba14d7c920e962dabe/packages/renderer/src/lib/container/ContainerActions.svelte#L53-L71) | certain |

**Recommendation:** split by meaning. A launch-block mark ("this preset cannot be used") goes by itself once a re-check finds no block. A mark for a start that ran and failed stays until the next start. Do not start the agent by itself.

**Cost here:** medium. The row must take the block from the daemon's current answer, not from what this window remembers. Re-check at the moments the library is read again anyway: the user decided against watching folders (`library-folder-change-sync-survey-2026-10-14.md`), so a fix made outside the app shows only at the next read.

## 7. Coming back to a tab

**Rules and screens:** no rule for this. R19 only says that menus and search popups stay closed. In the code read (`src/components/slot`, `layout`, `src/store`, `src/commands`) nothing puts the focus into a slot when its tab is shown; the shell only remembers which slot is marked as focused.

| Product | What it does | Source | Confidence |
|---|---|---|---|
| Chrome | Stores the focused place when leaving a tab, restores it on return | [browser_view.cc:1855-1860](https://github.com/chromium/chromium/blob/9187363681abf4d3c9b2a759debdcba8ea17275c/chrome/browser/ui/views/frame/browser_view.cc#L1855-L1860), [browser_view.cc:1980-1986](https://github.com/chromium/chromium/blob/9187363681abf4d3c9b2a759debdcba8ea17275c/chrome/browser/ui/views/frame/browser_view.cc#L1980-L1986) | certain |
| Windows Terminal | Focuses the pane last used in that tab | [Tab.cpp:294-370](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/TerminalApp/Tab.cpp#L294-L370) | certain |
| Tabby | Focuses the pane last used, else the first one | [splitTab.component.ts:290-297](https://github.com/Eugeny/tabby/blob/4f0654da4b95ed5b68a34abd09e15d268535c82d/tabby-core/src/components/splitTab.component.ts#L290-L297) | certain |
| VS Code | Clicking a tab puts the focus in that editor | [editorGroupView.ts:1198-1209](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/browser/parts/editor/editorGroupView.ts#L1198-L1209), [multiEditorTabsControl.ts:1101-1147](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/browser/parts/editor/multiEditorTabsControl.ts#L1101-L1147) | certain for the editor; the place inside it is unconfirmed |

**Recommendation: yes, back to the slot last used in that tab, and to its terminal or input field.** Leave the focus alone when a dialog is open, or when an agent switched the tab (VS Code has `preserveFocus` for openings that must not take the focus).

**Cost here:** medium. Each slot kind needs one "take the focus" entry. Question 9 needs the same piece, so build both together.

## 8. Agents after the background service was stopped and started

**Rules and screens:** no rule. T-289 holds the user's words 「나중에 데몬 꺼졌다 켜지면 자동실행? 은 어떻게 해야될지 고민을 해봐야겠네.(다른 에이전트들 참조하면 될듯)」. Automatic restore was switched off by a user decision on 2026-07-09; the code for it is still there (`restore_all`, `auto_restore`). So this would change an earlier decision.

| Product | After the service or app restarts | Default | Source | Confidence |
|---|---|---|---|---|
| Superset (agent app) | Agents whose terminal died without their own end (killed service, crash, reboot) are resumed when their pane is shown; only a failure shows a band with Retry | always, no setting seen | [TerminalAgentAutoResume.tsx:28-41](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/apps/desktop/src/renderer/routes/_authenticated/_dashboard/workspace/%24workspaceId/hooks/usePaneRegistry/components/TerminalPane/components/TerminalAgentAutoResume/TerminalAgentAutoResume.tsx#L28-L41), [useTerminalResumeCandidate.ts:22-27](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/apps/desktop/src/renderer/hooks/host-service/useTerminalResumeCandidate/useTerminalResumeCandidate.ts#L22-L27) | certain |
| T3 Code (agent app) | Active threads continue; those waiting for the person do not; after 3 crashes in a row it waits for the person | on, setting | [updating.md:22-27](https://github.com/pingdotgg/t3code/blob/2376f0310e188934dde18084998cb3a4df114f43/docs/user/updating.md#L22-L27) | certain |
| Orca (agent app), chats | Working chats resume; with the setting off it asks in a dialog that can be reopened from the status bar | on for new installs, off for profiles that never chose | [native-chat.mdx:51-53](https://github.com/stablyai/orca/blob/61b4959fe44ea874430f0443831fa266decd194d/docs/site/content/docs/agents/native-chat.mdx#L51-L53) | certain |
| Orca, terminals | Layout and old output come back; the page says to run the agent again. After "Quit Completely" the tabs are gone too | no setting | [session-restore.mdx:25-47](https://github.com/stablyai/orca/blob/61b4959fe44ea874430f0443831fa266decd194d/docs/site/content/docs/model/session-restore.mdx#L25-L47) | certain that the page says so; newer code for resuming terminals exists and was not traced |
| Herdr (agent multiplexer) | Reopens supported agents with their own resume command, all of them, once a client attaches | on, setting | [session-state.mdx:73-86](https://github.com/ogulcancelik/herdr/blob/fc0f99a5c54e40e60270c4f91c20ebaef03bb924/docs/next/website/src/content/docs/session-state.mdx#L73-L86) | certain (docs of the next version) |
| Paseo (agent app) | Resumes agents that were working, a few at a time, by sending "Resume working." | **off**, setting | [config.ts:931-936](https://github.com/getpaseo/paseo/blob/bfb5c286bc68ba5dbefde5c027798c25ce6cbbb9/packages/server/src/server/config.ts#L931-L936), [index.ts:155-195](https://github.com/getpaseo/paseo/blob/bfb5c286bc68ba5dbefde5c027798c25ce6cbbb9/packages/server/src/server/agent/restart-recovery/index.ts#L155-L195) | certain |
| claude-squad | Listed as paused; the person resumes | no setting | [instance.go:248-260](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/session/instance.go#L248-L260) | certain |
| Vibe Kanban | Runs left over are marked failed | no setting | [container.rs:272-326](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/crates/services/src/services/container.rs#L272-L326) | certain |
| VS Code terminals | Old output restored and the process started again | on, setting | [Persistent sessions](https://code.visualstudio.com/docs/terminal/advanced#_persistent-sessions), [terminalConfiguration.ts:572-582](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/contrib/terminal/common/terminalConfiguration.ts#L572-L582) | certain |
| Docker | No restart unless chosen. `unless-stopped` brings back what ran, not what the person stopped | off | [Restart policies](https://docs.docker.com/engine/containers/start-containers-automatically/) | certain |
| tmux-resurrect and -continuum (small plugins, support only) | Layout back; only a short list of safe programs is started again; restore at start is opt-in | off | [restoring_programs.md:7-12](https://github.com/tmux-plugins/tmux-resurrect/blob/cff343cf9e81983d3da0c8562b01616f12e8d548/docs/restoring_programs.md#L7-L12), [README.md:30-37](https://github.com/tmux-plugins/tmux-continuum/blob/0698e8f4b17d6454c71bf5212895ec055c578da0/README.md#L30-L37) | certain |

**Recommendation: reopen, by themselves, the agents that were running when the service went down; an agent the person had stopped stays stopped; one switch in Settings, on.** Reopen the session only and send no "go on" message, as Herdr does: nothing works or costs until the person writes. If one fails, its row says so.

Three of the four agent apps with a switch have it on (T3 Code, Herdr, Orca for new installs); Paseo has it off. If the user prefers caution, Orca's "ask once" is the alternative with a precedent.

**Cost here:** medium. `restore_all` exists, but T-57 (a dead agent can keep its restore mark) must be fixed first, starts should be spaced out, and it needs a decision record. **Open for the user:** whether "Stop daemon" in the tray counts as "stop my agents for good". Orca treats its "Quit Completely" that way; Superset resumes after a killed service.

## 9. Focus after an agent is chosen in the picker

**Rules and screens:** left to the user in ADR-0531 decision 5 (T-273). Today the focus stays on the page body.

| Source | What it says or does | Link | Confidence |
|---|---|---|---|
| WAI-ARIA dialog pattern | Focus returns to the opener, unless that is gone or the task leads to a next step. Its example: after a dialog that adds rows, focus goes to the first new cell | [Dialog (Modal)](https://www.w3.org/WAI/ARIA/apg/patterns/dialog-modal/) | certain |
| VS Code quick open | The chosen file opens and takes the focus; it keeps the focus in the list only when opened "in background" | [anythingQuickAccess.ts:1250-1274](https://github.com/microsoft/vscode/blob/d08eaec48943b0e5b29966b65fe53a7b09af2785/src/vs/workbench/contrib/search/browser/anythingQuickAccess.ts#L1250-L1274) | certain |
| Superset | A terminal attached to its pane takes the focus unless the caller says no | [terminal-runtime.ts:385-412](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/apps/desktop/src/renderer/lib/terminal/terminal-runtime.ts#L385-L412) | certain |

**Recommendation: into the slot just filled, in its terminal or input field.** If the person has gone elsewhere before the content is up, leave the focus there. A pick made by an agent command never moves it.

**Cost here:** medium alone, small on top of question 7. Reviews found defects in earlier drafts, so it needs its own tests.

## 10. A viewer that reads slowly but keeps reading

**Rules and screens:** ADR-0562 pauses the terminal and sets no limit for a slow reader; a viewer that does not read at all is cut after about 20 s. ADR-0563 already keeps a phone from holding an agent the PC app is viewing. Open is only a phone that views an agent alone (T-349 (2)).

The two numbers checked at the source:

| Product | What the number really is | Source | Confidence |
|---|---|---|---|
| Superset, 30 s | The clock starts when more than 1 MiB waits and the terminal is paused; it is cleared when everything has gone out. A slow reader is cut only if it cannot take that backlog in 30 s, about 35 KB/s. The stated reason is a stuck reader freezing the terminal **for everyone else** | [Server.ts:59-74](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/packages/pty-daemon/src/Server/Server.ts#L59-L74), [Server.ts:661-687](https://github.com/ParadevAI/Paradev/blob/3d7a40cb01c9463719d89d7a7af3debc6705f604/packages/pty-daemon/src/Server/Server.ts#L661-L687) | certain; 35 KB/s is our arithmetic |
| tmux control mode, 5 min | The age of the oldest output not yet sent. Over 5 minutes the client is ended as "too far behind"; with `pause-after` that pane is paused instead. The program is held back only while no attached client can take more | [control.c:133-134](https://github.com/tmux/tmux/blob/7d6cdfd11e10e7dc6546ba1a4e6a70eeddb1dcf2/control.c#L133-L134), [control.c:581-615](https://github.com/tmux/tmux/blob/7d6cdfd11e10e7dc6546ba1a4e6a70eeddb1dcf2/control.c#L581-L615), [server-client.c:2580-2591](https://github.com/tmux/tmux/blob/7d6cdfd11e10e7dc6546ba1a4e6a70eeddb1dcf2/server-client.c#L2580-L2591) | certain |
| Paseo (agent app, has a phone app) | Never holds the program; a client that fell behind gets the current screen instead | `docs/research/terminal-output-backpressure-2026-12-27.md` | as in that report, not reopened |
| Mosh (terminal for mobile lines) | Sends the newest screen and skips what lay between | [mosh.org](https://mosh.org/) | certain |

**Recommendation: no time limit for a phone that is alone and still reading.** Both limits bound a wait that harms other viewers, and here there are none. A cut would hurt: the phone comes back, asks for the whole replay (up to 2 MiB) and falls behind again, the loop ADR-0562 removed. Keep the cut for a phone that reads nothing.

If the user wants a limit, measure progress and not time. For scale: going from our high mark to our low mark (400,000 bytes) in 30 s needs about 13 KB/s, and a full 2 MiB replay in 30 s about 70 KB/s.

**What fits a mobile line in the long run** is sending the current screen instead of every byte (Paseo, Mosh). That is larger work: our service does not know what the screen looks like (ADR-0562).

**Cost here:** none now; T-349 (2) can be closed as "as built". The accepted price is that a very slow phone alone slows its agent.

## What stays unverified

- Nothing was run. Behaviour on screen is read from code and official pages.
- Docker Desktop and Slack: no first-party source with these details was opened. Claude Desktop and the Codex app were not checked.
- Question 1: how kitty and Ghostty draw the letters during a drag; iTerm2's drawing.
- Question 2: agent apps, Chrome.
- Question 4: a high-contrast rule for faded graph nodes (convention unverified, places looked at are listed there).
- Question 7: that VS Code puts the cursor back to the same place inside the editor (unconfirmed, memory).
- Question 8: whether Orca's current build resumes terminal agents too; how much an agent spends when its session is only reopened.
- Question 10: nothing was measured on a slow mobile line.

## To add if accepted

Candidates for `docs/conventions/ui-conventions.md`: terminal resize (1), popups and the window buttons (2), error icon (3), lines instead of fading in high contrast (4), two kinds of error mark (6), focus on tab return and after a pick (7, 9), resuming agents after a service restart (8).
