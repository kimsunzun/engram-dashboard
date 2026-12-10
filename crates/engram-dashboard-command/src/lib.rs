//! # engram-dashboard-command — the command bus **tool** (0 commands)
//!
//! Holds only the envelope · error vocabulary · declaration macro · table · routing. Commands themselves are declared **next to the
//!   producer module** (ADR-0155 · ADR-0156).
//!
//! ## Three invariants (break them and this crate loses its reason to exist)
//!
//! 1. **0 workspace crate dependencies.** This wall lets `agent` declare commands without seeing the wire contract (`protocol`). Gate =
//!   `.github/workflows/ci.yml` step "Gate: command tool crate — direct workspace deps ceiling".
//! 2. **0 commands.** A [`declare_commands!`] call in this crate is a violation — if the tool owns vocabulary, the central catalog returns.
//! 3. **★T-1★ What linker collection holds stops at [`CommandSpec`]** (`spec.rs`) — real handlers are injected by each module's
//!   `make_table(deps)` at assembly, so tests can plug in fakes.
// ADR-0155
// ADR-0156

mod coerce;
mod envelope;
mod error;
mod link;
mod macros;
mod roster;
mod route;
mod spec;
mod table;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use envelope::{CommandEnvelope, CommandReply, OwnerToken, RequestId};
pub use error::{CommandError, ErrorCode, RetryMode};
pub use link::{CommandLink, InboundCommands, ReplySink};
pub use macros::transmitted;
pub use roster::{OwnerLookup, OwnerLookupSource, Roster, RosterEntry};
pub use route::route;
pub use spec::{
    catalog_json, command_specs, duplicate_command_names, lint_spec, spec_item_json, spec_of,
    CommandDecl, CommandSpec, DeadlineClass, Effect, LinkedSpec, COMMON_ERRORS,
};
pub use table::{blocking_handler, CommandFuture, CommandHandler, CommandTable, TableError};

/// Used by the declaration macro when it builds linker-collected items — keeps consuming crates from depending on `inventory` directly.
#[doc(hidden)]
pub use inventory;

/// The declaration macro's `Json` field type expands to `serde_json::Value` through this path, so a declaring
/// crate need not depend on `serde_json` itself.
#[doc(hidden)]
pub use serde_json;
