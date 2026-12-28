# How multi-agent and multi-terminal tools are used from a phone — usage patterns survey (2026-12-22)

- **Status:** survey · no decision. Feeds the mobile client topic (T-183) before its PRD. Korean briefing for the user: `.claude/explain/2026-12-22-mobile-usage.html` (local, contains third-party store screenshots — do not commit).
- **Tier:** medium, design-decision mode — **degraded: cross-family review not run** (the user declined the Codex review for the mobile research on 2026-12-13; carried over). Confidence is capped at *likely*.
- **Method:** six primary-family collectors in parallel (closest peers · other local-agent phone apps · vendor apps · terminal multiplexers · user reports · our own app) + main grounding (list at the end). Nothing was run on a real phone; screens come from official screenshots, docs and source.
- **Complements:** `mobile-client-survey-2026-12-13.md` (framework, iroh, push, pairing, distribution). This one covers situations, screens and steps, which the earlier survey had only inferred from file names.
- **Legend:** *likely* = source supports it · *uncertain* = snippet, conflicting or not re-opened · *inference* = our reading.

## Conclusion first

1. **The phone is used to find the agent that is waiting and unblock it.** Makers and users name the same jobs: answer or approve, send a follow-up, check progress, start a task. Diff review and full terminal work come up less in user reports. *likely*
2. **Desktop splits are not carried over.** Every phone screen checked shows one session at a time behind a list or switcher. Herdr adds a small map of each tab's splits. Possible exception: one iTmux marketing image with three panes. *likely* ("nobody does it" stays a hypothesis)
3. **Lists differ in whether "needs you" is lifted to the top.** Lifted: Herdr, Moshi, Orca (default), Paseo (option; default is by project). Marked in place: T3 Code, Claude app, HAPI (default). Orca and T3 Code avoid moving rows while the user looks. *likely*
4. **Three families:** remote control for chat sessions (Claude, Codex, Grok Build formerly Cursor, GitHub Mobile); nearly everything on the phone (Paseo, T3 Code, Orca, Sozoro, HAPI, Happy); the terminal itself (Herdr, Moshi, Muxly, Zedra, zellij web, Termius + tmux). *likely*
5. **Shared terminal width is the most common trap** and has no common answer (table below). *likely*
6. **For Engram the first gap is not a screen but a signal:** the daemon publishes only process life, not "working / your turn / failed / unread". Approvals are rare here because claude runs with permissions bypassed (ADR-0097) and codex chat approvals are refused automatically (T-44). *likely* (read in code, not run)

## Cases

| Product | First screen | Session screen | Splits on the phone | Approval or question | Sources |
|---|---|---|---|---|---|
| Herdr app | Inbox: Needs you / Done / Working / Idle across machines (seen) | the real terminal + key bar + compose box | one pane; swipe header; mini map of splits in Spaces (seen) | answered in the terminal's own prompt | https://herdr.dev/mobile/ · https://apps.apple.com/us/app/herdr/id6828898364 |
| Moshi | Inbox: Needs you / Working / Done / Archived + usage bars (seen) | terminal, or Chat View over the same TUI | gestures between windows and panes | card with command, Deny / Approve; needs a host hook | https://getmoshi.app/docs/hooks · https://getmoshi.app/docs/chat-view · App Store id6757859949 |
| Paseo | last workspace; drawer list by project or by status (Needs input / Ready to review / Working / Done, seen) | chat; terminal as another tab with a key pad | tabs collapse to a switcher | card at the end of the chat, Deny / Accept | https://github.com/getpaseo/paseo (README, docs/terminal-performance.md, packages/app/src/agent-stream/view.tsx) |
| T3 Code | one flat list across machines; "Approval" coloured in place (seen) | chat; terminal and diff are separate screens | list, no panes | lock screen "3 active agents · 2 need attention"; card Allow once / Allow session / Decline | https://github.com/pingdotgg/t3code (docs/user/mobile-notifications.md, apps/mobile) · App Store id6787819824 |
| Orca | Agents tab grouped by status, needs-you first (code) | terminal by default, Chat UI by choice | tab count opens a sidebar grouped by state | card Allow / Deny; push since Sep 2026 | https://orca.dev/docs/mobile · https://github.com/stablyai/orca (mobile/src/agents/agent-list-model.ts) |
| Sozoro (ex CC Pocket) | Running cards, then recent sessions; waiting cards expand in place (seen) | chat; separate mobile terminal | card list | on the list card or in the session: Reject / Approve / Always (seen) | https://github.com/K9i-0/sozoro |
| HAPI | by machine and folder; order = user's last input | chat; tool detail as a sheet | list | **approve, deny or reply from the notification** | https://github.com/tiann/hapi (docs/guide/native-apps.md, session-list.md) |
| Happy | team menu + chat list (seen) | chat, voice | list | push, then app; notification is tap-to-open only (issue #1908) | https://github.com/slopus/happy · App Store id6748571505 |
| Zedra | workspace cards | the real terminal | one at a time | **permission prompts bypassed by default**: "A phone is a poor place to answer approval dialogs" | https://github.com/deltaqdev/zedra (docs/MANAGED_AGENTS.md) |
| Muxly | hosts, then tmux sessions | raw terminal + snippet keys | one pane, picker with a miniature layout; full layout only on a wide iPad | bell → push → answer in the terminal | https://muxly.sh/docs/ |
| zellij web (0.45) | session switcher | raw terminal | single pane by default, "Change Pane" cards | none found | https://zellij.dev/news/nested-sessions-kitty-graphics-new-ui/ |
| Claude app | devices, pinned, recent; "Waiting for you" label (seen) | chat | list | push when an action is required, answered in the session; no push while typing at the terminal | https://code.claude.com/docs/en/remote-control.md · /mobile.md |
| Codex in ChatGPT | host chips, projects, then chats (seen) | chat with terminal output, diffs, tests | host → project → chat | push → thread → approve | https://learn.chatgpt.com/docs/remote-connections · https://openai.com/index/work-with-codex-from-anywhere/ |
| Grok Build (ex Cursor) | pinned / today / repo with status word (seen) | chat + "Review" and merge | list; up to eight agents in Live Activities | push when done or input needed | https://docs.grok.com/build/agents-window/cloud-agent/mobile · https://cursor.com/blog/ios-mobile-app |
| GitHub Mobile | Agent sessions list | chat + changes chip | list | Live Activity "Needs input"; first response wins across surfaces | https://docs.github.com/en/copilot/concepts/agents/copilot-cli/about-remote-control · github.blog 2026-07-08 |
| Warp (web link) | the one shared session | mirror of the terminal | not found | not found | https://github.com/warpdotdev/warp/issues/13474 |

Devin's phone app still shows a waitlist; Jules winds down on 2026-12-31. Omnara's current phone app could not be described.

What makers leave on the desktop: Grok Build "focuses on directing and reviewing agents. It isn't an IDE"; T3 Code does not show PR diffs on the phone; the Claude app cannot select bypass mode or run terminal-only commands. Paseo, T3 Code and Orca otherwise advertise nearly the full app.

## Shared terminal width

| Rule | Who | Effect |
|---|---|---|
| Watching never resizes | Herdr app | PC untouched; what happens while typing from the phone was not documented |
| Smallest viewer wins | T3 Code (current), zellij (with a "Fit to my screen" toggle; off = pan around the PC-sized grid) | PC narrows while the phone is attached |
| Last one to touch wins | Paseo (one owner, claimed by focus), tmux default (`window-size latest`) | PC can stay narrow until clicked (paseo #6421, open) |
| Phone takes over, PC keyboard paused | Orca | banner "Phone driving" + "Take back"; restore failures reported (#50824) |
| Unintended | Warp | the phone viewer resized the desktop session (#13474, open) |

Counterweight: PC-width text scaled down is hard to read; one Orca user switches to phone width on almost every terminal (#53173).

## What users report

Counts are distinct reports found by a few keyword searches in public issue trackers, reviews and Hacker News; many were read by title only. They are not usage shares.

| Complaint | Reports |
|---|---|
| Push missing or late | 31 |
| Connection drops, stale screen | 21 (+2 reviews) |
| Approval or question cannot be answered on the phone | 19 (+2 reviews) |
| Too many or duplicate pushes, or while at the desk | 17 |
| Terminal keys, scrolling, IME | 15 (+3 comments) |
| Cannot find or clean up sessions | 11 (+1 blog) |
| Tapping a push opens the wrong screen | 9 |
| Cannot stop or steer a running agent | 5 (+3) |
| Shared terminal width | 5 |

- Individuals mention 9, about 20 and 20–30 sessions; the typical number is unknown. "a few of them are usually sitting on a permission or a question at any given moment" (comment on slopus/happy #1908).
- Stop from the phone matters: a hung Remote Control session could only be recovered at the PC (anthropics/claude-code #47127, #51267).
- Counter view: "If the agents query is trivial enough I can respond from my phone, it was likely not needed at all." (https://news.ycombinator.com/item?id=47154657)

## What Engram has today (master f9d4eb82, read in code, not run)

| Need | Today |
|---|---|
| Several clients on one daemon | exists, but 127.0.0.1 only, one full-authority token, exact protocol version match |
| Agent list and tree | exists; status = process life only (`protocol/src/domain.rs:15`) |
| Working / your turn / failed / unread | "in a turn" and "last end failed" are tracked inside the daemon for chat mode (`agent/src/turn.rs`) but not sent; terminal mode has no signal; unread does not exist |
| Chat timeline, send prompt, interrupt, start, stop | exist over the protocol; interrupt is chat mode only (ADR-0245) |
| One agent, two views | no — an agent is chat or terminal, fixed at launch |
| Approvals | claude bypassed (ADR-0097); codex chat requests refused (T-44); codex terminal prompts invisible to the daemon; claude's question tool in chat mode unknown |
| Terminal width | smallest-viewer negotiation is built and tested, but the desktop sends `viewport_id: null` (`src/api/protocolClient.ts:906`), so the last sender wins and the PC size is not restored when a phone leaves |
| Notifications | none (no push, toast or taskbar flash found) |
| Phone access | no client-over-iroh code; the peer link carries mail only; the S37 two-PC check is "not started" |

## Proposal for the user's decision (inference)

- **Role of the phone — (recommended) a remote for checking and answering.** Basis: Claude app, Codex, Grok Build, GitHub Mobile, and the jobs users report. Alternatives: nearly everything on the phone (Paseo, T3 Code, Orca); terminal first (Herdr, Zedra, Muxly).
- **First screen** = all agents grouped by state, "your turn" first (Herdr, Moshi, Orca), rows hold still while looking (Orca, T3 Code); second tab = the existing agent tree (Moshi drawer, Herdr Spaces).
- **Splits** stay on the PC; one agent at a time with a switcher.
- **Session screen** follows the agent's mode: chat agents as chat (Paseo, T3 Code), terminal agents as terminal with a key bar and compose box (Herdr, Moshi, Paseo).
- **Width:** the phone does not resize by default (Herdr); an explicit "fit to phone" toggle (zellij) that shows on the PC (Orca's banner) and reverts on leaving.
- **Notifications:** your turn and failed; one per event; opens that agent; held back while the user is active on the PC (Paseo within 3 minutes, Claude while typing; T3 Code does the opposite).
- **Approvals:** after T-44; full command readable, buttons always visible; first answer wins (GitHub).
- **Not on the phone:** layout editing, settings, preset library, PC-link trust approval (a live client currently counts as a human).
- **Order:** (1) publish agent state from the daemon and show it in the PC tree — needs no iroh; (2) settle the width rule (T-149) — needs no iroh; (3) Android spike for build and Korean input — needs no iroh; (4) S37 two-PC check by the user; (5) client over iroh, QR pairing, per-device key and scope (T-183, T-11); (6) phone app v1; (7) notifications, terminal, approvals.

## Grounding (main session, 2026-12-22)

Re-opened and matched: Herdr "never resizes", "swipe the header" · Zedra approval-dialog sentence · Paseo size claimant, `PRESENCE_THRESHOLD_MS = 180_000`, #6421 open · T3 "sized to the smallest of them", #14463 closed, "Full access" default mode page · Orca agent list model, "default is terminal until you choose", banner and "Keep at phone size (default)" strings (Aug clone), #42627 open, #8129 closed · HAPI notification answers and list order · Sozoro push strings · Claude Remote Control push setting, open-until-answered, default 32 · Codex host switching and approvals · Grok "It isn't an IDE", eight agents · GitHub first response, "Waiting for user input" · Warp #13474 open · tmux `WINDOW_SIZE_LATEST` default · zellij toggle · Muxly one pane · Moshi hook and chat view pages. Screenshots opened by the main session: Herdr ×2, Moshi ×3, Paseo ×2, T3 ×2, Orca ×2, Sozoro, Claude, GitHub, Cursor, HAPI. Engram: bypass flag, codex refusal, null viewport, loopback bind, no `in_turn` in the protocol crate or frontend, S37 U5 status.

Not re-opened: complaint counts and quotes, Muxly and Termius details, Happy screens, Devin, vibe-kanban, VibeTunnel.

## Gaps

- No approval screen was seen on a real device; most are store mock-ups or source.
- User evidence is GitHub, Hacker News and US App Store reviews; Reddit, Discord and Google Play were not searched.
- Unknown: how claude's question tool behaves in our chat mode; the effect of a second client's resize on our desktop (read, not run).
- Orca, Paseo and T3 Code were traced in Aug–Sep 2026 clones and spot-checked upstream.
