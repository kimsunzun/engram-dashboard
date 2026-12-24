# Updating the app on Windows without stopping running agents

- Status: research report, 2026-12-08. No decision yet — feeds T-84 (update system) and the S52 Node packaging choice (`docs/research/acp-adapter-node-runtime-2026-12-08.md`).
- Method: engram-research, tier medium. 3 Claude collectors (2 source readers, 1 document reader) + main grounding ([G] = re-checked by main with gh / curl) + Codex cross-family review (effort high, independence level 2, verdict FIX; all findings applied below).
- Confidence legend: 확실 = grounded + independently confirmed · 가능성 높음 = grounded, single source · 불확실 = not confirmed.
- Scope: about 20 apps and frameworks; absence claims are hypotheses.

## Question
If we ship Node (and later the daemon) inside an installer, does every update force the running agents down? How do other apps update on Windows without killing running work?

## Our starting point (code + earlier decisions)
- The daemon exe is a sibling of the shell exe in the install folder (platform `env::sibling_exe`, ADR-0282). There is no updater; updates are a portable zip.
- Today work can survive an update but access to it does not: if the new version is extracted elsewhere, the old daemon keeps running its agents, but the new app refuses to attach to a different protocol version and only shows a band (ADR-0178, ADR-0356; `docs/research/daemon-version-mismatch-restart-2026-11-05.md`). Overwriting in place needs a full quit first, which stops every agent (resumable later by session id; the running turn is lost).

## Findings

| # | Finding | Confidence |
|---|---|---|
| U1 | A running exe or loaded DLL can be renamed but not overwritten or deleted (collector repro on Windows 11 26200 + Microsoft docs). | 확실 |
| U2 | The Tauri v2 updater quits the app on Windows for NSIS and MSI: "On Windows the application is automatically exited when the install step is executed due to a limitation of Windows installers." [G: tauri-docs `plugin/updater.mdx` L580, L762]. Stock Tauri NSIS registers only the main exe with Restart Manager, then copies sidecars and resources separately, so a running sidecar can escape the check and still block the copy (Codex, from the NSIS template; Qwen hit exactly this). electron-builder NSIS and Velopack kill processes under the install folder. Squirrel (side-by-side `app-<version>`) and Chrome let old processes run and skip deleting an in-use version. | 확실 (Tauri), 가능성 높음 (others) |
| U3 | **Apps that keep running work across an update run the long-lived server from a place the installer never writes, and let the new app talk to the old server.** Orca (Electron): copies its daemon to `%LOCALAPPDATA%\Orca\daemon-host\<version>\` under a different exe name so the NSIS delete/kill steps miss it [G: `src/main/daemon/executable-host/windows/daemon-host-relocation.ts`]; the new app adopts the old daemon if the protocol matches, keeps old-protocol daemons attachable through legacy adapters, replaces an older daemon only when no session is live, and prunes version folders not pinned by a live daemon. Orca's provider relays (Codex, Claude, ACP) were QA'd through a packaged Windows installer update (PR #52836, per Codex, not re-checked). herdr (Rust): one folder per release + a `current` junction; "updates do not need to overwrite a running herdr.exe"; a plain update leaves the server on the old version; keeps 3 releases. | 확실 (Orca relocation, herdr per two reads), 가능성 높음 (Orca relay QA) |
| U4 | Moving live terminals into a new server process: herdr `--handoff` is Unix-only; Orca merged a detached Rust PTY host that keeps ConPTY handles and job objects alive across daemon restarts and app updates (PR #57651, merged 2026-12-05, off by default at merge [G]; Codex reports v1.4.296 now runs the host by default — not re-checked). No documented ConPTY handover API exists (microsoft/terminal source). | 가능성 높음 (Orca design, not run); 불확실 (generic handover) |
| U5 | Apps that stop running work on update and rely on resume: t3code, paseo, Buzz, Zed; Qwen Code Desktop's installer kills every process under its bundled Node folder — "An interactive `qwen` session launched from the installed runtime is also stopped" (PR #16071, merged 2026-11-02) [G]; AionUi stops its backend before every update because `aioncore.exe` is in the install folder. Berd ships Windows builds "with the updater disabled", and its old-runtime cleanup is "Best-effort only" (Codex correction). | 확실 (Qwen), 가능성 높음 (others) |
| U6 | A runtime copied into a per-user versioned folder (AionUi's `%APPDATA%\...\runtime\node\node-v24.11.0-win-x64`; Buzz / Berd / t3code download into versioned data folders) is never written by the installer, so a running `node.exe` there cannot block an install. Cleanup must skip in-use versions: Squirrel skips folders with running processes; VS Code's `inno_updater --gc` skips locked folders; herdr keeps 3. Caveat: AionCore deletes and re-copies the same folder on repair (`fs::remove_dir_all`), which fails or kills work if an old `node.exe` still runs from it. | 확실 |
| U7 | Other Windows mechanisms: MSIX `UpdateWhileInUse=defer` (Windows Terminal; Windows 11 24H2+) delays activation until restart; MSI can stop named services (`ServiceControl`); a process can still die if the last handle to its job object closes. | 가능성 높음 (Codex, docs) |

## Implications (main's inference — one step lower)
- I1. **The Node choice does not decide whether agents survive an update**, as long as Node lives in a versioned per-user folder that neither the installer nor a repair step touches while in use. Our runtime store already has versioned folders and ready markers; bundling would copy into it instead of downloading.
- I2. **What forces a full stop today is the daemon exe in the install folder plus the strict version gate.** Keeping agents running across an update needs, in T-84: (a) the daemon runs from a versioned per-user folder (Orca) or from versioned install folders (herdr / Squirrel); (b) the new app can attach to an older daemon, or at least leaves it running until it drains, which changes ADR-0178 / ADR-0356; (c) GC that never deletes an in-use daemon or Node version; (d) an installer that does not kill processes outside its own folder (stock Tauri NSIS: untested for a daemon outside the folder).
- I3. Moving running agents into the new daemon (true live handoff) has one Windows precedent (Orca, recent) and no documented API — out of scope; the fallback is drain-then-replace or resume by session id.
- I4. T-84 should judge three things separately: when the update takes effect, whether running work survives, and whether the new app can reach it.

## Review results (Codex, FIX — applied)
- Today's baseline: work survives / access lost → "Our starting point" rewritten (ADR-0178 added).
- Orca provider-relay Windows update QA and Pi keep-alive → U3.
- Orca host default changed after merge → U4 dated.
- "Moving Node removes the lock" overclaimed → U6 caveat, I1 condition.
- Tauri NSIS copies sidecars outside the Restart Manager check → U2, I2(d).
- Berd updater disabled on Windows, best-effort cleanup → U5.
- MSIX defer, MSI ServiceControl, Podman → U7, I4.

## Gaps
- Not run: Tauri NSIS / MSI against a daemon living outside the install folder; Orca's handover.
- Docker Desktop, Tailscale, JetBrains Gateway, VS Code Server cleanup: official docs silent.
- Claude Desktop's built-in Node location and update path unknown.

## Sources
Collector detail (scratch, not kept): update-collect-1/2/3.md. Key: tauri-docs `plugin/updater.mdx`; tauri-apps/plugins-workspace `plugins/updater/src/updater.rs` @dbddc283; tauri `crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi`; stablyai/orca `src/main/daemon/executable-host/windows/daemon-host-relocation.ts`, PR #57651, #52836; herdrdev/herdr `docs/next/website/src/content/docs/windows-beta.mdx` @2ecf19a9 and its install script; QwenLM/qwen-code #15276, PR #16071; iOfficeAI/AionCore `crates/aionui-runtime/src/managed_resources.rs`; block/berd `docs/release-and-updates.md`; Squirrel.Windows `UpdateManager.ApplyReleases.cs`; Microsoft docs: Restart Manager, Job Objects, MoveFileEx, MSIX UpdateWhileInUse.
