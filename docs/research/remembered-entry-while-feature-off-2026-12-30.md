# A remembered device or network while its feature is off: edit and remove (2026-12-30)

- **Status:** light survey, 1 research worker, no cross review. Main opened two of the sources again (ChromeOS known networks' menu, Moonlight's PC menu) and they say what is written here.
- **Trigger:** the user on the S100 result page, on [Edit…] being off while the switch is off: 「이거 관행이 이대로인지 확인해보고 맞으면 그냥 ㄱ 해.」
- **Decision:** it was not the convention: Edit stays usable, like Copy ID and Remove (ui-rules R55, ADR-0586 decision 5).

## Answer

1. **Edit while the feature is off: yes, wherever the remembered list stays visible.** All four such UIs read here (Android Wi-Fi, ChromeOS Wi-Fi, KDE desktop, nm-connection-editor) keep edit working.
2. **Remove while off: yes, in the same four.** The other pages read take the whole list away, so neither action is reachable.
3. **Unusable menu item: guidelines split by menu type.** Regular menus grey it. For context menus, Apple and Microsoft say hide it, but Microsoft names Rename and Delete as items to keep and disable.

**Greying Edit… while Remove… works goes against what products do.** I found no product that does this for a feature-wide switch. Products either keep both working or make both unreachable. Name and address are stored data, and the products that keep the list treat them that way. The one greyed precedent is the already-known PowerToys, which greys the whole device group, not Edit alone.

"Certain" means I read the source on its main/master branch. Nothing was run.

### Feature-wide switch off (close match)

| Product | Feature-wide off? | Edit | Remove | Link | Confidence |
|---|---|---|---|---|---|
| **Android Wi-Fi**, Saved networks → details | Yes | **Works.** The edit item depends only on `isSaved()`. With Wi-Fi off, only scan results are cleared | **Works.** `canForget()` only needs a saved config | [WifiNetworkDetailsFragment, `onCreateOptionsMenu` 212, `isEditable` 355](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/wifi/details/WifiNetworkDetailsFragment.java); [`canModifyNetwork` 893, `canForgetNetwork` 901](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/wifi/details2/WifiDetailPreferenceController2.java); [SavedNetworkTracker, `conditionallyUpdateScanResults` ~432](https://android.googlesource.com/platform/frameworks/opt/net/wifi/+/refs/heads/main/libs/WifiTrackerLib/src/com/android/wifitrackerlib/SavedNetworkTracker.java) | Certain |
| **ChromeOS Wi-Fi**, Known networks **⋮ menu** (closest UI match) | Yes | **Works.** The menu has add/remove preferred with no off check. The details page has Configure; its page-wide disable applies only to cellular | **Works.** Forget is greyed only for policy-managed networks | [⋮ menu 89–102](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/browser/resources/ash/settings/internet_page/internet_known_networks_subpage.html); [`enableForget_` 317](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/browser/resources/ash/settings/internet_page/internet_known_networks_subpage.ts); [`disableForget_`, `disableConfigure_` ~1377](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/browser/resources/ash/settings/internet_page/internet_detail_subpage.ts); [`shouldDisallowNetworkModifications` 212](https://raw.githubusercontent.com/chromium/chromium/main/ash/webui/common/resources/network/cellular_utils.js) | Certain (no off check in the UI); likely (list still fills: [saved services are kept, `OnEndpointRemoved` 524](https://chromium.googlesource.com/chromiumos/platform2/+/refs/heads/main/shill/wifi/wifi_provider.cc)) |
| **KDE desktop**, Connections page | Yes | **Works.** A click opens the editor; no networking or Wi-Fi check | **Works.** Same. Only Connect is greyed, with a tooltip | [ConnectionItem.qml 40–104](https://invent.kde.org/plasma/plasma-nm/-/raw/master/kcms/kcm_connections_qml/ui/ConnectionItem.qml) | Certain (QML); likely (list contents while off) |
| **nm-connection-editor** (NetworkManager) | Yes | **Works.** Blocked only for a read-only connection | **Works.** Same condition | [nm-connection-list.c 440–460](https://gitlab.gnome.org/GNOME/network-manager-applet/-/raw/main/src/connection-editor/nm-connection-list.c) | Certain (no off check in this file) |
| **GNOME Wi-Fi** | Yes | Unreachable: page replaced by "Wi-Fi Off / Turn on to use Wi-Fi" | Unreachable | [`check_main_stack_page` 273](https://gitlab.gnome.org/GNOME/gnome-control-center/-/raw/main/panels/network/cc-wifi-panel.c) | Certain |
| **GNOME Bluetooth** | Yes | Unreachable: "Bluetooth Turned Off" page | Unreachable | [cc-bluetooth-panel.c 125–157](https://gitlab.gnome.org/GNOME/gnome-control-center/-/raw/main/panels/bluetooth/cc-bluetooth-panel.c) | Certain |
| **KDE mobile Wi-Fi** | Yes | Unreachable: saved list hidden | Unreachable | [main.qml, `savedCard` 109](https://invent.kde.org/plasma/plasma-nm/-/raw/master/kcms/kcm_wifi_mobile/ui/main.qml) | Certain |
| **Android Bluetooth** device details | Yes | Unreachable: page closes when Bluetooth goes off | Unreachable | [`onBluetoothStateChanged` 116](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/bluetooth/BluetoothDeviceDetailsFragment.java) | Certain |
| **ChromeOS Bluetooth** device details | Yes | Unreachable: page goes back once the device leaves the list | Unreachable | [`onSystemPropertiesOrDeviceIdChanged_` 162](https://chromium.googlesource.com/chromium/src/+/refs/heads/main/chrome/browser/resources/ash/settings/os_bluetooth_page/os_bluetooth_device_detail_subpage.ts) | Certain |

### Only this one device or tunnel is not connected (weaker match)

| Product | Feature-wide off? | Edit | Remove | Link | Confidence |
|---|---|---|---|---|---|
| **Moonlight** | No, PC offline | **Works** (Rename PC) | **Works** (Delete PC). View All Apps, which needs the PC online, is **hidden** | [PcView.qml 178–235](https://raw.githubusercontent.com/moonlight-stream/moonlight-qt/master/app/gui/PcView.qml) | Certain |
| **WireGuard for Windows** | No, per tunnel | **Works**; enabled by selection only | **Works** | [tunnelspage.go 255–259, `onEditTunnel` 456](https://raw.githubusercontent.com/WireGuard/wireguard-windows/master/ui/tunnelspage.go) | Certain |
| **RustDesk** recent peers | No, peer offline | **Rename offered** with no online check | **Offered** | [peer_card.dart, `_buildMenuItems` ~1083](https://raw.githubusercontent.com/rustdesk/rustdesk/master/flutter/lib/common/widgets/peer_card.dart) | Certain |
| **Windows App** (Remote Desktop) | No such switch described | Edit in the card's "…" menu | Delete in the same menu | [Device actions](https://learn.microsoft.com/en-us/windows-app/device-actions?tabs=windows) | Likely (docs; no condition stated) |

### Greyed or hidden: exact text

- **Microsoft, menus:** "Disable menu items that don't apply to the current context, instead of removing them." ([Presentation](https://learn.microsoft.com/en-us/windows/win32/uxguide/cmd-menus#presentation))
- **Microsoft, context menus:** "Remove rather than disable context menu items that don't apply to the current context." The exception is to disable them "if there is a reasonable expectation for them to be available: Always have the relevant standard context menu commands, such as Cut, Copy, Paste, Delete, and Rename." ([Context menus](https://learn.microsoft.com/en-us/windows/win32/uxguide/cmd-menus#context-menus))
- **Apple, menus:** "Show people when a menu item is unavailable. An unavailable menu item often appears dimmed and doesn't respond to interactions." ([Menus](https://developer.apple.com/design/human-interface-guidelines/menus))
- **Apple, context menus:** "Hide unavailable menu items, don't dim them." In macOS, Cut, Copy and Paste are the exceptions. ([Context menus](https://developer.apple.com/design/human-interface-guidelines/context-menus))
- **Material 1** (old version): "Displaying actions as disabled, rather than removing them, lets the user know they exist under the right conditions." It also says items "irrelevant to the current context may be removed". ([Menus](https://m1.material.io/components/menus.html))
- **GNOME HIG:** the [Menus page](https://developer.gnome.org/hig/patterns/controls/menus.html) says nothing about unavailable items.

If Edit really could not be used, greying a rename-type item fits Microsoft and Material 1. Whether a ⋮ button counts as a regular or a context menu is my open reading, not something these pages settle. The product evidence questions whether Edit should be unavailable at all.

### Not found

- **Windows 11 Wi-Fi:** docs describe [Manage known networks](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/essential-network-settings-and-tasks-in-windows) and editing IP settings there, but not the Wi-Fi-off state.
- **Windows 11 Bluetooth:** the pages I tried returned 404.
- **macOS:** Apple describes [forgetting a network](https://support.apple.com/en-us/102480), but not with Wi-Fi off.
- **Tailscale:** the [remove page](https://tailscale.com/kb/1260/remove-device) puts Remove in the admin console, separate from the local client. The disconnected state is not addressed in what I read.
- **Material 2 and 3 menu pages:** they need JavaScript and returned no text. A search summary says both prefer disabled, but I did not verify that.
- **Not checked:** Parsec, OpenVPN.
