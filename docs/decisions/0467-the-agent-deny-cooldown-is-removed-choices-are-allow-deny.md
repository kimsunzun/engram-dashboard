# ADR-0467: The agent deny cooldown is removed; choices are Allow, Deny, and Deny and don't ask again; the per-kind dialog rate stays

- Status: Accepted (2026-12-07, basis: user decisions 2026-12-07 recorded in the S37 PC-link UI PRD §1 and §5 (cooldown removed, the card copy) + TRD draft 3.5 §7 D6 + PRD O4 (main default) + PRD+TRD review passed (deep) 2026-12-07) · partly replaced by ADR-0549 (decision 3 choices and heading and decision 4 the answer in the question) · partly replaced by ADR-0586 (decision 2 pace in the app)
- Related: Amends ADR-0394 (decision 4 deny cooldown and decision 6 choice labels) · ADR-0468 (in-app popup, shared pacing) · ADR-0406 (dialog text) · `crates/engram-dashboard-daemon/src/link/peer/approvals.rs` · `crates/engram-dashboard-daemon/src/ask_user.rs` · `docs/process/S37-multi-daemon/trd-pc-link-ui.md` (§3-4 · §4-6 · §7 D6 · U1) · `docs/process/S37-multi-daemon/prd-pc-link-ui.md` (R5a · R12 · AC14 · AC15 · O4 · O20) · Amended by ADR-0549 (decision 3 choices and heading and decision 4 the answer in the question) · Amended by ADR-0586 (decision 2 pace in the app)

## Context
ADR-0394 decision 4 refuses the same (agent, kind) for 10 minutes after a deny without asking (`DENY_COOLDOWN` in `approvals.rs` — read), and decision 6 sets the choices Approve / Deny / Deny and stop asking this agent. The approved redesign drops the cooldown and uses the Android-style Allow / Deny / Deny & don't ask again (PRD §1; the user approved the card copy, PRD §5 — the wording of that approval is not quoted in the sources, unverified premise). ADR-0394 relied on the per-kind dialog rate, not on the per-agent cooldown, against an agent that spawns new agents (`agent.new`).

## Decision
1. **A deny records nothing per (agent, kind)**: the next request from that agent is recorded, listed at once and asked again. `DENY_COOLDOWN` for (agent, kind), the `denied` map and `Refusal::CoolingDown` (with its text) go.
2. **Guards that remain**: identical-request coalescing, `MAX_PENDING` 8, `DIALOG_RATE` — one new question per request kind per 60 s, on the OS dialog and the in-app popup alike (ADR-0468), while ① lists every request at once — and deny-and-stop.
3. **Choices**: Allow / Deny / Deny & don't ask again (허용 / 거부 / 거부 및 다시 묻지 않음), heading 「에이전트 「{agent}」에서 …하도록 허용하시겠습니까?」 / "Allow agent “{agent}” to …?", dialog title "Engram — approval needed" / 「Engram — 승인 필요」. Default Deny; closing the question (✕ / Esc) = Deny.
4. **"Deny & don't ask again"** refuses that agent's gated calls until the daemon restarts, with no unblock, and the question says so in one line.
5. **The system questions' "Not now"** keeps its own 10-minute hold, renamed `NOT_NOW_HOLD`.
6. The rest of ADR-0394 decisions 4 and 6 (expiry 24 h, cap 8, atomic consume, origin marking, quoted agent strings, the full grouped ID) is unchanged.

## Rejected alternatives
- **Keep the 10-minute refusal after a deny** — the approved redesign drops it so a request asked again is shown again (PRD §1, R12). weak, user decision (PRD §5 — the alternative's presentation is not recorded; to be raised to the user).
- **Drop the per-kind dialog rate together with the cooldown** (PRD draft 1 O4 alternative) — a per-agent guard alone is evaded by `agent.new` (ADR-0394 rejected alternatives); with the cooldown gone the per-kind rate is the only spam backstop, so an agent loop would pop one question per request. Grounds: review (ADR-0394).
- **Keep the labels Approve / Deny / Deny and stop asking this agent** — the user approved the Android-style copy (PRD §5). weak, user decision (to be raised to the user).

## Rationale
- PRD R12 and O4: every trust change still needs a human; the per-kind rate keeps spam bounded on both routes, so "asks again at once" can mean up to a minute later in the popup or dialog.
- S37 PC-link UI PRD+TRD review passed (deep) on draft 3.5 (2026-12-07).

## Consequences / invariants
- Agents' help text (`prompts/engram-help.md`) drops the cooldown.
- The per-kind rate must hold on every route a question can show on (ADR-0468); removing it needs a new decision.
- Open, not decided here: an unblock UI for "Deny & don't ask again" (PRD O20, held for the user).
