# Settings UI conventions

Rules every settings tab in this app follows, so the same kind of UI question is settled without asking the user again (CLAUDE.md 「Conventions first」: when the same kind of UI question comes up a second time, write a `docs/conventions/<area>-ui-conventions.md` rule and follow it from then on).

- **Status:** decided (S37 follow-ups · 2026-12-13; rules 2 – 5 and 7 replaced 2026-12-27 by ADR-0548, which ended the card with [Save] and [Discard] of ADR-0512; rule 5 again 2026-12-31 by ADR-0598). First user: the PC connection tab (`src/slots/settings/pcLink/PcConnectionTab.tsx`). An "Open" item has a default in use but is not yet decided by the user — follow the default, do not treat it as settled.
- **Supporting research:** `docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md` · `docs/research/pc-link-followups-conventions-2026-12-10.md` · `docs/research/settings-mixed-apply-scope-2026-12-11.md`
- **Source confidence:** a web page read through a fetch tool that summarises is marked *(page)*; a source not re-opened in the original is marked *(likely, not re-checked)*. Unmarked repo paths and source files were read in the original.
- **This document is edited in place.** The reason a rule changed and the alternatives dropped go into an ADR or a research report.

The look of a settings page (cards, rows, the tab list) is `ui-rules.md` R26 and R30 – R34; its parts are `src/components/ui/SettingsParts.tsx`.

## Rules

### 1. Instant apply is the default

A switch takes effect when clicked. A text field applies on Enter or when it loses focus, after validation; an invalid value is not applied and the error shows under the field. No settings page has a [Save] or a [Discard], a page of network settings included (`ui-rules.md` R33, ADR-0548 decision 1).

Basis: NN/g "Toggle switches should take immediate effect and should not require the user to click Save or Submit" (https://www.nngroup.com/articles/toggle-switch-guidelines/ *(page)*) · KDE HIG "Use a Switch for 'instant apply' controls" (https://develop.kde.org/hig/getting_input/ *(page)*) · GNOME HIG text fields "apply any changes when Return is pressed or when the field loses focus" (https://developer.gnome.org/hig/patterns/controls/text-fields.html *(page)*). Research 2026-12-09 findings 1 and 6. Chrome's settings pages have neither button.

### 2. Values that only work together are one control

When a switch needs a value (a connection method and its server or port), the two are one control: turning the switch on sends the field's text in the same change, so nothing starts with a stored value the screen does not show. A refusal leaves the switch off. A switch above them that would start what they describe first sends the open values, waits for them, and stays off while one is refused or unanswered; its row names the field to correct.

Basis: ADR-0548 decision 3. Before it such values sat in a card with one [Save] (ADR-0512); research 2026-12-09 finding 4 lists who does that (Syncthing, Windows 11 proxy, qBittorrent).

### 3. What a control shows

A control shows its own value while that is unsent or unanswered, else the daemon's state. A pushed state or a late read never replaces a value being typed or sent. Only a page the daemon blocks does (ADR-0586 decision 1): while its controls are off, a value typed and not on its way is dropped, a refused one too, and the control shows the daemon's state. One send per control is out at a time; a newer value waits and then goes, the ones between are dropped. The shared hook is `src/slots/settings/useSettingSend.ts` — a control that sends on its own breaks this rule.

Basis: ADR-0548 decision 2 and its invariants.

### 4. An on/off value is a switch

Never a checkbox on a settings page: a checkbox says that the value waits for another button.

Basis: KDE HIG "Switches take effect the moment they're clicked. CheckBoxes only take effect when the user clicks 'OK' or 'Apply'." (https://develop.kde.org/hig/getting_input/ *(page)*) · Microsoft Fluent toggles "Use a checkbox when the user has to perform extra steps for changes to be effective" (https://learn.microsoft.com/en-us/windows/apps/design/controls/toggles *(page)*). Research 2026-12-09 finding 1.

### 5. A failed change is said once: of a typed value at its field, of anything else in a band

- **A typed value** stays in its field after a refusal or no answer, with the error under it, whatever went wrong — it must not look saved — until a block of the page drops it (rule 3). What the value has to be stands in place of the field's help line. A method turned on together with its field counts as typed.
- **A switch, a choice from a list or [Reset]** goes back to the old value, and a band at the top of its window says why, with the name of the setting ("Language: Could not change the setting: …"). It goes by its ✕, or by itself after 15 s; the time stands still while the pointer or the focus is on the band, under an open dialog, or while the window is in the background, and then starts again in full (`ui-rules.md` R60). A second failure of the same setting takes its place, other settings stack. It goes early when the setting comes to have the value, when a newer value goes out, or when a block of the page takes over, and it stays when the page closes. A failure the leave prompt says (rule 7) gets no band.
- **What stays in the row, because it is no failed save:** a line that names another field to correct or to check first (rule 2), a value that could not be read, and "off, but not saved" of the phone switch. A failure that came by itself (the connection does not start) takes the row's second line, so the page does not move (`ui-rules.md` R56).
- After no answer the state is read again before anything is said; the band is then a warning, not an error, since the change may have been made.
- Nothing marks a value as "changed" and nothing says "saved": what the control shows is what is set.

`useSettingSend` (rule 3) does all of this; a new control only names its setting. The band is a notice only: closing it leaves the control's own record of the failure, which the switch above the methods reads (rule 2).

Basis: ADR-0598 (user 2026-12-31 「옵션에서 뭐 넣었는데 에러문구 고정박는건 아무리 생각해봐도 이상함.」; VS Code, Microsoft's "Don't use in-place errors for settings that are immediately committed", `docs/research/setting-save-failure-2026-12-31.md`) · ADR-0548 decision 2, ADR-0586 decision 4, ADR-0592; rule 6 for the words after no answer.

### 6. Waiting for the daemon: off at once, "<Verb>ing…" after 1 s, bounded by the deadline

This rule is app-wide, not only for settings.

- Any button whose action waits for the daemon is turned off at once (no double send). If no answer has come after about 1 s, its label changes to "<Verb>ing…" with a spinner (for Add: "Adding…"). Under 1 s nothing else changes, so a fast answer shows no flicker. A second press while it waits sends nothing. Only the control's own group is off (for example a request's answer buttons together); nothing else on the page is. A settings switch or field stays usable while its send is out, with a spinner beside it after the same 1 s: a newer value goes next (rule 3).
- The wait is bounded by a 10 s deadline on each RPC; a control that sends several commands in a row stays locked across all of them, and a daemon `TIMEOUT` settles that RPC at once. The 10 s is a UI choice (user 2026-12-12), equal to the CLI's wait for the same daemon seat: an app command is seated by the daemon for 7 s (`command_delivery.rs` `DEFAULT_DEADLINE`), after which the daemon answers `TIMEOUT` while the command keeps running; the CLI waits 10 s = 7 s + 1 s expiry sweep + 2 s caller margin (`command_delivery.rs`, agent `types.rs` `CLI_CONTROL_READ_TIMEOUT_SECS`). A `TIMEOUT` or outcome-unknown answer counts as no answer, not as a failure.
- No answer within the deadline: show the caller's no-answer line — "Engram did not answer in time." and what may have happened (for a connection method: "The changes may have been saved.") — keep what was typed, turn the buttons back on.
- A failure answer: show the error, keep what was typed, turn the buttons back on.
- The no-answer and failure handling is the same for every operation, destructive ones included: the person may press again. An operation departs from it only when a repeat could cause harm that cannot be undone or open a security hole **and** no precondition on the request (an ID plus a version, as in Google AIP-135 protected delete or Kubernetes delete preconditions) can refuse a stale repeat — prefer the precondition. Record such a departure here with its reason. A repeated Remove is not one: its request names only the ID, so a stale repeat can remove an entry added again in between, but that needs a stuck daemon plus a re-add in the same window and is undone by adding the PC again (user 2026-12-16; `docs/research/unknown-outcome-retry-boundary-2026-12-16.md` — RFC 9110 §9.2.2 DELETE idempotent, Stripe, AIP-135). The PC tab's Remove follows it: after no answer its confirm keeps the line and turns [Remove] back on.
- A person's own leave of a view with a send in flight waits for it (rule 7); if it stops on an error, the tab holding that view becomes active. An outcome that arrives after the view was removed by a path other than its in-page leave controls is not shown: it is logged where the webview survives (an agent command, a tab drag to another window) and can be lost entirely on a native window close, Quit or a reload — an exception to `docs/conventions/failure-reporting-conventions.md` rule a, recorded there.
- One shared frontend piece implements this behaviour; every button that waits for the daemon uses it instead of its own busy state. Status labels that are not buttons (an agent slot's "Connecting…", chat "Interrupting…") are out of scope. The library, preset and agent-slot actions not yet on it are tracked to move (T-219; user 2026-12-12: 「공용기능으로 다른곳도 쓸때 같이 쓰면 될것같은데」).

Basis: NN/g response-time limits 0.1 s / 1 s / 10 s — indicate work after 1 s; "10 seconds is about the limit for keeping the user's attention" (https://www.nngroup.com/articles/response-times-3-important-limits/ *(page, likely)*; research 2026-12-10 §5) · gRPC deadlines guide "you should always explicitly set a realistic deadline in your clients" (https://grpc.io/docs/guides/deadlines/ *(page)*; research 2026-12-10 §5) · this app already uses the "<Verb>ing…" label form: `src/i18n/en.ts` 'Interrupting…', 'Connecting…', 'Reconnecting…', 'Saving…'. **The value 10 s is a project rule, not an industry number** — neither gRPC nor NN/g gives a deadline value (research 2026-12-10: "No number is given by either").

### 7. Leaving asks only about a value that was refused or not answered

Leaving the page from inside the app sends the focused field first and waits for the open sends, showing "Saving changes…". When they land it goes on without a question. When a value was refused or not answered it asks "Leave settings?" — "Changes you made may not be saved." — with [Leave], which drops the typed value, and [Cancel], which stays. The OS close of a window, the tray, Quit, a tab drag, a reload and commands do not ask.

Basis: Chrome's words for a page with unsent input · ADR-0548 decision 4 (it replaces [Save] [Discard] [Cancel], user decision 2026-12-11 「그냥 3개 다 두는방향으로 하자.」, which had something to save).

### 8. Every setting row shows its description, always visible

Every setting row shows its one-line description always visible under its title. No "?" icon or tooltip for information needed to choose.

Basis: Windows Community Toolkit SettingsCard — "Windows 11 style settings experiences", with `Header` and `Description` properties (https://learn.microsoft.com/en-us/dotnet/communitytoolkit/windows/settingscontrols/settingscard *(page)*) · GNOME HIG boxed lists "Switch rows include a title, subtitle, and a switch" (https://developer.gnome.org/hig/patterns/containers/boxed-lists.html *(page)*) · NN/g tooltips "Don't use tooltips for information that is vital to task completion" (https://www.nngroup.com/articles/tooltip-guidelines/ *(page)*) · this app: `src/slots/settings/pcLink/PcConnectionTab.tsx` `MethodRow` ("its description always shown below").

### 9. Order on a page

From the top: the feature's master on/off switch; what needs the person's action (devices asking to connect), as a list for each kind, only while there are any — a question of the daemon is asked in a dialog, never on the page (ADR-0586 decision 2); this device's own identity; lists; how it connects (methods, servers) last.

Basis: `ui-rules.md` R31 and `ui-conventions.md` C22 — PowerToys Mouse Without Borders starts with the switch, then this device; Syncthing shows a pending device above "This Device" (`gui/default/index.html`) and keeps connection settings in a modal of their own. That these lists come and go with their entries: ADR-0592 decision 2. Until 2026-12-27 this device stood above what waits for the person (user 2026-12-12).

### 10. Actions act at once

Actions (Add, Edit, Ignore, Copy, Make a new key…) act on the press and wait for no other value on the page.

Basis: rule 1 — an action is an instant control (NN/g, Primer; research 2026-12-11 §3).

### 11. One dialog at a time

This rule is app-wide, not only for settings. A dialog never opens another dialog on top of itself. When a dialog needs a confirmation or more input, the dialog's own content changes to that step in place ([Cancel] goes back to the previous step), or the dialog closes and the next one opens. The PC tab follows it: Edit… and Remove… are items of the row's ⋮ menu (`ui-rules.md` R34), and Remove… opens one confirm from the page (ADR-0518).

Basis: WinUI ContentDialog "There can only be one ContentDialog open per window at a time. Attempting to open two content dialogs will throw an exception." (https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs) · Fluent UI React v9 "Don't open nested `Dialog`s. They are an anti-pattern and should be avoided. … consider using a multi-step wizard within a single dialog, sequential dialogs, or a different UI component" (microsoft/fluentui `packages/react-components/react-dialog/stories/src/Dialog/DialogBestPractices.md`) · Bootstrap 5.3 "Nested modals aren't supported as we believe them to be poor user experiences." (https://getbootstrap.com/docs/5.3/components/modal/) · user 2026-12-17 「최대한 2단으로 안되게 하고」. Research: `docs/research/dialog-dimming-and-stacking-2026-12-17.md`.

### 12. A press outside a dialog does nothing

This rule is app-wide. A press on the dimmed area around a dialog never closes it or answers it; the dialog closes only by its own buttons (and Esc where the dialog allows it). A dialog holding typed text is not lost to a stray click. Light-dismiss popups — menus, flyouts and search-and-pick lists such as the agent monitoring picker — are not dialogs and keep closing on an outside press (Microsoft: "A flyout is a light dismiss container", learn.microsoft.com flyouts page; VS Code Quick Open `workbench.quickOpen.closeOnFocusLost` default true).

Basis: user 2026-12-17 「바깥눌러도 닫히지 않게 해」. Industry practice for this was not researched.

## Open

- **Dimming behind a dialog — `--scrim` (`src/styles/theme.css`): black 50% in dark and light, none in e-ink, where the 2px dialog border carries the edge (ADR-0546 decision 6).** Chosen by Claude, open for the user. It ends the 30% trial (user 2026-12-17 「일단 30프로로 해보고」); it was 55% before that. Every modal dims the whole window (`src/components/ui/Modal.tsx`). The title row is dimmed with the rest but stays usable: moving, minimizing, maximizing and hiding the window work (ADR-0540). The user had leaned to no dimming (「블라인드처리는 가급적 하지 않는게 좋을것같은데 윈도우에서도 블라인드는 못봐서」). Others (read in source): classic Win32 dialogs do not dim; the HTML `<dialog>` default backdrop is 10% black; Chrome's settings-page dialogs 60%; VS Code's own dialog 50% but it shows native OS dialogs by default (`window.dialogStyle` default `native`). Research: `docs/research/dialog-dimming-and-stacking-2026-12-17.md`.
