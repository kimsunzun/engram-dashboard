# ADR-0530: Open non-modal popups register while open and close on Esc through a default global row that runs popup.close

- Status: Accepted (2026-12-20, basis: main's decision under the user's criterion, recorded as S68 TRD §12 A5, C26, C28 at c5889b39; popup research Convergence 1 and 2, Fit (i)) · partly replaced by ADR-0533 (decision 4 menus do not register) · partly replaced by ADR-0566 (decision 1 a dialog over a popup does not close it)
- Related: ADR-0505 (one keymap; resolution from the deepest focused area) · ADR-0526 (area names, `popup`) · ADR-0531 (the picker becomes a modal) · ADR-0237 (chat Esc interrupt and the overlay marker) · `docs/reference/architecture.md` (non-modal popups) · `docs/process/S68-keybindings/trd.md` §4-5 "Open non-modal popups", §9, §12 A5, C26, C28 · `docs/research/popup-escape-conventions-2026-12-20.md` · Amended by ADR-0533 (decision 4 menus do not register) · Amends ADR-0237 (Esc with a right-click menu open = nothing happens) · Amended by ADR-0566 (decision 1 a dialog over a popup does not close it)

## Context
Under ADR-0505 every key resolves through the chain of its own target. A non-modal popup can stay open while focus is outside it — the usage details popup leaves focus on its summary row (its owner) after the ⟳ button, and focus can fall to the body — so a popup-area Esc row does not reach it then. TRD v5 answered with a redirect: popups registered with an owner and a scope, and keys landing outside an open popup were sent to the latest one. Review raised defects in it in three rounds (M1, N1/N5); in v5 a user row `popup: enter → popup.choose`, redirected from the chat, found no handler on the picker and let Enter type a newline. The user's criterion for questions like this: 「관례를 좀 제발 봐봐 이런건 단축키 우리가 창의적으로 새로 창조하는거야? 관례가 있는데」. Main settled it by convention research, not as a user option.

## Decision
1. **A non-modal popup registers while open — its element and a close handler — only if** it opens with focus on itself or its owner, closes as soon as focus moves to any element outside it and its owner, and its owner holds no terminal and no text input. So while a registered popup is open, the key target is inside it, on its owner or on the body — never a terminal and never a text input outside the popup. The most recently registered popup is the topmost. It unregisters when it closes and in its mount effect's cleanup. No owner, no scope, no redirect. Today only the usage popup registers.
2. **A default `global` row `escape` / `shift+escape` → `popup.close`.** `popup.close` acts on the popup that holds the key target, else on the topmost registered one; its `when` holds only when it finds one of the two, so the row is inert while no popup is open.
3. **Deeper Esc rows win first.** Because `global` is outermost, the `popup` row (focus inside a popup or menu) and `rename.cancel` run before it, so the popup closes after inner Esc consumers. A user's later `global` Esc row is tried first (latest first): while its command's `when` holds it runs instead, and `set` names `popup.close` in `shadows`; while its `when` is false it is skipped and `popup.close` still applies; a user unbind of Esc in `global` stops both.
4. **Menus that take focus do not register.** The slot right-click menu and the tree row menu take focus on open and close when it leaves, so while they are open focus is inside them and their own `popup` row closes them.
5. The usage popup's close handler keeps today's focus behaviour: no focus move for a key target inside its summary row, focus back to the summary button otherwise.

## Rejected alternatives
- **(a) The v5 redirect — keys landing outside an open popup redirected to it** (popup registration with owner and scope, the redirect reason in the key context) — review found defects in it in three rounds, including Enter typing a newline in the chat when a redirected user row found no handler. Grounds: review.
- **(b) A layer-level document Esc listener outside the keymap (Radix `DismissableLayer`, HTML close watchers, t3code and paseo overlays)** — confirmed as a convention, but it bypasses the one keymap of ADR-0505 (new UI adds shortcuts only as keymap rows) and needs an ordering rule against keymap rows (popup research Fit (ii)). Grounds: review, code.
- **(c) Keep focus inside the popup only, so its own area resolves Esc (Zed popovers, APG menu)** — does not cover the owner-row exemption, which by design lets focus sit on the summary row, nor focus that fell to the body (popup research Fit (iii) and its caveat). Grounds: review.

## Rationale
- Popup research Convergence 1: Esc closing a visible non-modal popup is not tied to focus inside it in HTML close watchers (topmost first, no focus test), Radix (document capture for the highest layer) and VS Code (toasts bound on `NotificationsToastsVisibleContext`, weighted "lower when not focused").
- Convergence 2: the topmost popup gets Esc before global handling.
- Fit (i): a keymap row with a "popup open" condition, below focused-area rows, is the closest convention that keeps one keymap; the app's rows already carry `when`. The research names the command `usagePopup.close`; the existing `popup.close` covers it.
- Convergence 4: popups tied to focus (APG menu, Zed) move focus in on open and back on close, which is what the two menus do (C28).

## Consequences / invariants
- A popup that does not meet all three registration conditions must not register; otherwise the `global` Esc row could fire with a terminal or a text input as the target.
- A registered popup must unregister in its mount effect's cleanup, or a closed slot leaves a stale topmost popup and the row stays live.
- A popup that can stay open with focus outside it carries the overlay marker (the `popup` area) and registers; its own document keydown listener goes.
- Nothing redirects keys to a popup; every key resolves through its own target's chain.
