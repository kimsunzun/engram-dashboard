# UI behaviour: what well-known products do (2026-12-27)

Scope: nine UI questions for a dark Tauri + React desktop app that manages coding agents and links a person's own PCs. Each item is marked **basis found**, **split** (products disagree) or **no basis**. This report does not recommend. It adds to [settings-page-visual-structure-2026-12-27.md](settings-page-visual-structure-2026-12-27.md) and [dialog-look-and-approval-2026-12-27.md](dialog-look-and-approval-2026-12-27.md).

Every linked source was opened on 2026-12-27. Source links are pinned to the commit read. No app was run, so behaviour is read from source or official pages. "Inference" marks a reading no source states. "Unverified" marks something not confirmed in a first-party source.

## Summary

| # | Question | Verdict |
|---|---|---|
| 1 | Known devices apart from nearby devices | **Basis found** |
| 1 | A device asking to connect apart from nearby devices | **Basis found, one exception** (KDE Connect) |
| 2 | Direct or relayed is available to the person somewhere | **Basis found** |
| 2 | Shown on every device row | **Split**: Syncthing only |
| 3 | Dependent field: greyed or hidden | **Split** in products; Microsoft's guidance has a rule |
| 3 | Automatically found address is shown | **Basis found** |
| 4 | Waiting state has its own words | **Basis found**, except Syncthing |
| 4 | Waiting text tells the person what to do | **Split**: Tailscale only |
| 5 | Language is on a settings page | **Basis found**, except VS Code |
| 5 | Immediate or after a restart | **Split** |
| 6 | Creating leads straight to a started agent; no "create without starting" button | **Basis found** in the sources read |
| 7 | An offline host stays listed with a status | **Basis found** |
| 7 | Grouping key | **Split** |
| 8 | Chrome values | **Basis found**; tree, table and chat from VS Code |
| 9 | Settings entry at the right end of the top bars | **Basis found for a menu; split for a bare gear** |

**Chrome's dark palette is changing.** #1f1f1f is the dark surface in stable Chrome ([159.0.8154.113](https://github.com/chromium/chromium/blob/159.0.8154.113/ui/base/ui_base_features.cc), flag `kChromeDarkNeutrals26` off). The same flag is on by default for desktop in beta ([161.0.8219.4](https://github.com/chromium/chromium/blob/161.0.8219.4/ui/base/ui_base_features.cc)) and in [trunk](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/base/ui_base_features.cc#L522), where the surface is #191b1f. Section 8 gives both. A server-side field trial could change either default (unverified).

## 1. Device lists

**Verdict: basis found** for separating known from nearby devices. **Basis found with one exception** for keeping a request out of the nearby list.

| Product | Sections | A device asking to connect | Row and buttons |
|---|---|---|---|
| Syncthing | "Remote Devices" holds added devices only. Nearby IDs appear only inside the Add Device form: "You can also select one of these nearby devices:" (first 5) | A separate panel per device at the top of the page: "New Device", "Device \"name\" (ID at address) wants to connect. Add new device?" | Add Device, Ignore (permanent), Dismiss (asks again next time) |
| KDE Connect desktop | One list, three headings: Connected, Available, Remembered | Stays under its normal heading: the list status uses only "paired" and "reachable". The request shows on the device's page | List row has no pair button. Page: "This device is not paired." + Pair; incoming request: key + Accept, Reject |
| KDE Connect Android | Strings "Available devices", "Remembered devices" | "Pairing request from 'name'" | Row: icon and name. Accept, Reject |
| LocalSend | "Nearby devices" | Not in the list. A full receive page: "wants to send you a file" (a file request, not pairing) | Row: device icon, name, badges (HTTPS, model), info button. Accept, Decline |
| Windows Bluetooth | Quick settings: "Your devices", then "New devices". In Settings, new devices are in a separate "Add a device" window | Not found for an incoming request. Swift Pair shows a nearby device as a notification with Connect | Select the device |
| macOS Bluetooth | "My Devices", "Nearby Devices" | "If asked, click Accept"; the place is not stated | Connect appears on pointer hover |
| Android | Connected devices page: media, other, saved devices. "Pair new device" opens another page with "Available devices" | A notification: "Pairing request", "Tap to pair with name." Then a dialog "Pair with name?" | Row tap pairs |

Sources: Syncthing [request panel](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/index.html#L198), [nearby IDs in the form](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/device/editDeviceModalView.html#L32). KDE [section headings](https://github.com/KDE/kdeconnect-kde/blob/86a3f6b6bdb108e59eaeaff861e35564f4365109/app/qml/Main.qml#L154), [status role](https://github.com/KDE/kdeconnect-kde/blob/86a3f6b6bdb108e59eaeaff861e35564f4365109/models/devicesmodel.cpp#L253), [device page](https://github.com/KDE/kdeconnect-kde/blob/86a3f6b6bdb108e59eaeaff861e35564f4365109/app/qml/DevicePage.qml#L325); Android [strings](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/res/values/strings.xml#L196), [row](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/ui/list/DeviceItem.kt#L20). LocalSend [list](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/tabs/send_tab.dart#L177), [row](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/widget/list_tile/device_list_tile.dart#L34), [receive page](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/receive_page.dart#L158). [Microsoft, pair a Bluetooth device](https://support.microsoft.com/en-us/windows/hardware/bluetooth/pair-a-bluetooth-device-in-windows). Apple [Bluetooth settings](https://support.apple.com/guide/mac-help/bluetooth-settings-on-mac-blth8111/mac), [connect a device](https://support.apple.com/guide/mac-help/connect-a-wireless-accessory-blth1004/mac). Android [connected devices](https://github.com/aosp-mirror/platform_packages_apps_settings/blob/7c598253ff60f06f8e6fe046f18fd88e9daa72d3/res/xml/connected_devices.xml#L24), [pairing page](https://github.com/aosp-mirror/platform_packages_apps_settings/blob/7c598253ff60f06f8e6fe046f18fd88e9daa72d3/res/xml/bluetooth_pairing_detail.xml#L29), [strings](https://github.com/aosp-mirror/platform_packages_apps_settings/blob/7c598253ff60f06f8e6fe046f18fd88e9daa72d3/res/values/strings.xml#L197).

Not found: how Windows and macOS lay out an incoming request; whether KDE Connect Android marks the requesting row; any product with a "Requests" heading next to a "Nearby" heading on one page.

## 2. Direct or relayed connection

**Verdict: basis found** that the information is available in a detail or diagnostic place. **Split** on showing it for every device: only Syncthing does.

| Product | Where | Words |
|---|---|---|
| Syncthing | A signal-bars icon on every device row (4 bars LAN, 3 WAN, 2 relay LAN, 1 relay WAN), and a "Connection Type" line when the row is open | "TCP LAN", "TCP WAN", "QUIC LAN", "QUIC WAN", "Relay LAN", "Relay WAN". Tooltip: "Connections via relays might be rate limited by the relay" |
| Tailscale Android | Only in the Ping sheet of a device | "Direct connection", "Relayed connection (%s)", "Peer relayed connection" |
| Tailscale CLI | `tailscale status`, active peers | `direct <address>`, `relay "<region>"`, `peer-relay <address>` |
| Tailscale web client | Not among the rows of its device details view | none |
| Azure Virtual Desktop client | Connection Information dialog, opened from the connection bar | "UDP (Private Network)", "UDP", "UDP (Relay)" |
| ZeroTier | Command line | Status "TUNNELED", documented as using a TCP fallback relay; peers listed as "DIRECT" |

Sources: Syncthing [row icon](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/index.html#L802), [Connection Type line](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/index.html#L898), [words and icons](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/core/syncthingController.js#L1487). Tailscale [Android strings](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/res/values/strings.xml#L310), [ping sheet](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/java/com/tailscale/ipn/ui/view/PingView.kt#L112), [status.go](https://github.com/tailscale/tailscale/blob/b3c6c81757947c70eb17104a2c5403dfbf3580a5/cmd/tailscale/cli/status.go#L214), [web client details](https://github.com/tailscale/tailscale/blob/b3c6c81757947c70eb17104a2c5403dfbf3580a5/client/web/src/components/views/device-details-view.tsx#L55), [Connection types](https://tailscale.com/docs/reference/connection-types). Microsoft [Shortpath, verify the connection](https://learn.microsoft.com/en-us/azure/virtual-desktop/configure-rdp-shortpath). ZeroTier [CLI](https://docs.zerotier.com/cli/).

Not found: **Parsec** (support site refused the request; a search found no in-app relay label). **Steam Remote Play**: the Steam help page returned no text; forum posts report "SDR" or "Direct" in the performance overlay and others report neither (unverified). Tailscale's Windows and macOS apps are closed source and no official page with their wording was found. ZeroTier's desktop UI: no mention in the two source files checked.

## 3. Address field that depends on another option

**Verdict: split** on greyed or hidden. **Basis found** for showing the address in use.

What products do:

| Product | Dependent field | Address in use |
|---|---|---|
| Syncthing | **Greyed.** "Global Discovery Servers" is disabled while Global Discovery is off. "Addresses" avoids the question: always editable, and the word "dynamic" means automatic | Shown. Address row; when not connected, each address has the tooltip "Discovered" or "Configured" |
| Android Wi-Fi | **Hidden.** The static IP fields appear only when IP settings is set to Static | Strings for IP address, gateway and DNS exist for the details page (page not read) |
| LocalSend | **Hidden.** Port and other advanced rows are absent until "Advanced settings" is on | not checked |
| KDE Connect | Android has a separate list, "Add devices by IP", with help text for when a device is not found | Desktop device page: "Address: %1" |
| Tailscale | No manual address field found in the Android or web client sources read | Tailscale addresses shown; the physical address only in the CLI |

What the guidance says:

- Microsoft, Windows app settings: "If some settings aren't relevant in a certain context, disable the SettingsCard" and "Use the Description property of SettingsCard to explain why the setting is unavailable" ([guidelines](https://learn.microsoft.com/en-us/windows/apps/design/app-settings/guidelines-for-app-settings)).
- Microsoft, Win32 UX guide: "Disable a control when users expect it to apply and they can easily deduce why the control is disabled. Remove the control when there is no way for users to enable it or they don't expect it to apply" ([UX checklist](https://learn.microsoft.com/en-us/windows/win32/uxguide/top-violations)).
- Same guide, nested options: "disable these subordinate controls until the high-level option is selected". It also advises against dynamically showing or hiding controls because of screen readers ([radio buttons](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-radio-buttons)).
- Same guide: a read-only text box should not be disabled, because that blocks selecting and copying ([text boxes](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-text-boxes)).
- Apple: only a menu rule was found, "Show people when a menu item is unavailable" ([menus](https://developer.apple.com/design/human-interface-guidelines/menus)). The settings, toggles and text field pages gave no rule on hiding or dimming a dependent field.

Sources: Syncthing [disabled field](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/settings/settingsModalView.html#L268), [Addresses field](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/device/editDeviceModalView.html#L134), [Address row](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/index.html#L880). Android [WifiConfigController](https://github.com/aosp-mirror/platform_packages_apps_settings/blob/7c598253ff60f06f8e6fe046f18fd88e9daa72d3/src/com/android/settings/wifi/WifiConfigController.java#L1400). LocalSend [settings tab](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/tabs/settings_tab.dart#L450). KDE [Android strings](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/res/values/strings.xml#L306), [desktop address](https://github.com/KDE/kdeconnect-kde/blob/86a3f6b6bdb108e59eaeaff861e35564f4365109/app/qml/DevicePage.qml#L306).

Not found: an official page on Remote Desktop Connection's greyed or hidden fields.

## 4. A row waiting for the other side

**Verdict: basis found** for a waiting state with its own words. **Split** on telling the person what to do: only Tailscale gives an instruction and a button.

| Product | Words | Instruction |
|---|---|---|
| Warpinator | "Waiting for two-way connection"; tooltip on the overview button "Waiting for %s to complete the connection." Separate states: Connecting, Online, Offline, "Unable to connect" | None; the tooltip names the other computer |
| Warpinator, transfer | "Waiting for approval" / "Waiting for your approval" | Says whose turn it is |
| KDE Connect | "Pair requested" + the key, with a busy indicator | None in the text; the key is there to compare (inference). Android menu has "Cancel pairing" |
| LocalSend | "Waiting for response…" with a cancel button | None |
| Tailscale Android | "Admin approval required" | "This device must be approved by an administrator before it can connect to the tailnet." + a button to open the admin console |
| Syncthing | No waiting state. A device that has not accepted shows "Disconnected (Unused)" or "Disconnected", with Last seen "Never" | Not on the row. The share-ID message tells the other person: "add a new remote device on your end with this ID:" |

Sources: Warpinator [status label](https://github.com/linuxmint/warpinator/blob/ec4983883021bc989f9ddd416810a0c8f4f14947/src/warpinator.py#L1141), [tooltip](https://github.com/linuxmint/warpinator/blob/ec4983883021bc989f9ddd416810a0c8f4f14947/src/warpinator.py#L403), [transfer](https://github.com/linuxmint/warpinator/blob/ec4983883021bc989f9ddd416810a0c8f4f14947/src/warpinator.py#L157). KDE [device page](https://github.com/KDE/kdeconnect-kde/blob/86a3f6b6bdb108e59eaeaff861e35564f4365109/app/qml/DevicePage.qml#L336), [cancel](https://github.com/KDE/kdeconnect-android/blob/6a9aaf53a7a416d42de98c3661e1365fa5d74105/src/main/java/org/kde/kdeconnect/ui/DeviceFragment.kt#L163). LocalSend [string](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/assets/i18n/en.json#L265), [page](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/send_page.dart#L173). Tailscale [strings](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/res/values/strings.xml#L78), [screen](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/java/com/tailscale/ipn/ui/view/MainView.kt#L538). Syncthing [status words](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/core/syncthingController.js#L1296), [share text](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/assets/lang/lang-en.json#L480).

Note: Tailscale's text is on the waiting device's own main screen, not on a row about another device.

## 5. App language

**Verdict: basis found** for a settings page. **Split** on when it applies.

| Product | Where | Applies |
|---|---|---|
| Chrome (Windows only) | Settings > Languages, its own page; three-dot menu of a language: "Display Google Chrome in this language" | After a restart. A Restart button appears in that language's row |
| PowerToys | Settings > General, group Appearance & behavior; drop-down. "PowerToys matches your Windows language by default" | After a restart. An info bar opens: "Restart PowerToys to apply language changes" + Restart |
| VS Code | Not a settings page: Command Palette, "Configure Display Language" | After a restart. Dialog "Restart {0} to switch to {1}?" + Restart |
| Windows | Time & language > Language & region | After signing out. A message with a Sign out button |
| Slack | Preferences > Language & region; drop-down | Not stated |
| opencode | Settings > Preferences; a row with a drop-down | No restart step seen in the source; the UI reads the current locale when it draws (inference: at once) |
| LocalSend | Settings, General group; opens a language list | At once |
| Syncthing | Drop-down in the top bar, not in settings | At once |
| Discord | User Settings > Language (search excerpt of the official article; the page did not load) | Third-party sources conflict (unverified) |

Shared by every restart product above: a button that restarts or signs out sits next to the message.

Sources: Chrome [language row](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/settings/languages_page/languages_page.html.ts#L49), [help](https://support.google.com/chrome/answer/173424?hl=en). PowerToys [General page](https://github.com/microsoft/PowerToys/blob/bc4e1883ba70751c937d0da3dc10166436ded72b/src/settings-ui/Settings.UI/SettingsXAML/Views/GeneralPage.xaml#L181), [strings](https://github.com/microsoft/PowerToys/blob/bc4e1883ba70751c937d0da3dc10166436ded72b/src/settings-ui/Settings.UI/Strings/en-us/Resources.resw#L5691). VS Code [restart dialog](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/services/localization/electron-browser/localeService.ts#L142), [display language](https://code.visualstudio.com/docs/configure/locales). [Windows](https://support.microsoft.com/en-us/windows/hardware/input-devices/manage-the-language-and-keyboard-input-layout-settings-in-windows). [Slack](https://slack.com/help/articles/215058658-Manage-your-language-preferences). opencode [language row](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/features/settings/src/pages/general.rs#L120). LocalSend [settings row](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/tabs/settings_tab.dart#L88), [language page](https://github.com/localsend/localsend/blob/0ec50e5829e8cdb3e8b53379b25edccbdb42f47d/app/lib/pages/language_page.dart#L37). Syncthing [top bar](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/index.html#L88), [directive](https://github.com/syncthing/syncthing/blob/738262989860d2d51c46edaff31aa700831704db/gui/default/syncthing/core/languageSelectDirective.js#L55).

## 6. Creating an agent or session

**Verdict: basis found.** No product read has a "create without starting" button. Two shapes exist:

- **Chat apps:** "New" opens an empty composer; sending the first message creates and starts the session. Unsent text is kept as a draft in Zed and opencode.
- **Apps that run a CLI or a workspace:** creating starts it.

| Product | What "new" does |
|---|---|
| Claude Code desktop | Choose environment, folder, model and permission mode, type, press Enter |
| Codex (ChatGPT desktop app) | Choose where to work, then "Send your first message" |
| goose | The session is created when the first message is submitted on the home page |
| opencode | Opens a draft tab; the prompt launches the session. Drafts with text get their own sidebar section |
| Zed | New thread opens at once. Empty drafts are kept only while active; drafts with text stay in the list |
| Vibe Kanban | One call, `createAndStart`. Docs: worktree, branch, "Agent session starts" |
| claude-squad | `n` asks for a name, then starts the program. `N` asks for a prompt and branch first, then starts. A session can be paused later (`c`) and resumed (`r`) |
| Conductor | Creates a workspace first; you then start a chat in it |
| Cursor | Not established. The Agents Window docs address redirected to docs.grok.com, which shows "New Chat" but does not say when a run starts |

Sources: [Claude Code desktop](https://code.claude.com/docs/en/desktop), [ChatGPT desktop app](https://learn.chatgpt.com/docs/app.md), goose [Hub.tsx](https://github.com/block/goose/blob/250d77def390b48065d22aa8841e1404361b69d8/ui/desktop/src/components/Hub.tsx#L164), opencode [draft page](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/shell/view/draft.rs#L75), [drafts section](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/shell/navigation/drafts.rs#L265), Zed [sidebar.rs](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/sidebar/src/sidebar.rs#L1940), Vibe Kanban [useCreateWorkspace.ts](https://github.com/BloopAI/vibe-kanban/blob/09576b3e6589abe3ee11d090fc1abd506bc39272/packages/web-core/src/shared/hooks/useCreateWorkspace.ts#L19), [docs](https://vibekanban.com/docs/workspaces/creating-workspaces), claude-squad [help.go](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/app/help.go#L43), [app.go](https://github.com/smtg-ai/claude-squad/blob/070eb9387cda2be2e64aa1a32ee81be160c457a1/app/app.go#L420), [Conductor](https://www.conductor.build/docs/first-workspace), [Agents Window](https://docs.grok.com/build/agents-window/agent/agents-window).

Limit: absence was judged from the creation code and docs pages read, not from every menu. The nearest things to "not started" are a draft, a Conductor workspace without a chat, and a paused claude-squad session.

## 7. Several hosts in one list

**Verdict: basis found** that an offline host stays listed with a status. **Split** on the grouping key.

| Product | Grouping | Offline host |
|---|---|---|
| opencode desktop, Home | By server, then projects. Used only when more than one server is listed, or one is signing in | Header row at 60% opacity, 6 px red dot. Other marks: green healthy, faint unknown, lock for sign-in, spinner connecting, warning incompatible |
| VS Code, Remote Environments (Agents window) | "This computer" above "Other environments", a table. Default: no grouping, sorted by status; can group by Type or Status | Stays listed as "Offline"; connected and available ones come first. Columns include Last Activity |
| VS Code, phone host picker | "Your computers" under a heading | "Offline · Tap to reconnect" |
| VS Code, Remote Explorer | By remote type (SSH, tunnels) | Offline look not found (the extensions are closed source). In a connected window: "Reconnecting to {0}...", then "Disconnected from {0}" |
| Portainer | Cards on Home, "grouped" view; filter by Group, Platform or Health | Card stays, red badge "Down" beside the name ("Up" or "Heartbeat" otherwise) |
| Zed | Threads grouped by project, not host; a server icon with tooltip "Remote Project" marks a remote one | Title bar: "Lost connection to {host}. Reconnecting...", "Disconnected from {host}". Window dialog "Disconnected" + Reconnect, Close Window |
| Tailscale Android | By owner, plus pinned devices | Not established. The admin console filters by "Currently connected" / "Not currently connected" and last seen |
| Docker Desktop | No multi-host list found; remote engines are Docker CLI contexts | n/a |

Sources: opencode [server groups](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/shell/view/home/servers.rs#L19), [marks](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/workspace/servers/indicator.rs#L1). VS Code [Remote Environments help text](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/sessions/contrib/providers/remoteAgentHost/electron-browser/remotes.contribution.ts#L190), [phone picker](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/sessions/contrib/providers/remoteAgentHost/browser/mobileHostPickerSheet.ts#L38), [status bar](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/remote/browser/remoteIndicator.ts#L512), [Remote SSH](https://code.visualstudio.com/docs/remote/ssh). Portainer [Home](https://docs.portainer.io/user/home), [badge](https://github.com/portainer/portainer/blob/8c2f7164747030c85ad0e183810e32e4cea38861/app/react/components/EnvironmentStatusBadge.tsx#L13). Zed [icon](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/sidebar/src/sidebar.rs#L2491), [title bar](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/title_bar/src/title_bar.rs#L651), [dialog](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/recent_projects/src/disconnected_overlay.rs#L152), [Parallel Agents](https://zed.dev/docs/ai/parallel-agents). Tailscale [peer sections](https://github.com/tailscale/tailscale-android/blob/e2465cc6d288e5c556feb44a556804799be7849e/android/src/main/java/com/tailscale/ipn/ui/view/MainView.kt#L974), [filters](https://tailscale.com/docs/features/access-control/device-management/how-to/filter). [Docker contexts](https://docs.docker.com/engine/manage-resources/contexts/).

Not found: what happens to the agents or projects under an offline host in opencode and VS Code (kept, greyed or removed).

## 8. Chrome's own look, dark theme

**Verdict: basis found.** Two colour columns: **stable** = palette with #1f1f1f (Chrome 159); **new** = palette on by default from the beta read (161). Values marked * were flattened for this report. "Native" is Chrome's own window UI; "WebUI" is its settings pages. Trunk also has a "2027 refresh" of WebUI parts; for settings pages it is [off by default](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/ui_features.cc#L132).

| Part | Shape and size | Stable | New |
|---|---|---|---|
| Context menu, native | radius 12; padding 12 top and bottom; rows about 28 high, full-width hover without radius; 20 at the sides; icon 16, gap 12; separator block 17 with a 1 px line; no border; shadow | fill #1f1f1f, text #e3e3e3, hover #363635*, line #5e5e5e, shortcut #c7c7c7 | #191b1f, #dadbe5, #303236*, #4e5059, #c2c3cc |
| Row menu, WebUI (`cr-action-menu`) | min width 128; radius 4 (refresh 12); padding 8 (12); rows min 32 high, padding 8 24 (28 high, 4 16); no border; shadow `0 1px 2px` 30% + `0 2px 6px 2px` 15% black | same menu colours; hover token `state-hover` | same tokens |
| Three-dot button | `cr-icon-button`: 32 round, icon 20; hover fills the circle; at the right end of the row | icon #9aa0a6 | #9aa0a6 |
| Tooltip, native | 1 px border in the text colour; padding 4 8 5 8 including the border; no radius set in the view; shows after 500 ms, hides after 10 s | fill #1f1f1f, text and border #cacaca* | #191b1f, #c1c2cb* |
| Toast, native | pill, 48 high; icon 20; left padding 12; action button 36 high; text to button 16; in 300 ms, out 150 ms; 4 s, or 8 s with an action | fill #ecf3fe, text #1f1f1f, button #0b57d0 | fill #ecf3fe, text #191b1f, button #0b57d0 |
| Toast, WebUI (`cr-toast`) | radius 8; min height 52; width 288 to 568; padding 0 16; bottom left, margin 24; 300 ms | fill #e3e3e3, text #1f1f1f, button #0b57d0 | #dadbe5, #191b1f, #0b57d0 |
| Infobar | full width, 56 high; side margin 16; icon to text 12; button padding 8 12; default button filled, others tonal; close button | fill #3c3c3c, text #e3e3e3, icons #c7c7c7 | #363840, #dadbe5, #c2c3cc |
| Text field error, WebUI | label, 2 px underline, caret, icons and message turn red; fill unchanged. Message 11/16, margin 4 10, **space reserved even without an error** | #f2b8b5 on fill #444746 | #f2b8b5 on #44474e |
| Text field error, native | border in the error colour | #f2b8b5 | #f2b8b5 |
| Disabled button | filled and tonal: fill on-surface 12%, no border, text on-surface 38%. Outlined: 1 px border 12%, no fill. No pointer events | #363636* fill; text over it #777777* | #303236* fill |
| Checkbox | 16 box, 2 px border, radius 2; text 20 to the right; 32 round hover | border #8e918f; checked fill #a8c7fa, tick #062e6f | border #8e9099; rest unchanged |
| Spinner | WebUI 28; native default 16, in a button 20 | WebUI #8ab4f8; native #a8c7fa | same |
| Progress bar, WebUI | 4 high; indeterminate cycle 2 s | default fill #34a853, track #dadce0 (no dark variant) | same |
| Empty list text | one normal row (min 48 high) in the secondary colour, no icon | #c7c7c7 (CSS fallback #c4c7c5) | #c2c3cc |

**Button while an action runs.** Two forms:

1. Settings dialogs (reset, import, clear browsing data): both Cancel and the action button are disabled, and a 28 px spinner appears to the left of the buttons. The label does not change in the reset dialog.
2. Native `MdTextButtonWithSpinner`: a 20 px spinner inside the button, 8 px before the label, which stays.

Apple describes the second form too: a button can show an activity indicator and change its label, "Checkout" to "Checking out…" ([buttons](https://developer.apple.com/design/human-interface-guidelines/buttons)).

**Checkbox in a dialog.** In the reset dialog it sits in the footer, below the buttons, already checked, for the side choice of sending feedback. In the import and clear-data dialogs the checkboxes are the content.

**Empty list wording.** Two patterns: "No sites added" / "No languages added", and "Saved addresses will appear here".

Sources, native: [menu_config.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/menu/menu_config.cc#L93), [menu_config.h](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/menu/menu_config.h#L57), [Chrome's context menu spec](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/agents/projects/chrome-design-system/skills/chrome-components/references/component-specs/Desktop/ContextMenu_Spec.md), [corner radii](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/layout/layout_provider.cc#L206), [tooltip view](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/corewm/tooltip_view_aura.cc#L25), [tooltip delays](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/corewm/tooltip_controller.cc#L34), [toast_view.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/toasts/toast_view.cc#L50), [toast times](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/toasts/toast_controller.h#L143), [toast and infobar sizes](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/views/chrome_layout_provider.cc#L183), [confirm_infobar.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/views/infobars/confirm_infobar.cc#L107), [spinner button](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/button/md_text_button_with_spinner.cc#L26), [progress and spinner spec](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/agents/projects/chrome-design-system/skills/chrome-components/references/component-specs/Desktop/ProgressLoader_Spec.md).

Sources, WebUI: [cr_action_menu.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_action_menu/cr_action_menu.css#L32), [cr_icon_button.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_icon_button/cr_icon_button.css#L14), [cr_toast.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_toast/cr_toast.css#L22), [cr_input.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_input/cr_input.css#L87), [text field spec](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/agents/projects/chrome-design-system/skills/chrome-components/references/component-specs/Desktop/TextFields_Spec.md#L229), [cr_button.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_button/cr_button.css#L161), [cr_checkbox.css](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_checkbox/cr_checkbox.css#L20), [spinner](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_spinner_style_lit.css), [progress](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/webui/resources/cr_elements/cr_progress/cr_progress.css), [reset dialog](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/settings/reset_page/reset_profile_dialog.html.ts#L29), [import dialog](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/settings/people_page/import_data_dialog.html.ts#L73), [clear data dialog](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/settings/clear_browsing_data_dialog/clear_browsing_data_dialog.html.ts#L63), [empty site list](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/resources/settings/site_settings/site_list.html.ts#L53), [strings](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/app/settings_strings.grdp#L643).

Sources, colours: [raw palette](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/ref_color_mixer.cc#L90), [roles](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/sys_color_mixer.cc#L150), [parts](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/material_ui_color_mixer.cc#L110), [tooltip mix](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/color/ui_color_mixer.cc#L274), [infobar](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/color/material_chrome_color_mixer.cc#L444).

Cautions:

- Sizes were read from trunk, not from the 159 tag. Only the palette flag was checked at both release tags.
- Row height of the native menu depends on the font. On Windows the menu uses the system menu font and separator spacing is 5 above, 7 below ([menu_config_win.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/ui/views/controls/menu/menu_config_win.cc#L16)).
- The tooltip colour assumes the window background equals the surface colour (unverified).
- Disabled menu item colour is contrast-adjusted at run time and was not computed.
- Chromium's own token document says the new palette is off by default. The feature definition at the same commit says on; this report follows the definition.

### Tree rows, tables and chat: VS Code (Dark 2026)

| Part | Values |
|---|---|
| Tree row | 22 high, indent 8 per level, arrow box 16 (glyph 10), guide lines shown on hover only |
| Row colours | text #bfbfbf; hover white 8%; selected and focused list white 13% with #ededed text; selected but unfocused list #2c2d2e; focus outline #3994bc at 70%; error text #f48771; side bar #191a1b, border #2a2b2c |
| Table | Ports table: rows and header 22; header bold; cells cut with an ellipsis; odd rows tinted with the text colour at 4%; column lines #cccccc at 13% |
| Chat | content max 950 wide; message padding 12 16; user bubble white 7%, hover 13%; avatar 24 round; the message toolbar shows on hover or focus; secondary text 0.923 em in #8c8c8c |

Sources: [row height](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/files/browser/views/explorerViewer.ts#L80), [indent and guides](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/platform/list/browser/listService.ts#L1423), [tree.css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/base/browser/ui/tree/media/tree.css#L45), [2026-dark.json](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/extensions/theme-defaults/themes/2026-dark.json#L57), [table colours](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/platform/theme/common/colors/listColors.ts#L141), [ports table](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/remote/browser/portsTable.ts#L26), [table.css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/base/browser/ui/table/table.css#L29), [chat.css](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/contrib/chat/browser/widget/media/chat.css#L184).

## 9. Settings button placement

**Verdict: basis found** for an entry at the right end of the top bars that opens a menu holding Settings. **Split** for a bare gear in the title bar: Warp has one in some states, VS Code in some layouts.

| Product | Place | Form |
|---|---|---|
| Chrome | Not in the tab strip. Toolbar below it, right end, after the profile picture | Three-dot menu; Settings is near its end |
| Edge | Beside the address bar (position from the menu's name in the help page; exact place unverified) | "Settings and more" menu |
| VS Code | Default: with the accounts icon at the end of the side activity bar. If the activity bar is set to top or bottom: title bar, right-hand actions, last | "Manage" button that opens a menu |
| Windows Terminal | Tab strip in the title bar: inside the drop-down of the new-tab button, below the profiles | Menu item, then command palette and About |
| Zed | Title bar, right end | User menu (picture or down arrow) with Settings |
| Warp | Tab bar, right end, after the other buttons | Profile picture if that feature is on (a gear icon when signed out), otherwise a settings button |
| opencode | Title bar holds the app menu, then Home, Search, Automations, tabs and +. Settings is in the list at the foot of Home's project panel | Labelled row |

Sources: Chrome [toolbar_view.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/views/toolbar/toolbar_view.cc#L645), [app_menu_model.cc](https://github.com/chromium/chromium/blob/7795fd360b45c01efb84d41287f259d6d1fa148d/chrome/browser/ui/toolbar/app_menu_model.cc#L2578). [Edge](https://support.microsoft.com/en-us/edge/add-turn-off-or-remove-extensions-in-microsoft-edge). VS Code [title bar rule](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/browser/parts/titlebar/titlebarPart.ts#L953), [order](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/browser/parts/titlebar/titlebarPart.ts#L808), [activity bar](https://github.com/microsoft/vscode/blob/4b2e229d9eecadaab4b4c2825906a0c2a4ae8f68/src/vs/workbench/browser/parts/activitybar/activitybarPart.ts#L610). Windows Terminal [TerminalPage.cpp](https://github.com/microsoft/terminal/blob/105bb39c99541ebe0e3a52ba4e8815b6d2bac2b9/src/cascadia/TerminalApp/TerminalPage.cpp#L1054). Zed [user menu](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/title_bar/src/title_bar.rs#L1235), [Settings entry](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/crates/title_bar/src/title_bar.rs#L1404). Warp [right-side controls](https://github.com/warpdotdev/Warp/blob/1ee63fe1878495b0a28875e95e1531d5cbb349a5/app/src/workspace/view.rs#L21603), [avatar](https://github.com/warpdotdev/Warp/blob/1ee63fe1878495b0a28875e95e1531d5cbb349a5/app/src/workspace/view.rs#L21940). opencode [title bar](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/shell/view/titlebar.rs#L161), [Home list](https://github.com/anomalyco/opencode/blob/e5388c77b1b81c32b6950a67f4f9b8d7254b1e57/packages/desktop/apps/desktop/src/shell/view/home/projects.rs#L74).

Note: a comment at the top of opencode's title bar file also lists Settings among the title bar buttons; the code read builds only Home, Search and Automations.

## Overall gaps

- No app was run and no screenshots were compared.
- The Discord and Parsec support sites did not load; Steam's help page returned no text.
- Closed-source interfaces (Tailscale desktop, VS Code remote extensions, Cursor, Codex, Edge, Slack) are covered only as far as their official pages go.
- The Android source is a public mirror and may lag behind shipped Android.
