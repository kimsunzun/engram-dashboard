# How ACP clients obtain the Node runtime for ACP adapters

- Status: research report, 2026-12-08. Decision pending (user). Feeds ADR-0469 (runtime store) and PRD D1.
- Method: engram-research, tier medium. 3 Claude collectors (2 source readers, 1 document reader) + main grounding (gh / curl spot checks, marked [G]) + Codex cross-family review (effort high, independence level 2, verdict FIX; fixes applied below, its counter-evidence re-checked by main where marked [G]).
- Confidence legend: 확실 = grounded + independently confirmed · 가능성 높음 = grounded, single source · 불확실 = not confirmed.
- Scope limits: counts below are counts within the apps inspected (about 25), not shares of a defined population. Closed-source apps (Conductor, Devin Desktop) were not inspected.

## Question
Our app is Tauri v2 + a Rust daemon (not Electron) and will run `@agentclientprotocol/claude-agent-acp` and `@agentclientprotocol/codex-acp` (Node >= 22) against the user's own claude / codex CLI. How do other ACP clients get the Node these adapters need? Options: (A) download a pinned Node at first run — current design (ADR-0469); (B) bundle Node (and adapters) in the installer; (C) require or reuse the user's Node (npx / PATH); (D) native adapter binaries.

## Findings

| # | Finding | Confidence |
|---|---|---|
| F1 | **Two Tauri + Rust apps from Block run the same two adapters on a Node they download themselves — the closest precedent to our design.** Buzz (block/buzz, ~38k stars, Tauri v2): `MANAGED_NODE_VERSION = "v24.18.0"` with a per-platform SHA-256 table incl. `node-v24.18.0-win-x64.zip` [G: managed_node.rs L8-57]; its code references both adapters (catalog.rs, managed_node_paths.rs) [G]. Berd (block/berd, ~1.1k stars, Tauri): `managed_node::ensure_managed_node_runtime` before installing the bridges `@agentclientprotocol/claude-agent-acp` / `codex-acp`, pinned by a checked-in `acp-tools.lock.json` plus npm's `package-lock.json` [G: managed_acp_tools.rs L13-29, L286-292, L492]. | 가능성 높음 (code read; runtime behaviour not run) |
| F2 | Other first-run downloaders: Zed (system Node >= 22 with npm first, else pinned v24.22.1 from nodejs.org, no archive checksum — Codex re-read current `node_runtime.rs`); JetBrains (docs: "downloads and manages a Node.js or Python runtime if required", reuses a compatible one; integrity undocumented); VibeAround (Tauri, 541 stars: newest LTS from `nodejs.org/dist/index.json`, unpinned, verified against `SHASUMS256.txt`) [G: toolchain.rs L18-19, L338-360]. | 확실 for Zed (two independent reads), 가능성 높음 others |
| F3 | Bundling Node in the installer: AionUi (Electron, 34.7k) ships its own Node 24.11.0 in the installer and copies it to `%APPDATA%`; open bugs — incomplete bundled npm 11.6.1 on Windows kills every npx agent (#4310) [G], bundled Node built for macOS 13.5 fails on macOS 11 (#4394) [G]. AionCore's separate download mode passes `sha256: None` (fix PR #1064 open); its packaged app stopped remote fallback for invalid bundled resources (PR #403, per Codex, not re-checked). Qwen Code Desktop (Tauri) bundles Node; its Windows updater failed because the running bundled `node.exe` was locked (#15276, closed) [G: issue title]. Comando (Electron) stages a separate SHA-256-verified Node (per Codex, not re-checked). | 가능성 높음 |
| F4 | Electron apps run adapters or the claude SDK on Electron's Node (emdash, Paradev, and orca / paseo / t3code for the SDK). Not available to Tauri. | 확실 |
| F5 | User's Node is the most frequent choice among the small non-Electron hosts inspected (8 of 10: Codeg 4.9k, OmniGet 14.9k, Jockey, vibex, Knovum, Gold Band, agent-studio, aizen), and t3code / paseo / vibe-kanban run npm ACP agents on the user's npm/npx; Goose, agent-shell, CodeCompanion, Toad, Qt Creator, Microsoft Intelligent Terminal document user-installed Node. Pain reported: vibe-kanban #2511 / #2390 (npx fragile on Windows), t3code #339 ("node: not found"). | 가능성 높음 (count is within the sample) |
| F6 | Native binaries: claude-agent-acp's Windows `.exe` (bun-compiled) is unsigned; "Windows 11 with Smart App Control turned on refuses to start it"; the registry removed the Windows targets so "Windows clients use the npx distribution, which runs through the signed node.exe"; "The releases still attach the Windows archives" (registry PR #787, merged 2026-11-19) [G]; issue #1617 open [G]. codex-acp publishes no native release; `package.json` has a `bundle:win-x64` target whose production use is unverified; request #746 has no maintainer answer. | 확실 (PR + issue + collector's own signature check) |
| F7 | The largest peers avoid the adapters for claude / codex: orca (Electron), paseo, t3code, vibe-kanban use the claude SDK or stream-json and `codex app-server`, with ACP for the long tail. Orca downloads native agent binaries (SHA-256 required; "the user's install always wins" [G]), not Node for adapters; its pinned Node 24.22.3 serves its remote/WSL/SSH server. | 확실 for code paths; "Node not for adapters" 가능성 높음 |
| F8 | Sizes, Node 24.23.0 win-x64: zip 37,837,704 B [G: Content-Length], 7z 23,881,250 B, extracted 104,525,697 B (node.exe 91,011,912 B; npm 12,616,650 B). node.exe is Authenticode-signed (OpenJS Foundation). ADR-0469's "about 120 MB once per data folder" is the whole first-run provisioning (Node + adapter tarballs), not the Node archive alone; that total was not re-measured. | 확실 for the archive figures |
| F9 | Exact adapter pinning is frequent (Jockey, Codeg, VibeAround, vibex, Knovum, Gold Band, AionCore, Paradev, Berd); Knovum's stated reason: an exact version starts offline from cache. | 가능성 높음 |
| F10 | Failure modes that apply whatever we pick: npm installs into app folders race or come out incomplete (Zed #63743, #64216, #64680 — incl. a missing `@openai/codex` platform binary); `CLAUDE_CODE_EXECUTABLE` pointing at a `.cmd` shim fails with spawn EINVAL on Windows (claude-agent-acp #1744) — resolve the real `claude.exe`. | 가능성 높음 |

## Constraint fit (main's inference — one confidence step lower)

| Constraint | A first-run download (current) | B bundle in installer | C user's Node | D native binaries |
|---|---|---|---|---|
| No extra install step for the user (PRD D1) | ○ | ○ | ✕ install Node | ○ where available |
| Works offline / behind a corporate proxy at first run | △ needs network once; proxy via runtime.toml | ○ for Node and for built-in adapters if pre-installed; third-party plugin adapters still download | △ user's own setup | △ download once |
| Windows Smart App Control / signing | ○ signed node.exe | ○ signed node.exe (our installer signing is a separate question) | ○ | ✕ claude binary unsigned; codex none |
| Version control of what runs | ○ pinned + SHA-256 (same strictness as Buzz; stricter than Zed and VibeAround) | ○ fixed at build | ✕ user's version | △ |
| Update cost | Node bump = lock change | Node / adapter bump = app release; Windows updater must not lock a running node.exe (Qwen #15276) | none | upstream-dependent |
| Work already built (S52.4 chunks 1-6) | used as is | Node download path becomes build-time; adapter downloader stays for third-party plugins (ADR-0469 §2) | mostly unused | mostly unused |
| Direct precedent at our shape (Tauri + same adapters) | Buzz, Berd (Block); VibeAround | Qwen Code Desktop (own agent, not these adapters) | many small hosts | none on Windows |

## Implications for us (inference)
- I1. Our design A matches the closest precedent found (Block's Buzz / Berd: Tauri, the same two adapters, a pinned and checksummed Node, locked adapter installs).
- I2. B would remove the first-run Node download but not the adapter downloader (third-party plugins declare their own adapters). It trades the network step for installer size (~24-38 MB compressed, not measured as an installer delta), app-release-coupled Node updates and packaging-integrity risk (AionUi, Qwen).
- I3. C is frequent among small apps but contradicts PRD D1 (no extra install step).
- I4. D is not usable on Windows today (unsigned claude binary; no codex binary).
- I5. The survey does not by itself rank A over B; keeping A rests on PRD D1, the direct Block precedent and the work already done.

## Review results (Codex, verdict FIX — all applied)
- Missing A precedents Buzz / Berd → added (F1) and re-checked [G].
- Missing B precedents Qwen Code Desktop, Comando → added (F3); Qwen re-checked by issue title, Comando not re-checked.
- B leaves adapter downloads → reflected (I2, table).
- 38 MB vs 120 MB measure different things → F8 corrected.
- D overstated both ways → F6 reworded (SAC scope; Windows archives still attached; codex build target exists).
- AionCore download mode vs packaged fallback → F3 separated.
- "stricter than all" unverified → narrowed to Zed and VibeAround; Buzz is equally strict.
- Prevalence claims exceed the sample → stated as counts within the sample.

## Gaps
- Zed's Zulip thread "Distributing adapters without a Node.js dependency" needs login — not read.
- No corporate-proxy / offline download debate found in any repo (search not exhaustive).
- Buzz's and Berd's runtime behaviour (when the download happens, progress UI, proxy handling) not traced; worth reading before S52.5.
- Installer size delta for B and Tauri sidecar mechanics not measured.

## Sources
Collector detail with full link tables (scratch, not kept): acp-node-collect-1/2/3.md. Key primary sources: block/buzz `desktop/src-tauri/src/commands/agent_discovery/managed_node.rs`; block/berd `src-tauri/src/services/managed_acp_tools.rs`; zed `crates/node_runtime/src/node_runtime.rs`; jazzenchen/VibeAround `src/core/src/toolchain.rs` @1654259b; iOfficeAI/AionUi #4310, #4394; QwenLM/qwen-code #15276; agentclientprotocol/registry PR #787; agentclientprotocol/claude-agent-acp #1617, #1744; agentclientprotocol/codex-acp #746; stablyai/orca `src/main/managed-agent-cli/managed-agent-cli-registry.ts` @93ab3a8f; https://www.jetbrains.com/help/ai-assistant/acp.html; https://nodejs.org/dist/v24.23.0/.
