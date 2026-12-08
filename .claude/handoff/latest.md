# S52.4 chunks 1–6 landed and pushed; chunk 7 (records + real-host lane) is next and waits on one user approval

## Read first
- User-facing replies: Korean only, first line = the answer, lead with the concrete scene. The user dislikes being asked to type a go-phrase ("그냥 해라고 하시면…"): when there is something to decide, ask it directly (「물어볼거 있음 물어봐. 테스트 할거 있으면 테스트 하고.」); otherwise keep going (「쭉쭉 진행해」).
- PC load: QA builds made the PC stutter (user paused once). Every cargo run in briefs uses CARGO_BUILD_JOBS=8 and never two cargo commands at once; keep that.
- The whole S52.4 store is in the agent crate src/runtime/{lock,layout,snapshot,demand,fetch,unpack,cancel,npm,store,gc,notify,settings}.rs, plugin-host registry (demands / keep set / gc_blocker), daemon src/runtime_wiring.rs. After S52.4: S52.5 (ACP chat, biggest), S52.6 (packaging), then T-165 / T-164.

## One-line state · next first action
- State: S52.4 chunks 1, 2, 3, 5, 4, 6 are committed and pushed (f2fedb83, e5616063, 07bd6fd7, e6a5b690, 1b51f970, d232ac25), each through deep review (Claude lead + risk-axis + Codex) and full-regression QA. Only chunk 7 remains (plan row "7. Records + real-host lane").
- Next first action (proposal — wait for the user): get the answer to the pending question (qa binding 「셸 실 데몬」 row → `cargo build -p engram-dashboard-daemon --features runtime-fixtures` before stop_smoke), then start chunk 7 via /engram-implement: ADR amendment of ADR-0469 (via /engram-adr link/supersede partial), architecture.md, TRD §5 S52.4 "Implemented", tracking (T-164 note, §7 hand-overs to S52.5), qa binding rows (stop_smoke fixture build; the ignored real-host lane), `agent/tests/runtime_real_hosts.rs` (#[ignore]) run once with a deep data path (≥ 120 chars), optional scripts/pin-node.mjs + adapter bump steps.

## Repo state (measured 20261208-101629)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD d232ac25, 0 behind / 0 ahead of origin before this handoff commit (1 ahead after it, not pushed). Working tree clean.
- Session commits: 8dcc45b2 plan rev 7; 58752df9 + 7dc9589e ADR-0469; f2fedb83 c1; e5616063 c2; 07bd6fd7 c3; e6a5b690 c5; 1b51f970 c4; d232ac25 c6. All chunk commits carry [decision pending] (holds in tracking).
- target/debug/engram-dashboard-daemon.exe is currently a runtime-fixtures build (dev daemons launched from it would use HttpFetcher::for_tests); `scripts/rebuild-run-debug.bat` rebuilds it plain.
- Review snapshot refs refs/review/s524-c*-r* exist in the shared .git (local only, disposable — ask before deleting shared refs).
- Not ours: worktree C:/Users/kimsunzun/AppData/Local/Temp/engram-qa-20261208-101554/wt (another session, multi-daemon).
- Left from earlier: worktree I:/Engram/apps/wt3-c5 (merged) — removable with user OK (not checked this session).

## Verification state
- Every chunk: deep review to PASS or to a held class; QA = CI three jobs locally (+ --no-fail-fast, + built-in plugin cargo test --locked), mutation check, lanes per table. Chunk 6 also ran the claude + codex token lanes (PASS; codex conversations left in ~/.codex: 01a25234-c3d0…, 01a25235-2109…, 01a25235-457d…, 01a25235-6874…; claude sessions written under ~/.claude/projects) and stop_smoke with the fixture build (5 passed), and base+daemon tests in a CRLF checkout (QA caught a CRLF-only failure of two new source guards; fixed).
- Passed over provisionally (user to confirm): ws_e2e case09 (T-83), src/util/harnessWordGate.test.ts 5 s timeout (T-163), two asset-library launch tests under load (T-169). Each passed alone at its baseline.
- NOT verified: anything on Linux/macOS (tar.gz path, POSIX branches, exec bits); the in-tree tar symlink test is a skip on this PC (os error 1314); real nodejs.org / registry downloads through the store (chunk 7 real-host lane); release build without the marker (build-release.ps1 check only exercised standalone); ureq's actual log targets.
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md, with CARGO_BUILD_JOBS=8.

## Failed approaches (do not repeat)
- Patching validator / redaction / cancel-check findings one instance per round: Codex finds a new instance every round. Close the class instead (worked: allow-listed lock entries; diagnostics = origin + validated label only; npm output → error codes only; audit tables for cancel points), or hold the class after it repeats.
- QA brief built by string-replacing a previous chunk's brief: produced a truncated file once and a stale mutation target once. Rebuild from the payload and verify size/opening line/snapshot before spawning.
- `git add -A` output (LF→CRLF warnings) leaked into a tree id once; take the last line of write-tree output.
- Source guards using find("\n}\n") break on CRLF checkouts (core.autocrlf=true here): normalise "\r\n" first.

## Resume command
`git log --oneline -8 && git status --short && git rev-list --left-right --count @{u}...HEAD && sed -n '/7. Records/p' docs/process/S52-agent-harness-plugins/s524-plan.md`

## Decisions
User decided (this session):
- S52.4 held plan review · 상황: TRD review stopped at the 5-round cap with two Codex musts open (custom registry vs --allow-remote, stale daemon in stop_smoke) · 선택지 고치고 바로 시작 ★ / 리뷰 한 번 더 · 고른 것 「고치고 바로 시작 (권장)」 · 같음
- (묻지 않음) 진행 방식 · 상황: Claude had asked the user to say "그냥 해" to start · 선택지 없음 · 고른 것 「음? 물어볼거 있음 물어봐. 테스트 할거 있으면 테스트 하고.」 · —
- (묻지 않음) 자율 진행 · 선택지 없음 · 고른 것 「쭉쭉 진행해.」 · —
- (묻지 않음) 일시중지 · 상황: chunk 2 QA builds running, PC stuttering · 선택지 없음 · 고른 것 「일시중지해봐 끊기네」 · — · 근거: 「끊기네」
- 재개 · 상황: QA stopped and its processes killed; Claude offered resuming locally (and deleting the QA temp worktree) or letting CI run QA · 선택지 로컬 재개 / CI에 맡기기 · 고른 것 「해도됨」 · —
- 핸드오프 시점 · 상황: context past 70 %, chunk 6 just landed · 선택지 지금 핸드오프 ★ / 계속 · 고른 것 「핸드오프 하고 다음세션에서 하자.」 · 같음
Claude decided (grounds in commit messages and plan §0/§8):
- Plan rev 7: --replace-registry-host=always (measured needed on npm 11.19.1 and 11.21.3), stop_smoke scans the exe for a feature-gated marker, redirect origin includes the port; ADR-0469 written before chunk 1.
- D-d: adapters under <data>/runtime/adapters/ (plugin id may be "node"); plugin lock drops the undefined node field.
- Lock entries allow-listed; inBundle refused anywhere; every entry needs its own resolved + sha512; package names = validate-npm-package-name validForOldPackages (so events/buffer/legacy names pass); strict SemVer; case-collision and 255-char component rules.
- A read-but-npm-refused pair is kept under its byte hash and does not block GC (folder known); a missing built-in plugin blocks GC; module-load errors after the scan do not block GC (plan §3 reworded).
- Diagnostics never echo URL paths / server text / npm output (origin + validated label; npm error codes only).
- Platform TreeRoot::end_after_exit (Windows ends the Job, POSIX sends nothing after a reap).
- Store: cancel() never waits for a listener; no listener call after wait_exit returns true; settle push per entry, an entry's next terminal state replaces its own pending resend; GC refuses links below the resolved root; store root may itself be a link.
- Agent command bindings keep bigint for u64 (existing convention, 35 fields); wire types are number.
- Load limit CARGO_BUILD_JOBS=8 for all workers.
Open (ask the user; defaults applied):
- PENDING QUESTION (asked, unanswered): change qa.md 「셸 실 데몬」 row to build the daemon with --features runtime-fixtures (stop_smoke refuses a plain exe now; the lane is red as written).
- Provisional pass-overs: T-83, T-163, T-169.
- Held classes (decision pending): T-166 (names the OS cannot create), T-167 (diagnostics text / cancel inside dependency I/O), T-168 (POSIX npm tree end + reader lifetime), T-170 (link-check TOCTOU, panic leaves store dead).
- Third-party plugins whose npm locks use inBundle / hasShrinkwrap are refused.
- rustls 0.23.48 deprecates the ring default provider → downloads use no post-quantum key exchange.
- New crates to report: ureq, rustls, ring, rustls-platform-verifier, zip, tar, flate2 (+ transitive); daemon dev-deps zip/tar/flate2/sha2/base64, optional url.
- qa-verify suggestions (binding change needs approval): --no-fail-fast for the workspace test; add the built-in plugin cargo test --locked step; run cargo fmt --check first; consider a CRLF checkout for mutation copies.
- U1 override = copy of another machine's runtime/ only; U2 runtime progress in the T-164 popup later; U3 corporate proxy = runtime.toml https_proxy/no_proxy + env only (no Windows system/PAC proxy).
- WMI-launched dev daemons download ~120 MB once per worktree now.
- Carried from earlier handoffs, still open: chunk 8 create-menu UI [parked]; usage slot second refresh [not traced]; chunk 6 (S52.3b) holds; explain template vs rule line [unanswered].

## Hand-over notes for chunk 7 / S52.5 (from reviews; binding where marked)
- chunk 7 ADR amendment must record: D-d adapters/ layout; no plugin-lock node field; url + base64 direct deps of agent; allow-listed lock entries / inBundle refused / old-package names; NpmRefused kept + not blocking GC; built-in missing blocks GC; no Verifying phase; Failed.url = origin only; cancel()/wait_exit guarantee; ureq cap layer; ring provider deprecation.
- S52.5: snapshot revision restarts at 0 per daemon process (receivers reset on reconnect); override paths are final \\?\ paths handed to Node — verify Node runs from them; store worker/notifier panic leaves the store silently dead.
- Recorded, not fixed: clock seam for fetch backoff/deadline; tripwire without SO_EXCLUSIVEADDRUSE; npm TEMP writes untraced; spawn→attach panic window; unix DWARF vs the marker const; RuntimeNeeds' first lock read on the boot task; duplicated test helpers (agent runtime_store.rs ↔ daemon runtime_status.rs); probe-failure diagnostics show the first NotFound.

## Stop conditions
- Do not edit .claude/skill-bindings/qa.md (or qa-verify.md) without the user's approval.
- Before deleting any shared git item (refs/review/*, branches, stashes, worktrees), list exact names and confirm.

## References
- docs/process/S52-agent-harness-plugins/s524-plan.md (§0 D-a..D-d, §3, §4 chunk 7 row, §5, §7 hand-over to S52.5, §8–§9), trd.md §4.2 / §5 S52.4.
- docs/decisions/0469-the-runtime-store-installs-pinned-node-and-adapters-offline.md.
- docs/tracking.md T-166 … T-170, T-83, T-163.
- docs/reference/architecture.md I14.
