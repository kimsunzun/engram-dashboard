//! New agents and the names of all: the registration points (a create, a spawn's insert) with the roster cap, and the one name
//!   decision every creation and rename goes through, inside the name-allocation gate.

use engram_dashboard_base::sync;

use super::spawn::{profile_vanished_mid_spawn, Entry};
use super::{launch_budget, Activated, AgentManager, LaunchOrigin, NoticeDelivery, RosterEntry};
use crate::backend::CallCtx;
use crate::launch::LaunchScope;
use crate::profile::{AgentProfile, NewAgentPreset, SpawnMode};
use crate::types::{AgentId, PtyError};

#[cfg(test)]
mod tests;

/// A create ([`AgentManager::create_and_activate`]) that did not end in a started agent.
// ADR-0348
#[derive(Debug)]
pub struct NotStarted {
    pub error: PtyError,
    /// This call added the agent to the roster; it stays there asleep. Every failure after the add records last
    /// failure (ADR-0172) — except a user kill during the link handshake (`spawn_fresh_settled`'s
    /// `Terminal { Killed }` arm). The row is not rolled back — a second delete path would need the unsettled delete
    /// semantics (ADR-0122). `false` = nothing is registered now (incl. a concurrent delete before this probe).
    pub created: bool,
}

/// **Today the only path carrying an override is rename** (`RenameProfile`); the create/spawn side has no such field, so calls from
/// `try_create_agent` · `ensure_registered` are a public-API defense line.
///
/// ★Stored name · displayed name · mail address must be **the same string**★: uniqueness (ADR-0120) is a string comparison, so `bob` and
/// `" bob "` would both pass yet look identical in the tree, and the messaging entry trims the recipient, making `" bob "` visible but
/// unaddressable. ★Do not delete that entry trim (`messaging` recipient matching)★: the CLI splits `--to a,b` by commas without removing
/// spaces (`"alice, bob"` → `["alice", " bob"]`) and the trim rescues later recipients.
/// ★Applied **before** the uniqueness decision★ (decision and storage see the same value); ★inner whitespace is part of the name★ (only
/// both ends are trimmed). ★Residue is a different kind★: `str::trim` leaves zero-width characters (U+200B) — stored == displayed == address
/// still holds, only visual confusion remains, and NFKC/confusable folding is a policy decision, not an improvised filter here.
/// ★Already stored names are not fixed★ (no migration).
fn normalize_display_name(display_name: Option<String>) -> Option<String> {
    let trimmed = display_name?.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// The form of `name` in the `base` family. ★**Never mix** `Exact` and `Suffixed(0)`★: a literal `bob(0)` would look like it occupied the unsuffixed `bob`, so a free `bob` would
/// still get `bob(1)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameKind {
    /// `name == base` — no suffix at all (= that name itself is in use).
    Exact,
    /// `name == base(n)` — a literal `base(0)` also comes here.
    Suffixed(u32),
}

/// The parser of the ADR-0115 notation (`name(N)`) — it must be **the exact inverse** of the issuer (`format!("{base}({n})")` of `decide_name_with_roster`).
/// If the notation changes, change both.
fn classify_name(base: &str, name: &str) -> Option<NameKind> {
    if name == base {
        return Some(NameKind::Exact);
    }
    let rest = name.strip_prefix(base)?;
    let digits = rest.strip_prefix('(')?.strip_suffix(')')?;
    // Empty parentheses, signs and whitespace are not our notation (`base()`·`base(-1)` are unrelated).
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Leading zeros (`base(01)`) are not our notation (the issuer never writes it); leaving them out of the family creates no duplicate.
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    digits.parse::<u32>().ok().map(NameKind::Suffixed)
}

/// ★The total roster cap = **a runaway backstop**, not a product limit★ (ADR-0132).
///
/// The control plane is open to all agents (ADR-0132 decision 5); a loop calling "create agent" would grow the roster and the profile file
/// **without bound** — only that is cut.
/// ★Why the core, not the entry★: an entry cap needs a copy per entry and missed the desktop (`CreateProfile`) and ad-hoc spawn. Where the
/// registration is **committed**, inside the name allocation gate, it holds for every entry and is **atomic** (no window of several requests
/// all seeing 511). ★A count check, not rate limiting★ — no timers or per-caller state.
/// ★The number is not to be tuned★: it only has to sit where legitimate use (tens of agents) cannot reach. ★Do not argue "resources run
/// out first"★ — that fails for **registering asleep agents**, which launch nothing and have no physical brake.
/// ★The existing roster is not a hostage★: only **new registrations** are checked — restore/respawn of a roster over the cap run as is
/// (the existing-id branch of `ensure_registered` skips it).
// ADR-0132
pub const MAX_ROSTER_SIZE: usize = 512;

/// The total check before a new registration — call **only while holding the name allocation gate** (atomic). ★Not atomic with deletion
/// (intended)★: deletion only decreases the count, so the worst case is a refusal just after a slot frees; the next call passes.
pub(super) fn check_roster_capacity(roster: &[RosterEntry]) -> Result<(), PtyError> {
    if roster.len() >= MAX_ROSTER_SIZE {
        return Err(PtyError::RosterFull {
            current: roster.len(),
            limit: MAX_ROSTER_SIZE,
        });
    }
    Ok(())
}

/// The single error text for suffix space exhaustion — refuses rather than issue a duplicate name (name = address, so a duplicate
/// misdelivers mail, ADR-0116).
///
/// ★Unreachable in reality★: `pick_suffix` returns `None` only when all of 1..=u32::MAX are occupied; saturation is absorbed earlier by
/// "the lowest free number". This path and `RenameOutcome::Exhausted` exist to keep the decision table total — not a living policy.
/// ★No dedicated error variant★: the caller only needs "this verb could not be performed now" (same as `write_stdin_observed_if_epoch`).
fn name_space_exhausted(base: &str) -> PtyError {
    PtyError::Unsupported(format!(
        "name suffix space exhausted for base {base:?} — refusing rather than minting a duplicate name"
    ))
}

/// One outcome of the name decision table (ADR-0120 uniqueness · ADR-0123 numbering rule). Computed while holding the allocation gate.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NameDecision {
    /// Nobody has the requested name → settled as is without a suffix.
    Free,
    /// The requested name belongs to someone else, and it already holds the unique name of that family → nothing changes.
    KeepCurrent,
    /// The requested name belongs to someone else → settled with a suffixed name.
    Suffixed(String),
    /// Every number of the family (1..=u32::MAX) is occupied → cannot issue.
    Exhausted,
}

/// Rename outcome — the caller must **tell apart** failure reasons; a bool would merge "no such agent" and "cannot issue a name" and the wire would state a false cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameOutcome {
    /// The name was settled (the requested name as is or a suffixed form). Value = the settled canonical name.
    Renamed(String),
    /// It already holds the unique name of that family, so nothing changed. Value = the name kept.
    Unchanged(String),
    /// An agent of that id is not in the roster.
    NotFound,
    /// Suffix space exhausted — the rename was refused because no name could be issued (state unchanged).
    Exhausted,
}

/// `used` = the numbers the family currently occupies. Rule (ADR-0115): **observed max + 1**, so live numbers do not overlap; no high-water
/// state, so an emptied family restarts from 1 (ADR-0123).
/// ★Saturation escape only★: if the max is `u32::MAX` it goes to **the lowest free number** (else one `name(4294967295)` would block that
/// family's free numbers forever). `None` = all of 1..=MAX occupied (unreachable; keeps the function total).
// ADR-0123
fn pick_suffix(used: &std::collections::BTreeSet<u32>) -> Option<u32> {
    if let Some(&max) = used.iter().next_back() {
        if let Some(next) = max.checked_add(1) {
            return Some(next);
        }
    } else {
        return Some(1);
    }
    // Saturation — walks in ascending order to find the first hole (`used` is bounded by the roster size, so it ends quickly).
    let mut candidate: u32 = 1;
    for &n in used.iter() {
        match n.cmp(&candidate) {
            std::cmp::Ordering::Less => continue,
            std::cmp::Ordering::Equal => candidate = candidate.checked_add(1)?,
            std::cmp::Ordering::Greater => break,
        }
    }
    Some(candidate)
}

impl AgentManager {
    /// New agent registration (tree "create"). Enforces global roster name uniqueness before registering (ADR-0120).
    ///
    /// Returns **the profile this call registered** (assigned name reflected) — the caller's response must carry that name, not the
    /// pre-registration snapshot. ★Not the stored value read back★: `ProfileRegistry::mutate` runs `normalize_hierarchy` before saving, but a new
    /// profile has `parent_id == None`, so it does not diverge (re-query if a read-back is ever needed).
    /// ★The assigned name is pinned as `display_name` even without a suffix★: without an override the name derives from the cwd basename,
    /// so two on one folder collide without any rename (ADR-0120 §Impact) and a working-folder change silently changes the name; the
    /// override is the stored spot that prevents both.
    /// ★A change with a caller★ — `Err` = roster cap · suffix space exhausted · save refusal/failure ([`PtyError::Store`]); no registration then.
    // ADR-0291 R17 (E4)
    pub fn try_create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError> {
        let created = self.try_create_agent_if(profile, |_| true)?;
        Ok(created.expect("an unconditional create always inserts"))
    }

    /// [`AgentManager::try_create_agent`] whose insert also asks `still` inside the registry lock, just before it, with the
    /// registry's "Preset attached to new agents" — `Ok(None)` = `still` answered `false`: nothing registered, and the
    /// name-allocation gate and the registry lock are released on return, so the caller may judge again (`agent.new
    /// {presets}` compares the library's change number there — ADR-0400 decision 18; a create with the setting compares
    /// the setting it applied — ADR-0490). `still` takes no lock but a leaf and never calls back into the manager.
    // ADR-0291 R17 (E4)
    // ADR-0400 decision 18
    pub fn try_create_agent_if(
        &self,
        mut profile: AgentProfile,
        still: impl FnOnce(&NewAgentPreset) -> bool,
    ) -> Result<Option<AgentProfile>, PtyError> {
        profile.display_name = normalize_display_name(profile.display_name.take());
        // ★The derivation is also inside the gate★: a read outside would open a window **between derivation and observation** (someone commits the same name in between, both see it free).
        let _gate = self.lock_name_allocation();
        // The cap and the name are decided **together** with one roster sheet — taking it twice would make the gap a window again, and the lookup cost
        //   would double.
        let roster = self.roster();
        check_roster_capacity(&roster)?;
        let desired = profile.canonical_name_when_live();
        profile.display_name = Some(self.assign_new_name(&roster, profile.id, desired)?);
        let inserted = self
            .profiles
            .try_upsert_where(profile.clone(), still)
            .map_err(PtyError::Store)?;
        Ok(inserted.then_some(profile))
    }

    /// Create-and-start for a profile whose id is not in the roster — the Fresh activation path
    /// ([`AgentManager::activate_profile_reporting`] → `spawn_fresh_settled`). The pre-create launch check, the add,
    /// the prelaunch, the link verdict, the last-failure record and the notice delivery all come from that path.
    ///
    /// An id already in the roster is refused with nothing started (`created: false`) — a new agent needs a new id;
    ///   waking an existing one is [`AgentManager::activate_profile_reporting`].
    // ADR-0348
    pub fn create_and_activate(
        &self,
        profile: &AgentProfile,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Activated, NotStarted> {
        // Without this, `ensure_registered` would see the id, skip the add, and the call would silently become a wake
        //   that merges the caller's copy.
        if self.profiles.get(profile.id).is_some() {
            return Err(NotStarted {
                error: PtyError::Unsupported(format!(
                    "agent {} is already registered — a new agent needs a new id; wake the existing one instead",
                    profile.id
                )),
                created: false,
            });
        }
        self.activate_through(
            profile,
            SpawnMode::Fresh,
            delivery,
            origin,
            Entry::Create(still),
            &launch_budget(),
        )
        .map_err(|error| NotStarted {
            error,
            // A delete landing between the add and this read reports `false` — the end state still matches.
            created: self.profiles.get(profile.id).is_some(),
        })
    }

    /// The name of a new registration — `desired` if free, the next free number of the family if someone holds it. ★The returned name is
    /// pinned as `display_name` (even without a suffix)★ — left derived from the working folder, a working-folder change would silently
    /// change the mail address · tree name. Called holding the assignment gate.
    // ADR-0120
    // TRD S25 §1-5 「display_name pinned」
    pub(super) fn assign_new_name(
        &self,
        roster: &[RosterEntry],
        id: AgentId,
        desired: String,
    ) -> Result<String, PtyError> {
        match self.decide_name_with_roster(roster, id, &desired, None) {
            NameDecision::Free => Ok(desired),
            NameDecision::Suffixed(assigned) => Ok(assigned),
            NameDecision::Exhausted => Err(name_space_exhausted(&desired)),
            NameDecision::KeepCurrent => {
                unreachable!("decide_name(current=None) cannot produce KeepCurrent")
            }
        }
    }

    /// Display name override set/clear (tree "rename").
    ///
    /// ★Rename is also a uniqueness check point (ADR-0120 decision 2)★; `None` (clearing the override) is checked too — it makes the name the cwd
    /// basename, **changing it**.
    /// ★★`decide_name` decides everything — no shortcut before the gate★★: filtering "already holds a name of the requested family → no-op" before
    /// it made `bob(1)` stay `bob(1)` although `bob` was free (reported success while the caller sends Ack + list broadcast), and made clearing an
    /// override impossible (`shared(1)` of `C:/shared` always hit). "Give it if free" is knowable only from the roster, inside the gate.
    /// ★A change with a caller★ — a save `Err` leaves the name and is [`PtyError::Store`]; outcomes not attempting a save (`Unchanged` ·
    /// `Exhausted` · `NotFound` at lookup) are `Ok` whatever the store state.
    // ADR-0120
    // ADR-0291 R17 (E4)
    pub fn try_rename_agent(
        &self,
        id: AgentId,
        display_name: Option<String>,
    ) -> Result<RenameOutcome, PtyError> {
        let display_name = normalize_display_name(display_name);
        let _gate = self.lock_name_allocation();
        let Some(profile) = self.profiles.get(id) else {
            return Ok(RenameOutcome::NotFound);
        };
        // ★Its own current name must be **the value the roster says**★: a live agent's roster name derives from session.cwd, the profile derivation from profile.cwd, and they can diverge (`roster()`);
        //   deriving separately could mistake a name someone else holds for its own. For a profile-only (asleep) case they are the same.
        let roster = self.roster();
        let current = roster
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.canonical_name.clone())
            .unwrap_or_else(|| profile.canonical_name_when_live());
        // ★The existing derivation matching liveness is chosen, not one duplicated rule★: live axis (`resolve_canonical_name`) =
        //   `canonical_name_or_id_fallback(override, **raw** session.cwd)` (no canonicalize); asleep axis (`canonical_name_when_live`) =
        //   canonicalize, then basename. Predicting a live agent through the asleep function assumes `basename(canonicalize(cwd)) == basename(cwd)`,
        //   which fails when spawn's canonicalize failed (raw `profile.cwd` kept) or a harness seam plugs an arbitrary cwd — then a name someone else
        //   holds is misjudged `Free` and ADR-0120 uniqueness breaks. ★Adding canonicalize to the live axis is forbidden★ (mail delivery critical path,
        //   ADR-0119). For a non-blank override both functions are the same; whitespace-only counts as "no override" on both.
        let self_live_cwd = roster
            .iter()
            .find(|e| e.id == id)
            .and_then(|e| e.live.as_ref())
            .map(|info| info.cwd.clone());
        let desired = match self_live_cwd {
            Some(live_cwd) => {
                crate::name::canonical_name_or_id_fallback(display_name.as_deref(), &live_cwd, id)
            }
            None => {
                let mut probe = profile;
                probe.display_name = display_name.clone();
                probe.canonical_name_when_live()
            }
        };
        let outcome = match self.decide_name_with_roster(&roster, id, &desired, Some(&current)) {
            // ★The commit result is not swallowed★: `get` · `roster()` · `rename` take the profile lock **separately**, so another connection's
            //   `DeleteProfile` slipping in makes the commit return false; reporting success would send Ack + list broadcast for a nonexistent agent
            //   (the gate serializes only name allocations — deletion does not take it).
            NameDecision::Free => {
                if self
                    .profiles
                    .try_rename(id, display_name)
                    .map_err(PtyError::Store)?
                {
                    RenameOutcome::Renamed(desired)
                } else {
                    RenameOutcome::NotFound
                }
            }
            NameDecision::KeepCurrent => RenameOutcome::Unchanged(current),
            NameDecision::Suffixed(assigned) => {
                if self
                    .profiles
                    .try_rename(id, Some(assigned.clone()))
                    .map_err(PtyError::Store)?
                {
                    RenameOutcome::Renamed(assigned)
                } else {
                    RenameOutcome::NotFound
                }
            }
            NameDecision::Exhausted => {
                tracing::warn!(
                    agent = %id,
                    base = %desired,
                    "suffix space exhausted — rename refused (name unchanged)"
                );
                RenameOutcome::Exhausted
            }
        };
        Ok(outcome)
    }

    /// Acquires the allocation gate. ★Ignores poison★: this Mutex wraps `()` and **protects no state**, and `expect` would let one unrelated
    /// panic block creation, rename and spawn until restart. Holders are outside the containment marker, so production ends that panic first —
    /// only hook-less test builds use this tolerance (ADR-0292).
    pub(super) fn lock_name_allocation(&self) -> std::sync::MutexGuard<'_, ()> {
        sync::lock(&self.name_allocation)
    }

    /// ★The name decision table (ADR-0120 uniqueness · ADR-0123 numbering) — call only while holding the gate★.
    ///
    /// `self_id` is **excluded** from observation; `current` = the roster's current canonical name for this agent (`None` for a new registration).
    /// The order is the contract: 3) **nobody** has `desired` → `Free` (family is irrelevant; checking family first would silently not give a free
    /// requested name); 4a) someone else has it and `current` is in the `desired` family → `KeepCurrent` (a re-request must not burn a number or
    /// drop to a lower one — name = mail address, ADR-0116); 4b) otherwise → `Suffixed` with a free number of the family.
    /// ★It **receives** the roster snapshot★ — the caller also checks the total cap (and a rename reads its current name) with it in the same
    /// gate section; taking it twice splits worlds and doubles the lookup cost.
    // ADR-0120
    fn decide_name_with_roster(
        &self,
        roster: &[RosterEntry],
        self_id: AgentId,
        desired: &str,
        current: Option<&str>,
    ) -> NameDecision {
        // ★Two separate axes★: `taken_exact` (someone else uses that string — whether to suffix) and the family number set (which number). Mixed, `bob` looks taken when only `bob(1)` exists, or a literal
        //   `bob(0)` looks like it occupied `bob`.
        let mut taken_exact = false;
        let mut used: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
        for entry in roster {
            if entry.id == self_id {
                continue;
            }
            match classify_name(desired, &entry.canonical_name) {
                Some(NameKind::Exact) => taken_exact = true,
                Some(NameKind::Suffixed(n)) => {
                    used.insert(n);
                }
                None => {}
            }
        }
        if !taken_exact {
            return NameDecision::Free;
        }
        if let Some(current) = current {
            if classify_name(desired, current).is_some() {
                return NameDecision::KeepCurrent;
            }
        }
        match pick_suffix(&used) {
            Some(n) => NameDecision::Suffixed(format!("{desired}({n})")),
            None => NameDecision::Exhausted,
        }
    }

    /// The point where spawn adds a profile **not in the roster** — called by the launch body ([`Self::open_reserved`], before launch
    /// preprocessing, so preprocessing always reads an entry that is in the roster) and by a pending entry (`manager/preparing.rs`
    /// `enter_pending`, before its row; its open later finds the id present). Present = does nothing (updates: [`Self::register_for_spawn`]).
    /// `entry` picks the registry entry. Returns = whether it added.
    ///
    /// ★The launch material is checked on the caller's copy **before** the add — a block adds nothing★ (a create path
    ///   checks before it creates): a block after the add would leave in the roster an entry that cannot start, which
    ///   the caller then has to wake or delete by the id its answer names. A block on the re-check after the add can
    ///   still happen (partial success). That check runs in `scope` — the launch's one scope, or the pending entry's own (one per
    ///   launch attempt).
    ///
    /// ★★Uniqueness · the cap apply **only to new registrations** — epoch replacement is not a rename (ADR-0115 §Impact · ADR-0007)★★:
    /// restart / restore (`restore_all` · `restore_one`) / reactivation (`activate_profile`) / `resume_no_fallback` replace the map entry of
    /// the same AgentId; whether the id is already in the roster tells them apart (an ad-hoc spawn — a profile the connection made on the
    /// spot, wire `SpawnByCwd` · smoke bin — has an id not in it → new registration).
    /// ★`upsert_preserving_hierarchy` keeps the live `display_name`★, so planting the override only on the new branch is safe; a leak needs both
    /// removed together (`epoch_replacement_never_renames_an_existing_agent`). ★Restore path cost★: boot restore calls this per agent; checking
    /// would pay a full scan + canonicalize per asleep agent inside the gate.
    /// ★An absent id is registered only for an entry that makes new agents ([`Entry::registers_new`])★: a wake holds a copy of an agent
    /// that was on the roster, so absent means deleted meanwhile — registering the copy would bring the agent back and start it.
    /// ★`Err` = deleted meanwhile (a wake) · launch block · roster cap · suffix exhausted · (`Entry::AdHoc`) save refusal/failure ·
    /// (`Entry::Create`) save refusal/failure or its guard refusing ([`PtyError::LaunchRaced`], nothing inserted)★ — the spawn aborts (no
    /// duplicate name; roster unchanged on save `Err`).
    // ADR-0115
    // ADR-0291 R17 (E3)
    // ADR-0319
    // TRD S25 §1-5 (ga) 1 ②
    pub(super) fn ensure_registered(
        &self,
        scope: &LaunchScope,
        profile: &AgentProfile,
        entry: Entry,
        call: &CallCtx,
    ) -> Result<bool, PtyError> {
        // An existing id has no name allocation at all, so the gate is not taken. Between 「is it there」 and 「insert」 this id's spawn
        //   reservation covers — two spawns of the same id never come here together.
        if self.profiles.get(profile.id).is_some() {
            return Ok(false);
        }
        if !entry.registers_new() {
            return Err(profile_vanished_mid_spawn(profile.id, "spawn registration"));
        }
        // **Before** taking the name-assignment gate — the check is called holding no manager lock (asset-library lock → manager lock, one
        //   direction).
        self.check_before_create(scope, profile, call)?;
        let mut fresh = profile.clone();
        fresh.display_name = normalize_display_name(fresh.display_name.take());
        let _gate = self.lock_name_allocation();
        // ★The cap is checked here too★: this is **the new-registration point of ad-hoc spawn**; empty, the roster could grow without bound bypassing `try_create_agent` (the "total" cap would be false).
        let roster = self.roster();
        check_roster_capacity(&roster)?;
        let desired = fresh.canonical_name_when_live();
        fresh.display_name = Some(self.assign_new_name(&roster, fresh.id, desired)?);
        // ADR-0490: a create's guard refusing means its presets changed under it — nothing inserted; it builds again.
        if !entry
            .upsert_preserving_hierarchy(&self.profiles, fresh)
            .map_err(PtyError::Store)?
        {
            return Err(PtyError::LaunchRaced);
        }
        Ok(true)
    }

    /// The point where spawn merges the caller copy into the roster — fields whose author is the runtime keep the roster value
    /// (`merge_preserving_live`). `entry` picks the registry entry. Called by the launch body ([`Self::open_reserved`], after launch
    /// preprocessing) and by a pending entry (`manager/preparing.rs` `enter_pending`, with no preprocessing — no process starts from it,
    /// and its open preprocesses the merged roster values before anything is launched).
    ///
    /// ★Never inserts an absent id★ — new registration was finished by [`Self::ensure_registered`] before preprocessing, so absent here means
    ///   deleted in between. Not called for a just-inserted id — the inserted value is that copy, so there is nothing to merge.
    /// Command · env are the fields this merge moves from the copy to the roster — on the launch body's path it is reached only when launch
    /// preprocessing found them equal to the checked values.
    /// ★Err = deleted in between · (every entry but `Entry::Internal`) save refusal · failure★ — the spawn aborts on that Err. A copy that changes nothing in the
    /// roster has nothing to save, so a store that cannot be written does not refuse that launch here.
    // ADR-0115
    // ADR-0291 R17 (E3)
    pub(super) fn register_for_spawn(
        &self,
        profile: &AgentProfile,
        entry: Entry,
    ) -> Result<(), PtyError> {
        // ★★「Is it there」 and 「write」 in **one critical section** — do not revert to two calls★★: split, a `DeleteProfile` in between is
        //   ignored and **the profile comes back to life after the deletion was reported** (even its child launches). So
        //   [`ProfileRegistry::update_preserving_hierarchy`] decides existence inside the lock and this only branches on it.
        // ★`false` = deleted in the meantime → **cut the spawn**★: falling to new registration would be that resurrection, and going on would
        //   put a session without a profile on the roster. ★Same disposition as the later `profile_vanished_mid_spawn` checks, different time★ —
        //   those catch a deletion **after** the marker settles, this one before; neither replaces the other.
        if entry
            .update_preserving_hierarchy(&self.profiles, profile.clone())
            .map_err(PtyError::Store)?
        {
            Ok(())
        } else {
            Err(profile_vanished_mid_spawn(profile.id, "spawn registration"))
        }
    }
}
