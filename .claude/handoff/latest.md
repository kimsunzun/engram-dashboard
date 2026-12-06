# Cold-load fix landed (pushed, CI green); S52.4 stage plan written but its TRD review is held at the rework cap — needs the user

## Read first
- User-facing replies in Korean only, first line = the answer; this session the user was repeatedly frustrated by answers that skipped the concrete situation or used a premise the app does not have (an "app update" — there is no update system). Lead with the scene: what the user does → what happens. Explain jargon (e.g. "terminal mode through the plugin" = only the *launch knowledge* moved into the wasm plugin; PTY stays in core).
- Away mode: the user went to sleep with 「야야 이거 끝나고 푸쉬를하든 뭘하든 알아서 하고 다음 스탭까지 쭉쭉 진행해」 and 「30프로 정도 남기고 핸드오프 하면 될듯」 — autonomous, push allowed, handoff at ~70 %. Don't stop at stage ends when told to keep going (feedback row filed).
- The user thought S52 was "right before the UI"; it is not — S52.4 (runtime store), S52.5 (ACP chat, the biggest), S52.6 (packaging) remain, then T-165 (plugin manager: on/off, third-party trust) and T-164 (background popup). JSON/chat mode is still native `chat.legacy` until S52.5.

## One-line state · next first action
- State: the built-in plugin's release cold load (3.4 s > LOADING_WAIT 2 s) is fixed by wasmtime `parallel-compilation` (ADR-0461), committed 31b24457, pushed, CI run 47692103357 green. S52.4 plan `docs/process/S52-agent-harness-plugins/s524-plan.md` (revision 6) is committed (3faebc2c) but its full TRD review ended FIX at the 5-round rework cap → held; no S52.4 code exists.
- Next first action (proposal — wait for the user): report to the user and ask (1) whether to accept the S52.4 plan with the two open Codex findings fixed in the plan without another review round, or run one more review round; plus the ask-later forks U1–U3 (below). Then start S52.4 chunk 1 via /engram-implement.

## Repo state (measured 20261207-052109)
- wt3 branch v0.5.0/feat/agent-harness-plugins, HEAD 31b24457, 0 behind / 0 ahead of origin before this handoff commit (1 ahead after it, not pushed). Working tree clean.
- This session's commits: 6af877f7 + aa1da237 ADR-0461; 3faebc2c S52.4 plan (review held); 31b24457 perf(plugin-host) parallel compile [qa partial: mutation not possible].
- Engram repo (I:/Engram): feedback commits c1213cf (scene premise, user-facing-rules) and dc7a0bb (away mode continue past stage ends, global-rules) — local; `git log origin/master..master` printed nothing (push state not verified further).
- Left from earlier: worktree I:/Engram/apps/wt3-c5 (merged branch s523b-c5) — removable with user OK.
- Temp: C:/Users/kimsunzun/AppData/Local/Temp/clt (5.1 GB bench build) recycled; QA cleaned clt2 and its QA_TMP. Scratch benches remain under the session scratchpad (coldload/, offline/, review-*), disposable.

## Verification state
- Cold-load fix (31b24457): review deep (Claude lead + risk-axis + Codex) PASS after 3 rounds. QA PARTIAL: full regression PASS on tree 6547d522 (workspace 7263, gates 40/40, vitest 3101, tsc, built-in plugin host tests 85), lanes off (paths untouched; claude 2.1.330 / codex 0.172.0 unchanged), mutation check NOT possible (changed lines have no operator mutate.mjs supports), release bench cold 892 ms median / warm 51 ms / RAYON_NUM_THREADS=1 → 4.5 s. After QA only timing comments changed. CI green.
- NOT verified: debug cold load (~44 s before; QA saw 83–109 s debug under load — not a benchmark); real OS thread-spawn failure path (covered by a unit test with a failing pool, not a real OS failure).
- S52.4 plan: lead reviewer PASS (rev 5), Codex FIX (rev 6) — see Decisions/Open. 「게이트 미통과」 for the plan as a TRD (no review-pass line; §9 of the plan records the held review).
- Re-run: full regression per .claude/skill-bindings/qa.md + qa-verify.md.

## Failed approaches (do not repeat)
- Guest size profile (opt-level "s", codegen-units 1, strip) for faster compile: +40 % fuel and time on every guest call (claude settings-folder-load-set 446M → 640M fuel) for a one-time 0.25 s; dropped (ADR-0461 rejected alternatives). `lto = true` does nothing on a cdylib+rlib crate.
- Patching npm-resolution findings one instance per review round (lock entries → package.json → version satisfaction → bundled children): replaced by the class fix D-c — npm runs `--offline` against a cache seeded only from tarballs our Rust fetcher verified (sha512), with allow-git/remote/directory=none, a missing --git path and a loopback tripwire registry. Measured working on npm 11.19.1 for both adapter locks; re-check on 11.21.3 in chunk 3.
- Env var for the runtime override folder: the release daemon is launched via WMI and inherits no env (discovery/mod.rs:38) — use <data>/daemon/config/runtime.toml.

## Resume command
`git log --oneline -6 && git status --short && git rev-list --left-right --count @{u}...HEAD && sed -n '/## 9. Review record/,$p' docs/process/S52-agent-harness-plugins/s524-plan.md`

## Decisions
User decided (this session):
- 원인 조사 · 상황: release cold load 3.43 s > LOADING_WAIT 2 s, only the first try after a first start/new module fails · 선택지 원인 조사 ★ / 2초 유지 · 고른 것 「원인 조사해봐. 근데 앱을 업데이트라니? 아직 업데이트 시스템이 없잖아.」 · 같음
- 미리 굽기(.cwasm) 제외 · 상황: parallel compile alone measured 0.6–0.8 s; precompile 5 ms but per-platform artifacts + unsafe deserialize + 7.3 MB · 선택지 병렬 컴파일(+빌드 최적화)만 ★ / 미리 굽기까지 · 고른 것 「ㅇㅇ 미리굽기는 빼. 쭉쭉 진행해. 지울건 지우고.」 · 같음 · 조건: earlier the user had suggested precompile as the default (「디폴트는 그냥 컴파일로 구워서 나가는게 좋지 않음? 이럴바에는?」) before the measurement
- (묻지 않음) 다른 프로젝트와 비교 측정 · 선택지 없음 · 고른 것 「그럼 다른곳과 비교해서 확인해보면 되겠네. 어쨋든 쭉쭉 진행해.」 · —
- (묻지 않음) 자율 진행 · push · 상황: Claude had planned "local commit, no push, ask in the morning" · 선택지 다음 단계까지 자율 진행·push / 커밋 후 대기 ★ · 고른 것 「야야 이거 끝나고 푸쉬를하든 뭘하든 알아서 하고 다음 스탭까지 쭉쭉 진행해.」 · 갈림 · 근거: 「야 커밋푸쉬하고 그냥 멈출거였어? 자율인데?」
- (묻지 않음) 핸드오프 시점 · 선택지 없음 · 고른 것 「30프로 정도 남기고 핸드오프 하면 될듯」 · —
Claude decided: guest size profile dropped (measured fuel cost); rayon pool started in HostEngine::new with serial fallback (thread-start failure is a value, matching the plugin-load workers); S52.4 Preparing flow deferred entirely to S52.5 (both reviewers' lifecycle findings; one protocol bump); override input = <data>/daemon/config/runtime.toml (WMI env); D-c offline npm as the security boundary; HTTP client ureq ~3.6 + rustls/ring + platform verifier (no tokio for gate 7; webpki-roots fails the licence gate); review intensity deep for the dependency change.
Open (ask the user; defaults in brackets):
- S52.4 plan review held at the cap. Open Codex musts (plan §9): custom-registry tarballs vs --allow-remote=none (built-in npmjs locks unaffected; candidate --replace-registry-host=always); stop_smoke may pick a stale daemon binary (probe must not execute an unknown binary). 권장: redirect port rule. [fix in the plan, then start chunk 1]
- S52.4 forks U1 override folder = runtime.toml key, copy-only (offline route = copy a connected machine's runtime/ of the same OS/arch); U2 runtime progress in the shared popup once T-164 exists [yes]; U3 corporate proxy = runtime.toml https_proxy/no_proxy for the Rust downloader only, Windows system/PAC proxy off [as stated]; U5 report: new crates ureq, rustls, ring, rustls-platform-verifier, zip, tar, flate2 (+ rayon added in 31b24457).
- WMI-launched dev daemons will download ~120 MB Node+adapters once per worktree after S52.4 lands — tell the user.
- qa-verify lacks the CI step "built-in plugin: cargo test --locked (plugins/builtin-agent-harnesses)" — binding change needs approval.
- Lead reviewer 권장 not done: a CI graph check that wasmtime keeps `parallel-compilation` (comments + ADR are the only guard).
- Carried from the previous handoff, still open: chunk 8 create-menu UI [parked]; harnessWordGate load timeout → qa.md known failures?; usage slot needing a second manual refresh [not traced]; chunk 6 holds (1)(3)(4) and wording items; qa.md lane paths and guest-crate test line; slash_path reason / YamlFrontMatter consumer / triple registry assembly [recorded]; explain template vs rule line [unanswered].

## Stop conditions
- Do not start S52.4 coding before the user answers the held plan review.
- Before deleting any shared git item (ref, branch, stash, worktree), list exact names and confirm.

## References
- docs/decisions/0461-the-built-in-plugins-first-load-compiles-in-parallel-not.md; ADR-0458, ADR-0441, ADR-0439, ADR-0452, ADR-0264.
- docs/process/S52-agent-harness-plugins/s524-plan.md (§0 departures, §4 chunks, §5 forks, §7 hand-over to S52.5, §8 review map, §9 review record); trd.md §4.2, §5 S52.4.
- crates/engram-dashboard-plugin-host/src/runtime.rs HostEngine::new / new_with_pool / COMPILE_POOL.
