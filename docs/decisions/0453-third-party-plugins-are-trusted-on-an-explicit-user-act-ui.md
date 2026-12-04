# ADR-0453: Third-party plugins are trusted on an explicit user act: UI add enables with a warning, a hand-dropped folder asks once before it runs

- Status: Accepted (2026-12-05, basis: user decisions in conversation; research `docs/research/plugin-enable-default-2026-12-04.md`)
- Related: ADR-0436 (harnesses are wasm plugin modules), ADR-0438 (plugin runtime contract, secret rule), ADR-0441 (registry), ADR-0452 (shared background-work popup)

## Context
A harness plugin can make the host launch programs as the user, so a third-party plugin is as powerful as an editor extension. Plugins reach the daemon two ways: added through the app (the plugin manager screen, T-165) or copied into the plugins folder by hand; the folder is scanned at daemon start. Today every valid plugin loads at once. The user wanted to trust plugins ("어쨋든 믿는 방향이 맞긴함") but worried that an off-by-default plugin is invisible and needs learning ("유저 입장에서는 있는지 없는지도 모르잖아. 키려면 학습이 필요한거잫아").

## Decision
1. Trust follows the user's act. A plugin added through the app is enabled at once; the add step shows a one-time third-party-code warning (user: "UI로 설치하면 설치할때 한번 묻는건 자연스럽고").
2. A plugin found in the plugins folder that the user has not decided on yet stays off and the app asks once when it is discovered: name, location, the warning, [Enable] / [Later]. Later leaves it off in the manager list with a toggle; it is not asked again. A plugin already decided is never asked again. Several new plugins may be asked one by one (user: "그냥 하나하나 떠도 될듯"; the exact presentation is the implementer's call — user: "이건 구현 좋은 방향으로해").
3. The built-in plugin is always on and never asked about.
4. The per-plugin on/off decision is persisted by the daemon; the manager screen (T-165) shows and toggles it; the same operations exist as daemon bus commands (ADR-0055 · ADR-0307).

## Rejected alternatives
- VS Code style (present in the folder = enabled; warn only on UI install) — rejected: a file's presence does not show who put it there (research, cross-family review finding); the user accepted asking once for folder drops.
- Obsidian style (every new plugin off until enabled in settings, global restricted mode) — rejected directly by the user: hidden plugins need learning to enable.
- Allow-list of programs a plugin may launch — rejected (user chose trust; it would defeat plugins that wrap new CLIs).

## Rationale
Research 2026-12-04 (medium, cross-family reviewed): UI installs in editors/IDEs are active at once with consent at install (VS Code publisher trust, JetBrains/Eclipse signature warnings); hand-placed plugins are often listed but off until enabled (Godot "Enable" checkbox, WordPress "Activate", Obsidian, Unreal); the closest analogue, VS Code agent plugins, asks on first install and needs explicit local registration. Asking at discovery gives folder drops the same single consent as a UI install, and the user learns the plugin exists from the prompt itself.

## Consequences / invariants
- A new persisted store (per-plugin decision) and a discovery prompt; registry state gains "off by user" distinct from trap-disabled. Built with the plugin manager screen (T-165) after the S52.3b switch-over; until then plugins are not selectable anyway.
- No plugin code runs (not even `overrides()` at load) before the user enabled it, except the built-in plugin.
