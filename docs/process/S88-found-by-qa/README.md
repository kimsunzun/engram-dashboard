# S88 — three defects found while S84 and S86 were checked

- In scope (user 2026-12-28 「332 333은 지금 수정 가능한거 아냐?」; T-335 is of the same kind and may be a real bug):
  1. T-332 — the DOM-drawn terminal (`src/components/slot/DomSlot.tsx`) holds back a short last block, and drops cursor-forward codes, which removes spaces
  2. T-333 — agent test `the_old_adapter_ending_as_a_restart_begins_ends_the_agent_without_a_restart` failed once at `tree_gone`
  3. T-335 — daemon test `a_bare_name_on_two_pcs_is_ambiguous_with_name_at_pc_candidates`: a peer's directory copy did not come within 30 s, once in CI
- For 2 and 3 the cause is found first (ADR-0038): no longer waits, no retries to make a test pass.

## Result (2026-12-28)

1. A bug of the view: fixed (`src/components/slot/terminalPlainText.ts`).
2. A defect of the test: an adapter that exits by itself is reported without waiting for its tree (ADR-0199), and its console host leaves 4 – 7 ms later.
3. A defect of the test: its fake added an agent without ringing the directory bell, which the daemon always does. No path was found, by reading, on which the product loses a directory copy for good.

QA 2026-12-28 on the release build: the last short block shows (20 of 20), blanks stand as in xterm, and the covers of the terminal, DOM and chat slots (S86) are right when an agent ends, is killed, deleted or prepared and when the daemon stops. Found on the way: T-341, T-342, T-343.

## Documents

- No TRD: bug fixes.
