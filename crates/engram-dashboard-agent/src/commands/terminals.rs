//! `terminal.list` and `terminal.close` — what works on the plain terminals without the app. Opening one needs a slot and is the shell's
//!   command. ★No command reads a terminal's screen or types into it★ — an exception to LLM-first control.
//!
//! ★Not in `make_table`★: a close waits for the calls that came before it, and a phone can lose its rights meanwhile. So the table is made per
//!   call, over a check of its caller that is asked once the wait is over.
// ADR-0603
// ADR-0552

use std::sync::Arc;

use engram_dashboard_command::{blocking_handler, CommandError, CommandTable, ErrorCode};
use uuid::Uuid;

use super::args::{reject_blanks, Blank};
use super::roster_queries::store_status_row;
use super::{
    TerminalCloseArgs, TerminalCloseOk, TerminalListArgs, TerminalListOk, TerminalListRow,
    TerminalShellWord, TerminalStateWord, COMMAND_SPECS,
};
use crate::terminal::{
    Closed, ShellKind, TerminalId, TerminalManager, TerminalRefused, TerminalRow, TerminalState,
};

/// The `terminal.*` table of one call. `may_start` = the last look at the caller before a close begins; its `Err` is the answer.
/// Blocking, as `make_table`.
pub fn terminal_table(
    terminals: Arc<TerminalManager>,
    may_start: impl Fn() -> Result<(), CommandError> + Send + Sync + 'static,
) -> CommandTable {
    let mut table = CommandTable::new(COMMAND_SPECS);
    let listed = Arc::clone(&terminals);
    table.plug(
        "terminal.list",
        blocking_handler(move |_: TerminalListArgs| {
            Ok::<_, CommandError>(TerminalListOk {
                terminals: listed.list().terminals.into_iter().map(row).collect(),
                store: store_status_row(listed.store_status()),
            })
        }),
    );
    table.plug(
        "terminal.close",
        blocking_handler(move |args: TerminalCloseArgs| close(&terminals, &may_start, args)),
    );
    table
}

fn close(
    terminals: &TerminalManager,
    may_start: &dyn Fn() -> Result<(), CommandError>,
    args: TerminalCloseArgs,
) -> Result<TerminalCloseOk, CommandError> {
    reject_blanks(&[("terminal", Some(&args.terminal), Blank::NeedsValue)])?;
    let id = Uuid::parse_str(args.terminal.trim()).map_err(|_| {
        CommandError::invalid_argument(
            "terminal must be the id of a terminal, as terminal.list gives it",
        )
    })?;
    let place = terminals.place(TerminalId(id));
    place.wait();
    may_start()?;
    match place.end_for_all() {
        Ok(Closed::Unknown) | Err(TerminalRefused::NotFound(_)) => Err(CommandError::not_found(
            format!("no terminal has the id {id} — it is closed already, or never was; terminal.list shows the open ones"),
        )),
        Ok(Closed::Ended | Closed::RunsOn) => Ok(TerminalCloseOk {
            terminal: id.to_string(),
        }),
        Err(refused) => Err(CommandError::of(
            ErrorCode::Conflict,
            format!("terminal {id} was not closed: {refused}"),
        )),
    }
}

fn row(row: TerminalRow) -> TerminalListRow {
    let (state, exit_code, reason) = match row.state {
        TerminalState::Running { .. } => (TerminalStateWord::Running, None, None),
        TerminalState::Ended { code, .. } => (TerminalStateWord::Ended, code, None),
        TerminalState::Failed { reason } => (TerminalStateWord::Failed, None, Some(reason)),
        TerminalState::Stored => (TerminalStateWord::Stored, None, None),
    };
    TerminalListRow {
        id: row.id.to_string(),
        shell: match row.shell {
            ShellKind::PowerShell => TerminalShellWord::PowerShell,
            ShellKind::Cmd => TerminalShellWord::Cmd,
        },
        cwd: row.cwd,
        // A clock before 1970 is the only way to a negative one.
        opened_at: u64::try_from(row.opened_at).unwrap_or(0),
        state,
        exit_code,
        reason,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Mutex;

    use engram_dashboard_base::testing::wait_until;
    use engram_dashboard_command::testing::block_on;
    use serde_json::json;

    use super::*;
    use crate::profile::{Refusal, StoreError, StoreStatus};
    use crate::terminal::{
        LaunchRefused, Launched, StoredTerminal, TerminalLauncher, TerminalList, TerminalSink,
        TerminalStore,
    };

    struct Keeps(Mutex<Vec<StoredTerminal>>, StoreStatus);

    impl TerminalStore for Keeps {
        fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError> {
            *self.0.lock().unwrap() = terminals.to_vec();
            Ok(())
        }
        fn load(&self) -> Vec<StoredTerminal> {
            self.0.lock().unwrap().clone()
        }
        fn status(&self) -> StoreStatus {
            self.1
        }
    }

    struct Untold;

    impl TerminalSink for Untold {
        fn list_changed(&self, _list: &TerminalList) {}
    }

    struct StartsNothing;

    impl TerminalLauncher for StartsNothing {
        fn has(&self, _shell: ShellKind) -> bool {
            true
        }

        fn launch(
            &self,
            _shell: ShellKind,
            _cwd: &Path,
            _cols: u16,
            _rows: u16,
        ) -> Result<Launched, LaunchRefused> {
            Err(LaunchRefused::Failed("no such folder".into()))
        }
    }

    /// A daemon that was restarted with two terminals.
    fn two_kept(status: StoreStatus) -> (Arc<TerminalManager>, [TerminalId; 2]) {
        let ids = [TerminalId(Uuid::new_v4()), TerminalId(Uuid::new_v4())];
        let kept = ids.iter().map(|id| StoredTerminal {
            id: *id,
            shell: ShellKind::PowerShell,
            cwd: "C:/work".into(),
            app_shows: true,
        });
        let manager = TerminalManager::with_launcher(
            Arc::new(Keeps(Mutex::new(kept.collect()), status)),
            Arc::new(Untold),
            Arc::new(StartsNothing),
        );
        (Arc::new(manager), ids)
    }

    fn call(
        table: &CommandTable,
        name: &str,
        mut args: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        block_on(table.call(name, &mut args).expect("in the table"))
    }

    #[test]
    fn the_list_names_every_terminal_and_the_state_of_its_file() {
        let (terminals, [stored, failed]) =
            two_kept(StoreStatus::ReadOnly(Refusal::Newer { found: 2 }));
        terminals.place(failed).start(None).unwrap();
        let table = terminal_table(terminals, || Ok(()));
        let mut out = call(&table, "terminal.list", json!({})).unwrap();
        for row in out["terminals"].as_array_mut().unwrap() {
            assert!(row["opened_at"].take().as_u64().unwrap() > 0);
        }
        let row = |id: TerminalId, state: &str, reason: serde_json::Value| {
            json!({
                "id": id.to_string(), "shell": "PowerShell", "cwd": "C:/work", "opened_at": null,
                "state": state, "exit_code": null, "reason": reason
            })
        };
        assert_eq!(
            out,
            json!({
                "terminals": [
                    row(stored, "Stored", json!(null)),
                    row(failed, "Failed", json!("no such folder")),
                ],
                "store": { "state": "ReadOnly", "reason": "Newer", "file_version": 2 }
            })
        );
    }

    #[test]
    fn a_row_carries_the_exit_code_of_an_end_and_nothing_else_of_a_run() {
        let of = |state| {
            row(TerminalRow {
                id: TerminalId(Uuid::nil()),
                shell: ShellKind::Cmd,
                cwd: "C:/work".into(),
                cols: 80,
                rows: 24,
                opened_at: 5,
                state,
            })
        };
        let running = of(TerminalState::Running { epoch: 7 });
        assert!(matches!(running.state, TerminalStateWord::Running));
        assert!(matches!(running.shell, TerminalShellWord::Cmd));
        assert_eq!((running.exit_code, running.opened_at), (None, 5));
        let ended = of(TerminalState::Ended {
            epoch: 7,
            code: Some(3),
        });
        assert!(matches!(ended.state, TerminalStateWord::Ended));
        assert_eq!((ended.exit_code, ended.reason), (Some(3), None));
    }

    #[test]
    fn a_close_takes_the_terminal_out_and_a_second_one_finds_none() {
        let (terminals, [one, other]) = two_kept(StoreStatus::Writable);
        let table = terminal_table(terminals.clone(), || Ok(()));
        let given = json!({ "terminal": format!(" {one} ") });
        let out = call(&table, "terminal.close", given.clone()).unwrap();
        assert_eq!(out, json!({ "terminal": one.to_string() }));
        assert!(!terminals.holds(one) && terminals.holds(other));

        let again = call(&table, "terminal.close", given).unwrap_err();
        assert_eq!(again.code(), ErrorCode::NotFound, "{again}");
        for wrong in ["", "bob"] {
            let refused = call(&table, "terminal.close", json!({ "terminal": wrong })).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{wrong:?}");
        }
    }

    /// The caller is looked at once more when its turn has come: a call that was stopped then ends nothing.
    #[test]
    fn a_caller_that_lost_its_right_while_it_waited_closes_nothing() {
        let (terminals, [id, _]) = two_kept(StoreStatus::Writable);
        let cut = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let table = terminal_table(terminals.clone(), {
            let cut = cut.clone();
            move || match cut.load(std::sync::atomic::Ordering::SeqCst) {
                true => Err(CommandError::of(ErrorCode::Conflict, "cut")),
                false => Ok(()),
            }
        });
        let before = terminals.place(id);
        let closing = std::thread::spawn(move || {
            call(
                &table,
                "terminal.close",
                json!({ "terminal": id.to_string() }),
            )
        });
        let waits = || terminals.somebody_waits(id);
        assert!(wait_until(std::time::Duration::from_secs(20), waits));
        cut.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(before);
        let refused = closing.join().unwrap().unwrap_err();
        assert_eq!(refused.message(), "cut");
        assert!(terminals.holds(id));
    }

    #[test]
    fn a_daemon_that_stops_closes_nothing() {
        let (terminals, [id, _]) = two_kept(StoreStatus::Writable);
        terminals.shutdown_all();
        let table = terminal_table(terminals.clone(), || Ok(()));
        let refused = call(
            &table,
            "terminal.close",
            json!({ "terminal": id.to_string() }),
        )
        .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict, "{refused}");
        assert!(terminals.holds(id));
    }
}
