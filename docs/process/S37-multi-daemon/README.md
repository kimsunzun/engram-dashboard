# S37 — multi-daemon: daemon↔daemon agent mail between the user's own PCs

Engram daemons on the user's own PCs (same LAN, or home ↔ office across NAT) link to each other over iroh (QUIC, node-key identity, hole punching with relay fallback) and carry agent-to-agent mail between them. No external account and no separate install. v1 is mail only; the app controlling a remote daemon (shell → N daemons) comes later on the same link.

- Canonical ADRs: ADR-0388 – ADR-0395 (U0, written after the PRD+TRD review, before coding) — ADR-0388 iroh link · ADR-0389 node-key identity per OS account · ADR-0390 mail only and the backstop · ADR-0391 cross-PC addresses · ADR-0392 no external account, no separate install · ADR-0393 remote rows in the ledger · ADR-0394 humans approve trust changes · ADR-0395 the OS account as the local trust boundary. ADR-0399 (U2, T49): drives without file ACLs are refused. PC-link UI redo: ADR-0462 – ADR-0468, ADR-0474.
- Research: `../../research/multi-daemon-federation-direction-2026-11-11.md` · `../../research/multi-daemon-iroh-link-plan-2026-11-11.md`.
- Tracking: T-85 · T-86 (join the later shell → N daemons stage).

## Documents

- `structure.html` — how the PC link is built, one page for people (Korean, 2026-12-25).
- `settings-look-background.html` — mock of the settings page in Chrome's style and the app at three background levels (2026-12-27); #1f1f1f chosen (ui-rules R26, R27).
- `ui-all-chrome-style.html` — every settings page, dialog, menu and control in Chrome's style, the reference for ui-rules R26 – R30; 「제안」 = behaviour not decided. `approval-look.html` — the approval popup's alternatives.
- `dialog-look.html` — four dialog styles; Chrome's chosen (ui-rules R28).
- `prd.md` — draft 2, D1–D7 decided.
- `trd.md` — U0 – U4 Implemented; U5 (two-PC check) not started — home network.
- `prd-pc-link-ui.md` · `trd-pc-link-ui.md` — PC-link UI redo, the settings slot and how PCs find each other; PRD+TRD review passed 2026-12-07; U1 – U4 Implemented, U5 (agent tree grouping) waits for S25's screen stage.
- `trd-refusal-lines.md` — T-225 localized refusal lines on the PC-link surfaces (ADR-0519); Implemented.
- `prd-pc-link-followups.md` · `trd-pc-link-followups.md` — follow-ups from the batched questions of 2026-12-09 (batch Apply, knock rows only, English copy, Korean particle, races T-204 – T-207, U4 recommendations); draft 3, review round 1 answered.

## How it was decided

The pages shown on the way, oldest first (Korean). They show what was thought at that time, not how the app is now.

- **How PCs exchange mail without an account** (2026-11-11) - [multi-daemon-plan.html](multi-daemon-plan.html)
  - Problem: how can agents on the user's own PCs exchange mail without an account or an extra install?
  - Shown: a plan built on the iroh library, a table of why other candidates were not used (libp2p, Tailscale, WebRTC and more), and six points to decide, each with a recommendation.
  - Changed on the way: two of the six came out differently: agents may use the bare name across PCs instead of name@PC only (D2), and the per-pair mail limits became one high limit per PC (D5).
  - Outcome: iroh was adopted (ADR-0388) for mail only, with IDs pasted on both PCs (ADR-0390); the points are D1-D6 of the S37 PRD. Later the link was put behind a switch that is off by default (ADR-0463).
- **First sketch of the PC link screen** (2026-11-24) - [pc-link-slot-sketch.html](pc-link-slot-sketch.html)
  - Problem: the first PC list screen had been built without talking to the user (「UI 나하고 얘기도 안하고 만들어뒀다는거잖아」), so the redo started from a quick drawing: 「간단하게 토큰 많이 쓰지말고 스케치하듯 html 만들어봐」
  - Shown: one panel in four states: normal, requests waiting, first use / add a PC, settings / problems.
  - Changed on the way: the user could not find the first connection in it (「처음 연결에 대한건 어딨음?」); a separate two-PC sketch followed.
  - Outcome: not chosen as drawn; replaced by pc-link-ui-draft (2026-11-26) and then pc-link-ui. The panel itself was removed in favour of a settings tab (PC-link UI PRD, R1-R2).
- **How two daemons talk to each other** (2026-11-24) - [communication.html](communication.html)
  - Problem: explain how the daemons on two PCs talk to each other once remote mail and the app's PC list were built.
  - Shown: one structure, no alternatives: the overall picture, the path of one mail, the sync of agent lists, the approval flow, and what that session had changed.
  - Outcome: a record of the state on that day; no user reaction to it was found. What it lists is held in ADR-0411 (list sent in one piece), ADR-0413 (mail limits) and ADR-0410 (where approval questions go). Its approval rule was replaced by ADR-0468: a popup in the app while its UI is up, else the system dialog. The S37 README names structure.html (2026-12-25) as the page on how the link is built.
- **The whole PC link UI in one draft** (2026-11-26) - [pc-link-ui-draft.html](pc-link-ui-draft.html)
  - Problem: draw the whole PC-link UI at once, later parts included, so it need not be redone: 「UI는 대강 시안 만들어두자고. 안그러면 나중에 또 수정해야되잖아.」
  - Shown: four switchable views: PC-link panel, settings window, first connection, agent tree grouped by PC; parts for later carry a "later" mark. No alternatives.
  - Changed on the way: the page first opened blank because of an HTML error and was fixed. The panel and the settings window both listed and added PCs, which confused the user: 「이게 각각의 UI야 햇깔리네?」
  - Outcome: replaced by pc-link-ui (2026-11-27), which split watching and approving from changing settings.
- **The approved PC link screen** (2026-11-27, last revised 2026-12-07) - [pc-link-ui.html](pc-link-ui.html)
  - Problem: show each PC-link screen once, on one page, so the user can tell which screen does what: 「그냥 한 html에 페이지당 보여주면 되잖아.」
  - Shown: the screens one below another; in the last version the settings tab, the add-PC dialog in its states, the edit dialog, the approval popup and the agent tree with a PC filter.
  - Changed on the way: the separate PC-link panel was dropped and everything moved into the settings tab after the user asked to see it as one settings window (「이거 설정창이라고 가정하고 수정해봐. 잘 안와닿는다 흩어져있어서」); the 10-minute wait after a refusal was dropped too (ADR-0467).
  - Outcome: the PC-link UI PRD calls it the approved screen; ADR-0462 to ADR-0468. Later changes: the 5-minute window for accepting new PCs was removed (ADR-0506), and the look and saving were redone in Chrome's style (ADR-0546, ADR-0548). The tree groups by PC (ui-rules R40); the PC filter is not built.
- **How PCs find and trust each other** (2026-11-29, extended 2026-12-06) - [pc-link-network.html](pc-link-network.html)
  - Problem: the user wanted to understand the network before deciding on finding PCs in the same network: 「네트워크 구조가 어떤식인거야? 교육까지 포함해서.」
  - Shown: mainly one structure: find the address, connect, check the trust list; later also three ways to reach a PC side by side (same network, direct address, relay server) with what each makes visible outside.
  - Changed on the way: sections were added on what is published where, what happens when a stranger sends a request, and a proposed "turn on PC link" screen; invented names were replaced by what actually happens.
  - Outcome: finding PCs in the same network was taken in (「ㅇㅇ 같은망 찾기 넣어.」) and a person still approves each PC (「ㅇㅇ 사람 승인 유지해.」). The methods became separate switches, off by default (ADR-0463; publishing the address only by its own switch, ADR-0464; the PC name only in the local network, ADR-0465). Since ADR-0548 the main switch also turns "same network" on.
- **Why a new PC did not receive a request** (2026-12-06) - [first-pairing.html](first-pairing.html)
  - Problem: a newly installed PC did not receive a connection request, because the link ran only once a PC was already listed: 「버그 아냐? 0대일때하고 1대일때하고 다르다고?」
  - Shown: today's flow (IDs typed on both PCs the first time) against a one-time connection code (recommended).
  - Changed on the way: the page was drawn after an invented word for the feature had confused the user, who asked for no made-up words.
  - Outcome: neither option as such. The user wanted it to work only after being turned on (「이거 뭔가 켜야지 동작되게 하는게 맞을것 같은데.」): a main switch, off by default (ADR-0463). Pairing stayed with IDs; the code was left for a later topic.
- **How dark the app becomes behind a dialog** (2026-12-17) - [dialog-dimming.html](dialog-dimming.html)
  - Problem: how dark should the app become behind a dialog? The user did not recall seeing this in Windows and asked for an example: 「예시를 들어줘. 내가 봐야지 알것 같음.」
  - Shown: the same screen with no dimming, 30% (Windows 11 dialogs, recommended), 55% (the app then), and 55% twice when two dialogs overlap.
  - Outcome: 30% on trial: 「야 일단 30프로로 해보고」; also one dialog at a time, and a press outside does not close it (ADR-0518). The value was replaced on 2026-12-27 by 50% with the Chrome-style dialogs (ADR-0546, ui-rules R28).
- **How well-known apps group their settings** (2026-12-27) - [settings-screens-famous-apps.html](settings-screens-famous-apps.html)
  - Problem: the parts of the settings page ran together; the user asked how well-known apps do it: 「visual studio? 같은거나 다른 유명 한 것들은 어떠헥 하고 있음?」
  - Shown: real settings screens in two families: a box per group (Chrome, Edge, PowerToys) against large headings and spacing without boxes (Visual Studio, VS Code, Rider), with the app's own screen below.
  - Outcome: Chrome's way: 「내가 봐도 크롬 방식이 좋아보이네.」 Held in ui-rules R26 and ADR-0546. The comparison also showed the app's background was much darker than the others, which led to #1f1f1f (ui-rules R27).
- **What the PC dialogs say and stress** (2026-12-27) - [dialog-before-after.html](dialog-before-after.html)
  - Problem: the dialogs repeated the ID, made Close stand out more than Add, and did not say what removing a PC does.
  - Shown: two dialogs (add a PC, remove a PC), each as it was beside one new version, with Chrome, VS Code and GNOME for reference.
  - Changed on the way: the user objected to getting a single proposal: 「야 여러 대안을 줘ㅂ야되는거 아님?」
  - Outcome: replaced within minutes by a page with four styles (`dialog-look.html`), from which Chrome's was chosen: 「야 아무리 봐도 구글이 잘한다.」 Held in ui-rules R28 and ADR-0546. Showing three or four alternatives became part of the way of working in ui-rules.
