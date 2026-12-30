# A settings page whose main switch is off: Google and Microsoft (2026-12-30)

- **Status:** light survey, 1 research worker, no cross review. Main opened three of the sources again (ChromeOS multidevice, ChromeOS device cache, the Android settings pattern) and they say what is written here.
- **Trigger:** T-377, the user asked for the convention at Google or Microsoft (「연결 끄는건 관행으로 확인해봐. 구글이나 마소」), then 「실제 제품대로 해봐. 니말대로 회색 + 묶음마다가 좋다고 생각되면 그것도 나쁘지 않은듯.」
- **Decision:** the products split, so grey with one reason line per group stands (S100 TRD A4). PCs nearby is emptied and says why in its box, as every product read removes a found-nearby list.
- "The draft" below is that TRD section.

## Answer

**Google and Microsoft do not agree with each other, and Google is split internally.**
- **Google:** lists of devices or networks disappear when the feature is off, on all four Bluetooth and Wi-Fi pages read. Options vary: ChromeOS "multidevice" (the closest match) keeps every option visible and greyed, while hotspot options on Android and ChromeOS stay fully editable.
- **Microsoft:** the written guidance is to grey and explain why. PowerToys Mouse Without Borders greys every group with no words. For Windows 11 Settings, only Mobile hotspot could be settled from documents.
- **Where the draft fits:** visible, greyed options with readable values match ChromeOS multidevice, PowerToys and both companies' guidelines. Remove while off matches ChromeOS multidevice ("forget phone").
- **Where it departs:**
  - A greyed list of remembered devices has no Google precedent here. Google empties it; only PowerToys greys its device group.
  - Greying a found-nearby list also has no precedent here; every one read is removed.
  - One reason line per greyed group is ours. Google's text guidance asks for "a brief explanation", Microsoft's asks for it on each card, and the products show one page line or none.

Links are to main-branch files. "Certain" means I read source or a first-party page; nothing was run.

### Products

| Product | When off | Reason text (exact) and place | Remembered devices | Link | Confidence |
|---|---|---|---|---|---|
| **ChromeOS multidevice** (phone link, main switch) | **Greyed.** Items stay; each toggle is disabled, still showing its own value | None. Items keep their normal summaries | **Forget button has no disabled condition**, so it works while off | [isFeatureStateEditable, 178](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/multidevice_page/multidevice_feature_mixin.ts), [forget button, 198](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/multidevice_page/multidevice_page.html) | Certain |
| **ChromeOS Nearby Share** | **Split by hardware.** If the device supports the "nearby is sharing" notification: rows stay, values readable, edit buttons disabled. If not: all hidden | None. The help block is hidden too | No device list | [html, 76–227](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/nearby_share_page/nearby_share_subpage.html), [shouldShowSubpageContent_, 446](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/nearby_share_page/nearby_share_subpage.ts) | Certain |
| **ChromeOS Bluetooth** | **List emptied; Fast Pair toggle greyed.** It also shows "off" while its saved value is kept | No reason; the generic "no devices" line appears (wording not found) | Not reachable. Code comment: "ensure that the UI does not show a list of devices when the toggle is off" | [device_cache.cc, 19–32](https://raw.githubusercontent.com/chromium/chromium/main/chromeos/ash/services/bluetooth_config/device_cache.cc), [Fast Pair, 50–75](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/os_bluetooth_page/settings_fast_pair_toggle.ts) | Certain |
| **ChromeOS Wi-Fi** | **Found networks and Add hidden** | None | "Known networks" row stays. Forget there has no off check; that the list still fills while off is likely | [html, 93–121](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/internet_page/internet_subpage.html) | Certain (row) |
| **ChromeOS hotspot** | **Usable.** Name, Configure and auto-off stay; only the connected-device count is hidden | None | None | [html, 32–66](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/ash/settings/internet_page/hotspot_subpage.html) | Certain |
| **Android Bluetooth** | Device name **hidden**; "Pair new device" and "Automatically turn on tomorrow" **usable** | Pair row: "Bluetooth will turn on to pair". Footer: "When Bluetooth is turned on, your device can communicate with other nearby Bluetooth devices" (variants exist; the footer is not off-only) | Not on this page | [layout](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/res/xml/bluetooth_screen.xml), [updateText, 136](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/bluetooth/BluetoothSwitchPreferenceController.java) | Certain |
| **Android Connected devices** (no main switch of its own) | Bluetooth rows under "Saved devices" **removed**; "See all" and "Pair new device" stay **usable** | "See all": "Bluetooth will turn on". Page footer: "Turn on Bluetooth to connect to other devices." | Only through "See all", which **turns Bluetooth on** | [updatePreferenceGroup, 172–228](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/connecteddevice/PreviouslyConnectedDevicePreferenceController.java), [enableBluetoothIfNecessary, 82](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/connecteddevice/PreviouslyConnectedDeviceDashboardFragment.java), [strings, 239, 293, 13013](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/res/values/strings.xml) | Certain |
| **Android Internet (Wi-Fi)** | **Found networks and Add hidden**; "Network preferences" stays | No reason. A footer appears only if background scanning is on ("…can still scan for Wi‑Fi networks at any time, even when Wi‑Fi is off…") | "Saved networks" row stays; the page does nothing on a Wi-Fi state change. Forget while off is likely | [880–887, 1131–1147](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/network/NetworkProviderSettings.java) | Certain (row) |
| **Android hotspot** | **Usable.** Name, password, security and speed can be edited; an edit is saved, and a restart happens only if the hotspot is on | None found | None | [setSoftApConfiguration, 188; restartTetheringIfNeeded, 592](https://android.googlesource.com/platform/packages/apps/Settings/+/refs/heads/main/src/com/android/settings/wifi/repository/WifiHotspotRepository.java) | Certain |
| **Chrome sync types** (off by company policy, not a user switch) | **Split.** Account page: greyed. Older sync page: leaves the page | "Managed by your organization", once above the toggles | None | [398–465](https://raw.githubusercontent.com/chromium/chromium/main/chrome/browser/resources/settings/people_page/sync_controls.ts) | Certain |
| **PowerToys Mouse Without Borders** | **Greyed**, every group | None for "off" | Whole device group greyed | [XAML, 47, 136, 268](https://raw.githubusercontent.com/microsoft/PowerToys/main/src/settings-ui/Settings.UI/SettingsXAML/Views/MouseWithoutBordersPage.xaml) | Certain |
| **Windows 11 Mobile hotspot** | **Usable.** The steps edit name, password and band before "Turn on the Mobile hotspot toggle" | Not stated | Not stated | [support page](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/use-your-windows-device-as-a-mobile-hotspot) | Likely (docs only) |
| **Windows 11 Nearby sharing** | Not stated. The page describes choosing which devices, not a main switch | Not stated | No list described | [support page](https://support.microsoft.com/en-us/windows/experience/connectivity-networking/share-things-with-nearby-devices-in-windows) | Docs only |
| **Windows 11 Remote Desktop** | Not stated. Docs turn it on first, then choose users | Not stated | Not stated | [Learn page](https://learn.microsoft.com/en-us/windows-server/remote/remote-desktop-services/remotepc/remote-desktop-allow-access) | Off state unknown |

**Options that also serve another feature (d):** there is little direct evidence.
- ChromeOS Nearby Share keeps its "devices nearby are sharing" notification toggle and the manage-contacts link usable while off.
- Android keeps "Network preferences" usable.
- No case was found of a shared option inside an otherwise greyed group.

### Guidelines

- **Google, [Android settings pattern](https://developer.android.com/design/ui/mobile/guides/patterns/settings), "Dependency":** "Place a dependent setting below the setting on which it depends, with a brief explanation of why the dependent setting is unavailable. … Disabling the parent switch disables the dependent controls."
- **Google, [AOSP settings guidelines](https://source.android.com/docs/core/settings/settings-guidelines), "Main setting":** "Using the main setting to disable the feature disables all other related settings." Android's own Bluetooth, Wi-Fi and hotspot pages do not follow this literally.
- **Microsoft, [app settings](https://learn.microsoft.com/en-us/windows/apps/design/app-settings/guidelines-for-app-settings):**
  - "If some settings aren't relevant in a certain context, disable the SettingsCard by setting IsEnabled to false."
  - "Use the Description property of SettingsCard to explain why the setting is unavailable."
- **Microsoft, [Win32 property windows](https://learn.microsoft.com/en-us/windows/win32/uxguide/win-property-win):** for a tab that doesn't apply but that users might expect to: "Disable the controls on the page. Include text explaining why the controls are disabled." This is one text for the page, the nearest support for a line per group rather than per row.
- **Microsoft, [Win32 check boxes](https://learn.microsoft.com/en-us/windows/win32/uxguide/ctrl-check-boxes):** "disable these subordinate controls until the high-level option is selected." It also says disabled check boxes "should be consistent with results", so a box with no effect should show cleared. ChromeOS Fast Pair does this. **It goes against keeping stored switch values visible.**
- The [toggle switch](https://learn.microsoft.com/en-us/windows/apps/develop/ui/controls/toggles), [SettingsCard](https://learn.microsoft.com/en-us/dotnet/communitytoolkit/windows/settingscontrols/settingscard) and [SettingsExpander](https://learn.microsoft.com/en-us/dotnet/communitytoolkit/windows/settingscontrols/settingsexpander) pages have no rule for dependent settings.

### Not found / not opened

- **Windows 11 Bluetooth and Wi-Fi with the switch off:** the support pages do not describe it, and web searches gave only third-party or community results, which I did not open. Looking at a Windows 11 PC would settle these and Remote Desktop.
- **Material Design:** the switch, states and Android settings pages returned no readable text without JavaScript.
- **Android Quick Share:** the [help page](https://support.google.com/android/answer/9286773?hl=en) says nothing about its settings when off; no source was looked for.
- **ChromeOS wording:** the OS settings string file was not at the paths tried, so "no devices" and similar lines are known only by key.
- **Not opened:** a Chrome page with a true user main switch, Phone Link, the Android Fast Pair group, and manufacturer versions of Android Settings.
