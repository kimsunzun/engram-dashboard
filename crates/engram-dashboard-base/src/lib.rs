//! # engram-dashboard-base — the bottom foundation layer, a leaf crate (zero domain knowledge)
//!
//! General helpers in purpose-named modules (ADR-0269 decisions 1 · 9); each module's header is the source of truth for its job. Not
//!   split into small crates, and the name stays base (ADR-0269 decision 1).
//!
//! ## Three tenancy conditions (if even one is unmet, it does not belong here)
//!
//! 1. **Used or copied in several places right now** (ADR-0269 decision 7). Something with only one user is a module inside that user.
//! 2. **Zero domain knowledge.** No agent runtime · wire contract · daemon lifecycle management even as types, so this crate depends on no
//!   workspace crate (gate ①).
//! 3. **No references to each other inside this crate.** Entangled tenants are one lump, and a lump at the bottom drags all of it to every
//!   consumer (gate ③).
//!
//! ★OS-dependent **production** code does not belong here even if it meets all three★ — it goes to `engram-dashboard-platform`
//!   (ADR-0266 decisions 2 · 4). Test OS branches (`#[cfg(windows)]` tests) are outside this rule.
//!
//! ## Isolation gates (invariant) — `.github/workflows/ci.yml` steps "Gate: base …" run them; their reasons are in those step comments
//!
//! **① Workspace dependency ceiling**:
//! `cargo tree -p engram-dashboard-base --depth 1 --prefix none -e normal,dev,build --target all`
//! `--all-features | rg "^engram-dashboard" | sort -u` → **exactly 1 line = itself**. Do not replace it with a manifest grep or trim
//!   the flags.
//!
//! **② Tauri import 0** (ADR-0003): `rg "^\s*use tauri" crates/engram-dashboard-base/src/` → **0 lines**. ① does not cover this axis
//!   (it counts only workspace members).
//!
//! **③ Tenants do not reference each other**:
//! `rg "(crate|super)\s*::\s*(logging|text|time|path|sync|testing|writable|file|panic)" crates/engram-dashboard-base/src/` → **0 lines**.
//! Module **names** are hand-written — **add a new tenant's name here and in `ci.yml`**. Limits: a name that **starts with** a tenant name
//!   is a false positive; an import grouping two or more items in braces (`use crate::{a::x, b::y};`) is missed.
//! ★It catches comments too★ — do not write such a path as an example anywhere in this crate (the command above escapes only thanks to
//!   the parentheses in the regex).

// ADR-0175
// ADR-0269
// ADR-0291
pub mod file;
pub mod logging;
// ADR-0292
pub mod panic;
pub mod path;
pub mod sync;
// ADR-0275 decision 5: consumers turn `test-support` on only as a dev dependency; ci.yml "Gate: base test-support stays out of
//   release graphs" holds the daemon · shell · CLI production graphs at 0.
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod text;
pub mod time;
pub mod writable;
