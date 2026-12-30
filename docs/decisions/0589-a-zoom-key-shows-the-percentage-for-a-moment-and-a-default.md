# ADR-0589: A zoom key shows the percentage for a moment, and a default zoom is what Ctrl+0 and new windows take

- Status: Accepted (2026-12-30, basis: user decisions of 2026-12-29 quoted below and a design review; decision 4 is Claude's, decision pending (user)) · partly replaced by ADR-0595 (decisions 1 and 2: the box has -, + and Reset, holds under the pointer and takes a press) · partly replaced by ADR-0596 (decision 1 on what an agent changes while the box shows, decision 3 on the ten steps)
- Related: Amends ADR-0578 (decisions 1 and 3: Ctrl+0 goes back to the default zoom, not to 100%, and a new window starts at it) · ADR-0568 (the bar for a convention) · `docs/process/S90-shell-refactor/trd-zoom-percentage.md` · `docs/research/zoom-percentage-default-2026-12-30.md` · Amended by ADR-0595 (decisions 1 and 2: the box has -, + and Reset, holds under the pointer and takes a press) · Amended by ADR-0596 (decision 1 on what an agent changes while the box shows, decision 3 on the ten steps)

## Context
After Ctrl+Plus nothing said what the zoom was, and a person who wants everything larger had to zoom each new window. The user chose from pictures: the percentage comes and goes by itself 「저절로 떳다가 사라지는게 맞지」, without an icon 「돋보기 아이콘 빼고」, and the zoom by hand is a setting 「비율 수동조절? 은 옵션에 있는게 맞아보이고.」

## Decision
1. **A zoom key that changed the zoom shows the percentage alone for 1.5 s at the top right of its window**; a further change starts the time again. Nothing at a limit, for Ctrl+0 at the default, or for a change that no key of a person made (an agent, a setting, a restore).
2. The box takes no focus and no pointer.
3. **The setting `zoom.default` is one of the ten steps, written as its percentage.** Ctrl+0 goes to it, and a window that is not made from another one starts at it.
4. **When the default changes, windows that stand at the old one move to the new one; a window with another zoom keeps it.** "Follows the default" means "has the same step", so a window's saved entry stays one number.

## Rejected alternatives
- **Chrome's whole box with -, + and Reset, and an icon while zoomed** — the user left both out.
- **Every open window takes a changed default** (VS Code `window.ts`) — it undoes a zoom the person set for one window; Chrome and Firefox keep it. Grounds: code of the products.
- **A saved mark "follows the default" beside the step** — a second state that can disagree with the first; Chrome drops an entry that equals the default. Grounds: code.
- **Any percentage as the default** — a window's zoom is a step (ADR-0578), and Chrome, Edge and Firefox offer a list. Grounds: code.

## Rationale
- Chrome `zoom_bubble_view.cc` (1.5 s, `Refresh`), `zoom_controller.cc` (no bubble without a change), `host_zoom_map_impl.cc` (a changed default); reset goes to the set default in Chrome, Firefox, VS Code and Windows Terminal.

## Consequences / invariants
- The old default, the new one and the windows that move are decided under one layout lock; the OS windows get it after the lock.
- The restore at boot moves no window: only a main with no saved entry takes the default.
- A window restored from an old copy, or after the settings file was edited while the app was closed, keeps its saved step.
- A new way to open a window takes its first step from the default or from its source window, never a literal 0.
