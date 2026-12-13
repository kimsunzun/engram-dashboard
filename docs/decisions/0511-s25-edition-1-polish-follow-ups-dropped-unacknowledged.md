# ADR-0511: S25 edition-1 polish follow-ups: dropped unacknowledged notice sets report a change, per-revision popup measurement, closed-viewer refusal, queued reorder presses, button-anchored menus, agent row hover

- Status: Accepted (2026-12-14, basis: main (Claude) decisions in the S25 code review round 2, under the user's instruction to fix bugs without asking (as relayed by main; the user's words are not quoted here))
- Related: ADR-0491 · ADR-0398 (no compatibility path before a feature ships) · ADR-0302 · ADR-0173 · PRD `docs/process/S25-preset-library/prd.md` · Amends ADR-0503 (decisions 2, 3, 8 and 9 follow-ups, button menu anchors, fit padding and agent row hover)

## Context
The S25 edition-1 polish (ADR-0503) left gaps that the code review found in its second round: a launch that goes back to the set recorded as shown dropped the agent's set handed out for acknowledgement and not acknowledged yet, but answered "unchanged", so a screen still holding that set showed it later (decision 2); a launch-notice popup whose rows were replaced kept the in-view measurement taken for the rows it replaced (decision 3); a person's "Show in reference graph" whose viewer closed before it came forward was only logged (decision 8); an Alt+↑/↓ press that moves nothing in the drawn agent preset list kept the editor lines while an edit queued before it could still move the row (decision 9). Menus opened from a button flipped over the button with no room below (and the reference graph's node menu opened from the keyboard over the node), reference-graph fits had no margin, and an agent tree row's hover mixed its action failure with its working folder and mark lines.

## Decision
1. **Decision 2: `notices_changed` is also true when an activation drops the agent's set handed out for acknowledgement and not acknowledged yet**, so the window that receives the reply drops that set when it holds it unshown. Only that window: a launch from another window or over the bus can invalidate the token while a window that did not receive the reply still holds its popup. The wire shape is unchanged; protocol 13 has not shipped, so there is no version bump (ADR-0398).
2. **Decision 3: the in-view measurement belongs to the popup revision it was taken for**; a replacement is measured again before it counts as displayed.
3. **Decision 8: a screen's "Show in reference graph" rejects with `NOT_FOUND`, reason `viewer-closed`, when its `slot.focusLast` step finds the viewer gone** (failure-reporting rule a). Screens word it as `graphLinks.viewerClosed`. The LLM path is unchanged.
4. **Decision 9: an Alt+↑/↓ press that moves nothing in the drawn list keeps the editor lines only while no edit of the slot is queued**; while one is queued the press clears them at once. The press is queued either way.
5. **Menus opened from a button anchor to the button's rectangle, and the keyboard menus of a reference-graph node and of a preset editor row to the node's or row's**, like a row's keyboard menu: the library tree "More" button, the library list "Filter ▾" button, a preset row's backend tag chip, a graph node's Menu key / Shift+F10 menu, and a preset editor row's Menu key / Shift+F10 menu (it had none — the key's native contextmenu opened the menu at a point).
6. **Reference-graph fits use the padding `'12%'`** (`FIT_PADDING`), because `@xyflow/system` 1.0.1 reads a bare number as pixels and floors it.
7. **An agent tree row with a working folder (not a reserved row) has the working folder and the mark lines as its hover**; its action failure lives on the error span's own title and as the row's accessible description (`aria-describedby`). A reserved row keeps its hover order: the summary's block reasons first, then its last action error.
8. **A launch block written at the row reads "{reason} — {subject}" per reason, joined with "; "**; the accessible description joins the full block-window lines with "; ", and hovers keep one full line per reason.

## Rejected alternatives
- Decision 1: let the screen drop a waiting set when an unchanged answer comes — an activation that started nothing answers the same as an unchanged set but leaves the token valid, so the screen cannot tell the two apart (grounds: code, `AgentManager::deliver_notices`).
- Decision 2: one in-view measurement for the popup's whole life (the code before) — a replacement would count as displayed, and be acknowledged, on the strength of the rows it replaced (grounds: code).
- Decision 3: only log a viewer closed before it came forward (the code before) — the person who pressed gets no line, against failure-reporting rule a (grounds: code/spec).
- Decision 4: keep the lines for every press that moves nothing in the drawn list (the code before) — with an edit queued the drawn list may be behind the view the press's turn sees, and the clamp can still move the row (grounds: code).
- Decision 5: open a button's menu, or a graph node's keyboard menu, at a point (its left, bottom) (the code before) — a point with no room below flips to just above itself, over the button (grounds: code, `ContextMenu` placement).
- Decision 6: `FIT_PADDING = 0.12` (the code before) — floored to 0 pixels, so no margin (grounds: code, `@xyflow/system` 1.0.1 `getViewportForBounds`).
- Decision 8: subject first at the row, as the block window writes it — a narrow tree would cut the reason and keep what it is about (weak).

## Rationale
- Decisions 1 to 4 close gaps the code review found in round 2 in ADR-0503 decisions 2, 3, 8 and 9; each was a defect under the user's instruction to fix bugs without asking.
- Decision 1 keeps the wire shape and needs no protocol bump: protocol 13 is on this branch only (master has 11), and ADR-0398 gives no compatibility path before a feature ships.
- Decisions 5 to 8 fix rough spots the same review found in the polish.

## Consequences / invariants
- `notices_changed` = this launch's set differs from the one recorded as shown, or it dropped the agent's set handed out for acknowledgement and not acknowledged yet; `false` when the activation launched nothing.
- Only the window that receives the reply drops a held set on `notices_changed`; another window may still hold a popup of a set whose token that launch invalidated.
- A popup counts as displayed only on a measurement taken for its current revision.
- A person's graph open whose viewer closed before it came forward fails with a line (`viewer-closed`); the LLM path never moves the user's focus (ADR-0302).
- With an edit of the slot queued, an Alt+↑/↓ press always clears the editor lines.
- A menu opened from a button (library tree "More", library list "Filter ▾", a preset row's tag chip) or from the keyboard for a row or a graph node gets its opener's rectangle. A right-click gets the pointer's point, and so does a keyboard menu with no drawn row to attach to (its row scrolled out of the drawn window, or the library list with no focused row): the top of its list or tree.
- A non-reserved agent row's hover never carries its action failure; the error span and the accessible description do.
