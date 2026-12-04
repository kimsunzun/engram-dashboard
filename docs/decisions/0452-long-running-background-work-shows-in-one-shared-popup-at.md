# ADR-0452: Long-running background work shows in one shared popup at the bottom right; plugin loading is its first user

- Status: Accepted (2026-12-04, basis: user decisions in conversation, mock-up `docs/process/S52-agent-harness-plugins/bg-task-mockup.html`)
- Related: ADR-0436 (harnesses are wasm plugin modules), ADR-0439 (modules compile after the publish, wasmtime cache), ADR-0441 (`harness.list` / `HarnessesChanged`), ADR-0055 · ADR-0307 (LLM-first control surface)

## Context
From S52.3b the built-in claude/codex harnesses run as a wasm plugin. On a PC's first run (and after a wasmtime or module change) the daemon compiles each plugin module to machine code before it turns Ready; the result is cached in `<data>/cache/wasm/`. Until then a harness is Loading. The user asked how this is shown — "like Unreal" (the bottom-right "Compiling Shaders" box). A first proposal showed loading only as greyed rows in the create menu; the user rejected that as hard-coded for one feature (「이거 뭔가 하드코딩의 냄세가 나는데」) and asked for a shared mechanism (「저것도 공용팝업 시스템? 으로 하는게 좋아보임」). The app has no shared progress surface today (only `ConnectionNotice`).

## Decision
1. One shared "background work" popup for any long-running daemon work; plugin module loading is its first user. A user registers a batch (title, done / total) with items (name, state = running | done | failed, one-line failure reason, zero or more actions).
2. It floats at the bottom right of the window as a small box (user: 「떠 있는 작은 상자로 하면 되긴하는데」). The title row stays at the bottom; clicking it expands the item list upward, so the pointer does not move between open and close (user: 「플러그인 준비중이 밑에 잇는게 좋지 않음?」).
3. × closes the popup; the work goes on in the background (user: 「닫으면 되지 않음? 백그라운드로 계속 될거아냐」). A closed popup stays hidden for the rest of that batch and shows again when a new batch starts or an item of the closed batch fails (user confirmed: 「x눌러서 닫을 경우에 다음 뜨는거 있을때 뜨는거겠지?」). There is no separate entry to reopen it.
4. All done without failure → shows "done" briefly and disappears by itself. A failure keeps it until the user closes it.
5. The expanded list shows per item: name, state, one-line reason on failure, and the item's actions (a plugin failure offers "open folder"). No live log and no percent.
6. The list is also readable through the daemon bus, and every action is an existing command — the same operations are LLM-controllable (ADR-0055 · ADR-0307).
7. Other surfaces (e.g. a create menu) show the same state from their own data (`harness.list`) and carry no loading code of their own.

## Rejected alternatives
- Loading only as greyed rows in the create menu — rejected directly by the user: hard-coded for one feature, no general way to show background work.
- An icon at the end of an existing bar (status-bar style, JetBrains · VS Code · Zed) — Claude's recommendation (does not cover the terminal); rejected directly by the user, who chose the floating box.
- Clicking collapses the box to a small corner icon instead of closing — rejected directly by the user: closing is enough because the work continues and state is visible elsewhere.
- Title row on top (list expands downward) — rejected directly by the user: the pointer would have to move to the top to collapse.
- An entry to reopen a closed popup (VS Code notification-centre style) — not needed (user 「ㅇㅇ」): states change within seconds, and a failure re-shows the popup.
- Live log or percent progress in the list — weak (no measurement): module compilation reports no progress and lasts seconds; shown to the user in the mock-up notes without objection.

## Rationale
Conventions checked 2026-12-04: Unreal Editor shows shader compilation as a bottom-right box while the editor stays usable (UE forums); JetBrains shows background progress in the status bar with a task list on click and blocks only index-dependent features (JetBrains help); VS Code shows "Activating Extensions" in the status bar and attaches actions such as "Restart Extension Host" to notifications. Unreal's box cannot be closed (a forum thread asks how to remove it), so a close button is added. Compile time of the real built-in plugin is not measured yet (S52.3b chunk 7); with the wasmtime cache the box should be rare after the first run.

## Consequences / invariants
- A new frontend component and a daemon-side batch contract (wire + bus query) — designed in its own TRD before code (CLAUDE.md development order). Tracked in `docs/tracking.md` T-164.
- Producers report progress only through the shared contract; no feature-specific loading popups.
- Closing never cancels work.
