# Handoff: S37 two-PC PC-link test at home — the overnight load/security test did NOT run (claude agents are blocked from CLI mail); pick a working mail path and restart

## Know first
- **Scope = the PC link (iroh) only.** Guide the user in Korean, one small step at a time, short. Feedback from the user is **collected only, not fixed here** (fixes happen later on the company PC). Feedback goes into `docs/tracking.md` (T-298 numbered items, or its own T item when it is a real bug).
- **Overall plan (user, in force):** ① user looks through everything — done. ② I run the hard load/security tests, write up, commit, push — **this is where we are, and tonight's run produced nothing (see below)**. ③ fixes on the company PC. ④ final self-test by me (needs the home setup).
- **The user is asleep (자리 비움).** Keep-awake is on for this session. Do read-only / load tests through the night; anything that needs the user (or the remote PC-B user) waits.
- **The session model keeps flipping to Opus 4.8 / Fast mode** on its own. Not an engram problem — it is the app. The user turned Fast off and set the model back to `claude-opus-5-6`. If it flips again, tell the user; you cannot change your own model.
- **VPN (Cato) is OFF** — confirmed (adapter Disconnected, default route via 192.168.50.1). The link may stay on only while the VPN is off. **Before the VPN is ever turned back on, tell the user to switch 「다른 PC와 연결」 OFF first**, and the switch stays off on the company PC.

## One-line status · next first action
**The overnight load/security test did not actually run.** The approach was wrong: I had agent `A` (a **claude** backend) run a bash script that sends `engram mail send` from the command line, but **claude agents are refused CLI mail** — every send returned `{"code":"MAIL_NOT_ALLOWED"}` (ADR-0133: claude mails only over its MCP channel, `mail_allowed` is false for MCP-capable backends). 0 of ~840 mails were delivered. I created a `stop` file and the script ended at 04:30:40; nothing to keep.

**Next first action (proposal):** pick a mail path that actually works, then restart the load/security run. Two options — recommend the first for a hard overnight run:
1. **A separate test daemon + a CLI-mail-capable credential.** A `shell`(Program) backend is *excluded from mail entirely* (ADR, security), so it is NOT the answer. The CLI-mail grant (`mail_allowed = uses_mail && !accepts_mcp_config`, `crates/engram-dashboard-daemon/src/control/mod.rs:162`) is true only for a **non-MCP** mail-using backend (codex/gemini shape). Decide with care and verify in a throwaway before trusting it; do not fabricate a credential by hand.
2. **Drive agent `A` in natural language** — tell `A` "send N numbered mails to the other PC's agent and log the replies". That uses claude's real MCP path (the one real users hit), but it is slow and burns tokens on both PCs. Good for correctness/edge cases, poor for raw load.

## Two-PC state right now
- **PC A** = this PC, DESKTOP-TIBVHR4, `192.168.50.159`, Ethernet into the Wi-Fi router. Engram + daemon running (daemon pid was 31616 earlier; re-check). Agent `A` at `C:\Users\kimsu\OneDrive\문서\A`. Control URL/token are in this shell's env only for *this* daemon.
- **PC B** = DESKTOP-O2AGEB6, `192.168.50.162`, Wi-Fi "Kim4G", Windows 10, one HDD, i5-3450S, 8 GB. Engram + agent `C:\` running (node pid 8360 → claude pid 3500, per PC-B Claude at 04:26). Sleep off, screen-off 10 min. **Reached only via the Claude session "PC 이름 확인"** (`bridge:session_01Pv6RuqXWgMsjqUuXYiJfMn`, Remote Control). That session is **read-only**: agent-stop / daemon-kill / Engram-restart / PC-restart all need PC-B's own user to approve there, and that approval is not given. Its name for PC A is `main`.
- **Link:** both on the same router; **「같은 네트워크」(LAN) only** — relay OFF, direct OFF, lookup OFF (`network = {enabled, lan:true, relay_on:false, direct:false, lookup_on:false}`). Last link-up 01:38:45. The user turned PC-B's LAN on.
- Recipient string that resolves to PC-B's agent: `C:\@DESKTOP-O2AGEB6` (earlier a manual mail there returned delivered + reply).

## The hard tests still to run (from `docs/unverified-tests.md`, "home — 2 PCs" rows)
None of these ran tonight. Pick the working mail path first, then:
- Mail to a **stopped agent** on PC B is held, delivered on its start (needs PC-B user to stop/start `C:\`).
- **Forced daemon kill** on PC B during sends → "unconfirmed"/"not delivered", link back on restart (needs PC-B user).
- **Removing a PC under traffic** drops the live link within 1 s; later attempts refused (can do from PC A alone).
- **Per-PC backstop: >600 mails/min → `REMOTE_LIMIT`**, normal rates all delivered (needs a working CLI-mail path — this is the main load test).
- **Third unpaired daemon refused** (AC5) — spin a 3rd daemon with its own data dir + `network.port`.
- **Burst of knock attempts** rings the knock list ≤ once/2 s (AC, `gate.rs`).
- Edge inputs: oversize body (64 KiB cap = `control/ingress.rs` MAX_BODY_BYTES), bad UTF-8, forged `from`, bad recipient — these are quick once mail works.
- **Restart PC B and start an agent first thing** confirms T-300 (slow first start) — LAST, with the user present.

## Repo state
- Branch `v0.5.0/fix/approval-failure-box`, HEAD `423b2485`, **in step with origin** (this handoff's commit comes after this body is written, so it will be +1 after).
- Uncommitted, **there before this session, not mine, left alone:** `src-tauri/Cargo.toml`, `src-tauri/gen/schemas/{desktop,windows}-schema.json` (line-ending noise), and untracked `docs/process/S37-multi-daemon/pc-link-structure.html` (a duplicate). Do not sweep these into an unrelated commit.
- Today's feedback is already committed and pushed: T-298 (23 screen items), T-291, T-300–T-303.

## Verification state
- **Verified earlier in the hand test** (moved to Done in `docs/unverified-tests.md`): same-network auto-link, direct-address-only link, phone-hotspot link, rename+approval keeps the link, off/on re-link, remove+re-add from knock row, [Discard] of unsaved methods. All on a **release build of c7977225**.
- **NOT verified / 미검:** every "hard test" listed above. Tonight's overnight run = **0 delivered (all MAIL_NOT_ALLOWED)** — treat as not run.
- **미커밋/미저장:** nothing of mine is pending — the night-test output (`.../372479261113/scratchpad/night/out/`) is all failures and is **not worth moving into the repo**; that scratchpad is on the OLD session dir and may be cleared. New session dir = `398991145449`.

## Failed approaches (do-not)
- **Do NOT run `engram mail send` from a claude agent** (A, or any claude backend) — always `MAIL_NOT_ALLOWED`. Exact body: `{"code":"MAIL_NOT_ALLOWED","hint":"This credential is not allowed to use mail. Retrying will not change that.","status":"error"}`. The night script `.../scratchpad/night/night-test.sh` is built on this wrong assumption — do not reuse it as-is.
- **Do NOT expect a `shell`/Program backend to send mail** — shells are excluded from the mail recipient list entirely (`backend/shell/mod.rs`, user decision 2026-08-17), so they can neither send nor receive.

## Resume command
```
cd /c/engram/app/engram-dashboard && git status -sb && git log --oneline -3
PYTHONUTF8=1 python -c "import json,glob;print(json.loads(json.load(open(glob.glob('release/data/daemon/state/peers.*.json')[0],encoding='utf-8'))['body'])['network'])"
```
Reach PC B only through the Claude session `PC 이름 확인` (SendMessage). ListAgents to confirm it is still listed.

## Decisions
**User decided:**
- 「피드백은 그냥 수집만하면되고 나중에 회사컴 세션에서 하면될듯」 — collect feedback only tonight; fixes on the company PC.
- 「너가 하드 테스트든 뭐든 쭉쭉 테스트해서 정리하고 올리고」 / 「토큰도 남아서 부하테스트? 그런것도 막해도 될듯」 — run the hard/load tests through the night, write up, commit, push. Autonomy to go hard.
- 「A를 경유하든 뭐든」 — any path to drive the test is fine (A, or otherwise). → that is why option 1 (test daemon) is open.
- Merging a work branch to master **always needs the user's approval**; push on a personal project does not.
- PC-B off/kill/restart tests need PC-B's own user's approval, which is **not given** — skip those until then.

**Claude decided (this session):**
- Recommend a separate test daemon with a CLI-mail-capable credential over driving A in natural language, for a real overnight load run. Open for the next session to re-judge after checking `mail_allowed` derivation.

## Stop conditions (stop and ask the user)
- The link will not come back up on the same-network path, or PC A's network/VPN state changed.
- A test would need PC B's user to stop/kill/restart anything — hold it and do the PC-A-only tests first.
- Before the VPN is turned back on — the link switch must go off first.

## Reference paths
- `docs/tracking.md` — T-298/T-291/T-300–T-303 (tonight's collected feedback).
- `docs/unverified-tests.md` — the "home — 2 PCs" rows are the hard-test checklist; Done rows are what passed.
- `crates/engram-dashboard-daemon/src/control/mod.rs:162` — `mail_allowed = uses_mail && !accepts_mcp_config` (why claude CLI mail is refused; how a CLI-mail credential would arise).
- `crates/engram-dashboard-daemon/src/control/mcp_server.rs:166` — `MAIL_NOT_ALLOWED` code/hint and the gate.
- `crates/engram-dashboard-daemon/src/link/peer/{mail.rs,gate.rs,book.rs,approvals.rs}` — the link limits (IN_FLIGHT_CAP 256, MAX_QUEUED 64, MAX_KNOCKS 32, MAX_PENDING 8, flap window, etc.) to target in the load/security tests.
- `crates/engram-dashboard-messaging/src/service.rs` `BACKSTOP_WINDOW` (600/min per-PC backstop).
