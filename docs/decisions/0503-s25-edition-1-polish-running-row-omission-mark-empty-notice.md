# ADR-0503: S25 edition-1 polish: running-row omission mark, empty notice sets recorded by the daemon, notice display rule, and agent-slot data

- Status: Accepted (2026-12-12, basis: main (Claude) decisions within the user's instruction 「쭉쭉 진행하면서 물어볼거 있으면 물어봐」 (2026-12-12), closing holds of ADR-0502 (tracking T-240, T-241); decisions 1, 5 and 10 apply PRD lines the user had already decided (R6 · R37 · SD19, SD24, OD6)) · partly replaced by ADR-0534 (decisions 2, 3, 8 and 9 follow-ups, button menu anchors, fit padding and agent row hover) · partly replaced by ADR-0591 (decision 7, on a PC the graph window opens instead of the refusal)
- Related: ADR-0308 · ADR-0302 · ADR-0059 · ADR-0420 · PRD `docs/process/S25-preset-library/prd.md` R6 · R37 · SD19 · SD24 · OD6 · SD45 · `docs/reference/llm-command-conventions.md` §1 item 2 · tracking T-240 · T-241 · Amends ADR-0173 (one symbol per entry, a running codex terminal row adds the omission mark) · Amends ADR-0491 (decision 5, the daemon records a changed empty set at once) · Amends ADR-0502 (decisions 4 and 8, half in view with no modal, empty set by the daemon, agent names) · Amended by ADR-0534 (decisions 2, 3, 8 and 9 follow-ups, button menu anchors, fit padding and agent row hover) · Amended by ADR-0591 (decision 7, on a PC the graph window opens instead of the refusal)

## Context
S25 step 13 ④ (ADR-0502) built the agent preset slot, the launch-notice popup and the graph links with defaults and held several points for the user (tracking T-240) or listed them unfixed (T-241): a running codex-terminal agent shows no ⚠ although PRD R6 · SD19 say "always" (T-240 (1)); a changed empty notice set is acknowledged by the screen, and one that comes with run-notice rows waits for its popup, which the cross-family reviewer rated must (T-240 (6)); a popup under an open modal, or with a 1 px sliver in view, counts as displayed (T-240 (9), T-241 (7)); codex-terminal omission rows are matched by skill folder name (T-240 (3)); Claude-only settings on a codex agent are not dimmed for lack of daemon data (T-240 (4)); `agentTree.select` takes the id only while the LLM command rules resolve agent names (T-240 (2)); `slot.focusLast` picks by recency, so a graph link can focus a different viewer than the one the open command answered with (T-241 (8)); the agent slot's optimistic edits race one another (T-240 (10)). The user's instruction for this session is to keep going and ask where needed: 「쭉쭉 진행하면서 물어볼거 있으면 물어봐」. The decisions below close those holds as main's calls; where a PRD line the user decided already answers the point, the decision applies that line.

## Decision
1. **A running agent row shows the codex-terminal omission ⚠ beside its status glyph.** PRD R6 · R37 · SD19 say a codex-terminal agent's instructions and skills show ⚠ in the agent tree "always" (user, SD19: 「codex 터미널은 항상 보이게 하는게 맞는거잖아.」). On a running row the ⚠ is drawn next to the status glyph; warnings for skipped rows stay in the hover only on running rows. This amends ADR-0173's one-symbol-per-entry invariant for this case only.
2. **The daemon records a changed empty launch-notice set at once**, without waiting for a popup, whether or not run-notice rows (ADR-0420) come with it. The screen no longer acknowledges empty sets itself. Amends ADR-0491 decision 5 and the empty-set line of ADR-0502 decision 4.
3. **A launch-notice popup counts as displayed only when at least half of it is in view and no modal is open over it.** This tightens ADR-0502 decision 4's "first displayed" rule; the rest of that rule (visible and focused window, the timer runs only while displayed) is unchanged.
4. **Codex-terminal omission notice args carry the skill's library path**, and the screen matches rows by that path, not by folder name. Changing the args changes the notice fingerprint, so each codex-terminal agent shows its launch-notice popup once after the upgrade — accepted.
5. **`preset.get` rows say which backends a settings entry has fields for**, so a codex agent dims Claude-only settings and gives the reason in a tooltip (PRD SD24: dimmed only, no ⚠, the reason in a tooltip).
6. **Webview command declarations can mark agent arguments, so the daemon resolves agent names before the relay** (`llm-command-conventions.md` §1 item 2, ADR-0308). `agentTree.select` takes an agent name or id. In-window `__engramCmd` calls stay id-only. Amends ADR-0502 decision 8 (id only).
7. **A person's "Show in reference graph" with no empty area is refused** with `CONFLICT`, reason `no-empty-slot`, and a translated line; nothing opens and no area is split.
8. **`slot.focusLast` takes an optional exact slot**, so a graph link focuses the viewer the open command answered with rather than the most recent one.
9. **The agent preset slot's edits (attach, detach, reorder, relink, ×) are serialized** — one edit in flight per slot.
10. **The library preset edit area head gets the Graph button at its right end, before undo** (PRD OD6: a Graph button at the right end of the header). PRD SD45's head list is read as a rule about add buttons ("no head add buttons"), so it does not exclude the Graph button.

## Rejected alternatives
- Decision 1: keep the codex-terminal ⚠ in the hover only on running rows — breaks the PRD's "always" (R6 · SD19) (grounds: code/spec; the user's SD19 line quoted above).
- Decision 2: keep the screen's acknowledgement of empty sets — the gap where a set with run-notice rows waits for a popup stays; the cross-family reviewer rated it must (T-240 (6)) (grounds: review).
- Decision 4: leave the path out of the fingerprint so the upgrade shows no popup — a changed omission set would then not show again (grounds: code).
- Decision 7: split an area automatically for a person — ADR-0059 rejects an automatic split the caller did not ask for (fail with `NoEmptySlot` instead) (grounds: code/spec).

## Rationale
- Decisions 1, 5 and 10 apply PRD lines the user decided (R6 · R37 · SD19 "always"; SD24 dimmed with a tooltip; OD6 Graph button at the right end of the header); the rest are main's calls under the user's instruction above.
- Decision 2 closes the gap the cross-family reviewer rated must in step 13 ④ (T-240 (6)); ADR-0502 had held this option because it needed an ADR-0491 decision 5 amendment.
- Decisions 3, 4, 6, 8 and 9 close review patterns raised in step 13 ④ (T-240 (2), (3), (9), (10); T-241 (7), (8)).

## Consequences / invariants
- The agent tree keeps one symbol per entry except a running codex-terminal agent, which shows its status glyph plus the omission ⚠.
- Only the daemon records a changed empty notice set; the screen sends `agent.noticesShown` only for a displayed popup.
- "Displayed" for a popup = window visible and focused, at least half the popup in view, no modal open over it.
- Codex-terminal omission rows match by library path; the one-time popup per codex-terminal agent after the upgrade is expected, not a regression.
- Agent arguments in webview command declarations are resolved by the daemon (the one resolver of `llm-command-conventions.md` §1 item 2); `__engramCmd` inside a window takes ids only.
- A person's graph open never splits an area; with no empty area it answers `CONFLICT` `no-empty-slot`.
- At most one agent preset slot edit is in flight per slot.
