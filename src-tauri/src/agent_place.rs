//! "Go to location" on an agent: brings forward the place that shows it, and opens nothing (PRD S25 SD17). In this order: its preset window if open, its
//! preset slot, its row in an agent tree: that of the calling window, of main, of the other tab windows by number.
//! - The row is asked of the page (`src/commands/agentLinks.ts`): [`EVT_SHOW_ROW`] with a number, answered through [`RowAsks::answer`] by the same window. No answer in
//!   [`ROW_WAIT`] counts as "not here".
//! - ★A page selects the row only when the answer to its answer says it was chosen★: one that answers after the wait leaves its tree alone, for another window was asked.
// ADR-0591 decision 9 · ADR-0594

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_command::CommandError;
use uuid::Uuid;

use crate::layout::target::windows_in_order;
use crate::layout::LayoutState;
use crate::light_window::{LightWindowKey, LightWindows, PortFuture};

/// Shell → one tab window: say whether your tree has this agent's row, and select it as a person's own press would when you are told that you were chosen.
pub const EVT_SHOW_ROW: &str = "agent-tree:show-row";

/// The page only looks in its tree. Our own value, unverified.
const ROW_WAIT: Duration = Duration::from_secs(1);

/// The payload of [`EVT_SHOW_ROW`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct RowAsk {
    pub agent: String,
    /// Handed back with the answer.
    #[ts(type = "number")]
    pub ask: u64,
}

/// What came forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum AgentPlace {
    /// Its preset window.
    Window,
    /// Its preset slot.
    Slot,
    /// Its agent tree row.
    Row,
    None,
}

pub trait AgentPlacePort: Send + Sync {
    /// The bus `slot.focusLast` for the agent's preset slot; `Ok(false)` = none is open.
    fn focus_slot(&self, agent: Uuid) -> PortFuture<'_, Result<bool, CommandError>>;
    /// Sends [`EVT_SHOW_ROW`] to `window`.
    fn ask_row(&self, window: &str, ask: RowAsk);
    fn bring_forward(&self, window: &str) -> Result<(), String>;
}

/// The questions for a row that wait for their answer.
#[derive(Default)]
pub struct RowAsks(Mutex<Waiting>);

#[derive(Default)]
struct Waiting {
    last: u64,
    /// Number → the window asked.
    asked: HashMap<u64, (String, tokio::sync::oneshot::Sender<()>)>,
}

impl RowAsks {
    /// `window`'s answer to question `ask`: whether its tree has the row. `true` = it was chosen and selects the row now; `false` for one without the row, one that
    /// came too late, and one from a window not asked.
    pub fn answer(&self, window: &str, ask: u64, found: bool) -> bool {
        let mut waiting = sync::lock(&self.0);
        if waiting.asked.get(&ask).is_none_or(|(to, _)| to != window) {
            return false;
        }
        let Some((_, chosen)) = waiting.asked.remove(&ask) else {
            return false;
        };
        // Dropped without a word = not here.
        found && chosen.send(()).is_ok()
    }

    /// Whether `window` was chosen: it has the row and said so in time.
    async fn ask(&self, port: &dyn AgentPlacePort, window: &str, agent: Uuid) -> bool {
        let (chosen, mut answered) = tokio::sync::oneshot::channel();
        let ask = {
            let mut waiting = sync::lock(&self.0);
            waiting.last += 1;
            let ask = waiting.last;
            waiting.asked.insert(ask, (window.to_owned(), chosen));
            ask
        };
        port.ask_row(
            window,
            RowAsk {
                agent: agent.to_string(),
                ask,
            },
        );
        let in_time = tokio::time::timeout(ROW_WAIT, &mut answered).await;
        // Taken back under the lock the answer goes through: an answer that came as the wait ended was told that it was chosen, and counts.
        sync::lock(&self.0).asked.remove(&ask);
        match in_time {
            Ok(answer) => answer.is_ok(),
            Err(_) => answered.try_recv().is_ok(),
        }
    }
}

/// Module head. `caller` = the window it was pressed in. Never on the main thread ([`crate::light_window::LightTurn::show`]).
pub async fn show(
    windows: &LightWindows,
    layout: &LayoutState,
    asks: &RowAsks,
    port: &dyn AgentPlacePort,
    caller: &str,
    agent: Uuid,
) -> Result<AgentPlace, CommandError> {
    {
        let turn = windows
            .turn(LightWindowKey::AgentPresets(agent.to_string()))
            .await;
        if let Some(label) = turn.keep_open() {
            if turn.raise(&label, true).await {
                return Ok(AgentPlace::Window);
            }
        }
    }
    if port.focus_slot(agent).await? {
        return Ok(AgentPlace::Slot);
    }
    for window in tab_windows(layout, caller) {
        if asks.ask(port, &window, agent).await {
            if window != caller {
                port.bring_forward(&window)
                    .map_err(CommandError::internal)?;
            }
            return Ok(AgentPlace::Row);
        }
    }
    Ok(AgentPlace::None)
}

// Every tab window by number, so main first, with `caller` before it. A light window has no agent tree and is not among them.
fn tab_windows(layout: &LayoutState, caller: &str) -> Vec<String> {
    let mgr = sync::lock(&layout.0);
    let mut labels: Vec<String> = windows_in_order(&mgr)
        .into_iter()
        .map(|(label, _)| label.clone())
        .collect();
    // Stable: the others keep their order.
    labels.sort_by_key(|label| label != caller);
    labels
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::layout::MAIN_WINDOW_LABEL;
    use crate::light_window::testing::FakeHost;
    use crate::light_window::{Asker, LightWindowHost};

    /// Pages that answer at once; `silent` ones never do.
    #[derive(Default)]
    struct Pages {
        asks: Arc<RowAsks>,
        slot: bool,
        rows_in: Vec<&'static str>,
        silent: Vec<&'static str>,
        /// Every step, in order.
        steps: Mutex<Vec<String>>,
    }

    impl AgentPlacePort for Pages {
        fn focus_slot(&self, _agent: Uuid) -> PortFuture<'_, Result<bool, CommandError>> {
            sync::lock(&self.steps).push("slot".into());
            Box::pin(async { Ok(self.slot) })
        }
        fn ask_row(&self, window: &str, ask: RowAsk) {
            sync::lock(&self.steps).push(format!("ask {window}"));
            if !self.silent.contains(&window) {
                // Another window cannot answer for this one.
                assert!(!self.asks.answer("light-9", ask.ask, true));
                let has_row = self.rows_in.contains(&window);
                assert_eq!(self.asks.answer(window, ask.ask, has_row), has_row);
            }
        }
        fn bring_forward(&self, window: &str) -> Result<(), String> {
            sync::lock(&self.steps).push(format!("raise {window}"));
            Ok(())
        }
    }

    struct World {
        host: Arc<FakeHost>,
        windows: LightWindows,
        layout: LayoutState,
        /// The label of an open light window.
        light: String,
    }

    /// Main and two pop-outs, `slot-popup-2` with the lower number.
    async fn world() -> World {
        let host = Arc::new(FakeHost::default());
        let windows = LightWindows::new(Arc::clone(&host) as Arc<dyn LightWindowHost>);
        let light = windows
            .turn(LightWindowKey::LaunchBlocked("blocked".into()))
            .await
            .show("", &Asker::default())
            .await
            .unwrap()
            .window;
        let layout = LayoutState::new();
        for label in ["slot-popup-2", "slot-popup-1"] {
            sync::lock(&layout.0).create_window(label).unwrap();
        }
        World {
            host,
            windows,
            layout,
            light,
        }
    }

    impl World {
        async fn go(&self, pages: &Pages, caller: &str, agent: Uuid) -> (AgentPlace, Vec<String>) {
            let place = show(
                &self.windows,
                &self.layout,
                &pages.asks,
                pages,
                caller,
                agent,
            )
            .await
            .unwrap();
            assert!(
                sync::lock(&pages.asks.0).asked.is_empty(),
                "no question is left"
            );
            (place, std::mem::take(&mut *sync::lock(&pages.steps)))
        }
    }

    #[tokio::test]
    async fn an_open_preset_window_comes_first_in_a_tab_window_too_and_none_is_opened() {
        let w = world().await;
        let agent = Uuid::new_v4();
        let pages = Pages {
            slot: true,
            ..Pages::default()
        };
        assert_eq!(w.go(&pages, "main", agent).await.0, AgentPlace::Slot);
        assert_eq!(w.host.opened.lock().unwrap().len(), 1, "none is opened");
        let presets = w
            .windows
            .turn(LightWindowKey::AgentPresets(agent.to_string()))
            .await
            .show("", &Asker::default())
            .await
            .unwrap()
            .window;
        for caller in ["main", w.light.as_str()] {
            assert_eq!(
                w.go(&pages, caller, agent).await,
                (AgentPlace::Window, vec![])
            );
            assert_eq!(
                w.host.raised.lock().unwrap().last(),
                Some(&(presets.clone(), true))
            );
        }
    }

    #[tokio::test]
    async fn the_calling_window_is_asked_for_the_row_first_then_main_then_the_others_by_number() {
        let w = world().await;
        let none = Pages::default();
        let steps = |asked: [&str; 3]| -> Vec<String> {
            std::iter::once("slot".to_owned())
                .chain(asked.map(|window| format!("ask {window}")))
                .collect()
        };
        for (caller, asked) in [
            (MAIN_WINDOW_LABEL, ["main", "slot-popup-2", "slot-popup-1"]),
            ("slot-popup-1", ["slot-popup-1", "main", "slot-popup-2"]),
            // It has no agent tree.
            (&w.light, ["main", "slot-popup-2", "slot-popup-1"]),
        ] {
            assert_eq!(
                w.go(&none, caller, Uuid::new_v4()).await,
                (AgentPlace::None, steps(asked)),
                "{caller}"
            );
        }
    }

    #[tokio::test]
    async fn the_first_window_with_the_row_ends_the_search_and_comes_forward_unless_it_is_the_caller(
    ) {
        let w = world().await;
        let pages = Pages {
            rows_in: vec!["slot-popup-1", "slot-popup-2"],
            ..Pages::default()
        };
        let steps =
            |steps: &[&str]| -> Vec<String> { steps.iter().map(|s| (*s).to_owned()).collect() };
        assert_eq!(
            w.go(&pages, "main", Uuid::new_v4()).await,
            (
                AgentPlace::Row,
                steps(&["slot", "ask main", "ask slot-popup-2", "raise slot-popup-2"])
            )
        );
        assert_eq!(
            w.go(&pages, "slot-popup-1", Uuid::new_v4()).await,
            (AgentPlace::Row, steps(&["slot", "ask slot-popup-1"]))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_window_that_does_not_answer_is_passed_over_and_its_late_answer_does_not_choose_it() {
        let w = world().await;
        let pages = Pages {
            rows_in: vec!["main"],
            silent: vec!["slot-popup-1"],
            ..Pages::default()
        };
        let before = tokio::time::Instant::now();
        let (place, _) = w.go(&pages, "slot-popup-1", Uuid::new_v4()).await;
        assert_eq!(place, AgentPlace::Row);
        assert_eq!(before.elapsed(), ROW_WAIT);
        assert!(
            !pages.asks.answer("slot-popup-1", 1, true),
            "another window was asked after it, so it leaves its tree alone"
        );
    }
}
