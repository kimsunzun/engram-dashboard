# qa binding appendix — engram-dashboard

Open only when `qa.md` points here. The temp folder (`$QA_TMP`) · split runs · verdict rules follow `qa.md`.

## The CI jobs run locally — when CI cannot be used

Run the jobs of `ci.yml` locally, one after another — to find the failures a full CI run (`qa.md` "Run table") would find. ★A local run never authorizes a master merge★: it measures this PC and its working tree, not a commit. If CI cannot be used, ask the user (`docs/workflow/branch-commit.md`).

### Rust jobs — `rust-shell` · `rust-daemon` · `rust-plugin-host` · `rust-crates`

First run the toolchain assertion in bash at the worktree root, without the wrapper — it is the local version of CI step `Resolve and assert pinned toolchain`. It is PASS only if `PASS toolchain` appears:

```bash
expected=$(sed -nE 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' rust-toolchain.toml); actual=$(rustc --version | awk '{print $2}'); [ -n "$expected" ] && [ "$actual" = "$expected" ] && echo "PASS toolchain $actual" || echo "FAIL toolchain active=$actual pinned=$expected"
```

Then run these one by one by split run:

```bash
cargo build
cargo test -p engram-dashboard-transport --all-features --test ws_dial -- --list
cargo test -p engram-dashboard-transport --all-features --test ws_reject -- --list
cargo test -p engram-dashboard-transport --all-features --test ws_write_deadline -- --list
cargo test -p engram-dashboard-transport --all-features --test ws_accept -- --list
cargo test -p engram-dashboard-transport --all-features --test iroh_link -- --list
cargo check -p engram-dashboard --features snap-overlay
cargo test -p engram-dashboard-platform --features snap-overlay -- window::snap --test-threads=4
```

- Besides these, run every line of `qa.md` "Per-module commands" except the frontend row — each crate once, by itself.
- For the five `--list` lines, each must have at least one line ending in `: test` to be PASS.
- For the `window::snap` line, at least one `test window::snap::` … `ok` line is needed for PASS.
- The local daemon line does not skip the real claude tests — if claude is absent or not logged in, those tests are no-means PARTIAL (same as `qa.md` "claude · codex lanes (costly — tokens · usage limits)").
- Compare against the step names of the four jobs to check no step is missing, and put in the report the step names that have no corresponding line in this section (the toolchain assertion · the block above · `qa.md` "Per-module commands" · "Generated-file sync (ts-rs)" below) (if none, "no step missing"):
  ```bash
  PYTHONIOENCODING=utf-8 py -c "import yaml; w=yaml.safe_load(open('.github/workflows/ci.yml',encoding='utf-8')); [print(j, '|', s['name']) for j in w['jobs'] if j.startswith('rust-') for s in w['jobs'][j]['steps'] if 'run' in s]"
  ```

### Android job — `android`

The check of the step `android gate 1`, with the compiler variables = the block under "Quick look" in `docs/workflow/android.md`. No NDK or Rust target on this PC = no-means PARTIAL.

### Generated-file sync (ts-rs)

This is the local version of the step `Gate: ts-rs bindings are in sync with the wire contract`. Take this snapshot before running the Rust jobs:

```bash
B="crates/engram-dashboard-protocol/bindings crates/engram-dashboard-agent/bindings src-tauri/bindings"
git ls-files -co -- $B | while read -r f; do echo "$(git hash-object "$f") $f"; done > "$QA_TMP/bindings.before"; wc -l < "$QA_TMP/bindings.before"
```

- Do not add `--exclude-standard` — ignored generated files must also enter the comparison (the same reason CI uses `git add -N -f`).
- After running the Rust jobs, take the snapshot again into `bindings.after` with the same command; PASS if `diff "$QA_TMP/bindings.before" "$QA_TMP/bindings.after"` is empty and the printed line count is not 0 (0 = nothing was measured).
- If there is a diff, it is FAIL — regenerated files are output, so do not revert them; report the list.
- Do not measure with `git add -N` — it changes the user's index.

### gates job

The license gate reads `node_modules` (CI runs `npm ci` in this job · `skip` below leaves that step out). First make `node_modules` match:

- Run `npm ci` by split run only when `npm ls --depth=0` prints missing (`missing`) · mismatched (`invalid`).
- If this worktree's vite is running, do not run `npm ci` — it dies with `EPERM` because of `esbuild.exe` held by vite, and `node_modules` is left half deleted. Check = `qa.md` "Pre-launch check" fourth line (regardless of port). If it is running, do not kill it; tell the user.
- If the change touches `package.json` · `package-lock.json` (`git diff --name-only <baseline>`), also run `npm ci` by split run in a separately made copy `$QA_TMP/npm` — if the installed packages are intact, the condition above skips `npm ci` and the mismatch does not show. Do not run `npm ci` in the user's tree for this reason.
- Make that copy by changing `$QA_TMP/wt` to `$QA_TMP/npm` in the block of `qa.md` "Mutation check" › "Isolated copy", and leave it for `qa.md` "Cleanup" — `$QA_TMP/wt` belongs to the mutation check, so do not use it.
- If `npm ci` dies with `EUSAGE` (`package.json` · `package-lock.json` mismatch), it is FAIL whether in the user's tree or the copy — it is a repository defect where CI also dies at the same place.

Then extract the bash steps of `ci.yml` and run each as it is in its own `bash -eo pipefail`, as CI does (`BASH_ENV` passes in the harness's `rg`, which is a shell function), with the fingerprint index of `qa.md` "Affected set = local, everything = CI" — a gate that lists files through git does not see new untracked files otherwise:

```bash
G="$(mktemp -d "$QA_TMP/gates-XXXX")"
PYTHONIOENCODING=utf-8 py -c "
import sys, yaml
w = yaml.safe_load(open('.github/workflows/ci.yml', encoding='utf-8'))
skip = ('Resolve and assert', 'Install ', 'Verify ripgrep', 'npm ci')
n = 0
for s in w['jobs']['gates']['steps']:
    name = s.get('name', '')
    if 'run' not in s or s.get('shell') != 'bash' or name.startswith(skip):
        continue
    cond = s.get('if', '')
    if 'cache-hit == ' in cond:
        continue
    if cond and 'cache-hit != ' not in cond:
        sys.exit('FAIL: a condition this block does not know: ' + name)
    n += 1
    open('%s/gate-%02d.sh' % (sys.argv[1], n), 'w', encoding='utf-8').write('# ' + name + '\n' + s['run'])
" "$G" && if [ ! -s "$QA_TMP/fp.idx" ]; then echo "FAIL no fp.idx — make the fingerprint first (qa.md)"; else
declare -f rg > "$G/rg.sh"
for f in "$G"/gate-*.sh; do RUNNER_TEMP="$G" GITHUB_OUTPUT="$G/output" GIT_INDEX_FILE="$QA_TMP/fp.idx" BASH_ENV="$G/rg.sh" bash --noprofile --norc -eo pipefail "$f" > "$f.log" 2>&1; echo "rc=$? $(head -1 "$f")"; done; fi
```

- There is no cache of the runtime bundle here, so the block runs the cache-miss step (it builds the bundle and downloads Node.js and the npm packages, about 120 MB) and leaves the cache-hit step out. Every run gets its own folder `$G`, because the builder's output folder must be new.
- Do not `source` a step in the current shell — the Bash tool runs its command inside an `&&` list, where bash ignores `set -e`, so a step whose middle command fails prints `rc=0`. Each line must be `rc=0` for PASS. If `rc≠0`, read `<step>.log` and separate a gate violation from a missing tool.
- Tool missing = PARTIAL — PCRE2 of `rg` (`rg --pcre2-version`) · `cargo-about` 0.9.2 · `npm ci` failure caused by the environment (network · no npm · cannot run because the vite above is running).
- This block executes the `ci.yml` shell of the checkout — run it only in a local checkout you trust.

### frontend job

- Follow the three lines of "gates job" for `npm ci` as they are — a stale `node_modules` gives false FAILs in tsc · vitest.
- By split run, `npm test` · `npx tsc --noEmit`.

## GUI recipes

### cdp.mjs

- There are only three subcommands — `info` (window list) · `eval "<js>"` (result JSON · a Promise the expression returns is awaited) · `shot <png>`.
- `eval` does not accept a top-level `await` (SyntaxError) — wrap it as `(async () => { … })()`.
- Environment variables = `CDP_PORT` (default 9223) · `CDP_MATCH` (regex on window url · title — picks a popout window · default = main window).
- There is no region capture — measure position · size · color · visibility with `eval` + `getBoundingClientRect()` · `getComputedStyle()` numbers.
- Give the `shot` path as `$QA_TMP/<name>.png` — if you give only a file name, it lands in the repository's `_wip/shots/`.
- Trusted input such as click · wheel · key · drag is injected with CDP `Input.*` — `cdp.mjs` does not have it, so write a driver in `$QA_TMP`.
- Write the JS to put into the page to a file with the Write tool — a bash heredoc eats backslashes.

### Frontend command registry — `window.__engramCmd`

- Ask the app for the command list: `node scripts/cdp.mjs eval "window.__engramCmd.list().map(c=>c.id).sort()"`.
- Run = `window.__engramCmd.run('<id>', { … })`.
- Launch an agent = `run('agent.spawnInto', { cwd: '<folder under $QA_TMP>', harness: 'claude', mode: 'StreamJson' })` → `{ agent_id, notices }` (launch notice lines are in `notices`). `harness` = `'claude'` · `'codex'` — always give it (without it the daemon refuses). `mode` = `'Terminal'` · `'StreamJson'` — may be left out (then the harness's default; both built-ins = `'StreamJson'`). Stop = `run('agent.kill', { agentId: <agent_id> })`.
- Put an agent in a slot = `run('layout.setSlotContent', { viewId, slotId, content: { type: 'agent', agent_id } })` — `viewId` · `slotId` are `[data-view-id]` · `[data-slot-id]` in the DOM.
- Read chat (JSON) agent output from that slot's DOM after putting the agent in the slot — if you subscribe through a view with no slot, it stops at `buffering`.
- Terminal slot text = after `run('slot.domMode.enable', { slotId })`, that slot's `innerText` (plain text only · only in the calling window). Revert = `slot.domMode.disable`.
- Terminal cursor · text color cannot be measured by this path — report that it could not be measured.
- Write path arguments such as cwd with slashes.

### Client escape hatch — `window.__ENGRAM_AGENT__`

- One per window, and it exists in release builds too. Do profile work that the registry lacks here.
- `createHarnessProfile(name, cwd, harness, extraArgs, env, autoRestore, mode?)` → a profile. Always give `harness`, such as `'claude'` · `'codex'`. `spawnProfile(id, resume)` (resolves `{agent, notices}` since S25 step 11 — read `.agent.id`, not `.id`) · `deleteProfile(id)` · `setProfileAutoRestore(id, bool)`.
- `name` is not the display name — the tree and tabs show the cwd folder name until the agent is renamed.
- `env` is an array of `[key, value]` pairs, not an object — pass `[]` if there is none.
- If `mode` is left out, it is `'Terminal'` (the daemon's `CreateProfile` default) — different from the registry `agentlist.createAgent` default (`'StreamJson'`) and the `agent.spawnInto` default (the harness's default).
- `window.__engram` (store snapshot) exists only in DEV builds.
- The view cache (`useViewStore`) is not in `__engram` — find the `/src/store/viewStore.ts…` URL the page received in `performance.getEntriesByType('resource')` and `import()` exactly that URL (DEV). A URL with the query stripped opens an empty new store.

### Shell invoke — `window.__TAURI__.core.invoke`

- Call shell commands directly — `list_tabs` · `get_view` · `set_split_ratio` (slot width · ratio lower bound 0.1) · `assign_agent` · `move_slot_to_window` · `settings_set` · `restore_status`.
- `list_tabs` takes a window label — `invoke('list_tabs', { window: 'main' })`. With `{}` it throws.
- Daemon bus command (no token · main window) = `invoke('forward_daemon_command', { cmd: { Command: { envelope: { name: '<command>', request_id: crypto.randomUUID(), owner: '', proto_ver: 1, args: { … } } } } })`.
- To peek at IPC calls, do not swap in `window.__TAURI_INTERNALS__.invoke` — the assignment is silently ignored. Wrap `window.fetch` and watch requests to `http://ipc.localhost/<command>`.
- Which call site fired it = `new Error().stack` at the wrapped place. Line numbers are for the vite-transformed version — fetch the transformed version with `fetch('/src/<path>.tsx')` and match (DEV).
- Measure chat style values by their inline values — `document.documentElement.style.getPropertyValue('--chat-font-size')`. `getComputedStyle` passes even when the applied path is dead, because of the theme fallback.

### Short states · real agents

- A screen state that lives under 1 second cannot be caught by polling — first hook a `MutationObserver` recorder into the page, then trigger the action.
- To hold that state still and measure it, before putting it in the slot, wrap `window.__ENGRAM_AGENT__.subscribeOutput`, hold the history chunks, and release them in order.
- This PC's WebView reports `prefers-reduced-motion: reduce` — measure motion after setting CDP `Emulation.setEmulatedMedia` (`prefers-reduced-motion` = `no-preference`).
- Whether a subscription went out is not left in the shell · daemon logs — listen to that event (e.g. `usage-limits-updated`) with `window.__TAURI__.event.listen` and take arrival of the first snapshot as the sign.
- On the first launch after adding a new package, vite re-optimizes dependencies and the main window can go blank with `Invalid hook call` — `location.reload()` once.
- Put the write target of the codex approval-rejection test outside `%TEMP%` and `$QA_TMP` (which can be inside it) — inside `%TEMP%` no approval request is raised. Add that folder to the cleanup list.

### Agent input · output

- For claude · codex, 0 outputs before input · view `buffering` is normal — the live-run unit is input → response, not spawn.
- Terminal agent input = `window.__ENGRAM_AGENT__.writeStdin(id, new TextEncoder().encode('<text>'))`. For the codex TUI, write `'\r'` separately, in one more call — if written together, it stays in the input box.
- Chat slot input = set the value on that slot's `textarea` with the native setter (`Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value').set`), then an `input` event, then an Enter `keydown` (both `bubbles: true`). Empty-slot marker = `[data-rich-empty]`.
- Read the commands the agent actually typed from the session record, not the slot text — claude = tool_use · results in `~/.claude/projects/<cwd slug>/<session>.jsonl`, codex = `~/.codex/sessions/` rollout (read only).
- Do not read process command lines containing Korean through the console — dump them with `Get-CimInstance Win32_Process … | Out-File -Encoding utf8 "$QA_TMP/<name>.txt"` and read the file (the console code page corrupts them).

## Window control · sessions

- Before measuring window · focus · screen capture · native input, check that the session is not locked — if `powershell -NoProfile -Command "\$s = (Get-Process -Id \$PID).SessionId; Get-Process LogonUI -ErrorAction SilentlyContinue | Where-Object { \$_.SessionId -eq \$s }"` prints anything, it is locked (this is the test for unverified). A LogonUI in another session (console · another RDP) is not a lock. If locked, that live run stops early as no-means PARTIAL.
- Measure with CDP input or the DOM where they can show the same thing. Real OS clicks · keys land in whatever window is in front — before the first one, report to main so the user can pause typing; before each click check that `WindowFromPoint` at that point is the app window, and before each key that the app window is the foreground. A CDP click does not bring the window to the foreground.
- Moving · maximizing · minimizing · closing a window and foreground verdicts cannot be done with webview JS (capability blocks it).
- Hidden-window verdict = `window.__TAURI__.window.getCurrentWindow().isVisible()` in that window (`CDP_MATCH`). `document.visibilityState` is `visible` even in a hidden window.
- The hook blocks PowerShell `Add-Type` P/Invoke — build a C# helper (user32 `SetWindowPos` · `ShowWindow` · `GetForegroundWindow` · `WindowFromPoint` · `EnumWindows`) in `$QA_TMP`:
  ```bash
  MSYS_NO_PATHCONV=1 /c/Windows/Microsoft.NET/Framework64/v4.0.30319/csc.exe /nologo /out:"$(cygpath -w "$QA_TMP/win.exe")" "$(cygpath -w "$QA_TMP/win.cs")"
  ```
- Give csc backslash paths — a slash source path dies with `CS1504` (cannot open the file).
Former section names (cited elsewhere): qa binding appendix — engram-dashboard = 「qa 바인딩 부록 — engram-dashboard」, The CI jobs run locally — when CI cannot be used = 「전체 회귀 — CI 세 잡 로컬 실행」 (Full regression — the three CI jobs run locally), Rust jobs = 「backend 잡」 (backend job), Generated-file sync (ts-rs) = 「생성물 동기 (ts-rs)」, gates job = 「gates 잡」, frontend job = 「frontend 잡」, GUI recipes = 「GUI 조리법」, Frontend command registry — `window.__engramCmd` = 「프론트 명령 레지스트리 — `window.__engramCmd`」, Client escape hatch — `window.__ENGRAM_AGENT__` = 「클라이언트 탈출구 — `window.__ENGRAM_AGENT__`」, Shell invoke — `window.__TAURI__.core.invoke` = 「셸 invoke — `window.__TAURI__.core.invoke`」, Short states · real agents = 「짧은 상태 · 실 에이전트」, Agent input · output = 「에이전트 입출력」, Window control · sessions = 「창 조작 · 세션」.