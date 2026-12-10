# Settings pages that mix instant controls and Apply-batched controls: conventions

- **Date:** 2026-12-11. **Branch:** v0.5.0/feat/pc-link-followups. **Tier:** one research worker, no cross-family review.
- **Builds on (cited, not redone):** docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md (findings 1-4, 6), docs/research/pc-link-followups-conventions-2026-12-10.md section 1 (table 1.1, findings 1-4).
- **Confidence:** certain = read in the original source in this session; likely = read through a summarising fetch tool (marked "page"); unverified = not found, with where I looked.

## Answer in short

1. A page that mixes instant controls and a batched Apply **is not the norm, and the two main design systems say not to do it in one form** (Primer: "never mix save patterns in a single form"; NN/g: separate instant controls from those that need a command button, per the 2026-12-09 report finding 2). Where real apps do have both, the batched part is **scoped by structure**: a separate dialog/sheet opened by a button (Windows proxy "Edit", Firefox Connection Settings, Syncthing modal), or a whole page/module (KDE, GNOME proxy page). I found **no app that puts a lone page-bottom Apply under a page whose top switch is instant** without a visible boundary.
2. Our mock is the odd case because the Apply/Reset sit at the page bottom, outside any visible boundary, so they read as page-wide.
3. Convention default: **(d) a dialog with Save/Cancel** for rarely-edited connection config (Windows, Firefox, Syncthing); the least-change option that still follows the "separate" rule is **(c)**. (a) has a GNOME precedent; (b) loses the "batched" decision the user fixed on 2026-12-09.

## 1. Do real screens mix instant and batched controls?

| App / screen | Instant part | Batched part | Mixed on one page? | Source |
|---|---|---|---|---|
| Windows 11 Settings, proxy | "Use a proxy server" toggle and "Automatically detect settings" act at once (per prior report finding 4: toggle sits inside the Edit dialog in the manual setup flow) | "Edit" opens a dialog: turn on "Use a proxy server", enter IP/port, "Select Save" | Page has Edit button; fields live in a dialog | https://support.microsoft.com/en-us/windows/use-a-proxy-server-in-windows-03096c53-0554-4ffe-b6ab-8b1deee8dae1 (cited by 2026-12-09 report finding 4; certain for the dialog flow). I did not re-open it this session to confirm which toggles are instant: convention unverified for that detail. |
| Windows 11 DNS "Edit" dialog | not checked | Save | convention unverified | looked: Microsoft Learn / support.microsoft.com search not done in depth |
| GNOME Settings 50, Network Proxy | none: the "Network Proxy" switch row is inside the form | Save and Cancel in the header, shown only while modified (`visible: bind template.modified`); switch row + URL/port rows are in the same saved form | No: the switch is part of the batch (this is option (a)). Flipping it also applies pending edits (2026-12-09 finding 3) | https://raw.githubusercontent.com/GNOME/gnome-control-center/50.0/panels/network/cc-net-proxy-page.blp (certain, read this session) |
| KDE System Settings | none | Apply / Reset / Defaults for the whole module page; enabled only when changed | No: whole page is batched | https://invent.kde.org/plasma/systemsettings/-/raw/master/app/ModuleView.cpp (certain; also 2026-12-10 table 1.1) |
| Syncthing settings modal | none | Save (primary) and Close in the modal footer; checkboxes (Global Discovery, Enable Relaying) and fields all under one Save | No: one modal, one Save, discard prompt on close | https://raw.githubusercontent.com/syncthing/syncthing/main/gui/default/syncthing/settings/settingsModalView.html (certain: footer = Save + Close); 2026-12-09 finding 4 |
| JetBrains Settings | none | OK / Apply / Cancel cover every page of the dialog: "click Apply to keep the dialog open", "Click Cancel to discard the changes and close the dialog." | No: dialog-wide | https://www.jetbrains.com/help/idea/settings-dialog.html (page, likely) |
| Firefox settings | The about:preferences page applies at once | "Network Settings" opens the Connection Settings dialog, declared `buttons="accept,cancel"` (OK/Cancel) | Yes, but the batched part is a separate dialog | https://hg-edge.mozilla.org/mozilla-central/raw-file/tip/browser/components/preferences/dialogs/connection.xhtml (certain for `buttons="accept,cancel"`; label text not in that file; instant behaviour of the main page: convention unverified, SUMO page was blocked by a client challenge) |
| VS Code settings | all instant, no Apply | none | No | "VS Code applies changes to settings directly as you change them" (2026-12-10 table 1.1, page) |
| Shopify admin (Polaris/App Bridge) | edits in the page | A save bar with save and discard appears while a form has unsaved changes; per form, and the admin keeps the merchant on the page while it shows | Yes: a form with a bar inside a page; boundary is the form plus the bar | https://shopify.dev/docs/api/app-home/apis/save-bar (page, likely) |
| macOS System Settings, Network Details sheet | the pane lists services; Details opens a sheet with Proxies tab | OK/Cancel in the sheet | Pattern = (d). Apple's help page does not mention OK/Cancel/Apply | https://support.apple.com/guide/mac-help/mchlp2591 describes the path "Details, then Proxies" only (page). Button behaviour: convention unverified (looked: that page, the "Enter proxy server settings on Mac" page, HT202480) |
| Tailscale client, ZeroTier, Docker Desktop, Discord, Slack, Chrome, router admin pages (ASUS/OpenWrt) | | | convention unverified | looked: tailscale.com/kb/1080/cli and /1315/mac-app (no Apply/Revert mentioned; only policy text), docs.docker.com Desktop settings page (word "Apply" absent from the page text), Discord help (fetch reset), openwrt.org LuCI page (blocked by a bot filter). ASUS: only the VPN "Apply and Enable" FAQ from 2026-12-09 finding 3. |

## 2. Scope of Apply/Save and how it is made visible

| Scope | Where seen | How the scope is shown | Source |
|---|---|---|---|
| Whole page/module | KDE System Settings; GNOME proxy page (switch included) | Buttons at module bottom (KDE) or in the header bar while modified (GNOME). The page itself is the boundary because nothing on it is instant | ModuleView.cpp; cc-net-proxy-page.blp |
| Whole dialog | JetBrains, Syncthing, Firefox Connection Settings | The dialog frame; commit buttons in the dialog footer | settings-dialog.html; settingsModalView.html; connection.xhtml |
| Dialog opened by "Edit..." from an instant page | Windows 11 proxy, macOS Network Details, Firefox Network Settings | Modal boundary; the instant page behind has no Apply | support.microsoft.com proxy page; Firefox connection.xhtml |
| One form on a page | Shopify save bar (per form); Primer guidance | Sticky/contextual bar that appears only when the form is dirty. Primer: a save button covering only a segment uses the secondary appearance, and "when content is edited separately, allow only one edit mode at a time so users can tell which save button applies to which group" | https://shopify.dev/docs/api/app-home/apis/save-bar ; https://primer.style/product/ui-patterns/saving/ (both page, likely) |

Primer also says one save button per form and not "one save button per section of a form" (page, likely). That argues against several Apply buttons stacked on one page, not against one scoped to one clearly bounded block.

Rule on mixing: Primer "never mix save patterns in a single form"; avoid mixing explicit and automatic saving across forms on one page (page, likely). NN/g, KDE HIG, Fluent: switches act at once; a control that waits for Apply should be a checkbox (2026-12-09 finding 1, certain).

Win32 guide: Apply "means apply the pending changes, but leave the window open"; "Don't use Apply buttons in dialog boxes that aren't property sheets or control panels." (2026-12-10 table 1.1, page). So even Windows reserves Apply for page-style containers, while a plain "Edit" dialog uses Save/OK and Cancel.

## 3. Options for our PC connection tab

| Option | Fits convention? | Trade-offs |
|---|---|---|
| (a) Whole tab batched: master switch, name, Connection methods under one Apply | Yes: GNOME Settings proxy page, KDE module. Contradicts "switch acts immediately" (NN/g, KDE HIG: use checkbox then) and the master switch is a live link on/off (user may want it instant). Action buttons (Add PC, Add/Ignore on rows) stay instant, so the page would still be mixed. | Simplest mental model for fields; the master switch delays; action buttons still mixed, so the boundary problem remains. |
| (b) Everything instant; text fields commit on Enter/blur | Yes: VS Code, browsers, GNOME HIG text-field rule (2026-12-09 finding 6). | Reverses the user's 2026-12-09 batch-Apply decision; the typed-but-not-committed risk returns for the toggle-then-forget case (2026-12-09 review: Enter/blur does not guarantee commit before the switch click). Bad for a half-typed URL that would be validated and connected on every keystroke-commit. |
| (c) Keep the batched section; make scope visible: Apply/Reset inside the Connection methods card (own border, own heading) | Partly: Primer allows a segment-scoped save with secondary styling and one edit mode at a time; Shopify's per-form bar. No found app uses exactly "bordered card with its own Apply on an otherwise instant page"; closest are GitHub-style cards (not verified: convention unverified). | Smallest change from the current design; fixes "reads as whole page"; still mixed on one page, so the card boundary must be unmistakable. Leave guard stays in-page (user choice 2026-12-10). |
| (d) "Edit connection methods..." dialog with Save/Cancel | Yes, strongest: Windows 11 proxy, Firefox Network Settings, Syncthing modal, macOS Details sheet. | Page becomes fully instant and uncluttered; the batch is bounded by modal frame; discards on Cancel, no leave guard on the page. Costs: a dialog, the current toggle states now hidden behind a button unless the page shows a read-only summary; larger change; row-level toggles lose their place on the page. |

**Default the conventions point to:** (d) for configuration that is edited rarely and has several dependent fields (every connection/proxy precedent found uses a dialog or sheet). If the dialog is too heavy, (c) is the least-change option that follows "separate instant from batched". (a) is a valid GNOME/KDE-style alternative only if the master switch can wait for Apply. (b) is not recommended given the fixed decision. The PRD decision remains the user's.

## 4. Label of the control that discards pending edits and stays on the page (added question)

| App / screen | Label | Stays on page? | Source / certainty |
|---|---|---|---|
| KDE System Settings (page) | **Reset** (`KStandardGuiItem::reset()` = "&Reset"); tooltip "Reset all current changes to previous values"; separate **Defaults** button | Yes | ModuleView.cpp (certain, read: `KGuiItem::assign(d->mReset, KStandardGuiItem::reset())`, tooltip string); https://raw.githubusercontent.com/KDE/kwidgetsaddons/master/src/kstandardguiitem.cpp (reset = "&Reset", apply = "&Apply", discard = "&Discard", cancel = "&Cancel"; certain via summarising read) |
| KDE leave prompt | Apply / **Discard** / Cancel | Cancel stays; Discard leaves | 2026-12-10 table 1.1 (certain, ModuleView.cpp L360-395) |
| GNOME Settings, Network Proxy | **Cancel** ("_Cancel", header start slot), next to **Save** ("_Save"); both visible only while modified. It reverts the page edits and, being in a page, stays on it | Yes (page, not a dialog) | cc-net-proxy-page.blp 50.0 (certain). The handler `cancel_clicked_cb` was not read: its revert behaviour is inferred from the name, likely |
| Syncthing settings modal | None. Footer = **Save** and **Close**; closing with changes asks "Pending changes" with **Discard** / **Take me back** | Close leaves; no in-place revert | settingsModalView.html (certain); 2026-12-09 and 2026-12-10 syncthingController.js reference |
| Windows dialogs | **Cancel** closes the dialog and discards; no revert button. Apply keeps the window open | Cancel leaves | 2026-12-10 table 1.1 (Win32 guide, page); label "Reset" in Windows page-style UI: convention unverified |
| JetBrains Settings dialog | **Cancel** "to discard the changes and close the dialog"; **OK**, **Apply** | Cancel leaves. A per-page "Reset" link: convention unverified | https://www.jetbrains.com/help/idea/settings-dialog.html (page; the page does not mention a Reset link). Looked also: configure-project-settings.html, configuring-project-and-ide-settings.html, IdeBundle.properties (404) |
| Firefox Network Settings dialog | OK / **Cancel** (dialog buttons `accept,cancel`); the label text is in localisation files not read | Cancel closes | connection.xhtml (certain for roles); label text unverified |
| Shopify save bar | save and **discard** (verb in the API description) | Bar stays on page, discards in place | https://shopify.dev/docs/api/app-home/apis/save-bar (page; exact button caption not quoted: likely) |
| Classic macOS System Preferences Network ("Revert" beside "Apply") | **Revert** (from the coordinator's recollection) | | convention unverified: looked at support.apple.com mchlp2591, enter-proxy-server page, HT202480, Apple HIG archive page; none mention Revert or Apply |
| Chrome settings, VS Code | none: instant (VS Code adds per-setting "Reset Setting", 2026-12-10 table 1.1) | | Chrome: convention unverified |
| Tailscale | none found | | looked: tailscale.com/kb/1080/cli and /kb/1315/mac-app; no settings Apply/Revert |
| Others | Docker Desktop, Discord, OpenWrt LuCI | | convention unverified (see section 1) |

**Reading:** the only sourced in-page "revert" label is **Reset** (KDE, in the same row as Apply). GNOME uses **Cancel** in the header. Dialog patterns use **Cancel** and drop the revert button entirely. "Undo" (current label) has no precedent (2026-12-10 finding 1).

**Does the label depend on the option in section 3?**
- (a) whole-tab batched: KDE model -> "Reset" beside Apply; GNOME model -> "Cancel" beside "Save".
- (c) batched card: "Reset" next to "Apply" inside the card (KDE precedent). Cancel would suggest leaving, so Reset is clearer.
- (d) dialog: "Cancel" replaces it and closes the dialog; no Reset. Primary = "Save".
- (b) instant: no revert control; at most a per-field reset (VS Code).

## Gaps

Windows DNS Edit, GNOME network connection dialog, Tailscale/ZeroTier clients, Docker, Discord, Slack, Chrome, router admin pages (OpenWrt blocked by a bot filter), classic macOS "Revert", JetBrains "Reset" link, Firefox OK label text: not verified. Pages read through a summarising fetch tool are marked "page".

## Sources

- docs/research/settings-instant-switch-vs-apply-field-2026-12-09.md; docs/research/pc-link-followups-conventions-2026-12-10.md
- https://raw.githubusercontent.com/GNOME/gnome-control-center/50.0/panels/network/cc-net-proxy-page.blp
- https://invent.kde.org/plasma/systemsettings/-/raw/master/app/ModuleView.cpp
- https://raw.githubusercontent.com/KDE/kwidgetsaddons/master/src/kstandardguiitem.cpp
- https://raw.githubusercontent.com/syncthing/syncthing/main/gui/default/syncthing/settings/settingsModalView.html
- https://www.jetbrains.com/help/idea/settings-dialog.html
- https://hg-edge.mozilla.org/mozilla-central/raw-file/tip/browser/components/preferences/dialogs/connection.xhtml
- https://primer.style/product/ui-patterns/saving/
- https://shopify.dev/docs/api/app-home/apis/save-bar
- https://support.microsoft.com/en-us/windows/use-a-proxy-server-in-windows-03096c53-0554-4ffe-b6ab-8b1deee8dae1
- https://support.apple.com/guide/mac-help/mchlp2591
