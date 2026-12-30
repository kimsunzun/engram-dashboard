//! The preset window: a light window (`crate::light_window`) with one agent's preset editor, one per agent. A PC shows it for the agent tree's "Presets…" (`show_agent_presets`)
//! and for `agentPresets.open` without an area; both call [`show`]. What the page shows it reads itself, so the shell keeps nothing of it.
// ADR-0591 · PRD S25 R30

use engram_dashboard_command::{CommandError, ErrorCode};
use uuid::Uuid;

use crate::layout::LayoutState;
use crate::light_window::{Asker, LightShow, LightWindowKey, LightWindows};

/// Opens `agent`'s window, or brings the open one forward where it stands. `CONFLICT` = no UI (ADR-0447), `INTERNAL` = it could not be
/// built; nothing is left open then. Never on the main thread ([`crate::light_window::LightTurn::show`]).
pub async fn show(
    windows: &LightWindows,
    state: &LayoutState,
    agent: Uuid,
    asker: &Asker,
) -> Result<LightShow, CommandError> {
    let agent = agent.to_string();
    let turn = windows
        .turn(LightWindowKey::AgentPresets(agent.clone()))
        .await;
    windows
        .require_ui()
        .map_err(|text| CommandError::of(ErrorCode::Conflict, text))?;
    turn.show(&name_of(state, &agent).unwrap_or_default(), asker)
        .await
        .map_err(|why| CommandError::internal(format!("the preset window did not open: {why}")))
}

/// For the titles only; `None` = not in the name ledger.
pub(crate) fn name_of(state: &LayoutState, agent: &str) -> Option<String> {
    state
        .0
        .lock()
        .ok()
        .and_then(|mgr| mgr.agent_name(agent).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use super::*;
    use crate::light_window::testing::FakeHost;
    use crate::light_window::{LightShown, LightWindowHost};
    use crate::window_size::WindowSize;

    struct World {
        host: Arc<FakeHost>,
        windows: LightWindows,
        state: LayoutState,
    }

    fn world() -> World {
        let host = Arc::new(FakeHost::default());
        World {
            windows: LightWindows::new(Arc::clone(&host) as Arc<dyn LightWindowHost>),
            host,
            state: LayoutState::new(),
        }
    }

    impl World {
        async fn show(&self, agent: Uuid, asker: &Asker) -> Result<LightShow, CommandError> {
            show(&self.windows, &self.state, agent, asker).await
        }
    }

    #[tokio::test]
    async fn one_window_per_agent_named_after_it_and_apart_from_its_launch_blocked_one() {
        let w = world();
        let (agent, other) = (Uuid::new_v4(), Uuid::new_v4());
        w.state
            .0
            .lock()
            .unwrap()
            .update_agent_names(&[(agent.to_string(), "reviewer".into())]);
        w.windows
            .turn(LightWindowKey::LaunchBlocked(agent.to_string()))
            .await
            .show("reviewer", &Asker::default())
            .await
            .unwrap();

        let first = w.show(agent, &Asker::default()).await.unwrap();
        assert_eq!(first.shown, LightShown::Opened);
        let again = w.show(agent, &Asker::default()).await.unwrap();
        assert_eq!(
            again,
            LightShow {
                shown: LightShown::Reused,
                window: first.window.clone()
            }
        );
        let of_other = w.show(other, &Asker::default()).await.unwrap();
        assert_eq!(of_other.shown, LightShown::Opened);

        let opened = w.host.opened.lock().unwrap().clone();
        let names: Vec<_> = opened.iter().map(|o| (&o.key, o.name.as_str())).collect();
        assert_eq!(
            names,
            [
                (
                    &LightWindowKey::LaunchBlocked(agent.to_string()),
                    "reviewer"
                ),
                (&LightWindowKey::AgentPresets(agent.to_string()), "reviewer"),
                (&LightWindowKey::AgentPresets(other.to_string()), ""),
            ]
        );
        assert_eq!(opened[1].key.first_size(), WindowSize::Narrow);
        assert_eq!(
            w.windows.view_of(&first.window).unwrap().name,
            "reviewer",
            "the page's first title"
        );
    }

    #[tokio::test]
    async fn no_ui_and_a_failed_build_are_refused_with_nothing_left_open() {
        let w = world();
        w.host.no_ui.store(true, Ordering::SeqCst);
        let refused = w.show(Uuid::new_v4(), &Asker::default()).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict);
        assert_eq!(refused.message(), "no UI");
        w.host.no_ui.store(false, Ordering::SeqCst);
        w.host.fail_open.store(true, Ordering::SeqCst);
        let refused = w.show(Uuid::new_v4(), &Asker::default()).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Internal);
        assert!(refused.message().contains("build failed"));
        assert!(w.windows.list().is_empty());
    }
}
