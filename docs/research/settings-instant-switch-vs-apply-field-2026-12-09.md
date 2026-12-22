# Settings panels: instant switches beside URL/port fields that need Apply — conventions

- **Status:** medium tier, 2026-12-09. Decision pending (PC-link UI TRD §7 M2, batched question 1).
- **Method:** three Claude collectors (peer apps · design guidance · open-source settings code), main grounding (load-bearing quotes and code lines rechecked in the originals), one cross-family review (Codex, effort high, audit level 2-3, verdict FIX — its D counter-evidence rechecked by main and adopted).
- **Confidence legend:** 확실 = grounded + independent confirmation · 가능성 높음 = grounded, single source or review pass only · 불확실 = not grounded.

## Question

In the PC tab's "Connection methods" rows, a switch acts at once and sends only its flag, while the relay URL / direct port / lookup URL fields commit through a per-row Apply. The risk: the user types their own server, forgets Apply, turns the row on, and the saved value (the public n0 default) is used. Today (A) every turn-ON switch on the page is disabled while any row holds an unapplied value. Candidates: A page-wide lock · B same-row lock · C batch Save/Apply · D the switch (or one button) commits the typed value and turns on · E commit the field on Enter/blur · F the field lives in a dialog with its own Save.

## Findings

1. **Switches act immediately; a control that waits for Save should be a checkbox** — 확실. NN/g "5 Toggle-Switch Guidelines": "Toggle switches should take immediate effect and should not require the user to click Save or Submit to apply the new state." Microsoft Fluent toggles: "Use a checkbox when the user has to perform extra steps for changes to be effective." KDE HIG: "Switches take effect the moment they're clicked. CheckBoxes only take effect when the user clicks \"OK\" or \"Apply\"." Also Carbon toggle usage, Primer ToggleSwitch guidelines. (Review note: NN/g allows radio/checkbox where immediate effect is unsuitable; its mixed-form warning is about long forms.)
2. **Do not mix instant and explicitly saved controls in one form; separate them** — 확실. NN/g: "Separate controls that produce instant results from those that require clicking a command button." Primer saving pattern: "never mix save patterns in a single form." Neither recommends disabling as the remedy.
3. **D has shipped precedents, including our exact layout** — 가능성 높음 (code and vendor docs, rechecked; not run).
   - GNOME Settings 50, Network Proxy page: an `Adw.SwitchRow` "Network Proxy" above host/port/URL fields, with Save/Cancel in the header shown while modified (`cc-net-proxy-page.blp`). Flipping the switch calls `cc_net_proxy_page_save_changes` ("/* Apply changes immediately */" → `g_settings_apply`), which applies every pending field edit with it (`cc-net-proxy-page.c` `cc_net_proxy_page_set_enabled`, tag 50.0). Per the reviewer, the fields are disabled while the switch is off (not rechecked by main), so the dirty case arises on turn-off there.
   - ASUS router VPN Fusion: "Click [ Apply and Enable ] to complete the VPN client profile and connect to the VPN server." (asus.com FAQ 1050105).
   - Delta Chat desktop proxy dialog: Add validates the URL, then saves it, enables the proxy and makes it active in one step (`ProxyConfiguration/index.tsx` `addProxy`); the separate switch uses the saved list (`changeProxyEnable`).
4. **Apps with the same relay/discovery-server feature batch it (C, often in a dialog, F)** — 확실. Syncthing settings modal: Global Discovery / Enable Relaying checkboxes and the discovery-server field bind to a temporary copy committed by one Save (`gui/default/syncthing/settings/settingsModalView.html` L249, L258, L268, L347, clone ed2e0fd4), with a discard prompt on close. Windows 11 proxy: "Edit proxy server" dialog — turn on "Use a proxy server", enter IP/port, "Select Save". qBittorrent options: proxy settings share one Apply (`optionsdialog.cpp` `enableApplyButton`). macOS proxies pair toggles with address/port and commit on OK (reviewer source, support.apple.com mchlp25912; not rechecked).
5. **No precedent found for A or B** — not-found (absence over ~18 sources; not exhaustive — hypothesis). The only per-control disabling seen runs the other way: Syncthing disables the server field while its switch is off (L268 `ng-disabled="!tmpOptions.globalAnnounceEnabled"`); GNOME HIG makes a switch insensitive when the feature is unavailable, not when an edit is unsaved.
6. **E (commit on Enter/blur) is GNOME's field rule** — 확실. GNOME HIG text fields: "When a text field contains a property or setting, apply any changes when Return is pressed or when the field loses focus." VS Code settings editor writes string settings on change, debounced. Primer counters for text inputs: "Users expect to set a value and then submit."
7. Shopify App Bridge save bar blocks admin navigation while unsaved; it does not establish that other form controls are disabled — 가능성 높음.

## Review results (Codex)

- Refuted with counter-evidence: "no source implements D" → findings 3 (adopted after main rechecked GNOME 50 source, ASUS FAQ text, Delta Chat source).
- Logic gap: the draft inferred that with E, clicking the switch blurs the field and commits first. Not guaranteed — focus transfer on mouse-down and async save ordering vary; validation can reject the draft (W3C UI Events, HTML focus rules). Dropped.
- Overclaims narrowed: qBittorrent "every control" → proxy settings traced; Shopify scope; NN/g scope (finding 1 note).

## Implications for the PC tab (main's inference — one step lower)

- The owner's doubt holds: B (and A) have no precedent found. The friction comes from mixing an instant switch with an Apply-committed field in one row (finding 2).
- **D (switch commits its row's typed value, validated, then turns on)** keeps today's layout and matches GNOME Settings' proxy page; the typed-but-unapplied risk disappears instead of being blocked. It reverses the U4a review choice "a switch never carries a draft" — that reason must be rechecked. GNOME applies all pending edits on a flip; committing only the same row is a variant without a precedent found.
- **C/F** (one Save for switches and fields, switches become checkboxes) is the Syncthing / Windows / macOS precedent — larger change.
- **E** alone does not close the risk (review logic gap).

## Gaps

Tailscale, ZeroTier, Docker Desktop, Android Wi-Fi proxy, Chrome/Edge, Element not verified. GNOME 50 "fields disabled while off" and macOS OK-commit taken from the reviewer, not rechecked.

## Sources

- https://www.nngroup.com/articles/toggle-switch-guidelines/
- https://learn.microsoft.com/en-us/windows/apps/design/controls/toggles
- https://develop.kde.org/hig/getting_input/
- https://primer.style/product/ui-patterns/saving/
- https://developer.gnome.org/hig/patterns/controls/text-fields.html · https://developer.gnome.org/hig/patterns/controls/switches.html
- https://github.com/GNOME/gnome-control-center/blob/50.0/panels/network/cc-net-proxy-page.c · .blp
- https://www.asus.com/uk/support/faq/1050105/
- https://github.com/deltachat/deltachat-desktop/blob/main/packages/frontend/src/components/dialogs/ProxyConfiguration/index.tsx
- Syncthing local clone I:/Engram_Workspace/opensource/syncthing (ed2e0fd4) settingsModalView.html
- https://raw.githubusercontent.com/qbittorrent/qBittorrent/master/src/gui/optionsdialog.cpp
- https://support.microsoft.com/en-us/windows/use-a-proxy-server-in-windows-03096c53-0554-4ffe-b6ab-8b1deee8dae1
- https://shopify.dev/docs/api/app-home/apis/save-bar
