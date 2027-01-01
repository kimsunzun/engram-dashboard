# ADR-0573: The PC connection page says how to connect, each field with a label and a help line; Korean leaves out 이 PC

- Status: Accepted (2026-12-29, basis: user decisions 2026-12-29 on a drawing of the whole page and a table of its texts; the English lines are Claude's, after named apps) · partly replaced by ADR-0606 (the help line under a field)
- Related: Amends ADR-0548 (decision 6 what the master switch's description says) · ADR-0549 (the approval question) · ADR-0509 (Korean particles) · ADR-0372 (English source, Korean translation) · `docs/process/S92-stop-asks/ui-feedback-2026-12-29.md` (items 2 - 9) · `docs/process/S92-stop-asks/pc-connection-wording.html` · `docs/conventions/ui-rules.md` R34, R47, R48 · `docs/conventions/ui-conventions.md` C55, C56 · Amended by ADR-0606 (the help line under a field)

## Context
The user read the PC connection page and could not tell what to type where. The server address fields had no name, "the router must open the port" did not say what to do, and the master switch read as if it worked on the local network only (「저렇게 써놓으면 로컬 네트워크 전용 온오프로 보일것같은데?」). The Korean "이 PC" read as translated word for word (「이 피씨는 뭔가 미국 직번역 느낌인데?」).

## Decision
1. **The master switch's description names both ways, local network and internet,** and points to Connection methods. What becomes visible on the local network is said in the row of that method and in the approval question. The switch for phones keeps its line about it (Claude).
2. **Every address and port field on the page has a visible label and a help line:** for a server, what an empty field means and what to type; for the port, where the other PC types it. The port in the example is the one in effect.
3. **The router setting is called by its technical name, port forwarding (UDP)** (user, 「어 전문용어로해.」).
4. **The address lookup server stays in view, not under "Advanced"** (user, 「구지 고급까지 할 필요는 없을듯.」). Its text says to leave it off normally.
5. **"Same network" is called "Local network"** in both languages, in the app, the approval questions, the command answers and the agent help.
6. **Korean: a label says "현재 PC"; a sentence leaves it out where it reads without it,** and says "현재 PC" where the PC must be told from another one. English keeps "This PC".
7. **An agent's request to rename a PC names that PC in its title,** and says which mail address stops working.
8. **The confirm button of "make a new key" is not red** (ui-rules R34).

## Rejected alternatives
- **Keep "이 PC"** - Claude's first recommendation, withdrawn after counting the Korean files of four apps. Rejected directly by the user.
- **"이 컴퓨터"** - Claude's second recommendation. Rejected directly by the user (「아냐 그냥 PC라고 그냥 냅둬. 현재 PC?」).
- **Fold the address lookup server under "Advanced"** - one item alone does not make a group. Rejected directly by the user.
- **Drop the quotes around the names in a rename's change line, as drawn** - a PC name may hold a quote mark or an arrow, and unquoted it could imitate the line. Grounds: code (`trusted.rs` `check_name`).

## Rationale
- "Local network": Moonlight ("Automatically find PCs on the local network"), Chrome, Plex, Syncthing. "Leave empty to ...": Sunshine, RustDesk, Syncthing. "Port forwarding": qBittorrent, Sunshine, Syncthing. Sources: ui-conventions C55, C56.

## Consequences / invariants
- The identifiers do not change: `lan` in commands, flags and files.
- A new Korean text follows decision 6 (ui-rules R48).
- ADR-0548 decision 5 stands: turning the master switch on turns Local network on.
