# User feedback 2026-12-29 - tab row, Korean wording, reference graph (apply in one batch)

Collected while the user looked at the S79 report. Built 2026-12-29 (ADR-0572, ADR-0573). User: "ㅇㅇ 한꺼번에 반영하면 됨.", then "아 아직 덜 얘기함. 다 안끝났어." - start only when they say they are done. They want to test after the whole batch is in.
Pictures, in this folder (how each was chosen = `README.md` 「How it was decided」): `tab-height-vs-chrome.html` ("세부를 맞춘 것") · `pc-connection-wording.html` (the whole page, popups, table of 40 texts: its "후" column is the wording to build) · `graph-dimming.html` and `graph-nodes.html` ("살짝 옅게", 30%).

## Decided by the user
1. **Tab row like Chrome's** ("ㅇㅇ 세부를 맞춘걸로 하고"): visible tab 34 px, 6 px above it, row 40 px, maximized too; 12 px at the left of the first tab with the left flare; x glyph 13 px, stroke 3 (lucide units), right padding 5 with the 22 px circle, so the glyph ends 12 px from the tab's edge; + circle 28 px, icon 16 px; separator 1 x 16 px, #4e4e4e in dark. Colours stay, tab width stays 160, no icon.
   Basis: Chromium `layout_constants.cc`, `tab_style.cc`, `tab.cc`, a capture of Chrome 157. Separator values for light and e-ink are not chosen. Amends ADR-0298 decisions 3 and 5 and the sizes in TRD S26.
2. **"이 PC" goes** ("뭔가 미국 직번역 느낌", "그냥 PC라고 그냥 냅둬. 현재 PC?"): label "현재 PC"; left out of a sentence that reads without it; "현재 PC" where it must be told from another PC. Korean only. 26 texts in `src/i18n/ko.ts`, 13 lines in `crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs` (not drafted yet) and their tests.
3. **`settings.languageLine`** ("근데 여기도 이 언어라고 했네"): proposed "화면에 표시되는 언어입니다".
4. **Server address field explained**, Relay server and Address lookup server ("한번 둘다 바꿔봐"): label, placeholder, help line. New texts need English too.
5. **Master switch line** names both ways ("로컬 네트워크 전용 온오프로 보일것같은데?" - "ㅇ 갱신해봐."). It drops the exposure line that ADR-0548 decision 5 put there; the Local network row still says it.
6. **External direct connection**: "포트 포워딩(UDP)" ("어 전문용어로해"), "내 포트", a help line that says where the other PC types the address. The address field takes `IP:port` only (`commands.rs` parses a `SocketAddr`); the port in the example follows the setting.
7. **Address lookup server is not folded into "Advanced"** ("구지 고급까지 할 필요는 없을듯"); its text says to leave it off normally.
8. **"새 키 만들기" is not red** (R34, "삭제 제거? 그것만 빨간색"): `PcConnectionTab.tsx` and the same dialog in `PhoneConnectionTab.tsx`.
9. **Approval to rename a PC** ("ㅇㅇ 적용해봐."): the title names the PC, "에이전트@laptop" instead of "name@laptop".
10. **Reference graph** ("30프로에 살짝 옅게 하자."): `--rg-dim-opacity` 0.2 to 0.3; dark node #303030, border #525252, shadow 0 2px 5px. Basis: GitLab's 30% for faded jobs; n8n, ComfyUI and Blender node / canvas contrast 1.27 - 1.32 (ours 1.15, now 1.25). Light and e-ink node values: not chosen.
11. **Notice bands stay as they are** ("스크롤만 되면됨."): the scroll past 1/3 of the window is in the code, never checked on a screen.
12. Default UI language English: already so.

## Shown in the preview, not answered in so many words
- "같은 네트워크" becomes "로컬 네트워크" (Korean files of Chrome, LocalSend, Moonlight, VS Code).
- The note under Connection methods keeps only "변경하면 다시 연결됩니다."
- The "확인 창" group moves from Agents to General. Not in the preview; no outside basis looked up.

## Later
- A guide for the PC connection (which method when, port forwarding), and where it opens.
- Agent presets and library: the user has not looked at them yet.
