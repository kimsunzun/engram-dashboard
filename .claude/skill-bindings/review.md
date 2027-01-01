# review binding — engram-dashboard

## 바꾸는 규칙

- **「The default intensity for the `doc` stage (general documents) is light — do not attach cross-family.」** (§Intensity table — 「If an intensity argument or the project binding raises it, follow that intensity.」)
  - 대신: `doc`-stage reviews and reviews of reference (`docs/architecture.md`) · promise-comment work default to light (1 lead reviewer · no Codex). Full only when the user raises it in words.
  - 이유: user decision 2026-12-01 「레퍼런스는 코덱스 리뷰 안받아도됨. 지금 하고 있는 문서 작업도 마찬가지」 (reference does not need a Codex review; the same for the document work now underway).

- **「Security · data loss = … The normal-use test does not apply here — attacker input and rare timing count.」** (§3 output format — the must definition)
  - 대신: a loss (an overwrite or disappearance by rare timing) that happens only when the user works on the same thing from two views (windows · slots) in turn, and that the user can notice as their own overlap, is not a must — write the scenario and raise it as `권장`; a design document records it as a known limit. A loss on the ordinary path, or one the user does not know about (written to another file · silently dropped), stays a must.
  - 이유: user decision 2026-12-20 「유저가 인지하는 버그는 왠만하면 그냥 넘어가면될것같아. 지가 2개 들고 왔다갔다 저장하는데 날라갈 수 있다는건 당연 인지하겠지」 (bugs the user is aware of can mostly be passed over).

## Code invariants for the code stage

Give every reviewer the same bundle.

- **Design principles** = `CLAUDE.md` 「Design principles」 · **runtime invariants** = the I1… index in `docs/architecture.md` and the comments it points to. Pick and give the items that apply to the touched code.
- **Decisions on the touched code** = extract anchors with `rg -n "ADR-\d{4}" <changed files>` and give the ADRs they point to (`docs/decisions/`) along with them.
- **Command handlers do not panic; they fail with a `CommandError` value** — a panic outside the contained places (agent pump · input writer) ends the process. (ADR-0292 · ADR-0293)
- **Do not add new global handles** — LLM control rides on the daemon bus and `__engramCmd`. Check = `rg "\)\.__ENGRAM_|\)\.__engram" src/ -g '!*.test.*'` — in the results `__engramCmd` is the official surface and the rest are gaps. If lines increased compared with before the change, flag it.
- **If the change involves logging, give `docs/conventions/logging-conventions.md`** — the canonical source for levels · instrumentation duty · the token non-exposure ruling.
- **If the change involves a path that reports failure (dialog · banner · error response · log), give `docs/conventions/failure-reporting-conventions.md`** — the canonical source for the reporting path by who asked for the work.
- **If the change touches a screen (dialog · notice · button · wait · settings page · list), give the files `docs/conventions/README.md` names for it** — a rule broken without a recorded reason is a finding.
- **If the change alters what a screen shows or does, bug fixes included, give the coder's list of alterations and the implement binding's line on it ("Coder checks before hand-over")** — compare the list with the diff and open each basis. An alteration that is not on the list, or whose basis does not hold, is a finding; before the commit main finds the basis or takes the alteration out.
- **If this change makes a sentence of `docs/architecture.md` · `docs/conventions/` · a crate's `lib.rs` head comment · a promise comment wrong, was it fixed in the same commit?**
- **If a new promise that other code relies on was made, was it written as a comment directly above the code that would break it?** (implement binding 「Reference」).

## prd · trd stage conventions

- **If the TRD designs a path that reports failure (dialog · banner · error response · log), give `docs/conventions/failure-reporting-conventions.md`** — the canonical source for the reporting path by who asked for the work.
- **If the TRD designs a screen, give the files `docs/conventions/README.md` names for it.**
- **Flag a constant, default or user-facing policy value with no basis, or whose cited basis does not support the value** — open the cited section.

## Screen-check conditions

- **Theme** — per-topic screen checks look at `dark` (the default) only. `light` · `e-ink` (`src/styles/theme.css`; may differ per window) are checked separately, once, over the whole UI — then check that distinctions seen in dark (selection · focus · borders) do not turn into the same color and vanish.
- **Input means** — mouse · keyboard (tab order · focus — does an invisible element get focus?) · LLM path (can the same operation be done via `__engramCmd` or the daemon bus?).
- **Off-screen observation channels** — accessibility tree (`role` · `aria-label`) · LLM query output.
  - Treat the accessibility tree as the channel through which LLMs · tests read the screen. Screen-reader support is not a goal — do not flag things like screen-reader re-reading problems (user 2026-11-10 「스크린리더 지원이 필요함?」 — "Is screen-reader support needed?").

## Decision record

- Major design decisions · decisions that later work relies on (targets of implement flow §0-1) → ADR (`docs/decisions/`) — write them with `/engram-adr`.

Former section names (cited elsewhere): Screen-check conditions = 「화면 확인 조건」, Decision record = 「결정 기록」 (cited by the shared skill flow as the review binding's 「결정 기록」).
