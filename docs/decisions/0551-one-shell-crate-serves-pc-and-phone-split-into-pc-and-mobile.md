# ADR-0551: One shell crate serves PC and phone, split into pc and mobile folders that shared code never names

- Status: Accepted (2026-12-27, basis: user approval of the structure page 2026-12-27 + the rule's form, the ports and the start-up phases are the main session's judgment, reviewed by two model families)
- Related: Amends ADR-0266 (decision 1 for desktop and mobile) · ADR-0102 (state is managed before a window exists) · ADR-0029 (the app is the daemon's client) · ADR-0541 (one tray answer per OS, no fallback) · `docs/process/S75-mobile-client/trd-structure.md`

## Context

The phone app (Android first, iOS later) shows the PC app's screens and speaks its protocol. Only parts of the shell make no sense on a phone: tray, several windows, sign-in start, finding, starting and stopping a daemon on this machine. Those parts were spread over the shell: of 122 production files 28 held PC-only and shared code side by side, and the client of the daemon owned the code that starts and kills processes.

## Decision

1. **One project and one shell crate for both.** PC-only code lives in `src-tauri/src/pc/` (compiled under `cfg(desktop)`), phone-only code in `src-tauri/src/mobile/` (under `cfg(mobile)`). A build has one of the two.
2. **`desktop` and `mobile` are named in `lib.rs` only** (the two `mod` lines, the body of `run`, Tauri's entry attribute), besides `Cargo.toml` target tables and the `platforms` key of a capability file. They pick a module of the shell. OS calls stay in the platform crate as ADR-0266 says.
3. **Shared code never names `pc` or `mobile`.** What it needs from them comes in as a trait object or a value at start: `WindowHost`, `WindowControl`, `ShellSurface` (title, tray, language), the dialer, the endpoint source and the attached sink. Code compiled only for tests may name `pc`.
4. **`LocalDaemon` (PC) owns starting and stopping the daemon; `DaemonClient` (shared) owns the link only.**
5. **Code that merely allows several windows stays shared.** One window is a case of several.

## Rejected alternatives

- **A separate phone project with its own shell.** Two shells to keep equal; the user asked for the same functions on both (「일단 기능은 그냥 pc에서 하듯이 다 되는걸 원하고」). Grounds: code (77 of 122 files are shared unchanged).
- **A shared-shell crate that a PC crate and a phone crate use** (the proposal of 2026-12-24). The same cut with more moving; it stays possible later, because the shared part already names neither side. Grounds: weak · shown to the user, who approved the folder form.
- **`cfg` lines at each item.** They would stand in 28 files and every later edit would have to think of both. Grounds: code.
- **Do-nothing ports for starting and stopping on the phone.** The phone build would still compile the PID, kill and process-launch code. Grounds: code.

## Rationale

- User 2026-12-27: 「일단 폴더 및 구조 정리는 확실하게 해야지」 · on the structure page: 「ㅇㅇ 아키텍처 확인만 하면 될듯」.
- Tauri itself builds one project for desktop, Android and iOS, and marks the crate with `desktop` / `mobile`.
- The two-reader map of the shell (2026-12-27) found that the layout code has no Tauri in it and that most cuts are traits that already exist.

## Consequences / invariants

- **Invariant:** nothing outside `pc/`, `mobile/` and `lib.rs` names a path into `pc` or `mobile`, and `lib.rs` re-exports nothing from them. Held by the boundary test of the shell and, from stage 2, by the Android build in CI.
- An invoke both sides define has the same name, arguments and answer, and a phone refuses in the PC's form or not at all; `src/device/phoneInvokes.test.ts` compares the sources and holds the accepted differences (2026-12-28, S90).
- A new shell feature is shared unless it needs a window beyond the first, the tray, or this machine's daemon and files.
- An invoke that exists on the PC only is absent on the phone; the page has to treat that.
