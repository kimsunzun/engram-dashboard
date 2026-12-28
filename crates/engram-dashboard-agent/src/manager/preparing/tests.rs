use uuid::Uuid;

use super::super::tests::{claude_profile_that_cannot_launch, scripted_manager};
use super::*;
use crate::profile::scripted_store::FAILURES;
use crate::session_id::SessionId;

/// Enters a pending launch of `profile` with the test harness its command names — `enter_pending` is reached directly, so no adapter runs.
fn enter_pending_as(
    manager: &AgentManager,
    profile: &AgentProfile,
    mode: SpawnMode,
    entry: Entry,
) -> Result<AgentInfo, PtyError> {
    manager.enter_pending(
        crate::backend::stand_in::harness_for(&profile.command).expect("a test harness"),
        profile,
        mode,
        entry,
        LaunchOrigin::Screen,
        crate::runtime::snapshot::RuntimeKey::new("test-plugin", "test-adapter").unwrap(),
        &launch_budget(),
    )
}

/// A launch that waits for its adapter clears the stored session id only when it is published, with no caller left to refuse — so a
/// store that cannot be written refuses it at its entry, though the registration has nothing to save.
// ADR-0291 R17 (E3)
#[test]
fn a_pending_fresh_launch_with_an_id_to_clear_is_refused_by_a_store_that_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let mut profile = claude_profile_that_cannot_launch();
        profile.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
        manager.profiles.upsert(profile.clone());
        store.set(failure);

        let err = enter_pending_as(&manager, &profile, SpawnMode::Fresh, Entry::Caller)
            .expect_err("the caller entry stops on a save failure");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert!(!manager.has_pending_launch(profile.id), "{failure:?}");
        assert!(manager.list_agents().is_empty(), "{failure:?}");
        let mut mem = manager.agent_snapshot(profile.id).expect("in the roster");
        // The incarnation marker is memory only and is not reverted.
        mem.epoch = profile.epoch;
        assert_eq!(mem, profile, "{failure:?}: memory unchanged");
        assert_eq!(
            store.disk(profile.id),
            Some(profile.clone()),
            "{failure:?}: disk unchanged"
        );
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
        let _ = std::fs::remove_dir(&profile.cwd);
    }
}

/// The entry only proves the store: the id stays until the publication (a withheld open keeps it — `acp_launch` tests).
#[test]
fn a_pending_fresh_launch_on_a_working_store_keeps_the_id_it_will_clear() {
    let (manager, store) = scripted_manager();
    let mut profile = claude_profile_that_cannot_launch();
    profile.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
    manager.profiles.upsert(profile.clone());
    let before = store.attempts();

    enter_pending_as(&manager, &profile, SpawnMode::Fresh, Entry::Caller).expect("preparing");

    assert!(manager.has_pending_launch(profile.id));
    assert_eq!(store.attempts(), before + 1, "one save proves the store");
    for held in [manager.agent_snapshot(profile.id), store.disk(profile.id)] {
        let held = held.expect("in the roster");
        assert_eq!(held.backend_session_id, profile.backend_session_id);
        assert!(held.old_session_ids.is_empty());
    }
    let _ = std::fs::remove_dir(&profile.cwd);
}

/// The proof is asked only of a caller's launch that will clear an id: a resume, a launch with no stored id and boot restore's entry
/// enter without a save on a store that refuses.
// ADR-0291 R17 (E3)
#[test]
fn a_pending_launch_with_nothing_to_clear_or_no_caller_enters_without_a_save() {
    for failure in FAILURES {
        for (case, stored, mode, entry) in [
            ("resume", true, SpawnMode::Resume, Entry::Caller),
            ("no stored id", false, SpawnMode::Fresh, Entry::Caller),
            ("internal", true, SpawnMode::Fresh, Entry::Internal),
        ] {
            let (manager, store) = scripted_manager();
            let mut profile = claude_profile_that_cannot_launch();
            profile.backend_session_id = stored.then(|| SessionId::from(Uuid::new_v4()));
            manager.profiles.upsert(profile.clone());
            let before = store.attempts();
            store.set(failure);

            enter_pending_as(&manager, &profile, mode, entry)
                .unwrap_or_else(|e| panic!("{failure:?} · {case}: {e}"));

            assert!(
                manager.has_pending_launch(profile.id),
                "{failure:?} · {case}"
            );
            assert_eq!(store.attempts(), before, "{failure:?} · {case}");
            assert_eq!(
                manager
                    .agent_snapshot(profile.id)
                    .and_then(|p| p.backend_session_id),
                profile.backend_session_id,
                "{failure:?} · {case}"
            );
            let _ = std::fs::remove_dir(&profile.cwd);
        }
    }
}
