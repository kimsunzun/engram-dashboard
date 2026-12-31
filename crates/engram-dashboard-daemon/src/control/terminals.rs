//! The `terminal.*` commands in the daemon's table: the agent crate's declarations and handlers, over the caller of each call.
// ADR-0603

use std::sync::Arc;

use engram_dashboard_agent::commands::terminal_table;
use engram_dashboard_agent::terminal::TerminalManager;
use engram_dashboard_command::{
    CommandDecl, CommandError, CommandFuture, CommandSpec, CommandTable,
};

use super::commands::may_start;
use crate::command_delivery::Caller;

/// ★The table is not handed out★: the only way to its handlers is [`TerminalCommands::call`].
pub(super) struct TerminalCommands {
    terminals: Arc<TerminalManager>,
    /// For what does not depend on the caller; never called.
    declared: CommandTable,
}

impl TerminalCommands {
    pub(super) fn new(terminals: Arc<TerminalManager>) -> Self {
        Self {
            declared: terminal_table(terminals.clone(), || Ok(())),
            terminals,
        }
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.declared.contains(name)
    }

    pub(super) fn specs(&self) -> impl Iterator<Item = &'static CommandSpec> + '_ {
        self.declared.specs()
    }

    pub(super) fn decls(&self) -> Vec<CommandDecl> {
        self.declared.decls()
    }

    /// The argument check (ADR-0157), then the handler's future — blocking, finished on its first poll.
    pub(super) fn call(
        &self,
        name: &str,
        args: &mut serde_json::Value,
        caller: &Caller,
    ) -> Result<CommandFuture, CommandError> {
        let (asked, caller) = (name.to_owned(), caller.clone());
        let table = terminal_table(self.terminals.clone(), move || may_start(&asked, &caller));
        table.check_args(name, args)?;
        table
            .call(name, args)
            .ok_or_else(|| CommandError::internal(format!("'{name}' is not in the terminal table")))
    }
}
