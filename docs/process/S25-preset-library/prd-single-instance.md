# PRD — One place app-wide (single-instance open) for presets and library numbers

> **Withdrawn 2026-12-18 (ADR-0521)** — the user's restriction meant the library slot only (Library{n} opens once, already built — ADR-0428); presets are not restricted to one number: every number showing a preset edits its one shared draft (ADR-0522, which replaced ADR-0521). Kept for history; do not implement.

| Field | Value |
|---|---|
| Topic | S25 preset library — piece "single instance" (marker SINGLE) |
| Date | 2026-12-17 (revised after PRD+TRD review rounds 1–5 and main's re-brief) |
| Research | `docs/research/reopen-focus-existing-item-2026-12-17.md` (cited below as "research §C n" = its Conclusion item n) |
| Builds on | ADR-0428 (Library{n} uniqueness, `slot.openUnique`) · ADR-0493 (find-and-focus) · ADR-0299 (show without stealing focus) · ADR-0447 (show commands need a UI) |
| TRD | `trd-single-instance.md` |

## 1. What · why

Today one preset can be open in the edit areas of two library numbers at once (Library 1 and Library 2 each select it, possibly in two windows). Two editors of one preset is where the draft contract of hold 23 keeps producing edge cases (second writers, Save All with two drafts of one preset — holds 19 · 21 · 23 in `trd.md` §2-4).

The user decided (quoted exactly; settled):

- 「일단 음.. 프리셋은 창 1개로 제한하는게 좋을것 같은데. 이걸 좀 공용화로 해서 어떤건 1개이고 어떤건 푸는걸 해야될듯? 내말은 같은 프리셋 말하는거 1,2,3,4는 각각 되야지」 — one shared rule: per content kind, "the same target opens in one place app-wide" is on or off; the same preset (same path) opens in one place; Library 1–4 each stay openable (each number is already unique).
- 「포커스가 가는게 맞아 보이는데? … 알림은 아닌것같고.」 — opening something already open moves the focus to where it is open; no notice.
- 「어쨋든 공용기능이니깐 다른데도 쓸 수 있도록 공용화하고」 — a shared facility other content kinds can opt into.
- 「알아서 구현까지 진행해.」 — implementation proceeds after the PRD+TRD review without waiting.

## 2. Scope / non-goals

In scope:
- One shared shell facility: a per-kind on/off table and one lookup "where is this open" (TRD §3).
- Kinds on now: `Library{n}` by number (existing behaviour, moved onto the facility) and the library preset editor by preset path (new).
- The reveal: same window → that tab made visible and that slot focused; other window → that window restored if minimized and brought forward, activated only when our process holds the foreground (research §C1–C5).
- An explicit open redirects; a keyboard step or a range / Ctrl selection does not (R7 · R8).
- A path-only open of a preset (a link, `libraryView.reveal --path`, `libraryView.select` without kinds) ends in its editor, not its detail, whatever the list filter (R10).
- The LLM path: the existing commands keep their names; the one-call open of a preset stays `libraryView.reveal --path`; `libraryView.select` gains two optional arguments (`explicit`, `if_selection_rev`) and still only stores into a closed number; answers say where the thing was shown.

Non-goals:
- A user setting for the table (the table is code — research §Findings 1, VS Code's `Singleton` capability is per editor type in code).
- The agent preset slot `AgentPresets{agent}` — stays as today (another "Presets…" opens another slot) until the user answers §5 item 2: the recorded user decision of 2026-10-15 says a second one may open (「유저들이 알아서」, `.claude/handoff/attachments/20261012-preset-decisions.md` line 163).
- Kinds kept off: agent terminal slots (`Agent` — several views of one agent are a deliberate invariant, `layout/manager.rs` invariant 5 · ADR-0046), `AgentList`, `Usage`, `ReferenceGraph`, `Settings` (the ⚙ path already reuses one settings slot through its own code — ADR-0462).
- The launch-block window (not a slot; already at most one per agent — ADR-0460).
- The persisted edit draft (hold 23 stays the user's; this piece only narrows it — TRD §8).
- Virtual-desktop switching, moving a window to the caller's monitor, a taskbar flash, a transient highlight.

## 3. Requirements

- **R1** One shared facility in the shell decides, per content kind, whether "the same target opens in one place app-wide". The webview never decides it alone: it sends the open and follows the shell's answer.
- **R2** Identity per kind: `Library{n}` = the number; preset editor = the preset's virtual path.
- **R3** Library 1–4 stay four separate targets: each number opens once, and different numbers open side by side.
- **R4** A library number's edit area shows a preset only when the shell says that number edits it (`editing`). The shell derives it, never stores it: the number open in a window (any tab) whose selection is exactly that preset, with its kind known as preset and not marked detail-only, or which has just opened it by path and waits for its kind (a claim). The writes keep this to at most one number per preset. Only preset candidates take part: a selection whose kind is known and is not a preset is never redirected, marked or blocked.
- **R5** Opening a target that is already open shows it where it is: its tab made the visible one, its slot focused; when in another window, that window is shown if hidden, restored if minimized, kept at its position and monitor, brought forward, and activated only when our process holds the foreground (raise only otherwise). No notice, no flash (user 「알림은 아닌것같고」; research §C1–C4).
- **R6** Click and LLM / CLI take the same path (research §C5).
- **R7** An **explicit open** of a path an open number edits — a plain click on its row, Enter or a double-click on it, a preset link, an LLM / bus `libraryView.select` (with or without kinds) or `libraryView.reveal` — shows that number and leaves the asking number as it was (when the asking number is the editor itself, nothing changes and its area is shown). The check is by path; it needs no kind. `libraryView.select` into a closed number only stores the selection (marked detail-only when an open number edits it) and shows nothing; `libraryView.reveal` is the one call that opens a preset.
- **R8** Every other selection the screen sends is a **step** and never moves to another window — arrow keys, Home / End, Shift range, Ctrl-click, Ctrl+A, a right-click on an unselected row, a click on empty space, the selection of a newly made item, the re-selection after a rename, and the screen's own follow-ups (R10 · R11). A step landing on a preset another number edits keeps its kind and is marked **detail-only**: the number shows the detail, can never become its editor by itself, and keyboard focus stays in the list. Whatever reads the selection's kinds (the editor's ⇐, R24) reads them unchanged.
- **R9** A library number that comes into a window (opened, restored) whose selection is a preset another open number edits shows its detail (marked detail-only, kind kept). When the editing number lets go (closes, moves its selection, finds the file gone), nobody takes over by itself: a number on the detail becomes the editor when the user clicks the row or presses Enter (TRD fork F15). Moving a slot between windows or tabs changes nothing.
- **R10** A path-only open of a preset (kind not given — `libraryView.reveal`, or an LLM select without kinds) claims the path at once, so no other number can take it meanwhile; the library slot asks the daemon for that path's kind (unfiltered) and the editor opens. A claim never sticks: if the kind is not a preset, the path is not found or the read fails for any reason, the claim is dropped and the detail stays; opening it again explicitly claims and reads again. A list filter does not matter.
- **R11** The editor role follows the file: a rename, move or overwrite never leaves two numbers editing one path; a preset found deleted gives up its editor role. A follow-up the screen sends after waiting (kind completion, the deleted release, the rename re-selection, a new item's selection) applies only if the number's selection revision is still the one it was computed from; otherwise it is dropped.
- **R12** Every write entrance keeps the rule: a direct placement (`layout.setSlotContent`) of an on-kind slot target held elsewhere is refused with `CONFLICT` naming the holder and the command that shows it (as `Library{n}` today); restore keeps one holder; a pop-out move never leaves two holders.
- **R13** A new slot kind takes a row in the table when it is added (the compiler asks for it).
- **R14** *(결정 대기 — TRD fork F1)* After a reveal, keyboard focus moves into the revealed content (the preset editor).
- **R15** LLM answers carry where the target was shown (number · window · slot) so no follow-up query is needed (`llm-command-conventions.md` §1-4).

## 4. Acceptance criteria

- **AC1** Library 1 edits preset `team/p.yaml` on a hidden tab of main; in Library 2 (visible tab) a click on `team/p.yaml` makes Library 1's tab visible and focuses its slot (ring); Library 2's selection and edit area are unchanged; no notice appears.
- **AC2** Library 1 edits `team/p.yaml` in a minimized pop-out; a click on it in Library 2 in main restores that pop-out at its old position, in front and active.
- **AC3** In Library 2, arrow keys moving onto `team/p.yaml` (edited by Library 1) select it and show its detail in Library 2; no window or tab changes, the list keeps keyboard focus; Enter on it then does AC1.
- **AC4** `libraryView.reveal --path team/p.yaml --number 3` while Library 1 edits it answers `number: 1`, `reused: true` and shows Library 1; Library 3 is not opened.
- **AC5** `libraryView.select --number 2 --paths team/p.yaml --kinds preset` while Library 1 edits it answers Library 2's unchanged state plus `revealed` naming Library 1's window and slot; with `--explicit false` it selects it in Library 2 with `editing: false` and reveals nothing; the same select without `--kinds` (explicit) also reveals Library 1.
- **AC6** `libraryView.reveal --path team/q.yaml` (no number, held nowhere) ends with Library n's edit area showing `team/q.yaml` — the editor, not the detail — also when Library n's list filter shows only instructions.
- **AC7** Library 1 edits `team/p.yaml`, Library 2 edits `team/q.yaml`; overwriting `q` with `p` (move or rename with overwrite) leaves exactly one number editing `team/q.yaml`.
- **AC8** Library 1 and Library 2 open side by side, each with a different preset.
- **AC8a** Library 2 shows `team/p.yaml`'s detail because Library 1 edits it; closing Library 1 leaves Library 2 on the detail; a click on `team/p.yaml` in Library 2 then opens its editor there.
- **AC11** Library 1 edits `team/p.yaml`, Library 2 has stepped onto it; in Library 1, ↓ to `team/q.yaml` then ↑ back to `team/p.yaml` leaves Library 1 the editor of `team/p.yaml`.
- **AC12** In the same setup, in Library 1 a click on `team/q.yaml` then a click on `team/p.yaml` leaves Library 1 the editor of `team/p.yaml`; no window or tab changes.
- **AC13** `libraryView.select --number 3 --paths team/p.yaml --kinds preset` with Library 3 closed and Library 1 editing it stores the selection with its kind, marked detail-only, and shows nothing; opening Library 3 shows the detail.
- **AC14** In a Library 1 preset editor, ⇐ adds a preset that is selected in Library 2 while Library 2 is on that preset's detail (detail-only).
- **AC15** With a claim on `team/p.yaml` pending in Library 3, an LLM `libraryView.select --number 2 --paths team/p.yaml --kinds instruction` is written as given and not redirected (a known non-preset kind is never touched); when the kind read fails, Library 3 stays on the detail and a click on the row opens it again.
- **AC8b** A right-click on an unselected `team/p.yaml` row in Library 2 (Library 1 edits it) selects it with its detail and opens the menu there; no window or tab changes.
- **AC9** With another app in front, an LLM `libraryView.reveal` of a preset open in a pop-out raises that pop-out without taking the foreground (manual row — QA cannot hold another app in front).
- **AC10** *(only if R14 is kept)* After AC1, typing goes to the revealed editor without a click.

## 5. Open decisions

User decisions (main's default in bold; the TRD fork list carries the same items with their group):
1. **Keyboard focus into the revealed content — default: yes** (R14). Alternative: ring only (today's behaviour) — the user must click before typing; VS Code moves keyboard focus with the revealed editor unless `preserveFocus` (research §Findings 3). Cheap to change either way.
2. **The agent preset slot: one per agent, or keep 「유저들이 알아서」 — no default applied; today's behaviour stays until answered.** The 2026-10-15 decision (memo line 163): "if one is already open it may simply open ANOTHER one (no dedupe — 「유저들이 알아서」)". The new statement 「프리셋은 창 1개로 제한하는게 좋을것 같은데」 may or may not cover it — that slot edits an agent's attached list, not a preset file. Making it one per agent: research Open point 6, VS Code `Singleton`; cost one table row plus `agentPresets.open` through `open_unique`.
3. **Hold 23 after this piece — default: key a draft by (daemon id, preset path), dropping the library number** — then one preset has one draft and one editor at a time (TRD §8). Not coded here; asked with hold 23.
4. **A step onto a preset edited elsewhere shows its detail, only an explicit open moves — default: yes** (R7 · R8; main decision, cheap to change). Alternative: every selection that lands on it moves — arrowing through a list would throw the user to another window.
5. **No hand-over without a gesture — default: yes** (R9; main decision, cheap to change). When the editing number lets go, a number on the preset's detail stays there until the user clicks or presses Enter. Alternative (the previous draft): the next number naming the preset takes over by itself — it needed ordering rules that kept producing cases.

## 6. Risks

- An explicit click on a list row can move the user to another window (by design — user 「포커스가 가는게 맞아 보이는데」); a second editor of one preset in another number is not possible.
- A path-only open claims the path and resolves the kind through one daemon read (`library.read`) after the reveal (today a revealed preset stays on its detail until it is selected — `LibrarySlot.tsx` `RightPane`). If that read fails, the preset stays on its detail as today.
- After the editing number closes, the other number stays on the preset's detail until clicked (R9) — one extra click; watch in use.
- The shell does not learn a delete; a deleted preset keeps its editor role until the holder's editor reads it gone (TRD §3-2 「Deleted」).
- Virtual desktops: a target window on another desktop is raised without switching desktops; what Windows then does is not measured (research §C6).
- A slot whose area is 0 (a window too small) is focused but stays unseen (TRD fork F9).
