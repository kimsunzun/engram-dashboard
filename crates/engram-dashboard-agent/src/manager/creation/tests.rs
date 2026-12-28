use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::super::tests::{
    agent_profile, bare_manager, capacity_manager, create, fill_roster_to, name_of,
    put_live_session_at, renamed_ok, scripted_manager, NoopStatus,
};
use super::*;
use crate::backend::InputEncoder;
use crate::output_core::{OutputCore, TurnWiring};
use crate::session::AgentSession;
use crate::transport::AgentTransport;
use crate::types::{
    BackendCaps, ControlCaps, InputCaps, InputEvent, ModelCaps, OutputCaps, SessionCaps,
    TransportCaps,
};

impl AgentManager {
    /// The two registration steps of a spawn (insert if absent · merge the copy if the id existed) — launch preprocessing runs between them in production.
    fn register_like_spawn(&self, profile: &AgentProfile) -> Result<(), PtyError> {
        if self.ensure_registered(
            &LaunchScope::default(),
            profile,
            Entry::AdHoc,
            &CallCtx::capped(),
        )? {
            return Ok(());
        }
        self.register_for_spawn(profile, Entry::AdHoc)
    }
}

// ── Runaway backstop (total roster cap) ──────────────────────────────────────────────────

/// ★The cap is at **the place where registration commits**, not the entry★ — any entry gets the same answer; the two paths that leaked at the entry (desktop CreateProfile · ad-hoc spawn registration) are looked at together.
#[test]
fn both_registration_paths_refuse_a_new_agent_at_the_ceiling() {
    let manager = capacity_manager();
    fill_roster_to(&manager, MAX_ROSTER_SIZE - 1);

    // The last slot passes — the boundary closes not "near" but exactly at the cap.
    let last = manager
        .try_create_agent(agent_profile("C:/last", Some("last-one")))
        .expect("below the cap passes");
    assert_eq!(manager.roster().len(), MAX_ROSTER_SIZE);

    let err = manager
        .try_create_agent(agent_profile("C:/over", Some("one-too-many")))
        .expect_err("a registration over the cap is refused");
    assert!(
        matches!(
            err,
            PtyError::RosterFull {
                current: MAX_ROSTER_SIZE,
                limit: MAX_ROSTER_SIZE
            }
        ),
        "must be a dedicated signal **distinct** from name space exhaustion (the caller has different things to do): {err}"
    );

    // The new-registration path of ad-hoc spawn gives the same answer — if this side were open, "total" would be false.
    let err = manager
        .ensure_registered(
            &LaunchScope::default(),
            &agent_profile("C:/adhoc", Some("adhoc")),
            Entry::AdHoc,
            &CallCtx::capped(),
        )
        .expect_err("ad-hoc new registration is also refused");
    assert!(matches!(err, PtyError::RosterFull { .. }), "{err}");
    assert_eq!(
        manager.roster().len(),
        MAX_ROSTER_SIZE,
        "a refused registration does not grow the roster"
    );

    // ★Existing agents are not hostages★: re-registration of the same id (restore · respawn) and rename keep working even at the cap.
    assert!(
        !manager
            .ensure_registered(
                &LaunchScope::default(),
                &last,
                Entry::Caller,
                &CallCtx::capped()
            )
            .expect("an existing id passes without insertion — the cap does not apply"),
        "answers that it inserted an existing id"
    );
    manager
        .register_for_spawn(&last, Entry::Caller)
        .expect("re-registration of an existing id is unrelated to the cap");
    assert!(
        renamed_ok(
            manager
                .try_rename_agent(last.id, Some("still-renameable".into()))
                .expect("save succeeds")
        ),
        "if the cap froze the roster, recovery itself would become impossible"
    );
}

/// ADR-0490 · ADR-0400 decision 18: a create's registration asks its guard inside the registry lock with the
/// registry's "Preset attached to new agents" — after a path rewrite of the setting, a guard holding the old value
/// refuses: `LaunchRaced`, nothing inserted; holding the value now there, it inserts.
#[test]
fn a_creates_registration_inserts_only_while_its_guard_holds_the_registry_setting() {
    use crate::profile::NewAgentPreset;
    use crate::profile_edit::{PresetPathRename, ProfileEditPort};

    let manager = capacity_manager();
    let old = NewAgentPreset::Path("old/P.yaml".into());
    manager.try_set_new_agent_preset(old.clone()).unwrap();
    manager
        .rewrite_preset_paths(&[PresetPathRename {
            from: "old/P.yaml".into(),
            to: "new/P.yaml".into(),
        }])
        .unwrap();
    let profile = agent_profile("C:/create", Some("create"));

    let stale = |now: &NewAgentPreset| *now == old;
    let err = manager
        .ensure_registered(
            &LaunchScope::default(),
            &profile,
            Entry::Create(&stale),
            &launch_budget(),
        )
        .expect_err("the setting moved under the create");
    assert!(matches!(err, PtyError::LaunchRaced), "{err}");
    assert!(
        manager.profiles.get(profile.id).is_none(),
        "nothing inserted"
    );

    let now = NewAgentPreset::Path("new/P.yaml".into());
    let holds = |setting: &NewAgentPreset| *setting == now;
    assert!(manager
        .ensure_registered(
            &LaunchScope::default(),
            &profile,
            Entry::Create(&holds),
            &launch_budget(),
        )
        .expect("inserts"));
    assert!(manager.profiles.get(profile.id).is_some());
}

/// ★The check and the commit are the same critical section★ — no window where concurrent registrations each observe below the cap and all commit together.
#[test]
fn concurrent_registrations_cannot_all_slip_through_the_last_slot() {
    let manager = Arc::new(capacity_manager());
    fill_roster_to(&manager, MAX_ROSTER_SIZE - 1);

    // There is one slot left but eight try to register at the same time.
    let winners = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    std::thread::scope(|s| {
        for i in 0..8 {
            let manager = Arc::clone(&manager);
            let winners = Arc::clone(&winners);
            s.spawn(move || {
                if manager
                    .try_create_agent(agent_profile(&format!("C:/racer/{i}"), Some("racer")))
                    .is_ok()
                {
                    winners.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    assert_eq!(
        winners.load(Ordering::SeqCst),
        1,
        "with one free slot exactly one must pass"
    );
    assert_eq!(manager.roster().len(), MAX_ROSTER_SIZE);
}

fn name_of_in_roster(manager: &AgentManager, id: AgentId) -> String {
    manager
        .roster()
        .into_iter()
        .find(|e| e.id == id)
        .expect("must be in the roster")
        .canonical_name
}

#[test]
fn creating_a_colliding_name_gets_the_next_free_suffix() {
    let manager = bare_manager();
    let a = create(&manager, "C:/x", Some("bob"));
    assert_eq!(a.canonical_name_when_live(), "bob", "the first one as is");
    let b = create(&manager, "C:/x", Some("bob"));
    assert_eq!(b.canonical_name_when_live(), "bob(1)");
    let c = create(&manager, "C:/x", Some("bob"));
    assert_eq!(
        c.canonical_name_when_live(),
        "bob(2)",
        "the number is the current family max + 1"
    );
}

#[test]
fn a_suffix_number_is_reused_once_nothing_holds_it() {
    // ★Safety ground★: profile deletion runs the messaging cleanup hook (connection_core DeleteProfile), so a reissued name does not inherit the old owner's parked mail or open contracts.
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob"));
    let one = create(&manager, "C:/x", Some("bob"));
    assert_eq!(one.canonical_name_when_live(), "bob(1)");
    manager.try_delete_agent(one.id).expect("save succeeds");
    let again = create(&manager, "C:/x", Some("bob"));
    assert_eq!(
        again.canonical_name_when_live(),
        "bob(1)",
        "if nobody holds that number, it is (1) again"
    );
}

#[test]
fn renaming_into_an_existing_name_gets_a_suffix_but_self_rename_does_not() {
    let manager = bare_manager();
    let bob = create(&manager, "C:/x", Some("bob"));
    let alice = create(&manager, "C:/y", Some("alice"));

    assert!(renamed_ok(
        manager
            .try_rename_agent(alice.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(
        name_of(&manager, alice.id),
        "bob(1)",
        "renaming to someone else's name attaches a suffix"
    );
    assert!(renamed_ok(
        manager
            .try_rename_agent(bob.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(
        name_of(&manager, bob.id),
        "bob",
        "if re-settling its own name attached a suffix, the number would grow with every rename"
    );
}

#[test]
fn repeating_a_rename_request_does_not_burn_a_new_number() {
    // ★No upstream guard★: the frontend's "value unchanged" guard does not catch the re-request because the current name is `bob(1)`,
    //   and the LLM `RenameProfile` has no guard.
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob"));
    let alice = create(&manager, "C:/y", Some("alice"));

    assert!(renamed_ok(
        manager
            .try_rename_agent(alice.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, alice.id), "bob(1)");
    assert!(
        renamed_ok(
            manager
                .try_rename_agent(alice.id, Some("bob".into()))
                .expect("save succeeds")
        ),
        "a re-request is reported as success (no-op), not a failure"
    );
    assert_eq!(
        name_of(&manager, alice.id),
        "bob(1)",
        "does not burn a number"
    );
    assert!(renamed_ok(
        manager
            .try_rename_agent(alice.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, alice.id), "bob(1)");
    assert!(
        !manager
            .roster()
            .iter()
            .any(|e| e.canonical_name == "bob(2)"),
        "a re-request must not create a new number: {:?}",
        manager.roster()
    );

    let filler = create(&manager, "C:/f", Some("bob"));
    assert_eq!(filler.canonical_name_when_live(), "bob(2)");
    let carol = create(&manager, "C:/c", Some("carol"));
    assert!(renamed_ok(
        manager
            .try_rename_agent(carol.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, carol.id), "bob(3)");
    manager.try_delete_agent(filler.id).expect("save succeeds");
    assert!(
        renamed_ok(
            manager
                .try_rename_agent(carol.id, Some("bob".into()))
                .expect("save succeeds")
        ),
        "the same request resubmitted"
    );
    assert_eq!(
        name_of(&manager, carol.id),
        "bob(3)",
        "a re-request does not drag it down to a free lower number (name = address would waver)"
    );
}

#[test]
fn clearing_an_override_into_a_collision_suffixes_and_is_idempotent() {
    let manager = bare_manager();
    let a = create(&manager, "C:/shared", None);
    assert_eq!(
        a.canonical_name_when_live(),
        "shared",
        "without an override, derived from the cwd basename (the premise of this test)"
    );
    let b = create(&manager, "C:/shared", Some("bee"));
    assert_eq!(b.canonical_name_when_live(), "bee");

    assert!(renamed_ok(
        manager.try_rename_agent(b.id, None).expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, b.id), "shared(1)");
    assert_eq!(
        manager.agent_snapshot(b.id).unwrap().display_name,
        Some("shared(1)".to_string()),
        "a conflicting clear does not remove the override (removing it would make same names)"
    );
    assert!(renamed_ok(
        manager.try_rename_agent(b.id, None).expect("save succeeds")
    ));
    assert_eq!(
        name_of(&manager, b.id),
        "shared(1)",
        "a clear re-request is idempotent too"
    );
    assert_eq!(name_of(&manager, a.id), "shared");
}

#[test]
fn a_literal_zero_suffix_does_not_occupy_the_unsuffixed_name() {
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob(0)"));

    let plain = create(&manager, "C:/y", Some("bob"));
    assert_eq!(
        plain.canonical_name_when_live(),
        "bob",
        "a literal bob(0) does not occupy the unsuffixed bob"
    );
    let next = create(&manager, "C:/z", Some("bob"));
    assert_eq!(next.canonical_name_when_live(), "bob(1)");
}

#[test]
fn the_requested_name_is_the_base_verbatim() {
    let manager = bare_manager();
    let one = create(&manager, "C:/x", Some("bob(1)"));
    assert_eq!(
        one.canonical_name_when_live(),
        "bob(1)",
        "if free, the requested name as is (no reinterpretation as a family)"
    );
    let plain = create(&manager, "C:/y", Some("bob"));
    assert_eq!(
        plain.canonical_name_when_live(),
        "bob",
        "if bob(1) existing made bob unusable, the path of reclaiming names by deletion would be blocked"
    );
    let nested = create(&manager, "C:/z", Some("bob(1)"));
    assert_eq!(nested.canonical_name_when_live(), "bob(1)(1)");
    let bob2 = create(&manager, "C:/w", Some("bob"));
    assert_eq!(
        bob2.canonical_name_when_live(),
        "bob(2)",
        "the bob family max is only the 1 of bob(1) (bob(1)(1) is not in the family)"
    );
    let nested2 = create(&manager, "C:/v", Some("bob(1)"));
    assert_eq!(nested2.canonical_name_when_live(), "bob(1)(2)");
}

#[test]
fn a_saturated_family_falls_back_to_the_lowest_free_number() {
    // ★Saturation is not theory★: `name(4294967295)` is an ordinary state one UI rename can make.
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob"));
    create(&manager, "C:/y", Some("bob(4294967295)"));

    let first = create(&manager, "C:/z", Some("bob"));
    assert_eq!(
        first.canonical_name_when_live(),
        "bob(1)",
        "even when saturated it gives a free number (refusing would block the whole family permanently)"
    );
    let second = create(&manager, "C:/w", Some("bob"));
    assert_eq!(second.canonical_name_when_live(), "bob(2)");

    let carol = create(&manager, "C:/c", Some("carol"));
    assert!(renamed_ok(
        manager
            .try_rename_agent(carol.id, Some("bob".into()))
            .expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, carol.id), "bob(3)");

    // ★The gate was not poisoned★ — unrelated name allocations keep working.
    let fine = create(&manager, "C:/ok", Some("dave"));
    assert_eq!(fine.canonical_name_when_live(), "dave");
}

#[test]
fn pick_suffix_walks_up_then_fills_the_lowest_hole_only_when_saturated() {
    use std::collections::BTreeSet;
    let set = |v: &[u32]| -> BTreeSet<u32> { v.iter().copied().collect() };

    assert_eq!(pick_suffix(&set(&[])), Some(1));
    assert_eq!(pick_suffix(&set(&[1, 2])), Some(3));
    assert_eq!(
        pick_suffix(&set(&[2])),
        Some(3),
        "even with a hole (1), it does not go down unless saturated"
    );
    assert_eq!(pick_suffix(&set(&[u32::MAX])), Some(1));
    assert_eq!(pick_suffix(&set(&[1, u32::MAX])), Some(2));
    assert_eq!(pick_suffix(&set(&[1, 2, 3, u32::MAX])), Some(4));
    assert_eq!(
        pick_suffix(&set(&[2, u32::MAX])),
        Some(1),
        "the saturation branch uses the lowest hole"
    );
    // ★`None` (the whole family occupied) is not sealed★ — an input filling all of 1..=u32::MAX cannot be made.
}

#[test]
fn epoch_replacement_never_renames_an_existing_agent() {
    let manager = bare_manager();
    let bob = create(&manager, "C:/x", Some("bob"));

    let newcomer = agent_profile("C:/x", Some("bob"));
    manager
        .register_like_spawn(&newcomer)
        .expect("new registration succeeds");
    assert_eq!(
        name_of(&manager, newcomer.id),
        "bob(1)",
        "an id not in the roster = new registration → suffix"
    );

    manager
        .register_like_spawn(&bob)
        .expect("re-registration succeeds");
    assert_eq!(
        name_of(&manager, bob.id),
        "bob",
        "a restart must not change the name"
    );
    manager
        .register_like_spawn(&newcomer)
        .expect("re-registration succeeds");
    assert_eq!(
        name_of(&manager, newcomer.id),
        "bob(1)",
        "re-registration does not accumulate suffixes"
    );

    let third = create(&manager, "C:/x", Some("bob"));
    assert_eq!(third.canonical_name_when_live(), "bob(2)");

    // ★★Stale snapshot re-registration — a real regression scenario★★: rename in the tree while live → a later restart re-registers with **the pre-rename snapshot** whose old name **another agent took** meanwhile; a
    //   new-registration check would call it a collision and rename the agent wrongly.
    let agent = create(&manager, "C:/stale", Some("was-here"));
    let stale_snapshot = agent.clone();
    assert!(renamed_ok(
        manager
            .try_rename_agent(agent.id, Some("renamed".into()))
            .expect("save succeeds")
    ));
    assert_eq!(name_of(&manager, agent.id), "renamed");
    let squatter = create(&manager, "C:/squat", Some("was-here"));
    assert_eq!(squatter.canonical_name_when_live(), "was-here");
    manager
        .register_like_spawn(&stale_snapshot)
        .expect("re-registration succeeds");
    assert_eq!(
        name_of(&manager, agent.id),
        "renamed",
        "a restart must not make a rename decision with the stale snapshot's old name"
    );
    assert_eq!(
        name_of(&manager, squatter.id),
        "was-here",
        "a restart does not touch someone else's name either"
    );
}

#[test]
fn renaming_into_a_freed_name_actually_takes_it() {
    let manager = bare_manager();
    let first = create(&manager, "C:/x", Some("bob"));
    let second = create(&manager, "C:/y", Some("bob"));
    assert_eq!(second.canonical_name_when_live(), "bob(1)");

    manager.try_delete_agent(first.id).expect("save succeeds");
    let out = manager
        .try_rename_agent(second.id, Some("bob".into()))
        .expect("save succeeds");
    assert_eq!(
        out,
        RenameOutcome::Renamed("bob".to_string()),
        "a request for a free name must be settled (reporting unchanged success is false)"
    );
    assert_eq!(name_of(&manager, second.id), "bob");
}

#[test]
fn clearing_an_override_works_once_the_derived_name_is_free() {
    let manager = bare_manager();
    let holder = create(&manager, "C:/shared", None);
    assert_eq!(holder.canonical_name_when_live(), "shared");
    let b = create(&manager, "C:/shared", Some("bee"));
    assert!(renamed_ok(
        manager.try_rename_agent(b.id, None).expect("save succeeds")
    ));
    assert_eq!(
        name_of(&manager, b.id),
        "shared(1)",
        "the suffix stays while in conflict"
    );

    manager.try_delete_agent(holder.id).expect("save succeeds");
    let out = manager.try_rename_agent(b.id, None).expect("save succeeds");
    assert_eq!(out, RenameOutcome::Renamed("shared".to_string()));
    assert_eq!(
        manager.agent_snapshot(b.id).unwrap().display_name,
        None,
        "once clearing became possible, the override must actually be removed"
    );
    assert_eq!(name_of(&manager, b.id), "shared");
}

#[test]
fn rename_failures_are_distinguishable_from_each_other() {
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob"));
    let alice = create(&manager, "C:/y", Some("alice"));

    assert_eq!(
        manager
            .try_rename_agent(AgentId::new_v4(), Some("bob".into()))
            .expect("save succeeds"),
        RenameOutcome::NotFound,
        "a missing id is NotFound (not a name problem)"
    );
    assert_eq!(
        manager
            .try_rename_agent(alice.id, Some("bob".into()))
            .expect("save succeeds"),
        RenameOutcome::Renamed("bob(1)".to_string()),
        "settling reports the settled name with it"
    );
    assert_eq!(
        manager
            .try_rename_agent(alice.id, Some("bob".into()))
            .expect("save succeeds"),
        RenameOutcome::Unchanged("bob(1)".to_string()),
        "an idempotent re-request is told apart as unchanged"
    );
}

#[test]
fn a_live_agents_own_name_is_read_from_the_roster_not_re_derived() {
    let manager = bare_manager();
    create(&manager, "C:/x", Some("bob"));
    let x = create(&manager, "C:/somewhere/zeta", None);
    // Creation pins the name — the no-override state where the two axes split is made by clearing the name.
    assert!(renamed_ok(
        manager.try_rename_agent(x.id, None).expect("save succeeds")
    ));
    let stored = manager.agent_snapshot(x.id).unwrap();
    assert_eq!(stored.display_name, None);
    assert_eq!(
        stored.canonical_name_when_live(),
        "zeta",
        "profile derivation axis"
    );
    put_live_session_at(&manager, x.id, "C:/live/bob(1)");
    assert_eq!(name_of_in_roster(&manager, x.id), "bob(1)", "roster axis");

    let out = manager
        .try_rename_agent(x.id, Some("bob".into()))
        .expect("save succeeds");
    assert_eq!(
        out,
        RenameOutcome::Unchanged("bob(1)".to_string()),
        "it must decide with its own name as the roster says"
    );
    assert_eq!(
        manager.agent_snapshot(x.id).unwrap().display_name,
        None,
        "if unchanged, no new override is planted (planting one would be a silent rename)"
    );
}

#[test]
fn every_name_gate_entrance_stores_the_override_without_edge_whitespace() {
    let manager = bare_manager();

    let created = create(&manager, "C:/x", Some("  bob  "));
    assert_eq!(
        created.display_name,
        Some("bob".to_string()),
        "normalized starting from the value the creation response carries"
    );
    assert_eq!(
        manager.agent_snapshot(created.id).unwrap().display_name,
        Some("bob".to_string()),
        "the value stored in the roster must also be the same"
    );

    let renamed = create(&manager, "C:/y", Some("carol"));
    assert!(renamed_ok(
        manager
            .try_rename_agent(renamed.id, Some("\tdave\n".into()))
            .expect("save succeeds")
    ));
    assert_eq!(
        manager.agent_snapshot(renamed.id).unwrap().display_name,
        Some("dave".to_string()),
        "rename path (including tabs · newlines)"
    );

    let spawned = agent_profile("C:/z", Some(" erin "));
    manager
        .register_like_spawn(&spawned)
        .expect("new registration succeeds");
    assert_eq!(
        manager.agent_snapshot(spawned.id).unwrap().display_name,
        Some("erin".to_string()),
        "new registration path"
    );
}

#[test]
fn a_whitespace_only_override_is_stored_as_no_override() {
    // A whitespace-only override is already ignored by the derivation functions (no empty labels), which rescues only **the display**; a useless string remains in the roster.
    let manager = bare_manager();

    let blank = create(&manager, "C:/blankdir", Some("   "));
    assert_eq!(
        blank.display_name,
        Some("blankdir".to_string()),
        "a request leaving only whitespace is not a name request — the cwd-derived name is pinned (name pinned)"
    );
    assert_eq!(name_of(&manager, blank.id), "blankdir");

    let named = create(&manager, "C:/otherdir", Some("zoe"));
    assert!(renamed_ok(
        manager
            .try_rename_agent(named.id, Some(" ".into()))
            .expect("save succeeds")
    ));
    assert_eq!(
        manager.agent_snapshot(named.id).unwrap().display_name,
        None,
        "a whitespace-only request on the rename path = clearing the override"
    );
    assert_eq!(name_of(&manager, named.id), "otherdir");
}

#[test]
fn interior_whitespace_is_part_of_the_name() {
    let manager = bare_manager();
    let a = create(&manager, "C:/x", Some("  bob smith  "));
    assert_eq!(a.display_name, Some("bob smith".to_string()));
    assert_eq!(name_of(&manager, a.id), "bob smith");
}

#[test]
fn renaming_to_a_padded_form_of_the_current_name_burns_no_number() {
    let manager = bare_manager();
    let bob = create(&manager, "C:/a", Some("bob"));

    assert_eq!(
        manager
            .try_rename_agent(bob.id, Some("  bob  ".into()))
            .expect("save succeeds"),
        RenameOutcome::Renamed("bob".to_string()),
        "the request is a `bob` request, so the name does not change"
    );
    assert_eq!(name_of(&manager, bob.id), "bob");
    assert_eq!(
        manager.agent_snapshot(bob.id).unwrap().display_name,
        Some("bob".to_string())
    );
    let next = create(&manager, "C:/b", Some("bob"));
    assert_eq!(
        next.canonical_name_when_live(),
        "bob(1)",
        "if the padded rename had freed bob, two same-named entries would sit here"
    );
}

#[test]
fn a_padded_request_for_a_taken_name_gets_the_suffixed_form() {
    let manager = bare_manager();
    create(&manager, "C:/h", Some("bob"));

    let other = create(&manager, "C:/o", Some("  bob  "));
    assert_eq!(
        other.display_name,
        Some("bob(1)".to_string()),
        "a padded request also goes into the suffix family"
    );
    assert_eq!(name_of(&manager, other.id), "bob(1)");

    assert_eq!(
        manager
            .try_rename_agent(other.id, Some(" bob ".into()))
            .expect("save succeeds"),
        RenameOutcome::Unchanged("bob(1)".to_string())
    );
    let third = create(&manager, "C:/t", Some("bob"));
    assert_eq!(
        third.canonical_name_when_live(),
        "bob(2)",
        "if the re-request had burned a number, this would become bob(3)"
    );
}

/// ★Why the hook point is `capabilities()`★: `roster()` → `list_agents()` → `agent_info()` calls it per session — the only injection point for arbitrary code **during the observation** of `try_rename_agent`, so
///   "the profile disappears right before commit" is reproduced deterministically without threads or timing.
struct HookedTransport {
    hook: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl AgentTransport for HookedTransport {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
        Ok(())
    }
    fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {}
    fn capabilities(&self) -> TransportCaps {
        if let Some(h) = self.hook.lock().expect("hook poisoned").take() {
            h();
        }
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: true,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: false,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

fn put_live_session_with(
    manager: &AgentManager,
    id: AgentId,
    cwd: &str,
    transport: Box<dyn AgentTransport>,
) {
    let core = Arc::new(OutputCore::new(
        id,
        0,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from(cwd),
        0,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        BackendCaps {
            session: SessionCaps {
                resume: false,
                snapshot: false,
                cwd_env: false,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        },
        InputEncoder::Raw,
        true,
        core,
        transport,
    ));
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, session);
}

#[test]
fn a_delete_landing_mid_rename_reports_not_found_not_success() {
    let manager = bare_manager();
    let victim = create(&manager, "C:/victim", Some("before"));
    let vid = victim.id;

    let profiles = Arc::clone(&manager.profiles);
    put_live_session_with(
        &manager,
        vid,
        "C:/live/victim",
        Box::new(HookedTransport {
            hook: Mutex::new(Some(Box::new(move || {
                profiles.try_remove(vid).expect("save succeeds")
            }))),
        }),
    );

    let out = manager
        .try_rename_agent(vid, Some("after".into()))
        .expect("save succeeds");
    assert_eq!(
        out,
        RenameOutcome::NotFound,
        "a commit that did not land must not be reported as success (Free branch)"
    );
    assert!(
        manager.agent_snapshot(vid).is_none(),
        "premise — the profile actually disappeared"
    );

    let holder = create(&manager, "C:/holder", Some("taken"));
    let victim2 = create(&manager, "C:/victim2", Some("other"));
    let vid2 = victim2.id;
    let profiles2 = Arc::clone(&manager.profiles);
    put_live_session_with(
        &manager,
        vid2,
        "C:/live/victim2",
        Box::new(HookedTransport {
            hook: Mutex::new(Some(Box::new(move || {
                profiles2.try_remove(vid2).expect("save succeeds")
            }))),
        }),
    );
    let out2 = manager
        .try_rename_agent(vid2, Some("taken".into()))
        .expect("save succeeds");
    assert_eq!(
        out2,
        RenameOutcome::NotFound,
        "the commit result of the suffix allocation branch must not be swallowed either"
    );
    assert!(manager.agent_snapshot(vid2).is_none());
    assert_eq!(
        name_of(&manager, holder.id),
        "taken",
        "a failed rename does not touch someone else's name"
    );
}

#[test]
fn clearing_an_override_predicts_the_name_from_the_live_axis() {
    let manager = bare_manager();
    let y = create(&manager, "C:/other", Some("q"));
    // X: override "x", profile-axis basename "p", live-axis basename "q" (= the side conflicting with Y).
    let x = create(&manager, "C:/prof/p", Some("x"));
    put_live_session_at(&manager, x.id, "C:/live/q");
    assert_eq!(
        name_of_in_roster(&manager, x.id),
        "x",
        "premise — the override is the name"
    );

    let out = manager.try_rename_agent(x.id, None).expect("save succeeds");
    assert_eq!(
        out,
        RenameOutcome::Renamed("q(1)".to_string()),
        "predicting with the profile axis ('p') misjudges Free and reports Renamed(\"p\")"
    );
    assert_eq!(
        name_of_in_roster(&manager, x.id),
        "q(1)",
        "it must be the suffixed name in the roster too"
    );
    assert_eq!(name_of_in_roster(&manager, y.id), "q", "Y's name unchanged");
    let roster = manager.roster();
    let unique: std::collections::BTreeSet<&String> =
        roster.iter().map(|e| &e.canonical_name).collect();
    assert_eq!(
        unique.len(),
        roster.len(),
        "no same-named entries must sit in the roster: {roster:?}"
    );
}

#[test]
fn clearing_an_override_predicts_with_the_live_derivation_not_the_dormant_one() {
    // This fixture makes the split of the two axes directly with `<temp>/.` — the raw basename is `"."`, and canonicalized it is
    //   the last segment of `<temp>`.
    let temp = std::env::temp_dir();
    let dotted = format!("{}/.", temp.to_string_lossy());
    let raw_base = crate::name::cwd_basename(&dotted);
    let canon_base = {
        let c = dunce::canonicalize(&dotted).expect("the temp directory exists");
        crate::name::cwd_basename(&c.to_string_lossy())
    };
    assert_ne!(
        raw_base, canon_base,
        "the premise of this test — the two axes must actually split"
    );

    let manager = bare_manager();
    let y = create(&manager, "C:/other", Some(&raw_base));
    let x = create(&manager, "C:/prof/whatever", Some("x"));
    put_live_session_at(&manager, x.id, &dotted);
    assert_eq!(
        name_of_in_roster(&manager, x.id),
        "x",
        "premise — the override is the name"
    );

    let out = manager.try_rename_agent(x.id, None).expect("save succeeds");
    assert_eq!(
        out,
        RenameOutcome::Renamed(format!("{raw_base}(1)")),
        "predicting with the asleep function sees the canonicalized name (free) and misjudges Free"
    );
    assert_eq!(name_of_in_roster(&manager, x.id), format!("{raw_base}(1)"));
    assert_eq!(name_of_in_roster(&manager, y.id), raw_base, "Y unchanged");
    let roster = manager.roster();
    let unique: std::collections::BTreeSet<&String> =
        roster.iter().map(|e| &e.canonical_name).collect();
    assert_eq!(
        unique.len(),
        roster.len(),
        "no same-named entries must sit in the roster: {roster:?}"
    );
}

#[test]
fn concurrent_creates_of_one_name_never_both_take_it() {
    // ★The overlap is made **by design** with a Barrier★ — without it threads flow sequentially and contention depends on disk latency. ★Still probabilistic★: the barrier aligns only the entry time; removing the gate
    //   fails almost always but may pass by luck. A deterministic seal needs a yield-seam at the allocation point (a separate decision).
    const THREADS: usize = 8;
    let manager = Arc::new(bare_manager());
    let start = Arc::new(std::sync::Barrier::new(THREADS));
    let names: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let m = Arc::clone(&manager);
                let start = Arc::clone(&start);
                scope.spawn(move || {
                    // Profile assembly is finished **before** the barrier so that only the allocation starts at the same time.
                    let p = agent_profile("C:/race", Some("bob"));
                    start.wait();
                    m.try_create_agent(p)
                        .expect("allocation succeeds")
                        .canonical_name_when_live()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let unique: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(
        unique.len(),
        THREADS,
        "concurrent allocations must receive different names (duplicate = uniqueness collapse): {names:?}"
    );
    let roster = manager.roster();
    assert_eq!(roster.len(), THREADS);
    let roster_unique: std::collections::BTreeSet<&String> =
        roster.iter().map(|e| &e.canonical_name).collect();
    assert_eq!(
        roster_unique.len(),
        THREADS,
        "no same-named entries must sit in the roster: {roster:?}"
    );
}

/// Confirms with a real process that the real spawn path really takes `ensure_registered` (the unit tests that go through `register_like_spawn` are not looking at dead code). Two `cmd.exe` are launched briefly and killed.
#[cfg(windows)]
#[test]
fn spawning_a_brand_new_agent_with_a_taken_name_gets_a_suffix() {
    let manager = bare_manager();
    let existing = create(
        &manager,
        &std::env::temp_dir().to_string_lossy(),
        Some("bob"),
    );
    let first = manager
        .spawn_agent(&existing, SpawnMode::Fresh)
        .expect("spawn of an existing agent")
        .into_started()
        .expect("this call actually launches (not a duplicate request)");
    assert_eq!(
        first.name, "bob",
        "launching an agent already in the roster is not a rename target"
    );

    let adhoc = agent_profile(&std::env::temp_dir().to_string_lossy(), Some("bob"));
    let second = manager
        .spawn_agent(&adhoc, SpawnMode::Fresh)
        .expect("ad-hoc spawn")
        .into_started()
        .expect("this call actually launches (not a duplicate request)");
    assert_eq!(
        second.name, "bob(1)",
        "a new-registration spawn gets a suffix"
    );

    manager.kill_agent(first.id).ok();
    manager.kill_agent(second.id).ok();
}

// ── `agent.new {presets}`'s conditional insert against a library change's agents pass (ADR-0400 decision 18) ──

/// A library change raises its change number, then rewrites agents through the profile-edit port, which takes the
/// registry lock. An insert asks its comparison inside that same lock: one that compared before the raise lands
/// before the pass and is rewritten by it; one that compares after the raise inserts nothing. The seam parks the
/// insert inside the registry lock while the change raises and calls its pass — either way no agent keeps the old
/// path.
#[test]
fn a_conditional_insert_is_rewritten_by_the_agents_pass_or_inserts_nothing() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::thread;

    use crate::profile::AttachedPreset;
    use crate::profile_edit::{PresetPathRename, ProfileEditPort};

    for compared_before_the_raise in [true, false] {
        let (manager, _store) = scripted_manager();
        let manager = Arc::new(manager);
        let number = Arc::new(AtomicU64::new(0));
        let (parked_tx, parked) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let mut profile = agent_profile("C:/work/new", Some("new"));
        profile.presets = vec![AttachedPreset {
            path: "old/P.yaml".to_owned(),
        }];
        let id = profile.id;
        let insert = {
            let (manager, number) = (Arc::clone(&manager), Arc::clone(&number));
            thread::spawn(move || {
                let still = |_: &NewAgentPreset| {
                    let before = number.load(Ordering::SeqCst) == 0;
                    parked_tx.send(()).unwrap();
                    release_rx.recv_timeout(Duration::from_secs(20)).unwrap();
                    let after = number.load(Ordering::SeqCst) == 0;
                    match compared_before_the_raise {
                        true => before,
                        false => after,
                    }
                };
                manager.try_create_agent_if(profile, still)
            })
        };
        parked.recv_timeout(Duration::from_secs(10)).unwrap();
        // The change: the raise, then the agents pass — which waits for the registry lock the insert holds.
        number.fetch_add(1, Ordering::SeqCst);
        let blocked = manager.profiles.lock_blocked();
        let pass = {
            let manager = Arc::clone(&manager);
            thread::spawn(move || {
                manager.rewrite_preset_paths(&[PresetPathRename {
                    from: "old/P.yaml".to_owned(),
                    to: "new/P.yaml".to_owned(),
                }])
            })
        };
        // The pass is parked at the registry lock before the insert's comparison returns.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while manager.profiles.lock_blocked() == blocked {
            assert!(
                std::time::Instant::now() < deadline,
                "the agents pass never waited on the registry lock"
            );
            thread::sleep(Duration::from_millis(2));
        }
        release.send(()).unwrap();
        let inserted = insert.join().unwrap().unwrap();
        let changed = pass.join().unwrap().unwrap().agents;
        match compared_before_the_raise {
            true => {
                assert!(inserted.is_some(), "inserted before the pass");
                assert_eq!(changed, vec![id], "and rewritten by it");
                let stored: Vec<String> = manager
                    .agent_snapshot(id)
                    .unwrap()
                    .presets
                    .into_iter()
                    .map(|attached| attached.path)
                    .collect();
                assert_eq!(stored, ["new/P.yaml"]);
            }
            false => {
                assert!(inserted.is_none(), "the raised number inserts nothing");
                assert!(changed.is_empty());
                assert!(manager.agent_snapshot(id).is_none());
            }
        }
    }
}
