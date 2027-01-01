# ADR-0499: The library screen reaches its shell commands through one allowlisted invoke; library reads use TanStack Query with window-level re-fetch triggers

- Status: Accepted (2026-12-11, basis: main decisions in S25 step 13 ① — review findings; TRD §1-12 library choices re-confirmed at the client step) · partly replaced by ADR-0502 (decision 1, eleven screen names and a per-window list) · partly replaced by ADR-0591 (decision 1, light windows in the window check and agentPresets.open off the list)
- Related: ADR-0428 · ADR-0426 · ADR-0308 · ADR-0292 · ADR-0496 · ADR-0498 · Amended by ADR-0502 (decision 1, eleven screen names and a per-window list) · Amended by ADR-0591 (decision 1, light windows in the window check and agentPresets.open off the list)

## Context
S25 step 13 ① built the Library slot. Its view state (folder, history, selection, layout, the open set of detail toggles) is owned by the shell (`libraryView.*`, ADR-0428), but the webview had no way to write it: the verbs existed only on the bus, and the webview's existing path to shell commands (`forward_daemon_command` → daemon → shell table) works only while the daemon is connected. The slot also needs library reads that re-fetch on `library-changed` (ADR-0426), slot focus, window focus and reconnects, with several library slots open at once.

## Decision
1. **One generic invoke `library_screen_command {name, args}`** runs the shell table's own handler (`InboundReceiver::run_here` via `DaemonClient::run_own_command`), no second implementation. It is allowlisted to the nine names the screen sends (the six `libraryView` writes, `libraryView.open`, `libraryView.reveal`, `slot.focusLast`), checks each name's argument keys against what the screen sends, and refuses windows other than `main` and slot pop-outs (`slot-popup-*`). `#[agent_ref]` fields must already be UUIDs on this path — the daemon's name-to-id step (ADR-0308) does not run. Step 13 ④ widens the window check for the block window with only the names it needs.
2. **Library reads use `@tanstack/react-query`** (sole importer `src/slots/library/libraryQueries.tsx`; `networkMode: 'always'`, no window-focus refetch, no retry; keys under `['library', …]`, a reconnect invalidates everything). Window-wide triggers (library or agent/profile list changed, link reconnect, window focus) are held once per window; each slot adds only its own visibility and focus-entry triggers. An invalidation does not cancel a read in flight — it queues one follow-up read after it.
3. **The list draws its rows with `@tanstack/react-virtual`**; `@tanstack/react-table` is not used (the list's sort rules and the shell-owned state leave it nothing to do).

## Rejected alternatives
- Use `forward_daemon_command` for the view writes — fails while the daemon is down and adds a round trip for state the shell owns (grounds: code).
- Six separate invokes, one per verb — the same handlers behind six entry points instead of one allowlist (grounds: code). weak — not shown to the user.
- Allowlist `slot.openUnique` for "New content ▸ Library n" — its handler accepts every unique content kind, arbitrary targets and agent fields only the daemon resolves; `libraryView.open` is the library verb with the same reuse rules (grounds: review).
- Per-slot triggers with TanStack's default `cancelRefetch: true` — N library slots sent about N reads per signal and cancelled N−1; a change signal during a first read was lost (grounds: review).
- `@tanstack/react-table` for the list (TRD §1-12, memo 113) — installed, then removed unused (grounds: code).

## Rationale
Deep review (lead, risk-axis on the invoke surface, cross-family): the risk-axis reviewer showed the invoke adds no privilege — every window could already reach every shell table command through `forward_daemon_command`; the allowlist and window check narrow that. QA: full regression green except an unrelated flaky test (T-237); mutation on the window check caught; live run — the slot opens from New content, the three panes work on the real daemon, F5 refreshes without reloading the webview, `libraryView.*` over the bus moves the screen the same way.

## Consequences / invariants
- A screen action that needs a shell command adds its name to `SCREEN_COMMANDS` (`src-tauri/src/layout/library_view.rs`) with its argument keys, and to the pinned list in its test; nothing else is reachable through the invoke.
- Capabilities do not gate app commands in this app (`build.rs` has no app manifest); the invoke's own window check is the gate.
- Held for the user (T-238): the invoke still accepts argument shapes wider than the screen sends (target slot outside the calling window, `slot.focusLast` selectors other than AgentPresets + agent, `libraryView.reveal` without a number) — any of them is also reachable over the bus.
