//! A plain terminal as the clients see it: PowerShell or Command Prompt, opened in a slot. It is no agent and stands in no agent list.
// ADR-0603

use ts_rs::TS;

use crate::ids::TerminalId;

/// Which shell a plain terminal runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub enum ShellKind {
    PowerShell,
    Cmd,
}

/// One row of [`crate::AgentEvent::TerminalListUpdated`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct TerminalInfo {
    #[ts(type = "string")]
    pub id: TerminalId,
    pub shell: ShellKind,
    /// The folder it was opened in, whatever `cd` did since.
    pub cwd: String,
    /// The size a phone draws it at (ADR-0555).
    pub cols: u16,
    pub rows: u16,
    /// Unix time in ms; for a terminal kept over a daemon restart the time that daemon started.
    #[ts(type = "number")]
    pub opened_at: i64,
    pub state: TerminalState,
}

/// Where a terminal stands. One that ended with code 0 or was closed has no row any more.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[serde(tag = "type")]
#[ts(export)]
pub enum TerminalState {
    /// `epoch` = this run's marker, the one its output frames carry; compared only for equality.
    Running { epoch: u32 },
    /// It ended with a code other than 0, or with one nobody could read (`null`). Its last screen can still be subscribed to.
    Ended { epoch: u32, code: Option<i32> },
    /// It could not be started; `reason` is for the person who reads the slot.
    Failed { reason: String },
    /// Not started yet: opened without a start, or known from before the daemon was restarted.
    Stored,
}
