//! Plain terminals on the Tauri side: the invokes of the page, and the adapters of the shell's terminal ports over the daemon link.
//! - A page opens a terminal, or shows an open one again, through [`open_terminal`] only: the shell makes the id, keeps the slot from being emptied
//!   meanwhile and tells the daemon who shows what. Starting one that does not run (`StartTerminal`), also the one just opened, is the page's, over
//!   `forward_daemon_command`: its slot knows the size.
//! - No close is asked for here. A layout write that takes a terminal off the screen is the close (`layout::terminals`).
// ADR-0603

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, RequestId, ShellKind, TerminalId, TerminalInfo,
};
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::layout::{RouterSubs, TauriEvents};
use crate::daemon_client::protocol_state::CommandFailure;
use crate::daemon_client::DaemonClient;
use crate::layout::apply::{self, NotOpened, TerminalAsk, TerminalHost, TerminalPlace};
use crate::layout::terminals::CloseScope;
use crate::layout::LayoutState;
use crate::output_router::OutputRouter;
use crate::terminals::{TerminalListView, Terminals};

/// How long a close waits for the daemon's word on what runs in the terminals; without it the person is asked.
const BUSY_ANSWER_WAIT: Duration = Duration::from_secs(1);

/// The refusal of a device that shows terminals and opens none.
pub(crate) const OPENED_ON_THE_PC: &str = "a new terminal is opened on the PC, not on a phone";

/// [`TerminalHost`] over the daemon link.
pub(crate) struct DaemonTerminals {
    pub(crate) client: Arc<DaemonClient>,
    /// Whether this device opens terminals (the runner's word). One that does not shows the open ones; the daemon refuses it anything else.
    pub(crate) opens: bool,
}

impl DaemonTerminals {
    /// Sends `ask`, an `OpenTerminal` or a `ShowTerminal`.
    async fn ask(&self, ask: AgentCommand) -> Result<TerminalInfo, NotOpened> {
        let sent = AtomicBool::new(false);
        let answer = self
            .client
            .send_command_marked(ask, || sent.store(true, Ordering::Relaxed))
            .await;
        match answer {
            Ok((AgentEvent::TerminalOpened { rev, terminal, .. }, link)) => {
                self.client.terminals().opened(terminal.id, link, rev);
                Ok(terminal)
            }
            Ok((other, _)) => Err(NotOpened::NoAnswer(format!(
                "unexpected answer (expected TerminalOpened): {other:?}"
            ))),
            // ADR-0279: the daemon's refusal goes through as it is.
            Err(CommandFailure::Daemon { message, .. }) => Err(NotOpened::Refused(message)),
            Err(CommandFailure::Local(text)) if sent.load(Ordering::Relaxed) => {
                Err(NotOpened::NoAnswer(text))
            }
            Err(CommandFailure::Local(text)) => Err(NotOpened::Refused(text)),
        }
    }
}

impl TerminalHost for DaemonTerminals {
    fn terminals(&self) -> &Terminals {
        self.client.terminals()
    }

    fn open(
        &self,
        id: TerminalId,
        shell: ShellKind,
        cwd: Option<String>,
        start: bool,
    ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>> {
        Box::pin(async move {
            if !self.opens {
                return Err(NotOpened::Refused(OPENED_ON_THE_PC.to_string()));
            }
            let request_id = RequestId::new();
            let open = AgentCommand::OpenTerminal {
                id,
                shell,
                cwd,
                start,
                request_id,
            };
            self.ask(open).await
        })
    }

    // A phone says nothing (the daemon refuses it the word): its subscription does.
    fn show(
        &self,
        id: TerminalId,
    ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>> {
        Box::pin(async move {
            if !self.opens {
                let listed = self.terminals().row(id);
                return listed
                    .ok_or_else(|| NotOpened::Refused("not in the PC's list".to_string()));
            }
            let request_id = RequestId::new();
            self.ask(AgentCommand::ShowTerminal { id, request_id })
                .await
        })
    }

    fn link(&self) -> Option<u64> {
        self.client.opened_generation()
    }

    fn close(
        &self,
        id: TerminalId,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let request_id = RequestId::new();
            match self
                .client
                .send_command(AgentCommand::CloseTerminal { id, request_id })
                .await?
            {
                AgentEvent::Ack { .. } => Ok(()),
                other => Err(format!("unexpected answer (expected Ack): {other:?}")),
            }
        })
    }
}

// ── Invokes ───────────────────────────────────────────────────────────────────

/// Opens a terminal in the empty slot `slot_id` of tab `view_id`: a new one of `shell` (in `cwd`, absent = the user's home), or the open one
/// `terminal_id` again. The answer is its row as the daemon gives it; a new one is not started yet, its slot does that and says so when its shell
/// does not start. Refused = the slot is as it was.
#[tauri::command]
pub async fn open_terminal(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    host: State<'_, Arc<dyn TerminalHost>>,
    view_id: Uuid,
    slot_id: Uuid,
    shell: Option<ShellKind>,
    cwd: Option<String>,
    terminal_id: Option<Uuid>,
) -> Result<TerminalInfo, String> {
    let ask = TerminalAsk::of(shell, cwd, terminal_id, false)?;
    apply::open_terminal(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &**host,
        TerminalPlace::In {
            window: None,
            tab: Some(view_id),
            slot: Some(slot_id),
        },
        ask,
    )
    .await
    .map(|placed| placed.out)
    .map_err(|e| e.to_string())
}

/// What closing `scope` would do to terminals.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct TerminalsLeaving {
    /// The ones no slot would show any more.
    #[ts(type = "Array<string>")]
    pub leaving: Vec<Uuid>,
    /// Those of them that would end and have something running in them — or of which nobody could say so within a second, because the daemon is
    /// not connected or did not answer. A person is asked first when there is one.
    #[ts(type = "Array<string>")]
    pub busy: Vec<Uuid>,
}

/// Asked before a person closes, empties or fills `scope`. ★A look, not a promise★: what starts between the answer and the close ends unasked.
#[tauri::command]
pub async fn terminals_leaving(
    state: State<'_, LayoutState>,
    client: State<'_, Arc<DaemonClient>>,
    scope: CloseScope,
) -> Result<TerminalsLeaving, String> {
    let leaving = apply::terminals_leaving(&state, &scope)?;
    let ask = |ids: Vec<Uuid>| async {
        client
            .send_command(AgentCommand::TerminalsBusy {
                ids,
                request_id: RequestId::new(),
            })
            .await
    };
    Ok(busy_among(leaving, BUSY_ANSWER_WAIT, ask).await)
}

async fn busy_among<F>(
    leaving: Vec<Uuid>,
    wait: Duration,
    ask: impl FnOnce(Vec<Uuid>) -> F,
) -> TerminalsLeaving
where
    F: Future<Output = Result<AgentEvent, String>>,
{
    if leaving.is_empty() {
        return TerminalsLeaving {
            leaving,
            busy: Vec::new(),
        };
    }
    let busy = match tokio::time::timeout(wait, ask(leaving.clone())).await {
        Ok(Ok(AgentEvent::TerminalsBusy { ids, .. })) => ids,
        answer => {
            tracing::info!(
                ?answer,
                "no word on what runs in the terminals, taken as busy"
            );
            leaving.clone()
        }
    };
    TerminalsLeaving { leaving, busy }
}

/// The newest list of the daemon's terminals. A page reads it once, after it listens to `terminal-list-updated`; no daemon round trip. `null` = none came
/// yet.
#[tauri::command]
pub fn terminal_list_cached(client: State<'_, Arc<DaemonClient>>) -> Option<TerminalListView> {
    client.terminals().current()
}

/// The terminals some slot of this device shows, in any of its windows: a page knows only the tabs of its own window. "Open terminals…" offers the
/// others of the list.
#[tauri::command]
pub fn shown_terminals(state: State<'_, LayoutState>) -> Result<Vec<Uuid>, String> {
    apply::shown_terminals(&state)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_answer(ids: Vec<Uuid>) -> AgentEvent {
        AgentEvent::TerminalsBusy {
            request_id: RequestId::new(),
            ids,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn only_the_busy_ones_of_the_answer_are_busy_and_no_word_means_all_are() {
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let wait = BUSY_ANSWER_WAIT;

        let answered = busy_among(vec![a, b], wait, |asked| async move {
            assert_eq!(asked, [a, b]);
            Ok(busy_answer(vec![b]))
        })
        .await;
        assert_eq!((answered.leaving, answered.busy), (vec![a, b], vec![b]));

        let refused = busy_among(vec![a, b], wait, |_| async { Err("not connected".into()) });
        assert_eq!(refused.await.busy, [a, b]);

        let silent = busy_among(vec![a, b], wait, |_| std::future::pending());
        let started = tokio::time::Instant::now();
        assert_eq!(silent.await.busy, [a, b]);
        assert_eq!(started.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test]
    async fn the_daemon_is_not_asked_when_no_terminal_would_leave() {
        let quiet = busy_among(vec![], BUSY_ANSWER_WAIT, |_| async {
            panic!("asked for nothing")
        });
        assert!(quiet.await.busy.is_empty());
    }

    #[tokio::test]
    async fn a_device_that_opens_none_shows_a_listed_one_without_the_daemon() {
        let client = Arc::new(DaemonClient::unconnected(tokio::runtime::Handle::current()));
        let phone = DaemonTerminals {
            client: client.clone(),
            opens: false,
        };
        let refused = phone
            .open(Uuid::new_v4(), ShellKind::Cmd, None, false)
            .await;
        assert_eq!(refused, Err(NotOpened::Refused(OPENED_ON_THE_PC.into())));
        let row = TerminalInfo {
            id: Uuid::from_u128(1),
            shell: ShellKind::Cmd,
            cwd: "C:/".into(),
            cols: 80,
            rows: 24,
            opened_at: 0,
            state: engram_dashboard_protocol::TerminalState::Stored,
        };
        assert!(matches!(
            phone.show(row.id).await,
            Err(NotOpened::Refused(_))
        ));
        let listed = std::slice::from_ref(&row);
        client.terminals().listed(1, 1, listed).expect("the first");
        assert_eq!(phone.show(row.id).await, Ok(row.clone()));

        // The PC has to tell the daemon, and a command that never went out opened nothing.
        let pc = DaemonTerminals {
            client,
            opens: true,
        };
        assert!(matches!(pc.show(row.id).await, Err(NotOpened::Refused(_))));
    }

    /// The pick needs no answer of the daemon, and the close of the slot is noted to be told, as the PC's is.
    #[tokio::test]
    async fn a_phone_shows_a_picked_terminal_in_its_slot_and_notes_its_close() {
        use crate::layout::{SlotContent, SubscriptionSync};

        let client = Arc::new(DaemonClient::unconnected(tokio::runtime::Handle::current()));
        let phone = DaemonTerminals {
            client: client.clone(),
            opens: false,
        };
        let (layout, router) = (LayoutState::new(), OutputRouter::new());
        let subs = RouterSubs {
            router: &router,
            client: &client,
        };
        let (view, slot) = {
            let mgr = layout.0.lock().unwrap();
            let view = mgr.windows[crate::layout::MAIN_WINDOW_LABEL].active;
            (
                view,
                crate::layout::tree::first_slot_id(&mgr.views[&view].layout),
            )
        };
        let id = Uuid::from_u128(1);
        let row = TerminalInfo {
            id,
            shell: ShellKind::PowerShell,
            cwd: "C:/".into(),
            cols: 120,
            rows: 40,
            opened_at: 0,
            state: engram_dashboard_protocol::TerminalState::Running { epoch: 7 },
        };
        client.terminals().listed(1, 1, &[row]).expect("the first");
        let open = |ask| {
            let place = TerminalPlace::In {
                window: None,
                tab: Some(view),
                slot: Some(slot),
            };
            apply::open_terminal(&layout, &subs, &NoEvents, &phone, place, ask)
        };

        let new = TerminalAsk::New {
            shell: ShellKind::Cmd,
            cwd: None,
            start: false,
        };
        let refused = open(new).await.unwrap_err().to_string();
        assert!(refused.starts_with(OPENED_ON_THE_PC), "{refused}");
        open(TerminalAsk::Listed(id)).await.expect("shown");

        let mut mgr = layout.0.lock().unwrap();
        assert_eq!(mgr.shown_terminals().into_iter().collect::<Vec<_>>(), [id]);
        mgr.set_slot_content(view, slot, SlotContent::Empty)
            .unwrap();
        subs.resync(&mut mgr);
        assert_eq!(mgr.closed_terminals(), [id]);
    }

    /// Takes every word and records it; the list and the marks are the client's own, as the layout writes wake them.
    struct Recording {
        client: Arc<DaemonClient>,
        told: std::sync::Mutex<Vec<String>>,
    }

    impl TerminalHost for Recording {
        fn terminals(&self) -> &Terminals {
            self.client.terminals()
        }

        fn open(
            &self,
            _id: TerminalId,
            _shell: ShellKind,
            _cwd: Option<String>,
            _start: bool,
        ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>> {
            unreachable!("nothing is opened here")
        }

        fn show(
            &self,
            id: TerminalId,
        ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>> {
            self.told.lock().unwrap().push(format!("show {id}"));
            let row = self.terminals().row(id);
            Box::pin(async move { row.ok_or_else(|| NotOpened::Refused("no row".into())) })
        }

        fn link(&self) -> Option<u64> {
            Some(1)
        }

        fn close(
            &self,
            id: TerminalId,
        ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
            self.told.lock().unwrap().push(format!("close {id}"));
            Box::pin(async { Ok(()) })
        }
    }

    struct NoEvents;

    impl crate::layout::LayoutEvents for NoEvents {
        fn layout_updated(&self, _: &crate::layout::ViewSnapshot) {}
        fn window_tabs_updated(&self, _: &crate::layout::WindowTabsPayload) {}
    }

    /// One loop, never started again, with nothing but the wake-ups of a layout write, a list and an open that ended: each is acted on when it comes.
    #[tokio::test(start_paused = true)]
    async fn one_running_loop_acts_on_a_write_a_list_and_the_end_of_an_open() {
        use crate::layout::SlotContent;

        let client = Arc::new(DaemonClient::unconnected(tokio::runtime::Handle::current()));
        let (layout, router) = (LayoutState::new(), OutputRouter::new());
        let subs = RouterSubs {
            router: &router,
            client: &client,
        };
        let host = Recording {
            client: client.clone(),
            told: std::sync::Mutex::default(),
        };
        let (view, slot) = {
            let mgr = layout.0.lock().unwrap();
            let view = mgr.windows[crate::layout::MAIN_WINDOW_LABEL].active;
            (
                view,
                crate::layout::tree::first_slot_id(&mgr.views[&view].layout),
            )
        };
        let shell = ShellKind::Cmd;
        let row = |id| TerminalInfo {
            id,
            shell,
            cwd: "C:/".into(),
            cols: 80,
            rows: 24,
            opened_at: 0,
            state: engram_dashboard_protocol::TerminalState::Stored,
        };
        // A write of the apply service: the model, then the resync, in one lock.
        let put = |content: SlotContent| {
            let mut mgr = layout.0.lock().unwrap();
            mgr.set_slot_content(view, slot, content).unwrap();
            crate::layout::SubscriptionSync::resync(&subs, &mut mgr);
        };
        let terminal = |id| SlotContent::Terminal {
            terminal_id: id,
            shell,
        };
        // Far longer than the loop needs, and nothing here runs on a timer.
        let rest = || tokio::time::sleep(Duration::from_secs(60));
        let told = || std::mem::take(&mut *host.told.lock().unwrap());
        let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let terminals = client.terminals();

        let (_opened, changes) = tokio::sync::watch::channel(());
        let following = apply::follow_terminals(&layout, &subs, &NoEvents, &host, changes);
        let steps = async {
            rest().await;
            terminals.listed(1, 1, &[row(a), row(b)]);
            put(terminal(a));
            rest().await;
            assert_eq!(told(), [format!("show {a}")], "a write");
            put(SlotContent::Empty);
            rest().await;
            assert_eq!(told(), [format!("close {a}")], "a write");

            put(terminal(b));
            rest().await;
            assert_eq!(told(), [format!("show {b}")]);
            terminals.listed(1, 2, &[]);
            rest().await;
            let content = layout.0.lock().unwrap().slot_content(view, slot);
            assert_eq!(content, Ok(SlotContent::Empty), "a list");

            terminals.listed(1, 3, &[row(a)]);
            put(terminal(a));
            rest().await;
            told();
            let opening = terminals.opening(a).unwrap();
            put(SlotContent::Empty);
            rest().await;
            assert!(told().is_empty(), "an open is under way");
            drop(opening);
            rest().await;
            assert_eq!(told(), [format!("close {a}")], "its end");
        };
        tokio::select! {
            () = following => panic!("the loop ended"),
            () = steps => {}
        }
    }
}
