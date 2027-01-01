//! A plain terminal: PowerShell or Command Prompt, opened in a slot. ★It is no agent★ (ADR-0603): no name, no mail, no preset, no resume,
//!   no place in the agent list. [`TerminalManager`] stands beside `manager::AgentManager`; neither calls the other, both run their
//!   programs through `session::Session` and `transport/`.
//!
//! - `manager.rs` — the entries, from open to end, and the list told to clients.
//! - `order.rs` — the calls for one terminal run one after the other.
//! - `program.rs` — the shell in a PTY, and whether something runs in it.
//! - `store.rs` — the file the entries come back from after a daemon restart.
// ADR-0603
// ADR-0604

use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

mod manager;
mod order;
mod program;
mod store;
#[cfg(test)]
mod tests;

pub use manager::{Answer, Asker, Closed, Place, TerminalManager, MAX_TERMINALS};
pub use program::{LaunchRefused, Launched, ShellPrograms, TerminalLauncher};
pub use store::{FileTerminalStore, StoredTerminal, TerminalStore, TERMINALS_FILE};

/// One terminal, from its open to its end; a restart of its shell keeps it. The app's shell makes it, and on the wire it stands where an
///   agent's id does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TerminalId(pub Uuid);

impl fmt::Display for TerminalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellKind {
    PowerShell,
    Cmd,
}

impl fmt::Display for ShellKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ShellKind::PowerShell => "PowerShell",
            ShellKind::Cmd => "Command Prompt",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalState {
    /// `epoch` = this run's marker, as an agent's (`AgentProfile::epoch`).
    Running {
        epoch: u32,
    },
    /// It ended with a code other than 0, or with one nobody could read; its screen can still be subscribed to.
    Ended {
        epoch: u32,
        code: Option<i32>,
    },
    Failed {
        reason: String,
    },
    /// Not started yet: opened without a start ([`Place::open_unstarted`]), or known from the file since before the daemon was started.
    Stored,
}

/// One line of the list. `cwd` = the folder it was opened in, whatever `cd` did since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalRow {
    pub id: TerminalId,
    pub shell: ShellKind,
    pub cwd: String,
    pub cols: u16,
    pub rows: u16,
    /// Unix time in ms; for an entry from the file the time the daemon read it.
    pub opened_at: i64,
    pub state: TerminalState,
}

/// Every entry in every state, in the order they were opened: an id that is not in it is gone, never "not there yet".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalList {
    /// Grows with every change while this daemon runs, so a client can drop an older list that arrives late.
    pub rev: u64,
    pub terminals: Vec<TerminalRow>,
}

/// Who is told that the list changed — the terminals' own sink: it goes round the mail layer and the peer directory, which the agents'
///   `StatusSink` feeds.
pub trait TerminalSink: Send + Sync + 'static {
    /// ★Called under the lock that guards the list★ (an exception to ADR-0006), so that lists go out in the order of their revisions. It may
    ///   only queue: it does not block and does not call the manager.
    fn list_changed(&self, list: &TerminalList);
}

/// A call that changed nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TerminalRefused {
    #[error("terminal not found: {0}")]
    NotFound(TerminalId),
    #[error("{0} is not available on this system")]
    NotAvailable(ShellKind),
    /// A stop against a loop, not a limit a person comes near.
    #[error("{limit} terminals are open, which is the limit. Close one first")]
    Full { limit: usize },
    #[error("no start folder: the home folder of the user is not known")]
    NoHome,
    #[error("the daemon is stopping")]
    Stopping,
}
