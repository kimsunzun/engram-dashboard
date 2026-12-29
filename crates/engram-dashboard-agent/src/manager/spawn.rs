//! Opening an agent's process: the reservation, the one launch body every entry shares and the publication of its session. A launch
//!   that opened is not yet an activation that held: `activation_verdict.rs` reads whether it did, and `activation.rs` — for a pending
//!   launch also `preparing.rs` — records it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::acp_launch::{AcpGate, AcpSinks};
use super::activation::LaunchHarness;
use super::activation_verdict::{link_verdict_sink, LinkVerdict};
use super::launch_notices::LaunchNotices;
use super::session_handle::{
    continues_conversation, first_turn_sink_recording_hash, fresh_spawn_release_session_id,
    resume_handle_for, session_id_sink, session_id_to_hand_over,
};
use super::{launch_budget, prelaunch, preparing, AgentManager, DEFAULT_COLS, DEFAULT_ROWS};
use crate::backend::{self, AgentHarness, CallCtx, TransportShape};
use crate::launch::{LaunchKitGuard, LaunchLease};
use crate::output_core::{DoorSignal, OutputCore, QueuedWiring, TurnWiring};
use crate::profile::{AgentProfile, NewAgentPreset, ProfileRegistry, SpawnMode, StoreError};
use crate::queued_input::QueuedInputs;
use crate::reaper::ReaperCmd;
use crate::runtime::store::AdapterLaunch;
use crate::session::AgentSession;
use crate::session_id_latch::SessionIdLatch;
use crate::types::{
    AgentId, AgentInfo, CommandSpec, ControlChannel, PtyError, ReapMsg, TerminalReason,
    TerminationIntent,
};

#[cfg(test)]
mod tests;

/// The outcome of one spawn request. ★The caller **must be able to tell** "launched" from "there was nothing to do"★, so registration,
/// epoch and recording cleanup is not done on a session it did not create.
///
/// ★A duplicate request is an outcome, not an error — do not revert★: if that entry is already up or launching the request is **moot**. As
/// an `Err` every consumer had to know "this error is not a real failure" and one was missed each time; the frontend's in-flight guard is the
/// same shape. ★moot changes nothing★ — no failure to record, no ground to clear (`AgentManager::note_spawn_result`).
// ADR-0172
#[derive(Debug, Clone)]
pub enum SpawnOutcome {
    /// This call launched an incarnation.
    Started(AgentInfo),
    /// **This request had nothing to do** — the entry was already up or launching. `Some` = the live session seen at that moment, or its
    /// preparing row ([`crate::types::AgentStatus::Preparing`]) · `None` = the winner had not yet put it on the roster. Either way **this call created
    /// nothing**.
    Moot(Option<AgentInfo>),
    /// This call entered the agent's launch in the preparing phase — its runtime adapter is not usable yet, so no process was started;
    ///   the info is the pending row (`manager/preparing.rs`). Not a start: no failure to record, no ground to clear.
    // ADR-0475
    Preparing(AgentInfo),
}

impl SpawnOutcome {
    /// Whether this call actually launched — the decision of the **eligibility** to do cleanup.
    pub fn started(&self) -> bool {
        matches!(self, SpawnOutcome::Started(_))
    }

    /// "That agent now" information regardless of the outcome. Moot is a session someone else launched, so it can be `None`.
    pub fn into_info(self) -> Option<AgentInfo> {
        match self {
            SpawnOutcome::Started(info) | SpawnOutcome::Preparing(info) => Some(info),
            SpawnOutcome::Moot(info) => info,
        }
    }

    /// Only the incarnation **this call launched**. `None` if moot or preparing — for callers that want to do cleanup only on "what I made".
    pub fn into_started(self) -> Option<AgentInfo> {
        match self {
            SpawnOutcome::Started(info) => Some(info),
            SpawnOutcome::Moot(_) | SpawnOutcome::Preparing(_) => None,
        }
    }
}

/// The set a caller waiting for the connection outcome holds — **the mailbox and the spawn reservation are one body**.
///
/// ★Binding the two fields is the point★: on a link declaring a connection there is a one-handshake gap between 「on the roster」 and 「input
/// can be sent」; a second activation looking only at the roster would answer 「it is up」 and then the first request's failure would collect
/// that incarnation under it. Holding the reservation until the outcome makes the answer 「already launching」.
/// ★Dropping this value releases the reservation at once★ ([`AgentManager::spawn_agent`] does, as it does not wait). ★Links without a
/// connection axis never get it★ (`Option` is `None`).
pub(super) struct LinkWatch {
    pub(super) rx: Receiver<LinkVerdict>,
    /// Not released until the outcome happens — not reading it is normal (a lifetime is all this field is).
    _reservation: SpawnReservation,
}

/// The profile vanished during spawn (or its delete is saving) — **the spawn is aborted**. `at` = the stage noticed, which tells the
/// places apart in logs: the registration · the entry of a preparing launch · the steps of the launch body · its publication. ★All share
/// one disposition★ — a swallowed `None` would launch with a deleted profile or silently turn a resume into a new conversation.
pub(super) fn profile_vanished_mid_spawn(id: AgentId, at: &str) -> PtyError {
    PtyError::SpawnFailed(format!(
        "profile {id} vanished mid-spawn at [{at}] (concurrent delete) — spawn aborted"
    ))
}

/// Which registry change entry to change through — decided by the caller; the verbs below only forward to that entry's registry verb, and
/// `Internal` emits no `Err` (a save failure still commits + dirty).
/// ★The launch path carries this one value to the shared function — no per-entry launch copies★: boot restore and manual wake-up using the
/// same verb closes 「the decision splits per entry and one falls behind」 (ADR-0082 · ADR-0201 · ADR-0202).
// ADR-0291 R17 (E3)
#[derive(Clone, Copy)]
pub(super) enum Entry<'g> {
    /// A change with a caller (bus · WS · launches those two called) — if the save is `Err`, memory is left as is and it errors.
    /// A wake of an agent on the roster: it never registers one.
    Caller,
    /// [`AgentManager::spawn_agent`]: a change with a caller whose profile may be made on the spot — an absent id is registered.
    AdHoc,
    /// A change without a caller (boot restore) — applied to memory + dirty on any save `Err`. There is no request to revert, and
    /// it keeps one momentary lock from blocking restore. Never registers an agent, as `Caller`.
    Internal,
    /// A new agent's create ([`AgentManager::create_and_activate`]) — a change with a caller whose registration inserts only
    /// while the guard, asked inside the registry lock with the registry's "Preset attached to new agents", answers `true`.
    // ADR-0400 decision 18
    // ADR-0490
    Create(&'g dyn Fn(&NewAgentPreset) -> bool),
}

impl Entry<'_> {
    pub(super) fn update_preserving_hierarchy(
        self,
        profiles: &ProfileRegistry,
        profile: AgentProfile,
    ) -> Result<bool, StoreError> {
        match self {
            Entry::Caller | Entry::AdHoc | Entry::Create(_) => {
                profiles.try_update_preserving_hierarchy(profile)
            }
            Entry::Internal => Ok(profiles.update_preserving_hierarchy(profile)),
        }
    }

    /// Whether this entry registers an id that is not on the roster — for a wake, absent means deleted.
    pub(super) fn registers_new(self) -> bool {
        match self {
            Entry::AdHoc | Entry::Create(_) => true,
            Entry::Caller | Entry::Internal => false,
        }
    }

    /// `Ok(false)` = nothing inserted: a create's guard answered `false`, or a wake ([`Entry::registers_new`]).
    pub(super) fn upsert_preserving_hierarchy(
        self,
        profiles: &ProfileRegistry,
        profile: AgentProfile,
    ) -> Result<bool, StoreError> {
        match self {
            Entry::AdHoc => profiles
                .try_upsert_preserving_hierarchy(profile)
                .map(|()| true),
            Entry::Caller | Entry::Internal => Ok(false),
            // Only an id not in the roster is registered here, so the snapshot is inserted as is.
            Entry::Create(still) => profiles.try_upsert_where(profile, still),
        }
    }

    fn release_session_id(
        self,
        profiles: &ProfileRegistry,
        id: AgentId,
    ) -> Result<Option<bool>, StoreError> {
        match self {
            Entry::Caller | Entry::AdHoc | Entry::Create(_) => profiles.try_release_session_id(id),
            Entry::Internal => Ok(profiles.release_session_id(id)),
        }
    }

    /// For a launch whose roster change comes later, when no caller is left to refuse it: `Err` = the store does not take a save now.
    pub(super) fn require_a_save(self, profiles: &ProfileRegistry) -> Result<(), StoreError> {
        match self {
            Entry::Caller | Entry::AdHoc | Entry::Create(_) => profiles.try_save(),
            Entry::Internal => Ok(()),
        }
    }
}

/// The incarnation facts spawn carries into the session — a **required** argument of [`AgentManager::spawn_session`].
/// ★Never `Option`, no default★: a latch not carried into the session counts no submission, so no incarnation persists its session id and
/// **every resume silently disappears**; a wiring structure test measures the carrying. `continues_conversation` = this spawn carried a
/// resume handle (not that the resume succeeded).
/// `launch_lease` = this incarnation's launch-material reclaim lease — carried on the session and reclaimed by the reaper (TRD S25 §5-2 4 (c2) ②).
/// `handshake_hold` = the link holds a handshake until ready (an ACP link): the turn table shows the publication in a turn, so mail
///   waits for the ready fold.
// ADR-0226
// ADR-0475 decision 12
struct SpawnIncarnation {
    continues_conversation: bool,
    latch: Arc<SessionIdLatch>,
    launch_lease: LaunchLease,
    handshake_hold: bool,
}

/// The RAII guard taking the AgentId reservation during spawn and releasing it on drop (ADR-0086 FIX 6), so no early return of `spawn_agent`
/// leaks it. `reserve` answers `Err(holder)` for an already-reserved id. `agent.setWorkspace` takes the same guard as a
/// working-folder holder ([`ReservationHolder::WorkingFolder`]), from its re-check to its registry write.
///
/// ★Two other safeties rest on this guard's **lifetime** — shortening it opens both together★: on a link declaring a connection, [`LinkWatch`]
/// holds it **until the connection outcome**, so no new incarnation can stand with the same id. Hence ① the mailbox's incarnation-marker
/// comparison never fires (the `as_verdict` mismatch branch of [`AgentManager::link_activation_verdict`] is dead in production) and
/// ② the supervisor may pick the session by id alone (`get_session(id)` without a marker comparison). A change narrowing this lifetime
/// **must re-examine both**; the dependency is written here, at the definition.
pub(super) struct SpawnReservation {
    spawning: Reservations,
    id: AgentId,
}

/// What a launch body is handed once its reservation is held ([`AgentManager::open_reserved`]) — the two steps the ordinary path and a
///   pending launch's open do differently.
// ADR-0475
pub(super) struct HeldLaunch {
    pub(super) reservation: SpawnReservation,
    /// `Some` = a pending launch's open: its entry's tag drawn at the entry (reused, not drawn again) and this opening's ticket;
    ///   `None` = an ordinary launch, which draws its tag (`ProfileRegistry::epoch_for_spawn`).
    pub(super) pending: Option<preparing::PendingOpen>,
    /// The usable runtime adapter the launch needs; `None` = it needs none.
    pub(super) adapter: Option<AdapterLaunch>,
}

/// A pending launch's open as its publication sees it: the opening, and whether a Fresh open retires the stored session id once
///   it is published.
#[derive(Clone, Copy)]
struct PendingPublication {
    open: preparing::PendingOpen,
    retire_handle: bool,
}

/// Why a launch body ended without a session.
// ADR-0475
pub(super) enum OpenFailure {
    Failed(PtyError),
    /// An earlier event withheld the publication — a pending launch's entry was settled in that section.
    Withheld(preparing::Withheld),
}

impl From<PtyError> for OpenFailure {
    fn from(error: PtyError) -> Self {
        OpenFailure::Failed(error)
    }
}

impl OpenFailure {
    /// The error an ordinary launch answers.
    fn into_error(self, id: AgentId) -> PtyError {
        match self {
            OpenFailure::Failed(error) => error,
            OpenFailure::Withheld(preparing::Withheld::Shutdown) => PtyError::ShuttingDown(id),
            // An ordinary launch has no pending entry a stop or another opening could take, so this is a delete, saving or saved.
            OpenFailure::Withheld(_) => profile_vanished_mid_spawn(id, "publication"),
        }
    }
}

/// The reservation table — each reserved id with who holds it.
pub(super) type Reservations = Arc<Mutex<HashMap<AgentId, ReservationHolder>>>;

/// Who holds an agent's reservation. A launch that loses it to a working-folder change answers
/// [`PtyError::WorkingFolderChanging`]; one that loses it to another launch keeps the double-start answers.
// ADR-0386
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReservationHolder {
    Launch,
    /// `agent.setWorkspace` — taken after its pre-check and held through its re-check and registry write, never across a
    /// launch.
    WorkingFolder,
}

impl SpawnReservation {
    /// `Err` = already reserved, with who holds it.
    pub(super) fn reserve(
        spawning: Reservations,
        id: AgentId,
        holder: ReservationHolder,
    ) -> Result<Self, ReservationHolder> {
        {
            let mut table = spawning.lock().expect("spawning table poisoned");
            if let Some(&held) = table.get(&id) {
                return Err(held);
            }
            table.insert(id, holder);
        }
        Ok(Self { spawning, id })
    }
}

impl Drop for SpawnReservation {
    fn drop(&mut self) {
        let _ = self
            .spawning
            .lock()
            .expect("spawning table poisoned")
            .remove(&self.id);
    }
}

/// The RAII guard for a failure after provision succeeds and **before** session registration (exe/PTY error · `?`): the issued token + config
/// file would leak forever (no session, so the reaper never revokes) (ADR-0086 FIX 3). Armed only when provision returned a real endpoint,
/// disarmed by `disarm()` once the session is registered; on drop while armed it calls revoke. ★No lock held (ADR-0006)★: it drops only
/// where the sessions/status locks are not held.
struct ProvisionGuard {
    control: Arc<dyn ControlChannel>,
    id: AgentId,
    epoch: u32,
    /// The revoke of a session registered after disarm is the job of kill_agent/reaper (prevents double revoke).
    armed: bool,
}

impl ProvisionGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ProvisionGuard {
    fn drop(&mut self) {
        if self.armed {
            tracing::warn!(
                agent = %self.id,
                epoch = self.epoch,
                "ADR-0086: spawn failed (before session registration) — reclaiming (revoking) the issued control channel token/config"
            );
            self.control.revoke(self.id, self.epoch);
        }
    }
}

impl AgentManager {
    // ── spawn ──────────────────────────────────────────────────────────────

    /// ★The two branches' 「nothing to do」 is `Ok(Moot)` — do not revert to `Err`★: an entry already up (double-spawn guard below) or already
    /// launching (reservation lost to another launch) is moot, not a failure (see `SpawnOutcome`). A reservation held by a working-folder
    /// change is [`PtyError::WorkingFolderChanging`] — nothing was started, and the caller starts it again after that change.
    // ADR-0172
    // ADR-0386
    /// ★A thin delegation that drops the delivery channel★ — callers waiting for the connection outcome use
    /// [`AgentManager::spawn_agent_watching_link`]. Here the link's delivery silently fails (by design) and nobody waits.
    /// ★So **the connection failure of an incarnation launched with this verb has no owner**★; the activation entries
    /// ([`AgentManager::activate_profile`] · [`AgentManager::restore_one`]) use the [`LinkWatch`] branch for Fresh and Resume.
    /// ★Its production consumers today: none outside the smoke binaries★ — both create-and-start entrances (WS
    ///   `SpawnByCwd`, bus `agent.spawn {cwd}`) go through [`AgentManager::create_and_activate`], which waits for the
    ///   link verdict, and WS `Spawn` goes through `activate_profile` (its call site pins "one activation entrance").
    /// ★The entry with a caller★ — a save `Err` of the roster registration or session id clearing does not launch ([`PtyError::Store`]; partial
    /// success = [`AgentManager::spawn_agent_watching_link`]).
    /// A launch-material block = [`PtyError::LaunchBlocked`] · the launch inputs changed both times during the check, the passed copy's
    ///   command · env differ from the roster, or the checked source changed before material preparation = [`PtyError::LaunchRaced`] —
    ///   neither launched. An id not in the roster is checked before insertion and not inserted when blocked · a block or race at the
    ///   re-check after insertion leaves the insert. A material preparation failing for any other reason = `SpawnFailed`.
    pub fn spawn_agent(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
    ) -> Result<SpawnOutcome, PtyError> {
        let harness = self.resolve_harness(profile, &launch_budget())?;
        self.spawn_agent_watching_link(&harness, profile, mode, Entry::AdHoc)
            .map(|(o, _, _)| o)
    }

    /// The shared spawn body — the entries (`spawn_agent` · `activate_profile_reporting` · `restore_one`) reach it
    /// directly or through the two verbs.
    ///
    /// `entry` = the caller. Of the three roster changes before opening the process, ① registration (insert after the check if absent →
    /// launch preprocessing → merge if the id existed) and ③ Fresh's session id clearing use that entry; ② the incarnation marker is
    /// memory-only; the post-launch `auto_restore` raise (`spawn_session`) is always internal. Launch preprocessing does not write the roster.
    /// ★Partial success is not reverted (every entry but `Entry::Internal`, which gets no save `Err`)★: each change has its own save. If ③'s save is `Err` after ① saved, ① remains
    /// (on the roster · not launched, same shape as a process open failure), ②'s new marker stays in memory (no incarnation holds it) and the
    /// field keeps the old handle. If ① fails, ② · ③ are not reached. A block or race at preprocessing after insertion also leaves the
    /// insert (the same shape).
    /// The third slot = this launch's notices — `Some` exactly when this call started a process (`Started`), `None` on
    ///   a moot request. It records nothing; a caller-facing entry decides that ([`super::NoticeDelivery`]).
    /// An ACP launch whose runtime adapter is still being prepared starts nothing: it becomes a pending row and answers
    ///   [`SpawnOutcome::Preparing`] (`manager/preparing.rs`); the open later runs [`AgentManager::open_reserved`] with the
    ///   entry's tag.
    // ADR-0291 R17 (E3 · D8)
    // ADR-0319
    // ADR-0341
    pub(super) fn spawn_agent_watching_link(
        &self,
        harness: &LaunchHarness,
        profile: &AgentProfile,
        mode: SpawnMode,
        entry: Entry,
    ) -> Result<(SpawnOutcome, Option<LinkWatch>, Option<LaunchNotices>), PtyError> {
        // ADR-0441: `harness` is the one the activation entry resolved — every harness call of this launch goes to it, within
        //   that activation's launch budget.
        let call = harness.call;
        let harness = harness.harness();
        // ★The reservation is taken **before the roster lookup** — do not revert the order★: on a link declaring a connection it lives **until the
        //   connection outcome** ([`LinkWatch`]), while the session is on the roster but **not yet known to take input**. Looking up first would let a
        //   second request answer `Moot(Some(..))` 「it is up」, and when the first then fails and collects it the second caller **holds as alive an
        //   agent about to die**. Reservation first answers `Moot(None)` (「already launching」). ★On links without a connection axis the order changes
        //   nothing★ (the reservation ends with this function).
        // ADR-0475: taken in one pending-lock section with the look at the agent's pending entry, which also ends an earlier
        //   stop's answer for the agent ([`AgentManager::reserve_ordinary_launch`]).
        let (reservation, waiting) = match self.reserve_ordinary_launch(profile.id) {
            Ok(reserved) => reserved,
            // The winner has not yet put it on the roster, or even if it has, that connection has not produced its outcome yet — either way
            // we have no ground to answer 「it is up」. A pending launch being opened answers with its row (ADR-0475).
            Err(ReservationHolder::Launch) => {
                tracing::info!(
                    agent = %profile.id,
                    "spawn_agent: already launching — this request has nothing to do (moot)"
                );
                return Ok((
                    SpawnOutcome::Moot(self.pending_launches.row(profile.id, &self.profiles)),
                    None,
                    None,
                ));
            }
            // ADR-0386: a refusal, not moot — no other launch is bringing the agent up.
            Err(ReservationHolder::WorkingFolder) => return Err(PtyError::WorkingFolderChanging),
        };

        // ★Residual race (ADR-0082 unresolved · follow-up)★: this guard reads `contains_key` under a read lock and releases it, while `sessions.insert`
        //   happens below under a separate write lock; the same id spawned concurrently can pass both this check and `activate_profile`'s pre-check
        //   (a double spawn). It predates ADR-0082. ★It is not only cross-connection★: the daemon runs a connection's activation commands as separate
        //   tasks off its arrival-order lane (`connection_core::dispatch_order`), so **two requests of one connection** can overlap too. The reservation
        //   above narrows the window but does not close it.
        if let Ok(session) = self.get_session(profile.id) {
            tracing::info!(
                agent = %profile.id,
                "spawn_agent: already running — this request has nothing to do (moot)"
            );
            return Ok((
                SpawnOutcome::Moot(Some(self.agent_info(&session))),
                None,
                None,
            ));
        }

        // ADR-0475: a launch waiting for its runtime adapter is a pending row, not a session — this request has nothing to do and
        //   answers with that row, as the reservation's section read it (no entry can enter while this launch holds the reservation).
        if let Some(row) = waiting {
            tracing::info!(
                agent = %profile.id,
                "spawn_agent: preparing — this request has nothing to do (moot)"
            );
            return Ok((SpawnOutcome::Moot(Some(row)), None, None));
        }

        // ADR-0475 decision 2: a launch the harness serves over ACP passes its host checks and the runtime gate before anything
        //   of it is registered, prepared or issued — the bridge then replaces `build_spec` and `open_spawn` below. An adapter
        //   still being prepared makes the launch a pending row instead (`manager/preparing.rs`).
        let adapter = if backend::transport_shape(harness, &profile.command) == TransportShape::Acp
        {
            match self.acp_preflight(harness, profile)? {
                AcpGate::Ready(adapter) => adapter,
                AcpGate::Prepare(key) => {
                    let row = self.enter_pending(harness, profile, mode, entry, key, &call)?;
                    // The entry stands with no reservation — its open takes one again.
                    drop(reservation);
                    return Ok((SpawnOutcome::Preparing(row), None, None));
                }
            }
        } else {
            None
        };
        self.open_reserved(
            harness,
            call,
            profile,
            mode,
            entry,
            HeldLaunch {
                reservation,
                pending: None,
                adapter,
            },
        )
        .map_err(|failure| failure.into_error(profile.id))
    }

    /// The launch once its reservation is held — shared by the ordinary path ([`AgentManager::spawn_agent_watching_link`]) and a
    ///   pending launch's open (`manager/preparing.rs`), which differ only in those two steps: the reservation and the
    ///   incarnation tag ([`HeldLaunch`]). Everything after them is this one body.
    // ADR-0475
    pub(super) fn open_reserved(
        &self,
        harness: &dyn AgentHarness,
        call: CallCtx,
        profile: &AgentProfile,
        mode: SpawnMode,
        entry: Entry,
        held: HeldLaunch,
    ) -> Result<(SpawnOutcome, Option<LinkWatch>, Option<LaunchNotices>), OpenFailure> {
        let HeldLaunch {
            reservation,
            pending,
            adapter,
        } = held;
        let given_epoch = pending.map(|open| open.epoch);
        let acp = backend::transport_shape(harness, &profile.command) == TransportShape::Acp;

        // One scope for this whole launch, opened after the reservation and the running check (a moot request opens
        //   none) and passed to every kit call below; every launch kind passes through here. Contract =
        //   `LaunchKitSource::begin_launch`.
        // ADR-0360: the folder budgets are per launch.
        // ADR-0334
        let scope = self.launch.kits.begin_launch();
        // Preprocessing reads the roster entry, so an absent id (on-the-spot creation) is inserted first (the pre-insert check runs inside).
        // TRD S25 §1-5 (ga) 0
        // ADR-0475: a pending launch's open never creates its profile — one deleted meanwhile is refused by `register_for_spawn`.
        let inserted = match given_epoch {
            Some(_) => false,
            None => self.ensure_registered(&scope, profile, entry, &call)?,
        };
        // ★Launch preprocessing goes here — **after** the reservation · running check, **before** the incarnation marker · session derivation
        //   (ADR-0319)★: before the reservation, two launches of one agent would check together; after the marker · session derivation, the
        //   latch · marker would see a copy before alignment. A block cuts off before the control channel is issued.
        let (plan, plan_notices) = self.prelaunch(&scope, profile, &call)?;

        // A just-inserted id is not merged — the inserted value is the copy, and with no previous incarnation there is no late record to slip in
        //   before the marker below.
        if !inserted {
            self.register_for_spawn(profile, entry)?;
        }

        // ★Settling the incarnation marker — a new value per incarnation (ADR-0007)★
        //
        // ★Why here, not the caller★: the map replacement happens here and **every spawn passes this line regardless of mode**. Issuing used to be only
        //   in `activate_profile`'s Resume branch, so Fresh respawn paths (WS `Spawn` · Fresh `activate_profile` · boot restore of a profile without
        //   a sid) **reused the dead incarnation's marker**, collapsing every (AgentId, epoch)-keyed structure: the turn observation table (ADR-0113:
        //   a dead incarnation's late emit overwrites the live entry), the control channel token (ADR-0086), the reap epoch-guard (ADR-0084).
        // ★The mode is not looked at★ — a new process is a new incarnation. ★If the profile vanished, **abort the spawn**★ (cut with `?`).
        // ★**It must come right after `register_for_spawn` — nothing in between**★: [`ProfileRegistry::upsert_preserving_hierarchy`] **keeps** the live
        //   marker (ADR-0084), so until this line the roster holds **the previous incarnation's** marker, and a late record of it
        //   (`Some(epoch)` branch of [`ProfileRegistry::observe_session_id`]) **passes** (the guard blocks only 「a newer incarnation already stands」).
        //   Moved after the Fresh clearing, that late record would sit in the cleared field, this incarnation's first-submission commit would be refused
        //   (field ≠ `None`) and the next activation would open the dead incarnation's conversation (ADR-0226).
        // ★Hence more places check 「the profile vanished」, all cut with `?`★: after this line passes, a deletion between the three below
        //   (the roster reread · the session id clearing · the resume handle read) would make them silently return `None` — a resume silently
        //   becoming a new conversation, or a session without a profile on the roster. Four places, this line included, each check.
        // ADR-0007
        // ADR-0475: a pending launch reuses the tag drawn at its entry, so its row, its failure record and its session carry one.
        let epoch = match given_epoch {
            Some(epoch) => self.profiles.get(profile.id).map(|_| epoch),
            None => self.profiles.epoch_for_spawn(profile.id),
        }
        .ok_or_else(|| profile_vanished_mid_spawn(profile.id, "settling the incarnation marker"))?;

        // ★The launch-material guard is armed **before** preparation★ — on a failure during preparation or any failure afterwards
        //   before the session takes over, the Err path reclaims this incarnation's materials exactly once (`release` is safe for an
        //   incarnation never prepared). A panic ends the process in production (ADR-0292), so the boot sweep backs it — it unwinds only
        //   in tests · contain. Moved after preparation, a half-made volatile folder would stay.
        // ★Preparation uses the checked plan, not the reread roster★ — otherwise attachments changed between comparison and reread ride unchecked.
        // ★Preparation is **before** the session-id clear · control-channel issue★ — a cut because the source changed after the check
        //   (`LaunchRaced`) ends in the same shape as a check race (the stored session id is not pushed and no token is issued — only one marker is spent).
        // ADR-0334
        // TRD S25 §1-5 (na) 4 · §5-2 4 (a) (c)
        let mut kit_guard = LaunchKitGuard::arm(self.launch.kits.clone(), profile.id, epoch);
        let mut kit = self
            .launch
            .kits
            .prepare_in(&scope, plan, profile.id, epoch)
            .map_err(|e| prelaunch::prepare_failed(profile.id, e))?;

        // ★From here on, derive from **the roster's current value**, not the caller's copy★ — the registration merge above keeps the
        //   roster's working folder · attachments (`merge_preserving_live`), so if the working folder changed after the copy was taken
        //   (`agent.setWorkspace`), the copy's cwd is stale. Launching from the copy would split this incarnation's process cwd from the
        //   roster cwd, and the next resume would start in the roster cwd and not find that conversation. Reading **after** the marker is
        //   settled keeps the 「marker right after registration」 rule above.
        // TRD S25 §1-5 (ga) 3
        let reread = self
            .profiles
            .get(profile.id)
            .ok_or_else(|| profile_vanished_mid_spawn(profile.id, "roster reread"))?;
        let profile = &reread;
        // ADR-0337: the stored hash from this re-read — the value a harness's translation compares against to decide
        //   whether to resend the instructions (the first-turn recording writes the new hash under the registry lock).
        kit.last_applied_instructions_hash = profile.last_applied_instructions_hash.clone();

        // The folder the process runs in comes from the kit source, for the re-read profile's cwd — the folder this
        //   launch's check judged, so the spawn runs where the check looked. The default is the `dunce` canonical path
        //   (no UNC prefix), or the cwd as given when that fails; a source with a bounded canonicalize also answers the
        //   cwd as given when the folder answers too slowly (`LaunchKitSource::working_folder`).
        // ADR-0353: the check judges the working-folder rules on this same folder — a different one here lets a folder
        //   the check passed fail the spawn instead of blocking.
        let cwd = self.launch.kits.working_folder(&scope, &profile.cwd);

        // ★Session id rule (ADR-0226 — 「a stored id exists ⟺ there is a conversation to resume」)★: **nothing new is persisted here**; the first-submission
        //   latch writes this incarnation's id right before the first user turn (`SessionIdLatch` below). Do not bring back issue-and-persist at spawn —
        //   every session closed without input would leave an id with no conversation.
        //   - Fresh: pushes the old handle into history and starts from an empty field ([`fresh_spawn_release_session_id`]). An issuing backend **must
        //     draw a new sid** — reusing the stored one collides with the disk session ("Session ID already in use", ADR-0076).
        //   - Resume: **only reads** the stored sid. Who gets our sid: [`session_id_to_hand_over`].
        // ★`None` = 「the profile vanished」 — cut, do not swallow★ (deleted after the marker settled).
        // ADR-0226
        // ADR-0475: a pending launch's open retires the old handle only once it is published (`spawn_session`) — an open an
        //   earlier event withholds leaves the profile's resume handle as it was.
        let retire_handle = fresh_spawn_release_session_id(harness, &profile.command, mode);
        if retire_handle && pending.is_none() {
            entry
                .release_session_id(&self.profiles, profile.id)
                .map_err(PtyError::Store)?
                .ok_or_else(|| profile_vanished_mid_spawn(profile.id, "clearing the session id"))?;
        }

        // ★**Read the roster, not the caller's snapshot**★ — the field is **written by the other side** (the record port stores codex's handshake thread
        //   id), so a handle arriving after the snapshot is not in the copy (reading it would resume an old thread). It has a value here only since
        //   [`ProfileRegistry::upsert_preserving_hierarchy`] keeps `backend_session_id`.
        // ★Reading **after** `epoch_for_spawn` is the grounds★: from the new marker until this link receives `offer_sink`, every marker-carrying record is
        //   refused. ★Not 「nobody can write」★: the `incarnation: None` branch of [`ProfileRegistry::observe_session_id`] **writes unconditionally**, and
        //   the daemon's [`SessionTracker`] callback (`engram-dashboard-daemon/src/lib.rs`) enters it. The value is frozen because that observer does
        //   not attach to codex profiles (`tracker.watch` sits behind the `assigns_sid` gate; codex has it off — ADR-0185) — switching that gate to the
        //   resume axis breaks this first.
        // ★`get` → `None` = deleted in the meantime → **cut**★ (`and_then` would silently make a new conversation and put a session without a profile
        //   on the roster).
        let stored_handle = match mode {
            SpawnMode::Resume => {
                self.profiles
                    .get(profile.id)
                    .ok_or_else(|| {
                        profile_vanished_mid_spawn(profile.id, "reading the resume handle")
                    })?
                    .backend_session_id
            }
            SpawnMode::Fresh => None,
        };
        // ★This read is authoritative — empty means refuse before launching★: a backend resuming with the stored handle **silently drops** the resume
        //   flag when there is none, opening an unknown new conversation reported as 「resumed」. The common empty case is turned into a new
        //   conversation at the head of `resume_no_fallback`; this is the back door of the race where the field empties between that decision and
        //   this read (same predicate). The next activation has no handle and goes to a new conversation.
        // ADR-0226
        if mode == SpawnMode::Resume
            && stored_handle.is_none()
            && backend::can_resume_stored_session(harness, &profile.command)
        {
            return Err(PtyError::SpawnFailed(format!(
                "the resume handle vanished during spawn (agent {}) — not launching the process",
                profile.id
            ))
            .into());
        }
        let resume_session_id = resume_handle_for(mode, stored_handle.clone());

        let assigns_sid = backend::assigns_session_id(harness, &profile.command);
        let sid = session_id_to_hand_over(harness, &profile.command, mode, stored_handle.clone());

        // ADR-0086 ★Called right before spec assembly★ — `build_command_spec` must inject the endpoint the backend's way (claude=`--mcp-config`); the
        //   marker is the value settled above, so a token is issued per incarnation (lifetime = (AgentId,epoch)).
        // ★Backend-conditional (round-2 F3)★: provision only for backends that **consume** the control channel (claude); shell has
        //   supports_control_channel=false and the registry is untouched, so a config-write failure never aborts a shell spawn. Decided by backend
        //   dispatch (ADR-0004), not `matches!` on the command.
        // ★Fail-closed (FIX 2)★: for a calling backend, `Err` (CSPRNG/file write failure) **aborts the spawn** (no agent running without a control
        //   channel). `Ok(None)` = legitimately not using one (Noop) → proceed. `Ok(Some)` → armed with ProvisionGuard below, so any failure before
        //   session registration reclaims the token/config; a non-calling backend (supports_control_channel=false) flows as `None`, outside fail-closed.
        let control_endpoint = if backend::supports_control_channel(harness) {
            // ADR-0099: hand the backend's MCP capability to provision so the channel's physical wiring, the grants
            //   and the mail permission split together (consistency invariant = taught channels ⊆ wired channels —
            //   made one-directional by ADR-0126 decision 4). Priming does not split here: it comes only from the
            //   launch materials, and a non-MCP spawn gets none (ADR-0209 · ADR-0370). The decision is backend
            //   dispatch (ADR-0004) — the manager does not `matches!` on the command itself.
            // ADR-0126
            // ★The axes are asked **each separately**★ — folding one from the other silently opened send authorization for a backend 「using control but
            //   outside the mail plane」 ([`ControlChannelNeeds`]).
            // ADR-0133
            // ★The third axis too★: deriving 「does it read the file we wrote」 from 「uses mail through MCP」 would hand a backend that enables MCP another way
            //   a plaintext token file it never reads (ADR-0209 · `backend::writes_mcp_config_file`).
            let needs = crate::types::ControlChannelNeeds {
                accepts_mcp_config: backend::accepts_mcp_config(harness, &profile.command),
                writes_mcp_config_file: backend::writes_mcp_config_file(harness, &profile.command),
                uses_mail: backend::uses_mail(harness),
            };
            self.control
                .provision(profile.id, epoch, needs)
                .map_err(|e| {
                    PtyError::SpawnFailed(format!(
                        "control channel provision failed (fail-closed): {e}"
                    ))
                })?
        } else {
            None
        };
        let mut provision_guard = control_endpoint.as_ref().map(|_| ProvisionGuard {
            control: self.control.clone(),
            id: profile.id,
            epoch,
            armed: true,
        });

        // ★The second fail-closed door — cuts failures the daemon cannot see★: provision's `?` catches only daemon-side failures, so 「could not build the
        //   attachment value」 of **a backend that writes no file** (codex `-c mcp_servers.…`) would pass; that agent would be on the delivery list with 0 send
        //   entries, every request an unanswerable contract. ★Placed **after** the guard is armed★ so the issued token and file are reclaimed. Backend
        //   dispatch (ADR-0004).
        // ADR-0209
        backend::precheck_control_endpoint(
            harness,
            &profile.command,
            control_endpoint.as_ref(),
            &call,
        )
        .map_err(|e| {
            PtyError::SpawnFailed(format!(
                "the harness cannot use the provisioned control channel (fail-closed): {e}"
            ))
        })?;

        // ★`sid` is not passed as is — this field is **the stored backend sid** (ADR-0185 two axes)★: `sid` is filled only for issuing backends, so for codex
        //   it is always `None` even when a resumable value exists.
        // ★One value goes to **two places**★ — `build_command_spec` (backends resuming by command line, codex terminal `resume <id>`) and `open_spawn`
        //   (the resume the agent link asks for); different values would split 「what this spawn resumes」. ★No assembly here
        //   (ADR-0004)★ — the backend decides subcommand/flag/none. ★Empty on Fresh★ (`resume_handle_for` above): the mode is not re-judged by the backend.
        // ★Materials are placed here once and passed with the same value to assembly · launch below★ — built in two places, the command line
        //   and the channel would carry different materials. Built only from the materials the preparation above produced (not unpacked from the
        //   reread roster). Placement writes only inside that incarnation's volatile folder (dispatch confines it). On failure the two guards
        //   reclaim the token · materials. Noop materials write nothing and yield the default, byte-identical to the argv golden.
        // ADR-0334
        // TRD S25 §1-5 (na) 6
        // TODO(TRD S25 §5-2 4 (a)): `command` · `env` of `build_command_spec` · `materialize` still come from the reread roster — when a path that
        //   writes `command` · `env` appears, take them from the plan or redo the comparison.
        let artifacts = backend::materialize(
            harness,
            &profile.command,
            &kit,
            &cwd,
            &*self.launch.fs,
            &call,
        )
        .map_err(|e| {
            PtyError::SpawnFailed(format!(
                "launch-material placement failed: {e} (agent {})",
                profile.id
            ))
        })?;
        // ADR-0475 decision 2: an ACP launch is built by `chat_launch` — the same materials, the same endpoint (its MCP entry is
        //   host-built from it) and the same resume handle — and its command is the adapter's.
        let chat = if acp {
            Some(
                harness
                    .chat_launch(
                        &profile.command,
                        adapter,
                        resume_session_id.as_ref(),
                        cwd.clone(),
                        profile.env.clone(),
                        control_endpoint.as_ref(),
                        &artifacts,
                        &call,
                    )
                    .map_err(|e| {
                        PtyError::SpawnFailed(format!(
                            "chat launch assembly failed: {e} (agent {})",
                            profile.id
                        ))
                    })?,
            )
        } else {
            None
        };
        let spec = match &chat {
            Some(chat) => chat.spec.clone(),
            None => backend::build_command_spec(
                harness,
                &profile.command,
                mode,
                sid.clone(),
                resume_session_id.clone(),
                cwd.clone(),
                profile.env.clone(),
                control_endpoint.clone(),
                &artifacts,
                &call,
            )
            .map_err(|e| {
                PtyError::SpawnFailed(format!(
                    "launch command assembly failed: {e} (agent {})",
                    profile.id
                ))
            })?,
        };
        #[cfg(test)]
        self.probe_spec(&spec, &artifacts)?;

        // ADR-0191: the backend hands out the real link and the session-carried values (caps · encoder · turn classifier · mail eligibility) **in one
        //   dispatch**; this place does not know the link's real type. Mail eligibility rides the session so a live session keeps it after profile
        //   deletion (`AgentManager::reads_messages`).
        // ADR-0185: where a backend that **fetches** the session id (codex) announces it — this incarnation's first-submission latch (ADR-0226), which writes
        //   the roster right before the first user turn. ★Handed unconditionally on purpose — no `receives_session_id()` axis★: it has no effect on
        //   backends that do not read it (unlike tokens/config files), so a declaration table would duplicate the impl's decision. The commit port binds the
        //   `epoch` above so a record after this spawn died cannot overwrite the next incarnation.
        // ★The delivery port only for backends declaring a connection★ — elsewhere the supervisor would wait on a channel nobody calls (shell ·
        //   terminal mode get `None` and stay byte-identical). ★The marker is stamped **here**★ (`link_verdict_sink` has the reason).
        let (link_sink, link_rx) = if backend::declares_link(harness, &profile.command) {
            let (tx, rx) = std::sync::mpsc::channel();
            (Some(link_verdict_sink(tx, epoch)), Some(rx))
        } else {
            (None, None)
        };
        // ★An issuing backend puts its id into the latch **here, before `open_spawn`**★: input is accepted from the roster registration below and the
        //   following announcement releases parked mail at once, so a later offer could let the first submission go out unknowing and the commit land after
        //   the turn. Backend-neutral: it keys on holding `sid` (Fresh = just drawn, Resume = stored). ★Commit compares against what this incarnation saw
        //   at start (`stored_handle`; Fresh `None`)★ — a concurrent writer (claude file watcher) is refused, not rewound.
        // ADR-0226
        let latch = SessionIdLatch::new(
            profile.id,
            epoch,
            session_id_sink(self.profiles.clone(), profile.id, epoch, stored_handle),
        );
        if let Some(s) = &sid {
            latch.offer(s.as_str());
        }
        // ★A backend whose link owns the turn counts submissions here★ — that mode's session does not; whether to plug it in is the backend's decision (others drop it).
        // ADR-0226 · ADR-0231: persisted when the id became real (the peer's first user message echo).
        // ADR-0337: the hash recorded is the kit's (what this launch carried), not the re-read roster's.
        let first_turn_sink = first_turn_sink_recording_hash(
            &latch,
            self.profiles.clone(),
            profile.id,
            epoch,
            kit.instructions_hash.clone(),
        );
        let parts = match chat {
            // ADR-0475 decision 6: `acp::open` only spawns; the handshake starts after publication (`spawn_session`).
            Some(chat) => self.open_acp(
                harness,
                &profile.command,
                &profile.env,
                chat,
                AcpSinks {
                    resume: resume_session_id.clone(),
                    instructions_changed: artifacts.instructions_changed,
                    session_id: latch.offer_sink(),
                    first_turn: first_turn_sink,
                    link: link_sink,
                },
            )?,
            None => backend::open_spawn(
                harness,
                &profile.command,
                &spec,
                DEFAULT_COLS,
                DEFAULT_ROWS,
                Some(latch.offer_sink()),
                Some(first_turn_sink),
                resume_session_id.clone(),
                link_sink,
                // ★The **same endpoint** passed to `build_command_spec` above★ — the command-line translation is done
                //   there; this hands the same value over again for a backend whose channel needs control-plane data
                //   when it opens (today only claude's leftover cleaner, which reads the agent id; codex ignores it —
                //   its priming comes from the kit, ADR-0370). What a backend reads from it is the backend's call —
                //   this site does not know (ADR-0004).
                control_endpoint.as_ref(),
                &artifacts,
            )?,
        };

        // ADR-0226: these incarnation facts are held only by the session (what carries them on the wire is the subscription response).
        // ★The materials reclaim lease comes from the guard★ — so it reclaims through the source that prepared (not the port caught at manager construction).
        // TRD S25 §5-2 4 (c2) ③
        let incarnation = SpawnIncarnation {
            continues_conversation: continues_conversation(acp, resume_session_id.as_ref()),
            latch,
            launch_lease: kit_guard.lease(),
            handshake_hold: acp,
        };
        let publication = pending.map(|open| PendingPublication {
            open,
            retire_handle,
        });
        let (session, child_pid) =
            self.spawn_session(profile.id, spec, parts, epoch, incarnation, publication)?;

        if let Some(g) = provision_guard.as_mut() {
            g.disarm();
        }
        // ★The session is on the roster — from now only the reaper reclaims this incarnation's materials★ (through the lease the session holds). Put no
        //   step that can fail between registration and this disarm — a cut there makes two owners, the guard and the reaper, reclaiming.
        // TRD S25 §5-2 4 (c2) ① · ②
        kit_guard.disarm();

        // sid drift observation (best-effort); making the observer or answering "nothing to make" is the backend's job (ADR-0004).
        // ★The gate is **the issuing axis** (ADR-0185)★: the observer takes the sid we handed over as `expected_sid`; a session we did not issue has no
        //   reference value, so the resume axis would attach it to one without.
        if let (Some(s), Some(pid)) = (sid, child_pid) {
            if assigns_sid {
                if let Some(source) = backend::session_id_source(harness, profile.id, pid, s) {
                    self.tracker.watch(profile.id, source);
                }
            }
        }

        tracing::info!(agent = %profile.id, epoch, ?mode, "agent spawned");

        let info = self.agent_info(&session);
        self.status_sink.agent_list_updated(self.list_agents());
        // ★The mailbox and the reservation are handed over **as one set**★ — a waiter for the outcome must not release the reservation in between ([`LinkWatch`]). Without a connection axis it is `None` and the
        //   reservation ends with this function (`reservation` dropped here).
        let watch = match link_rx {
            Some(rx) => Some(LinkWatch {
                rx,
                _reservation: reservation,
            }),
            None => None,
        };
        let notices = LaunchNotices {
            epoch,
            fingerprint: plan_notices.fingerprint,
            notices: plan_notices.shown,
            baseline: plan_notices.baseline,
        };
        Ok((SpawnOutcome::Started(info), watch, Some(notices)))
    }

    /// ★The link is not made here (ADR-0191)★ — it arrives as `parts` and its real type is unknown; **the child process is already up** before the caller hands it over.
    fn spawn_session(
        &self,
        id: AgentId,
        spec: CommandSpec,
        parts: backend::SpawnParts,
        epoch: u32,
        incarnation: SpawnIncarnation,
        pending: Option<PendingPublication>,
    ) -> Result<(Arc<AgentSession>, Option<u32>), OpenFailure> {
        // ★Destructured by name — never `{ latch: _, .. }`★: the required argument carries the latch only this far; the wiring is measured by a structure test (`SpawnIncarnation` doc).
        // ADR-0226
        let SpawnIncarnation {
            continues_conversation,
            latch,
            launch_lease,
            handshake_hold,
        } = incarnation;
        let backend::SpawnParts {
            transport,
            child_pid,
            backend_caps,
            encoder,
            turn_classifier,
            reads_messages,
            mid_turn,
            starts_unready,
        } = parts;

        // ADR-0113: plug in the shared turn observation table + this backend's signal classifier together — without them only this session falls out of observation.
        // ADR-0231: this incarnation's new registry + the shared waiting-list table go in the same place (the session takes the registry from the core) — omitted,
        //   the user list is invisible to mail.
        let core = Arc::new(
            OutputCore::new(
                id,
                epoch,
                self.status_sink.clone(),
                TurnWiring::new(self.turns.clone(), turn_classifier),
            )
            .with_queued(QueuedWiring {
                registry: Arc::new(QueuedInputs::new()),
                pending: self.inputs_pending.clone(),
            }),
        );
        let hold_core = handshake_hold.then(|| core.clone());

        // ★ADR-0019 finish-snapshot hook★: called once on the finalize winner path of core.finish; snapshots intent · shutting_down **at that moment** and sends ReapMsg (no live read at reap time — avoids the
        //   crash→user-kill misclassification race). A send failure (reaper ended) is ignored.
        let intent = Arc::new(AtomicU8::new(TerminationIntent::None as u8));
        {
            let intent_hook = intent.clone();
            let shutting_down_hook = self.shutting_down.clone();
            let reaper_tx = self.reaper_tx.clone();
            core.set_on_terminal(Box::new(move |reason: TerminalReason| {
                let msg = ReapMsg {
                    id,
                    epoch,
                    reason,
                    intent_at_finish: TerminationIntent::from_u8(
                        intent_hook.load(Ordering::SeqCst),
                    ),
                    shutting_down_at_finish: shutting_down_hook.load(Ordering::SeqCst),
                };
                let _ = reaper_tx.send(ReaperCmd::Reap(msg));
            }));
        }

        let session = Arc::new(
            AgentSession::new(
                id,
                spec.cwd.clone(),
                epoch,
                DEFAULT_COLS,
                DEFAULT_ROWS,
                intent,
                backend_caps,
                encoder,
                reads_messages,
                core,
                transport,
            )
            .with_incarnation(continues_conversation)
            .with_session_id_latch(latch)
            // TRD S25 §5-2 4 (c2) ②: omitting this still compiles with no error — nobody reclaims the launched incarnation's volatile folder.
            .with_launch_lease(launch_lease)
            // ADR-0231: omitting this still compiles with no error — all of this incarnation's input goes to today's path.
            .with_mid_turn(mid_turn),
        );

        // ADR-0475: the publication is one pending-lock section — for a pending launch's open it checks the entry, publishes and
        //   removes the entry together (`manager/preparing.rs`), so a stop finds either the entry or the session, never neither; an
        //   ordinary launch checks the shutdown and a delete there.
        let publication = self.publish_in_pending_section(id, pending.map(|p| p.open), || {
            // ★ADR-0113 claim the turn observation slot **before** the sessions map insert★: this incarnation takes that id's entry (replacing the previous one).
            //   Before insert nothing can reach this core, so it is **always before the first signal**; reversed, that signal would mismatch the previous marker and
            //   be dropped, and the incarnation would answer unobserved (not in a turn) — mail injection mid-turn. ★The old marker-ordering filter moved here★
            //   (random markers order correctly only half the time — `turn::TurnObservations::register`).
            // ADR-0113
            self.turns.register(id, epoch);
            // Before the insert too: a letter that arrives at publication must find that the program takes no input yet.
            // ADR-0590
            if starts_unready {
                self.turns.begin_starting(id, epoch);
            }
            // The waiting-list table goes in the same place for the same reason — it drops unregistered writes, so a late registration leaves that incarnation's list invisible to mail.
            // ADR-0231
            self.inputs_pending.register(id, epoch);
            // ADR-0475 decision 12: the handshake hold — after the slot is claimed and before the session is visible to mail, so mail
            //   arriving at publication waits for the link's ready fold.
            if let Some(core) = hold_core {
                core.observe_turn_signal(DoorSignal::Progress);
            }

            // ★ADR-0019 — register in sessions **before** starting the pump★: the finish hook sends ReapMsg; on a fast exit EOF→finish must find the session in the map
            //    or reap is a no-op and the session becomes a zombie. `attach_pump` completes synchronously inside start, so `join_pump` is independent of insert order.
            let replaced = self
                .sessions
                .write()
                .expect("sessions poisoned")
                .insert(id, session.clone());
            // A replaced incarnation would miss the reaper's marker comparison and lose its material reclaim · permission revoke — the reservation ·
            //   running check keeps this spot empty.
            // TRD S25 §5-2 4 (c2) ②
            debug_assert!(
                replaced.is_none(),
                "replaced the roster's incarnation — agent={id}"
            );
        });
        if let Err(withheld) = publication {
            // Nothing of this incarnation was published: end the adapter it spawned here — the caller's guards revoke the token and
            //   reclaim the materials when this error returns.
            session.kill(Duration::ZERO);
            return Err(OpenFailure::Withheld(withheld));
        }
        // ADR-0226: a pending launch's Fresh open retires the stored handle now that it stands — before the pump starts the
        //   handshake that reports the new one. Internal entry: the process is up, so a save failure cannot revert it — a caller's
        //   launch had to save once at its entry for this (`enter_pending`).
        // ADR-0475
        if pending.is_some_and(|p| p.retire_handle)
            && self.profiles.release_session_id(id).is_none()
        {
            tracing::debug!(agent = %id, epoch, "profile gone before the stored session id was retired");
        }

        // 5.5. ★ADR-0019 activation — before start_pump★: a spawned (= up) profile is persisted `auto_restore=true`. Flipping before the pump closes the race where an
        //      immediate crash (`cmd /c exit 1`) makes the reaper lower it to false and a later flip overwrite it — the crashed session would stay a boot restore target
        //      (crash loop). Order "flip true → start_pump → (crash) reaper false" keeps the reaper's downgrade **last**; spawn only raises here (the reaper only lowers).
        // ★Always the internal entry whatever the entry (ADR-0291 E1 · not `try_`)★: the process is already up, so a save failure cannot revert it; `Err` still raises
        //   in memory + dirty and the next save carries it.
        self.profiles.update_with(id, |p| p.auto_restore = true);

        session.start_pump();

        Ok((session, child_pid))
    }

    /// Whether this entry's activation is **still in progress without an outcome** — a launch holds its reservation. ★Reading the reservation table as is suffices — no second state★: its
    /// lifetime is already 「someone is launching this entry」 and [`LinkWatch`] extends it **until the connection outcome**; a separate 「establishing」
    /// table would add two set/clear places and revive the shape where the link kept its own state for the supervisor to peek at (root of four defects).
    /// A working-folder change holding the reservation is not an activation.
    // ADR-0386
    pub(super) fn activation_in_flight(&self, id: AgentId) -> bool {
        self.reservation_holder(id) == Some(ReservationHolder::Launch)
    }

    /// Who holds this agent's reservation now — one lookup under the leaf lock; no sessions/profiles lock is taken (ADR-0006).
    pub(super) fn reservation_holder(&self, id: AgentId) -> Option<ReservationHolder> {
        self.spawning
            .lock()
            .expect("spawning table poisoned")
            .get(&id)
            .copied()
    }
}
