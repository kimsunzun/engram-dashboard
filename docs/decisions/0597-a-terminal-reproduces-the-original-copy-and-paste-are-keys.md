# ADR-0597: A terminal reproduces the original: copy and paste are keys only, and its menu holds only what Engram adds

- Status: Accepted (2026-12-31, basis: user decisions quoted below) · partly replaced by ADR-0603 (decision 5)
- Related: Amends ADR-0584 (decision 7 and the entries of the menu: copy and paste are keys only) · ADR-0055 (LLM control; the exception of ADR-0584 decision 5 stays) · ui-rules R51 · `docs/research/terminal-copy-paste-2026-12-29.md` · Amends ADR-0505 (decision 6: a paste key of a terminal runs also while a syllable is composed) · Amended by ADR-0603 (decision 5)

## Context
ADR-0584 gave a terminal slot's menu Copy and Paste, as VS Code's terminal has. The user, looking at it: 「우클릭 팝업 메뉴는 원래 없잖아」, and said what a terminal is for here: 「터미널은 기능을 좋게하고자 하는게 아니라 그냥 터미널 쓰고싶은 사람 쓰라고 하는거라서 재현이 중요함. 편의는 json에 다 때려박으면 되고.」

## Decision
1. **A terminal slot is there for those who want a terminal: it reproduces the original, and conveniences go into the chat.** The original on Windows is Windows Terminal. This settles open questions about terminals from now on.
2. **Copy and Paste leave the slot's menu.** A right press still opens Engram's menu, with Engram's own entries only: 「engram 필수기능만 넣으면 될것같은데.」, 「ㅇㅇ 그럼 우클릭은 지금처럼 engram 메뉴로 유지」.
3. **Copy and paste are keys only**; the keys of ADR-0584 and its rules for a pasted text stay.
4. What only the menu needed goes: the clipboard plugin and its capability. The page then has no way to read the clipboard but a paste the person makes.
5. **A paste key pressed while a syllable is still composed is run**: the syllable goes in once, then the text, as a real terminal has it. It is the one exception to ADR-0505 decision 6; a key the IME takes itself stays the IME's. A command asks for it with `whileComposing`. (Claude)

## Rejected alternatives
- **Keep the two entries** (VS Code's terminal has them) — rejected directly by the user (decision 2).
- **A right press copies or pastes at once, without a menu** (Windows Terminal) — the menu holds what Engram needs in every slot; the user chose to keep it.
- **Drop the question before several lines are pasted** — Windows Terminal has it as well.
- **Wait for the end of the composition with a time** — measured in headless Edge: the order of the events is enough, and the end of the composition is an event. Grounds: measured.

## Rationale
- Windows Terminal has no menu on a right press by default; it copies or pastes (`docs/research/terminal-copy-paste-2026-12-29.md`).

## Consequences / invariants
- A phone has no keys for it: by finger nothing is copied from or pasted into a terminal through the app. The chat is the way there.
- A new convenience for terminals needs the original to have it; otherwise it is proposed for the chat.
- The invariants of ADR-0584 on the one paste rule stay; the one on the version of `tauri-plugin-clipboard-manager` goes with the package.
