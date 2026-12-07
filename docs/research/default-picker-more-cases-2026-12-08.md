# Default-item picker: more cases (long, mixed built-in + user lists)

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-08 |
| Feeds | S25 setting "preset attached to new agents" (one default from: built-in default, N user presets, or none) |
| Excludes | VS Code terminal default profile, Windows Terminal default profile, iTerm2, Orca (covered earlier) |
| Method | Primary sources only: product source code (VS Code, Chromium, Firefox via GitHub) and official docs. 16 web fetches + GitHub API reads. Unverified points are marked **미확인**. |

## Conclusion

1. **Search inside the default picker itself is the minority: 2 of 10 cases confirmed** (VS Code Color Theme and VS Code Configure Default Formatter, both because they reuse the Quick Pick, which filters as you type). Claude Code `/model` and JetBrains comboboxes: 미확인. The two browsers (Chrome, Firefox) explicitly have **no** search in the default picker; Chrome puts the search field on the separate *management* page instead.
2. **Built-in vs user is almost never a visual group in the default picker.** None of the 10 cases confirms a built-in/user separator. Where separators exist they group by *another* axis (VS Code themes: light / dark / high contrast) or separate an *action* from the items (VS Code formatter: separator before "Configure Default Formatter..."). Built-in-ness is shown instead by *capabilities*: bundled items cannot be deleted (JetBrains code style, Chrome engines), or by a tag on the current default ("(default)", "Default row ... Org default").
3. **Two-tier pattern is common when the list can grow**: a compact current-value control (dropdown, or value + "Change" button) in Settings, and the full list with management actions elsewhere, where each row offers "Make default" / "set active" (Chrome, Postman, Linear template settings).
4. **Sort**: where code shows it, the built-in default is pinned first and the rest is alphabetical (VS Code themes). Firefox uses the engine list order (user-reorderable list). Otherwise 미확인.
5. **Implication for S25 (interpretation, not fact)**: a plain dropdown in Settings, ordered "None", built-in default, then user presets alphabetically, with no built-in/user header, matches the majority. Search becomes justified only if user presets routinely number in the dozens; the precedent for that is a type-to-filter picker (Quick Pick), not a separate search box.

## Summary table

| # | Case | Control | Search in picker | Built-in vs user grouping | Sort | Where |
|---|---|---|---|---|---|---|
| 1 | VS Code Color Theme | Quick Pick | Yes (type-to-filter, also matches description) | No; separators by light/dark/HC | Default themes pinned first, then alphabetical | Command palette; `workbench.colorTheme` |
| 2 | VS Code default formatter | Quick Pick | Yes (Quick Pick) | No; separator before action item | Provider order (no sort in picker) | Format Document With... > Configure Default Formatter; `editor.defaultFormatter` per language |
| 3 | Chrome default search engine | Current value + "Change" button -> dialog with radio group; also "Make default" row action | No (dialog); Yes on management page | Sections "Search engines" / "Site search" / inactive on management page, not in dialog | 미확인 | Settings > Search engine |
| 4 | Firefox default search engine | `moz-select` dropdown (separate one for private windows) | No | No; flat list of visible engines | Engine list order | Settings > Search |
| 5 | Claude Code `/model` | TUI picker; Enter = save as default, `s` = session only | 미확인 | No; custom model IDs appear as their own rows | 미확인 | `/model`; `model` in `~/.claude/settings.json` |
| 6 | JetBrains Code Style scheme | Scheme combobox | 미확인 | Two storage levels (Project / IDE) in the docs; visual grouping in the combobox 미확인 | 미확인 | Settings > Editor > Code Style |
| 7 | JetBrains Project SDK | SDK list (combobox likely, 미확인) + "Add JDK from disk" / "Download JDK" | 미확인 | "Detected SDKs" list; Module SDK has an inherit option "Project SDK" | 미확인 | File > Project Structure > Project |
| 8 | Linear default issue template | Control 미확인; per-audience default (members / non-members) | 미확인 | Workspace vs team templates are scopes, not picker groups | 미확인 | Team settings > Templates |
| 9 | Notion database template | Dropdown next to "New"; per-template `•••` menu | 미확인 | No (templates are per database) | 미확인 | Database "New" dropdown |
| 10 | Postman active environment | "environment selector" (top right) + per-item "set active" in sidebar | 미확인 | 미확인 | 미확인 | Workbench top right; Environments sidebar |

## Cases

### 1. VS Code — Preferences: Color Theme

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| Quick Pick with live preview | Yes: Quick Pick filters by label; `quickpick.matchOnDescription = true` | Separators `"light themes"`, `"dark themes"`, `"high contrast themes"`; group order follows the preferred color scheme. Built-in and extension themes are mixed in each group. A "Browse Additional Color Themes..." action is put first when the gallery is available | Built-in defaults pinned first (`pinnedIds = new Set([ThemeSettingDefaults.COLOR_THEME_DARK, ThemeSettingDefaults.COLOR_THEME_LIGHT])`), rest `t1.label.localeCompare(t2.label)` | Command palette; writes `workbench.colorTheme` | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/themes/browser/themes.contribution.ts |

Quoted lines: `localize('themes.category.light', "light themes")`, `entries.unshift({ type: 'separator', label });`, `browseMessage: '$(plus) ' + localize('browseColorThemes', "Browse Additional Color Themes...")`.

### 2. VS Code — Configure Default Formatter

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| Quick Pick; the current default is tagged `(default)` | Yes (Quick Pick) | No item groups; one separator before the action `"Configure Default Formatter..."` | No sort in the picker; uses the provider order passed in (final order 미확인) | Format Document With...; writes `editor.defaultFormatter` with a language override | https://github.com/microsoft/vscode/blob/main/src/vs/workbench/contrib/format/browser/formatActionsMultiple.ts |

Quoted lines: `description: isDefault ? nls.localize('def', "(default)") : undefined,`, `placeHolder: nls.localize('format.placeHolder', "Select a formatter")`, `"Select a default formatter for '{0}' files"`.

### 3. Chrome — default search engine

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| Settings row shows the current engine and a `cr-button id="openDialogButton"` (`searchEnginesChange`); the dialog is a `cr-radio-group` with a "More options" button and a `setAsDefaultButton`. On the management page each row's action menu has `id="makeDefault"` (`searchEnginesMakeDefault`), disabled when `!this.engine.canBeDefault` | Dialog: none in markup. Management page: subpage search field `search-label="$i18n{searchEnginesSearch}"` with a filter icon | Management page sections `searchEnginesSearchEngines`, `searchEnginesSiteSearch` (with Add button), and "Inactive shortcuts"; the site-search list collapses (`collapse-list`, `searchEnginesAdditionalSites`) | 미확인 | Settings > Search engine; "Manage search engines and site search" | https://github.com/chromium/chromium/tree/main/chrome/browser/resources/settings/search_page (`search_page.html.ts`, `search_engine_list_dialog.html.ts`, `search_engines_page.html.ts`, `search_engine_entry.html.ts`); https://support.google.com/chrome/answer/95426 |

Help-page lines: "Under "Search engine," select Change." / "Select a new default search engine." / "When you deactivate a site search shortcut, it moves to the section "Inactive shortcuts."" Note: Chrome's default-engine dialog shows a short list (the default-eligible engines), and user-added site searches are only promoted through the row "Make default" action.

### 4. Firefox — default search engine

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| `control: "moz-select"` for `id: "defaultEngineNormal"`; a second `moz-select` for `defaultPrivateEngine` | No | None: options are `SearchService.getVisibleEngines()` (built-in and user-added together), each with icon and label | Visible-engine order (the user-reorderable engine list) | Settings > Search; the engine list (`engineList`, `moz-box-item` rows with edit/delete or enable toggle) sits below | https://github.com/mozilla-firefox/firefox/blob/main/browser/components/preferences/config/search.mjs |

Built-in vs user is expressed by row actions in the list, not by grouping: built-in engines get an enable toggle (`l10nId: "search-enable-engine", control: "moz-toggle"`), user engines a delete button (`"search-delete-engine"`) — reading of `handleDeletionOptions`, 가능성 높음.

### 5. Claude Code — `/model`

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| Terminal picker. "`Enter`: switch model and save as your default"; "`s`: switch model for this session only and leave your default unchanged." | 미확인 | No separator documented. "an Anthropic model ID you list that has no built-in picker row appears as its own labeled row." Default row labeled "Set by ANTHROPIC_DEFAULT_MODEL" or "Org default" | 미확인 | `/model`; "`/model` writes `model` to `~/.claude/settings.json`." | https://code.claude.com/docs/en/model-config |

### 6. JetBrains — Code Style scheme

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| Scheme selector (combobox type 미확인 in docs) | 미확인 | "The IDE comes with two pre-defined schemes: the Project scheme and the Default scheme." "There can be only one Project code style scheme. On the IDE level, you can have multiple schemes." Visual grouping in the selector 미확인 | 미확인 | Settings > Editor > Code Style; project scheme in `.idea/codeStyles` (shared via VCS), IDE schemes in the config directory | https://www.jetbrains.com/help/idea/configuring-code-style.html |

Built-in protection: "you cannot delete the bundled Project (project level) and Default (IDE level) code style schemes." "You can delete copies of the schemes if you have any."

### 7. JetBrains — Project SDK

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| List of SDKs with add actions ("Add JDK from disk", "Download JDK") | 미확인 | "select it from the Detected SDKs list"; module level offers an inherit option: "select the Project SDK option from the Module SDK list." | 미확인 | File > Project Structure > Project Settings > Project | https://www.jetbrains.com/help/idea/sdk.html |

The "inherit" option is the closest precedent to S25's "built-in default" vs "none" entries: a special first-class option inside the same list.

### 8. Linear — default issue template

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| 미확인 (screenshot caption only: "Default templates in Linear settings") | 미확인 | "You can configure defaults differently for members of your team or people who are not part of your team." | 미확인 | "Configure default templates from a team's template settings page." | https://linear.app/docs/issue-templates |

Effect: "When a template is set as default for a team, each new issue in that team will be created from that template".

### 9. Notion — database templates

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| "click the dropdown arrow next to `New` at the top right of your database"; per-template `•••` menu ("lets you duplicate or delete a template") | 미확인 | None (templates "are only available in the specific database where you created them") | 미확인 | Database New dropdown | https://www.notion.com/help/database-templates |

How a default template is designated is not on the fetched page: 미확인.

### 10. Postman — active environment

| control | search | grouping | sort | where | source |
|---|---|---|---|---|---|
| "environment selector, located in the top right of the workbench"; alternatively a per-item set-active control in the Environments sidebar | 미확인 | 미확인 | 미확인 | Workbench top right; sidebar | https://learning.postman.com/docs/sending-requests/variables/managing-environments/ |

## Not reached

Blender app templates (docs.blender.org returned 403), Cursor / Codex model pickers, Windows Default apps, macOS default browser, Docker context, Raycast, Obsidian Templater: not fetched within budget.
