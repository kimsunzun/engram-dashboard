# S101 — a letter to a terminal agent that is still starting

A letter that arrives while claude's terminal still starts is written into the input box and never submitted: its Enter comes before claude reads input. The letter is to wait, as it does for a sleeping or busy agent, until the program says that it takes input.

- Branch: `v0.5.0/fix/letter-before-ready`, cut from master 0b11adc8b on 2026-12-30.
- `trd.md`: Implemented.
- Tracking: T-28. Measured: `docs/research/claude-ready-for-a-letter-2026-12-29.md`. Built on the title reader of ADR-0579.
