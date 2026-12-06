# Built-in content: where the shipped original and the user's copy live

| Field | Value |
|---|---|
| Status | light |
| Date | 2026-12-07 |
| Feeds | S25 built-in layout (editable built-in content, reset to default, update of unedited files) |
| Sources | Orca local clone (source read), Microsoft Learn, VS Code docs, JetBrains docs, Debian Policy, dpkg man page |

## Conclusion

1. **"Two copies" is normal, but nobody shows two.** Every surveyed product that offers "reset to default" has the shipped original somewhere the app owns (inside the app/package, or re-obtainable from the package), and the user's editable data somewhere the user owns. The user sees and edits one thing; the original is never listed as a second item. (Confidence: high.)
2. **The original does not have to be a second file in the user/data area.** Two variants avoid it:
   - *Original stays in the install folder* (VS Code, Windows Terminal, JetBrains, Blender 미확인): the app update replaces it in place, so "the pristine copy" is simply the copy that shipped with the current version.
   - *Only a hash is kept* (Orca skills, dpkg conffiles): a receipt/database records the digest of what was last installed. Modified = current file digest != recorded digest. The bytes for reset/update come from the package itself, not from a stored copy.
3. **For small text files the overlay pattern (b) is most common for *settings/keybindings*; the full-copy-plus-hash pattern is the norm for *whole files/documents* (skills, conffiles, startup files).** A preset or instruction file is a whole document, not a key/value map, so (a)+hash fits better than a key overlay.
4. **Fit for our portable app (interpretation):** the shipped defaults folder next to the exe already *is* the pristine original — it is replaced on every update. So the design needs exactly: shipped folder (app-owned, read-only by convention, not listed in the library) + one editable copy in the user library + a small receipt in the data folder holding the digest last copied per file. No third "pristine backup" copy is needed. Naming/hiding: keep the shipped folder under an app-owned name (e.g. inside a `resources`/`defaults` folder) and have the UI list only the library copy, with a "modified" badge and "Reset to default".

## 1. Orca (source read, local clone `I:/Engram_Workspace/opensource/orca`)

**The app bundle holds only identity metadata, not the skill bytes.**
- `config/electron-builder.config.cjs`: "// Why: freshness detection needs immutable identity metadata from this exact" / "// app build, but never needs the skill package bytes or a runtime network read." with `from: 'resources/skills', to: 'skills'`.
- `resources/skills/` contains only `current-manifest.json`, `release-mapping.json`, `snapshot-registry.json` — per-file `exactSha256`, `textNormalizedSha256`, `packageDigest`, `gitTreeSha`.
- `src/main/skills/skill-bundle-artifacts.ts`: `resourceRoot = app.isPackaged ? process.resourcesPath : resolve(process.cwd(), 'resources')` and `const bundleRoot = join(resourceRoot, 'skills')`.
- The snapshot registry keeps digests of *past* releases too (`"releaseRevision": 1, "packageDigest": ...`), so Orca can recognise "this is an unedited older version" without keeping older bytes.

**The editable copy lives in a user-visible folder, one copy only.**
- `src/main/skills/skill-provider-destinations.ts:36`: `const canonicalRoot = join(scopeRoot, '.agents', 'skills')` (global scope = home; workspace scope = repo).

**The receipt lives in the app's userData, hashed by path.**
- `src/main/skills/skill-bundle-install-service.ts:156`: `const stateDirectory = join(input.orcaStateDirectory, 'skill-installs')`; `orcaStateDirectory` is `app.getPath('userData')` (`src/main/runtime/orca-runtime.ts:5237`).
- `src/main/skills/skill-install-provenance.ts`: `return join(stateDirectory, 'receipts', \`${skillInstallStateKey(canonicalPath)}.json\`)`; the key is sha256 of the normalised path. Receipt fields include `packageDigest`, `versionId`, `fileModes`, `installedAt`.

**State decision (update vs keep).**
- `src/main/skills/skill-install-planner.ts`: states `'missing' | 'unchanged' | 'clean-update' | 'modified' | 'unowned' | 'external-link' | 'name-collision'`. "`if (input.receipt && receiptDigest === input.receipt.packageDigest)`" → unchanged or `clean-update`; otherwise `modified`.
- `src/main/skills/skill-install-transaction-result.ts:66-67`: a modified/unowned copy is overwritten only when `input.conflictResolution === 'replace-and-discard-local'` — i.e. explicit "reset".
- Reset bytes come from the downloaded package (`join(dependencies.stateDirectory, 'skill-installs', 'downloads')`), not from a stored pristine copy.

Summary: Orca = pattern (a) without a local original: **1 visible copy + hash receipt**; original bytes re-fetched on demand.

## 2. Other products

| Product | Original (shipped) | User side | What the user sees | Source |
|---|---|---|---|---|
| Debian dpkg conffiles | In the .deb; only its MD5 is stored | The real file in /etc, edited in place | One file; side files `.dpkg-dist`/`.dpkg-old` appear only on conflict | Debian Policy, dpkg(1) |
| Windows Terminal | `defaults.json`, auto-generated, app-owned | `settings.json` in LocalAppData (overlay) | Settings UI = merged view; defaults.json only via Alt+Settings | Microsoft Learn |
| VS Code keybindings | Default rules in the app | `User/keybindings.json` (only customised entries) | Keyboard Shortcuts editor, merged, "Modified" marker | VS Code docs |
| VS Code snippets | Built-in snippets in the app | `Code/User/snippets/<lang>.json` (user's own) | Built-ins not editable; can be hidden | VS Code docs |
| JetBrains live templates | Predefined groups bundled in the IDE | `<config>/templates/*.xml`, only added/modified templates for predefined groups | One merged list | JetBrains docs |
| Blender | Factory startup inside the program (미확인) | `startup.blend` / `userpref.blend` in the user config dir (미확인) | One startup; "Load Factory Settings" | 미확인 (manual fetch failed 403/404) |
| Unreal | Engine content under the engine install | Project copy is a separate, independent asset | No reset link between them | 미확인 (not read) |

Quotes:
- Debian Policy (https://www.debian.org/doc/debian-policy/ap-pkg-conffiles.html): "The comparisons are done by calculating the MD5 message digests of the files" and "storing the MD5 of the file as it was included in the most recent version of the package". Unmodified on both sides: "it is left alone"; user only: "the user's changes will stay, silently"; maintainer only: "the new version will be installed"; both: "the user is prompted about the problem and must resolve the differences themselves".
- dpkg(1) (https://raw.githubusercontent.com/guillemj/dpkg/main/man/dpkg.pod): "dpkg can make a backup of the new unmodified conffile into pathname.dpkg-dist" and "dpkg can make a backup of the previous modified conffile into pathname.dpkg-old". No permanent pristine copy is described (the MD5 is kept in dpkg's database; exact file 미확인 from this read).
- Windows Terminal (https://learn.microsoft.com/en-us/windows/terminal/install): settings.json at "`%LOCALAPPDATA%\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json`" (unpackaged: "`%LOCALAPPDATA%\Microsoft\Windows Terminal\settings.json`"); defaults: "selecting Settings in the dropdown menu while holding Alt to open the `defaults.json` file ... This file is auto-generated and any changes to it will be ignored."
- VS Code keybindings (https://code.visualstudio.com/docs/configure/keybindings): "VS Code keeps track of the keyboard shortcuts you have customized in the keybindings.json file." and "The additional keybindings.json rules are appended at runtime to the bottom of the default rules".
- VS Code snippets (https://code.visualstudio.com/docs/editing/userdefinedsnippets): "// in file 'Code/User/snippets/javascript.json'"; "Yes, you can hide specific snippets from showing in IntelliSense".
- JetBrains (https://www.jetbrains.com/help/idea/sharing-live-templates.html): "Live template group configuration files are stored in the templates directory of the IDE configuration directory." and "For a modified predefined group, the file contains definitions of the added (or modified) live templates only."

## 3. Patterns

| Pattern | Examples | Disk copies | Reset | Fits |
|---|---|---|---|---|
| (a) original in app/package + full editable copy in user area | Orca (hash only, bytes re-fetched), dpkg (hash only), Blender (미확인) | 1 user copy + original inside app/package (+ hash receipt) | Copy the original over the user copy | Whole documents: skills, conffiles, startup files, presets |
| (b) original in app + user area holds only changes (overlay) | Windows Terminal, VS Code keybindings, JetBrains templates | Original in app + small diff file | Delete the override | Key/value settings, lists of items |
| (c) single copy, no reset | Unreal project copies (미확인), user snippets | 1 | None | Content the user fully owns |

How the original is kept out of sight:
- It lives in a folder the app owns and replaces on update (`resources`, the app package, the IDE jar), never in the user's library listing.
- When it is shown at all, it is behind an explicit "view defaults" action and marked read-only/ignored (Windows Terminal `defaults.json`, VS Code "Open Default Keyboard Shortcuts (JSON)").
- Side files appear only on conflict (dpkg `.dpkg-dist`), not permanently.
- State is a hash in an app-private store (Orca `userData/skill-installs/receipts/<sha256>.json`, dpkg database), not a second file.

Most common for small whole-file text content: (a) with a hash receipt. (b) dominates only for key/value settings. (Confidence: likely; sample is small.)

## Application to S25 (interpretation, not a finding)

- Shipped folder next to the exe = the original. It is replaced on update; nothing else needs to keep a pristine copy.
- Library = the one editable copy the UI lists.
- Data folder = a receipt per built-in file: digest of the version last copied (Orca-style `packageDigest`), plus optionally digests of previous releases so an unedited older copy is recognised (Orca `snapshot-registry.json`).
- On update: library digest == receipt digest → overwrite with new shipped file and update the receipt; otherwise mark modified and keep. "Reset to default" = copy the shipped file over and rewrite the receipt.
- The settings file could alternatively use (b) (overlay of changed keys) if it is key/value; 미확인 whether that matches the current settings design.

## Open items (미확인)

- Blender factory startup location and wording (manual pages returned 403/404).
- Unreal engine-content vs project-copy behaviour (not read).
- dpkg: exact file holding conffile MD5s (commonly the `Conffiles:` field of `/var/lib/dpkg/status`, not verified in this read).
