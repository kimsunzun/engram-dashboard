# ADR-0472: Built-in Node and adapters ship in the installer and are copied into the runtime store

- Status: Accepted (2026-12-08, basis: user decision 2026-12-08 「ㅇㅇ 알았어. 그럼 한번 진행해봐.」 on the proposal "ship Node and the built-in adapters in the installer, copy them into the versioned store, always run the pinned version", after the user named the reason 「딜레이 하고 구현 복잡도? 만 해결되면 자동 다운로드해도 손해볼게 없긴한데 예외사항이나 뭐 이것저것 고려해보면 꺼려지는게 있긴 해서.」) · partly replaced by ADR-0516 (Consequences on the bundled copy and the S52.5 in-use set)
- Related: Amends ADR-0469 (the daemon downloads Node and the pinned adapters) · ADR-0453 (trusted plugins) · ADR-0452 (background work popup) · `docs/research/acp-adapter-node-runtime-2026-12-08.md` · `docs/research/app-update-keep-agents-2026-12-08.md` · `docs/tracking.md` T-84 (update system) · Amended by ADR-0516 (Consequences on the bundled copy and the S52.5 in-use set)

## Context
PRD D1 (S52) chose option A: the daemon downloads Node and the pinned adapters at first use, and ADR-0469 built that store (S52.4 chunks 1–6). The user then weighed the first-run delay and the failure handling that a download still needs and that is not built yet: the "agent waits for its runtime" flow, a failure notice with retry, Windows system and PAC proxies, offline machines (S52.5 hand-overs, ADR-0469 fork U3). A peer survey (2026-12-08) found both shapes in use: Tauri apps running the same two adapters download a pinned, checksummed Node (Block's Buzz and Berd), while AionUi and Qwen Code Desktop ship Node in the installer, with packaging bugs (AionUi #4310, an incomplete bundled npm) and an update lock (Qwen #15276, a running bundled `node.exe` blocked the installer). The user also asked whether the app must stop running agents on every update; the second survey found the lock comes from running a file the installer overwrites, and that versioned per-user folders avoid it.

## Decision
1. **The release package carries the built-in runtime**: the pinned Node for the platform it targets and the built-in plugin's adapters already installed (the store's own offline install, run at build time).
2. **On first need the daemon copies them from the install root into the versioned store** (`<data>/runtime/node/<version>/`, `<data>/runtime/adapters/<plugin id>/<adapter key>/<12 hex>/`) with the same ready markers. Node and the adapters never run from the install folder.
3. **The app runs only the version its own install's `runtime.lock.toml` pins.** No newest-folder-wins and no user Node, even a newer one. Other version folders stay until nothing uses them, then GC removes them.
4. **The network downloader stays for third-party plugin adapters** (and at build time, to assemble the bundle). Built-ins do not fall back to the network when the bundle is missing or damaged: the status reports it and the fix is reinstalling (Claude's choice, see rejected alternatives).
5. **Keeping running agents alive across an app update** (the daemon exe's location, a new app attaching to an older daemon) is the update system's job (T-84), not this decision's.
6. **Until S52.6 lands, ADR-0469's download path stays as it is** — release builds ship no runtime locks yet and dev daemons download. S52.6 builds the bundle, the copy source and the dev/checkout source, and its TRD settles how a checkout run gets the built-in runtime.

## Rejected alternatives
- Keep downloading the built-ins at first run (ADR-0469 as written, PRD D1 A) — first-run delay plus failure, proxy and offline handling still to build. (weak · rejected directly by the user)
- Use the user's Node when it is newer than the pinned one — a newer major is not known to be compatible, the offline install flags were measured on specific npm versions, the user may remove or change it, and once Node is bundled it saves nothing. (weak · the user accepted this recommendation 「ㅇㅇ 알았어.」)
- Run Node from the install folder — the installer overwrites it and a running `node.exe` blocks the install or forces killing sessions (Qwen #15276, PR #16071 kills every process under that folder). (review: peer code and issues)
- Fall back to downloading a built-in when the bundle is broken — brings the download failure paths back onto the default route. (weak)
- Native adapter binaries — the claude adapter's Windows exe is unsigned and Smart App Control refuses it (registry PR #787 removed the Windows targets); codex-acp publishes none. (review)
- Require the user's Node — one more install step (PRD D1 C). (weak)

## Rationale
Node 24.23.0 win-x64: zip 37,837,704 B, 7z 23,881,250 B, extracted 104,525,697 B (measured in the survey); the installer delta was not measured. The Node pin already ships with the app (`runtime.lock.toml`), so a Node bump needed an app release before this decision too. Copying into versioned per-user folders is how AionUi, Buzz, Berd and t3code keep a running runtime out of the installer's way; Squirrel and VS Code skip in-use versions when cleaning up.

## Consequences / invariants
- S52.6 builds the bundle with the store's own offline install, checks the bundled tree in CI (file count and hashes; AionUi #4310), and copies it into the store; its TRD needs a re-review for this.
- The copy target and the markers are ADR-0469's; a bundled copy is treated like an override copy (same layout, marker checked) — to be confirmed in S52.6 against the code.
- GC never deletes a version folder a running agent uses (S52.5 in-use set, already handed over).
- The S52.5 "agent waits for its runtime" flow shrinks to a local copy for built-ins; it stays for third-party adapters.
- ADR-0469's consequence "WMI-launched dev daemons download about 120 MB once per data folder" holds only until S52.6.
