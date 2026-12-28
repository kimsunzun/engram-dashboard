# S95 — agent-harness plugins: the user's check in the app, and the fixes

S52 (claude and codex as wasm plugins) is in master since `f581c66e`. The user now goes through it in the app, one item at a time; what fails is fixed on this branch.

- Order (user 2026-12-29):
  1. Claude Code and Codex chat answers, and Esc during an answer
  2. The conversation goes on after the app is closed and started again
  3. Terminal agents start and take input
  4. The other S52 items
  5. The S68 shortcut items
- Items to check: `docs/unverified-tests.md`, the rows marked S52 and S68. A row that passed is cleared there.
- Open problems and decisions: `docs/tracking.md` T-260 to T-268.
- Structure: `docs/process/S52-agent-harness-plugins/structure.html`.
- The user is asked before the app is built or started, and before the merge into master.
