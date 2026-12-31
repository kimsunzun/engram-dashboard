use engram_dashboard_agent::failure::AgentFailureKind as CoreFailureKind;
use engram_dashboard_agent::launch::{notice_row, Notice};
use engram_dashboard_agent::profile::{
    AgentLaunch as CoreSpawnCommand, AgentOutputFormat as CoreAgentOutputFormat,
    AgentProfile as CoreProfile, RestartPolicy as CoreRestartPolicy,
    RestoreOutcome as CoreRestoreOutcome, RestoreReport as CoreRestoreReport,
};
use engram_dashboard_agent::queued_input::{ListedRow, ListedState, QueuedListing};
use engram_dashboard_agent::runtime::snapshot::{
    EntryState, RuntimeSnapshot as CoreRuntimeSnapshot,
};
use engram_dashboard_agent::terminal::{
    ShellKind as CoreShellKind, TerminalList, TerminalRow, TerminalState as CoreTerminalState,
};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo as CoreAgentInfo, AgentStatus as CoreStatus, Capabilities as CoreCaps,
    DeliveredCopy as CoreDeliveredCopy, DropCause as CoreDropCause, OutputChunk as CoreOutputChunk,
    OutputEvent as CoreOutputEvent, PtyFacts as CorePtyFacts, PtySizeFrom as CorePtySizeFrom,
    QueuedInputEvent as CoreQueuedInputEvent, ReplayKind, ToolCategory as CoreToolCategory,
    ToolOutcome as CoreToolOutcome, TurnOutcome as CoreTurnOutcome,
};
use engram_dashboard_protocol::{
    AgentEvent, AgentFailureKind as WireFailureKind, AgentInfo as WireAgentInfo,
    AgentOutputFormat as WireAgentOutputFormat, AgentProfile as WireProfile,
    AgentSpawnCommand as WireSpawnCommand, Capabilities as WireCaps,
    ControlCaps as WireControlCaps, DeliveredCopy as WireDeliveredCopy, DropCause as WireDropCause,
    InputCaps as WireInputCaps, ModelCaps as WireModelCaps, OutputCaps as WireOutputCaps,
    PtyFacts as WirePtyFacts, PtySizeFrom as WirePtySizeFrom,
    QueuedInputCancel as WireQueuedInputCancel, QueuedInputEvent as WireQueuedInputEvent,
    QueuedInputRow as WireQueuedInputRow, RestartPolicy as WireRestartPolicy,
    RestoreOutcome as WireRestoreOutcome, RestoreReport, RuntimeAdapterEntry, RuntimeEntry,
    RuntimeSnapshot as WireRuntimeSnapshot, RuntimeState, SessionCaps as WireSessionCaps,
    ShellKind as WireShellKind, SnapshotChunk as WireSnapshotChunk,
    StructuredEvent as WireStructuredEvent, SubscribeAction, TerminalInfo,
    TerminalState as WireTerminalState, ToolCategory as WireToolCategory,
    ToolOutcome as WireToolOutcome, TurnOutcome as WireTurnOutcome,
};

// ── type conversion (core → wire) ─────────────────────────────────────────────────────
//
// ★No reflection round trip (do not revive)★: core↔wire through serde_json::to_value→from_value compiles when a field/tag drifts and
// silently drops (None) at runtime. Fields are mapped explicitly so core changes give a compile error.
// The conversion lives in the daemon crate (the core stays protocol-free — a §1 invariant); the orphan rule forbids `impl From`
// between two external types.

fn caps_to_wire(c: &CoreCaps) -> WireCaps {
    WireCaps {
        input: WireInputCaps {
            raw: c.input.raw,
            message: c.input.message,
            attachment: c.input.attachment,
        },
        output: WireOutputCaps {
            terminal_bytes: c.output.terminal_bytes,
            structured: c.output.structured,
            markdown: c.output.markdown,
            tool_events: c.output.tool_events,
            usage: c.output.usage,
        },
        control: WireControlCaps {
            resize: c.control.resize,
            interrupt: c.control.interrupt,
            cancel: c.control.cancel,
            graceful_shutdown: c.control.graceful_shutdown,
        },
        session: WireSessionCaps {
            resume: c.session.resume,
            snapshot: c.session.snapshot,
            cwd_env: c.session.cwd_env,
        },
        model: WireModelCaps {
            select: c.model.select,
            temperature: c.model.temperature,
            max_tokens: c.model.max_tokens,
        },
    }
}

pub(crate) fn status_to_wire(status: &CoreStatus) -> engram_dashboard_protocol::AgentStatus {
    use engram_dashboard_protocol::AgentStatus as W;
    match status {
        CoreStatus::Preparing { runtime } => W::Preparing {
            runtime: engram_dashboard_protocol::RuntimeRef {
                plugin: runtime.plugin.clone(),
                adapter: runtime.adapter.clone(),
            },
        },
        CoreStatus::Running => W::Running,
        CoreStatus::Exiting => W::Exiting,
        CoreStatus::Exited { code } => W::Exited { code: *code },
        CoreStatus::Failed { message } => W::Failed {
            message: message.clone(),
        },
        CoreStatus::Killed => W::Killed,
    }
}

pub(crate) fn agent_info_to_wire(a: &CoreAgentInfo) -> WireAgentInfo {
    WireAgentInfo {
        id: a.id,
        name: a.name.clone(),
        cwd: a.cwd.clone(),
        status: status_to_wire(&a.status),
        cols: a.cols,
        rows: a.rows,
        epoch: a.epoch,
        capabilities: caps_to_wire(&a.capabilities),
    }
}

// ── plain terminals (ADR-0603) ──

pub(super) fn shell_kind_from_wire(shell: WireShellKind) -> CoreShellKind {
    match shell {
        WireShellKind::PowerShell => CoreShellKind::PowerShell,
        WireShellKind::Cmd => CoreShellKind::Cmd,
    }
}

pub(super) fn terminal_row_to_wire(row: TerminalRow) -> TerminalInfo {
    TerminalInfo {
        id: row.id.0,
        shell: match row.shell {
            CoreShellKind::PowerShell => WireShellKind::PowerShell,
            CoreShellKind::Cmd => WireShellKind::Cmd,
        },
        cwd: row.cwd,
        cols: row.cols,
        rows: row.rows,
        opened_at: row.opened_at,
        state: match row.state {
            CoreTerminalState::Running { epoch } => WireTerminalState::Running { epoch },
            CoreTerminalState::Ended { epoch, code } => WireTerminalState::Ended { epoch, code },
            CoreTerminalState::Failed { reason } => WireTerminalState::Failed { reason },
            CoreTerminalState::Stored => WireTerminalState::Stored,
        },
    }
}

pub(crate) fn terminal_list_event(list: &TerminalList) -> AgentEvent {
    let rows = list.terminals.iter().cloned();
    AgentEvent::TerminalListUpdated {
        rev: list.rev,
        terminals: rows.map(terminal_row_to_wire).collect(),
    }
}

// ADR-0564
pub(super) fn pty_facts_to_wire(facts: CorePtyFacts) -> WirePtyFacts {
    WirePtyFacts {
        cols: facts.cols,
        rows: facts.rows,
        conpty: facts.conpty,
    }
}

// ADR-0567
pub(super) fn pty_sizes_to_wire(sizes: &[CorePtySizeFrom]) -> Vec<WirePtySizeFrom> {
    sizes
        .iter()
        .map(|size| WirePtySizeFrom {
            from_seq: size.from_seq,
            cols: size.cols,
            rows: size.rows,
        })
        .collect()
}

/// Launch notices → the `Spawned.notices` rows — `None` for none (the wire never carries an empty list).
// TRD S25 §5-2 16
pub(super) fn notices_to_wire(notices: &[Notice]) -> Option<Vec<serde_json::Value>> {
    (!notices.is_empty()).then(|| notices.iter().map(notice_row).collect())
}

pub(crate) fn restore_outcome_to_wire(outcome: &CoreRestoreOutcome) -> WireRestoreOutcome {
    match outcome {
        CoreRestoreOutcome::Resumed => WireRestoreOutcome::Resumed,
        CoreRestoreOutcome::Started => WireRestoreOutcome::Started,
        CoreRestoreOutcome::FreshFallback {
            old_sid,
            new_sid,
            reason,
        } => WireRestoreOutcome::FreshFallback {
            old_sid: old_sid.as_ref().map(|id| id.as_str().to_owned()),
            new_sid: new_sid.as_str().to_owned(),
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Blocked { reason } => WireRestoreOutcome::Blocked {
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Failed { reason } => WireRestoreOutcome::Failed {
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Preparing => WireRestoreOutcome::Preparing,
    }
}

pub(crate) fn core_agents_to_wire(agents: Vec<CoreAgentInfo>) -> Vec<WireAgentInfo> {
    agents.iter().map(agent_info_to_wire).collect()
}

pub(super) fn output_format_from_wire(f: WireAgentOutputFormat) -> CoreAgentOutputFormat {
    match f {
        WireAgentOutputFormat::Terminal => CoreAgentOutputFormat::Terminal,
        WireAgentOutputFormat::StreamJson => CoreAgentOutputFormat::StreamJson,
    }
}

fn output_format_to_wire(f: CoreAgentOutputFormat) -> WireAgentOutputFormat {
    match f {
        CoreAgentOutputFormat::Terminal => WireAgentOutputFormat::Terminal,
        CoreAgentOutputFormat::StreamJson => WireAgentOutputFormat::StreamJson,
    }
}

pub(super) fn spawn_command_to_wire(cmd: &CoreSpawnCommand) -> WireSpawnCommand {
    match cmd {
        CoreSpawnCommand::Harness {
            harness,
            mode,
            extra_args,
        } => WireSpawnCommand::Harness {
            harness: harness.clone(),
            mode: Some(output_format_to_wire(*mode)),
            extra_args: extra_args.clone(),
        },
        CoreSpawnCommand::Program { program, args } => WireSpawnCommand::Program {
            program: program.clone(),
            args: args.clone(),
        },
    }
}

fn restart_policy_to_wire(p: CoreRestartPolicy) -> WireRestartPolicy {
    match p {
        CoreRestartPolicy::Never => WireRestartPolicy::Never,
        CoreRestartPolicy::OnCrash => WireRestartPolicy::OnCrash,
        CoreRestartPolicy::Always => WireRestartPolicy::Always,
    }
}

// ADR-0172
fn failure_kind_to_wire(k: CoreFailureKind) -> WireFailureKind {
    match k {
        CoreFailureKind::NoConversationToResume => WireFailureKind::NoConversationToResume,
        CoreFailureKind::SpawnFailed => WireFailureKind::SpawnFailed,
        CoreFailureKind::EarlyExitAfterResume => WireFailureKind::EarlyExitAfterResume,
        CoreFailureKind::Other => WireFailureKind::Other,
        CoreFailureKind::RuntimeFailed => WireFailureKind::RuntimeFailed,
    }
}

pub(super) fn profile_to_wire(p: &CoreProfile) -> WireProfile {
    WireProfile {
        id: p.id,
        name: p.name.clone(),
        display_name: p.display_name.clone(),
        // The core AgentId and the wire ProfileId are the same Uuid alias, so they are copied without conversion.
        parent_id: p.parent_id,
        command: spawn_command_to_wire(&p.command),
        cwd: p.cwd.to_string_lossy().into_owned(),
        env: p.env.clone(),
        backend_session_id: p
            .backend_session_id
            .as_ref()
            .map(|id| id.as_str().to_owned()),
        old_session_ids: p
            .old_session_ids
            .iter()
            .map(|u| u.as_str().to_owned())
            .collect(),
        epoch: p.epoch,
        auto_restore: p.auto_restore,
        restart_policy: restart_policy_to_wire(p.restart_policy),
        restart_count: p.restart_count,
        failed_reason: p.failed_reason.clone(),
        last_failure: p.last_failure.map(failure_kind_to_wire),
        last_failure_reason: p.last_failure_reason.clone(),
        created_at: p.created_at,
        last_active: p.last_active,
        last_start_at: p.last_start_at,
    }
}

pub(crate) fn core_profiles_to_wire(profiles: Vec<CoreProfile>) -> Vec<WireProfile> {
    profiles.iter().map(profile_to_wire).collect()
}

pub(super) fn snapshot_chunk_to_wire(c: &CoreOutputChunk) -> WireSnapshotChunk {
    WireSnapshotChunk {
        seq: c.seq,
        data: c.data.clone(),
    }
}

/// Returns `Option` as a TerminalBytes defense: `OutputEvent::TerminalBytes` should never reach this conversion (console raw bytes are
/// split at the sink into a tag0 frame; only the `OutputPayload::Event` arm calls this) and the wire `StructuredEvent` has no such
/// variant (ADR-0045). `None` instead of a panic: a tag0/tag1 misclassification is an upstream wiring bug, not worth killing the
/// connection (call site: `agent_conn::FrameOutputSink::send`).
pub(crate) fn output_event_to_wire(ev: &CoreOutputEvent) -> Option<WireStructuredEvent> {
    match ev {
        CoreOutputEvent::TerminalBytes(_) => None,
        CoreOutputEvent::TextDelta {
            text,
            turn_id,
            message_id,
        } => Some(WireStructuredEvent::TextDelta {
            text: text.clone(),
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
        }),
        CoreOutputEvent::ToolCall {
            name,
            args_json,
            id,
            turn_id,
            message_id,
            category,
        } => Some(WireStructuredEvent::ToolCall {
            name: name.clone(),
            args_json: args_json.clone(),
            id: id.clone(),
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
            category: Some(tool_category_to_wire(*category)),
        }),
        CoreOutputEvent::ToolResult { id, outcome } => Some(WireStructuredEvent::ToolResult {
            id: id.clone(),
            outcome: tool_outcome_to_wire(*outcome),
        }),
        CoreOutputEvent::ToolOutput { id, text } => Some(WireStructuredEvent::ToolOutput {
            id: id.clone(),
            text: text.clone(),
        }),
        CoreOutputEvent::Usage {
            input_tokens,
            output_tokens,
            turn_id,
        } => Some(WireStructuredEvent::Usage {
            input_tokens: *input_tokens,
            output_tokens: *output_tokens,
            turn_id: turn_id.clone(),
        }),
        CoreOutputEvent::MessageDone {
            turn_id,
            message_id,
        } => Some(WireStructuredEvent::MessageDone {
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
        }),
        CoreOutputEvent::TurnEnd { turn_id, outcome } => Some(WireStructuredEvent::TurnEnd {
            turn_id: turn_id.clone(),
            outcome: turn_outcome_to_wire(outcome),
        }),
        CoreOutputEvent::Error(message) => Some(WireStructuredEvent::Error {
            message: message.clone(),
        }),
        CoreOutputEvent::Structured { kind, json } => Some(WireStructuredEvent::Structured {
            kind: kind.clone(),
            json: json.clone(),
        }),
        CoreOutputEvent::QueuedInput(op) => Some(WireStructuredEvent::QueuedInput {
            op: queued_input_to_wire(op),
        }),
    }
}

/// A roster-event domain → wire. ★No `_` branch★: new events/causes must be a compile error so none silently folds into another
/// (the frontend accumulator reduces like the roster only if the event sequence crosses as is).
// ADR-0231
fn queued_input_to_wire(op: &CoreQueuedInputEvent) -> WireQueuedInputEvent {
    match op {
        CoreQueuedInputEvent::Queued { id, text } => WireQueuedInputEvent::Queued {
            id: id.clone(),
            text: text.clone(),
        },
        CoreQueuedInputEvent::CancelRequested { id } => {
            WireQueuedInputEvent::CancelRequested { id: id.clone() }
        }
        CoreQueuedInputEvent::CancelAnswered { id, removed } => {
            WireQueuedInputEvent::CancelAnswered {
                id: id.clone(),
                removed: *removed,
            }
        }
        CoreQueuedInputEvent::CancelFailed { id } => {
            WireQueuedInputEvent::CancelFailed { id: id.clone() }
        }
        CoreQueuedInputEvent::HandedOver { id, sent } => WireQueuedInputEvent::HandedOver {
            id: id.clone(),
            sent: *sent,
        },
        CoreQueuedInputEvent::Delivered { id } => {
            WireQueuedInputEvent::Delivered { id: id.clone() }
        }
        CoreQueuedInputEvent::Dropped { id, cause } => WireQueuedInputEvent::Dropped {
            id: id.clone(),
            cause: drop_cause_to_wire(*cause),
        },
        CoreQueuedInputEvent::AckUnavailable { delivered } => {
            WireQueuedInputEvent::AckUnavailable {
                delivered: delivered
                    .iter()
                    .map(|CoreDeliveredCopy { id, text }| WireDeliveredCopy {
                        id: id.clone(),
                        text: text.clone(),
                    })
                    .collect(),
            }
        }
    }
}

fn drop_cause_to_wire(cause: CoreDropCause) -> WireDropCause {
    match cause {
        CoreDropCause::Withdrawn => WireDropCause::Withdrawn,
        CoreDropCause::Interrupted => WireDropCause::Interrupted,
        CoreDropCause::AgentEnded => WireDropCause::AgentEnded,
        CoreDropCause::Rejected => WireDropCause::Rejected,
        CoreDropCause::Unknown => WireDropCause::Unknown,
    }
}

/// The answer of one list lookup → wire, using the `as_str` words of the bus `agent.listQueuedInputs`. Destructured so a new
/// manager field is a compile error.
// ADR-0231
pub(super) fn queued_listing_to_wire(
    request_id: engram_dashboard_protocol::RequestId,
    agent_id: AgentId,
    listing: QueuedListing,
) -> AgentEvent {
    let QueuedListing {
        rows,
        as_of_seq,
        epoch,
        stopped_after_error,
    } = listing;
    let inputs = rows
        .into_iter()
        .map(|ListedRow { id, text, state }| WireQueuedInputRow {
            id,
            text,
            state: state.as_str().to_string(),
            cancel: match state {
                ListedState::Cancelling {
                    answer,
                    vendor_closed,
                } => Some(WireQueuedInputCancel {
                    answer: answer.as_str().to_string(),
                    vendor_closed,
                }),
                ListedState::Queued | ListedState::Sent | ListedState::Unconfirmed => None,
            },
        })
        .collect();
    AgentEvent::QueuedInputs {
        request_id,
        agent_id,
        inputs,
        as_of_seq,
        epoch,
        stopped_after_error,
    }
}

/// Tool kind domain → wire. ★No `_` branch★: a new kind must be a compile error so it never silently folds into another kind.
/// The daemon does not know vendor tool names — each backend translator already decided.
// ADR-0239
fn tool_category_to_wire(category: CoreToolCategory) -> WireToolCategory {
    match category {
        CoreToolCategory::Read => WireToolCategory::Read,
        CoreToolCategory::Search => WireToolCategory::Search,
        CoreToolCategory::List => WireToolCategory::List,
        CoreToolCategory::Edit => WireToolCategory::Edit,
        CoreToolCategory::Command => WireToolCategory::Command,
        CoreToolCategory::Web => WireToolCategory::Web,
        CoreToolCategory::Agent => WireToolCategory::Agent,
        CoreToolCategory::Mcp => WireToolCategory::Mcp,
        CoreToolCategory::Other => WireToolCategory::Other,
    }
}

/// Tool-end outcome domain → wire. ★No `_` branch★: a denial folded into a failure would make "N errors" false.
// ADR-0241
fn tool_outcome_to_wire(outcome: CoreToolOutcome) -> WireToolOutcome {
    match outcome {
        CoreToolOutcome::Completed => WireToolOutcome::Completed,
        CoreToolOutcome::Failed => WireToolOutcome::Failed,
        CoreToolOutcome::Declined => WireToolOutcome::Declined,
        CoreToolOutcome::Refused => WireToolOutcome::Refused,
    }
}

/// Turn outcome domain → wire. ★No `_` branch★: a new outcome must not silently fold into `Unknown`.
fn turn_outcome_to_wire(outcome: &CoreTurnOutcome) -> WireTurnOutcome {
    match outcome {
        CoreTurnOutcome::Completed => WireTurnOutcome::Completed,
        CoreTurnOutcome::Failed { detail } => WireTurnOutcome::Failed {
            detail: detail.clone(),
        },
        CoreTurnOutcome::Interrupted => WireTurnOutcome::Interrupted,
        CoreTurnOutcome::Unknown => WireTurnOutcome::Unknown,
    }
}

pub(crate) fn core_report_to_wire(report: CoreRestoreReport) -> RestoreReport {
    RestoreReport {
        agent_id: report.agent_id,
        epoch: report.epoch,
        outcome: restore_outcome_to_wire(&report.outcome),
    }
}

pub(super) fn kind_to_action(kind: ReplayKind) -> SubscribeAction {
    match kind {
        ReplayKind::FromOldest => SubscribeAction::Reset,
        ReplayKind::Truncated => SubscribeAction::TruncatedReplay,
        ReplayKind::Resumed => SubscribeAction::Resume,
    }
}

/// The store's snapshot as the wire carries it — the same shape `runtime.status` answers (agent `commands::runtime_status_ok`).
// ADR-0469
pub fn runtime_snapshot_to_wire(snapshot: &CoreRuntimeSnapshot) -> WireRuntimeSnapshot {
    WireRuntimeSnapshot {
        revision: snapshot.revision,
        node: runtime_entry_to_wire(&snapshot.node),
        adapters: snapshot
            .adapters
            .iter()
            .map(|(key, state)| RuntimeAdapterEntry {
                plugin: key.plugin().to_owned(),
                adapter: key.adapter().to_owned(),
                entry: runtime_entry_to_wire(state),
            })
            .collect(),
    }
}

fn runtime_entry_to_wire(state: &EntryState) -> RuntimeEntry {
    let entry = |state| RuntimeEntry {
        state,
        reason: None,
        url: None,
        path: None,
        bytes: None,
        total: None,
    };
    match state {
        EntryState::Unavailable { reason } => RuntimeEntry {
            reason: Some(reason.clone()),
            ..entry(RuntimeState::Unavailable)
        },
        EntryState::Queued => entry(RuntimeState::Queued),
        EntryState::Downloading { bytes, total } => RuntimeEntry {
            bytes: Some(*bytes),
            total: *total,
            ..entry(RuntimeState::Downloading)
        },
        EntryState::Verifying => entry(RuntimeState::Verifying),
        EntryState::Unpacking => entry(RuntimeState::Unpacking),
        EntryState::Installing => entry(RuntimeState::Installing),
        EntryState::Ready { path } => RuntimeEntry {
            path: Some(path.to_string_lossy().into_owned()),
            ..entry(RuntimeState::Ready)
        },
        EntryState::Override { path } => RuntimeEntry {
            path: Some(path.to_string_lossy().into_owned()),
            ..entry(RuntimeState::Override)
        },
        EntryState::Failed { reason, url } => RuntimeEntry {
            reason: Some(reason.clone()),
            url: url.clone(),
            ..entry(RuntimeState::Failed)
        },
    }
}
