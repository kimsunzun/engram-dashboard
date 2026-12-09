# Handoff: S25 client stage — TRD review nearly closed (codex round 6 pending); coder on step 11a items 1/3/8 running uncommitted

## Know first
- User (2026-12-10 night): 「쭉쭉 진행해. 나 자러감. 결정은 다 됐고 구현단계임」 — away; proceed without asking, questions go in the morning report.
- origin/master merged in (33ee534e). Tracking: this branch's T-168..170 renumbered T-208..210.
- Session stopped by the usage limit, not by a finished unit.

## One-line state · next first action
TRD (docs/process/S25-preset-library/trd.md, HEAD 0076f4e8) went through 5 review rounds (lead Claude PASS at round 4; codex rounds 1–5 FIX, all fixed). **Codex round 6 (narrow, on 65c88f42..0076f4e8) was launched and its verdict lands in .review/s25-trd/codex-verdict-r6.md — 진행 중, 이 문서보다 나중 산출물이 있다.** Next: read it; if PASS → replace the "Re-review needed" lines of steps 11/11a/12a/13 with a review-pass line, write remaining ADRs (shared parts, notice delivery modes + ack, new-agent preset in agent-profiles.json, os_open_path containment), then code in order 11a → 11 → 12a → 13 (rough first, local commits).

## In progress (진행 중 — 이 문서보다 나중 산출물이 있다)
- Coder (worker-senior) on step 11a items (1) built-in mount rename engram→built-in (ADR-0489), (3) NewFileKind::Hook, (8) MountStatusRow.writable. Its edits are **미커밋 · 게이트 미통과** (crates/agent, asset-library, daemon, builtin/presets/default.yaml, prompts/engram-help.md, a frontend test). Next session: check the diff, then /engram-review code → /engram-qa → commit. Brief: .review/s25-code/trd-11a.md.

## Repo state (measured 20261210-045620)
- Branch v0.5.0/feat/library-screen, local only (never pushed), HEAD before this commit:
```
 M builtin/presets/default.yaml
 M crates/engram-dashboard-agent/src/commands.rs
 M crates/engram-dashboard-agent/src/launch.rs
 M crates/engram-dashboard-agent/src/library_commands.rs
 M crates/engram-dashboard-agent/src/profile.rs
 M crates/engram-dashboard-asset-library/src/agent_edit.rs
 M crates/engram-dashboard-asset-library/src/builtin.rs
 M crates/engram-dashboard-asset-library/src/catalog.rs
 M crates/engram-dashboard-asset-library/src/config.rs
 M crates/engram-dashboard-asset-library/src/create.rs
 M crates/engram-dashboard-asset-library/src/edit.rs
 M crates/engram-dashboard-asset-library/src/format/read.rs
 M crates/engram-dashboard-asset-library/src/graph.rs
 M crates/engram-dashboard-asset-library/src/host.rs
 M crates/engram-dashboard-asset-library/src/launch.rs
 M crates/engram-dashboard-asset-library/src/lib.rs
 M crates/engram-dashboard-asset-library/src/mounts.rs
 M crates/engram-dashboard-asset-library/src/ops.rs
 M crates/engram-dashboard-asset-library/src/path.rs
 M crates/engram-dashboard-asset-library/src/refs.rs
 M crates/engram-dashboard-asset-library/src/relink.rs
 M crates/engram-dashboard-asset-library/src/rename.rs
 M crates/engram-dashboard-asset-library/src/resolve.rs
 M crates/engram-dashboard-daemon/src/bin/roundtrip_smoke.rs
 M crates/engram-dashboard-daemon/src/control/commands.rs
 M crates/engram-dashboard-daemon/src/control/help.rs
 M crates/engram-dashboard-daemon/src/data_dir.rs
 M crates/engram-dashboard-daemon/src/lib.rs
 M crates/engram-dashboard-daemon/tests/launch_kits_live.rs
 M prompts/engram-help.md
 M src/slots/reference-graph/graphModel.test.ts
0076f4e8
```
- Untracked not ours: .claude/explain/2026-11-14-living-reference-structure.html, structure-viewer-mockup.html. .review/ is git-excluded (review material + verdicts).

## Verification state
- Docs only committed this session; no build/tests run on code. Coder's code unverified.
- Re-check: `git log --oneline -15`; verdicts in .review/s25-trd/*.md.

## Failed approaches (do-not)
- Multi-window draft contract kept producing new must-level edge cases every review round → moved to hold 23 as a pattern; draft pieces (12a (5), draft parts of 13 ③) NOT to be coded until the user decides. While held, closing a slot drops unsaved edits (no prompt) — tell the user.
- Codex quota hit once (reset 04:32); re-run, do not substitute without user approval.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt1 log --oneline -15 && git -C I:/Engram/apps/engram-dashboard-wt1 status --short`

## Decisions
User: built-in editable (12-09 handoff, 요지) — server part deferred until folder layout hold 11; built-in rename 「ㅇㅇ 폴더는 빌트인으로 바꾸는데」 (ADR-0489); re-audit set in spec-brief treated as decided (user reviewed all figures).
Main: launch-notice popup 12 s, pause on hover/focus, × / Esc (VS Code warning timeout, Radix) — docs/research/launch-notice-timing-and-keep-both-suffix-2026-12-10.md; restore suffix stays "name (2)" (code already), agent duplicate "(1)" separate domain; order 11a → 11 → 12a → 13; draft pattern → hold 23.
Open (ask the user, TRD §2-4): holds 11 (built-in original vs copy layout), 12/15/20 (new-agent preset storage/precedence), 16 (hidden-confirm ids), 18 (Settings tab), 19/21 (drafts, under 23), 22 (open allowlist), 23 (keep multi-window drafts vs restrict to opening window). spec-brief.html cleanup pass not done.

## References
- trd.md §1-7..§1-11a, §2-4, §5-4; prd.md §5-3 SD1–SD46; screen-decisions-log.md; ADR-0489.
