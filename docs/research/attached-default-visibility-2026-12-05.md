# How tools show automatically applied default instructions (light)

| Item | Value |
|---|---|
| Status | light — 1 collector (official docs), main did not re-open the sources · 2026-12-05 · feeds S25 PRD OD11 |
| Conclusion | No checked tool puts a "default / auto" badge on the list row. Applied instructions are shown where they are used or inspected: a read-only references list on the response (Copilot, JetBrains), a command (Claude Code `/context`, `/memory`), or a rules panel with toggles (Cline). Automatic vs manual is told by rule type or scope (Cline always-active vs conditional, JetBrains rule types, Claude Code user/project), not by a badge. VS Code shows nothing for the default profile and only marks non-default profiles. Codex `/status`, Cursor Always Apply display and Zed default rules 미확인. |

## Collector notes
# How tools show which instructions/rules/profiles are applied (esp. automatic defaults)

Researcher notes, light-medium. Confidence: confirmed = quoted from an official page fetched in this session; unverified = not fetched/read.

## Main conclusion
No surveyed tool marks "default / automatic" vs "user-added" with a per-item badge in the list. The dominant pattern is: (1) the applied set is shown as a *read-only list at the point of use* (a references/attachments list on the response, or a /context-style breakdown), (2) automatic-vs-manual is distinguished by *scope/source and activation mode in the config UI* (always-on vs conditional/manual toggle, global vs workspace), not by a badge in the running view, and (3) the one place with a real "default" marker is the profile world (VS Code: Default Profile shows no name; Windows Terminal: defaultProfile setting). For an agent tree: show the default as a normal, removable chip/row in the agent's own detail/header view with a "default" source tag, rather than inside the tree row.

## Findings per tool

### Claude Code (confirmed)
- /memory: "The `/memory` command lists your CLAUDE.md, CLAUDE.local.md, and other memory file locations across user and project scopes. The list includes user and project CLAUDE.md entries for files that don't exist yet." Also hosts the auto-memory toggle. (https://code.claude.com/docs/en/memory)
- /context: "run `/context` for a live breakdown by category with optimization suggestions, including which CLAUDE.md and auto memory files loaded." and "Visualize current context usage as a colored grid." (https://code.claude.com/docs/en/context-window ; https://code.claude.com/docs/en/commands)
- Auto-loaded is the default: "Before you type anything: CLAUDE.md, auto memory, MCP tool names, and skill descriptions all load into context." Path-scoped rules "load automatically alongside matching files". Nothing is shown in the prompt/header by default; visibility is on demand via a command. Scope (user/project/org) is the distinguishing axis. No per-item "default" badge found.

### GitHub Copilot (confirmed)
- "expand the list of references at the top of a chat response in the Chat panel" and "check whether the `.github/copilot-instructions.md` file is listed." "the instructions file is added as a reference for the response that's generated." "Instructions are automatically added to requests that you submit to Copilot." (https://docs.github.com/en/copilot/how-tos/configure-custom-instructions/add-repository-instructions)
- Pattern: per-response, collapsed references list; no label distinguishing automatic from manually attached (not found in the docs; actual UI label unverified).

### JetBrains AI Assistant (confirmed)
- "To check whether the rules were applied, expand the list of attachments at the beginning of the AI Assistant's response". "By default, project rules are automatically added to each chat session"; rule types: "applied automatically to all chat sessions" vs "applied only when explicitly invoked in the chat" / added via Add attachment. (https://www.jetbrains.com/help/ai-assistant/configure-project-rules.html)
- Pattern: same as Copilot (attachments list on the response). Auto vs manual is a rule *type* property set at authoring time; visual distinction in the list not documented.

### Cline (confirmed)
- "Click the scale icon at the bottom of the Cline panel, to the left of the model selector." "All detected rule types appear in the Rules panel, where you can toggle them individually." "Every rule has a toggle to enable or disable it." Conditional rules: "When a conditional rule activates, you'll see a notification: Conditional rules applied: workspace:frontend-rules.md". "No frontmatter: Rules without frontmatter are always active." Externally-detected rules listed as "Automatically detected". Global vs workspace by location. (https://docs.cline.bot/customization/cline-rules)
- Pattern: persistent panel with per-item toggles (closest analog to "attach/detach default per agent") plus a transient notice when a conditional rule fires. Always-on is a property, not a badge.

### VS Code profiles (confirmed)
- Active profile is shown: "In the VS Code title bar"; Manage button hover text in Activity Bar; the profile icon becomes the Manage button, otherwise "displays a badge with the first two letters of the active profile"; Profiles editor; Folders & Workspaces association list.
- Default marking: "VS Code treats your current configuration as the Default Profile." and "If you are using the Default Profile, no profile name is displayed." Temp profiles get "an automatically generated name (such as Temp 1)". (https://code.visualstudio.com/docs/configure/profiles)
- Pattern: the *default is the absence of a marker*; non-default is surfaced with name/icon/badge. Warning relevant to our problem: this is exactly the "user may not realise" failure mode, accepted by VS Code because the default is the baseline.

### Windows Terminal (confirmed, partial)
- "Set the default profile that opens by typing Ctrl+Shift+T, ... or clicking the '+' icon." Setting: `defaultProfile` (GUID or name). (https://learn.microsoft.com/en-us/windows/terminal/customize-settings/startup)
- Settings UI marking of the default (e.g. a "Default" label) : unverified (page is about the JSON setting only).

### Zed (partially confirmed)
- Rules docs (raw docs source) describe migration only: "Default Rules are appended to your global `AGENTS.md` file"; non-default rules become Skills "user-invocable by slash command or @-mention". The docs page https://zed.dev/docs/ai/rules returned 404; how default rules are displayed in the agent panel: unverified.

### Codex CLI, Cursor (unverified)
- Codex: https://developers.openai.com/codex/guides/agents-md redirected (308) to learn.chatgpt.com, which I did not follow; raw repo docs only contained link stubs. /status output listing AGENTS.md: unverified.
- Cursor: docs URLs redirected to unexpected hosts (docs.grok.com / cursor.com/docs); not followed. "Always Apply" rule pills in chat: unverified from primary source here.

## Pattern summary (for design)
1. Where shown: on demand command (Claude Code), per-response collapsed list (Copilot, JetBrains), persistent panel with toggles (Cline), global chrome name/badge only for non-default (VS Code).
2. Never in the list/tree row itself in any surveyed tool (no row-level badge for rules found).
3. Auto vs user-added: by rule type/frontmatter (Cline, JetBrains), scope/location (Claude Code, Cline), or absence of marker (VS Code default). Explicit "default" tag next to a removable item: not found in any fetched source.
4. Icons: VS Code uses a profile icon/two-letter badge; Cline uses a scale icon as entry point. Icon-only indicators exist only for profile identity/entry points, not for default-vs-added.

Most expensive step: 16 WebFetch calls; two rounds, several redirected/NOT FOUND.

