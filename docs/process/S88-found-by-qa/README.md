# S88 — three defects found while S84 and S86 were checked

- In scope (user 2026-12-28 「332 333은 지금 수정 가능한거 아냐?」; T-335 is of the same kind and may be a real bug):
  1. T-332 — the DOM-drawn terminal (`src/components/slot/DomSlot.tsx`) holds back a short last block, and drops cursor-forward codes, which removes spaces
  2. T-333 — agent test `the_old_adapter_ending_as_a_restart_begins_ends_the_agent_without_a_restart` failed once at `tree_gone`
  3. T-335 — daemon test `a_bare_name_on_two_pcs_is_ambiguous_with_name_at_pc_candidates`: a peer's directory copy did not come within 30 s, once in CI
- For 2 and 3 the cause is found first (ADR-0038): no longer waits, no retries to make a test pass.

## Documents

- No TRD: bug fixes.
