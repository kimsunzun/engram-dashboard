//! The graph window: a light window (`crate::light_window`) with one Reference Graph viewer, one for the app, and the way of a request to the viewer it
//! goes to on a PC ([`show`]). A person's "Show in reference graph" always goes to the window; an LLM's `referenceGraph.show` to the viewer touched
//! last (`crate::layout::reference_graph`), and brings nothing open forward.
// ADR-0591 · ADR-0427

use std::sync::MutexGuard;
use std::time::Instant;

use engram_dashboard_command::{CommandError, ErrorCode};
use uuid::Uuid;

use crate::layout::reference_graph::{
    within, GraphShowRequest, GraphShown, GraphViewer, GraphViewerError,
};
use crate::layout::{LayoutState, ViewManager};
use crate::light_window::{Asker, LightWindowKey, LightWindows};

/// One request and who asks. `asker.focus` = a person: the graph window takes it, whatever stands in a slot.
pub struct GraphAsk {
    pub request: GraphShowRequest,
    pub asker: Asker,
    /// An LLM asked for the window by name.
    pub in_window: bool,
}

/// Where a request went, and the viewer the caller tells to take it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphSent {
    pub viewer: Uuid,
    pub shown: GraphShown,
}

/// Stores `ask.request` with the viewer it goes to, opening the graph window when that is not open. `deadline` is read once, after the wait for the
/// window's show turn. `CONFLICT` = no UI (ADR-0447), `INTERNAL` = past the deadline (nothing changed) or the window could not be built (nothing is left
/// open). Never on the main thread ([`crate::light_window::LightTurn::show`]).
pub async fn show(
    windows: &LightWindows,
    state: &LayoutState,
    ask: GraphAsk,
    deadline: impl FnOnce() -> Result<Option<Instant>, GraphViewerError>,
) -> Result<GraphSent, CommandError> {
    let GraphAsk {
        request,
        asker,
        in_window,
    } = ask;
    let person = asker.focus;
    let turn = windows.turn(LightWindowKey::ReferenceGraph).await;
    windows
        .require_ui()
        .map_err(|text| CommandError::of(ErrorCode::Conflict, text))?;
    let refused = |e: GraphViewerError| CommandError::internal(e.to_string());
    let deadline = deadline().map_err(refused)?;
    let reserved = turn.reserve("", &asker);
    let sent = |viewer, window, opened| GraphSent {
        viewer,
        shown: GraphShown {
            window,
            slot: None,
            opened,
        },
    };
    // Under one lock, the commit point: nothing asks the deadline after it. No OS window call in here (ADR-0006).
    let (mut viewer, open) = {
        let mut mgr = locked(state)?;
        within(deadline, Instant::now()).map_err(refused)?;
        let chosen = if person || in_window {
            GraphViewer::Window
        } else {
            mgr.choose_graph_viewer(turn.label().as_deref())
        };
        if let GraphViewer::Slot { slot, .. } = chosen {
            let window = mgr.queue_graph_request(slot, request).map_err(refused)?;
            return Ok(GraphSent {
                viewer: slot,
                shown: GraphShown {
                    window,
                    slot: Some(slot),
                    opened: false,
                },
            });
        }
        let open = turn
            .keep_open()
            .and_then(|label| Some((mgr.graph_window_viewer(&label)?, label)));
        match open {
            Some((viewer, label)) => {
                mgr.queue_graph_request(viewer, request.clone())
                    .map_err(refused)?;
                if person {
                    mgr.touch_graph_window(now_ms());
                }
                (viewer, Some(label))
            }
            None => (enter(&mut mgr, reserved.label(), &request, person), None),
        }
    };
    if let Some(label) = open {
        // ADR-0502 decision 10: an LLM's request brings nothing open forward.
        if !person || turn.raise(&label, true).await {
            return Ok(sent(viewer, label, false));
        }
        // Gone meanwhile: the request moves to a window of its own.
        viewer = enter(&mut *locked(state)?, reserved.label(), &request, person);
    }
    let label = reserved.label().to_owned();
    match turn.build(reserved) {
        Ok(label) => Ok(sent(viewer, label, true)),
        Err(why) => {
            forget(state, &label);
            Err(CommandError::internal(format!(
                "the reference graph window did not open: {why}"
            )))
        }
    }
}

/// Before the build, so that a page which registers early finds its request.
// ADR-0493: what a person is shown counts as touched, as a slot the shell shows does.
fn enter(mgr: &mut ViewManager, label: &str, request: &GraphShowRequest, person: bool) -> Uuid {
    let viewer = mgr.enter_graph_window(label, request.clone());
    if person {
        mgr.touch_graph_window(now_ms());
    }
    viewer
}

/// The graph viewers' part of a light window that is gone; another window's label changes nothing.
pub fn forget(state: &LayoutState, label: &str) {
    match state.0.lock() {
        Ok(mut mgr) => mgr.forget_graph_window(label),
        Err(e) => tracing::warn!(label, error = %e, "graph window: entry not dropped"),
    }
}

fn locked(state: &LayoutState) -> Result<MutexGuard<'_, ViewManager>, CommandError> {
    state
        .0
        .lock()
        .map_err(|e| CommandError::internal(e.to_string()))
}

fn now_ms() -> u64 {
    u64::try_from(engram_dashboard_base::time::now_epoch_ms()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::layout::types::SlotContent;
    use crate::layout::{tree, MAIN_WINDOW_LABEL};
    use crate::light_window::testing::FakeHost;
    use crate::light_window::{BlockAnchor, CloseRequest, LightWindowHost};
    use crate::window_size::WindowSize;

    const MAIN: &str = MAIN_WINDOW_LABEL;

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

    fn request(node: &str) -> GraphShowRequest {
        GraphShowRequest {
            target: None,
            search: Some(node.to_owned()),
            fit: false,
        }
    }

    fn person(window: &str) -> Asker {
        Asker {
            window: Some(window.to_owned()),
            anchor: Some(BlockAnchor {
                x: 0.0,
                y: 0.0,
                w: 800.0,
                h: 600.0,
            }),
            focus: true,
        }
    }

    impl World {
        async fn ask(
            &self,
            node: &str,
            asker: Asker,
            in_window: bool,
        ) -> Result<GraphSent, CommandError> {
            let ask = GraphAsk {
                request: request(node),
                asker,
                in_window,
            };
            show(&self.windows, &self.state, ask, || Ok(None)).await
        }

        async fn person(&self, node: &str) -> GraphSent {
            self.ask(node, person(MAIN), false).await.unwrap()
        }

        async fn llm(&self, node: &str) -> GraphSent {
            self.ask(node, Asker::default(), false).await.unwrap()
        }

        /// Main's one slot as a graph.
        fn graph_slot(&self) -> Uuid {
            let mut mgr = self.state.0.lock().unwrap();
            let view = mgr.list_tabs(MAIN).unwrap().active;
            let slot = tree::first_slot_id(&mgr.snapshot(view).unwrap().layout);
            mgr.set_slot_content(view, slot, SlotContent::ReferenceGraph)
                .unwrap();
            slot
        }

        /// What the mounted page of `sent`'s viewer takes.
        fn take(&self, sent: &GraphSent) -> Option<String> {
            let mut mgr = self.state.0.lock().unwrap();
            let window = &sent.shown.window;
            mgr.register_graph_viewer(sent.viewer, "page".into(), window)
                .ok()?;
            mgr.take_graph_request(sent.viewer, "page", window)?.search
        }

        fn opened(&self) -> usize {
            self.host.opened.lock().unwrap().len()
        }
    }

    #[tokio::test]
    async fn a_person_gets_the_window_with_the_focus_even_with_a_graph_in_a_slot() {
        let w = world();
        let slot = w.graph_slot();
        let first = w.person("one").await;
        assert_eq!((first.shown.slot, first.shown.opened), (None, true));
        assert_eq!(w.take(&first).as_deref(), Some("one"));
        {
            let opened = w.host.opened.lock().unwrap();
            assert_eq!(opened[0].key.first_size(), WindowSize::Large);
            assert_eq!(opened[0].owner, MAIN);
            assert_eq!(opened[0].anchor.as_ref().unwrap().1.w, 800.0);
            assert!(opened[0].focus);
        }
        let again = w.person("two").await;
        assert_eq!(again.shown.window, first.shown.window);
        assert_eq!(again.viewer, first.viewer);
        assert!(!again.shown.opened);
        assert_eq!(
            w.host.raised.lock().unwrap().clone(),
            [(first.shown.window.clone(), true)]
        );
        assert_eq!(w.take(&again).as_deref(), Some("two"));
        let of_slot = GraphSent {
            viewer: slot,
            shown: GraphShown {
                window: MAIN.into(),
                slot: Some(slot),
                opened: false,
            },
        };
        assert_eq!(w.take(&of_slot), None, "the slot's viewer got nothing");
    }

    #[tokio::test]
    async fn an_llm_drives_the_viewer_touched_last_and_raises_nothing_open() {
        let w = world();
        let none_open = w.llm("a").await;
        assert_eq!((none_open.shown.slot, none_open.shown.opened), (None, true));
        assert!(!w.host.opened.lock().unwrap()[0].focus);
        let reused = w.llm("b").await;
        assert_eq!(reused.shown.window, none_open.shown.window);
        assert!(!reused.shown.opened);
        assert_eq!(
            w.take(&reused).as_deref(),
            Some("b"),
            "the newer one replaces"
        );

        let slot = w.graph_slot();
        assert_eq!(w.llm("c").await.shown.slot, Some(slot), "none was touched");
        // What a person asked for is what they look at.
        w.person("d").await;
        assert_eq!(w.llm("e").await.shown.slot, None);
        let mut mgr = w.state.0.lock().unwrap();
        mgr.register_graph_viewer(slot, "s".into(), MAIN).unwrap();
        assert!(mgr.touch_graph_viewer(slot, "s", now_ms() + 1_000, MAIN));
        drop(mgr);
        assert_eq!(w.llm("f").await.shown.slot, Some(slot));
        let by_name = w.ask("g", Asker::default(), true).await.unwrap();
        assert_eq!(by_name.shown.window, none_open.shown.window);
        assert_eq!(
            w.host.raised.lock().unwrap().len(),
            1,
            "only the person's request raised it"
        );
        assert_eq!(w.opened(), 1);
    }

    #[tokio::test]
    async fn an_llm_request_ends_a_close_only_when_it_goes_to_the_window() {
        let w = world();
        let window = w.llm("a").await.shown.window;
        let closing = |w: &World| w.windows.view_of(&window).unwrap().closing.is_some();
        assert_eq!(w.windows.request_close(&window), CloseRequest::Asked);
        w.llm("b").await;
        assert!(!closing(&w));
        w.graph_slot();
        w.windows.request_close(&window);
        w.llm("c").await;
        assert!(closing(&w));
    }

    #[tokio::test]
    async fn a_window_destroyed_before_its_destroyed_event_is_not_chosen_and_that_event_takes_nothing(
    ) {
        let w = world();
        let old = w.person("a").await;
        w.windows.request_close(&old.shown.window);
        w.windows.request_close(&old.shown.window);
        assert!(w.windows.list().is_empty());
        let new = w.llm("b").await;
        assert!(new.shown.opened);
        assert_ne!(new.viewer, old.viewer);
        assert_eq!(w.take(&old), None);
        forget(&w.state, &old.shown.window);
        assert_eq!(w.take(&new).as_deref(), Some("b"));
        forget(&w.state, &new.shown.window);
        assert_eq!(w.take(&new), None);
    }

    #[tokio::test]
    async fn a_window_gone_at_the_raise_hands_its_request_to_a_new_one() {
        let w = world();
        let old = w.person("a").await;
        w.host.gone_on_raise.store(true, Ordering::SeqCst);
        let new = w.person("b").await;
        assert!(new.shown.opened);
        assert_ne!(new.shown.window, old.shown.window);
        assert_ne!(new.viewer, old.viewer);
        assert_eq!(w.take(&old), None);
        assert_eq!(w.take(&new).as_deref(), Some("b"));
        assert_eq!(w.windows.list().len(), 1);
    }

    #[tokio::test]
    async fn a_failed_build_is_the_answer_and_leaves_no_entry() {
        let w = world();
        w.host.fail_open.store(true, Ordering::SeqCst);
        let refused = w.ask("a", person(MAIN), false).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Internal);
        assert!(refused.message().contains("build failed"));
        assert!(w.windows.list().is_empty());
        w.host.fail_open.store(false, Ordering::SeqCst);
        let next = w.llm("b").await;
        assert!(next.shown.opened);
        assert_eq!(w.take(&next).as_deref(), Some("b"));
    }

    #[tokio::test]
    async fn past_the_deadline_nothing_changes() {
        let w = world();
        w.graph_slot();
        for in_window in [false, true] {
            for past in [
                Ok(Some(Instant::now())),
                Err(GraphViewerError::PastDeadline),
            ] {
                let ask = GraphAsk {
                    request: request("a"),
                    asker: Asker::default(),
                    in_window,
                };
                let refused = show(&w.windows, &w.state, ask, || past).await.unwrap_err();
                assert!(refused.message().contains("deadline"));
            }
        }
        assert_eq!(w.opened(), 0);
        let ask = GraphAsk {
            request: request("b"),
            asker: Asker::default(),
            in_window: true,
        };
        let in_time = Instant::now() + Duration::from_secs(60);
        let sent = show(&w.windows, &w.state, ask, || Ok(Some(in_time)))
            .await
            .unwrap();
        assert!(sent.shown.opened);
    }

    #[tokio::test]
    async fn the_deadline_is_read_after_the_wait_for_the_turn() {
        let w = world();
        let held = w.windows.turn(LightWindowKey::ReferenceGraph).await;
        let asked = std::cell::Cell::new(false);
        let ask = GraphAsk {
            request: request("a"),
            asker: Asker::default(),
            in_window: true,
        };
        let mut waiting = std::pin::pin!(show(&w.windows, &w.state, ask, || {
            asked.set(true);
            Err(GraphViewerError::PastDeadline)
        }));
        assert!(poll_once(waiting.as_mut()).await.is_none());
        assert!(!asked.get());
        drop(held);
        assert!(waiting.await.is_err());
        assert!(asked.get());
    }

    /// Polls once: `None` = still waiting.
    async fn poll_once<F: std::future::Future>(
        mut future: std::pin::Pin<&mut F>,
    ) -> Option<F::Output> {
        std::future::poll_fn(|cx| {
            std::task::Poll::Ready(match future.as_mut().poll(cx) {
                std::task::Poll::Ready(out) => Some(out),
                std::task::Poll::Pending => None,
            })
        })
        .await
    }

    #[tokio::test]
    async fn two_first_requests_open_one_window() {
        let w = world();
        let (a, b) = tokio::join!(w.person("a"), w.person("b"));
        assert_eq!(a.shown.window, b.shown.window);
        assert_eq!(
            [a.shown.opened, b.shown.opened]
                .into_iter()
                .filter(|opened| *opened)
                .count(),
            1
        );
        assert_eq!(w.opened(), 1);
        assert_eq!(w.take(&b).as_deref(), Some("b"));
    }

    #[tokio::test]
    async fn no_ui_is_refused() {
        let w = world();
        w.host.no_ui.store(true, Ordering::SeqCst);
        let refused = w.ask("a", person(MAIN), false).await.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict);
        assert!(w.windows.list().is_empty());
    }
}
