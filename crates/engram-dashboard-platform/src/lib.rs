//! # engram-dashboard-platform — OS layer, leaf crate (0 workspace dependencies, 0 domain knowledge)
//!
//! Gathers **production** code that differs per OS into this one crate (ADR-0266 decision 1); whether something belongs here is decided
//!   only by whether it depends on the OS (decision 2). Callers use only this crate's functions and handle types; OS branches
//!   (`#[cfg(windows)]`, `cfg!(windows)`, `#[cfg(unix)]`) live only inside it. OS branches of tests, test harness bins and `examples/`
//!   stay there (ADR-0266 「Rationale」). Machine gates of this invariant: ④ · ⑤ · ⑥ below; runtime OS rules without `cfg` are outside ④.
//!   Module headers and public docs are the source of truth for each module.
//!
//! Cargo features `test-support` and `snap-overlay` (reasons in `Cargo.toml`): CI gate ③ (`platform gate 3`) keeps `test-support` out of
//!   the daemon/shell/CLI production graph, and `snap-overlay gate 2` keeps `snap-overlay` out of the shell's.
//!
//! ## Rules for taking things in
//!
//! 1. **0 domain knowledge** (ADR-0266 decision 3): "find the home directory" belongs here, but backend knowledge (`.claude` paths, codex
//!    home subfolders, lock file names) stays with the caller. Public functions take raw values (program, arguments, PID, path), and domain
//!    values such as exit codes arrive as arguments (ADR-0275 decision 12).
//! 2. **Interface = functions + handle types, compile-time branching** (ADR-0266 decision 5): no trait object picking the OS; a test fake
//!    is **the caller's** small trait, so this API has no test seam traits.
//! 3. **Unix branches are real implementations where a decision lists them; the rest are placeholders** (ADR-0430, which ends ADR-0266
//!    decision 7's "no implementation for another OS"). ★`#[cfg]`-split unix branches run only in the manual cross-platform probe★
//!    (ADR-0397) — development and `ci.yml` are Windows only (ADR-0230), so locally they are only type-checked (`cargo check --target` for
//!    a unix target). The ADR-0395 account and security modules (`account` · `secret` · `owner_only` · `approval` · `account_lock`) are
//!    Windows only: off Windows their functions answer `Unsupported`.
//! 4. **Logs are printed only on paths with no way to return a result (`Drop`).** Other failures return as values and the caller words
//!    them (no domain words in this crate's logs — rule 1). Printing calls the `tracing` facade directly (ADR-0266 decision 9, ADR-0268);
//!    base is not pulled in.
//!
//! ## Dependencies (invariant)
//!
//! - **0 workspace crate dependencies — not even base** (ADR-0266 「Rejected alternatives」 second, ADR-0268). Gate ① is that wall.
//! - **Production third parties: `windows` · `junction` (Windows targets only), `libc` (Unix targets only), the `tracing` facade,
//!   `raw-window-handle`**; why each is there is in `Cargo.toml`. `libc` serves only the unix branches — `fs` (no-replace rename,
//!   no-follow read open, owner bits, the instance lock) and `process` · `group` · `spawn` (identity, signals, process groups, detached
//!   launch — ADR-0430). `junction` and `libc` are OS crates (inside gate ⑤'s list); `raw-window-handle` is not.
//! - ★**No async runtime (`tokio` etc.)**★ — sync crates (agent, now) call this layer too, and a runtime here would silently spread to
//!   them; gate ⑦ turns red.
//!
//! ## Isolation gates (invariant) — ①② are separate axes (③ is the feature gate above; ④–⑦ below)
//!
//! **① Workspace dependency cap**: `cargo tree -p engram-dashboard-platform --depth 1 --prefix none -e normal,dev,build --target all
//!   --all-features | rg "^engram-dashboard" | sort -u` → **exactly 1 line = itself**. Do not replace it with a manifest-text grep or
//!   reduce the flags. ★Two holes★ (members are identified by the name prefix `engram-dashboard`, ADR-0151): (a) a workspace member
//!   without that prefix passes; (b) if this crate dropped the prefix, the **other** crates' cap gates and the messaging name regex would
//!   stop seeing edges to this crate — the forbidden base → platform edge (ADR-0266 decision 8) would slip out.
//!
//! **② Tauri import 0** (ADR-0003): `rg "^\s*use tauri" crates/engram-dashboard-platform/src/` → **0 lines**; first check `test -d
//!   crates/engram-dashboard-platform/src` (a missing path also matches 0). ① does not cover this (it counts only workspace members).
//!
//! **④ OS branches only inside this crate** (TRD 1-3 §4-4; ADR-0278 records the shape of ④–⑥ and rejected alternatives): the list of `.rs`
//!   files outside this crate that use OS `cfg` predicates must be **exactly** a fixed list.
//! - **Where** — the regex (`os_cfg_re`), file finder (`os_cfg_files`) and list (heredoc) live only in the `platform gate 4` step of
//!   `.github/workflows/ci.yml`, and the local substitute (`.claude/skill-bindings/qa-verify.md`
// hangul-ok-begin
//!   「gates 잡」) runs that step as is — those three are not copied here or into other docs. Target = the `.rs` files of `crates` ·
// hangul-ok-end
//!   `src-tauri` minus this crate (including `src-tauri/tests/` and `build.rs` — wider than TRD §4-4's `src-tauri/src`; measuring showed
//!   the same list). Check that the three paths exist first — rg dies without a reason otherwise.
//! - **matcher = one PCRE2 regex (`rg -P -U -l`; no PCRE2 in rg = the gate FAILs)** built from lexical units via `(?(DEFINE)…)`. Outside a
//!   predicate it skips comments, strings (byte/C prefixes, raw strings), char literals with `(*SKIP)(*FAIL)`;
//!   ★do not remove the branch accepting a newline after `\` inside a string (line continuation)★ — without it the quote pairing flips and
//!   a real `#[cfg(windows)]` is missed (measured). It reads `cfg!`/`cfg`/`cfg_attr` predicates by
//!   **matching parentheses** recursively and bites an OS word outside comments/strings at any depth: bare `windows`/`unix`, or `=` after
//!   `target_os`/`target_family`/`target_env`/`target_vendor`. Not caught: `feature = "windows"`, OS words in
//!   comments inside a predicate, `windows_subsystem = "windows"`. rg on Windows prints `\` paths; they are normalized to `/` and sorted
//!   before comparing with the list.
//! - **The list holds** files with only test branches (`#[cfg(test)]` modules, `#[cfg(all(test, …))]` items), `tests/`, test harness bins,
//!   `examples/`. **Two-way decision** — red if a file outside the list is caught (move a production
//!   branch here; list a test/harness) and red if a listed file is not caught (the branch moved — delist it, keeping the list from going stale).
//! - **Pair** — the same matcher must bite 1+ files inside this crate; otherwise a broken regex would read as "both lists empty".
//! - ★**Limits — a rough gate for common shapes, not a guarantee** (decided: string level is enough)★: only new files outside the list are
//!   caught (a production branch added inside a listed file is review's job); runtime OS splits without
//!   `cfg` (home: `env`) are unseen; lexical analysis is an approximation (nested block comments hide a later `cfg`; a predicate where
//!   `"`/`#` sticks to a name cannot be read); calls to functions named `cfg` are false positives that only list
//!   the file. Unbitten (measured): `cfg_select!`, `cfg_aliases`, a comment between `cfg` and `(`, `cfg!{…}`, `cfg![…]`; `cfg_if!` is
//!   bitten by its inner `#[cfg(…)]`. Nesting 19+ levels hits the PCRE2 limit — rg errors and the gate FAILs (not a
//!   silent pass; measured with rg 14.1.1 · PCRE2 10.45 — the limit may differ per rg build). Do not grow the regex.
//!
//! **⑤ Production OS crate dependencies only in this crate**: among workspace members, only this crate may have an OS crate **directly**
//!   as a production dependency (normal, build — any target OS).
//! - **Where it is** — the OS crate list (`os_dep_re`) · the decision function (`os_dep_gate`) are only in the `platform gate 5` step of
// hangul-ok-begin
//!   `.github/workflows/ci.yml`, and the local substitute (qa-verify 「gates 잡」) runs that step as is. The list is a hand-written explicit
// hangul-ok-end
//!   list — not copied here.
//! - **What it reads** = the roots of `cargo tree --workspace --no-dedupe --depth 1 --prefix depth -e normal,build --target all
//!   --all-features` and their direct dependencies. Members are not hand-written, so new members are
//!   seen; the resolved graph covers rename (printed as the package name), `[target.'cfg(…)'.dependencies]`, `[build-dependencies]`,
//!   `optional` (measured by fault injection). ★Do not remove `--no-dedupe`★ — a member
//!   already printed as another member's dependency folds into `(*)` at its root and shows none of its own (measured — down to this
//!   crate's `windows`).
//! - **dev dependencies are not counted** (tests, `examples/`; agent's `windows` dev = `examples/spike*.rs`).
//! - **Pair** — this crate must have 1+ (`windows` · `junction` · `libc` now); a broken list regex or `cargo tree` output shape (including dropping
//!   `--no-dedupe`) would read as "0 violations".
//! - ★**Limits**★ — only direct dependencies: a third party wrapping OS APIs (outside the list) or an unlisted OS crate (`-sys` siblings,
//!   `windows-core`) taken in by another member is unseen; widen the list when such a crate appears.
//!
//! **⑥ OS modules of `std::os` only inside this crate** (a rough string gate): the `.rs` files outside this crate that use
//!   `std::os::windows`/`std::os::unix` must be **exactly** a fixed list. `std`'s general APIs
//! (`std::fs`, `std::process`) adapt on their own and are not targets.
//! - **Where** — the regex (`std_os_re`), decision function (`std_os_gate`: target range, pair, comparison) and
// hangul-ok-begin
//!   the list (heredoc) are only in the `platform gate 6` step of `ci.yml`, and the local substitute (qa-verify 「gates 잡」) runs that
// hangul-ok-end
//!   step as is. Target paths, path check, separator normalization, list kinds, two-way decision and pair are the same as ④.
//! - **matcher** = `std::os::windows`/`std::os::unix` after "not yet met `//`" from the line head (`^(?:[^/]|/[^/])*?`), whitespace
//!   allowed around `::` (rg's default engine — no PCRE2). `//`, `///`, `//!` comments are not
//!   caught; `use` lines, full-path calls (`::std::os::unix::…::f(…)`) and the whitespace form (macro bodies rustfmt does not touch) are.
//! - ★**Limits**★: ① new production uses inside a listed file are review's job (as ④) ② unseen: aliases and multi-item groups (`use
//!   std::os as o;`, `use std::os::{unix::…, windows::…};`, `use std::{io, os::windows::…};` —
//!   a single-item group is written out by rustfmt and caught) and other OS modules (`std::os::linux`/`macos`/`fd`) ③ the path inside
//!   block comments/strings is caught (safe-side false positive); if a string before the path on the
//!   same line has `//`, it is missed.
//!
//! **⑦ 0 async runtime imports into sync crates** (the wall of the third Dependencies item, ADR-0282): in the normal graph (`cargo tree
//!   --locked -e normal --prefix none --target all`) count lines matching
//! `^(tokio|mio|tokio-tungstenite|futures-util) `.
//! - **Where** — the canonical command and decision are the `platform gate 7` step of `.github/workflows/ci.yml`; this header writes the
//!   pattern too, so fix both together.
//! - **Two targets** — ① agent → 0 lines: a sync crate carrying this crate, base and command as production dependencies; measuring agent
//!   (not this crate alone) also catches a runtime agent pulls in by another path
//!   ② cli → 0 lines: the sync CLI (`engram-dashboard-cli`) left the daemon package to avoid tokio (ADR-0273); it does not call this crate
//!   directly but shares the function and decision, so it also covers the CLI's own
//!   third-party dependencies (serde_json today).
//! - **Pair** — transport → at least 1 line (its tokio dependency is unconditional); a broken pattern or changed `cargo tree` form would
//!   pass both 0 expectations blind.
//! - ★**Do not remove the `^…␣` anchor (trailing space included)**★: with `--prefix none` the crate name starts the line; without it the
//!   agent side bites `termios` (via portable-pty) and the 0 expectation breaks (measured).
//! - ★**Limits**★ — only the normal graph (dev/build runtimes not counted); whether to add a new sync crate is decided when it appears;
//!   async runtimes outside the name list (`async-std`, `smol`) are unseen.
//!
//! **Not done — again when porting to macOS** (decided): `cargo check` for other OS targets (the portability axis — catches unconditional
//!   OS code; CI is Windows only), clippy `disallowed-*`, Dylint custom lints,
//! cargo-deny; ④–⑥ do not replace these. Research = `docs/research/os-boundary-enforcement-2026-10-06.md`, decision = ADR-0278 decision 4.

// ADR-0266, ADR-0275, ADR-0278
// ADR-0278
pub mod account;
pub mod account_lock;
pub mod approval;
pub mod dialog;
pub mod env;
pub mod file_holders;
pub mod fs;
pub mod group;
pub mod input;
pub mod os;
pub mod owner_only;
pub mod process;
pub mod pty;
pub mod secret;
pub mod shell;
pub mod spawn;
pub mod startup;
#[cfg(all(test, windows))]
mod test_window;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod user_mutex;
#[cfg(windows)]
mod win;
pub mod window;
