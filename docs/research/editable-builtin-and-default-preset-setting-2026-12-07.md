# Editable built-in content, its updates, and the "default for new agents" setting (light)

| Item | Value |
|---|---|
| Status | light — 2 collectors (product docs; local OSS source), main re-grepped Orca's planner states · 2026-12-07 · feeds S25 built-in mount (unlocked) and the setting "preset attached to new agents" |
| Conclusion | Editable built-ins with "keep the user's edited files, update the untouched ones" have two clear precedents: Debian conffiles (docs) and Orca's built-in skills (source: install-time hash per file; on update each file is unchanged / clean-update / modified / unowned; modified files are left out of the update and badged, the user chooses keep / replace). The opposite model — read-only defaults + a user diff file — is Windows Terminal, VS Code and vibe-kanban (vibe-kanban also forbids deleting a built-in). JetBrains marks modified bundled templates (blue) with "Restore defaults". Built-in vs user separation in lists: no primary precedent found for separator lines or icons; only "modified" markers. "Default for new X" = one dropdown in Settings (Windows Terminal Startup › Default profile, vibe-kanban Default Coding Agent, Orca Default Agent with Auto / No agent / an agent, plus a "Default" badge and "Set as default" on list items). Open design points (from Orca / t3code): a deleted built-in needs a tombstone so an update does not recreate it; decide whether a newer version of an edited built-in is announced (Orca badges, vibe-kanban silent); fallback when the selected default preset is deleted. |

## Main re-check (Orca source)
```
13:  | { kind: 'unchanged'; digest: string }
14:  | { kind: 'clean-update'; digest: string }
15:  | { kind: 'modified'; digest?: string }
16:  | { kind: 'unowned'; digest?: string }
58:      ? { kind: 'unchanged', digest: receiptDigest }
59:      : { kind: 'clean-update', digest: receiptDigest }
63:    return { kind: 'unchanged', digest: requestedDigest }
66:    return requestedDigest ? { kind: 'unowned', digest: requestedDigest } : { kind: 'unowned' }
src/main/codex-accounts/runtime-home-settings-test-fixtures.ts:95:    defaultTuiAgent: null,
src/main/codex-accounts/service-test-harness.ts:116:    defaultTuiAgent: null,
src/main/ipc/settings.test.ts:319:    listener({ defaultTuiAgent: 'codex' }, { defaultTuiAgent: 'codex' })
```

## Collector A — products (docs)
# Convention research A: editable shipped defaults (products, web)

Sources fetched via WebFetch (extracted quotes, not full page reads). Confidence marks: CONFIRMED = quoted from a primary doc; UNCONFIRMED = not found in what was fetched; INFERENCE = my reading.

## Bottom line
- No product found that lets users edit a shipped default in place AND documents a per-file "keep user edits, update untouched" upgrade rule, except Debian conffiles (exact precedent for the update rule) and JetBrains (editable bundled templates + "modified" marker + restore). The Engram decision is therefore a combination of two precedents: Debian rule for update, JetBrains for edit/mark/restore.
- Most apps (Windows Terminal, VS Code) do the opposite: defaults are read-only/auto-generated, user changes live in a separate overlay file. Engram's "not locked" design differs from them; the overlay model is the main alternative.
- "Default X for new Y" settings are almost always a single dropdown/picker, placed where new items are created (WT Startup page; VS Code new-terminal dropdown; JetBrains File > New Projects Setup).

## 1. Edit in place + update behavior

| Product | Editable in place? | On update | Status |
|---|---|---|---|
| Debian conffiles | Yes (admin edits /etc files) | See quotes below: user-edited stays, unedited gets new version, both edited = prompt | CONFIRMED |
| JetBrains live templates | Yes, "edit existing templates" | Update behavior of edited bundled templates not documented | edit CONFIRMED; update UNCONFIRMED |
| Windows Terminal | defaults.json: no. User edits settings.json | defaults.json is regenerated; user file untouched | CONFIRMED (doc) |
| VS Code defaults (settings, keybindings) | Defaults not edited; user overlay file | Overlay appended over defaults | overlay CONFIRMED; read-only-ness of default files UNCONFIRMED in fetched text |
| VS Code built-in snippets | Docs silent on editing | - | UNCONFIRMED |
| Unreal Engine Engine Content | Docs fetched did not cover it | - | UNCONFIRMED (not verified; license questions go to legal/licensing dept) |
| Obsidian | Help vault page 404'd/empty | - | UNCONFIRMED |

Quotes:
- Debian Policy, conffiles (https://www.debian.org/doc/debian-policy/ap-pkg-conffiles.html):
  - user modified, package unchanged: "the user's changes will stay, silently"
  - user unmodified, package new version: "the new version will be installed (with an informative message)"
  - both modified: "the user is prompted about the problem and must resolve the differences themselves."
  - neither: "it is left alone"
  (The doc has no dpkg prompt wording.) Mechanism (dpkg compares against the md5sum of the previously shipped version) is not in the fetched text: UNCONFIRMED here; INFERENCE from general dpkg knowledge.
- Windows Terminal (https://learn.microsoft.com/en-us/windows/terminal/install): "You can access the default settings for Windows Terminal by selecting **Settings** in the dropdown menu while holding Alt to open the `defaults.json` file in your default text editor. This file is auto-generated and any changes to it will be ignored." settings.json opens with Shift+Settings.
- VS Code keybindings (https://code.visualstudio.com/docs/configure/keybindings): "The additional `keybindings.json` rules are appended at runtime to the bottom of the default rules, thus allowing them to overwrite the default rules." and "The first rule that matches both the `key` and `when` clause, is accepted." Default list is for viewing ("view ... directly in the default `keybinding.json`").
- VS Code settings (https://code.visualstudio.com/docs/configure/settings): "This scope represents the default unconfigured setting values." Modified items are marked by "the colored bar on the left of the setting"; `@modified` filter lists settings differing from default.
- JetBrains live templates (https://www.jetbrains.com/help/idea/using-live-templates.html): "you can see all the available live templates, enable and disable them using checkboxes, edit existing templates"; "right-click the template which you want to restore and click Restore defaults."; "Abbreviations of modified default templates are shown in the list with blue font."
- JetBrains code style (.../configuring-code-style.html): "In IntelliJ IDEA, you cannot delete the bundled Project (project level) and Default (IDE level) code style schemes." (counter-example: some bundled items are undeletable). Doc has no "Restore defaults" wording for schemes: UNCONFIRMED.

## 2. Visual separation of built-in vs user items
- JetBrains: modified bundled item = blue abbreviation font (CONFIRMED). Live templates are grouped (groups tree); whether a bundled group has a distinct header/icon: UNCONFIRMED.
- VS Code Settings UI: change marker = colored bar at left (CONFIRMED) - marks "user changed vs default", not "built-in vs user item".
- VS Code snippets: Insert Snippet list mixes built-in, user, and extension snippets in one list ("this list also includes user snippets that you have defined, and any snippets provided by extensions you have installed") - no separation mentioned (CONFIRMED absence in the quote).
- Windows Terminal, Unreal ("Show Engine Content" toggle), Obsidian: UNCONFIRMED (docs fetched did not cover it).
- Useful pattern for Engram (INFERENCE): "modified" marker (JetBrains blue / VS Code bar) is the documented convention; a separator/icon for built-in was not found in primary docs.

## 3. Settings UI for "default X used for new Y"
- Windows Terminal: Settings > Startup > "Default profile" (https://learn.microsoft.com/en-us/windows/terminal/get-started: "Select **Startup** and choose the **Default profile** that you prefer."). JSON key `defaultProfile`, "Accepts: GUID or profile name as a string", "Necessity: Required" (no "none" option), default = PowerShell's GUID. Used by Ctrl+Shift+T, `wt new-tab`, '+' click. List contents (dropdown shows all profiles incl. user and auto-generated) - dropdown contents INFERENCE, not quoted.
- VS Code: "The default profile can be defined manually with the `terminal.integrated.defaultProfile.*` settings." "Select Default Profile is located at the bottom of the dropdown menu attached to the new terminal button". Per-platform keys. Default if unset: "`$SHELL` on Linux and macOS and PowerShell on Windows." No explicit "none" option documented.
- JetBrains: File | New Projects Setup | Settings for New Projects ("you can set the new default settings for your projects"). Whole-settings-page copy, not a single dropdown. Code style: Project scheme vs Default (IDE-level) scheme.
- Pattern (CONFIRMED across WT/VS Code): single value, always one of existing items, falls back to a hard default; none of the documented ones offers "none". INFERENCE: Engram's "none" choice has no direct precedent in these three; a "none" entry would be a new convention.

## Gaps (not verified, budget used ~17 fetches)
Unreal Engine Engine Content editability and upgrade behavior; Obsidian shipped content; WT defaults.json/stub-profile merge details (SettingsSchema.md moved); JetBrains update behavior for edited bundled items and bundled-item icons; Debian dpkg md5sum mechanism. Suggest follow-up reading JetBrains platform source (e.g. DefaultSchemeActions / TemplateSettings "modified" tracking) if exact mechanism needed.


## Collector B — agent OSS apps (source)
# Collect B — how agent-orchestration OSS ships DEFAULT agent instructions / profiles / presets

Scope: local clones under `I:/Engram_Workspace/opensource/` (read-only snapshots; orca = `df7460af` 2026-08-20 shallow, vibe-kanban/t3code = blobless 2026-09-19, cline = old shallow). Current upstream behaviour was NOT re-checked (no `gh`), so everything below is "as of the clone".

## Bottom line

- **Closest precedent for "editable built-in + update only untouched files" = Orca's bundled skills** (`I:/Engram_Workspace/opensource/orca/skills/`). Orca installs them into the user's agent skill dir with an install *receipt* (digest), and on update classifies each copy as `unchanged` / `clean-update` / `modified` / `unowned`; modified copies are left alone and the user is offered `keep-local` / `replace-unmodified` / `replace-and-discard-local`. This is exactly the policy Engram decided, implemented per-package by content hash.
- **Closest precedent for "built-in defaults + Settings picks the default for new tasks" = vibe-kanban executor profiles.** Defaults are a compiled-in JSON; the user file stores only *diffs*; unmodified built-ins therefore follow app updates automatically, modified ones keep the user's version. BUT vibe-kanban **forbids deleting** built-in executors/configurations (server-side error) — the opposite of Engram's "deletable" choice.
- **Orca's "Default Agent" setting** is the nearest UI precedent for Engram's "preset attached to new agents": a 3-way choice **Auto (null) / No agent (blank) / specific agent**, plus a "Default" badge and "Set as default" action on the agent row.
- No surveyed app ships a *default priming instruction file* for agents that the user edits as a file in a library. Orca's agent-facing default text (dispatch preamble) is a code constant, not user-editable. t3code / cline: nothing equivalent found (see below).

## 1. Orca

### 1a. Bundled skills (built-in content installed into user space) — the strongest match
- Source of the default: repo folder `I:/Engram_Workspace/opensource/orca/skills/<name>/` (computer-use, linear-tickets, orca-cli, orca-emulator, orca-emulator-android, orca-linear, orca-per-workspace-env, orchestration) + `I:/Engram_Workspace/opensource/orca/skill-stubs/*.md`; a generated manifest (`SkillBundleManifest`, `I:/Engram_Workspace/opensource/orca/src/shared/skill-freshness.ts`) stores per-file sha256 (`exactSha256`, `textNormalizedSha256`) and a `packageDigest` per release (`SkillReleaseMapping`).
- Where it lives at runtime: copied into the agent's global skill directory (user space); install bookkeeping in `userData/skill-installs` (`I:/Engram_Workspace/opensource/orca/src/main/index.ts:2446` — `join(app.getPath('userData'), 'skill-installs')`).
- Editable/deletable: yes — they are plain files in the user's skill dir; Orca does not lock them.
- Update rule — `inspectSkillCanonicalState` in `I:/Engram_Workspace/opensource/orca/src/main/skills/skill-install-planner.ts`:
  ```ts
  | { kind: 'missing' } | { kind: 'unchanged'; digest } | { kind: 'clean-update'; digest }
  | { kind: 'modified'; digest? } | { kind: 'unowned'; digest? } | { kind: 'external-link' } | { kind: 'name-collision' }
  ...
  if (input.receipt && receiptDigest === input.receipt.packageDigest) {
    return receiptDigest === input.manifest.packageDigest ? { kind: 'unchanged' } : { kind: 'clean-update' }
  }
  ```
  i.e. on-disk == what Orca last installed (receipt) -> safe to replace; on-disk differs from receipt -> `modified`; no receipt -> `unowned`.
- Conflict choices: `'keep-local' | 'replace-unmodified' | 'replace-and-discard-local'` (`I:/Engram_Workspace/opensource/orca/src/main/skills/skill-bundle-install-service.ts:39`); `conflictResolution?: 'replace-unmodified' | 'replace-and-discard-local' | 'cancel'` (`skill-install-transaction.ts:57`).
- UI marking: freshness status `'current' | 'outdated' | 'newer-known' | 'unrecognized' | 'inaccessible'` (`skill-freshness.ts`); `isSkillCopyNeedingAttention` drives an amber badge + a review dialog. Unrecognized = "may be modified", excluded from the update (`skill-package-identity.ts` comment ~l.26-29: "'unrecognized' — reported as \"may be modified\", left out of the update").
- Lessons from their comments worth copying: (1) ignore OS-authored files (`.DS_Store`, `Thumbs.db`, `desktop.ini`, `._*`) when deciding "modified" (`OS_METADATA_FILE_NAMES`, `skill-package-identity.ts`) — otherwise a Finder/Explorer visit marks the built-in as user-modified forever; (2) a text-normalized hash (`textNormalizedSha256`, line-ending insensitive) is used for text files so CRLF/LF conversion does not count as an edit; (3) "newer-known" (bytes from a newer release) is not flagged as drift.

### 1b. Default agent setting (Settings "default for new workspaces")
- `defaultTuiAgent: TuiAgent | 'blank' | null` in `I:/Engram_Workspace/opensource/orca/src/shared/global-settings-types.ts:~293-298`:
  ```ts
  /** Which agent to pre-select in the new-workspace composer.
   *  - null: auto (first detected agent)
   *  - 'blank': blank terminal (no agent launched)
   *  - TuiAgent: a specific agent id */
  ```
  Default value `defaultTuiAgent: null` (`I:/Engram_Workspace/opensource/orca/src/shared/constants.ts:317`). Used at launch: `const preferredAgent = requestedAgent ?? settings.defaultTuiAgent` (`src/main/runtime/orca-runtime.ts:23652`) — explicit choice beats the setting.
- UI strings (`I:/Engram_Workspace/opensource/orca/src/renderer/src/i18n/locales/en.json` ~6205-6228): "Default Agent", "Pre-selected agent when opening a new workspace.", options "Auto" / "No agent (blank terminal)" / "Installed"; row badge "Default", actions "Set default" / "Set as default"; per-agent "Customize command", "Reset".
- It is a *pre-selection* in the composer, not a forced attach — the user can change it per workspace.
- `agentCmdOverrides: Partial<Record<TuiAgent,string>>` — "A missing key means use the catalog default binary name." (`global-settings-types.ts:350-351`): sparse overrides over a code-constant catalog, with "Reset" removing the override.

### 1c. Agent-facing default prompt text
- `buildDispatchPreamble` in `I:/Engram_Workspace/opensource/orca/src/main/runtime/orchestration/preamble.ts` — code constant ("You are working inside Orca, a multi-agent IDE. You are a dispatched worker."). Not user-editable; updates ship with the app. Not surfaced in Settings (미확인 whether any override exists; none found in grep).

## 2. vibe-kanban — executor profiles

- Default lives as a **bundled file compiled into the binary**: `const DEFAULT_PROFILES_JSON: &str = include_str!("../default_profiles.json");` (`I:/Engram_Workspace/opensource/vibe-kanban/crates/executors/src/profile.rs:59`; file `crates/executors/default_profiles.json`; also `default_mcp.json`).
- User data: `profiles.json` at `workspace_utils::assets::profiles_path()` stores **only overrides**. `ExecutorConfigs::load()` = defaults, then `merge_with_defaults(defaults, user_overrides)`; `save_overrides()` "only saves what differs from defaults" via `compute_overrides` (profile.rs ~l.270-400).
- Effect on app update: unmodified built-in configurations are not stored, so they always follow the new `default_profiles.json`; a modified configuration is stored whole and therefore **shadows the new default forever** (whole-config granularity, no 3-way merge; no "default changed upstream" notice found — 미확인 beyond this file).
- Delete: **forbidden for built-ins** — `compute_overrides` returns `ProfileError::CannotDeleteExecutor` / `ProfileError::CannotDeleteBuiltInConfig { executor, variant }` if a default executor or configuration is missing. UI (`I:/Engram_Workspace/opensource/vibe-kanban/packages/web-core/src/shared/dialogs/settings/settings/AgentsSettingsSection.tsx`) only disables Delete when `configCount <= 1` (l.~575), so a built-in delete fails at save time (server error) rather than being greyed out.
- Default marking: brand badge `settings.agents.editor.isDefault` = "Default" on the executor that matches `config.executor_profile` (AgentsSettingsSection l.~390-418); per-config menu "Make Default" (StarIcon, disabled when already default) and "Delete" (TrashIcon). No separate visual for built-in vs user configs found.
- Settings default for new tasks: `executor_profile: ExecutorProfileId` in config (`crates/services/src/services/config/versions/v8.rs:39`), two dropdowns (agent + variant) in `GeneralSettingsSection.tsx` ~l.431-505. Strings (`packages/web-core/src/i18n/locales/en/settings.json:70-79`): title "Default Coding Agent", "Choose the default coding agent for tasks.", label "Default Agent Configuration", helper "Choose the default agent configuration to use when creating a workspace.", variant default "DEFAULT". On first run the server seeds it with a recommended profile (`crates/local-deployment/src/lib.rs:102-104`, `get_recommended_executor_profile`). No "none" option (an executor is always required).

## 3. t3code
- No default agent instructions / preset / profile concept found (grep for default prompt/instruction/preset/profile/builtin in `packages/contracts/src` returned only browser profiles and fonts).
- Nearest analogues: `defaultModelSelection: Schema.NullOr(ModelSelection)` per project (`I:/Engram_Workspace/opensource/t3code/packages/contracts/src/orchestration.ts:525` etc.) — null allowed = "no default"; `SourceControlWritingStyleSettings.customInstructions` default `""` with mode `repo_conventions | conventional_commits | custom` (`settings.ts:~899-911`), and the settings UI shows a reset when `style.customInstructions !== defaults.customInstructions` (`apps/web/src/components/settings/SourceControlWritingSettings.tsx:95,143`). Default = code constant, user value stored as override; reset-to-default button.

## 4. cline
- No shipped default rules file. Rules are user/project files: global `.clinerules/` dir created empty by migration (`I:/Engram_Workspace/opensource/cline/apps/vscode/src/core/storage/state-migrations.ts:80` "Create global .clinerules directory if it doesn't exist"), per-file on/off toggles (`globalClineRulesToggles` / `localClineRulesToggles`, `ClineRulesToggleModal.tsx`), injected with a header via `clineRulesGlobalDirectoryInstructions` (`core/prompts/responses.ts:315`).
- Built-in system prompt: code inside the extension (not located in this shallow clone — `core/prompts/` contains only `responses.ts`; 미확인). Not editable from UI in this snapshot (미확인).
- Takeaway: per-item enable toggles instead of delete — an alternative for "built-in on/off".

## 5. hcom (quick)
- Bundled scripts are compile-time constants (`crate::scripts::SCRIPTS`, source in `src/scripts/bundled/`); user scripts in `~/.hcom/scripts/` are listed alongside them (`get_scripts`, `I:/Engram_Workspace/opensource/hcom/src/bootstrap.rs:~360-385`). Built-ins are not copied to disk, so not editable/deletable; a user file with the same name merges in the name list (precedence at execution 미확인).
- Terminal presets: built-in preset table + user `[terminal.presets.<name>]` in TOML can override a built-in by name (`src/config.rs:~1098-1111`, test `user_defined_override_exempt_from_builtin_platform_gate`). Pattern = "code default, user override by same name".

## 6. paseo, herdr
- Not inspected (budget). 미확인.

## Patterns, mapped to Engram's decision

| Pattern | Who | Edit | Delete | On update |
|---|---|---|---|---|
| Copy into user space + install receipt/hash; replace only if untouched | Orca skills | yes | yes | unmodified -> replaced; modified -> kept, flagged "may be modified", user chooses keep/replace |
| Compiled default + sparse user override file | vibe-kanban profiles, Orca agentCmdOverrides, t3code settings | yes (as override) | no (VK errors) | unmodified follows new default automatically; modified shadows forever |
| Code constant, not exposed | Orca preamble, cline system prompt | no | no | always newest |
| Code default + same-name user override | hcom presets | yes (by shadowing) | no | built-in updates; override wins |

Engram's "editable + deletable files in a library mount, untouched files updated" matches **Orca's skill model**; to implement it one needs a per-file record of what was last installed (hash), not just the new bundled hash. Open design points the precedents expose: (a) what to do when the user *deleted* a built-in file — Orca's `missing` state means "install"; Engram must decide whether to re-seed (probably not: record a tombstone); (b) ignore OS metadata files and line-ending differences when hashing; (c) whether to surface "a newer built-in exists but you modified yours" (Orca: badge + review dialog; VK: silent).

Settings "preset attached to new agents": Orca's 3-state (Auto / No agent / specific) and VK's single required dropdown + "Default" badge + "Make Default" in the list are the two presentations; Engram's (built-in default · user preset · none) maps directly onto Orca's shape (null-ish default / 'blank' / specific id). If the chosen preset is deleted, a fallback is needed — t3code browser defaults comment: "A default pointing at a deleted profile falls back rather than opening..." (`apps/web/src/browser/browserDefaults.ts:57`).

