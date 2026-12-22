# PC connection tab follow-ups: UI conventions research

- **Date:** 2026-12-10. **Branch:** v0.5.0/feat/pc-link-followups. **Tier:** one research worker (CLAUDE.md "Conventions first"), no cross-family review.
- **Builds on:** docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md (instant switch vs Apply; not redone here).
- **Fixed by the user (TRD §7, 2026-12-09):** batch Apply (C), closing with pending changes asks to discard and applies nothing, knocks as rows only (O25 B), English copy by convention, particle by last syllable. This report researches how to build them, not whether.
- **Confidence:** certain = read in the original source in this session · likely = single source or summary-tool read · unverified = not found or not read in the original. Web pages other than raw source were read through a fetch tool that summarises; quotes from it are marked (page).
- Local Syncthing clone: I:/Engram_Workspace/opensource/syncthing at ed2e0fd4 (2026-11-09), cited as ST/.

## Summary of recommendations

| # | Element | Recommended default | Where conventions diverge |
|---|---|---|---|
| 1 | Batch Apply | Buttons Apply + Reset at the bottom of the batched section, visible but disabled until something is pending (KDE System Settings). Master switch above stays instant and sits outside the batched block. Leave/close prompt on slot close and on switching settings tabs; app quit through the window close request. Prompt = title "Pending changes" style, body "You have unsaved changes. Do you really want to discard them?", buttons [Discard] [Keep editing] (Syncthing). | Prompt buttons: KDE offers Apply / Discard / Cancel; Syncthing offers Discard / Take me back only. The user's "discard?" matches Syncthing; KDE differs (adds Apply). Button visibility: KDE always visible and disabled when clean; GNOME Settings shows Save/Cancel only while modified. Revert label: KDE "Reset", GNOME "Cancel", Windows "Cancel", none in Syncthing; current "Undo" has no support in these apps. |
| 2 | Knock rows | Row = name (if any) + ID + address + last-attempt time + [Add] [Ignore]. Pending record survives until acted on, no expiry or cap found in Syncthing. | Our "Ignore" lasts only for the window (TRD M17); in Syncthing that behaviour is the separate "Dismiss" button, and "Ignore" is permanent (persisted, reversible under "Ignored Devices"). Label and behaviour differ. |
| 3 | English copy | See table in §3.2: about 20 strings changed (several are the same rename), the rest kept. O23 and O24 wording proposed. | GNOME HIG capitalises short control labels (header capitalisation); Microsoft and the current strings use sentence case. Strings stay sentence case (Microsoft, Windows apps). |
| 4 | Korean particle | Small in-repo helper, no new dependency: syllable final consonant rule, ㄹ special case for 으로/로, digits by their Korean reading, any other last character falls back to the pair form 을(를). | Libraries disagree on non-Hangul last characters (es-hangul: no final consonant; josa: reads digits and letters). No library has the 을(를) fallback. |
| 5 | Lost reply | Client-side deadline on the request itself (gRPC deadlines; AbortSignal.timeout), dialog stays closable with [Close] throughout, on expiry a "timed out"-style message with [Try again] and [Close]. | None found; value of the deadline is unverified. |

## 1. Batch Apply for a section with method toggles and value fields

### 1.1 What the apps do

| App | Control model | Buttons | Visible when | Prompt on leaving with pending changes |
|---|---|---|---|---|
| KDE System Settings (Plasma) | Pages commit with Apply | Apply, Reset, Defaults; Reset tooltip "Reset all current changes to previous values" | Always shown; enabled only when the page changed: mApply->setEnabled(change), mReset->setEnabled(change) (app/ModuleView.cpp L186, L541-546) | Caption "Apply Settings"; text "The current page has unsaved changes.\nApply the changes or discard them?"; buttons Apply / Discard / Cancel (ModuleView.cpp L360-395). Apply saves and leaves, Discard reloads and leaves, Cancel stays. |
| KDE KCMultiDialog (kcmutils) | Same | Apply / Reset / Defaults | same | Text "The settings of the current module have changed.\nDo you want to apply the changes or discard them?", caption "Apply Settings", Apply / Discard / Cancel (src/kcmultidialog.cpp L43-50) |
| Syncthing GUI settings modal | Temporary copy committed by one Save | Save (primary), Close (settingsModalView.html L346-352) | Always | Closing the modal is intercepted when settingsModified(): heading "Pending changes", text "You have unsaved changes. Do you really want to discard them?", buttons [Discard] and [Take me back]; no Apply (ST/gui/default/syncthing/core/syncthingController.js L1790-1799, ST/gui/default/syncthing/settings/discardChangesConfirmation.html) |
| GNOME Settings, Network Proxy page | Switch row above host/port fields | Save / Cancel in the header | Only while modified (prior survey finding 3, GNOME 50 cc-net-proxy-page.blp; not rechecked here) | No prompt found (unverified) |
| Windows (Win32 UX guide, property sheets and control panels) | OK / Cancel / Apply | Apply order: OK, Cancel, Apply last | Apply "means apply the pending changes, but leave the window open"; "Don't use Apply buttons in dialog boxes that aren't property sheets or control panels."; "All commit buttons except Apply result in closing the dialog box window." (page) | Notepad-style confirmation Save / Don't Save / Cancel: "Save and Don't save work well" (mess-confirm, page) |
| JetBrains IDE settings | OK / Apply / Cancel | | | "click OK to apply the changes and close the dialog or click Apply to keep the dialog open"; "Click Cancel to discard the changes and close the dialog." No prompt documented (page, likely) |
| Browsers (beforeunload) | Page cannot offer Apply | Firefox: [Leave page] [Stay on page] | on tab close, reload, navigation | Firefox: title "Are you sure?", "This page is asking you to confirm that you want to leave — information you’ve entered may not be saved." (gecko-dev dom/locales/en-US/chrome/dom/dom.properties, OnBeforeUnload*). MDN: the dialog shows "a generic browser-specified string"; "This cannot be controlled by the webpage code." Chrome's "Leave site? Changes you made may not be saved." could not be found in Chromium's generated_resources.grd, ui_strings.grd, chromium_strings.grd: wording unverified. |
| VS Code settings | Instant | none | | "VS Code applies changes to settings directly as you change them."; per-setting "Reset Setting" via the gear (page). No Apply, no prompt. |
| macOS / Apple HIG "Settings" | | | | The HIG Settings page has no Apply/Cancel guidance (read via developer.apple.com tutorials JSON). macOS Network pane Apply/Revert and its prompt: not found, unverified. |

### 1.2 Findings and recommended defaults

1. **Apply as the batch commit, Reset to take back** — KDE System Settings is the exact precedent for "toggles and values pending, one Apply, one revert" (ModuleView.cpp). Its revert is labelled "Reset" with the tooltip above, and it is separate from "Defaults". Windows has no revert button (Cancel closes). The current label "Undo" (pcLink.undo) has no precedent in these apps; GNOME HIG uses undo for reversing a finished destructive action ("undo is typically a better option than a confirmation dialog", developer.gnome.org/hig/patterns/feedback/dialogs.html, page), a different meaning. Likely, not certain: "Reset" can read as "restore defaults" to some users; KDE avoids that by having a separate "Defaults" button.
2. **Always visible, disabled until pending (KDE) versus appear only when pending (GNOME).** Both exist. Default proposal: KDE pattern, so the layout does not jump and the person always sees where Apply is. Divergence flagged. The Win32 guide allows disabling a commit button when the reason is easy to deduce ("Disable the control when ... users can easily deduce why", page).
3. **Placement:** KDE and Windows put the buttons at the bottom of the page or dialog; GNOME puts them in the header. Default: bottom of the batched block (relay URL, port, lookup URL and method toggles), right-aligned, Apply last (Windows order). The master switch above the block stays instant and outside it — prior survey findings 1 and 2 (NN/g: switches act at once; do not mix instant and saved controls in one form; separate them).
4. **What counts as "close".**
   - KDE: all three — window close (SettingsBase::queryClose calls moduleView()->resolveChanges(), app/SettingsBase.cpp L241-244), switching to another module in the sidebar (app/SidebarMode.cpp L314), and changing the page inside ModuleView (L464).
   - Syncthing: closing the modal by any route (hide.bs.modal is intercepted).
   - Browsers: tab close, reload, navigation, window close.
   - Default for the slot: prompt when the PC connection tab or slot closes and when another settings tab is selected; app quit goes through the window close request (Tauri onCloseRequested) — KDE ties app close to the same check. The behaviour of Engram's quit path is for the TRD; no convention found about tray Quit or OS shutdown.
5. **Should the prompt offer Apply?** Conventions split. KDE: Apply / Discard / Cancel. Syncthing (and browsers): leave-or-stay, no Apply. The user's wording ("closing with pending changes asks to discard and applies nothing") equals the Syncthing/browser form. This differs from KDE's three buttons. Default: keep the user's decision, two buttons [Discard] [Keep editing] ("Take me back" in Syncthing; Apple: "Always use Cancel to title a button that cancels the alert’s action" if the dismiss button is labelled Cancel — see HIG alerts, page). Flag for the PRD: adding Apply is a one-button option with KDE precedent.
6. **Prompt wording.** Syncthing: "You have unsaved changes. Do you really want to discard them?" Our block says "applied", not "saved"; proposed: title "Discard changes?", body "Your changes to the connection methods have not been applied." Buttons [Discard] [Keep editing]. Sources for the pattern: Syncthing (above), Apple HIG alerts (title that "clearly and succinctly describes the situation"; buttons are verbs; page), KDE ("Apply Settings" caption).
7. **Escape and backdrop.** Syncthing's confirmation is closeable (Esc = stay). GNOME HIG: "Ensure that the Esc key activates the cancel button" (page). So Esc = Keep editing.

## 2. "PCs that tried to connect" rows

### 2.1 Syncthing (verified in source)

- UI: ST/gui/default/index.html L195-229, a panel per pending device (ng-repeat over pendingDevices), above the folders. Heading: identicon + "New Device" + time on the right, formatted yyyy-MM-dd HH:mm:ss (L207). Body: 'Device "{name}" ({device} at {address}) wants to connect. Add new device?' (L212-214). Buttons: [Add Device], [Ignore] (tooltip "Permanently add it to the ignore list, suppressing further notifications."), [Dismiss] (tooltip "Do not add it to the ignore list, so this notification will reappear if the device connects again.") (L219-227).
- Row data: ObservedDevice{Time, Name, Address} (internal/db/observed.go L52-56), name from the Hello message, address = remote socket address (lib/model/model.go L2271-2285). Time is the last attempt: AddOrUpdatePendingDevice overwrites the record per device ID, time truncated to the second (observed.go L64-72).
- Lifetime: persisted in the database under "device/<ID>" (observed.go L65). I found no expiry timer and no cap in lib/model, internal/db or lib/connections (grep for expire/max pending; not exhaustive, likely). Entries leave when the device is added or ignored (cleanPending, model.go L3139-3231) or dismissed (DismissPendingDevice, model.go L3265-3280, REST DELETE /cluster/pending/devices).
- Order: no sort in the GUI code; ng-repeat over the REST map (syncthingController.js L715), so no defined order (likely).
- Not window-limited: Syncthing records an unknown device on every attempt, always (OnHello), unlike our accept window.
- Ignore: appends to config remoteIgnoredDevices with the time and saves config (syncthingController.js L2165-2172; ST/lib/config/config.go L101), checked on later connects (ST/lib/connections/service.go L322). Reversible: "Ignored Devices" tab with "Unignore" (lang-en.json keys "Ignored Devices", "Unignore", "Ignored at", "You have no ignored devices.").
- Dismiss: deletes the pending record only; the notice returns on the next attempt.

### 2.2 Other apps

- KDE Connect: an unpaired device appears in the device list with "This device is not paired." and [Pair]; an incoming request shows "Pair requested" with [Accept] [Reject] (app/qml/DevicePage.qml). The pairing request times out after 30 s (core/backends/pairinghandler.h L20, pairingTimeoutMsec = 30 * 1000) and fails with "Timed out" (pairinghandler.cpp L173-178). No history list of failed attempts found.
- Warpinator and LocalSend: no list of unknown devices that tried to connect found. Warpinator lists every discovered peer; one that has not completed the handshake shows "Waiting for two-way connection" or "Unable to connect" (src/ui.py, src/remote.py strings). LocalSend has no pairing; it lists discovered devices (README). Looked: sources and README only.

### 2.3 Implications

- Defaults from Syncthing: show name, ID, address, last-attempt time; keep the record until acted on; no popup. Whether our rows show an address depends on what the daemon sees (TRD §8 risk 3 says the accept gate runs before any stream, so only an mDNS name or the ID end is known); not a convention matter.
- Cap and expiry: none found in Syncthing, so no convention to copy. Our own bound (e.g. the existing MAX_INCOMING = 3 admission is for cards that no longer exist under O25 B) is for the TRD. Convention unverified for a max row count.
- **Divergence to decide:** our "Ignore" = ignored for the rest of that window only (TRD M17). That is Syncthing's "Dismiss"; Syncthing's "Ignore" is permanent and listed. If the button keeps the word "Ignore", users coming from Syncthing/Apple will read it as permanent; Apple HIG gives "Ignore" as an example verb ("View All," "Reply," or "Ignore"). Options: label "Dismiss" (Syncthing meaning), or keep "Ignore" with a tooltip "Until the window closes". Not decided here.

## 3. English UI copy

Style references used (all read): Microsoft Writing Style Guide: sentence-style capitalization (learn.microsoft.com/en-us/style-guide/capitalization); "turn on, turn off" instead of enable/disable (…/a-z-word-list-term-collections/t/turn-on-turn-off); ellipses (…/punctuation/ellipses). Windows app writing style: "don't blame the user ... Your app should take responsibility instead" (learn.microsoft.com/en-us/windows/apps/design/style/writing-style). Windows dialogs: title relates to buttons (…/controls/dialogs-and-flyouts/dialogs). Apple HIG alerts: titles "clearly and succinctly describe the situation", buttons are one or two words, verbs; "Avoid explaining alert buttons". Apple HIG Writing: keep a term list for consistency. GNOME HIG writing style: ellipsis "at the end of a label if further input or confirmation is required"; "Use words ... familiar to the people who will be using your app". GNOME HIG dialogs: "Label the affirmative button with a specific imperative verb". App wording: Syncthing lang-en.json (ST/gui/default/assets/lang/lang-en.json), KDE Connect (po/en_GB/kdeconnect-app.po, app/qml/DevicePage.qml, pairinghandler.cpp), Warpinator (src/ui.py, src/remote.py), Windows Bluetooth page (support.microsoft.com, pair-a-bluetooth-device…, page).

Looked and not usable: Windows Nearby sharing page (404), Tailscale docs (only "Machines" and "Disable Key Expiry" found; no wording for add/remove). So no Tailscale or Nearby sharing source is cited. Most of the domain strings (relay, lookup, accept window, knocks) have no convention; they are marked "keep, no convention found".

### 3.1 The two named strings

**O23, descLan** (current: "Finds PCs on the same router and announces this PC’s name on the same network. No server is used.")
Proposed: "Finds PCs on the same network. This PC’s name, ID and local network addresses are announced to every device on the network. No server is used."
Sources: Syncthing "The following methods are used to discover other devices on the network and announce this device to be found by others:" and "...announce its own address to be found by others." (lang-en.json); GNOME HIG "words familiar to people". "Same router" is dropped because the announcement is on the LAN segment, not the router (reasoning, not a source). Whether "to every device on the network" is accurate is for the TRD (mDNS scope).

**O24, stateRequested** (current: "Connection requested · waiting for the other PC")
Proposed: "Waiting for the other PC to add this PC". Meaning kept (the other PC has not added this PC yet). Plain-sentence alternative: "The other PC has not added this PC yet."
Sources: Warpinator "Waiting for two-way connection" and tooltip "Waiting for %s to complete the connection." (src/ui.py, src/remote.py) — participle state with the missing party named; Syncthing hint "When adding a new device, keep in mind that this device must be added on the other side too." (lang-en.json); KDE Connect "Pair requested". Both forms satisfy the meaning; the participle form matches how row states read elsewhere ("Connected", "Disconnected").

### 3.2 All strings

keep = already conventional or no convention found, no change proposed.

| Key | Current | Proposed | Source |
|---|---|---|---|
| pcLink.switch | Connect with other PCs | keep | MS "turn on/turn off" for toggles; Windows "Turn on Bluetooth" (support page) |
| pcLink.switchLine | Exchange mail and agent lists with your other PCs | keep | no convention found |
| pcLink.requests | Requests to confirm | keep | no convention found |
| pcLink.systemQuestions | Questions about this PC | keep | no convention found |
| pcLink.add | Add | keep | Syncthing "Add Device"; row context carries the object |
| pcLink.ignore | Ignore | keep word; see §2.3 for its meaning | Syncthing "Ignore"; Apple HIG alerts example verb "Ignore" |
| pcLink.thisPc | This PC | keep | Syncthing "This Device" |
| pcLink.name | Name | keep | Syncthing "Device Name"; KDE Connect "Device name" |
| pcLink.nameHint | Shown to other PCs as “{name}” | keep | no convention found |
| pcLink.id | ID | keep | Syncthing "Device ID" |
| pcLink.otherPcs | Other PCs | keep | Syncthing "Remote Devices" |
| pcLink.allowNew | Allow new PCs | keep | no convention found |
| pcLink.receiving | Receiving connection requests from other PCs ({time}) | keep; if {time} is the time left, add "left" | no convention found |
| pcLink.stopAllowing | Stop allowing | keep | no convention found |
| pcLink.addPc | Add another PC | Add PC | Syncthing "Add Device"; Windows "Add device" (support page). Also matches peers.add after change |
| pcLink.edit | Edit | keep | Syncthing "Edit" |
| pcLink.editTitle | Edit “{name}” | keep | Syncthing "Edit Device"; GNOME dialog title relates to action |
| pcLink.noPcs | No other PC added yet. | No other PCs added yet. | KDE Connect "No devices found" (plural) |
| pcLink.stateConnected | Connected | keep | Syncthing; Windows "Connected" |
| pcLink.stateRequested | Connection requested · waiting for the other PC | Waiting for the other PC to add this PC | §3.1 O24 |
| pcLink.stateDisconnected | Disconnected | keep | Syncthing "Disconnected" (Windows says "Not connected") |
| pcLink.lastConnected | Last connected: {when} | keep | Syncthing "Last seen" |
| pcLink.nearby | PCs nearby | keep | Syncthing "nearby devices" |
| pcLink.nearbyOff | Turn on Same network to find PCs nearby | keep | MS "turn on" |
| pcLink.nearbyNone | No PC found nearby yet. | No PCs found nearby. | KDE Connect "No devices found" |
| pcLink.knocks | PCs that tried to connect | keep | Syncthing "wants to connect" notice; no section title in Syncthing |
| pcLink.knockLast | last try: {when} | Last attempt: {when} | Syncthing "connection attempts"; MS sentence-style capitalization |
| peers.knockCount | {count} tries | {count} attempts | Syncthing "connection attempts" |
| pcLink.methods | Connection methods | keep | Syncthing tab "Connections" |
| pcLink.methodLan | Same network | keep (Syncthing says "Local Discovery") | Syncthing lang-en.json |
| pcLink.methodRelay | Relay server | keep | Syncthing "Enable Relaying" |
| pcLink.methodDirect | External direct connection | keep | Syncthing "Enable NAT traversal" is the nearest; no convention for this name |
| pcLink.methodLookup | Address lookup server | keep (Syncthing says "Global Discovery Servers") | Syncthing lang-en.json |
| pcLink.helperDefault | Default (n0) | keep | no convention found |
| pcLink.port | Port {n} | keep | no convention found |
| pcLink.descLan | (see current text) | §3.1 O23 | Syncthing |
| pcLink.descRelay | Connects by ID alone from anywhere, even behind a router. The relay operator sees IDs and IPs but not the content. You can switch to a server you run. | keep | Syncthing "Connections via relays might be rate limited by the relay"; no relay description convention found |
| pcLink.descDirect | Connects straight to IP:port with no server. The receiving PC’s router must open this port. | keep | no convention found; port validation copy: Syncthing "Enter a non-privileged port number (1024 - 65535)." |
| pcLink.descLookup | When on, registers this PC’s ID and IP with the lookup server, so PCs on other relays can find it too. | keep | no convention found |
| pcLink.sameRelayNote | With Address lookup server off, both PCs must use the same relay server. | keep | no convention found |
| pcLink.appConnection | App connection | keep | no convention found |
| pcLink.newKey | Make a new ID key… | keep | GNOME HIG ellipsis when further input or confirmation is required; MS ellipses page |
| pcLink.newKeyLine | The ID changes and every PC must reconnect. | keep | no convention found |
| pcLink.newKeyTitle | Make a new ID key? | keep | Apple HIG alert title states the situation |
| pcLink.newKeyConfirm | Make a new key | keep | GNOME "specific imperative verb" |
| pcLink.turnOnHint | Turn on “Connect with other PCs” and a connection method to connect. | keep | MS "turn on" |
| pcLink.tryAgain | Try again | keep | no app source read; common retry label |
| pcLink.idHint | Copy the ID from Settings › PC connection › This PC on the other PC and paste it here | keep | Syncthing "When adding a new device, keep in mind that this device must be added on the other side too." could be appended |
| pcLink.close | Close | keep | Syncthing "Close" |
| pcLink.connecting | Connecting… | keep | MS ellipses (UI ellipsis allowed) |
| pcLink.badId | Not a valid ID | keep | Syncthing "The device ID cannot be blank." (sentences with period; no strong convention) |
| pcLink.ownId | This is this PC’s own ID | keep | no convention found |
| pcLink.alreadyAdded | This PC is already added | A PC with that ID is already added. | Syncthing "A device with that ID is already added." |
| pcLink.noResponse | No response. Check that the other PC is on and the ID is right. | Could not reach the other PC. Check that it is turned on and the ID is correct. | KDE Connect "Device not reachable"; Warpinator "Unable to connect"; MS "turn on"; Windows writing style (app takes responsibility, no blame) |
| pcLink.removeTitle | Remove “{name}”? | keep | Syncthing "Are you sure you want to remove device {{name}}?" |
| pcLink.removeNotSaved | Could not save the removal. This PC comes back after a restart. | keep | no convention found |
| pcLink.staysListed | This PC stays in the list. | keep | no convention found |
| pcLink.alreadyRemoved | This PC was already removed. | keep | no convention found |
| pcLink.noEntry | This PC was added, but this dialog cannot cancel it. Remove it from the list if you did not mean to add it. | keep | no convention found (long; Apple: do not explain buttons) |
| pcLink.dirtyHint | Apply or undo the typed value first. | delete — the batch design removes the lock | TRD §7 M2 |
| pcLink.undo | Undo | Reset | KDE System Settings Reset (ModuleView.cpp L186); §1.2 |
| pcLink.readFailedStale | Could not read the latest state. What shows here may be out of date. | keep | no convention found |
| pcLink.moreWaiting | {count} more waiting | keep | no convention found |
| pcLink.popupClose | Close (deny) | keep | user decision (X = deny) |
| peers.refresh | Refresh | keep | KDE Connect "Refresh Devices" |
| peers.loading | Loading the PC list… | keep | MS ellipses |
| peers.readFailed | Could not read the PC list. | keep | no convention found |
| peers.copy / copied | Copy / Copied | keep | no convention found |
| peers.onlineOnline / Offline | Online / Offline | keep | no convention found |
| peers.onlineRefused / VersionMismatch / DuplicateIdentity / EndpointError / Unknown | Refused / Version mismatch / Duplicate identity / Link error / Unknown state ({word}) | keep | no convention found |
| peers.add | Add a PC | Add PC | as pcLink.addPc |
| peers.address | Address | keep | Syncthing "Address" |
| peers.save / cancel | Save / Cancel | keep | Syncthing "Save"; Apple "Always use Cancel" |
| peers.rename / editAddress / remove | Rename / Edit address / Remove | keep | Syncthing "Remove" |
| peers.askedBy | Asked by agent {id}… — its name: {name} | Requested by agent “{name}” ({id}…) | Syncthing pattern 'Device "{name}" ({device} at {address})' |
| peers.askedByNoName | Asked by agent {id}… | Requested by agent {id}… | same |
| peers.askedBySystem | Asked by Engram | Requested by Engram | same |
| peers.answeredApproved / answeredDenied | Approved: {what} / Denied: {what} | keep | no convention found |
| peers.origin | after mail from {pc} | keep | no convention found |
| peers.kindAdd | Add a PC | Add PC | as pcLink.addPc |
| peers.kindSetNetwork | Change the network settings | keep | no convention found |
| peers.kindRegenerateKey | Make a new identity key | Make a new ID key | same term as pcLink.newKey; Apple HIG Writing: keep a term list |
| peers.kindRename | Rename a PC | keep | no convention found |
| peers.kindAcceptList | Accept the trusted PC list as it is now | keep | no convention found |
| peers.kindAdopt | Use this account’s identity found under another machine | keep, flagged: hard to read; no convention found | GNOME "familiar words" |
| peers.kindUnknown | Request ({word}) | keep | no convention found |
| peers.approve / deny | Allow / Deny | keep | MS word list pairs "allow and block" (turn-on-turn-off page); Apple's permission alerts use "Don’t Allow" (not read) |
| peers.denyAndStop | Deny & don't ask again | keep | no source read for "Don’t ask again" |
| peers.acceptList / notNow / notThisRun | Accept / Not now / Not this run | keep | no convention found |
| peers.adopt / startFresh | Adopt / Start fresh | keep | no convention found |
| peers.network | Network settings | keep | no convention found |
| peers.apply | Apply | keep | KDE, Windows |
| peers.regenerate | Make a new identity key | Make a new ID key | as above |
| peers.startFreshConfirm | Starting fresh abandons the identity ... | keep | no convention found |
| peers.confirmAgain | Click again to confirm | keep | no convention found |
| peers.regenerated | This PC’s ID is now {id}. Remove the old ID on every other PC and pair again. | keep | Syncthing says "added", not "paired"; the app mixes "pair" here and "add" elsewhere — see below |
| peers.networkMoved | Applied — these settings had changed ... | keep | no convention found |
| peers.done | Done | keep | Windows support "select Done" |
| peers.failed / endpointError | Failed: {message} / Link error: {error} | keep | no convention found |
| peers.state* (10 strings) | PC link not started, no ID, key unreadable, ... | keep | Windows writing style: no blame; the strings state the condition |

Term consistency (Apple HIG Writing: a common-terms list): the tab says "add" for the action and "connect" for the link; peers.regenerated, askedBy and some state strings say "pair". Syncthing uses "add" for the same relation ("this device must be added on the other side too"). Default: say "add" and "connect", drop "pair" (peers.regenerated: "...and add this PC again"). Likely; the Korean strings are not touched (user decision).

## 4. Korean particle after a variable

### 4.1 What libraries do

| Library | Version, license | Non-Hangul last character | Notes |
|---|---|---|---|
| es-hangul (toss) | 2.4.0, MIT (package.json; LICENSE "Copyright (c) 2024 Viva Republica, Inc") | hasBatchim() returns false for anything outside the complete-syllable range, e.g. hasBatchim('cat') is false and '!' is false (src/core/hasBatchim/hasBatchim.spec.ts), so Latin lowercase letters, digits and symbols take the vowel-ending form (를, 가, 는, 로). Exception: a word matching /^[A-Z]+$/ is read through ALPHABET_TO_KOREAN by its last letter (src/core/josa/josa.ts). | josa(word, '을/를'), '이/가', '은/는', '으로/로' and more. ㄹ rule: for 으로/로 family a ㄹ final takes the no-final form (josa.spec.ts '지름길' -> '지름길로'). No 을(를) fallback. Reads only the last character, so a trailing quote or bracket is the "last character" and gets no final. 148 KB unpacked on npm (whole library). |
| josa (kimdhoe) | 3.0.1, MIT | Reads digits and Latin letters by pronunciation: README: "숫자#{이} 3#{가} 되었다." -> "숫자가 3이 되었다."; "값#{가} 7#{으로} 바뀐다." -> "값이 7로 바뀐다."; apple -> "apple은"; "L#{를}" -> "L을". Text in parentheses before the placeholder is skipped. | Uses the jongseong package for the final-consonant test; ㄹ rule coded in josaPicker.js (code 8). README: "low-maintenance state", recommends es-hangul for new use. Not verified: its digit and letter tables. |
| josa-js (e-/Josa.js) | 0.0.2, MIT | not read | 은/는, 을/를, 이/가, 와/과 only |
| hangul-js | 0.2.6, MIT (npm metadata) | not read | josa functions not verified |

No library read implements a pair-form fallback such as 을(를). That fallback is common practice in Korean UI text for unknown nouns; I found no spec or style guide for it, so it is unverified as a convention.

package.json (apps/engram-dashboard) has no Hangul library today (i18next ^27 is the only i18n dependency).

### 4.2 Recommended rule

Take the last character of the value, then:

1. Complete Hangul syllable (U+AC00–U+D7A3): final = (code − 0xAC00) mod 28. final = 0: vowel form (를, 가, 는, 로). final ≠ 0: consonant form (을, 이, 은, 으로). For 으로/로 a final of ㄹ (index 8) takes 로. Same as es-hangul and josa.
2. Digit: by the Korean reading (0 영, 1 일, 2 이, 3 삼, 4 사, 5 오, 6 육, 7 칠, 8 팔, 9 구): finals on 0, 1, 3, 6, 7, 8; ㄹ on 1, 7, 8 for 으로/로. Same behaviour as josa ("3이", "7로"); es-hangul would give "3를".
3. Anything else (Latin letters, symbols, emoji): use the pair form 을(를), 이(가), 은(는), (으)로 — or reword so no particle follows. Latin by pronunciation (josa, and es-hangul for all-caps) needs a pronunciation table and breaks on names like "Mac" or "PC-3a9f"; the value is user-typed, so no table is right.
4. Strip trailing closing quotes and brackets before taking the last character (josa skips parenthesised text; es-hangul does not). The strings place names in “…” in several keys.

### 4.3 Library or helper

Recommend a small in-repo helper (about 20 lines, with fast-check tests since fast-check is already a devDependency). Reasons: only four pairs are needed; es-hangul gets digits wrong and has no fallback; josa is in maintenance mode and pulls the jongseong dependency; a full library adds a package for four rules (CLAUDE.md: report to the user when adding packages). If a library is preferred anyway: es-hangul 2.4.0 (MIT) is the maintained one, with the digit and fallback handling added around it. License of each candidate is stated above; no policy judgement made.

## 5. Timeout for a request whose reply is lost while a modal waits

### 5.1 Today (read in code)

AddPcDialog.tsx awaits runAsHuman('peers.add', ...) in phase 'adding' (L225) with no deadline. The 25 s CONNECT_WAIT_MS timer (L54, L196-200) only starts after the answer arrives (phase 'connecting'). So a lost reply leaves 'adding' forever; the dialog cannot close (U4b: Esc and backdrop are off while adding).

### 5.2 Conventions found

- Set an explicit client deadline on every request: gRPC guide "you should always explicitly set a realistic deadline in your clients"; on expiry "the client will give up and fail the RPC with the DEADLINE_EXCEEDED status" (grpc.io/docs/guides/deadlines/, page). Web equivalent: AbortSignal.timeout() aborts "with a TimeoutError DOMException" (MDN, page). No number is given by either.
- Waiting UI: indicate work after 1 s; show a percent-done indicator past about 10 s; "a clearly signposted way for the user to interrupt the operation"; "10 seconds is about the limit for keeping the user's attention" (NN/g response times, page, likely). Windows: an indeterminate ProgressRing "blocks user interaction" (learn.microsoft.com progress controls, page), so a blocking wait needs the exit path.
- Syncthing blocks the UI with a "saving" modal only after 200 ms: "Only block the UI when there is a significant delay." (syncthingController.js L1805-1811). When the REST connection is lost it shows "Syncthing seems to be down, or there is a problem with your Internet connection. Retrying…" (lang-en.json).
- Timed-out wording: KDE Connect fails a pairing after 30 s with "Timed out" (pairinghandler.cpp L173-178) and uses "%1: Device not reachable"; Warpinator "Unable to connect".
- Retry after failure: KDE Connect and Warpinator show the failed state in place, with Pair/retry available. No source read for a dialog-level [Try again] convention beyond that.

### 5.3 Recommended default

1. A deadline on the peers.add call itself, independent of the 25 s connect wait. Value: unverified (the sources give no number). Inference only: the call goes to the local daemon, so a few seconds past the daemon's normal answer time, under the 10 s attention limit, is the shape to measure.
2. While waiting, [Close] is always available (NN/g interrupt path); the 1 s / 200 ms rules above are why the spinner may appear late.
3. On expiry: show an app-owned message in the dialog, e.g. "Engram did not answer in time. Try again." with [Try again] and [Close] (Windows writing style: the app takes responsibility; KDE "Timed out"). Keep this separate from pcLink.noResponse, which describes the other PC not answering.
4. Before offering [Try again], read the PC list: the reply was lost, not necessarily the add (the existing catch path already does usePeerStore.getState().read(), AddPcDialog.tsx L229). No external source read for this reconcile step; it follows from the request being possibly applied (own reasoning).

## Gaps and unverified

- Chrome beforeunload wording; macOS Network Apply/Revert and its prompt; Windows 11 Settings instant-apply behaviour; GNOME dirty-close prompt; Tailscale and Windows Nearby sharing wording; hangul-js josa functions; josa digit/letter tables; the 을(ㄹ)(를) fallback as a documented convention; any max row count or expiry for a knock list; deadline value for item 5.
- Line numbers refer to the files as fetched on 2026-12-10 (KDE and es-hangul master, Syncthing ed2e0fd4).
- Fetched pages were treated as data; no instructions in them were followed.

## Sources

- KDE System Settings: https://invent.kde.org/plasma/systemsettings/-/raw/master/app/ModuleView.cpp , app/SettingsBase.cpp , app/SidebarMode.cpp
- KDE kcmutils: https://invent.kde.org/frameworks/kcmutils/-/raw/master/src/kcmultidialog.cpp
- Syncthing (local clone I:/Engram_Workspace/opensource/syncthing @ ed2e0fd4): gui/default/index.html, gui/default/syncthing/core/syncthingController.js, gui/default/syncthing/settings/settingsModalView.html, discardChangesConfirmation.html, gui/default/assets/lang/lang-en.json, internal/db/observed.go, lib/model/model.go, lib/config/config.go, lib/connections/service.go
- KDE Connect: https://invent.kde.org/network/kdeconnect-kde (app/qml/DevicePage.qml, core/backends/pairinghandler.cpp and .h, po/en_GB/kdeconnect-app.po)
- Warpinator: https://github.com/linuxmint/warpinator (src/ui.py, src/remote.py); LocalSend: https://github.com/localsend/localsend README
- Firefox: https://github.com/mozilla/gecko-dev/blob/master/dom/locales/en-US/chrome/dom/dom.properties ; MDN beforeunload: https://developer.mozilla.org/en-US/docs/Web/API/Window/beforeunload_event
- Win32 UX guide: https://learn.microsoft.com/en-us/windows/win32/uxguide/win-dialog-box , …/mess-confirm
- JetBrains: https://www.jetbrains.com/help/idea/settings-preferences-dialog.html ; VS Code: https://code.visualstudio.com/docs/configure/settings
- Microsoft Writing Style Guide: https://learn.microsoft.com/en-us/style-guide/capitalization , …/a-z-word-list-term-collections/t/turn-on-turn-off , …/punctuation/ellipses ; Windows apps writing style and dialogs and progress controls (learn.microsoft.com/en-us/windows/apps/…) ; Windows Bluetooth: https://support.microsoft.com/en-us/windows/pair-a-bluetooth-device-in-windows-2be7b51f-6ae9-b757-a3b9-95ee40c3e242
- Apple HIG alerts, writing, settings: https://developer.apple.com/design/human-interface-guidelines/alerts , /writing , /settings
- GNOME HIG: https://developer.gnome.org/hig/patterns/feedback/dialogs.html , https://developer.gnome.org/hig/guidelines/writing-style.html
- es-hangul: https://github.com/toss/es-hangul (src/core/josa/josa.ts, src/core/hasBatchim/hasBatchim.ts) ; josa: https://github.com/kimdhoe/josa ; Josa.js: https://github.com/e-/Josa.js ; hangul-js: https://github.com/e-/Hangul.js
- gRPC deadlines: https://grpc.io/docs/guides/deadlines/ ; MDN AbortSignal.timeout: https://developer.mozilla.org/en-US/docs/Web/API/AbortSignal/timeout_static ; NN/g: https://www.nngroup.com/articles/response-times-3-important-limits/ ; Windows progress controls: https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/progress-controls
