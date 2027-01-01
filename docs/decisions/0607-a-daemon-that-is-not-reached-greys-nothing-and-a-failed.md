# ADR-0607: A daemon that is not reached greys nothing, and a failed action says one of two sentences in one shared popup

- Status: Accepted (2027-01-01, basis: user on item 13 of the S100 result page, 「관행대로하자. 비활성 저렇게 하나하나 작업하면 나중에 뭐 하나 추가될때마다 작업하잔항.」; on the failure words, 「그 오류문구 공용처리를하려면 팝업으로 처리해야되는데」, 「하나하나 문구 하지는 않았을것같은데」; on the popup, 「팝업은 왠만하면 마소나 구글 따라서 업데이트해.」)
- Related: ADR-0345, ADR-0350 (the connection band, its button in the main window only) · ADR-0491 (the launch notice) · ADR-0548 (a switch goes back, a typed text stays) · `docs/conventions/ui-rules.md` R54, R63 · `docs/conventions/failure-reporting-conventions.md` rule a · `docs/conventions/settings-ui-conventions.md` rules 5 and 6 · Amends ADR-0600 (decision 1 the page grey while the daemon is not reached, and decision 6 as far as it rests on the grey) · Amends ADR-0586 (decision 4 on where and how a refusal without a typed reason is said) · Amends ADR-0491 (decision 7 the launch notice as a part of its own)

## Context
ADR-0600 greyed the PC connection page while the daemon is not reached. No product was looked at for it, the user had not asked for it, and every new screen would need the same work. The same page had 20 sentences of its own for a press that failed or got no answer, each shown at another place.

## Decision
1. **A daemon that is not reached greys nothing and blocks no page.** The connection band at the top of every window says it, once. A press is refused where every command goes out; nothing is queued for later.
2. **What the last word of the daemon would make untrue is corrected where its data comes in**, not on a screen: no PC and no phone counts as connected meanwhile (ADR-0600 decision 2 stands).
3. **A control shows the new value at once and goes back when the command fails**; a text a person typed stays (ADR-0548 decision 2).
4. **Two sentences for the whole app**: a command that failed, and one that got no answer and may have been applied. They come from the shared waiting piece; a new control writes none.
5. **They show in one shared popup at the window's bottom right.** The daemon's English text is not in it; it is logged.
6. **A reason a person can correct stays where they correct it**: a wrong value under its field, a name that is taken, a method that has to be on. So does an outcome in which something did happen (the name was saved, the address was not). In an open dialog a failure stays in the dialog, which dims the popup's place.
7. **The popup follows VS Code's notification toasts**: 10 s for information, 12 s for a warning, 15 s for an error; held while the pointer is over it, the focus is in it or the window is not active; the newest three show, older ones come back when there is room. The same words show once (ours: a person can press again and again while the daemon is gone). The launch notice uses the same part.

## Rejected alternatives
- **The page grey while the daemon is not reached** (ADR-0600 decision 1) — no product found with it, and work for every new screen. Rejected directly by the user.
- **A dialog over everything** (Syncthing, VS Code remote) — the app stays operable without a daemon (ADR-0345).
- **The control goes back without a word, since the band is there** — the user's question; Home Assistant and Flutter's documentation both say the failure as well.
- **The failure at the control** — a place for it on every screen. Rejected directly by the user.
- **A sentence for each command** — 20 on one page. Rejected directly by the user.

## Rationale
- One notice for a lost connection, read in source 2027-01-01: VS Code `remote.ts`, Syncthing `networkErrorDialogView.html`, Home Assistant `disconnect-toast-mixin.ts` (after 1 s). web.dev "Offline UX design guidelines": a grey interface for "offline" can confuse about what still works.
- One handler and one template for a failed action: Home Assistant `connection-mixin.ts` `callService`, which shows it also while its "connection lost" notice stands; VS Code `contextMenuHandler.ts`. Back to the old value with a message: Flutter "Optimistic state".
- The popup's values: VS Code `notificationsToasts.ts`.

## Consequences / invariants
- The other states that block the PC connection page (ADR-0586 decision 1) keep their line and their grey.
- The LLM gets the refusal with its code as before; the popup is for the person only.
- The page's list of typed reasons holds only those it words (ADR-0586, the invariant on a new reason): `link_down`, `link_busy` and `list_not_writable` read as a command that failed.
- To remove what is no longer there is no failure: what the person asked for holds, so nothing is said. To ignore it is one: the daemon says the same for a request that was pushed out, and its ID is then not ignored.
- A refused [Cancel adding] says that the PC stays in the list: it is trusted until it is removed.
- Words that only the shell or the daemon has in English never reach the popup; a value the phone's shell would refuse is checked on the page first.
- `docs/conventions/failure-reporting-conventions.md` rule a changes with this.
