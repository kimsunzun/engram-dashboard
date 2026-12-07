# Where apps keep shipped default content vs the user's copy, and how they name the folders (light)

| Item | Value |
|---|---|
| Status | light — 2 collectors (docs), main did not re-open sources · 2026-12-08 · feeds S25 built-in layout (original vs user-editable copy) |
| Conclusion | Three patterns. (1) Two roots with the same inner structure, only the root differs: Blender (install `<ver>/datafiles` vs user config; app templates `bl_app_templates_system` / `_user`), GIMP (`share/gimp/<ver>` vs user profile), OBS (`data/obs-studio` vs `%APPDATA%\obs-studio`), Sublime (`Packages/*.sublime-package` vs `Packages/User`). (2) One folder, file-name affix: Notepad++ `langs.model.xml` → `langs.xml`; Unreal `Base*.ini` / `Default*.ini` / `User*.ini`. (3) Portable copy-on-first-run: PortableApps.com `App/DefaultData/` copied to `Data/` (미확인 — site blocked). Common words: original = system / data / model / Base / DefaultData; user = user / config / User / Data. Portable apps keep the originals inside an app-owned folder and expose one user data folder at the top. |

## Collector A — creative/desktop apps
# Collect A: where shipped originals vs user copies live (creative/desktop apps)

Sources fetched: 11 pages/files (docs + OBS source). Items not verifiable from fetched text are marked UNVERIFIED (미확인).

## Blender (docs.blender.org/manual/en/latest/advanced/blender_directory_layout.html)
- System (shipped) dir: "System directories store files that come bundled with Blender and are required for it to function." Windows zip: `./5.3/` next to blender.exe; installer: `%ProgramFiles%\Blender Foundation\Blender\5.3\`.
- User dir: Windows `%USERPROFILE%\AppData\Roaming\Blender Foundation\Blender\5.3\`.
- Portable: "create a folder named portable ... Next to the Blender executable, in the unzipped folder. This folder will then store preferences, startup file, installed extensions and presets." (user data lives beside the exe, in `portable/`, not in the version folder.)
- Same subfolder names in BOTH roots, user overrides/adds: "./datafiles ... Located in both user and system directories. User data files either override or add to system data files."; "./scripts ... Located in both"; "./extensions ... Located in both".
- User-only: `./config` (startup.blend, userpref.blend, recents.toml, bookmarks.txt), `./autosave`.
- App templates: `{BLENDER_USER_SCRIPTS}/startup/bl_app_templates_user` vs `{BLENDER_SYSTEM_SCRIPTS}/startup/bl_app_templates_system` (suffix _user / _system distinguishes the two). User state for a template: `./config/{APP_TEMPLATE_ID}/startup.blend`.
- Factory startup file: not located as a visible file in the fetched doc (built into the binary; "Load Factory Settings" is a menu action) -> UNVERIFIED on disk.
- Pattern: shipped = "version folder" (5.3/) with datafiles, scripts; user = same-named subfolders in a separate root; user-only state in `config/`.

## Notepad++ (npp-user-manual.org/docs/config-files/)
- Quote: "For the ones that have an <XXX>.model.xml file in the Notepad++ application directory, all you have to do is delete your per-user <XXX>.xml (from %AppData%\Notepad++\ ...) and restart Notepad++, and Notepad++ will copy the <XXX>.model.xml version into the right place for you."
- Exact names: `langs.model.xml` -> `langs.xml`; `stylers.model.xml` -> `stylers.xml`; `config.model.xml` -> `config.xml`; since v8.9.3 also `shortcuts.model.xml`, `contextMenu.model.xml`; `toolbarButtonsConf_example.xml` (copy to user dir to enable).
- Quote: "keep the stylers.model.xml and langs.model.xml, because those are the model files that are used to create the files in %AppData%."
- Portable mode: `doLocalConfig.xml` in the exe folder makes the user copies live in the same folder as the models (original+copy side by side, distinguished only by the `.model` infix).
- Update merge: "Starting in v8.8.9, Notepad++ will compare the langs.xml to the most-recent langs.model.xml, and add in any missing information" using a `modelDate` attribute -> a tracked-version approach, not a modified flag.
- Pattern: same folder, filename infix `.model` for the pristine original; user copy has the plain name. No separate folder.

## Unreal Engine (dev.epicgames.com/documentation/en-us/unreal-engine/configuration-files-in-unreal-engine)
- Load order quoted: `Engine/Config/Base.ini`, `Engine/Config/Base<CATEGORY>.ini`, `<PROJECT_DIRECTORY>/Config/Default<CATEGORY>.ini`, ... `<LOCAL_APP_DATA>/Unreal Engine/Engine/Config/User<CATEGORY>.ini`, `<PROJECT_DIRECTORY>/Config/User<CATEGORY>.ini`.
- Naming: engine-shipped = `Base*.ini` under `Engine/Config/`; project-level override = `Default*.ini` under `<Project>/Config/`; per-user = `User*.ini`. Prefix (Base / Default / User) denotes layer; same-named `Config` folder at each layer.
- `Saved/Config` (generated per-machine ini): not present in the fetched page -> UNVERIFIED here (known from practice, not quoted).
- Content: Engine/Content vs project Content: not checked in fetched docs -> UNVERIFIED. (Engine content is referenced as `/Engine/...`, project as `/Game/...` in the quoted example `/Engine/Maps/Templates/OpenWorld` vs `/Game/ThirdPerson/Maps/...`.)

## OBS Studio (obsproject.com/kb/portable-mode; obs-studio source frontend/utility/platform-windows.cpp, libobs/util/platform-windows.c)
- Portable: "Portable Mode loads the OBS configuration directory from the same path that the application is stored"; enable via empty `portable_mode` / `portable_mode.txt` in root, exe at `bin/64bit/obs64.exe`.
- Source: `GetDataFilePath` checks `"data/obs-studio/"` (shipped data, relative to install) then `OBS_DATA_PATH "/obs-studio/"`. Non-portable user config: `os_get_config_path` = CSIDL_APPDATA (`%APPDATA%\obs-studio`). Portable config folder name inside the unzipped dir: `config/` (from OBS_CONFIG docs/practice; not shown in fetched text -> UNVERIFIED).
- Pattern: shipped = `data/obs-studio/`; user = `config/obs-studio` or `%APPDATA%\obs-studio`. Different top-level names (data vs config).

## Krita (docs.krita.org/en/reference_manual/resource_management.html)
- Quote: "All resources are stored in the resource folder. This folder can be configured in the general preferences." Default: Windows `%APPDATA%\krita\`, Linux `$HOME/.local/share/krita/`, macOS `~/Library/Application Support/Krita/`.
- Shipped resources: install-side `share/krita` not stated in fetched docs -> UNVERIFIED. Krita 5 imports bundled resources into the resource folder and tracks them in a SQLite cache ("Krita creates a SQLite cache in which it keeps the tags, names, version").
- Pattern: user folder is called "resource folder"; bundles are `.bundle` files.

## GIMP (man page www.gimp.org/man/gimp.html; docs 3.0 folder pages 404'd)
- Quote: "GIMP's data files are stored in /usr/share/gimp/3.0" (GIMP3_DATADIR); "system-wide configuration files are stored in /usr/etc/gimp/3.0"; user: "$XDG_CONFIG_HOME/GIMP/3.2/..." with `brushes`, `curves`, `levels` etc.
- "placing a file with a name identical" style override is stated for Inkscape (below); GIMP: system `brushes` vs user `brushes` in parallel (quote: "/usr/share/gimp/3.0/brushes - system wide brush files. $XDG_CONFIG_HOME/GIMP/3.2/brushes - user created and installed brush files").
- Pattern: identical subfolder names; difference is the root: system "datadir" (`share/gimp/<ver>`) vs user "GIMP/<ver>" in config.

## Inkscape (inkscape.org/doc/inkscape-man.html)
- `--system-data-directory`: "where data files that ship with Inkscape are stored ... stock resources (filters, fonts, markers, color palettes, symbols, templates)". Override: INKSCAPE_DATADIR.
- `--user-data-directory`: "Custom extensions and resources ... should be installed into their respective subdirectories in this directory. In addition placing a file with a name identical to one in the system data directory here allows to override most presets from the system data directory (e.g. default templates, UI files, etc.)." Override: INKSCAPE_PROFILE_DIR.
- Windows folder names (share/inkscape, %APPDATA%\inkscape): not in fetched text -> UNVERIFIED.
- Pattern: same-named subdirs (templates, symbols, ...); override by identical file name in user dir.

## Cross-app summary
- Same subfolder names, different roots: Blender, GIMP, Inkscape, Unreal (Config).
- Same folder, name infix: Notepad++ (`.model.xml`).
- Different top-level names: OBS (data vs config).
- Portable convention: user data in a sibling folder next to the exe (Blender `portable/`, OBS `config` via portable_mode, Notepad++ `doLocalConfig.xml`).
- Shipped content is treated as read-only "system"/"data"/"model"/"Base"; user layer is "user"/"config"/"Default"/"User".


## Collector B — developer tools and portable apps
# Branch B - built-in original vs user copy layout (developer tools and portable apps)

Confidence legend: [verified] = quoted from a fetched page this session; [recalled] = from model memory, NOT fetched (treat as 미확인 until checked).
Fetches used: 14 (4 failed: portableapps.com 403 x2, web.archive.org blocked, mozillazine Anubis wall, mozilla support page empty).

## Summary table (original folder name | user folder name)
| App | Pristine/shipped | User/editable | Same unzipped folder? |
|---|---|---|---|
| VS Code portable | (install root; built-in ext under resources/app/extensions [recalled]) | `data/` next to Code.exe (`code-portable-data` on macOS) | yes (sibling) |
| Sublime Text | `<executable_path>/Packages/*.sublime-package` ("Shipped Packages") | `<data_path>/Packages/`, `<data_path>/Installed Packages/`, `Packages/User` | portable: Data/ beside exe [recalled] |
| Neovim | `<prefix>/share/nvim/runtime` ($VIMRUNTIME) | `~/.config/nvim` (Win: `~/AppData/Local/nvim`) | no (separate dirs) |
| JetBrains | install dir (bundled) [no doc on it] | `%APPDATA%\JetBrains\<product><version>` | no; relocatable via idea.*.path |
| Git | `$(prefix)/etc/gitconfig` | `~/.gitconfig`, `$XDG_CONFIG_HOME/git/config` | prefix-relative (PortableGit) |
| Windows Terminal | built-in defaults.json (embedded; shown via Alt+Click Settings) [recalled] | settings.json in LocalState; portable zip uses `settings/` next to exe with a `.portable` marker [recalled] | portable: yes |
| PortableApps.com | `App/DefaultData/` | `Data/` | yes, same app folder [recalled] |
| Firefox | `<install>/defaults/pref`, `browser/defaults`, omni.ja [recalled] | profile dir (Profiles/<id>.default) | no |

## Verified findings

### VS Code portable mode
URL: https://code.visualstudio.com/docs/editor/portable
- Layout quoted: "|- VSCode-win32-x64-1.84.2 / |- Code.exe (or code executable) / |- data / |- bin ..."
- "The `data` folder will override the `--user-data-dir` and `--extensions-dir`"
- macOS: "place the data folder as a sibling of the application itself"; default name `code-portable-data` (Insiders: `code-insiders-portable-data`).
- Non-portable sources: %APPDATA%\Code, %USERPROFILE%\.vscode\extensions.
- Inside data/: user-data and extensions; "you can create an empty `tmp` directory inside the `data` folder."
- Page does NOT say where built-in files are. [recalled] built-ins: <install>/resources/app/extensions (built-in extensions) vs data/extensions (user-installed).
- Pattern: shipped content has no special name (it is just the app tree); user stuff is one plain-named sibling folder `data`.

### Sublime Text
URLs: https://www.sublimetext.com/docs/packages.html ; https://docs.sublimetext.io/guide/extensibility/packages.html
- "In general, <executable_path>/Packages/ is for packages that ship with Sublime Text," ; "<data_path>/Installed Packages/ is for packages installed by the user."
- "Loose packages may be stored in: <data_path>/Packages/" ; "any loose files in the package directory will override files stored in the .sublime-package file."
- Override example: create `<data_path>/Packages/Python` to override shipped Python package files.
- Community doc: "default packages as zip archives in `Application/Packages` (short: `Shipped Packages`)" ; "This folder is not intended to be modified by the user." ; "Shipped packages are reinstated during every Sublime Text update."
- User settings: `Packages/User/Preferences.sublime-settings`.
- Pattern: originals are read-only zipped (*.sublime-package) in the exe folder; user overrides are loose same-named folders under Data/Packages. Name overlap ("Packages" in both places) is deliberate: same package name = override. Portable layout not on these pages (미확인; [recalled] portable = Data/ folder beside exe).

### Neovim
URL: https://raw.githubusercontent.com/neovim/neovim/master/runtime/doc/starting.txt
- "The environment variable "$VIMRUNTIME" is used to locate various support files"; lookup: $VIMRUNTIME, "$VIM/runtime", $VIM, then "If "../share/nvim/runtime" exists relative to |v:progpath|, it is used."
- User config: Unix `~/.config/nvim`, Windows `~/AppData/Local/nvim` (init.vim / init.lua); $XDG_CONFIG_HOME overrides.
- Pattern: shipped = `runtime` (read-only, found relative to executable); user = `nvim` under config root. Names differ (runtime vs nvim) and live in unrelated trees. Doc says nothing about portable mode (확실 absent).

### JetBrains
URL: https://www.jetbrains.com/help/idea/directories-used-by-the-ide-to-store-settings-caches-plugins-and-logs.html
- Config: %APPDATA%\JetBrains\<product><version>; System: %LOCALAPPDATA%\JetBrains\<product><version>; Plugins: %APPDATA%\JetBrains\<product><version>\plugins; Logs: ...\log.
- Overrides: `idea.config.path`, `idea.system.path`, `idea.plugins.path`, `idea.log.path` in idea.properties ("if you want to create a portable installation").
- Page gives no bundled-file location. [recalled] bundled plugins in <install>/plugins, jars in <install>/lib, defaults in lib/*.jar resources; install bin/idea.properties.
- Pattern: user dir keyed by product+version; originals are inside the install tree with no named "defaults" folder; defaults are compiled into jars.

### Git for Windows / git
URL: https://git-scm.com/docs/git-config
- "$(prefix)/etc/gitconfig - System-wide configuration file."; "$XDG_CONFIG_HOME/git/config", "~/.gitconfig - User-specific".
- "%(prefix)/ ... relative to Git's "runtime prefix", i.e. relative to the location where Git itself was installed."
- Pattern: system-level file under install tree `etc/gitconfig` (an editable-but-shipped file, not a pristine copy), user file in home. No default-copy mechanism. Page has no "portable" term.

### Windows Terminal
URL: https://learn.microsoft.com/en-us/windows/terminal/troubleshooting (and /install) - fetched pages only confirm `settings.json` as the user file; they did NOT cover defaults.json location or portable mode (미확인).
- [recalled] defaults.json is compiled into the app (embedded resource), opened with Alt+Click on Settings; user file is settings.json in %LOCALAPPDATA%\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState. Unpackaged zip: create `.portable` file next to exe, settings go to `settings` folder beside exe. Verify at https://learn.microsoft.com/en-us/windows/terminal/ docs / GitHub microsoft/terminal.

### PortableApps.com format - 미확인 (fetch blocked, 403)
Target: https://portableapps.com/development/portableapps.com_format
- [recalled, not verified] layout: `<AppName>Portable/` containing `App/` (binaries; `App/AppName/`), `App/DefaultData/` (pristine defaults, copied to Data on first run when Data is missing), `App/AppInfo/` (appinfo.ini, icons), `Data/` (user settings/profile), `Other/` (help, source), plus the launcher `AppNamePortable.exe`.
- This is the closest convention to our case: original = `App/DefaultData` ("Default" + "Data"), user = `Data`, both under one app folder, originals nested under App/ so the root shows only user-facing `Data`.

### Firefox - 미확인 (both docs failed)
- [recalled] shipped: <install>/defaults/pref/*.js, <install>/browser/defaults/preferences, <install>/distribution/ (policies.json, extensions), most resources packed in omni.ja; user: %APPDATA%\Mozilla\Firefox\Profiles\<random>.<name>. Portable Firefox (PortableApps) uses Data\profile.
- Pattern: originals named `defaults` (and `distribution` for admin overrides); user = `Profiles`.

## Naming patterns observed
1. Originals nested in app tree under a generic or purpose word: Packages (Sublime, zipped), runtime (Neovim), defaults (Firefox), DefaultData (PortableApps), etc (Git).
2. User side is a short plain noun at the top: data (VS Code), Data (PortableApps, Sublime portable), User (Sublime Packages/User), nvim/config roots.
3. Same-name-overrides convention (Sublime Packages vs Data/Packages) makes lookup order, not folder name, the disambiguator.
4. Portable apps that keep both in one folder (VS Code, PortableApps) hide originals deeper (App/, resources/app) and expose a single top-level data folder.
5. Pristine-copy-to-user-on-first-run exists only in the PortableApps format (DefaultData -> Data); others use overlay/override.

Most expensive step: 14 WebFetch calls (4 failed on blocked sites).

