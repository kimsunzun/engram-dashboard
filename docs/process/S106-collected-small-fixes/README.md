# S106 — Collected small fixes, batch 1

Small fixes talked through with the user on 2027-01-02 and ordered together (「ㅇㅇ 1차 묶음 시작해」). No PRD or TRD: each has one right behaviour or follows a rule that stands.

- In it: T-376 (a link in an assistant's answer), T-367 (a preset that cannot be read), T-395 (the rest of the wrong error codes), T-397 (the settings page while the daemon is down, by ui-rules R54), T-359 (a rename whose row is out of view), T-372 (only the lines that stay after a reconnect), T-193 (the selection that blinks on a tab click: traced first, left out if the cure is not small).
- User on T-376: a click opens a tab in the default browser (「누르면 기본브라우저(크롬가정 ) 탭 하나 추가된다음에 열리는거 아냐」); it goes ahead of the later rework of the chat.
- User on T-372: the lines are cleared where the app starts over after a reconnect, nothing more elaborate (「그냥 다시 연결할때 문구 초기화면 하면 되는거 아니?」, 「구지 복잡하게 안해도됨」). "It was started again meanwhile" gets no handling of its own. The two bands that cover the top rows of the tree wait for research and mocks.
- Later batches, each talked through with the user before it starts:
  - 2, terminal: T-387, T-358, T-360, T-331. Another session works on the terminal slot (`v0.5.0/feat/terminal-slot`); ask it first what overlaps.
  - 3, daemon and settings: T-212, T-353, T-283, T-338.
- Branch: `v0.5.0/fix/collected-small-fixes`, cut from master 49523a301.
