use engram_dashboard_agent::commands::{blank_program_refusal, create_mode, MISSING_HARNESS};
use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::manager::RenameOutcome as CoreRenameOutcome;
use engram_dashboard_agent::profile::{
    fold_harness_id, AgentLaunch as CoreSpawnCommand, AgentOutputFormat as CoreAgentOutputFormat,
    AgentProfile as CoreProfile, Reparent, KEPT_CHILDREN_REFUSAL, KEPT_PARENT_REFUSAL,
};
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_protocol::{AgentEvent, AgentSpawnCommand as WireSpawnCommand, RequestId};

use super::fanout::{broadcast_agent_list, broadcast_profile_list};
use super::log_text::sanitize_for_log;
use super::replies::{profile_error_text, reply, unknown_harness_text};
use super::session::{may_start, ConnectionSession};
use super::wire::{core_profiles_to_wire, output_format_from_wire, profile_to_wire};
use super::{ConnectionCore, Outbound, OutboundSink};

/// A harness launch's mode when the packet leaves it out: `CreateProfile`'s default since before harness ids (`Terminal`).
const CREATE_PROFILE_DEFAULT_MODE: CoreAgentOutputFormat = CoreAgentOutputFormat::Terminal;

/// The wire launch → the core launch a `CreateProfile` stores. `Err` = the refusal text: an id the registry does not accept
/// now (no wait), a mode it does not launch in ([`create_mode`]'s reason), or a blank program — nothing is stored either way.
/// ★Both arms carry what they were given★: a mode left out takes `CreateProfile`'s own default
/// ([`CREATE_PROFILE_DEFAULT_MODE`]); `SpawnByCwd` does not come here — the agent crate's creation body holds its default.
// ADR-0441
fn create_profile_launch(
    harnesses: &dyn HarnessLookup,
    launch: WireSpawnCommand,
) -> Result<CoreSpawnCommand, String> {
    match launch {
        // A blank program is refused like `agent.newProgram` refuses it — a profile that runs nothing never wakes.
        WireSpawnCommand::Program { program, args } => match blank_program_refusal(&program) {
            Some(text) => Err(format!("{text} Not created.")),
            None => Ok(CoreSpawnCommand::Program { program, args }),
        },
        WireSpawnCommand::Harness {
            harness,
            mode,
            extra_args,
        } => {
            let id = fold_harness_id(&harness);
            if harnesses.known(&id).is_err() {
                return Err(unknown_harness_text(harnesses, &harness, "Not created."));
            }
            let mode = mode.map_or(CREATE_PROFILE_DEFAULT_MODE, output_format_from_wire);
            let mode = create_mode(harnesses, &id, Some(mode))
                .map_err(|reason| format!("{reason}. Not created."))?;
            Ok(CoreSpawnCommand::harness(&id, mode, extra_args))
        }
    }
}

impl ConnectionCore {
    // ── profile CRUD (phase4 stage 1) — an unchosen launch is refused, not defaulted (`handle_spawn_by_cwd`) ──
    pub(super) fn handle_list_profiles(&self, request_id: RequestId, sink: &dyn OutboundSink) {
        let _ = sink.enqueue(Outbound::event(AgentEvent::ProfileList {
            request_id,
            profiles: core_profiles_to_wire(self.manager.agent_snapshots()),
        }));
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn handle_create_profile(
        &self,
        name: String,
        cwd: String,
        env: Vec<(String, String)>,
        auto_restore: bool,
        launch: Option<WireSpawnCommand>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        let Some(launch) = launch else {
            reply(sink, request_id, Err(MISSING_HARNESS.to_string()));
            return;
        };
        // ADR-0441: an id the registry does not accept now is refused before anything is stored (no profile that
        //   could never wake); a program is stored by its kind.
        let command = match create_profile_launch(self.harnesses.as_ref(), launch) {
            Ok(command) => command,
            Err(refusal) => {
                reply(sink, request_id, Err(refusal));
                return;
            }
        };
        let profile = CoreProfile::new(
            name,
            command,
            std::path::PathBuf::from(cwd),
            env,
            auto_restore,
        );
        // ★A version with a caller — if the store does not accept it, do not register and answer an error (no broadcast)★.
        // ADR-0291 R17 (D3)
        // ADR-0490: the tree's create menu is a creation path too — the setting applied is inserted only while
        //   the registry still holds it (a rename or delete rewriting it rewrites the roster in the same lock), else
        //   applied again.
        // ADR-0520 decision 6: off the async worker — the default-preset check reads under the library lock, which a
        //   write may hold; awaited, so the reply still follows the create.
        let mgr = self.manager.clone();
        let origin = session.origin.clone();
        let created = tokio::task::spawn_blocking(move || {
            may_start(&origin)?;
            loop {
                let setting = mgr.new_agent_preset();
                let mut attached = profile.clone();
                setting.apply_to(&mut attached, mgr.default_preset_present());
                match mgr.try_create_agent_if(attached, |now| *now == setting) {
                    Ok(Some(stored)) => break Ok(stored),
                    Ok(None) => tracing::debug!(
                        conn_id,
                        "CreateProfile: the preset attached to new agents changed before the insert; applying it again"
                    ),
                    Err(e) => break Err(e),
                }
            }
        })
        .await;
        let created = match created {
            Ok(created) => created,
            Err(e) => {
                reply(sink, request_id, Err(format!("create task failed: {e}")));
                return;
            }
        };
        match created {
            Ok(stored) => {
                let wire = profile_to_wire(&stored);
                // Reply with one Created — no Ack (prevents a duplicate resolve).
                let _ = sink.enqueue(Outbound::event(AgentEvent::Created {
                    request_id,
                    profile: wire,
                }));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    conn_id,
                    "CreateProfile",
                    "the profile was not created",
                    e,
                )),
            ),
        }
    }

    pub(super) fn handle_delete_profile(
        &self,
        profile_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // Delete cleanup hook (ADR-0116 decision 3): the only profile removal point. Lock-order obligation and gate axis are canonical in
        // `handle_profile_deleted`; decision and cleanup are by profile id, the pre-removal name is for logs only (ADR-0309 decision 6).
        // The trigger (roster absence) is the kernel's DeliveryPort decision; checking here would split it.
        let deleted_name = self
            .manager
            .agent_snapshot(profile_id)
            .map(|p| p.canonical_name_when_live());
        // Again: the read above waits for the profile lock, which is held over a save to disk.
        // ADR-0552
        if let Err(cut) = may_start(&session.origin) {
            reply(sink, request_id, Err(cut.to_string()));
            return;
        }
        // ★If the store does not accept it nothing was deleted★: answer an error with no `Ack` · broadcast · cleanup hook, or a live profile's
        // parked mail · contracts would be cleaned.
        // ADR-0291 R17 (D3)
        if let Err(e) = self.manager.try_delete_agent(profile_id) {
            let message = profile_error_text(
                session.conn_id,
                "DeleteProfile",
                &format!("profile {profile_id} was not deleted"),
                e,
            );
            reply(sink, request_id, Err(message));
            return;
        }
        reply(sink, request_id, Ok(()));
        broadcast_profile_list(self.fanout.as_ref(), &self.manager);
        if let (Some(name), Some(messaging)) = (deleted_name, self.messaging.get()) {
            // No child stdin blocking write on this path (queue cleanup + ledger transition + a short roster snapshot), so it runs in this
            // async context without spawn_blocking.
            let out = messaging.handle_profile_deleted(profile_id, &name);
            tracing::debug!(
                profile = %profile_id,
                // The name is a client-chosen string checked only for non-empty (core `profile.rs`), so shape · length are bounded here
                // ([`sanitize_for_log`]). The hook above gets the original.
                name = %sanitize_for_log(&name),
                skipped_live = out.skipped_live,
                parked_failed = out.failed_parked,
                contracts_failed = out.failed_contracts,
                "profile deleted — running the messaging delete-cleanup hook (ADR-0116 decision 3)"
            );
        }
    }

    // The three below are versions with a caller — if the store does not accept it nothing changes and an
    //   error is answered with no broadcast.
    // ADR-0291 R17 (D3)
    pub(super) fn handle_set_profile_auto_restore(
        &self,
        profile_id: AgentId,
        auto_restore: bool,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self
            .manager
            .try_set_agent_auto_restore(profile_id, auto_restore)
        {
            Ok(true) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(false) => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "SetProfileAutoRestore",
                    &format!("the auto-restore flag of profile {profile_id} was not changed"),
                    e,
                )),
            ),
        }
    }

    pub(super) fn handle_rename_profile(
        &self,
        profile_id: AgentId,
        name: Option<String>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.manager.try_rename_agent(profile_id, name) {
            Ok(CoreRenameOutcome::Renamed(_)) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
                // For a live agent the list name (`AgentInfo.name`) also changes (a dormant profile's list stays as is) — the shell's tab auto
                //   name · window title read the name only from this list (TRD S26-window-chrome §4-3).
                broadcast_agent_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(CoreRenameOutcome::Unchanged(_)) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(CoreRenameOutcome::NotFound) => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
            Ok(CoreRenameOutcome::Exhausted) => reply(
                sink,
                request_id,
                Err(format!(
                    "name suffix space exhausted — cannot assign a unique name: {profile_id}"
                )),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "RenameProfile",
                    &format!("profile {profile_id} was not renamed"),
                    e,
                )),
            ),
        }
    }

    pub(super) fn handle_reparent_profile(
        &self,
        child_id: AgentId,
        parent_id: Option<AgentId>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.manager.try_reparent_agent(child_id, parent_id) {
            Ok(Reparent::Moved) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(Reparent::Refused) => reply(
                sink,
                request_id,
                Err(format!(
                    "reparent rejected (missing/self-parent/cycle/2-level): child={child_id}"
                )),
            ),
            // ADR-0485: the refusals the tree cannot explain — they come from agents this build does not show.
            Ok(Reparent::RefusedForKeptChildren) => reply(
                sink,
                request_id,
                Err(format!("{KEPT_CHILDREN_REFUSAL} child={child_id}")),
            ),
            Ok(Reparent::RefusedForKeptParent) => reply(
                sink,
                request_id,
                Err(format!("{KEPT_PARENT_REFUSAL} child={child_id}")),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "ReparentProfile",
                    &format!("profile {child_id} was not moved"),
                    e,
                )),
            ),
        }
    }
}
