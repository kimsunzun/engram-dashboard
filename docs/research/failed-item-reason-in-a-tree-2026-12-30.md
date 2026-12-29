# Where does a list or tree say why an item failed?

Read 2026-12-30 for S98: a refused start put its reason as text at the right end of the agent tree's row, and at the tree's real width (about 230 px) both the name and the reason were cut. Sources were opened, no app was run. VS Code links are pinned to ad791506, JetBrains to b81f6e3e.

## Conclusion

A mark in the row and the reason on hover is what the closest precedents do. No row that was looked at carries a long reason at its right end. Guidelines say a tooltip should not be the only place, so the reason also needs one place without hover.

## Products

| Product | In the row | On hover | Without hover | Source |
|---|---|---|---|---|
| VS Code Explorer, folder that cannot be found | `!` and a colour | "Unable to resolve workspace folder ({0})" | none | [explorerDecorationsProvider.ts:19-22](https://github.com/microsoft/vscode/blob/ad79150669ec7bdb26575cddb46783b9c3595d87/src/vs/workbench/contrib/files/browser/views/explorerDecorationsProvider.ts#L19-L22) |
| VS Code terminal, start folder missing | - | - | an error notification: `Starting directory (cwd) "{0}" does not exist` | [terminalProcess.ts:271](https://github.com/microsoft/vscode/blob/ad79150669ec7bdb26575cddb46783b9c3595d87/src/vs/platform/terminal/node/terminalProcess.ts#L271) · [terminalInstance.ts:1800-1806](https://github.com/microsoft/vscode/blob/ad79150669ec7bdb26575cddb46783b9c3595d87/src/vs/workbench/contrib/terminal/browser/terminalInstance.ts#L1800-L1806) |
| VS Code terminal tab with a status | status icon; in a narrow list it replaces the terminal's icon | title, status, details | the terminal | [terminalTabsList.ts:373-380](https://github.com/microsoft/vscode/blob/ad79150669ec7bdb26575cddb46783b9c3595d87/src/vs/workbench/contrib/terminal/browser/terminalTabsList.ts#L373-L380) |
| JetBrains Recent Projects, path missing | grey name and dimmed icon | path + "(unavailable)" | accessible name | [RecentProjectFilteringTree.kt:676-688](https://github.com/JetBrains/intellij-community/blob/b81f6e3e1157fdf6f305e5b4f926bed65d30da74/platform/platform-impl/src/com/intellij/openapi/wm/impl/welcomeScreen/recentProjects/RecentProjectFilteringTree.kt#L676-L688) |
| JetBrains run configuration, invalid | red cross on the icon | none found | a line in its editor | [help page](https://www.jetbrains.com/help/idea/run-debug-configuration.html) |
| Chrome download list | a short status on a second line, which wraps | - | the second line | [download_bubble_row_view.cc:478-487](https://github.com/chromium/chromium/blob/5966da8e297a25b0160afefe500ad84cd9f88743/chrome/browser/ui/views/download/bubble/download_bubble_row_view.cc#L478-L487) |

## Guidance

- Not in a tooltip alone: [Win32](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-tooltips-and-infotips) ("Is the supplemental information an error, warning, or status? If so, use another UI element"), [Windows apps](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/tooltips), [Fluent 2](https://fluent2.microsoft.design/components/web/react/core/tooltip/usage), [GNOME](https://developer.gnome.org/hig/patterns/feedback/tooltips.html), [NN/G](https://www.nngroup.com/articles/errors-forms-design-guidelines/) (about forms).
- Trees and lists: "Add an error or warning icon on the right side of the invalid line" ([JetBrains](https://plugins.jetbrains.com/docs/intellij/validation-errors.html)).
- What hover shows, keyboard focus shows too ([WCAG 1.4.13](https://www.w3.org/WAI/WCAG22/Understanding/content-on-hover-or-focus.html)).
- Length: at most 60 to 75 characters ([Apple](https://developer.apple.com/tutorials/data/design/human-interface-guidelines/offering-help.json)).

## Not found

A guideline for a failed start in a narrow tree; how Docker Desktop, Slack and today's Visual Studio show it.
