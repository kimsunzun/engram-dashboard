//! The peer-state broadcast to the app and the app's route for questions.
//!
//! Each shell connection says with [`AgentCommand::PeerSubscribe`](engram_dashboard_protocol::AgentCommand::PeerSubscribe) whether its
//!   UI is built (`subscribed` — the shell's UI phase, its windows shown, minimized or hidden to the tray alike — ADR-0468) and whether it
//!   wants the other PCs' agent rows (`agents` — ADR-0550). This module keeps both flags per connection and:
//! - ★broadcasts★ the peer state — the same shape as `peer.list` — to the subscribed connections when one subscribes and whenever the
//!   peer link or the waiting requests change ([`PeerStateHub::nudge`]; the daemon assembly forwards `PeerLink::changes` and
//!   `Approvals::changes` here). One task builds and sends ([`PeerStateHub::run`]), so a connection's copies go out in order and the
//!   last one it got is the current state; nudges that come while a build runs fold into one more build;
//! - ★sends the agent rows in a message of their own★ to the connections with `agents`, after the state of the same round and only when
//!   they differ from the last ones that connection got. Approval questions travel in the state, so rows that a nudge made old while they
//!   were built are dropped: the next round sends the state first, then the newest rows. A nudge that comes after that last look still
//!   finds the rows queued ahead of it — one message, already built;
//! - ★is the app route★ of the "ask the user" seam ([`AppRoute`]): questions go to the app (its in-app popup and any open PC connection
//!   tab) while any connection of the PC's app is subscribed, else to the OS dialog (ADR-0468). ★A phone's connection counts for nothing here★
//!   and gets the state without the open questions ([`Reader::Phone`]): nobody could answer them there, and with only a phone connected no
//!   dialog would open on the PC (ADR-0553). Every change of that answer calls the source's
//!   `route_changed` (outside this module's lock), so the seam reroutes at once — the last subscribed connection that drops sends the
//!   open questions to the dialog. ★No debounce on a drop★ (the default kept): a short shell reconnect sends a due question to the dialog
//!   at once, and back in the app it waits out its kind's clock (ADR-0468 decision 5 accepts that wait for an app quit). A debounce would
//!   sit in [`PeerStateHub::detach`], delaying the drop's reroute.
//!
//! Locks: one short mutex over the per-connection entries. Nothing is built, sent or called back under it; [`AppRoute::takes_questions`]
//!   reads an atomic only (the seam calls it under its own lock).
//! The state is built on the blocking pool ([`PeerStateSource::state`] reads the peer store and the interface addresses).

// ADR-0394, ADR-0410, ADR-0468, ADR-0550, ADR-0553

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use engram_dashboard_base::sync::lock;
use engram_dashboard_protocol::{AgentEvent, PeerAgents, PeerState};
use tokio::sync::Notify;

use crate::ask_user::AppRoute;
use crate::conn_port::{ConnId, ConnOrigin, Frame, FrameSink};
use crate::connection_core::event_json;

/// Whose eyes the peer state is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Reader {
    /// The PC's app, or an agent.
    #[default]
    App,
    /// A phone: everything but the open questions (ADR-0553 decision 4).
    Phone,
}

/// Where the state comes from and whom a route change is told — production = the approvals (`link::peer::approvals`).
pub(crate) trait PeerStateSource: Send + Sync {
    /// The whole peer state as `peer.list` shows it. ★Blocking★ — called on the blocking pool.
    fn state(&self, reader: Reader) -> PeerState;
    /// The agent rows of every listed PC, bounded per PC; `None` = which PCs are listed is not known yet. ★Blocking★ like [`Self::state`].
    fn agents(&self) -> Option<PeerAgents>;
    /// The app started or stopped taking the questions. Called outside this module's lock.
    fn route_changed(&self);
}

#[derive(Default)]
struct Entry {
    /// Released on detach (the connection's frame outlet must not outlive its `on_disconnect`).
    frames: Option<Arc<dyn FrameSink>>,
    /// From the connection's origin, never from what it says.
    reader: Reader,
    subscribed: bool,
    agents: bool,
    /// The rows message last queued since `agents` was turned on; `None` = none yet.
    sent_agents: Option<Arc<str>>,
}

/// The per-connection peer-state subscriptions (module head).
#[derive(Default)]
pub struct PeerStateHub {
    entries: Mutex<HashMap<ConnId, Entry>>,
    /// Any connection of the PC's app subscribed — what the seam reads.
    present: AtomicBool,
    source: OnceLock<Arc<dyn PeerStateSource>>,
    wake: Notify,
    /// Nudges so far — counted before `wake`, so a round that sees a higher number knows another round follows.
    nudges: AtomicU64,
}

impl PeerStateHub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Plugs the source in once the approvals exist (they are made after the connection layer). A second call is ignored (logged).
    pub(crate) fn bind(&self, source: Arc<dyn PeerStateSource>) {
        if self.source.set(source).is_err() {
            tracing::error!("the peer-state source was bound twice — the first one stays");
        }
        self.nudge();
    }

    /// A connection attached — not subscribed. The only place an entry is made.
    pub(crate) fn attach(&self, conn: ConnId, origin: &ConnOrigin, frames: Arc<dyn FrameSink>) {
        let reader = match origin {
            ConnOrigin::App => Reader::App,
            ConnOrigin::Phone(_) => Reader::Phone,
        };
        lock(&self.entries).insert(
            conn,
            Entry {
                frames: Some(frames),
                reader,
                ..Entry::default()
            },
        );
    }

    /// A connection dropped — its entry and frame outlet go before this returns; if it was the last one subscribed, the questions go
    ///   to the dialog. The only place an entry is erased.
    pub(crate) fn detach(&self, conn: ConnId) {
        let removed = lock(&self.entries).remove(&conn);
        drop(removed);
        self.reroute_if_changed();
    }

    /// `PeerSubscribe` from connection `conn` — replaces its flags. A connection already gone is not revived. A new subscription gets
    ///   the state at once (every subscriber gets a copy — the same state twice is harmless); newly asked rows come at once too.
    pub(crate) fn replace(&self, conn: ConnId, subscribed: bool, agents: bool) {
        let newly = {
            let mut entries = lock(&self.entries);
            let Some(entry) = entries.get_mut(&conn) else {
                drop(entries);
                tracing::debug!(
                    conn,
                    "a peer subscription arrived after its connection dropped — ignored"
                );
                return;
            };
            let newly = (subscribed && !entry.subscribed) || (agents && !entry.agents);
            entry.subscribed = subscribed;
            entry.agents = agents;
            if !agents {
                entry.sent_agents = None;
            }
            newly
        };
        self.reroute_if_changed();
        if newly {
            self.nudge();
        }
    }

    /// The peer state may have changed — one more build and send (folded with others that come meanwhile).
    pub(crate) fn nudge(&self) {
        self.nudges.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Builds and sends the state, then the agent rows, after each nudge, until the task is aborted (daemon shutdown). Nothing is built
    ///   while no connection wants it or no source is bound.
    pub(crate) async fn run(self: Arc<Self>) {
        loop {
            self.wake.notified().await;
            self.send_once().await;
        }
    }

    async fn send_once(&self) {
        let Some(source) = self.source.get().cloned() else {
            return;
        };
        let round = self.nudges.load(Ordering::SeqCst);
        self.send_state(source.clone()).await;
        self.send_agents(source, round).await;
    }

    async fn send_state(&self, source: Arc<dyn PeerStateSource>) {
        for reader in [Reader::App, Reader::Phone] {
            self.send_state_to(reader, source.clone()).await;
        }
    }

    async fn send_state_to(&self, reader: Reader, source: Arc<dyn PeerStateSource>) {
        if self.targets(reader).is_empty() {
            return;
        }
        let state = match tokio::task::spawn_blocking(move || source.state(reader)).await {
            Ok(state) => state,
            Err(e) => {
                tracing::warn!("the peer state could not be built: {e}");
                return;
            }
        };
        let Some(text) = event_json(&AgentEvent::PeerStateUpdated { state }) else {
            return;
        };
        // Read after the build: a connection that subscribed meanwhile gets this copy too.
        for frames in self.targets(reader) {
            // A saturated queue closes that connection (the frame port's rule); the others still get theirs.
            if frames.try_send(Frame::Text(text.clone())).is_err() {
                tracing::debug!(
                    "a peer-state copy was not queued — that connection is saturated or closing"
                );
            }
        }
    }

    /// The rows of the round that began at nudge `round` — none when a newer nudge came meanwhile (module head) or the source has none yet.
    async fn send_agents(&self, source: Arc<dyn PeerStateSource>, round: u64) {
        if !lock(&self.entries).values().any(|entry| entry.agents) {
            return;
        }
        // Written out in the same job: the look at the nudges below comes after all of the work.
        let built = tokio::task::spawn_blocking(move || {
            let agents = source.agents()?;
            event_json(&AgentEvent::PeerAgentsUpdated { agents })
        });
        let text = match built.await {
            Ok(Some(text)) => text,
            Ok(None) => return,
            Err(e) => {
                tracing::warn!("the other PCs' agent rows could not be built: {e}");
                return;
            }
        };
        if self.nudges.load(Ordering::SeqCst) != round {
            return;
        }
        let text: Arc<str> = text.into();
        // Marked as sent before it is: a connection that does not take it is closed (below), so nothing is owed to it.
        let targets: Vec<Arc<dyn FrameSink>> = lock(&self.entries)
            .values_mut()
            .filter(|entry| entry.agents && entry.sent_agents.as_ref() != Some(&text))
            .filter_map(|entry| {
                entry.sent_agents = Some(text.clone());
                entry.frames.clone()
            })
            .collect();
        for frames in targets {
            if frames.try_send(Frame::Text(text.to_string())).is_err() {
                tracing::debug!(
                    "the agent rows were not queued — that connection is saturated or closing"
                );
            }
        }
    }

    fn targets(&self, reader: Reader) -> Vec<Arc<dyn FrameSink>> {
        lock(&self.entries)
            .values()
            .filter(|entry| entry.subscribed && entry.reader == reader)
            .filter_map(|entry| entry.frames.clone())
            .collect()
    }

    /// Recomputes "subscribed somewhere"; on a change tells the source, outside the lock.
    fn reroute_if_changed(&self) {
        let (changed, now) = {
            let entries = lock(&self.entries);
            // ADR-0553 decision 4: a phone never takes the questions.
            let now = entries
                .values()
                .any(|entry| entry.subscribed && entry.reader == Reader::App);
            // Swapped under the entries lock, so two recomputes cannot store their answers out of order.
            (self.present.swap(now, Ordering::SeqCst) != now, now)
        };
        if changed {
            if now {
                tracing::info!("approval questions now go to the app — an app UI is built");
            } else {
                tracing::info!("approval questions now go to the OS dialog — no app UI is built");
            }
            if let Some(source) = self.source.get() {
                source.route_changed();
            }
        }
    }
}

/// Nudges the hub on every tick of `changes` (the peer link's or the approvals' change counter) until its sender is gone or the task
///   is aborted.
pub(crate) async fn forward(
    hub: Arc<PeerStateHub>,
    mut changes: tokio::sync::watch::Receiver<u64>,
) {
    while changes.changed().await.is_ok() {
        hub.nudge();
    }
}

impl AppRoute for PeerStateHub {
    fn takes_questions(&self) -> bool {
        self.present.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests;
