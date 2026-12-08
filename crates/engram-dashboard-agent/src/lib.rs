//! # engram-dashboard-agent — agent core (zero Tauri imports)
//!
//! The agent runtime the daemon links; the shell (src-tauri) does not depend on it.
//! Output/status flow only through the `types::{OutputSink, StatusSink}` traits (agnostic of the transport method).
//!
//! ## Isolation gate (invariant): `rg "^\s*use tauri" src/` → 0 lines. (anchored on import lines — prevents false hits on self-quotes like this comment)

// `declare_commands!` walks the whole `commands.rs` block one type, command and field at a time; with the `preset.*`
//   declarations (ADR-0386) its depth passed the default limit of 128.
#![recursion_limit = "256"]

// ADR-0175: the old `agent/` submodules were folded up into the crate root — removes the double `agent` reading of the crate name and
//   the module name in paths. The first group below is what moved.
// ADR-0475: no production caller until the manager opens an ACP link (S52.5 U4); the allow leaves with that caller.
#[allow(dead_code)]
mod acp;
pub mod backend;
// ADR-0155
pub mod commands;
// ADR-0172
pub mod failure;
// ADR-0441
pub mod harness_lookup;
// ADR-0231
pub mod inputs_pending;
// ADR-0334
pub mod launch;
// ADR-0386
pub mod library_commands;
#[cfg(test)]
pub(crate) mod log_capture;
pub mod manager;
// ADR-0438
pub mod mechanisms;
// ADR-0101
pub mod name;
pub mod output_core;
pub mod profile;
// ADR-0311
pub mod profile_edit;
// ADR-0231
pub mod queued_input;
pub mod reaper;
// ADR-0469
pub mod runtime;
pub mod session;
// ADR-0475: no caller until session ids move off `Uuid` (S52.5 U4); the allow leaves with that caller.
#[allow(dead_code)]
pub(crate) mod session_id;
// ADR-0226
pub(crate) mod session_id_latch;
pub mod session_tracker;
pub mod transport;
pub mod turn;
pub mod types;

pub mod persistence;
pub mod usage;
