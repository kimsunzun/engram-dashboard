# Mobile client (Android first, iOS later) — conventions and prerequisites survey (2026-12-13)

- **Status:** survey · no decision. Feeds T-183 (client → daemon over iroh) and the mobile stage of T-11 (per-device scope) and T-151 (mobile sleep mode).
- **Tier:** medium, design-decision mode — **degraded: cross-family review not run** (the user declined the Codex review, 2026-12-13; no same-family substitute was approved). Every confidence tag is therefore capped at *likely*.
- **Method:** `/engram-research` · six primary-family collectors in parallel (peers · framework · iroh on phones · background/notifications/pairing · terminal input · build/distribution) · main grounding: 30 load-bearing citations re-opened by the main session (list in "Grounding").
- **Starts from:** `remote-client-carrier-2026-11-23.md` (zedra / Happy precedents) · `transport-security-build-vs-adopt-2026-10-12.md` · `hidden-tab-terminal-subscription-survey-2026-09-25.md` · ADR-0388 · ADR-0390 · ADR-0392 · ADR-0464. Changes found against the prior survey: zedra moved to `deltaqdev/zedra`; `happy-cli` is archived and Happy's phone apps are now native Swift / Kotlin; Codux is archived (continues as Sailry); Omnara pivoted to a managed-agent platform.
- **Confidence legend:** *likely* = the source supports the claim (re-opened by the main session, or the collector's citation entails it) · *uncertain* = snippet / secondary source, not re-opened, or conflicting reports · *inference* = the main session's reading for this project, one notch below the facts it rests on.

## Conclusion first

1. **Open-source coding-agent phone apps mostly use Expo / React Native** (paseo, t3code, orca); the iroh-based ones (zedra, Codux) draw their UI in Rust with GPUI; Happy moved to native Swift + Kotlin. No peer was found on Tauri mobile (absence = hypothesis, not swept). *likely*
2. **Tauri v2 mobile is the only candidate that reuses our React + xterm.js frontend as is and runs our Rust transport (and iroh) in-process.** Tauri 2.13.0 (2026-11-28). Its official plugins cover QR scanning, notifications (local), biometric, deep link and haptics; **there is no official push or foreground-service plugin**, and Android keyboard / Activity-recreate issues are open. *likely*
3. **iroh 1.x lists Android and iOS as supported; core CI builds and tests Android only** (cargo-ndk, emulator), no iOS job. It is not tuned for idle phones (5 s heartbeats; one report measures ~1.4 MB/h idle), cellular often falls back to the relay, and **n0's public relays are "for development and hobby use only".** *likely*
4. **Background delivery is the hardest constraint.** Android: a foreground service holding a persistent connection is the only account-free, server-free path (ntfy, Home Assistant). iOS: instant background delivery needs APNs plus a server holding the key, which collides with ADR-0392 decision 2 ("Engram runs no server of its own"). Every peer with background push routes through a server; orca shows local notifications only while connected. *likely*
5. **Pairing convention = a QR code carrying the host's public key plus a short-lived one-time secret** (zedra: one-time, 10 minutes; paseo, t3code, orca, Happy all pair by QR). **Per-device identity with revocation** exists in orca (per-device revocable token, coarse scope `mobile | runtime`) and t3code (scoped grants that can only narrow; every RPC declares a scope). *likely*
6. **Returning from the background is treated as its own reconnect path** by every peer (t3code forces socket replacement after a long suspension; paseo keeps a hot set of ≤5 subscribed agents; zedra has a 1-RTT token resume). iroh's own Android guidance — shut the endpoint down in the background, keep the key, re-bind in the foreground — matches T-151's mobile sleep mode. *likely*
7. **Terminal typing on a phone is the top technical risk for any WebView route.** xterm.js mobile/touch support is weak (#5377 open) and IME bugs are open for Android WebView (#6259, #6289) and **Korean on WKWebView** (#6284, fix PR #6285 open). Peers add an extra-key bar and their own input handling (paseo, incl. a Korean rubout-and-replace workaround) or render the terminal natively (t3code, paseo's native renderer, zedra). *likely*
8. **Distribution without a Mac is workable.** Android APK sideloading is not affected in Korea in 2026 by Google's developer verification (enforced from 2026-09-30 in Brazil, Indonesia, Singapore, Thailand; global in 2027; ADB installs exempt; a free limited-distribution account covers up to 50 devices). iOS: GitHub macOS runners are free on public repos; a free Apple ID gives 7-day profiles, 3 devices, 3 apps per device; TestFlight needs the $99/year program and a build lasts 90 days. *likely*

## Project constraints (design-decision mode)

| # | Constraint | Source |
|---|---|---|
| C1 | Frontend = React 19 + xterm.js, renders only; one `agentClient` path | CLAUDE.md "Modules" |
| C2 | iroh lives in the `transport` crate's `iroh` feature module; its types never leave it; endpoint from `presets::Minimal`; relay off / n0 default / one URL; address lookup is a toggle | ADR-0388 · ADR-0464 |
| C3 | No external account, no separate install; **Engram runs no server of its own**; helper servers default to n0's public ones, can point at user-hosted ones, or be off | ADR-0392 decisions 1–2 |
| C4 | The daemon accepts N clients; mobile attaches through the same transport code | ADR-0179 |
| C5 | Per-device identity and scope for remote clients are open (daemon has one master token today) | T-11 · T-183 |
| C6 | Mobile sleep mode: drop subscriptions when hidden, reattach with replay when shown | T-151 |
| C7 | OS branches only inside the `platform` crate | ADR-0266 |
| C8 | Every feature is LLM-controllable; new UI gets an LLM path on the existing surfaces | ADR-0055 · ADR-0307 |
| C9 | UI text in English and Korean; Korean text input must work (inference — the user types Korean) | ADR-0372 · ADR-0373 |
| C10 | Solo developer on Windows, no Mac; public repo. Checked 2026-12-13: Android SDK and JDK 17 installed; Rust Android targets not installed; NDK not confirmed | this machine |

## 1. Peer survey — how existing products put coding agents on a phone

| Product | Phone stack | Phone → machine | Pairing | Device identity / scope | Background push | License |
|---|---|---|---|---|---|---|
| paseo | Expo (`expo ^54`), xterm.js in a WebView + a native grid renderer | own opt-in E2E relay (NaCl box) or direct (Tailscale) | QR = daemon public key; "treat it like a password" | per-phone keypair on the relay; direct = one shared password; daemon-side per-device revoke not found | daemon calls the Expo push API directly (`EXPO_PUSH_URL`), only when no client is present | Apache-2.0 |
| t3code | Expo (`expo ~57`) + native modules (`t3-terminal`, `t3-review-diff`) | T3 Connect (vendor account + managed tunnel), LAN / tailnet, SSH | one-time pairing link / QR per device | scoped grants that only narrow; every RPC declares a scope; short-lived WS tickets; local revocation | "Background delivery requires T3 Connect; a direct or Tailscale connection alone does not enable push notifications" | MIT |
| orca | Expo (`expo ^55`), xterm 6 in a WebView | LAN WebSocket RPC (port 6768) or cloud relay with E2E keypair | QR scan from the app | **per-device revocable token registry**, `DeviceScope = 'mobile' \| 'runtime'` | local notifications while connected; no remote push found (one grep of an Aug-2026 snapshot — *uncertain*) | MIT |
| Happy | native Swift/UIKit + Kotlin/Compose (moved off Expo) | own relay, client-side E2E | QR + emoji check; "direct" mode needs no cloud account | account by public-key signature; per-device revocation not checked | own Cloudflare Worker push server (APNs/FCM) | MIT |
| zedra | Rust + GPUI on iOS/Android | **iroh** (0.96) direct with self-hosted iroh-relay fleet; pkarr lookup | `zedra://connect?ticket=` = host Ed25519 id + 16-byte one-time secret + session; one-time, 10-minute expiry | client Ed25519 key in an authorized list + per-session ACL; key stored as a plain file | iOS Live Activity via its own server | MIT |
| Codux (archived) | Rust + GPUI; phone app in a separate repo (Flutter by name — *uncertain*) | iroh P2P / relay; "no Codux cloud and no account" | short-lived code (snippet — *uncertain*) | — | — | GPL-3.0 |
| Claude Code Remote Control (vendor, context) | Claude app | vendor account | QR or session picker | claude.ai account | vendor | — |

- **Screens (likely, from module and file names — no app was run):** a structured chat / timeline view with approval cards and diff review is primary, with a terminal pane as a secondary view (paseo, t3code, orca: `MobileNativeChatPermission.tsx`, `TerminalPaneView.tsx`); zedra and Codux are terminal-first.
- **Approvals:** paseo routes "agent → server → client → user decision → server → agent" (`docs/architecture.md`); t3code notifies when an agent "needs approval, or asks for input" and opens the thread.

## 2. App framework — candidates against our constraints

| Candidate | Reuses React + xterm.js (C1) | Runs our Rust transport / iroh in-process (C2, C4) | Android foreground service / push | Korean input risk (C9) | iOS later | Peers |
|---|---|---|---|---|---|---|
| **Tauri v2 mobile** | yes, as is (mobile layout needed) | yes — Rust core is the app's native lib | custom Kotlin plugin needed (no official plugin); open WebView-recreate bugs with an FGS (tauri#15671, #16668) | xterm.js in Android WebView (#6259, #6289) | same code; macOS runner builds | none found |
| Expo / React Native + Rust (uniffi; `react-native-iroh-ffi` alpha) | React logic yes; DOM / xterm.js only inside a WebView | via a native module (uniffi-bindgen-react-native is 0.x; RN iroh binding is a single-maintainer alpha) | mature ecosystem (expo-notifications; FGS libraries — not verified) | same xterm issues in a WebView, or a native terminal (t3code) | EAS or macOS runner | paseo · t3code · orca |
| Flutter + flutter_rust_bridge | no | via frb | plugins exist (not verified) | Dart terminal widget (not verified) | yes | Codux mobile (*uncertain*) |
| Native Kotlin (+ Swift later) + n0 `iroh-ffi` | no — two more UI codebases | via official bindings (Kotlin artifact does not cover Android — source build) | full platform control | native text input | separate Swift app | Happy |
| PWA / web client | yes | **no — browser iroh is relay-only** (WASM, no npm package) | no FGS; iOS web push limited (not verified) | browser IME | yes | — |

**Rejected candidates (for an ADR's rejected alternatives, if the framework is decided):**
- **PWA as the primary phone client** — every browser connection goes through a relay ("All connections from browsers to somewhere else need to flow via a relay server"), no foreground service, no native QR / biometric plugins. Keep at most as a secondary client.
- **Flutter + flutter_rust_bridge** — reuses none of the React / xterm.js frontend and adds a Dart codebase; no active peer in this space chose it.
- **Native Kotlin + Swift** is not rejected (Happy went this way) but means two new UI codebases for a solo developer — not recommended as the first step.

## 3. iroh on a phone

- **Support and CI:** docs compatibility table has `| Android | Yes |` and `| iOS | Yes |`. iroh core CI has an `android` job (aarch64 / armv7 / x86_64, cargo-ndk 4.1.2, NDK r25c, emulator tests on x86_64); no iOS target in any workflow. iroh 1.7.0 (2026-12-10); default crypto is ring (easier NDK cross-build than aws-lc — inference). *likely*
- **Bindings:** iroh-ffi v1.2.0 (2026-10-22) — Kotlin artifact "won't cover Android" (source build needed); Swift ships an iOS xcframework. Irrelevant if the phone app is Rust (Tauri). *likely*
- **Lifecycle and keys (iroh docs):** Android — shut the endpoint down in the background, persist the secret key (`EncryptedSharedPreferences`), re-bind with the same key in the foreground, or keep a foreground service; iOS — Keychain for production. *likely*
- **Cellular:** docs say roughly 9 in 10 network setups connect directly and name cellular among the failures; open issues report CGNAT paths dropping to the relay every ~50–75 s (#4424) and uploads dying on Android cellular with GSO on (#4647). Relay reconnect after a network change can take up to ~16 s (#4690, open). *likely* (reporters' measurements)
- **Idle cost:** #4651 (open, iroh 1.4.1, Android) — two idle connections for an hour ≈ 1.4 MB sent, Wi-Fi radio active ~10 min/hour, from the 5 s path heartbeat; #4589 / #4598 describe periodic net reports and NAT-traversal rounds. So dropping the endpoint when hidden also matters for battery (inference).
- **Relays:** n0 public relays — "development and hobby use only", no SLA, rate-limited, latest iroh only. Managed dedicated relay = paid; `iroh-relay` self-host is open source with allowlist / shared-token access control. Our existing setting (ADR-0464: relay off / n0 default / one URL) already covers the choice; a phone inherits it (inference).
- **iOS-only risks for later:** apps must link `Network.framework`; the default feature `fast-apple-datapath` "use[s] private Apple APIs" — App Store impact unknown (ADR-0388 builds with `default-features = false`, so it may already be off — not checked); iOS local-network permission prompt appears even without mDNS (#3474, open).
- **Shipping precedents:** Delta Chat (iroh 0.35, backup transfer to a new device by QR and webxdc realtime channels); zedra (iroh 0.96, App Store and Google Play). No 1.x production mobile app was confirmed.

## 4. Background work and notifications

- **Android:** a foreground service with a persistent connection delivers during Doze without a vendor server (ntfy: "This is achieved with a foreground service, which you'll see as a permanent notification"; Home Assistant "Local Push" likewise needs a persistent notification). Android 14+ requires a declared foreground-service type (dataSync or connectedDevice would be the candidates; which one Play review accepts is unknown — irrelevant for APK sideloading). FCM requires a Firebase project and a key-holding sender (inference — the key cannot ship in an open-source daemon). UnifiedPush needs a distributor app (a separate install → C3). *likely*
- **iOS:** no app-held background connection; instant background delivery needs APNs and a key-holding server. ntfy's own docs: iOS "restricts background processing, which sadly makes it impossible to implement instant push notifications without a central server". Apple calls background pushes low priority and throttled. *likely*
- **What peers do:** Expo push called by the daemon (paseo), own push Worker (Happy), vendor account (t3code), own server (zedra), local notifications only while connected (orca).
- **Inference for us:** under ADR-0392, the consistent default is Android = opt-in foreground service with a persistent iroh link + local notifications; iOS = notifications only while the app is open (orca model). Anything else (Expo push, own relay, APNs) needs an account or a server and therefore a decision against ADR-0392.

## 5. Pairing and per-device identity

- QR with host public key + one-time secret is the norm (§1). zedra's ticket is the closest match to our iroh plan: host Ed25519 endpoint id + 16-byte handshake secret, consumed on first use, expires after 10 minutes, then a challenge–response with a separate client key; pkarr lookup keeps the QR valid after IP changes. Our peer link pairs by pasted ids (ADR-0390); a phone would add a QR (Tauri `barcode-scanner` plugin exists). *likely*
- Identity / scope design space (feeds T-11 / T-183): orca = one revocable token per device, coarse scope; t3code = scoped grants that can only narrow, every RPC declares a scope, short-lived socket tickets, local revocation. *likely*
- Signal / WhatsApp / KDE Connect linked-device conventions were not opened — *uncertain*.

## 6. Reconnect after background and network change

- t3code: "A long mobile background suspension forces replacement because the OS can kill a socket without reporting closure." paseo: hot set of up to five subscribed agents preserved across backgrounding; 10 s client pings; 60 s RPC wait for slow mobile networks. zedra: 1-RTT token resume vs 2-RTT key reconnect; terminals carry `last_seq` to seed re-attach. Happy: durable seq-numbered updates, ephemeral presence. *likely*
- Inference: T-151's plan (reattach + replay on show) matches; replay-from-seq would need T-151's silent head-truncation item fixed first (ADR-0046 decision 6 notes the full-from-oldest premise of the gen fence).

## 7. Terminal and agent UI on a phone

- **Extra keys:** Termux default = `ESC / - HOME UP END PGUP` / `TAB CTRL ALT LEFT DOWN RIGHT PGDN`, tap = one-shot, long press = lock (*likely*, read via a fetch summary). paseo = Esc · Tab · Ctrl · Up · Shift · keyboard toggle / Alt · Paste · Left · Down · Right · Enter, modifiers latch for one key (*likely*, local clone).
- **xterm.js on phones:** #5377 "Limited touch support on mobile devices" open; open IME issues #6259 / #6289 (Android WebView), #6284 (Korean IME on Safari / WKWebView drops in-place syllable edits; reporter used Tauri 2 on macOS; fix PR #6285 open). Counter-report #6084 says stock Hangul works in WKWebView in another setup — **contested; test on a real device.** Android System WebView is Chromium and fires composition events for Korean per the #6284 reporter, but Gboard's keyCode 229 path has its own open bugs — *uncertain*.
- **Peers' workarounds:** paseo's native input diffs a hidden text field and, for Korean, sends DEL for the rewritten suffix then the new syllable ("Korean updates one syllable at a time (`ㅎ` -> `하` -> `한`)"); t3code renders the terminal natively (Kotlin canvas / Swift).
- **Inference:** Korean typing is the first thing a WebView spike must measure; a fallback is a native input field that sends composed text to the PTY (paseo's pattern), which works with any framework.

## 8. Build, signing, distribution

- **Android:** Tauri minimum Android 7.0 (SDK 24); CI signing pattern = base64 keystore secret → `keystore.properties`; keep the keystore out of the repo. **Google developer verification:** enforcement from 2026-09-30 in "Brazil, Indonesia, Singapore, and Thailand", global "in 2027"; "if users sideload your app directly, these new verification requirements won't apply to your app yet"; ADB installs exempt; free limited-distribution account: "up to 50 devices". Play production for new personal accounts: closed test with 12 testers opted in for 14 days. The $25 Play fee was not confirmed from a primary source. *likely*
- **iOS without a Mac:** "Use of standard GitHub-hosted runners is free and unlimited on public repositories" (macOS included); Tauri: "Running on a macOS machine is a requirement" (a runner satisfies it); free Apple ID: App IDs "expire after 7 days", "up to 3 devices", 3 apps per device; TestFlight: test a build "for up to 90 days", needs the $99/year program. Sideloading tools on Windows (Sideloadly, AltServer) and WKWebView inspection without Safari on a Mac — *uncertain* (SEO sources only); an in-app console forwarded over the link avoids the Web Inspector need (inference).

## Options for the user's decision (inference — one notch lower)

1. **Framework** — **(recommended) Tauri v2 mobile, proven by a spike first**: only option that reuses the frontend and the Rust transport. Trade-off: no peer precedent; WebView IME and lifecycle risks. Alternative: Expo / React Native (what paseo, t3code, orca chose) — mature mobile ecosystem, but a second UI codebase and iroh only through an alpha / self-built native module.
2. **Background notifications under ADR-0392** — **(recommended) Android: opt-in foreground service with a persistent iroh link + local notifications; iOS: only while the app is open (orca model)**. Trade-off: permanent Android notification and battery cost; no iOS alerts when closed. Alternatives (each breaks ADR-0392 decision 2 or C3): Expo push like paseo (publisher's Expo / Firebase / Apple credentials), an own push relay like Happy.
3. **Relay for phones** — **(recommended) inherit the PC setting (ADR-0464)**. Trade-off: n0's public relays are hobby-grade, which fits a personal tool but not a distributed product.
4. **Device identity / scope (T-11)** — orca-style revocable per-device token with a coarse scope (smaller) vs t3code-style scoped grants (stronger, larger). Needs its own TRD; not decided here.
5. **Android distribution** — **(recommended) APK on GitHub Releases + register the package and signing key under the free limited-distribution account before the 2027 global rollout**. Trade-off: no Play Store listing (Play needs 12 testers × 14 days).

## First spike — what to measure before a PRD (inference)

1. Tauri v2 Android app + our `transport` crate with the `iroh` feature built for `aarch64-linux-android`: does it build (NDK, cargo targets), and does it reach the PC daemon on Wi-Fi and on cellular (relay path)?
2. xterm.js in Android WebView: Korean (Gboard, Samsung Keyboard) and English typing; an extra-key row.
3. Background → foreground: endpoint shutdown / re-bind with the same key, resubscribe with replay; Activity recreate (tauri#16668).
4. Optional foreground service via a custom Kotlin plugin: does the link survive Doze; battery and data cost against #4651's figure.

## Grounding (main session, 2026-12-13)

Re-opened by the main session and supported: Tauri v2.13.0 release date · iroh v1.7.0 / iroh-ffi v1.2.0 release dates · docs compatibility rows for Android / iOS · public relay "development and hobby use only" · Kotlin page ("won't cover Android", `EncryptedSharedPreferences`, foreground service) · WASM relay-only sentence · iroh CI `android` job present, zero iOS target mentions · xterm.js #5377 / #6259 / #6284 / #6285 / #6289 open with the cited titles · zedra NETWORK_TRANSPORT.md (one-time, 10 minutes, handshake secret, pkarr) · Delta Chat `iroh = 0.35` · Happy README (push server, Swift, Kotlin) · Tauri plugins-workspace listing (barcode-scanner, notification, biometric, deep-link, haptics; no push or foreground-service plugin) · paseo / t3code / orca `expo` versions · paseo `EXPO_PUSH_URL` · t3code "Background delivery requires T3 Connect" · orca device registry and `DeviceScope` · Android verification countries and 2027 · sideload / ADB exemptions · limited distribution "up to 50 devices" · Apple free-account limits · GitHub runners free on public repos · TestFlight 90 days · Play 12 testers / 14 days · ntfy iOS `poll_request` / central-server sentence · Tauri "Running on a macOS machine is a requirement".

Partly supported: UnifiedPush FAQ has an iOS question, but the quoted answer text was not matched (apostrophe / markup); Android 14 foreground-service-type sentence not matched verbatim on the fetched page (the page covers FGS types and timeouts).

Not re-opened (kept at the collector's confidence or lower): peer screen layouts (file names only), Happy approvals UI, Termux long-press behaviour, iroh issue figures (#4424, #4647, #4651, #4690), Sideloadly / AltServer / SideStore status, WKWebView debugging alternatives, Play $25 fee, Codux mobile details.

## Review

**Not run.** The cross-family (Codex) review was held because the user declined it (2026-12-13). No same-family reviewer was substituted (that needs the user's approval). Until a review runs, no finding here is above *likely*.

## Issues and limitations

- **Contested:** Korean input in stock xterm.js on WKWebView (#6284 vs #6084) — decide by a device test, not by reading.
- Peer UIs were inferred from source layout, not by running the apps; Happy's local-mode push / revocation, Omnara after the pivot and Cursor on mobile were not researched; Blink, Termius and JuiceSSH were not researched.
- Absence claims ("no peer on Tauri mobile", "no fully account-free instant iOS push", "orca has no remote push") are hypotheses — no exhaustive sweep.
- App Store impact of iroh's private-API feature and the iOS local-network prompt are unknown; they matter only at the iOS stage.
- Public relay rate limits are undocumented in the pages read.

## Gaps

Tauri Android build of iroh not tried · NDK presence on this machine not confirmed · FGS type for a PC link under Play review · Play fee and Korean identity steps · sideloading tools on Windows in 2026 · iOS WKWebView debugging without a Mac.
