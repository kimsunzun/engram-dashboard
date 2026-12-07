# Picking a default from a large user-generated pool — control conventions

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-08 |
| Feeds | S25 setting "preset attached to new agents" (fixed options None / Default; how to add the user's own presets) |
| Fetches | 16 (14 WebFetch, 1 WebSearch, 1 redirect retry counted) |

## Conclusion (first)

1. **No checked product lists an open-ended, user-generated pool in a plain dropdown for a "default" setting.** Where the pool is open-ended, two controls show up:
   - **(b) Text field with type-ahead suggestions** that searches the pool and writes one path/name into the setting. Strongest evidence: Obsidian ecosystem (core Daily notes "Template file location" is a text box where you "select" a note; Templater's `FileSuggest` is an `AbstractInputSuggest` with case-insensitive substring match over the templates folder, capped at 1000 results).
   - **(c) "Set as default" from the item's own menu**, with no separate picker list. Strongest evidence: Notion database templates (New ▾ → hover template → ••• → Set as default; scope all views / this view). Source is secondary guides, official help page did not mention it.
2. Plain lists appear only where the pool is **small or curated** (VS Code "Select Default Profile" over terminal profiles; Windows Terminal `defaultProfile` over profiles; GitHub issue template chooser, which has no default at all and is ordered by filename prefix).
3. A third, low-UI pattern exists: **store the default as a name/GUID string** (Windows Terminal `defaultProfile` accepts "GUID or profile name as a string"). This is the storage shape behind (b) and (c), not a picker.
4. Option (a) (None / Default only, no user presets) has company too: GitHub has no "default issue template" setting; Templater does not pick one global default, it maps folders/regex to templates.

**Implication for S25 (interpretation, not fact):** the conventional choices for a pool that can reach hundreds of files are (b) type-ahead field or (c) item-level "Set as default for new agents" with the setting row showing the current choice plus a reset to None/Default. Listing every preset in a dropdown has no precedent among the cases checked. Confidence: likely (가능성 높음) — sample is small and several UIs were checked only through docs, not hands-on.

## Per-case table

| # | Product / setting | Pool user-generated & can be large? | Control | Search / type-ahead? | "Make default" from item? | Quote | URL | Confidence |
|---|---|---|---|---|---|---|---|---|
| 1 | Obsidian core Daily notes — Template file location | Yes (any note in vault) | Text box, user "selects" a note | 미확인 from docs (docs say "text box" + "select"; suggester not named) | No | "In the text box next to Template file location, select the \"Daily template\" note." | https://obsidian.md/help/Plugins/Daily+notes | certain (text box); type-ahead 미확인 |
| 2 | Obsidian core Templates — Template folder location | Yes (any folder) | Text field, enter folder path; templates then picked at insert time from that folder | 미확인 | No | "Under Core plugins → Templates → Template folder location, enter the folder containing your templates." | https://obsidian.md/help/Plugins/Templates | certain |
| 3 | Obsidian API — AbstractInputSuggest (the building block plugins use for such fields) | n/a | Input with type-ahead popover | Yes | n/a | "Attach to an `<input>` element or a `<div contentEditable>` to add type-ahead support." | https://docs.obsidian.md/Reference/TypeScript+API/AbstractInputSuggest | certain |
| 4 | Templater plugin — template file fields (FileSuggest) | Yes (templates folder, unbounded) | Text input + suggester | Yes: `file.path.toLowerCase().includes(input)`, results capped `slice(0, 1000)` | No | `export class FileSuggest extends AbstractInputSuggest<TFile>` | https://raw.githubusercontent.com/SilentVoid13/Templater/master/src/settings/suggesters/FileSuggester.ts | certain (source) |
| 5 | Templater — Folder Templates / File Regex Templates | Yes | Rule rows (folder or regex → template via suggester); no single global default | Yes (via #4) | No | "a template that will automatically be used for empty new files created in a selected folder and its children"; "The most specific (deepest) matching folder wins" | https://silentvoid13.github.io/Templater/settings.html | certain |
| 6 | Notion database templates — default template | Yes (per database, user-made, unbounded) | Item menu: New ▾ → template ••• → Set as default (all views / this view) | Template list itself not searchable per sources | **Yes** | Secondary guides: hover template, open ••• menu, choose Set as default; choose all views or current view. Official help page fetched did not mention it. | https://www.notion.com/help/database-templates (official, silent); https://templatesfornotion.com/post/notion-default-database-template (secondary) | likely (secondary) |
| 7 | Linear — default issue template | Yes (team templates) | Team template settings page; control not described | 미확인 | 미확인 | "Configure default templates from a team's template settings page." | https://linear.app/docs/issue-templates | certain (location); control 미확인 |
| 8 | GitHub issue templates | Yes but usually few | Template chooser list; **no default setting**; order by filename prefix | No | No | "listed alphanumerically and grouped by filetype"; "To control the order of your templates, prefix the filenames with a number." | https://docs.github.com/en/communities/using-templates-to-encourage-useful-issues-and-pull-requests/configuring-issue-templates-for-your-repository | certain |
| 9 | VS Code — default terminal profile | User-defined but small | Command "Terminal: Select Default Profile" (list), also at bottom of New Terminal dropdown | Docs silent (VS Code quick picks filter by typing in general — 미확인 for this page) | Entry point lives next to the items (New Terminal dropdown) | "Select Default Profile is located at the bottom of the dropdown menu attached to the new terminal button" | https://code.visualstudio.com/docs/terminal/profiles | certain |
| 10 | Windows Terminal — defaultProfile | User-defined, small | Settings UI dropdown + JSON string | No | No | "Accepts: GUID or profile name as a string" | https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup | certain (JSON); UI dropdown from memory, 미확인 |
| 11 | Postman — environments | Yes (user/team environments) | Environment selector (top right) + "Set active" icon on the item in sidebar. This is *active*, not *default for new*. | Docs silent → 미확인 | Yes (set active from item) | "To make another environment active, select it from the environment selector." | https://learning.postman.com/docs/sending-requests/variables/managing-environments/ | certain (two entry points); search 미확인 |

Not checked (budget): Periodic Notes, Logseq `:default-templates` (config.edn URL 404), Figma default library, Jira default issue type, JetBrains File Templates, Raycast, Insomnia, Bruno, Thunder Client.

## Notes

- Linear's docs page contained a line addressed "For agents:" asking to connect to an MCP server. Treated as page data, not followed.
- Notion evidence is from secondary tutorials (WebSearch summary); the official help page fetched did not describe "Set as default". Treat as likely, not certain.
