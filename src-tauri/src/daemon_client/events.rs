//! The seam for the connection driver's notices to the frontend — real = `AppHandle::emit`, harness = a recording fake or a no-op.
//! Why this file exists (ADR-0012 · sibling seam = [`super::inbound::ViewCommandPort`]): the only reason a connection driver held an `AppHandle` was emitting, and a real `AppHandle` (= `AppHandle<Wry>`) cannot be built without a window — `tauri::test::mock_app()` gives a `MockRuntime`, a different type, and making the client generic over `R: Runtime` spreads to every command signature naming `AppHandle`. So only the emits are cut into a port; the driver then stands on a socket (or a memory link) alone, and the harness measures handshake, reconnect and round trips on the real code. Sibling ports = [`super::refusal`] (command refusal OS box) · [`super::AgentNamesSink`] (tab name book) — cut separately rather than widening this port (no widening — [`DaemonEvents`] doc below).
//! What the port measures: what the driver tells the frontend, not whether that notice reaches a window (the real `AppHandle`'s job, whose standing-up costs the price above — not impossible, a price chosen not to pay). Plug a recording fake through the client's test constructor (`new_on_link`) to assert what fires in which order over a round trip on a memory network.
//! Naming rule: Tauri event names (`"agent-list-updated"` etc.) belong to the adapter — the same split as `crate::layout::LayoutEvents` / `crate::commands::layout::TauriEvents`; the caller says only what happened.
// ADR-0012

use engram_dashboard_protocol::{
    AgentId, AgentInfo, AgentProfile, AgentStatus, PeerAgents, PeerState, RestoreReport,
    RuntimeSnapshot, UsageLimitSnapshot,
};
use tauri::Emitter;

use super::ConnectionStatus;
use crate::terminals::TerminalListView;

/// Notification port from the daemon connection to the frontend. Called only while no lock is held (ADR-0006). The implementation swallows failures: a window that does not exist yet or a closed channel is no reason to roll back the connection; the frontend recovers on the next broadcast or re-query (same contract as `crate::layout::LayoutEvents`).
/// These are all the emits the connection task makes — do not widen it with anything else: the port would stop being "what the connection task tells the frontend" and become an "AppHandle stand-in", dragging in things that cannot be set up without a window. A new method is admitted only for what the driver itself does to the link ([`Self::connection_status`], [`Self::daemon_replaced`]) or as a 1:1 relay of one daemon broadcast ([`Self::library_changed`] and [`Self::harnesses_changed`] are; so are [`Self::peer_state_updated`], ADR-0394, [`Self::peer_agents_updated`], ADR-0550, and [`Self::terminal_list_updated`], ADR-0603). [`Self::usage_limits_updated`] is the same kind, and its added `labels` · `socket_epoch` are only what the call site hands over — a pure module's result and its own socket marker; matching and re-sending live outside the port (the call site and `super::usage_interest`), the port receives only computed values (TRD S21 usage-limit-slot §6 #23).
pub(crate) trait DaemonEvents: Send + Sync {
    /// The link's connection status changed — `(state, band, cause)`, any part. The payload is the frontend contract: the serialized [`ConnectionStatus`] (`src/api/tauriTransport.ts` parses it; the `daemon_connection_state` pull returns the same value).
    fn connection_status(&self, status: &ConnectionStatus);

    /// The link stands for another daemon from now on, with the old one's end already shown: every copy of the old daemon's agents, output, library and settings goes, and
    /// with it every mark that they were loaded. Nothing of the old daemon follows, nothing of the new one came before.
    // ADR-0554
    fn daemon_replaced(&self);

    /// The full agent list was updated. The frontend's terminal decision stands on this alone (not status_changed — ADR-0005 「status notification split」).
    fn agent_list_updated(&self, agents: &[AgentInfo]);

    /// ADR-0163
    fn status_changed(&self, agent_id: &AgentId, status: &AgentStatus, epoch: u32);

    fn restore_result(&self, report: &RestoreReport);

    /// The daemon ended this agent's output because this link fell too far behind — every view of the agent asks for the replay again.
    // ADR-0563
    fn output_lost(&self, agent_id: &AgentId);

    fn profile_list_updated(&self, profiles: &[AgentProfile]);

    /// The library changed (the daemon's bare `LibraryChanged`) — no payload; a view showing library data asks again.
    // ADR-0426
    fn library_changed(&self);

    /// An agent harness changed state (the daemon's `HarnessesChanged`) — `revision` only; a view showing harnesses asks
    /// `harness.list` again.
    // ADR-0441
    fn harnesses_changed(&self, revision: u64);

    /// The plugin runtime store's snapshot (the daemon's `RuntimeChanged`) — every window gets it; a view showing a preparing
    ///   agent's progress reads it (and asks `runtime.status` again on every reconnect). `socket_epoch` = marker of the socket it
    ///   came from, the same marker as [`Self::usage_limits_updated`]'s (ADR-0195): the store's revision restarts with each daemon
    ///   run, so the receiver forgets its revision floor only when this grows.
    // ADR-0475
    fn runtime_changed(&self, snapshot: &RuntimeSnapshot, socket_epoch: u64);

    /// One usage snapshot — once per daemon broadcast. `labels` = the windows that receive it (those with a usage slot — never empty), `socket_epoch` = marker of the socket it came from (ADR-0195 · the receiver forgets the revision only when this grows). Choosing the window is the receiving webview's job — it is sent to all webviews.
    fn usage_limits_updated(
        &self,
        snapshot: &UsageLimitSnapshot,
        labels: &[String],
        socket_epoch: u64,
    );

    /// The peer state — once per daemon broadcast, to every webview (main's approval popup and any PC connection tab read it).
    fn peer_state_updated(&self, state: &PeerState);

    /// The other PCs' agent rows, a whole snapshot — once per daemon broadcast, to every webview (any window can show an agent tree).
    // ADR-0550
    fn peer_agents_updated(&self, agents: &PeerAgents);

    /// The daemon's plain terminals, a whole snapshot — to every webview; one older than the newest of its connection is not relayed.
    // ADR-0603
    fn terminal_list_updated(&self, list: &TerminalListView);
}

/// Payload of `"usage-limits-updated"` — the field names are the contract with the webview (`{labels, socket_epoch, snapshot}` of TRD S21 usage-limit-slot §1-8); change the receiving side together.
#[derive(serde::Serialize, Clone)]
struct UsageLimitsUpdatedPayload<'a> {
    labels: &'a [String],
    socket_epoch: u64,
    snapshot: &'a UsageLimitSnapshot,
}

/// Payload of `"runtime-changed"` — the field names are the contract with the webview (`ShellRuntimeChanged` in
///   `src/api/tauriTransport.ts`), the usage payload's `socket_epoch` beside the snapshot; change the receiving side together.
// ADR-0475
#[derive(serde::Serialize, Clone)]
struct RuntimeChangedPayload<'a> {
    socket_epoch: u64,
    snapshot: &'a RuntimeSnapshot,
}

/// Production adapter — pushes to all webviews through the real `AppHandle`. Every `Err` from `emit` is swallowed (trait contract above). It owns the handle because the connection task is `'static` and lives across reconnects. The field is deliberately not `pub`: the only assembler is the production constructor (`super::DaemonClient::new_real_with_owned_runtime`, in the parent module) — opened outward, a path would appear taking the `AppHandle` back out of this type and it would stop being a seam and become an `AppHandle` carrier.
pub(crate) struct TauriEmitter(pub(super) tauri::AppHandle);

impl DaemonEvents for TauriEmitter {
    fn connection_status(&self, status: &ConnectionStatus) {
        let _ = self.0.emit("daemon-connection-state", status);
    }

    fn daemon_replaced(&self) {
        let _ = self.0.emit("daemon-replaced", ());
    }

    fn agent_list_updated(&self, agents: &[AgentInfo]) {
        let _ = self.0.emit("agent-list-updated", agents);
    }

    fn status_changed(&self, agent_id: &AgentId, status: &AgentStatus, epoch: u32) {
        let _ = self.0.emit(
            "status-changed",
            serde_json::json!({
                "agentId": agent_id,
                "status": status,
                "epoch": epoch,
            }),
        );
    }

    fn restore_result(&self, report: &RestoreReport) {
        let _ = self.0.emit(
            "restore-result",
            serde_json::json!({
                "result": report,
            }),
        );
    }

    fn output_lost(&self, agent_id: &AgentId) {
        let _ = self.0.emit("output-lost", agent_id);
    }

    fn profile_list_updated(&self, profiles: &[AgentProfile]) {
        let _ = self.0.emit("profile-list-updated", profiles);
    }

    fn library_changed(&self) {
        let _ = self.0.emit("library-changed", ());
    }

    fn harnesses_changed(&self, revision: u64) {
        let _ = self.0.emit("harnesses-changed", revision);
    }

    fn runtime_changed(&self, snapshot: &RuntimeSnapshot, socket_epoch: u64) {
        let _ = self.0.emit(
            "runtime-changed",
            RuntimeChangedPayload {
                socket_epoch,
                snapshot,
            },
        );
    }

    fn usage_limits_updated(
        &self,
        snapshot: &UsageLimitSnapshot,
        labels: &[String],
        socket_epoch: u64,
    ) {
        let _ = self.0.emit(
            "usage-limits-updated",
            UsageLimitsUpdatedPayload {
                labels,
                socket_epoch,
                snapshot,
            },
        );
    }

    // The payload is the protocol `PeerState` as is — `src/api/tauriTransport.ts` reads it under the same event name.
    fn peer_state_updated(&self, state: &PeerState) {
        let _ = self.0.emit("peer-state-updated", state);
    }

    // The payload is the protocol `PeerAgents` as is (same reader).
    fn peer_agents_updated(&self, agents: &PeerAgents) {
        let _ = self.0.emit("peer-agents-updated", agents);
    }

    fn terminal_list_updated(&self, list: &TerminalListView) {
        let _ = self.0.emit("terminal-list-updated", list);
    }
}

/// Assembly that drops notifications — harness only. Dropping is the contract: a harness plugged with this does not measure emit content (to measure firing pass a recording fake through `super::DaemonClient::new_on_link`); losing notifications touches no invariant of connection, reconnection or command round trip — frontend notifications are one-way and the connection task does not read their success (the real adapter swallows `Err` too).
/// `#[cfg(test)]` is the point: left in a production build, it opens a way to quietly assemble a "client that drops notifications" — socket and command round trips all normal while only the screen is not updated, and the frontend's self-recovery fills only the connection state, not `agent-list-updated` (`tauriTransport.ts` Fix-D).
#[cfg(test)]
pub(crate) struct NoDaemonEvents;

#[cfg(test)]
impl DaemonEvents for NoDaemonEvents {
    fn connection_status(&self, _status: &ConnectionStatus) {}
    fn daemon_replaced(&self) {}
    fn agent_list_updated(&self, _agents: &[AgentInfo]) {}
    fn status_changed(&self, _agent_id: &AgentId, _status: &AgentStatus, _epoch: u32) {}
    fn restore_result(&self, _report: &RestoreReport) {}
    fn output_lost(&self, _agent_id: &AgentId) {}
    fn profile_list_updated(&self, _profiles: &[AgentProfile]) {}
    fn library_changed(&self) {}
    fn harnesses_changed(&self, _revision: u64) {}
    fn runtime_changed(&self, _snapshot: &RuntimeSnapshot, _socket_epoch: u64) {}
    fn usage_limits_updated(
        &self,
        _snapshot: &UsageLimitSnapshot,
        _labels: &[String],
        _socket_epoch: u64,
    ) {
    }
    fn peer_state_updated(&self, _state: &PeerState) {}
    fn peer_agents_updated(&self, _agents: &PeerAgents) {}
    fn terminal_list_updated(&self, _list: &TerminalListView) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_protocol::{AgentBackendKind, UsageVendorState};

    // Webview contract = three snake_case fields — the receiving side (`usage-limits-updated` receive in `src/api/tauriTransport.ts`) reads by these names; paired with the field-name test of the shell cache pull return (`connection/tests.rs`).
    #[test]
    fn usage_limits_updated_payload_keys_are_the_webview_contract() {
        let snapshot = UsageLimitSnapshot {
            vendor: AgentBackendKind::Codex,
            account_key: "default".into(),
            five_hour: None,
            weekly: None,
            model_scoped: Vec::new(),
            plan: None,
            in_flight: false,
            state: UsageVendorState::Ready,
            revision: 3,
        };
        let labels = vec!["main".to_string()];
        let wire = serde_json::to_value(UsageLimitsUpdatedPayload {
            labels: &labels,
            socket_epoch: 7,
            snapshot: &snapshot,
        })
        .unwrap();
        let mut keys: Vec<&str> = wire
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            ["labels", "snapshot", "socket_epoch"],
            "webview contract = three snake_case fields"
        );
        assert_eq!(wire["labels"], serde_json::json!(["main"]));
        assert_eq!(wire["socket_epoch"], 7);
        assert_eq!(wire["snapshot"]["revision"], 3);
    }

    // ADR-0475: the webview reads the runtime push by these two names (`ShellRuntimeChanged` in `src/api/tauriTransport.ts`).
    #[test]
    fn runtime_changed_payload_keys_are_the_webview_contract() {
        let entry = engram_dashboard_protocol::RuntimeEntry {
            state: engram_dashboard_protocol::RuntimeState::Ready,
            reason: None,
            url: None,
            path: Some("node".into()),
            bytes: None,
            total: None,
        };
        let snapshot = RuntimeSnapshot {
            revision: 4,
            node: entry,
            adapters: vec![],
        };
        let wire = serde_json::to_value(RuntimeChangedPayload {
            socket_epoch: 7,
            snapshot: &snapshot,
        })
        .unwrap();
        let mut keys: Vec<&str> = wire
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["snapshot", "socket_epoch"]);
        assert_eq!(wire["socket_epoch"], 7);
        assert_eq!(wire["snapshot"]["revision"], 4);
    }

    // The `daemon-connection-state` payload and the pull reply, byte for byte — `src/api/tauriTransport.ts` reads these words and keys; `tauriTransport.test.ts` feeds the same shapes as objects.
    #[test]
    fn connection_status_payload_is_the_frontend_contract() {
        use crate::daemon_client::{Band, ConnectionState};
        let golden = [
            (
                ConnectionStatus {
                    state: ConnectionState::Connected,
                    band: None,
                    cause: None,
                },
                r#"{"state":"connected","band":null,"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Reconnecting,
                    band: Some(Band::NotConnected { refused: false }),
                    cause: None,
                },
                r#"{"state":"reconnecting","band":{"kind":"not_connected","refused":false},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::NotConnected { refused: true }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"not_connected","refused":true},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::Version { can_stop: true }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"version","can_stop":true},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::NotConnected { refused: false }),
                    cause: Some("cannot write to the data folder".to_owned()),
                },
                r#"{"state":"down","band":{"kind":"not_connected","refused":false},"cause":"cannot write to the data folder"}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::Account { unverified: false }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"account","unverified":false},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::Volume { unreadable: true }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"volume","unreadable":true},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::NotAdded { removed: true }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"not_added","removed":true},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::AccessOff),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"access_off"},"cause":null}"#,
            ),
            (
                ConnectionStatus {
                    state: ConnectionState::Down,
                    band: Some(Band::OtherVersion {
                        older: Some(crate::daemon_client::OlderSide::Pc),
                    }),
                    cause: None,
                },
                r#"{"state":"down","band":{"kind":"other_version","older":"pc"},"cause":null}"#,
            ),
        ];
        for (status, wire) in golden {
            assert_eq!(serde_json::to_string(&status).unwrap(), wire);
        }
    }
}
