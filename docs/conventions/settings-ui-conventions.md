# Settings UI conventions

Rules every settings tab in this app follows, so the same kind of UI question is settled without asking the user again (CLAUDE.md 「Conventions first」: when the same kind of UI question comes up a second time, write a `docs/conventions/<area>-ui-conventions.md` rule and follow it from then on).

- **Status:** decided (S37 follow-ups · 2026-12-13). First user: the PC connection tab (`src/slots/settings/pcLink/PcConnectionTab.tsx`). An "Open" item has a default in use but is not yet decided by the user — follow the default, do not treat it as settled.
- **Supporting research:** `docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md` · `docs/research/pc-link-followups-conventions-2026-12-10.md` · `docs/research/settings-mixed-apply-scope-2026-12-11.md`
- **Source confidence:** a web page read through a fetch tool that summarises is marked *(page)*; a source not re-opened in the original is marked *(likely, not re-checked)*. Unmarked repo paths and source files were read in the original.
- **This document is edited in place.** The reason a rule changed and the alternatives dropped go into an ADR or a research report.

## Rules

### 1. Instant apply is the default

A switch takes effect when clicked. A text field applies on Enter or when it loses focus, after validation; an invalid value is not applied and the error shows under the field.

Basis: NN/g "Toggle switches should take immediate effect and should not require the user to click Save or Submit" (https://www.nngroup.com/articles/toggle-switch-guidelines/ *(page)*) · KDE HIG "Use a Switch for 'instant apply' controls" (https://develop.kde.org/hig/getting_input/ *(page)*) · GNOME HIG text fields "apply any changes when Return is pressed or when the field loses focus" (https://developer.gnome.org/hig/patterns/controls/text-fields.html *(page)*). Research 2026-12-09 findings 1 and 6.

### 2. A batched card only where values must go in together

A batched card is allowed only for a group of values that must be valid together, where a half-typed value would break something, or where applying reconnects or restarts something. Network, relay, proxy and discovery settings are the reference case.

Basis: research 2026-12-09 finding 4 — Syncthing settings modal (discovery and relay checkboxes and the discovery-server field under one Save, `settingsModalView.html`), Windows 11 proxy "Edit proxy server" dialog with Save, qBittorrent proxy settings under one Apply (`optionsdialog.cpp` `enableApplyButton`).

### 3. The batched group is one bordered card with its own buttons

The batched group sits in one bordered card (a "batched card") with its own [Discard] [Save] inside the card at its bottom-right (Save primary, last). [Discard] drops the card's unsaved edits back to the last saved values and stays on the page. Never a page-wide save button on a page that also has instant controls; never one save across tabs.

Basis: Primer saving pattern "never mix save patterns in a single form" and segment-scoped save (https://primer.style/product/ui-patterns/saving/ *(page)*) · NN/g "Separate controls that produce instant results from those that require clicking a command button" (research 2026-12-09 finding 2) · research 2026-12-11 §1 (no app found with a lone page-wide Apply beside instant controls) and §3 option (c) · user decision 2026-12-12 (Option 1).

Button names [Discard] [Save]: user decision 2026-12-12 「save discard가 좀더 명확하지 않아?」 · Shopify save bar with save and discard, which stays on the page (https://shopify.dev/docs/api/app-home/apis/save-bar *(page)*; research 2026-12-11 §1, §4) · GNOME Settings 50 Network Proxy page "_Save" (https://raw.githubusercontent.com/GNOME/gnome-control-center/50.0/panels/network/cc-net-proxy-page.blp; research 2026-12-11 §1) · this app's existing label `src/i18n/en.ts` `save: 'Save'`.

### 4. Inside a batched card, on/off values are checkboxes

Inside a batched card an on/off value is a checkbox, not a switch, because it waits for Save.

Basis: KDE HIG "Switches take effect the moment they're clicked. CheckBoxes only take effect when the user clicks 'OK' or 'Apply'." (https://develop.kde.org/hig/getting_input/ *(page)*) · Microsoft Fluent toggles "Use a checkbox when the user has to perform extra steps for changes to be effective" (https://learn.microsoft.com/en-us/windows/apps/design/controls/toggles *(page)*). Research 2026-12-09 finding 1.

### 5. Save and Discard are always visible, enabled only while there is a change

[Save] and [Discard] are always visible and enabled only while the card holds a change. There is no per-field "changed" marker — an enabled Save is the only signal.

Basis: KDE System Settings `app/ModuleView.cpp` (its Apply / Reset) — `mApply->setEnabled(change)`, `mReset->setEnabled(change)` (https://invent.kde.org/plasma/systemsettings/-/raw/master/app/ModuleView.cpp; research 2026-12-10 table 1.1 · 2026-12-11 §1) · user decisions 2026-12-11 and 2026-12-12.

### 6. Waiting for the daemon: off at once, "<Verb>ing…" after 1 s, bounded by the deadline

This rule is app-wide, not only for batched cards.

- Any button whose action waits for the daemon is turned off at once (no double send). If no answer has come after about 1 s, its label changes to "<Verb>ing…" with a spinner (for Save: "Saving…"). Under 1 s nothing else changes, so a fast answer shows no flicker. In a batched card both [Save] and [Discard] are off while it waits. A second press while it waits sends nothing. Only the control's own group is held (for example a request's answer buttons together, a batched card's [Discard] [Save] together); nothing else on the page is.
- The wait is bounded by a 10 s deadline on each RPC; a control that sends several commands in a row stays locked across all of them, and a daemon `TIMEOUT` settles that RPC at once. The 10 s is a UI choice (user 2026-12-12), equal to the CLI's wait for the same daemon seat: an app command is seated by the daemon for 7 s (`command_delivery.rs` `DEFAULT_DEADLINE`), after which the daemon answers `TIMEOUT` while the command keeps running; the CLI waits 10 s = 7 s + 1 s expiry sweep + 2 s caller margin (`command_delivery.rs`, agent `types.rs` `CLI_CONTROL_READ_TIMEOUT_SECS`). A `TIMEOUT` or outcome-unknown answer counts as no answer, not as a failure.
- No answer within the deadline: show the caller's no-answer line — "Engram did not answer in time." and what may have happened (for a batched card: "The changes may have been saved.") — keep the edits, turn the buttons back on.
- A failure answer: show the error, keep the edits, turn the buttons back on.
- The no-answer and failure handling is the same for every operation, destructive ones included: the person may press again. An operation departs from it only when a repeat could cause harm that cannot be undone or open a security hole **and** no precondition on the request (an ID plus a version, as in Google AIP-135 protected delete or Kubernetes delete preconditions) can refuse a stale repeat — prefer the precondition. Record such a departure here with its reason. A repeated Remove is not one: its request names only the ID, so a stale repeat can remove an entry added again in between, but that needs a stuck daemon plus a re-add in the same window and is undone by adding the PC again (user 2026-12-16; `docs/research/unknown-outcome-retry-boundary-2026-12-16.md` — RFC 9110 §9.2.2 DELETE idempotent, Stripe, AIP-135). The PC tab's Remove follows it: after no answer its confirm keeps the line and turns [Remove] back on.
- A person's own leave of a view with a send in flight waits for it (rule 7); if it stops on an error, the tab holding that view becomes active. An outcome that arrives after the view was removed by a path other than its in-page leave controls is not shown: it is logged where the webview survives (an agent command, a tab drag to another window) and can be lost entirely on a native window close, Quit or a reload — an exception to `docs/conventions/failure-reporting-conventions.md` rule a, recorded there.
- One shared frontend piece implements this behaviour; every button that waits for the daemon uses it instead of its own busy state. Status labels that are not buttons (an agent slot's "Connecting…", chat "Interrupting…") are out of scope. Existing buttons not yet on it (`ConnectionNotice.tsx` Reconnect, `RestoreModal.tsx`) are tracked to move (user 2026-12-12: 「공용기능으로 다른곳도 쓸때 같이 쓰면 될것같은데」).

Basis: NN/g response-time limits 0.1 s / 1 s / 10 s — indicate work after 1 s; "10 seconds is about the limit for keeping the user's attention" (https://www.nngroup.com/articles/response-times-3-important-limits/ *(page, likely)*; research 2026-12-10 §5) · gRPC deadlines guide "you should always explicitly set a realistic deadline in your clients" (https://grpc.io/docs/guides/deadlines/ *(page)*; research 2026-12-10 §5) · this app already uses the "<Verb>ing…" label form: `src/i18n/en.ts` 'Interrupting…', 'Connecting…', 'Reconnecting…', 'Working…'. **The value 10 s is a project rule, not an industry number** — neither gRPC nor NN/g gives a deadline value (research 2026-12-10: "No number is given by either").

### 7. Leaving with unsaved changes asks Save / Discard / Cancel

Leaving the tab from inside the app while the card holds a change asks: [Save] [Discard] [Cancel]. Save saves and leaves, Discard drops the edits and leaves, Cancel stays. Edits already sent ("Saving…") are not asked about: the leave waits for them, showing "Saving changes…" with only [Cancel] enabled, then goes on when they succeed (or asks if edits remain) and stops with the error when one is refused or gets no answer.

Basis: KDE System Settings `ModuleView.cpp` L360-395 — "The current page has unsaved changes. Apply the changes or discard them?" with Apply / Discard / Cancel, asked on window close, module switch and page change (research 2026-12-10 table 1.1 and §1.2) · user decision 2026-12-11 「그냥 3개 다 두는방향으로 하자.」 · KDE's "Apply" is named "Save" to match the card's button (rule 3, user 2026-12-12).

### 8. Every setting row shows its description, always visible

Every setting row shows its one-line description always visible under its title. No "?" icon or tooltip for information needed to choose.

Basis: Windows Community Toolkit SettingsCard — "Windows 11 style settings experiences", with `Header` and `Description` properties (https://learn.microsoft.com/en-us/dotnet/communitytoolkit/windows/settingscontrols/settingscard *(page)*) · GNOME HIG boxed lists "Switch rows include a title, subtitle, and a switch" (https://developer.gnome.org/hig/patterns/containers/boxed-lists.html *(page)*) · NN/g tooltips "Don't use tooltips for information that is vital to task completion" (https://www.nngroup.com/articles/tooltip-guidelines/ *(page)*) · this app: `src/slots/settings/pcLink/PcConnectionTab.tsx` `MethodRow` ("its description always shown below").

### 9. Order on a page

From the top: the feature's master on/off switch; this device's own identity; items that need the person's action (requests); lists; the batched card (advanced settings) last.

Basis: Syncthing `gui/default/index.html` — "This Device" (L678-681) above "Remote Devices" (L783-784); pending-device notices with Add / Ignore near the top (L200; research 2026-12-10 §2.1). Syncthing puts pending requests even above This Device; we deliberately put identity first (user 2026-12-12). Windows 11 Settings "Bluetooth & devices" puts the on/off at the top *(likely, not re-checked)*. Syncthing keeps connection settings off the main screen, in the settings modal (`gui/default/syncthing/settings/settingsModalView.html`) — hence the batched card goes last.

### 10. Actions act at once and stay outside the batched card

Actions (Add, Edit, Ignore, Copy, Make a new key…) act at once and are never held by Save; they stay outside the batched card.

Basis: rules 1 and 3 — an action is an instant control, and instant and batched controls are kept apart (NN/g, Primer; research 2026-12-11 §3 option (a): action buttons stay instant even when a page is batched).

### 11. One dialog at a time

This rule is app-wide, not only for settings. A dialog never opens another dialog on top of itself. When a dialog needs a confirmation or more input, the dialog's own content changes to that step in place ([Cancel] goes back to the previous step), or the dialog closes and the next one opens. The PC tab follows it: each Other PCs row has [Edit] and [Remove], and [Remove] opens one confirm from the page (ADR-0518).

Basis: WinUI ContentDialog "There can only be one ContentDialog open per window at a time. Attempting to open two content dialogs will throw an exception." (https://learn.microsoft.com/en-us/windows/apps/design/controls/dialogs-and-flyouts/dialogs) · Fluent UI React v9 "Don't open nested `Dialog`s. They are an anti-pattern and should be avoided. … consider using a multi-step wizard within a single dialog, sequential dialogs, or a different UI component" (microsoft/fluentui `packages/react-components/react-dialog/stories/src/Dialog/DialogBestPractices.md`) · Bootstrap 5.3 "Nested modals aren't supported as we believe them to be poor user experiences." (https://getbootstrap.com/docs/5.3/components/modal/) · user 2026-12-17 「최대한 2단으로 안되게 하고」. Research: `docs/research/dialog-dimming-and-stacking-2026-12-17.md`.

### 12. A press outside a dialog does nothing

This rule is app-wide. A press on the dimmed area around a dialog never closes it or answers it; the dialog closes only by its own buttons (and Esc where the dialog allows it). A dialog holding typed text is not lost to a stray click. Light-dismiss popups — menus, flyouts and search-and-pick lists such as the agent monitoring picker — are not dialogs and keep closing on an outside press (Microsoft: "A flyout is a light dismiss container", learn.microsoft.com flyouts page; VS Code Quick Open `workbench.quickOpen.closeOnFocusLost` default true).

Basis: user 2026-12-17 「바깥눌러도 닫히지 않게 해」. Industry practice for this was not researched.

## Open

- **Dimming behind a dialog — `--scrim` (`src/styles/theme.css`): black 50% in dark and light, none in e-ink, where the 2px dialog border carries the edge (ADR-0546 decision 6).** Chosen by Claude, open for the user. It ends the 30% trial (user 2026-12-17 「일단 30프로로 해보고」); it was 55% before that. Every modal dims the whole window (`src/components/ui/Modal.tsx`). The title row is dimmed with the rest but stays usable: moving, minimizing, maximizing and hiding the window work (ADR-0540). The user had leaned to no dimming (「블라인드처리는 가급적 하지 않는게 좋을것같은데 윈도우에서도 블라인드는 못봐서」). Others (read in source): classic Win32 dialogs do not dim; the HTML `<dialog>` default backdrop is 10% black; Chrome's settings-page dialogs 60%; VS Code's own dialog 50% but it shows native OS dialogs by default (`window.dialogStyle` default `native`). Research: `docs/research/dialog-dimming-and-stacking-2026-12-17.md`.
- (The revert-button label was decided 2026-12-12: [Discard] beside [Save] — rule 3.)
