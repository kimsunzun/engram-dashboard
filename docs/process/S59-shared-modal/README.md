# S59 — Shared modal

One modal component for the frontend: focus handling, Esc, backdrop and the window top layer in one place, with an optional input guard (buttons, close and Esc ignored for 1 s after the modal appears or comes to the front). Popups the user did not open turn the guard on. Built on master so every branch can use it; the S37 approval popup and PC dialogs move to it after S37 takes master.

- Canonical ADR: ADR-0484.
- Tracking: none.
- TRD files: `trd.md` — Implemented 2026-12-10.
