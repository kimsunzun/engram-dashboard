# ADR-0529: No keybindings file watcher, a hand edit applies at the next app start or when the next app write finds it by its byte check

- Status: Accepted (2026-12-20, basis: user decision in conversation, recorded as S68 TRD §12 A4; write path TRD §6)
- Related: ADR-0505 (decision 11, narrowed here) · ADR-0528 (the shell stores the file) · `docs/process/S68-keybindings/trd.md` §6, §12 A4 · `docs/research/keybinding-system-conventions-2026-12-13.md` D12 · Amends ADR-0505 (decision 11 tells every window when it changes)

## Context
ADR-0505 decision 11 has the shell tell every window when the keybindings file changes. The research and TRD v5 recommended watching the file so a hand edit applies at once, as VS Code, Claude Code and t3code do. The user rejected watching: 「아니 음.. 외부에서 바꾼건 어쩔 수 없지. 이걸 왜 감시해? LLM이 바꾸거나 사람이 옵션에서 바꾸거나하는것만 갱신을 시켜야지.」

## Decision
1. **No file watcher and no re-read on window focus.** Only the app's own writes update the keymap live and are broadcast: today `keybindings.set` and `keybindings.reset`, later the options screen.
2. **A hand edit made outside the app applies at the next app start.** `keybindings_get` answers the state the shell loaded or last wrote and does not re-read the file, so a window opened later gets the same rows as the others.
3. **Before then, the next app write finds a hand edit by its byte check.** Under its IO lock the shell compares the file's bytes with the bytes it last read or wrote; on a difference it reloads, bumps `rev`, broadcasts `keybindings:changed` to every window and answers `Stale`, and the frontend recomputes the same intent on top of the new rows, never overwriting the edit. This holds also for a request that ends as a confirmation or a conflict and writes nothing. The bytes are read again right before the rename.

What this changes in ADR-0505 decision 11: "tells every window when it changes" now means after each own write and after each reload a write's byte check triggers, not on a hand edit by itself. The rest of decision 11 (keys caught and resolved in each window's frontend, the shell reads and writes the file, the daemon knows nothing about keys) stands.

## Rejected alternatives
- **A file watcher (`notify` crate), as VS Code, Claude Code and t3code `fs.watch` do** — the research recommendation; this decision differs from it. Grounds: review. weak — rejected directly by the user (quote in Context).
- **Re-read the file on window focus** — no peer does this, and it would update on a change the user did not make through the app. Grounds: review. weak — falls under the user's rule that only LLM and options-screen changes update (quote in Context).

## Rationale
- The user's condition 「외부에서 바꾼건 어쩔 수 없지」 (what is changed outside cannot be helped): a hand edit is accepted as applying late.
- The byte check keeps the user's hand edit from being overwritten by the next app write without any watcher; check-then-write is how VS Code detects a file changed on disk before a save (`FILE_MODIFIED_SINCE`).
- No crate is added.

## Consequences / invariants
- A hand edit does not show until the next app start or the next `set`/`reset` request; documentation and `list` answers must not promise live hand edits.
- Every app write goes through the byte check and the second byte read before the rename; removing either lets an app write overwrite a hand edit.
- `keybindings_get` must not re-read the file, or windows could hold different rows.
- Accepted risk (TRD B15, §13): an editor save landing between the shell's final byte read and its rename can be lost; the IO lock cannot bind an editor.
