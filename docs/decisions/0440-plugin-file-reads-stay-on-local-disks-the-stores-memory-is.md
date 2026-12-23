# ADR-0440: Plugin file reads stay on local disks, the store's memory is capped as a total, icons load after modules, and shims start as cmd.exe /d /v:off /s /c

- Status: Accepted (2026-12-03, basis: S52.2 code review deep — Claude lead PASS, failure-injection lens PASS, Codex cross-family FIX limited to the network-link residual below; QA PASS including a real daemon and real `cmd.exe`)
- Related: Amends ADR-0439 (decision 5 file import check) · ADR-0438 · ADR-0266 (OS code in platform) · ADR-0387 (`share_root`) · ADR-0092 · ADR-0215 · ADR-0353 (cmd quoting history) · `docs/tracking.md` T-134

## Context
Implementing S52.2 and its deep review showed that a handle-checked path is not enough by itself: a loopback admin share (`\\localhost\C$\<data>`) reaches the data folder under a UNC final path, any UNC path opens an SMB connection, `/proc/self/environ` exposes the daemon's environment on Linux, and an icon named in a manifest could follow a link out of the plugin folder or block the pre-publish scan as a FIFO. wasmtime's `StoreLimits` caps each linear memory, not the store, and leaves tables unbounded. Real `cmd.exe` measurements showed that `cmd.exe /c` strips the first and last quote of a line that has a program path with a space and a quoted argument, so the planned shim wrapping broke such launches.

## Decision
1. **Local disks only.** File imports and every manifest-named file are opened through the platform crate. Before opening, Windows refuses UNC, device-namespace and remote-drive inputs (`share_root`, mapped or remembered network drives) and reserved device names (CON, NUL, COM1 …) in any component; Unix refuses `/proc`, `/sys`, `/dev` and opens without blocking on a FIFO. After opening, the handle's final path must be local and outside the Engram data folder (own plugin folder allowed); Unix also refuses device nodes and pseudo file systems by `fstatfs` type. Manifest-named files must be regular files inside the plugin folder, read up to a cap (icon 256 KiB, module 16 MiB).
2. **Memory as a store total.** A store-wide limiter caps all linear memories together at 64 MiB; instances, memories and tables at 8 each, table elements at 10,000. Values measured on the test plugins; re-measured when the built-in plugin lands (S52.3).
3. **Icons after modules.** The background loader compiles every module first and reads icons last, so an icon can never keep a harness at `Loading`; it checks shutdown before the icon pass and before a plugin's helper threads start. Icons are shared, not copied per row; `harness.list` copies them only when asked.
4. **Shim wrapping** is `cmd.exe /d /v:off /s /c "<quoted program> <quoted args>"` passed as one raw line (the Node.js child_process / cross-spawn form; `/v:off` keeps a registry DelayedExpansion from expanding `!VAR!`). The refusal rule of the WIT `launch-spec` comment is unchanged — real `cmd.exe` confirmed every case.

## Rejected alternatives
- Path-prefix check only (ADR-0439 as written) — the UNC loopback share passes it (review, code).
- Refusing remote paths only after opening — the SMB connection has already happened (review).
- `StoreLimits` with one memory — bounded the store but refused guests from toolchains that use more than one memory (review).
- `cmd.exe /c <program> <args>` — measured: breaks a program path with a space plus a quoted argument and a path holding `&` (real `cmd.exe`).

## Rationale
Deep code review (three reviewers, three rounds) and QA: real `cmd.exe` probes, a real daemon with an isolated data folder listing ten test plugins, mutation checks on the trap counter and the refusal rule, a Linux type-check of the platform crate.

## Consequences / invariants
- Residual, recorded as a pending user decision (T-134): a symlink or junction the user made inside a local path that points to a share is refused only after the open, so one SMB connection to that user-configured host happens; manifests are read synchronously before `daemon.json` is published, so a plugin folder on a stalled file system delays the publish.
- `portable-pty` has no raw-argument API, so wiring the raw shim line into ConPTY spawns needs its own path (S52.3).
- New file-reading code for plugins goes through the platform crate's local-open function; do not open plugin-supplied paths with `std::fs` directly.
