//! Waking an agent: the activation entries (a caller's wake, boot restore), the Fresh and resume verbs under them, and the record of
//!   how each ended. A pending launch's verdict is recorded here too; its failure before the publication, and its start without a link,
//!   are recorded by `preparing.rs`. The process is opened by `spawn.rs`; whether it came up is read by `activation_verdict.rs`; what
//!   the reply shows of its notices is `launch_notices.rs`.

use std::time::{Duration, Instant};

use super::activation_verdict::EarlyVerdict;
use super::launch_notices::LaunchNotices;
use super::spawn::{Entry, LinkWatch, ReservationHolder};
use super::{AgentManager, NoticeDelivery, SpawnOutcome, LINK_RESOLUTION_BACKSTOP};
use crate::backend::{self, AgentHarness, CallCtx};
use crate::failure::AgentFailureKind;
use crate::harness_lookup::HarnessHandle;
use crate::launch::{BlockReason, Notice};
use crate::profile::{AgentProfile, RestoreOutcome, RestoreReport, SpawnMode};
use crate::types::{AgentId, AgentInfo, AgentStatus, PtyError};

#[cfg(test)]
mod tests;

/// Spawn interval between agents during restore, and between the pending launches one pass of the `agent-preparing` thread opens
/// (stagger to prevent concurrent bursts).
pub(super) const RESTORE_STAGGER: Duration = Duration::from_millis(200);

/// Who asked for an activation. Only a launch a person asked for from the screen (a WS request) keeps the rows it was
/// refused with ([`AgentProfile::last_refusal`]); a bus caller (an LLM, the CLI) gets them in its reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchOrigin {
    /// The screen — a person's launch.
    Screen,
    /// The bus, or the daemon itself.
    Other,
}

/// A successful activation and the launch notices for its reply.
#[derive(Debug, Clone)]
pub struct Activated {
    pub info: AgentInfo,
    /// The plan's notices — empty when this call launched nothing (the agent was already running), when the plan had
    /// no notices, or when the agent was already shown this set ([`AgentProfile::notice_fingerprint`]); otherwise the
    /// plan's full list — followed by the run notices the link raised while setting up (e.g.
    /// [`crate::launch::ACP_INSTRUCTIONS_DEFERRED`]), which are given on every launch they occur, whatever the fingerprint.
    // ADR-0341
    // ADR-0420
    pub notices: Vec<Notice>,
    /// This launch's notice set differs from the one stored as shown — also for an empty set (X → none) — or this launch
    /// dropped a set of the agent handed out with [`NoticeDelivery::OnAcknowledgement`] and not acknowledged yet (it is
    /// out of date: the token no longer records it). `false` when this call launched nothing.
    // ADR-0491
    // ADR-0503 d2
    pub notices_changed: bool,
    /// With [`NoticeDelivery::OnAcknowledgement`] and a changed set that is not empty: what the caller hands back to
    /// [`AgentManager::notices_shown`] once it showed the set. `None` otherwise, and when the agent was deleted meanwhile.
    // ADR-0491
    pub notice_token: Option<String>,
}

impl Activated {
    /// A success that launched nothing (already running, or another request's launch) — no notices to show or record.
    pub(super) fn launched_nothing(info: AgentInfo) -> Self {
        Self {
            info,
            notices: Vec::new(),
            notices_changed: false,
            notice_token: None,
        }
    }
}

/// The kind written into 「the last failure」 when the launch ended with `Err` before producing a process. ★A save `Err` · a
/// launch-material block · a preparation race are 「other」, not `SpawnFailed`★ — none of them tried to open a process, and `SpawnFailed`
/// (missing executable · permissions etc.) would make the screen and the LLM suspect the execution environment.
/// ★Every variant is named — no default arm★: a new refusal before the process must be classified here, not fall into `SpawnFailed`.
/// What [`leaves_no_failure`] holds for is never recorded; it is named here so a record site that misses the rule still does not
///   write `SpawnFailed`.
// ADR-0291 R17
// ADR-0319
// ADR-0386
fn spawn_error_kind(e: &PtyError) -> AgentFailureKind {
    match e {
        PtyError::Store(_)
        | PtyError::LaunchBlocked(_)
        | PtyError::LaunchRaced
        | PtyError::WorkingFolderChanging
        | PtyError::ShuttingDown(_) => AgentFailureKind::Other,
        PtyError::NotFound(_)
        | PtyError::SpawnFailed(_)
        | PtyError::WriteFailed(_)
        | PtyError::CwdDenied
        | PtyError::Io(_)
        | PtyError::Unsupported(_)
        | PtyError::RosterFull { .. } => AgentFailureKind::SpawnFailed,
    }
}

/// Whether an activation refused with `e` writes no 「last failure」 and leaves an older one as it is — the one rule of both record
/// sites (Fresh `note_spawn_result` · Resume `resume_no_fallback`):
/// - it lost to a working-folder change, or a shutdown cut it off;
/// - a launch block whose rows `agent.rosterSummary` finds by itself: the tree's mark then follows the summary and goes with the
///   repair, while a record would stay until the next successful start. A block with a [`crate::launch::LaunchBlocked::launch_only`]
///   row is recorded — the summary does not see that row, and a bus launch keeps no `last_refusal`.
// ADR-0172
// ADR-0386
// ADR-0475
// ADR-0582
fn leaves_no_failure(e: &PtyError) -> bool {
    match e {
        PtyError::WorkingFolderChanging | PtyError::ShuttingDown(_) => true,
        PtyError::LaunchBlocked(blocked) => blocked.launch_only.is_empty(),
        _ => false,
    }
}

/// The failures cut before opening a process that the caller must receive **as a kind** — the bus tells a save refusal · launch block ·
/// working-folder change · shutdown from other failures. The resume verb raises only these as `Err` and folds the rest into the
/// activation outcome text. ★A shutdown is the one that can also come after the process opened★ — the launch was withheld and its process
/// ended before anyone saw it.
// ADR-0291 R17
// ADR-0334
// ADR-0386
// ADR-0475
fn refused_before_spawn(e: &PtyError) -> bool {
    matches!(
        e,
        PtyError::Store(_)
            | PtyError::LaunchBlocked(_)
            | PtyError::LaunchRaced
            | PtyError::WorkingFolderChanging
            | PtyError::ShuttingDown(_)
    )
}

/// One activation's launch budget — the launch reply bound from now. An activation entry (a wake, a spawn, a boot restore)
///   starts it once and hands it to everything that activation asks its harness: the mode decision, the resolve, the spawn
///   body and the resume-failure classification — no second independent deadline. No caller deadline reaches the manager,
///   so the budget is measured from where the activation starts.
// ADR-0360
// ADR-0441
pub fn launch_budget() -> CallCtx {
    CallCtx::until(Instant::now() + Duration::from_secs(crate::types::LAUNCH_REPLY_BOUND_SECS))
}

/// The harness an activation runs and that activation's launch budget — resolved once at the activation entry and handed
///   down, so every harness call of one activation answers within one deadline.
// ADR-0441
pub(super) struct LaunchHarness {
    handle: HarnessHandle,
    pub(super) call: CallCtx,
}

impl LaunchHarness {
    pub(super) fn harness(&self) -> &dyn AgentHarness {
        self.handle.harness()
    }
}

impl AgentManager {
    /// The harness `profile` launches, with the activation's launch budget `call` — a `Program` by its kind, a harness
    ///   through the port (which may wait for a loading harness up to `call`, so never on an async task). An unavailable
    ///   harness is a `SpawnFailed` naming it and the reason.
    // ADR-0441
    pub(super) fn resolve_harness(
        &self,
        profile: &AgentProfile,
        call: &CallCtx,
    ) -> Result<LaunchHarness, PtyError> {
        crate::harness_lookup::resolve(self.harnesses.as_ref(), &profile.command, call)
            .map(|handle| LaunchHarness {
                handle,
                call: *call,
            })
            .map_err(|why| {
                PtyError::SpawnFailed(format!(
                    "agent harness '{}' unavailable: {why}",
                    profile.command.harness_id().unwrap_or_default()
                ))
            })
    }

    /// [`AgentManager::resolve_harness`] for an activation entry: an unavailable harness fails the wake and is recorded as
    ///   that entry's last failure — the agent stays asleep and shows why, never a silent fresh start (ADR-0082).
    // ADR-0172
    // ADR-0441
    fn resolve_for_activation(
        &self,
        profile: &AgentProfile,
        call: &CallCtx,
    ) -> Result<LaunchHarness, PtyError> {
        self.resolve_harness(profile, call).inspect_err(|e| {
            self.note_activation_result(profile.id, None, Some(spawn_error_kind(e)));
        })
    }

    /// The mode a wake of this stored profile starts in (ADR-0076): `Resume` when asked, or when its harness resumes the stored
    ///   session ([`backend::can_resume_profile`]); else `Fresh`. `call` = the activation's launch budget
    ///   ([`launch_budget`]) — the caller hands the same one to [`AgentManager::activate_profile_within`]. `Err` = its
    ///   harness is unavailable — recorded as the entry's last failure, so the agent stays asleep and shows why (ADR-0082).
    ///   Blocking (it may wait for a loading harness).
    // ADR-0185
    // ADR-0441
    pub fn activation_mode(
        &self,
        profile: &AgentProfile,
        resume_requested: bool,
        call: &CallCtx,
    ) -> Result<SpawnMode, PtyError> {
        let harness = self.resolve_for_activation(profile, call)?;
        Ok(
            if resume_requested || backend::can_resume_profile(harness.harness(), profile) {
                SpawnMode::Resume
            } else {
                SpawnMode::Fresh
            },
        )
    }

    /// ★Manual activation entry point — resume only, fresh-fallback abolished (ADR-0082)★. The SpawnProfile handler calls this instead of `spawn_agent`.
    ///
    /// 1. **Already running (reactivation guard)** — returns that session's AgentInfo as is, **without killing or respawning** (a harmless "already
    ///    running" signal, epoch unchanged). ★Core fix of the a4aac1a regression★: the double-spawn guard's `Err` was mistaken by
    ///    `resume_with_fresh_fallback` for a resume failure and `fallback_fresh` **killed a healthy live agent** and replaced it with an empty one.
    ///    Now blocked in two layers: this lookup first, and the guard emits `SpawnOutcome::Moot` instead of an `Err`.
    /// 2. **Fresh (truly new — no session)** — `spawn_fresh_settled`; normal creation, not a failure fallback (ADR-0076).
    /// 3. **Resume** — `resume_no_fallback` only; its Failed outcome is exposed as `Err`.
    ///
    /// ★blocking★ is decided by the link's connection axis, not the mode: links not declaring a connection (shell · terminal mode) —
    /// Resume polls up to EARLY_EXIT_WINDOW (3s), Fresh returns at once; links declaring one (ACP chat) — **both** wait for the connection
    /// outcome, a **signal** (ADR-0201) returning immediately normally (~130ms), capped by [`LINK_RESOLUTION_BACKSTOP`] (giving up, not deciding).
    /// The reactivation and in-flight guards return at once on either axis. A failure can return sooner when the diagnostic stream speaks first.
    /// **Contract: call only on a blocking pool** — worst case is that backstop plus the teardown's `session.kill` (pump join ≤ 5 s) with **no
    /// yield point**, so an async worker would be tied up and N stuck activations stop other connections' commands. The four production callers keep it
    /// (command bus behind `blocking_handler` in `crate::commands::make_table`; WS `Spawn` · `SpawnProfile` behind `spawn_blocking` in `connection_core`
    /// — `SpawnProfile` through `activate_profile_reporting`).
    /// ★The entry with a caller (`Entry::Caller`)★ — a save `Err` of the pre-launch roster change does not launch ([`PtyError::Store`]; partial
    /// success = [`AgentManager::spawn_agent_watching_link`]); boot restore uses `Entry::Internal`.
    /// A launch-material block = [`PtyError::LaunchBlocked`] · the launch inputs (attachments · command · env) changed both times, the passed
    ///   copy's command · env differ from the roster, or the checked source changed before material preparation = [`PtyError::LaunchRaced`] —
    ///   the same variant returns for a new conversation or a resume, and the 「last failure」 is 「other」. A working-folder
    ///   change holding the agent's reservation = [`PtyError::WorkingFolderChanging`] — nothing recorded.
    /// Records no notice fingerprint and drops the notices — [`AgentManager::activate_profile_reporting`] with
    ///   [`NoticeDelivery::Withheld`].
    // ADR-0082
    // ADR-0076
    // ADR-0201
    // ADR-0291 R17 (E3)
    pub fn activate_profile(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
    ) -> Result<AgentInfo, PtyError> {
        self.activate_profile_reporting(
            profile,
            mode,
            NoticeDelivery::Withheld,
            LaunchOrigin::Other,
        )
        .map(|a| a.info)
    }

    /// [`AgentManager::activate_profile`] plus the launch notices for the caller's reply ([`Activated::notices`]).
    ///
    /// `delivery` = whether the caller shows them. With [`NoticeDelivery::Delivered`] a success that started a process
    ///   (a fresh start, or a resume — incl. a resume request that opened a new conversation) records the notice
    ///   fingerprint; with [`NoticeDelivery::OnAcknowledgement`] such a success with a changed set answers a token
    ///   ([`Activated::notice_token`]) and the set is recorded only when [`AgentManager::notices_shown`] gets it back —
    ///   except a changed empty set, which gets no token and is recorded at once (ADR-0503 d2). An
    ///   activation that launched nothing (already running) or failed anywhere — before the process, or after it
    ///   (`EarlyVerdict::LinkFailed`, an early exit, a diagnosed resume failure) — records nothing and answers no token.
    // ADR-0341
    // ADR-0491
    // ADR-0503 d2
    // TRD S25 §1-5 「Notices once per agent」
    /// `origin` = who asked ([`LaunchOrigin`]).
    pub fn activate_profile_reporting(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
    ) -> Result<Activated, PtyError> {
        self.activate_through(
            profile,
            mode,
            delivery,
            origin,
            Entry::Caller,
            &launch_budget(),
        )
    }

    /// The caller activation body — `entry` = [`Entry::Caller`], or a create's [`Entry::Create`] (Fresh only); `call` = the
    /// activation's launch budget (ADR-0441). A launch block of a screen launch keeps its launch-only rows
    /// ([`AgentProfile::last_refusal`]).
    pub(super) fn activate_through(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        entry: Entry<'_>,
        call: &CallCtx,
    ) -> Result<Activated, PtyError> {
        let activated = self.activate_entry(profile, mode, delivery, origin, entry, call);
        if let (LaunchOrigin::Screen, Err(PtyError::LaunchBlocked(blocked))) = (origin, &activated)
        {
            // A block refuses before any incarnation — no epoch to compare.
            self.note_refusal(profile.id, None, blocked.launch_only.clone());
        }
        activated
    }

    /// [`AgentManager::activate_profile_reporting`] within a launch budget the caller already started — a caller that decided
    ///   the mode first ([`AgentManager::activation_mode`]) hands the same `call` here, so one activation runs on one deadline.
    // ADR-0360
    // ADR-0441
    pub fn activate_profile_within(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        call: &CallCtx,
    ) -> Result<Activated, PtyError> {
        self.activate_through(profile, mode, delivery, origin, Entry::Caller, call)
    }

    /// The activation body under [`AgentManager::activate_through`] — the entry and the launch budget it was handed; `origin` goes
    ///   with a launch that waits for its runtime adapter, whose open has no caller to answer.
    fn activate_entry(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        entry: Entry<'_>,
        call: &CallCtx,
    ) -> Result<Activated, PtyError> {
        // ★Before answering 「it is up」, check 「an activation without an outcome yet」 — do not revert the order★: on a link declaring a connection the
        //   incarnation on the roster may not yet take input ([`LinkWatch`]) and the request opening that interval holds the reservation; answering `Ok`
        //   (running) to a second activation would let it **hold as alive an agent about to die** when the first fails and collects it.
        // ★`Err` is honest★: this request did nothing and has no live session to return (the Fresh branch below uses the same text) — extended here until the
        //   connection stands. ★Narrows the window, does not close it★: a few-command window remains before the reservation in
        //   `spawn_agent_watching_link` (ADR-0082 「Open items」 ③); what closed is the long one-handshake window.
        // ADR-0475: a launch waiting for its runtime adapter answers with its row — read before the reservation, which an opening
        //   one holds, so a wake during the whole pending phase gets the same answer.
        if let Some(row) = self.pending_launches.row(profile.id, &self.profiles) {
            tracing::info!(
                agent = %profile.id,
                "activate_profile: preparing — this request has nothing to do"
            );
            return Ok(Activated::launched_nothing(row));
        }
        match self.reservation_holder(profile.id) {
            Some(ReservationHolder::Launch) => {
                tracing::info!(
                    agent = %profile.id,
                    "activate_profile: another request's activation has not produced its outcome yet — this request has nothing to do"
                );
                return Err(PtyError::SpawnFailed(format!(
                    "another request is already activating agent {}; this one did nothing",
                    profile.id
                )));
            }
            // ADR-0386
            Some(ReservationHolder::WorkingFolder) => return Err(PtyError::WorkingFolderChanging),
            None => {}
        }

        if let Ok(session) = self.get_session(profile.id) {
            tracing::info!(
                agent = %profile.id,
                "activate_profile: already running — reactivation ignored (live agent preserved, ADR-0082)"
            );
            // ★Writes nothing to 「the last failure」★: no activation was attempted — no failure to record, no ground to clear (as the moot branch of `spawn_agent`, ADR-0172).
            // No launch, so no notices and no fingerprint record either.
            return Ok(Activated::launched_nothing(self.agent_info(&session)));
        }

        // ADR-0441: the activation resolves its harness once here, within its launch budget, and hands both down to the spawn
        //   and the resume verdict.
        let harness = self.resolve_for_activation(profile, call)?;
        if mode == SpawnMode::Fresh {
            // ★The record is made inside it — writing here would make two clearing points★ (only the place that saw the outcome knows what happened; as the Resume branch leaving it to `resume_no_fallback`).
            let outcome = self.spawn_fresh_settled(&harness, profile, entry, origin);
            // If moot, return the session someone else launched (is launching); if not on the roster yet, look once more.
            // ★The text when still missing is not "a nonexistent agent"★: the profile exists and **another request is launching it**; `NotFound` would
            //   misidentify the cause to the caller and the LLM.
            // ADR-0172
            let (outcome, launched) = outcome?;
            return match outcome.into_info() {
                Some(info) => Ok(self.deliver_notices(info, launched, delivery)),
                // A moot spawn launched nothing — no notices.
                None => self
                    .agent_info_by_id(profile.id)
                    .map(Activated::launched_nothing)
                    .map_err(|e| match e {
                        PtyError::NotFound(id) => PtyError::SpawnFailed(format!(
                            "another request is already starting agent {id}; this one did nothing"
                        )),
                        other => other,
                    }),
            };
        }

        // A refusal (save · launch block · preparation race · working-folder change · shutdown — [`refused_before_spawn`]) is returned
        //   in its original form — the same answer as the Fresh branch's `?` (ADR-0291 R17 · ADR-0334 · ADR-0475).
        let (outcome, spawned, launched) =
            self.resume_no_fallback(&harness, profile, entry, origin)?;
        match outcome {
            // Success and failure were already recorded inside `resume_no_fallback` (the only place knowing what happened); recording here would make two
            //   clearing points.
            // ★A lookup failure does not flip a success★: success was decided and the record **cleared** at the early-exit window; if the child dies right
            //   after and the reaper collects it, `Err` would contradict "failure while having cleared the record" — fall back to spawn-time info.
            // ★But not returned **as alive**★: the spawn-time snapshot says `Running` (`state_of` → "live", WS `Spawned` carries it, then mail goes to a
            //   corpse). The lookup missing is itself the observation 「collected in between」, so it is lowered to a terminal state, code unknown (`None`).
            // ADR-0172
            // ★`Started` = `Resumed`★ — both 「launched」, differing only in vocabulary (no handle → new conversation opened by `resume_no_fallback`); lowering it
            //   to `Err` would report a normal launch as failure.
            // The success is what the caller is told, so a delivering caller records here even when the lookup
            //   downgraded the status (ADR-0341). `launched` is `None` when the resume was moot.
            RestoreOutcome::Resumed | RestoreOutcome::Started => {
                let info = match self.agent_info_by_id(profile.id) {
                    Ok(info) => info,
                    Err(e) => match spawned {
                        Some(mut info) => {
                            info.status = AgentStatus::Exited { code: None };
                            info
                        }
                        None => return Err(e),
                    },
                };
                Ok(self.deliver_notices(info, launched, delivery))
            }
            RestoreOutcome::Failed { reason } => Err(PtyError::SpawnFailed(reason)),
            // ADR-0475: the launch waits for its runtime adapter — the pending row is what the caller is told.
            RestoreOutcome::Preparing => {
                spawned.map(Activated::launched_nothing).ok_or_else(|| {
                    PtyError::SpawnFailed(format!(
                        "activate_profile: agent {} is preparing but no row was returned",
                        profile.id
                    ))
                })
            }
            // Only resumable profiles enter, so other outcomes are unreachable (defensive Err). ★The defensive branch does not touch state★ — it does not know what happened and an assertive failure could stamp an
            //   agent that just launched (with no epoch guard).
            other => Err(PtyError::SpawnFailed(format!(
                "activate_profile: unexpected outcome {other:?}"
            ))),
        }
    }

    /// ★**The only point** writing 「the last failure」 of an activation that reached a launch (ADR-0172 decision 4 — amended)★, outside a
    /// preparing launch: its failure is written by its settlement, inside the pending section with its reason, and its start without a link
    /// clears the record itself (`manager/preparing.rs` `settle_pending_refusal` · `open_pending`, ADR-0475).
    /// `None` = the activation held → clear. `Some(kind)` = record now.
    ///
    /// ★The clearing condition is 「activation success」, not 「a conversation round trip held」 — do not revert★: a round trip is observed only by the turn-end
    /// signal (structured output only), while failure **classification** comes only from console bytes (structured sessions send diagnostics to stderr);
    /// the halves are mutually exclusive, so a terminal agent's record **would never clear**. That signal also has no epoch gate and a non-blocking contract
    /// (`StatusSink::turn_ended`), so taking the profile lock there was a contract violation.
    /// ★Success is an honest clearing ground★: a `--resume` passing the early-exit window means the conversation **really existed**; if closed without a
    /// word, **the next activation fails again and is recorded again**.
    /// ★Called on the activation thread★, not the output pump. ★`incarnation` is the late-write guard★ (contract: `ProfileRegistry::set_last_failure`): outcomes
    /// that made an incarnation send its epoch; only failures before one are `None`.
    // ADR-0172
    fn note_activation_result(
        &self,
        id: AgentId,
        incarnation: Option<u32>,
        failure: Option<AgentFailureKind>,
    ) {
        self.profiles
            .set_last_failure(id, incarnation, failure, None);
    }

    /// ★The one point writing [`AgentProfile::last_refusal`]★: `rows` = a screen launch's launch-only block rows
    /// (`incarnation` `None` — refused before one), or empty once a launch started a process (`Some(its epoch)` — the
    /// late-write guard of `ProfileRegistry::set_last_refusal`).
    pub(super) fn note_refusal(
        &self,
        id: AgentId,
        incarnation: Option<u32>,
        rows: Vec<BlockReason>,
    ) {
        self.profiles.set_last_refusal(id, incarnation, rows);
    }

    /// The record of branches **settled by one spawn** — launched: clear with that incarnation's epoch; failed: record; **nothing to do: write nothing**.
    ///
    /// ★Only for [`AgentManager::spawn_fresh_settled`]'s **links without a connection axis**★: on a connection-declaring link `Started` returns before the
    /// outcome exists, and clearing then is the evidence destruction ADR-0202 prevents (that branch writes after seeing the decision).
    /// ★moot writing nothing is the definition★ (nothing done → no failure, no ground to clear; same as `activate_profile`'s "already running" branch).
    /// Nor does a refusal [`leaves_no_failure`] holds for.
    /// Resume does not use this — success holds only after the early-exit window, known to `resume_no_fallback`.
    // ADR-0172
    fn note_spawn_result(&self, id: AgentId, result: &Result<SpawnOutcome, PtyError>) {
        match result {
            Ok(SpawnOutcome::Started(info)) => {
                self.note_activation_result(id, Some(info.epoch), None)
            }
            // ADR-0475: a preparing launch has not started — its open records its own outcome.
            Ok(SpawnOutcome::Moot(_)) | Ok(SpawnOutcome::Preparing(_)) => {}
            Err(e) if leaves_no_failure(e) => {}
            // There is no incarnation, so there is no generation to compare (the `None` branch of the `set_last_failure` contract).
            Err(e) => self.note_activation_result(id, None, Some(spawn_error_kind(e))),
        }
    }

    /// Fresh activation — ★does not claim success just because the process launched★.
    ///
    /// ★Why this exists (deleting it brings the hole back)★: `spawn_agent` returns `Started` **when the child launches** and drops the mailbox; on a
    /// connection-declaring link the handshake has not started, so a codex Fresh whose `thread/start` was refused was **seen by nobody** and: ① a peer
    /// holding stdout left the reader without EOF, [`crate::output_core::OutputCore::finish`] and the reaper never ran — **the freeze** (Running, all input refused; ADR-0200's
    /// shape on the resume side); ② `note_spawn_result` read `Started` as success and **cleared 「the last failure」**, destroying the earlier evidence
    /// (the hole ADR-0202 wrote as 「not yet true」). Fresh is the everyday path of new codex agents.
    /// ★「Success」 means the same as Resume (ADR-0201)★: the agent **signaled it is ready to take input** (`thread/start` vs `thread/resume` is a split inside
    /// the link). ★Success **does not clear** 「the last failure」 (ADR-0202)★ — readiness says nothing about what follows and clearing is irreversible.
    /// ★Links without a connection axis change not at all★ — they fall out via the let-else below into the old `note_spawn_result` path (ADR-0201 scope).
    /// ★The failure kind stays [`AgentFailureKind::Other`]★: `resume_failure_kind` speaks **resume** vocabulary, false here (no resume was tried); 「other」 is
    /// retryable so the screen does not block the entry (`failureKinds.ts`). `entry` is handed to the shared body as received.
    /// The second slot = the launch's notices, carried only by a success that started a process — a link that failed
    ///   after the start drops them with its `Err`.
    // ADR-0201
    // ADR-0202
    // ADR-0341
    fn spawn_fresh_settled(
        &self,
        harness: &LaunchHarness,
        profile: &AgentProfile,
        entry: Entry,
        origin: LaunchOrigin,
    ) -> Result<(SpawnOutcome, Option<LaunchNotices>), PtyError> {
        let attempt =
            self.spawn_agent_watching_link(harness, profile, SpawnMode::Fresh, entry, origin);
        let (result, watch, launched) = match attempt {
            Ok((outcome, watch, launched)) => (Ok(outcome), watch, launched),
            Err(e) => (Err(e), None, None),
        };
        // A process started, so the checks a kept refusal holds passed — whatever the verdict below, the ready one too
        //   (where ADR-0202 keeps the last failure).
        if let Ok(SpawnOutcome::Started(info)) = &result {
            self.note_refusal(profile.id, Some(info.epoch), Vec::new());
        }

        // The three with no outcome to wait for fall out here — links without a connection axis · a request that made nothing (moot) · a failure before a process opened; all follow the old record discipline
        // (`note_spawn_result`).
        let (Some(watch), Ok(SpawnOutcome::Started(info))) = (watch.as_ref(), &result) else {
            self.note_spawn_result(profile.id, &result);
            return result.map(|outcome| (outcome, launched));
        };
        self.settle_fresh_link(profile, info, watch, launched)
    }

    /// The link verdict of a Fresh launch that started a process — the success, failure and user-stop arms, each with its record. Also
    ///   the verdict a pending launch's Fresh open waits for (`manager/preparing.rs`), holding the reservation in `watch` as here;
    ///   that open clears a `RuntimeFailed` record after a success (`clear_runtime_failure`).
    // ADR-0202
    // ADR-0475
    pub(super) fn settle_fresh_link(
        &self,
        profile: &AgentProfile,
        info: &AgentInfo,
        watch: &LinkWatch,
        launched: Option<LaunchNotices>,
    ) -> Result<(SpawnOutcome, Option<LaunchNotices>), PtyError> {
        // ★The marker is carried **out of** the outcome★ — cleanup and record below happen as late as the decision, and the incarnation may have been collected and the next launched; a carried value makes
        //   both reach only this incarnation (ADR-0163/0164, match/mismatch only).
        let incarnation = info.epoch;

        match self.link_activation_verdict(
            profile.id,
            incarnation,
            &watch.rx,
            LINK_RESOLUTION_BACKSTOP,
        ) {
            // ★The other side signaled ready = holds★; the record is untouched (ADR-0202).
            // ★★The snapshot is **taken again** — do not return `result` as is★★: its `info` was assembled right after launch with `Running`; now that we waited for the
            //   outcome it is stale by up to the backstop, and a child dying meanwhile would be reported alive (WS `Spawned` carries the status; **mail then goes to a
            //   corpse**). ★A lookup failure only lowers the state★ (observation 「collected in between」), the activation held so no `Err`; code unknown (`None`) — the
            //   same discipline as `activate_profile`'s sibling branch (canonical there).
            EarlyVerdict::Ready { notices } => {
                let launched = Self::with_run_notices(profile.id, launched, notices);
                match self.agent_info_by_id(profile.id) {
                    Ok(fresh) => Ok((SpawnOutcome::Started(fresh), launched)),
                    Err(_) => {
                        let mut gone = info.clone();
                        gone.status = AgentStatus::Exited { code: None };
                        Ok((SpawnOutcome::Started(gone), launched))
                    }
                }
            }
            // ★Cleanup **first**, record later★ — as `resume_no_fallback`: the record takes the profile mutex, and the reversed order **never kills the child** when it is held (the backstop exists for that stall).
            EarlyVerdict::LinkFailed { reason } => {
                self.tear_down_failed_activation(profile.id, incarnation);
                self.note_activation_result(
                    profile.id,
                    Some(incarnation),
                    Some(AgentFailureKind::Other),
                );
                tracing::warn!(
                    agent = %profile.id,
                    epoch = incarnation,
                    %reason,
                    "the new conversation's connection could not be set up → activation failed — a target for LLM escalation"
                );
                Err(PtyError::SpawnFailed(format!(
                    "new conversation connection failed: {reason}"
                )))
            }
            // The process died before the decision finished — already terminal, nothing to clean up (ADR-0082 「kill nothing」: an observed corpse is left).
            // ★What the user interrupted is not an activation failure★ — not recorded (as `resume_no_fallback`).
            EarlyVerdict::Terminal { status, evidence } => {
                if matches!(status, AgentStatus::Killed) {
                    tracing::info!(
                        agent = %profile.id,
                        epoch = incarnation,
                        "the user terminated while the new conversation was being set up — not recorded as an activation failure"
                    );
                } else {
                    self.note_activation_result(
                        profile.id,
                        Some(incarnation),
                        Some(AgentFailureKind::Other),
                    );
                    tracing::warn!(
                        agent = %profile.id,
                        epoch = incarnation,
                        ?status,
                        %evidence,
                        "exited before the new conversation was set up → activation failed — a target for LLM escalation"
                    );
                }
                // ★The tail is **not carried in the error text**★ — up to 4 KiB of console would go out as the command response; the log above carries it and the text keeps the shape of the `resume_no_fallback` sibling.
                Err(PtyError::SpawnFailed(format!(
                    "exited before the new conversation was set up ({status:?})"
                )))
            }
            // ★Unreachable — [`AgentManager::link_activation_verdict`] does not emit these two★. The defensive branch does not touch state (an assertive failure could stamp an agent that just started).
            other => Err(PtyError::SpawnFailed(format!(
                "spawn_fresh_settled: unexpected outcome {other:?}"
            ))),
        }
    }

    // ── Restore ────────────────────────────────────────────────────────────────

    /// **Call from a background thread** (blocks on the stagger and early-exit window waits — no synchronous call from
    /// setup, H-1.8).
    pub fn restore_all(&self) -> Vec<RestoreReport> {
        let targets = self.profiles.restorable();
        tracing::info!(count = targets.len(), "restore_all started");

        let mut reports = Vec::with_capacity(targets.len());
        for profile in targets {
            let outcome = self.restore_one(&profile);
            // After a successful spawn the latest marker from `epoch_for_spawn` is in the roster, so read it; the profile is missing only if spawn failed (outcome Failed; the snapshot value is then report notation only).
            let epoch = self
                .profiles
                .get(profile.id)
                .map(|p| p.epoch)
                .unwrap_or(profile.epoch);
            let report = RestoreReport {
                agent_id: profile.id,
                epoch,
                outcome,
            };
            tracing::info!(agent = %report.agent_id, ?report.outcome, "restore result");
            self.status_sink.restore_result(report.clone());
            reports.push(report);
            std::thread::sleep(RESTORE_STAGGER);
        }
        reports
    }

    /// ★Boot restore is an internal entry (`Entry::Internal`)★ — nobody receives the result to revert, so a pre-launch save `Err` applies to memory + dirty and the
    /// launch continues; not overwriting a newer-edition or unreadable file is guarded by every save's re-decision.
    // ADR-0291 R17 (E1 · E3)
    pub(super) fn restore_one(&self, profile: &AgentProfile) -> RestoreOutcome {
        // ADR-0185: the resume axis — **does not ask who issued** the stored sid (that axis is `assigns_session_id` at spawn). One rule with the other activation entries, held by dispatch.
        // ADR-0441: the profile-level question and the activation share one handle; an unavailable harness fails this restore
        //   with its reason (recorded — ADR-0082: no silent fresh start).
        let harness = match self.resolve_for_activation(profile, &launch_budget()) {
            Ok(harness) => harness,
            Err(e) => {
                return RestoreOutcome::Failed {
                    reason: e.to_string(),
                }
            }
        };
        let resumable = backend::can_resume_profile(harness.harness(), profile);

        if !resumable {
            // ADR-0172: boot restore follows the same discipline — clear if launched, record on the spot if failed.
            // ★The **same verb** as manual activation (ADR-0201/0202)★: a codex profile without a resume handle also lands here, and a refused `thread/start` would
            //   leave the unseen-outcome hole for **every profile** at once; per-entry decisions would let one fall behind.
            let outcome =
                self.spawn_fresh_settled(&harness, profile, Entry::Internal, LaunchOrigin::Other);
            return match outcome {
                // ADR-0475: restored-pending — the launch opens once its runtime adapter is ready; `auto_restore` stays as it is.
                Ok((SpawnOutcome::Preparing(_), _)) => RestoreOutcome::Preparing,
                // moot (already up) folds into the same report ("that entry is up") — the restore report vocabulary has no 「nothing to do」 (adding one is a wire change, separate).
                Ok(_) => RestoreOutcome::Started,
                Err(e) => RestoreOutcome::Failed {
                    reason: e.to_string(),
                },
            };
        }

        // Boot restore answers no caller, so its launch notices are only logged — never recorded (ADR-0341).
        match self.resume_no_fallback(&harness, profile, Entry::Internal, LaunchOrigin::Other) {
            Ok((outcome, _, _)) => outcome,
            // A refusal before launch (the internal entry gets no save `Err`, only a launch block · preparation race · working-folder change · shutdown) is folded into the restore report text.
            Err(refused) => RestoreOutcome::Failed {
                reason: format!("resume spawn failed: {refused}"),
            },
        }
    }

    /// ★Shared discipline for resume only (ADR-0082 — boot restore and manual activation, fresh-fallback abolished)★. Premise: this profile was already decided
    /// resumable (claude + sid) — an explicit resume request without a handle is left to a new conversation at the head for stored-handle backends (ADR-0226).
    ///
    /// On a spawn failure, or within EARLY_EXIT_WINDOW an **abnormal exit or a diagnostic stream saying it failed** (claude: "No conversation found ..." to
    /// stderr), it goes straight to a terminal point (corpse) **without creating a new conversation**, leaving the reason in the log for the LLM.
    /// ★The terminal point is not `AgentStatus::Failed`★: state splits only by `TerminalReason` (`OutputCore::finish`); a terminal-mode resume child dies by itself →
    /// `Exited{code}` (usually ≠0), a chat resume whose link failed is torn down (`LinkFailed`) → usually `Killed`. `RestoreOutcome::Failed` is
    /// **a different axis** (the activation result). ★Not "dying immediately"★ (measured): claude runs its exit hook a few more seconds, so
    /// the decision rests on evidence too (`EarlyVerdict::Diagnosed`).
    /// ★Otherwise nothing is killed, and nothing is respawned★: the child's pump does EOF→finish, the reaper collects it and lowers `auto_restore=false`, leaving the corpse in its
    /// observed terminal state (the profile is not deleted: exit≠0/unknown is no deletion target). The old `fallback_fresh` (remove_session · marker reissue ·
    /// respawn) is gone — decided: kill nothing, create nothing new. `restore_one` and `activate_profile` reuse it **identically**.
    /// The return's second field = the incarnation this attempt **produced** (if any), so `activate_profile` does not flip a success when
    /// the lookup fails after it.
    /// The third slot = the launch's notices — `Some` only with `Resumed` / `Started` from a call that started a
    /// process; a moot request (reported as `Resumed` or `Started`) and every `Failed` carry `None`. Do not key the
    /// notice record on the `RestoreOutcome` variant.
    /// `entry` is handed to the shared body as received.
    /// ★`Err` = refused before launch, not launched — a save `Err` (only the caller entry) · a launch block · a preparation race · a
    ///   working-folder change holding the reservation · a shutdown that began first (= [`refused_before_spawn`])★ — do not fold into a `RestoreOutcome::Failed`
    ///   text: `activate_profile` could then not return that variant and the bus could not tell a save refusal · block from other failures.
    ///   Record and log stay as when folded; what [`leaves_no_failure`] holds for records nothing.
    // ADR-0082
    // ADR-0172
    // ADR-0291 R17
    // ADR-0334
    // ADR-0341
    fn resume_no_fallback(
        &self,
        harness: &LaunchHarness,
        profile: &AgentProfile,
        entry: Entry,
        origin: LaunchOrigin,
    ) -> Result<(RestoreOutcome, Option<AgentInfo>, Option<LaunchNotices>), PtyError> {
        // ★A resume request without a handle **opens a new conversation** — consequence of D1 (「a stored id exists ⟺ there is a conversation to resume · no id → Fresh」)★. What reaches it is WS
        //   `SpawnProfile`'s explicit `resume: true` (it stays Resume even without a stored session). ★Handed entirely to the Fresh path, not launched as Resume with a changed report★: a stored-handle
        //   backend silently drops the resume flag without a handle, so Resume would report an unknown-id new conversation as 「resumed」; the outcome is `Started`, not `Resumed`.
        //   ★No clash with 「no new conversation」 (ADR-0082)★ — that guards requests **with a conversation to resume**; this is normal creation. This is the front door filtering the common case; the race where the
        //   field empties before spawn's handle read is refused by spawn before launching (same predicate). Backends not resuming with the stored handle (shell) are not caught and take the old way.
        // ADR-0226
        let opens_a_new_conversation =
            backend::can_resume_stored_session(harness.harness(), &profile.command)
                && self
                    .profiles
                    .get(profile.id)
                    .and_then(|p| p.backend_session_id)
                    .is_none();
        if opens_a_new_conversation {
            // It is info because it is a normal lifecycle — the set outcome of a request with no conversation to resume (D1).
            tracing::info!(
                agent = %profile.id,
                "resume requested but there is no stored handle — opening a new conversation (the outcome is reported as `Started`, not `Resumed`)"
            );
            // The record is made inside the new-conversation path — writing here again would make two clearing points.
            return match self.spawn_fresh_settled(harness, profile, entry, origin) {
                // ADR-0475: a launch waiting for its runtime adapter reports that, not a start.
                Ok((SpawnOutcome::Preparing(info), _)) => {
                    Ok((RestoreOutcome::Preparing, Some(info), None))
                }
                Ok((outcome, launched)) => {
                    Ok((RestoreOutcome::Started, outcome.into_info(), launched))
                }
                Err(e) if refused_before_spawn(&e) => Err(e),
                Err(e) => Ok((
                    RestoreOutcome::Failed {
                        reason: format!("new conversation spawn failed: {e}"),
                    },
                    None,
                    None,
                )),
            };
        }

        let attempt =
            self.spawn_agent_watching_link(harness, profile, SpawnMode::Resume, entry, origin);
        let (outcome, watch, launched) = match attempt {
            // Everything the rule holds for is `refused_before_spawn`, so the caller gets it as `Err`, as below.
            Err(e) if leaves_no_failure(&e) => return Err(e),
            Err(e) => {
                // ADR-0172: failure is recorded where attempted — the screen/API-side real thing of ADR-0082's "leave the cause for the control LLM to read" (logs are read only by people).
                self.note_activation_result(profile.id, None, Some(spawn_error_kind(&e)));
                // ★A refusal before launch does not emit the warning below★ — it stopped before opening a process (no corpse), and the caller-error surface (bus · WS) leaves a line; emitting here makes two for one request.
                // ADR-0291 R17
                if refused_before_spawn(&e) {
                    return Err(e);
                }
                let reason = format!("resume spawn failed: {e}");
                tracing::warn!(
                    agent = %profile.id,
                    %reason,
                    "ADR-0082: resume failed → terminal point (corpse), no fresh-fallback"
                );
                return Ok((RestoreOutcome::Failed { reason }, None, None));
            }
            Ok(pair) => pair,
        };
        let spawned = match outcome {
            // ★Nothing to do — no early-exit window to watch★: a session someone else launched (is launching) was not observed, so neither record nor clear
            //   (as `note_spawn_result`). Reported as 「it is up」 — the restore vocabulary has no 「nothing to do」.
            // ADR-0172
            SpawnOutcome::Moot(info) => {
                tracing::info!(
                    agent = %profile.id,
                    "resume: already up or launching — this request has nothing to do (moot)"
                );
                return Ok((RestoreOutcome::Resumed, info, None));
            }
            SpawnOutcome::Started(info) => info,
            // ADR-0475: no process yet — the pending launch's open runs this verdict when it publishes (`manager/preparing.rs`).
            SpawnOutcome::Preparing(info) => {
                return Ok((RestoreOutcome::Preparing, Some(info), None));
            }
        };
        Ok(self.resume_verdict(harness, profile, spawned, watch.as_ref(), launched))
    }

    /// The early verdict of a resume that started a process — split by the link's axis — and its record. Also the verdict a pending
    ///   launch's resume open waits for (`manager/preparing.rs`), holding the reservation in `watch` as here; that open clears a
    ///   `RuntimeFailed` record after `Resumed` (`clear_runtime_failure`).
    // ADR-0172
    // ADR-0475
    pub(super) fn resume_verdict(
        &self,
        harness: &LaunchHarness,
        profile: &AgentProfile,
        spawned: AgentInfo,
        watch: Option<&LinkWatch>,
        launched: Option<LaunchNotices>,
    ) -> (RestoreOutcome, Option<AgentInfo>, Option<LaunchNotices>) {
        // As in `spawn_fresh_settled`: a process started, so the kept refusal no longer holds — before every verdict (also the
        //   one a pending launch's resume open waits for here).
        self.note_refusal(profile.id, Some(spawned.epoch), Vec::new());
        // ★fable M-1★: a successful claude resume is a TUI and does not exit within the window, so entering terminal in it is a resume failure whatever the code
        //   (a code==0 early exit judged Resumed would report an empty screen as "restore succeeded").
        // ★`spawned.epoch` is carried **out of** the window (late-write guard)★: the writes below happen up to EARLY_EXIT_WINDOW later with the reservation
        //   released; if another connection activated the profile meanwhile the epoch rose, so sending this value keeps the old observation from overwriting
        //   the new incarnation (`set_last_failure` contract).
        // ADR-0172
        // ★The decision path splits **by the link's axis**★: with a delivery channel it waits for the outcome, without one the old window decision (why not one
        //   loop: `link_activation_verdict`).
        let verdict = match watch {
            Some(w) => self.link_activation_verdict(
                profile.id,
                spawned.epoch,
                &w.rx,
                LINK_RESOLUTION_BACKSTOP,
            ),
            None => self.early_activation_verdict(
                profile.id,
                harness.harness(),
                &harness.call,
                self.early_exit_window,
                LINK_RESOLUTION_BACKSTOP,
            ),
        };
        match verdict {
            EarlyVerdict::Terminal { status, evidence } => {
                let reason = format!("resume exited early ({status:?})");
                // ★What the user interrupted is not an activation failure — not recorded★: a kill within the window (tree termination · WS `Kill` frame · daemon shutdown)
                //   is an explicit intervention; recording 「exited right after resuming」 would make an entry the user just turned off look broken. The result is still
                //   Failed (not up) and not cleared (no ground for success). Today the only kill surface is the WS frame — `agent.kill` does not exist (kill is
                //   intentionally absent from `agent.*`: `types::CLI_AGENT_VERBS` · ADR-0122 unresolved).
                // ADR-0172
                if matches!(status, AgentStatus::Killed) {
                    tracing::info!(
                        agent = %profile.id,
                        %reason,
                        "user exit within the resume window — not recorded as an activation failure"
                    );
                } else {
                    // If the kind cannot be recognized from the evidence, the contextual default — 「early exit right after resume」 (retryable).
                    let kind =
                        backend::resume_failure_kind(harness.harness(), &evidence, &harness.call)
                            .unwrap_or(AgentFailureKind::EarlyExitAfterResume);
                    self.note_activation_result(profile.id, Some(spawned.epoch), Some(kind));
                    tracing::warn!(
                        agent = %profile.id,
                        %reason,
                        ?kind,
                        "ADR-0082: resume early exit → terminal point (corpse), no fresh-fallback — a target for LLM escalation"
                    );
                }
                (RestoreOutcome::Failed { reason }, Some(spawned), None)
            }
            // ★Still alive but folded into failure — **nothing is killed**★: claude runs its exit hook a few more seconds after the diagnostic (+2.2s / +6.4s);
            //   waiting for the corpse would pass the window and decide success, so it settles here. Observation only — the child does EOF→finish and the reaper
            //   collects it (ADR-0082 "kill nothing"). ★「running + last failure」 for a few seconds is not a bug★: the axes are separate and the tree draws
            //   「running wins」 (ADR-0173).
            // ADR-0172
            EarlyVerdict::Diagnosed(kind) => {
                let reason = format!("resume failure diagnosed ({kind:?})");
                self.note_activation_result(profile.id, Some(spawned.epoch), Some(kind));
                tracing::warn!(
                    agent = %profile.id,
                    %reason,
                    ?kind,
                    "ADR-0172: the diagnostic stream settled the resume failure — not waiting for the exit"
                );
                (RestoreOutcome::Failed { reason }, Some(spawned), None)
            }
            // ★The process is alive but **unusable** — alive is not counted as success★. Without this branch (ADR-0082's feared outcome) a refused resume left the
            //   child fine, the window saw only `Running`, fell to `Alive`, **reported success and cleared the last failure**.
            // ★The evidence is `reason` alone★ — no corpse, console and diagnostic tails empty; passed as is as the classification input (backend knowledge — ADR-0004).
            // ★★Disposition **differs** from `Diagnosed` — this branch collects★★: the link only releases its stdin (ADR-0199's line) and if the peer keeps stdout the chain
            //   never runs, so `tear_down_failed_activation` below collects it with the existing 2 verbs (its doc: why the manager). It does not conflict with
            //   ADR-0082 「kill nothing」 (an observed corpse vs an incarnation whose terminal point never stood).
            EarlyVerdict::LinkFailed { reason } => {
                let kind = backend::resume_failure_kind(harness.harness(), &reason, &harness.call)
                    .unwrap_or(AgentFailureKind::EarlyExitAfterResume);
                let reason = format!("resume connection failed: {reason}");
                // ★★Cleanup **first** — before the record★★: the record takes the profile mutex, which the session id record path may hold **across a disk write**; reversed,
                //   that stall would become 「never kills the child」 — the backstop exists for exactly that stall. (The old reason 「kill first sets `Killed`, indistinguishable
                //   from a user exit」 was wrong: that discipline lives in `early_activation_verdict`, already decided and returned.)
                self.tear_down_failed_activation(profile.id, spawned.epoch);
                self.note_activation_result(profile.id, Some(spawned.epoch), Some(kind));
                tracing::warn!(
                    agent = %profile.id,
                    %reason,
                    ?kind,
                    "ADR-0082: the link could not set up the connection → activation failed, no fresh-fallback — a target for LLM escalation"
                );
                (RestoreOutcome::Failed { reason }, Some(spawned), None)
            }
            // ★The other side **signaled ready** = holds★ — positive evidence, so this branch arrives **sooner** than `Alive` on **stronger grounds**.
            // ★★But 「the last failure」 is **not cleared**★★: this success is optimistic — it observes only that the agent can take input; what follows (turn errors ·
            //   connection drops) is **a different event on a different path**, and a success report erasing the failure evidence was half the original defect.
            // ★Nothing is cleared automatically★: the record answers 「how the last activation ended」; only **the next failure overwriting it**
            //   (`set_last_failure(Some(..))`) or **the profile disappearing** invalidates it. ★Cost★: a stale failure may sit next to a live agent — drawn with
            //   「running wins」 (ADR-0173); the opposite error (evidence loss) is irreversible. The one exception, a pending launch's
            //   open clearing `RuntimeFailed` after this, is the caller's (`manager/preparing.rs` `clear_runtime_failure`).
            // ★claude does not come here★ (no connection axis → `Alive` below); do not widen the clearing rule to it.
            EarlyVerdict::Ready { notices } => {
                // A request without a handle already fell out to a new conversation at the head above, so what comes here is only resumes.
                let launched = Self::with_run_notices(profile.id, launched, notices);
                (RestoreOutcome::Resumed, Some(spawned), launched)
            }
            EarlyVerdict::Alive => {
                // ★Passed the early-exit window with silent diagnostics = the conversation to resume really existed★ — the ground of 「clearing」 (`note_activation_result`).
                // ★Only **links without a connection axis** reach here★ (shell · terminal mode); connection-declaring links split at `Ready`/`LinkFailed` above.
                self.note_activation_result(profile.id, Some(spawned.epoch), None);
                (RestoreOutcome::Resumed, Some(spawned), launched)
            }
        }
    }

    /// Ends a session whose activation is **settled as failed** — meaningful only while the process is still alive.
    ///
    /// ★Why the manager★: a refused resume makes the link release only its stdin and wait for the peer to end; if the peer keeps stdout, the reader never sees EOF,
    /// `OutputCore::finish` and the reaper never run, and the child, Job and threads stay for the daemon's lifetime. The owner is **the kill handler** (ADR-0001's
    /// 2 verbs), not the link — do not bring back the link writer's direct kill (crosses ADR-0199's line). This is an existing teardown, not a new verb.
    /// ★Not `kill_agent` as is★: it sets `TerminationIntent::UserKill`, but this is not the user turning it off; that marker is frozen into `ReapMsg`, so a false
    /// one falsifies the exit classification.
    /// ★No conflict with ADR-0082 「kill nothing」★: that guards an **observed terminal point (corpse)**; here the terminal point **never stood**, and killing
    /// **creates the exit transition** rather than erasing evidence (the caller records the failure reason right **after** this call). So not called for `Terminal` ·
    /// `Diagnosed` (child already dead / claude in its exit hook).
    fn tear_down_failed_activation(&self, id: AgentId, incarnation: u32) {
        let Ok(session) = self.get_session(id) else {
            return;
        };
        // ★★A differing marker is **not touched**★★: this cleanup arrives as late as the decision and the incarnation may have been collected and **the next one launched**;
        //   killing by id alone would kill **the healthy successor** and `revoke` would erase its token. ★Match/mismatch only★ (ADR-0163/0164).
        if session.epoch != incarnation {
            tracing::info!(
                agent = %id,
                expected = incarnation,
                live = session.epoch,
                "skipping cleanup of the failed activation — another incarnation stood in between (not killing a live session)"
            );
            return;
        }
        // The retreat notice is the first step (reason: `kill_agent`). ★It must come **after** the marker comparison★ — before it, the live successor's link would receive an irreversible retreat marker.
        session.begin_retire();
        // Launch materials are not reclaimed here — the reaper reclaims them after the child ends (the same line as `kill_agent`).
        // TRD S25 §5-2 4 (c2) ④
        self.control.revoke(id, session.epoch);
        let _ = session.enter_exiting();
        session.kill(Duration::from_secs(5));
    }
}
