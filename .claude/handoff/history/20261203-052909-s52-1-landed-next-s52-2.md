# S52 agent-harness plugins — S52.1 landed (toolchain + agent-harness-api crate); next S52.2 (plugin loader, wasm host, registry)

## Read first
- The user is asleep (자리 비움 since 「나 잘테니깐 한 30퍼센트 정도 남기면 정지해.」). Their working rule for this run: 「구현가지 쭉 진행해」 — keep going through implementation without asking; stop only at a cuttable point once ~30% context remains. This handoff is that stop.
- Explain to the user in plain terms with C++/UE analogies; first line = the answer. ADR status words (Proposed/Accepted) confused them — say 「확정」/「확인 전」 instead.
- The S52 TRD review rule that saved rounds: when a reviewer class keeps producing new cases in consecutive rounds, stop fixing cases — close it structurally or move the class to the stage where it can be tested (review flow §4). Use it early in S52.2.

## One-line state · next first action
- State: topic S52 (branch `v0.5.0/feat/agent-harness-plugins`). PRD approved, parent TRD v8 reviewed (deep, PASS), ADR-0436/0437/0438 written, spike done, stage S52.1 implemented, reviewed (deep, PASS) and QA PASS, committed `403fc886` and pushed.
- Next first action: `/engram-implement` stage **S52.2** (plugin loader, wasmtime host, registry, `harness.list`, test plugins) from `docs/process/S52-agent-harness-plugins/trd.md` §5 S52.2 — including the "Handed over from S52.1" line there. Announce the plan (start question = inform, don't ask), spawn one coder (worker-senior), then code review (deep: new dependency wasmtime 51, lifetime/traps) → QA → commit. Then S52.3 needs its own stage TRD `trd-harness-id.md` first.

## Repo state (measured at save, 20261203-052909)
- Branch `v0.5.0/feat/agent-harness-plugins`, HEAD `403fc886`, 0 ahead / 0 behind origin before this handoff commit. Working tree clean.
- Outside this repo (I:/Engram master, not pushed): `58d70c6` global-feedback row (isolated workers start their shell in the main worktree), plus an engram-implement feedback row (PRD data-format check) committed this session.
- The old `v0.5.0/chore/misc` branch is stale vs master and holds 4 unpushed handoff commits and a T-135 that collides with master's archived T-135 (recorded in `docs/tracking.md` T-159).

## Verification state
- S52.1 QA (worker, binding table): CI's three jobs locally — workspace 7171 passed, 35 gates rc=0, frontend 3043 passed + tsc; shell real-daemon lane `stop_smoke --ignored` 4 passed; `cargo build --locked -p engram-dashboard-agent-harness-api --target wasm32-wasip2 --features guest` OK. Mutation check not possible (covered lines have no operators). claude/codex lanes off (paths untouched; CLI versions unchanged: claude 2.1.330, codex 0.172.0).
- Not verified: GitHub CI on `403fc886` (first run on rustc 1.100.0; whether the runner installs wasm32-wasip2 from rust-toolchain.toml). Check: `gh run list -w ci.yml -c 403fc886 --json databaseId,status,conclusion`.
- Spike facts (adapters, wasmtime) are in `docs/process/S52-agent-harness-plugins/spike-2026-12-02.md`.

## Decisions
User decided:
- (묻지 않음) 주제 시작 · 선택지 없음 · 고른 것 「응 시작해.」 · 추천과 —
- 확인(스파이크) 먼저 · 상황: ACP adapter·wasmtime이 Windows에서 실측 전 · 선택지 확인부터 ★ / 모듈 구조 PRD부터 · 고른 것 「ㅇㅇ 확인부터 다 하고 진행해.」 · 같음 · 조건: 「업데이트는 최신으로 받고」 (adapters latest for the spike; toolchain taken to 1.100.0 for wasmtime 51)
- ADR-0437 확정 · 상황: spike passed with host-fillable gaps · 선택지 확정 ★ / 확인 전 유지 · 고른 것 「어쨋든 진행하면 되긴하는데」 · 같음
- PRD D1 런타임 받기 · 상황: app has no Node, adapters need Node ≥ 22 · 선택지 처음 쓸 때 받기 ★ / 설치 파일 포함 / 사용자 설치 · 고른 것 「그러면 되긴한데 딜레이 기간동안 유저는 버그라고 생각할텐데?」 → progress shown, daemon prefetches at start, status to callers in headless mode (「데몬만 뜨면 잠수함이란거지? UI에서만 보여주고」) · 같음
- PRD 승인 (D2 pin per release, D3 try to keep priming on claude resume, D4 folder name `plugins`) · 고른 것 「쭉 진행하면 될것같은데」 · 같음
- 로그 · 고른 것 「한마디로 기본 흐름은 보여야된다는거. 이건 그냥 트레킹에 저장해놔. 로그 부분은 나중에 개선해야지.」 → `docs/tracking.md` T-160 · 추천과 —
- 멈추는 규칙 · 고른 것 「30퍼센트 되고 나서 바로 하지말고 끊을 수 있는 타이밍에 끊으라고」 · 추천과 —
Claude decided (all recorded in TRD v8 / ADR-0438): one host-side `PluginHarness`, overrides per (harness id, function); host trait in the agent crate, plugin trait `AgentHarnessPlugin` in the api crate; built-in harness ids stay `claude`/`codex` (a `claude-code` id would silently stop `builtin/settings` sections, preset tags and prompts); guest calls pure — every process runs in the host (probes as ordered steps + parse); fuel + 5 s wall-clock cap per call; secret rule (guest inputs built before token injection, data-folder reads refused, nonce placeholders); fail-closed launch calls; manifests read before `daemon.json` publish, modules compiled after; adapter lockfiles per plugin, Node pinned by the host; chat link on the TransportOwned shape, cancel sweep rules; toolchain 1.100.0. Rejected: guest-run probes, epoch-only and fuel-only budgets, per-plugin overrides, launch fallback for disabled plugins.
Open (hold, ask the user when they are back):
- Claude chat `settingSources`: `["project","local"]` (default; mail survives `allowedMcpServers: []` but user-level settings and ~/.claude/CLAUDE.md drop in chat) vs including `user`.
- Terms gate before shipping (ADR-0437) — who confirms; no legal conclusion here.
- Harnesses needing a new host mechanism kind wait for an Engram release; API-only harnesses only as external ACP processes.
- Decision pending (T-134): the Windows shim-wrapping refusal rule — settled in S52.2 by testing the host against real cmd.exe.
- qa binding root-output grep is blocked by the global rm hook when typed in a Bash call (runs from a script file) — binding or hook fix to choose.

## Failed approaches (do not repeat)
- Fixing review findings case by case for a recurring class (TRD rounds 3–6 on cancel/time budgets; S52.1 rounds 3–5 on cmd wrapping): each fix opened a new case. Close the class with one structural rule, or move it to the stage that can test it.
- Telling the coder the guest wraps cmd (my round-1 brief) contradicted ADR-0438 and cost a round — check briefs against the ADRs before sending.
- Subagents cannot write report files (harness blocks it) — ask for text results only.

## Resume command
`git log --oneline -3 && gh run list -w ci.yml -c 403fc886 --json status,conclusion && sed -n '/### S52.2/,/### S52.3/p' docs/process/S52-agent-harness-plugins/trd.md`

## References
- `docs/process/S52-agent-harness-plugins/`: `README.md`, `prd.md` (approved), `trd.md` (v8, stage items + handovers), `spike-2026-12-02.md`, `spec-brief.html` (structure briefing, rounds 1–3).
- ADRs `docs/decisions/0436-*`, `0437-*`, `0438-*`; `docs/tracking.md` T-134 (topic), T-159, T-160.
- Code: `crates/engram-dashboard-agent-harness-api/wit/agent-harness.wit` (the contract), `crates/engram-dashboard-agent/src/backend/mod.rs` (`AgentBackend`, to become `AgentHarness`), `usage/probe.rs`, `launch.rs` (LaunchKit/LaunchArtifacts), `daemon/src/lib.rs` `run()` (publish point), `daemon/src/data_dir.rs` (`DataLayout`, `find_install_root`).
