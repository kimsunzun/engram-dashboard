# Settings UI conventions

Rules every settings tab in this app follows, so the same kind of UI question is settled without asking the user again (CLAUDE.md 「Conventions first」: when the same kind of UI question comes up a second time, write a `docs/reference/<area>-ui-conventions.md` rule and follow it from then on).

- **Status:** decided (S37 follow-ups · 2026-12-13). First user: the PC connection tab (`src/slots/settings/pcLink/PcConnectionTab.tsx`). An "Open" item has a default in use but is not yet decided by the user — follow the default, do not treat it as settled.
- **Supporting research:** `docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md` · `docs/research/pc-link-followups-conventions-2026-12-10.md` · `docs/research/settings-mixed-apply-scope-2026-12-11.md`
- **Source confidence:** a web page read through a fetch tool that summarises is marked *(page)*; a source not re-opened in the original is marked *(likely, not re-checked)*. Unmarked repo paths and source files were read in the original.
- **This document is edited in place.** The reason a rule changed and the alternatives dropped go into an ADR or a research report.

## Rules

### 1. Instant apply is the default

A switch takes effect when clicked. A text field applies on Enter or when it loses focus, after validation; an invalid value is not applied and the error shows under the field.

Basis: NN/g "Toggle switches should take immediate effect and should not require the user to click Save or Submit" (https://www.nngroup.com/articles/toggle-switch-guidelines/ *(page)*) · KDE HIG "Use a Switch for 'instant apply' controls" (https://develop.kde.org/hig/getting_input/ *(page)*) · GNOME HIG text fields "apply any changes when Return is pressed or when the field loses focus" (https://developer.gnome.org/hig/patterns/controls/text-fields.html *(page)*). Research 2026-12-09 findings 1 and 6.

### 2. A batched Apply only where values must go in together

A batched Apply is allowed only for a group of values that must be valid together, where a half-typed value would break something, or where applying reconnects or restarts something. Network, relay, proxy and discovery settings are the reference case.

Basis: research 2026-12-09 finding 4 — Syncthing settings modal (discovery and relay checkboxes and the discovery-server field under one Save, `settingsModalView.html`), Windows 11 proxy "Edit proxy server" dialog with Save, qBittorrent proxy settings under one Apply (`optionsdialog.cpp` `enableApplyButton`).

### 3. The batched group is one bordered card with its own buttons

The batched group sits in one bordered card with its own [Reset] [Apply] inside the card at its bottom-right (Apply primary, last). Never a page-wide Apply on a page that also has instant controls; never one Apply across tabs.

Basis: Primer saving pattern "never mix save patterns in a single form" and segment-scoped save (https://primer.style/product/ui-patterns/saving/ *(page)*) · NN/g "Separate controls that produce instant results from those that require clicking a command button" (research 2026-12-09 finding 2) · research 2026-12-11 §1 (no app found with a lone page-wide Apply beside instant controls) and §3 option (c) · user decision 2026-12-12 (Option 1).

### 4. Inside an Apply card, on/off values are checkboxes

Inside an Apply card an on/off value is a checkbox, not a switch, because it waits for Apply.

Basis: KDE HIG "Switches take effect the moment they're clicked. CheckBoxes only take effect when the user clicks 'OK' or 'Apply'." (https://develop.kde.org/hig/getting_input/ *(page)*) · Microsoft Fluent toggles "Use a checkbox when the user has to perform extra steps for changes to be effective" (https://learn.microsoft.com/en-us/windows/apps/design/controls/toggles *(page)*). Research 2026-12-09 finding 1.

### 5. Apply and Reset are always visible, enabled only while there is a change

[Apply] and [Reset] are always visible and enabled only while the card holds a change. There is no per-field "changed" marker — an enabled Apply is the only signal.

Basis: KDE System Settings `app/ModuleView.cpp` — `mApply->setEnabled(change)`, `mReset->setEnabled(change)` (https://invent.kde.org/plasma/systemsettings/-/raw/master/app/ModuleView.cpp; research 2026-12-10 table 1.1 · 2026-12-11 §1) · user decisions 2026-12-11 and 2026-12-12.

### 6. Waiting for the daemon: off at once, "<Verb>ing…" after 1 s, bounded by the deadline

This rule is app-wide, not only for Apply cards.

- Any button whose action waits for the daemon is turned off at once (no double send). If no answer has come after about 1 s, its label changes to "<Verb>ing…" with a spinner (for Apply: "Applying…"). Under 1 s nothing else changes, so a fast answer shows no flicker. In an Apply card both [Apply] and [Reset] are off while it waits.
- The wait is bounded by the command deadline: the UI waits 10 s = the daemon's 7 s seat + one 3 s hop margin (`docs/reference/llm-command-conventions.md` — shared 7 s / 10 s; ADR-0369 decision 2 for the 3 s margin and decision 4 for outer ≥ inner + margin; the 7 s seat and 10 s wait are named in its Consequences).
- No answer within the deadline: show "Engram did not answer in time. The changes may have been applied.", keep the edits, turn the buttons back on.
- A failure answer: show the error, keep the edits, turn the buttons back on.
- One shared frontend piece implements this behaviour; every button that waits for the daemon uses it instead of its own busy state. Status labels that are not buttons (an agent slot's "Connecting…", chat "Interrupting…") are out of scope. Existing buttons not yet on it (`ConnectionNotice.tsx` Reconnect, `RestoreModal.tsx`) are tracked to move (user 2026-12-12: 「공용기능으로 다른곳도 쓸때 같이 쓰면 될것같은데」).

Basis: NN/g response-time limits 0.1 s / 1 s / 10 s — indicate work after 1 s; "10 seconds is about the limit for keeping the user's attention" (https://www.nngroup.com/articles/response-times-3-important-limits/ *(page, likely)*; research 2026-12-10 §5) · gRPC deadlines guide "you should always explicitly set a realistic deadline in your clients" (https://grpc.io/docs/guides/deadlines/ *(page)*; research 2026-12-10 §5) · this app already uses the "<Verb>ing…" label form: `src/i18n/en.ts` 'Interrupting…', 'Connecting…', 'Reconnecting…', 'Working…'. **The value 10 s is a project rule, not an industry number** — neither gRPC nor NN/g gives a deadline value (research 2026-12-10: "No number is given by either").

### 7. Leaving with unapplied changes asks Apply / Discard / Cancel

Leaving the tab from inside the app while the card holds a change asks: [Apply] [Discard] [Cancel]. Apply applies and leaves, Discard drops the edits and leaves, Cancel stays. Edits already sent ("Applying…") are not pending and do not trigger the prompt.

Basis: KDE System Settings `ModuleView.cpp` L360-395 — "The current page has unsaved changes. Apply the changes or discard them?" with Apply / Discard / Cancel, asked on window close, module switch and page change (research 2026-12-10 table 1.1 and §1.2) · user decision 2026-12-11 「그냥 3개 다 두는방향으로 하자.」

### 8. Every setting row shows its description, always visible

Every setting row shows its one-line description always visible under its title. No "?" icon or tooltip for information needed to choose.

Basis: Windows Community Toolkit SettingsCard — "Windows 11 style settings experiences", with `Header` and `Description` properties (https://learn.microsoft.com/en-us/dotnet/communitytoolkit/windows/settingscontrols/settingscard *(page)*) · GNOME HIG boxed lists "Switch rows include a title, subtitle, and a switch" (https://developer.gnome.org/hig/patterns/containers/boxed-lists.html *(page)*) · NN/g tooltips "Don't use tooltips for information that is vital to task completion" (https://www.nngroup.com/articles/tooltip-guidelines/ *(page)*) · this app: `src/slots/settings/pcLink/PcConnectionTab.tsx` `MethodRow` ("its description always shown below").

### 9. Order on a page

From the top: the feature's master on/off switch; this device's own identity; items that need the person's action (requests); lists; the Apply card (advanced settings) last.

Basis: Syncthing `gui/default/index.html` — "This Device" (L678-681) above "Remote Devices" (L783-784); pending-device notices with Add / Ignore near the top (L200; research 2026-12-10 §2.1). Syncthing puts pending requests even above This Device; we deliberately put identity first (user 2026-12-12). Windows 11 Settings "Bluetooth & devices" puts the on/off at the top *(likely, not re-checked)*. Syncthing keeps connection settings off the main screen, in the settings modal (`gui/default/syncthing/settings/settingsModalView.html`) — hence the Apply card goes last.

### 10. Actions act at once and stay outside the Apply card

Actions (Add, Edit, Ignore, Copy, Make a new key…) act at once and are never held by Apply; they stay outside the Apply card.

Basis: rules 1 and 3 — an action is an instant control, and instant and batched controls are kept apart (NN/g, Primer; research 2026-12-11 §3 option (a): action buttons stay instant even when a page is batched).

## Open

- **Label of the revert button** — default in use: **Reset** (KDE System Settings, `KStandardGuiItem::reset()`, tooltip "Reset all current changes to previous values"; research 2026-12-11 §4). "Undo" has no app found for this meaning (research 2026-12-10 §1.2). Not yet decided by the user.
