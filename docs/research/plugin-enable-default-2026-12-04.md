# New third-party plugins: active on install or opt-in? (2026-12-04)

- Status: medium · cross-family reviewed (FIX applied) · topic of S52 plugin trust gate (T-165, ADR-0452 context). Decision: pending (user).
- Question: when a new third-party plugin appears (UI install or a folder dropped by hand), is it active at once or off until the user enables it; which is dominant?

## Bottom line (after cross-family review — Codex gpt-6.2-sol high, FIX applied)
- **There is no single dominant default; it splits by install path.**
  - **UI install from a catalog/marketplace → active at once, consent asked at the install moment.** Editors/IDEs: VS Code (publisher-trust dialog on first install from a publisher, since 1.97, Jan 2025; CLI/VSIX installs do not trust the publisher automatically), JetBrains (signature warning for unsigned/revoked plugins at install; a third-party notice — current wording unconfirmed), Eclipse (p2 "selectively prompts for artifact trust" for unsigned or untrusted signers), Zed (no install prompt found; a global capability allowlist, default unrestricted). Blender's install operator has `enable_on_install=True`.
  - **Files placed by hand into a plugins folder → often discovered but NOT enabled until the user turns them on** in apps where users manage plugin folders: Godot ("Click on the Enable checkbox to enable the plugin" after copying into addons/), WordPress ("click Activate for the transferred plugin"), Obsidian ("To use an installed plugin, you need to enable it", after turning off Restricted Mode), Unreal/Fab (enable the plugin after engine install). Editors differ: Neovim loads pack/*/start automatically (pack/*/opt needs :packadd), Eclipse dropins install silently.
  - **Browsers block or gate sideloading** (Firefox ended installer sideloading in 74; Chrome external installs need a confirmation dialog on Windows/macOS; unpacked extensions need Developer Mode from Chrome 134).
- **Closest analogue to S52:** VS Code's agent plugins (they run tools for an AI agent) prompt on first install from a new marketplace and require explicit local installation/registration — not "active on presence".
- **A file's presence in a folder does not show who put it there** (reviewer finding, refutes treating folder presence as consent in general).
- Global gates used alongside: VS Code Workspace Trust, Zed Worktree Trust (Dec 2025, project tools start in Restricted Mode) + capability allowlist, Sublime Safe Mode, Obsidian Restricted Mode.

## How this was checked
Two collectors (editors/IDEs; apps/browsers/tools), 3–5 searches per app. Collector 2 read search summaries only (no page fetched) — its rows are capped at 가능성 높음/불확실. Main grounding: Obsidian help page fetched (quotes below); VS Code quotes come from the official docs as the collector quoted them; Blender and the Chrome 134 claim could not be fetched (403 / 404) and stay unconfirmed.

## Evidence (load-bearing)
- VS Code: "VS Code shows a dialog prompting you to confirm that you trust the publisher of that extension." / CLI installs: "the extension's publisher is not automatically trusted." / "Extensions have the same permissions as VS Code itself." / "Extensions that have not opted into Workspace Trust are disabled by default in Restricted Mode." (code.visualstudio.com/docs/configure/extensions/extension-runtime-security; .../workspace-trust) — 확실.
- Obsidian: "To install a community plugin, you must first turn off Restricted Mode." "To use an installed plugin, you need to enable it." "Community plugins run third-party code on your behalf that could potentially do harm." (obsidian.md/help/community-plugins, fetched 2026-12-04) — 확실.
- Zed: "By default, no limitations are applied to extensions." Default grants { "kind": "process:exec", "command": "*", "args": ["**"] }; "Restrictions apply to all extensions at once." (zed.dev/docs/extensions/capabilities) — 확실 (collector quote).
- Neovim: "Nvim scans all directories in 'packpath' for plugins in pack/*/start/*, then loads the plugins." (neovim.io/doc/user/pack) — 확실.
- Eclipse: "The new dropins folder is where you can drop in extra plug-ins if you don't want to use the p2 user interface" (wiki.eclipse.org/Equinox_p2_Getting_Started) — 확실.
- JetBrains: "Third-party Plugins Privacy Note" accept dialog before the first third-party install — 가능성 높음 (source strings + forum; current IDE unconfirmed); dropped plugins "activated automatically" — forum only.

## Not confirmed / gaps
- Blender "Enable on Install" default; Chrome 134 change to unpacked extensions; Unreal per-project enable details; Raycast/Logseq/Figma developer-mode specifics; Emacs activation; whether Zed shows any install prompt.
- Ranking claim ("dominant") rests on this sample of ~17 apps, not a complete census — read as "the common pattern in the tools our users know", not a universal count.

## Fit for us (main's reasoning)
- Our plugins can make the host launch programs as the user (risk ≈ editor extensions / agent plugins).
- The user's concern (an off-by-default plugin is invisible and needs learning) is real for folder drops; the apps that keep hand-placed plugins off pair it with a visible list entry and one enable click.
- Fits the evidence: UI add (the user chose the file in our app) → active immediately with a one-time third-party-code warning at that moment; hand-dropped folder → listed as new and off, with one notice offering "enable" so the user learns it exists without hunting for it; built-in plugin always on.

## Collector raw notes
- C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/plugin-trust-collect-1.md, C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/plugin-trust-collect-2.md (session scratch).
