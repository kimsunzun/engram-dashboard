//! Plain terminals in slots: opening one (or showing an open one again), emptying the slots of the ones that are gone, and what a close would take.
//!
//! ★A terminal this shell opened and could not place, or got no answer for, is noted as closed★ — unlike an agent (`spawn.rs`), which goes on and is
//! found in the tree, a terminal belongs to its slot. One that was open before runs on. On the PC the daemon was told
//! that the app shows it, and nobody takes that back: it counts as shown there until it is closed there, and a phone's close alone does not end it.
// ADR-0603

use engram_dashboard_protocol::{ShellKind, TerminalId, TerminalInfo};
use uuid::Uuid;

use super::notices::{announce, notify, tabs_payload};
use super::ports::{LayoutEvents, NotOpened, SubscriptionSync, TerminalHost};
use super::spawn::{free_slot_in, same_slot_at, spawn_slot_at, window_for};
use super::target_write::{lock_for, TargetError, Wrote};
use crate::layout::manager::{ViewId, ViewManager, WindowLabel};
use crate::layout::rows;
use crate::layout::spatial::SpatialToken;
use crate::layout::target::{Located, Target};
use crate::layout::terminals::CloseScope;
use crate::layout::types::SlotContent;
use crate::layout::LayoutState;

/// Where the terminal goes. The slot must be empty.
#[derive(Debug, Clone, Copy)]
pub enum TerminalPlace<'a> {
    /// The slot the word picks in the shown tab of `window`.
    At { window: &'a str, at: SpatialToken },
    /// `slot`, or the first empty one, of `tab`; without `tab` a new tab of `window` (absent = main).
    In {
        window: Option<&'a str>,
        tab: Option<Uuid>,
        slot: Option<Uuid>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalAsk {
    /// `cwd` absent = the user's home.
    New {
        shell: ShellKind,
        cwd: Option<String>,
        /// `true` = its shell is started now: for an agent, whose slot may be in no window that is built. `false` = the slot starts it once it has its size
        /// (`ShellTerminalSlot.tsx`).
        start: bool,
    },
    /// One of the daemon's list.
    Listed(TerminalId),
}

impl TerminalAsk {
    /// Exactly one of the two: a shell to open, or the id of an open terminal, which has a folder already. `start` is for the first only.
    pub fn of(
        shell: Option<ShellKind>,
        cwd: Option<String>,
        terminal: Option<TerminalId>,
        start: bool,
    ) -> Result<Self, String> {
        match (shell, terminal) {
            (Some(shell), None) => Ok(Self::New { shell, cwd, start }),
            (None, Some(_)) if cwd.is_some() => {
                Err("cwd only goes with shell: an open terminal has its folder".into())
            }
            (None, Some(id)) => Ok(Self::Listed(id)),
            (Some(_), Some(_)) | (None, None) => {
                Err("give one of shell (a new terminal) or terminal (the id of an open one)".into())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenTerminalError {
    /// The word picked no area in that window's shown tab, or one that is not empty.
    #[error("{0}. Nothing was opened.")]
    Unplaced(TargetError),
    /// Before the daemon was asked, or by the daemon: there is no new terminal, and the slot is as it was.
    #[error("{0}. Nothing was opened.")]
    Refused(String),
    /// The daemon may have opened it or has it, and no slot shows it; the text says what becomes of it.
    #[error("{0}")]
    NotPlaced(String),
}

/// The place, checked before the daemon is asked; it is looked up again when the terminal is there.
enum Checked {
    At {
        target: Target,
        slot: (ViewId, Uuid),
    },
    In {
        window: WindowLabel,
        tab: Option<ViewId>,
        slot: Option<Uuid>,
    },
}

/// Opens a terminal, or takes one that is open, and shows it in an empty slot. Checks the place and the terminal first, asks the daemon with no
/// lock held, then places under one lock. A terminal whose shell did not start is placed too: its slot says why.
pub async fn open_terminal(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn TerminalHost,
    place: TerminalPlace<'_>,
    ask: TerminalAsk,
) -> Result<Wrote<TerminalInfo>, OpenTerminalError> {
    use OpenTerminalError::{NotPlaced, Refused};
    let checked = check(state, place)?;
    let id = match &ask {
        TerminalAsk::New { .. } => Uuid::new_v4(),
        TerminalAsk::Listed(id) => *id,
    };
    let terminals = host.terminals();
    // Until the slot holds it: a list that came in between lacks it, and a close noted before must not go out now.
    let _opening = terminals
        .opening(id)
        .map_err(|_| Refused(format!("terminal {id} is being closed")))?;

    let made_here = matches!(ask, TerminalAsk::New { .. });
    let answer = match ask {
        TerminalAsk::New { shell, cwd, start } => host.open(id, shell, cwd, start).await,
        TerminalAsk::Listed(id) => host.show(id).await,
    };
    // What becomes of a terminal no slot shows: noted as closed when this shell made it, left running when it was there before (head).
    let let_go = |mgr: &mut ViewManager| {
        if made_here {
            mgr.close_terminals([id]);
        }
    };
    let fate = if made_here {
        "it is closed again"
    } else {
        // "may": without an answer nobody knows, and on a phone the daemon was told nothing.
        "it runs on and may count as shown on the PC until it is closed there"
    };
    let row = match answer {
        Ok(row) => row,
        Err(NotOpened::Refused(text)) if made_here => return Err(Refused(text)),
        // Gone only by the newest list's word: the daemon refuses for other reasons too, such as a full lane.
        Err(NotOpened::Refused(text)) => {
            return Err(Refused(if terminals.list_lacks(id) {
                format!("terminal {id} is not open any more ({text}; terminal.list shows the open ones)")
            } else {
                format!("terminal {id} could not be shown ({text})")
            }))
        }
        Err(NotOpened::NoAnswer(text)) => {
            let mut mgr = lock_for(state).map_err(|e| NotPlaced(e.to_string()))?;
            let_go(&mut mgr);
            return Err(NotPlaced(format!(
                "no answer came about terminal {id} ({text}) — if it is open, {fate}"
            )));
        }
    };

    let (at, layout, tabs, rows) = {
        let mut mgr = lock_for(state).map_err(|e| NotPlaced(e.to_string()))?;
        let free = match &checked {
            Checked::At { target, slot } => same_slot_at(&mgr, target, *slot),
            Checked::In { window, tab, slot } => free_slot_in(&mut mgr, window, *tab, *slot),
        };
        let placed = free.and_then(|(view, slot)| {
            let content = SlotContent::Terminal {
                terminal_id: row.id,
                shell: row.shell,
            };
            mgr.set_slot_content(view, slot, content)
                .map(|()| (view, slot))
                .map_err(|e| e.to_string())
        });
        let (view, slot) = match placed {
            Ok(placed) => placed,
            Err(reason) => {
                let_go(&mut mgr);
                return Err(NotPlaced(format!(
                    "terminal {id} could not be placed ({reason}) — {fate}"
                )));
            }
        };
        let window = mgr.owner_of(view).cloned().unwrap_or_default();
        let layout = mgr.snapshot(view).ok();
        let tabs = tabs_payload(&mgr, &window);
        subs.resync(&mut mgr);
        let rows = rows::rows_of_views(&mgr, &[view]);
        let at = Located {
            window,
            view,
            slot: Some(slot),
        };
        (at, layout, tabs, rows)
    };
    notify(events, layout, tabs);
    tracing::info!(terminal = %id, window = %at.window, view = %at.view, new = made_here, "terminal placed (open_terminal)");
    Ok(Wrote { at, out: row, rows })
}

fn check(state: &LayoutState, place: TerminalPlace<'_>) -> Result<Checked, OpenTerminalError> {
    use OpenTerminalError::{Refused, Unplaced};
    let mgr = lock_for(state).map_err(Unplaced)?;
    match place {
        TerminalPlace::At { window, at } => {
            let target = Target::At {
                token: at,
                window: Some(window.to_string()),
            };
            let slot = spawn_slot_at(&mgr, &target).map_err(Unplaced)?;
            Ok(Checked::At { target, slot })
        }
        TerminalPlace::In {
            tab: None,
            slot: Some(_),
            ..
        } => Err(Refused(
            "cannot name a slot of a tab that is yet to be made — omit slot or name its tab".into(),
        )),
        TerminalPlace::In { window, tab, slot } => {
            let window = window_for(&mgr, window, tab).map_err(Refused)?;
            if let Some(tab) = tab {
                mgr.resolve_spawn_slot(tab, slot)
                    .map_err(|e| Refused(e.to_string()))?;
            }
            Ok(Checked::In { window, tab, slot })
        }
    }
}

/// Empties every slot whose terminal the daemon has no more (`gone`): its shell ended well, or another device or an agent closed it.
pub fn empty_gone_terminals(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    gone: impl Fn(TerminalId) -> bool,
) -> Result<(), String> {
    let (layouts, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let changed = mgr.empty_terminal_slots(gone);
        if changed.is_empty() {
            return Ok(());
        }
        let layouts: Vec<_> = changed
            .iter()
            .filter_map(|view| mgr.snapshot(*view).ok())
            .collect();
        let mut windows: Vec<WindowLabel> = changed
            .iter()
            .filter_map(|view| mgr.owner_of(*view).cloned())
            .collect();
        windows.sort();
        windows.dedup();
        let tabs: Vec<_> = windows
            .iter()
            .filter_map(|window| tabs_payload(&mgr, window))
            .collect();
        subs.resync(&mut mgr);
        (layouts, tabs)
    };
    announce(events, &layouts, &tabs);
    Ok(())
}

/// The terminals no slot would show any more if `scope` were closed (for a slot: also emptied, or filled with something else).
pub fn terminals_leaving(
    state: &LayoutState,
    scope: &CloseScope,
) -> Result<Vec<TerminalId>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.terminals_leaving(scope)
}

/// The terminals some slot of this device shows, in id order.
pub fn shown_terminals(state: &LayoutState) -> Result<Vec<TerminalId>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(mgr.shown_terminals().into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_asked_for_by_a_shell_or_by_an_id_and_a_folder_goes_with_the_shell() {
        let (shell, id) = (ShellKind::Cmd, Uuid::from_u128(1));
        let cwd = || Some("C:/work".to_string());
        for start in [true, false] {
            assert_eq!(
                TerminalAsk::of(Some(shell), cwd(), None, start),
                Ok(TerminalAsk::New {
                    shell,
                    cwd: cwd(),
                    start
                })
            );
        }
        assert_eq!(
            TerminalAsk::of(None, None, Some(id), true),
            Ok(TerminalAsk::Listed(id))
        );
        for (shell, cwd, id) in [
            (None, cwd(), Some(id)),
            (Some(shell), None, Some(id)),
            (None, None, None),
        ] {
            assert!(TerminalAsk::of(shell, cwd, id, true).is_err());
        }
    }
}
