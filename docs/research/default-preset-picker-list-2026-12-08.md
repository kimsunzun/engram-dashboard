# Default-preset picker: full list or a subset, and built-in vs user separation

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-08 |
| Feeds | S25 setting "Preset attached to new agents" |
| Sources | 11 fetches/reads (VS Code source, Microsoft Learn, Orca local clone, Obsidian/JetBrains/iTerm2 docs) |

## Conclusion

1. **Every confirmed picker lists all eligible candidates; none shows only favourites.** Narrowing happens by *eligibility* (Orca: only detected and enabled agents; Windows Terminal: `hidden: true` hides a profile from the dropdown), not by a "pin to show here" step. Confidence: high for VS Code, Orca, Windows Terminal; unconfirmed for the others.
2. **Built-in vs user separation is done with group separators carrying short labels, not with mixing.** VS Code's default-profile quick pick puts user-configured profiles, extension-contributed profiles and auto-detected profiles under separate separators ("profiles", "contributed", "detected"), and sorts each group with the current default first, then by name. Confidence: high (source).
3. **Special choices sit first and apart.** Orca puts "Auto" and "No agent (blank terminal)" before any agent. This maps directly to our "none" choice. Confidence: high (source).
4. **Search:** VS Code gets type-to-filter for free from its quick pick; iTerm2 has a profile search that also matches tags. A plain dropdown (Windows Terminal) has no search. No product was found that adds search to a settings dropdown specifically.
5. **"Set as default" on the item itself is common, usually as a second path.** Orca has both the "Default Agent" picker and a per-row "Set default" button in the agent list. VS Code's quick pick item has a set-default action. iTerm2's "Other Actions > Set as Default" is widely known but was **not confirmed** in docs this round.

**Implication for S25 (interpretation, not fact):** listing every library preset in the dropdown is the convention, provided built-in items and user items are in separate labelled groups (built-in first, then user presets sorted by name, "none" at the top), with type-ahead if the list can grow. A "Set as default for new agents" action on the preset in the library is a reasonable second path, as in Orca.

## Findings

### VS Code — "Terminal: Select Default Profile" (confirmed, source)

Source: https://raw.githubusercontent.com/microsoft/vscode/main/src/vs/workbench/contrib/terminal/browser/terminalProfileQuickpick.ts

- Split into user-configured vs auto-detected:
  `const configProfiles = profiles.filter(e => !e.isAutoDetected);`
  `const autoDetectedProfiles = profiles.filter(e => e.isAutoDetected);`
- Separators with labels:
  `quickPickItems.push({ type: 'separator', label: nls.localize('terminalProfiles', "profiles") });`
  `quickPickItems.push({ type: 'separator', label: nls.localize('ICreateContributedTerminalProfileOptions', "contributed") });`
  `quickPickItems.push({ type: 'separator', label: nls.localize('terminalProfiles.detected', "detected") });`
- Sort within a group: the current default first, then `a.profileName.localeCompare(b.profileName)`.
- Writing the choice: `if (type === 'setDefault') { ... this._configurationService.updateValue(defaultProfileKey, result.profileName, ConfigurationTarget.USER) }`.
- Search: the list is shown via `this._quickInputService.pick(quickPickItems, options)`; quick picks filter as you type (general VS Code behaviour; the filter code is not in this file — likely, not verified here).
- Unconfirmed: whether the "detected" group is shown for `setDefault` or only for creating a terminal.

### Windows Terminal — Startup › Default profile (partly confirmed, docs)

- https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup: "Set the default profile that opens by typing Ctrl+Shift+T ... or clicking the '+' icon." Accepts "GUID or profile name as a string".
- https://learn.microsoft.com/en-us/windows/terminal/dynamic-profiles: "Windows Terminal automatically creates Windows Subsystem for Linux (WSL) and PowerShell profiles if you install these shells" and "To hide a profile from your terminal dropdown menu, add the `hidden` property ... and set it to `true`." Generators can be switched off with `disabledProfileSources`.
- So auto-generated and user profiles live in one list; the user trims the list by hiding or disabling sources. Whether the Settings UI dropdown groups or labels auto-generated profiles: **unconfirmed**. Whether hidden profiles are left out of the Default profile dropdown: **unconfirmed**.

### Orca — Settings › Agents › "Default Agent" (confirmed, local source)

File: I:/Engram_Workspace/opensource/orca/src/renderer/src/components/settings/AgentsPane.tsx

- Pills in this order: "Auto", "No agent (blank terminal)", then `enabledDetectedAgents.map(...)`. Candidates = built-in catalog filtered to detected and enabled agents (`getAgentCatalog().filter((agent) => detectedIds.has(agent.id))`, then `isTuiAgentEnabled`). There are no user-made agents, so built-in vs user separation does not arise.
- Comment on the "none" choice: "users who prefer to open a raw shell by default need a first-class \"no agent\" choice here".
- Per-row action in the agent list: a button titled 'Set as default' / labelled 'Set default', or 'Default' with a check when it is the default (lines ~547-565).
- Turning an agent off clears the default: `...(settings.defaultTuiAgent === id && !enabled ? { defaultTuiAgent: null } : {})` (line 148).

### iTerm2 — Profiles (mostly unconfirmed)

- https://iterm2.com/documentation-preferences-profiles-general.html: "Tags are a collection of words or phrases that annotate a profile." "When you search your profiles (for instance, in the profiles window), the tag names are searched in addition to the profile name." So the profile list has search.
- "Other Actions > Set as Default" and the star marking the default: **unconfirmed** (not on the pages fetched).

### JetBrains — Project SDK (partly confirmed, docs)

- https://www.jetbrains.com/help/idea/sdk.html: "If the necessary SDK is already defined in IntelliJ IDEA, select it from the Detected SDKs list." and "If the JDK is installed on your computer but not defined in the IDE, select Add SDK from disk".
- The docs name a "Detected SDKs" list apart from defined SDKs, which suggests grouping, but the dropdown layout is **unconfirmed**.

### Obsidian — Templates "Template folder location" (partly confirmed, docs)

- https://obsidian.md/help/plugins/templates: "Under Core plugins → Templates → Template folder location, enter the folder containing your templates." This sets a folder, not a default template, so it is a different pattern (no default item to pick). How the insert picker lists templates: **unconfirmed**.

### GitHub Desktop — default editor/shell

- **Unconfirmed**: both docs URLs tried returned 404.

## Answers to the four questions

| Question | Answer | Confidence |
|---|---|---|
| All candidates or a subset? | All eligible ones. Subsets come from eligibility (detected/enabled/hidden), not favourites. | High (VS Code, Orca, WT) |
| Built-in vs user separation | Labelled separators per source; default first, then by name inside each group. Special choices (Auto/None) first. | High (VS Code, Orca) |
| Search in long lists | Quick-pick type-to-filter (VS Code); profile search incl. tags (iTerm2). Plain dropdowns have none. | Likely / confirmed for iTerm2 search |
| Set-as-default on the item | Yes, as a second path next to the settings control (Orca; VS Code quick pick action). | High (Orca), iTerm2 unconfirmed |
