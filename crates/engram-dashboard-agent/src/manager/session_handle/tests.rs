use uuid::Uuid;

use super::*;
use crate::persistence::FileProfileStore;
use crate::profile::scripted_store::{ScriptedStore, FAILURES};
use crate::profile::AgentProfile;

// ── ADR-0185: the record verb for 「the fetched session id」 ────────────────────────────────────────────
//
// Measured here: the one verb `session_id_sink` builds; that the ACP link carries it is measured by the `acp/` tests.

/// ★The store being **memory** is intended★ — these entries assert only the registry's decision; file storage (as `bare_manager`) leaves a temp folder per call (9 piled up in one regression run).
fn sink_fixture() -> (Arc<crate::profile::ProfileRegistry>, AgentId, u32) {
    #[derive(Default)]
    struct MemStore(Mutex<Vec<AgentProfile>>);
    impl crate::profile::ProfileStore for MemStore {
        fn save(
            &self,
            profiles: &crate::profile::StoredProfiles,
        ) -> Result<(), crate::profile::StoreError> {
            *self.0.lock().expect("mem store poisoned") = profiles.profiles.clone();
            Ok(())
        }
        fn load(&self) -> crate::profile::StoredProfiles {
            self.0.lock().expect("mem store poisoned").clone().into()
        }
    }
    let profiles = Arc::new(crate::profile::ProfileRegistry::new(Arc::new(
        MemStore::default(),
    )));
    let p = AgentProfile::new(
        "raw".into(),
        AgentLaunch::harness(
            "codex",
            crate::profile::AgentOutputFormat::StreamJson,
            vec![],
        ),
        std::path::PathBuf::from("."),
        vec![],
        true,
    );
    let id = p.id;
    profiles.upsert(p);
    let epoch = profiles.epoch_for_spawn(id).expect("a profile just put in");
    (profiles, id, epoch)
}

// ── The Fresh spawn returning its handle (ADR-0185) ──────────────────────────────────────

fn codex(output_format: crate::profile::AgentOutputFormat) -> AgentLaunch {
    AgentLaunch::harness("codex", output_format, vec![])
}

/// ★Decision table — split by **reading** the backend declarations (not a literal copy)★. Not measured: that this predicate is carried on `spawn_agent` (needs a real process).
#[test]
fn fresh_spawn_releases_the_handle_only_where_something_can_refill_it() {
    use crate::profile::AgentOutputFormat as Fmt;
    let shell = AgentLaunch::Program {
        program: "cmd.exe".into(),
        args: vec![],
    };
    let claude = AgentLaunch::harness("claude", Fmt::Terminal, vec![]);

    // The two shapes with the issuing axis off and a report path — they clear.
    for c in [codex(Fmt::Terminal), codex(Fmt::StreamJson)] {
        assert!(
            fresh_spawn_release_session_id(
                crate::backend::stand_in::harness_for(&c).expect("a test harness"),
                &c,
                SpawnMode::Fresh
            ),
            "{c:?}: Fresh must start from an empty field"
        );
        // ★Resume **never** clears★ — that field is the handle to resume (ADR-0083).
        assert!(
            !fresh_spawn_release_session_id(
                crate::backend::stand_in::harness_for(&c).expect("a test harness"),
                &c,
                SpawnMode::Resume
            ),
            "{c:?}: Resume erased the handle"
        );
    }

    // There is no report path at all — clearing would make a hand-planted value disappear with nobody filling it.
    assert!(!fresh_spawn_release_session_id(
        crate::backend::stand_in::harness_for(&shell).expect("a test harness"),
        &shell,
        SpawnMode::Fresh
    ));
    assert!(!fresh_spawn_release_session_id(
        crate::backend::stand_in::harness_for(&shell).expect("a test harness"),
        &shell,
        SpawnMode::Resume
    ));

    // The side we issue for — the new value is written only at the first submission, so Fresh also starts from an empty field (ADR-0226).
    assert!(fresh_spawn_release_session_id(
        crate::backend::stand_in::harness_for(&claude).expect("a test harness"),
        &claude,
        SpawnMode::Fresh
    ));
    assert!(!fresh_spawn_release_session_id(
        crate::backend::stand_in::harness_for(&claude).expect("a test harness"),
        &claude,
        SpawnMode::Resume
    ));
}

/// The cleared field is filled right away by the commit port — the value the Fresh commit compares against is the `None` after clearing.
#[test]
fn releasing_the_handle_does_not_disturb_a_transport_that_refills_it() {
    let (profiles, id, epoch) = sink_fixture();
    profiles.observe_session_id(id, Some(epoch), SessionId::from(Uuid::new_v4()));
    let next_epoch = profiles.epoch_for_spawn(id).expect("profile");
    assert_eq!(profiles.release_session_id(id), Some(true));

    // The link writes in that place the value it received in the handshake response (the same verb as production).
    let from_transport = Uuid::new_v4();
    session_id_sink(profiles.clone(), id, next_epoch, None)(&from_transport.to_string());

    assert_eq!(
        profiles.get(id).and_then(|p| p.backend_session_id),
        Some(SessionId::from(from_transport))
    );
}

/// ★The commit port is compare-and-swap — it does not rewind a field another writer changed before the first submission (ADR-0226)★: with Y written by the claude file watcher, a
/// commit with the start value S must be refused (an overwrite would rewind Y to S and push Y into history).
#[test]
fn the_commit_port_does_not_rewind_a_value_another_writer_set() {
    let (profiles, id, epoch) = sink_fixture();
    let started_with = Uuid::new_v4();
    assert!(profiles.observe_session_id(id, Some(epoch), SessionId::from(started_with)));
    let tracker_wrote = Uuid::new_v4();
    assert!(profiles.observe_session_id(id, None, SessionId::from(tracker_wrote)));
    let history = profiles.get(id).expect("profile").old_session_ids;

    session_id_sink(
        profiles.clone(),
        id,
        epoch,
        Some(SessionId::from(started_with)),
    )(&started_with.to_string());

    let p = profiles.get(id).expect("profile");
    assert_eq!(
        p.backend_session_id,
        Some(SessionId::from(tracker_wrote)),
        "the port rewound another writer's value to the start value — it changed to an overwrite verb"
    );
    assert_eq!(
        p.old_session_ids, history,
        "a refusal but the history moved"
    );
}

/// (f) ★The first echo of a resumed incarnation has nothing to write★ — if the handshake id equals the stored value, neither field nor history moves even if the link calls the first-turn port and the
///   commit runs (compare-and-swap's 「already the same value」 · ADR-0226 amendment).
#[test]
fn a_resumed_thread_s_first_echo_changes_nothing() {
    let (profiles, id, epoch) = sink_fixture();
    let stored = Uuid::new_v4();
    assert!(profiles.observe_session_id(id, Some(epoch), SessionId::from(stored)));
    let history = profiles.get(id).expect("profile").old_session_ids;
    let latch = SessionIdLatch::new(
        id,
        epoch,
        session_id_sink(profiles.clone(), id, epoch, Some(SessionId::from(stored))),
    );

    (latch.offer_sink())(&stored.to_string());
    (latch.first_turn_sink())(true);

    let p = profiles.get(id).expect("profile");
    assert_eq!(p.backend_session_id, Some(SessionId::from(stored)));
    assert_eq!(
        p.old_session_ids, history,
        "the same value but the history moved"
    );
}

// ── The first-turn instructions hash (ADR-0337) ──

fn stored_hash(profiles: &crate::profile::ProfileRegistry, id: AgentId) -> Option<String> {
    profiles
        .get(id)
        .expect("profile")
        .last_applied_instructions_hash
}

/// `true` first → the kit's hash is recorded at the report, not when the port is built, and only once: a later call
/// does not write again. The latch still counts the submission (the session id commits through the same port).
#[test]
fn a_delivered_first_turn_records_the_kit_hash_once() {
    let (profiles, id, epoch) = sink_fixture();
    let latch = SessionIdLatch::new(
        id,
        epoch,
        session_id_sink(profiles.clone(), id, epoch, None),
    );
    let sink =
        first_turn_sink_recording_hash(&latch, profiles.clone(), id, epoch, Some("k".to_string()));
    assert_eq!(
        stored_hash(&profiles, id),
        None,
        "recorded before the first turn"
    );

    let sid = Uuid::new_v4();
    (latch.offer_sink())(&sid.to_string());
    sink(true);
    assert_eq!(stored_hash(&profiles, id).as_deref(), Some("k"));
    assert_eq!(
        profiles.get(id).expect("profile").backend_session_id,
        Some(SessionId::from(sid)),
        "the wrapped port no longer reaches the latch"
    );

    assert!(profiles.record_instructions_hash(id, epoch, "other"));
    sink(true);
    assert_eq!(
        stored_hash(&profiles, id).as_deref(),
        Some("other"),
        "a later call recorded again"
    );
}

/// `false` first → nothing is recorded, so the stored value stays the old one and the next launch's translation
/// still sees a change (`the_stored_instructions_hash_reaches_the_harness_materials`); a later `true` through the same
/// port records nothing either — the latch keeps the first report.
#[test]
fn an_undelivered_first_turn_records_nothing_even_if_a_true_follows() {
    let (profiles, id, epoch) = sink_fixture();
    assert!(profiles.record_instructions_hash(id, epoch, "old"));
    let latch = SessionIdLatch::new(
        id,
        epoch,
        session_id_sink(profiles.clone(), id, epoch, None),
    );
    let sink =
        first_turn_sink_recording_hash(&latch, profiles.clone(), id, epoch, Some("k".to_string()));

    sink(false);
    assert_eq!(stored_hash(&profiles, id).as_deref(), Some("old"));
    sink(true);
    assert_eq!(stored_hash(&profiles, id).as_deref(), Some("old"));
}

/// A port of an earlier incarnation reporting after a later one started records nothing; a kit with no instructions
/// hash records nothing (the stored value is not cleared).
#[test]
fn a_stale_incarnation_or_a_kit_without_a_hash_records_nothing() {
    let (profiles, id, epoch) = sink_fixture();
    let latch = SessionIdLatch::new(
        id,
        epoch,
        session_id_sink(profiles.clone(), id, epoch, None),
    );
    let stale =
        first_turn_sink_recording_hash(&latch, profiles.clone(), id, epoch, Some("k".to_string()));
    let later = profiles.epoch_for_spawn(id).expect("a later incarnation");
    assert_ne!(later, epoch);
    stale(true);
    assert_eq!(stored_hash(&profiles, id), None, "the incarnation guard");

    assert!(profiles.record_instructions_hash(id, later, "old"));
    let latch = SessionIdLatch::new(
        id,
        later,
        session_id_sink(profiles.clone(), id, later, None),
    );
    let no_hash = first_turn_sink_recording_hash(&latch, profiles.clone(), id, later, None);
    no_hash(true);
    assert_eq!(stored_hash(&profiles, id).as_deref(), Some("old"));
    assert_eq!(
        latch.first_turn_delivered(),
        Some(true),
        "the latch still got the report"
    );
}

/// ★Our sid goes out only to issuing-axis backends (ADR-0185 · ADR-0226)★, measured by **reading** the declaration table: a value sent to codex would enter the latch, be dropped from
/// argv and the real id rejected — every later resume silently fails. Not even **with** a stored value (a resume-axis decision is caught here).
#[test]
fn only_a_backend_that_assigns_ids_gets_one_handed_over() {
    use crate::profile::AgentOutputFormat as Fmt;
    let stored = Some(Uuid::new_v4());
    let shell = AgentLaunch::Program {
        program: "cmd.exe".into(),
        args: vec![],
    };
    for c in [codex(Fmt::Terminal), codex(Fmt::StreamJson), shell] {
        for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
            assert_eq!(
                session_id_to_hand_over(
                    crate::backend::stand_in::harness_for(&c).expect("a test harness"),
                    &c,
                    mode,
                    stored.map(SessionId::from)
                ),
                None,
                "{c:?} {mode:?}: a sid went out to a backend we do not issue for"
            );
        }
    }

    for format in [Fmt::Terminal, Fmt::StreamJson] {
        let claude = AgentLaunch::harness("claude", format, vec![]);
        assert_eq!(
            session_id_to_hand_over(
                crate::backend::stand_in::harness_for(&claude).expect("a test harness"),
                &claude,
                SpawnMode::Resume,
                stored.map(SessionId::from)
            ),
            stored.map(SessionId::from),
            "{claude:?}: Resume hands over the stored value read"
        );
        let minted = session_id_to_hand_over(
            crate::backend::stand_in::harness_for(&claude).expect("a test harness"),
            &claude,
            SpawnMode::Fresh,
            stored.map(SessionId::from),
        );
        assert!(
            minted.is_some() && minted != stored.map(SessionId::from),
            "{claude:?}: Fresh must be a newly drawn value (no reuse of the stored value — ADR-0076): {minted:?}"
        );
    }
}

/// ★The defensive clause where the port moves `expected`★ — after a successful commit a second call would take the first value as 「seen at start」; the latch calls once per incarnation, so production never reaches it.
#[test]
fn a_commit_port_moves_its_expected_value_after_a_successful_commit() {
    let (profiles, id, epoch) = sink_fixture();
    let port = session_id_sink(profiles.clone(), id, epoch, None);
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();

    port(&first.to_string());
    port(&second.to_string());

    let p = profiles.get(id).expect("profile");
    assert_eq!(p.backend_session_id, Some(SessionId::from(second)));
    assert_eq!(p.old_session_ids, vec![SessionId::from(first)]);
}

/// Clearing an empty field again is a no-op (it does not save either).
#[test]
fn releasing_an_empty_handle_changes_nothing() {
    let (profiles, id, _) = sink_fixture();
    assert_eq!(profiles.release_session_id(id), Some(false));
    assert_eq!(profiles.get(id).and_then(|p| p.backend_session_id), None);
    assert!(profiles
        .get(id)
        .expect("profile")
        .old_session_ids
        .is_empty());
}

/// ★Fresh **does not send the stored handle out to the backend**★ — it makes 「`resume_session_id` exists ⟺ resuming incarnation」 hold, which the codex terminal reclamation relies on (it
/// decides fresh from the handle alone — ADR-0218 decision 5); a leak makes a resumed incarnation reclaim again or a new conversation skip reclaiming.
#[test]
fn fresh_never_carries_a_resume_handle() {
    let stored = uuid::Uuid::new_v4();
    assert_eq!(
        resume_handle_for(SpawnMode::Resume, Some(SessionId::from(stored))),
        Some(SessionId::from(stored))
    );
    assert_eq!(resume_handle_for(SpawnMode::Resume, None), None);
    assert_eq!(
        resume_handle_for(SpawnMode::Fresh, Some(SessionId::from(stored))),
        None,
        "a handle was carried out on Fresh — the moment that combination becomes expressible, the two consumers' decisions split"
    );
    assert_eq!(resume_handle_for(SpawnMode::Fresh, None), None);
}

#[test]
fn the_session_id_sink_records_the_id_it_is_handed() {
    let (profiles, id, epoch) = sink_fixture();
    let sid = uuid::Uuid::new_v4();

    session_id_sink(profiles.clone(), id, epoch, None)(&sid.to_string());

    assert_eq!(
        profiles.get(id).unwrap().backend_session_id,
        Some(SessionId::from(sid))
    );
}

/// ★A dead incarnation's late record cannot overwrite the live one's value★ — this verb holds its own spawn's marker, which goes stale when the next spawn draws a new one.
#[test]
fn a_dead_incarnations_sink_cannot_overwrite_a_live_value() {
    let (profiles, id, dead_epoch) = sink_fixture();
    let dead_sink = session_id_sink(profiles.clone(), id, dead_epoch, None);

    // A new incarnation stands and writes its own value.
    let live_epoch = profiles
        .epoch_for_spawn(id)
        .expect("the profile is unchanged");
    let live_sid = uuid::Uuid::new_v4();
    session_id_sink(profiles.clone(), id, live_epoch, None)(&live_sid.to_string());

    // The dead incarnation's link finally comes back with its own thread id.
    dead_sink(&uuid::Uuid::new_v4().to_string());

    assert_eq!(
        profiles.get(id).unwrap().backend_session_id,
        Some(SessionId::from(live_sid)),
        "the dead incarnation's record overwrote the live incarnation's value"
    );
}

/// A value that is not a usable session id is **dropped** — a panic would end the daemon, being outside the marker ([`session_id_sink`] doc).
#[test]
fn an_unusable_session_id_is_dropped_without_panicking() {
    let (profiles, id, epoch) = sink_fixture();
    let sink = session_id_sink(profiles.clone(), id, epoch, None);

    sink("");
    sink(&"a".repeat(crate::session_id::MAX_SESSION_ID_BYTES + 1));
    sink("line\nbreak");

    assert_eq!(
        profiles.get(id).unwrap().backend_session_id,
        None,
        "a value that failed decoding was written into the profile"
    );
}

/// ★An opaque id the peer answers on a resume replaces the stored one★ — the link talks in that id from then on, so the next resume
///   must open it, not the old one (ADR-0475 decision 9).
#[test]
fn a_non_uuid_thread_id_replaces_the_stored_one() {
    let (profiles, id, epoch) = sink_fixture();
    let stored = SessionId::from(Uuid::new_v4());
    assert!(profiles.observe_session_id(id, Some(epoch), stored.clone()));

    session_id_sink(profiles.clone(), id, epoch, Some(stored.clone()))("resumed-abc");

    let profile = profiles.get(id).unwrap();
    assert_eq!(
        profile.backend_session_id,
        Some(SessionId::parse("resumed-abc").unwrap()),
        "the id the peer answered was not recorded"
    );
    assert_eq!(
        profile.old_session_ids,
        vec![stored],
        "the stored id did not go into history"
    );
}

/// A nil stored id, in any UUID spelling, is no handle outside ACP: the spawn it was handed to did not continue a
///   conversation (ADR-0218).
#[test]
fn a_nil_resume_handle_does_not_continue_a_conversation() {
    assert!(!continues_conversation(false, None));
    assert!(!continues_conversation(
        false,
        Some(&SessionId::from(Uuid::nil()))
    ));
    assert!(!continues_conversation(
        false,
        Some(&SessionId::parse(Uuid::nil().simple().to_string()).unwrap())
    ));
    assert!(continues_conversation(
        false,
        Some(&SessionId::from(Uuid::new_v4()))
    ));
}

/// ★An ACP launch applies no nil reading★ — the link reopens the stored id as it is (`session/load` or `session/resume`),
///   so an adapter id spelled as the nil UUID continues its conversation.
// ADR-0475 decision 9
#[test]
fn an_acp_handle_spelled_as_the_nil_uuid_continues_its_conversation() {
    assert!(continues_conversation(
        true,
        Some(&SessionId::from(Uuid::nil()))
    ));
    assert!(!continues_conversation(true, None));
}

// D2 · E1 — internal changes without a caller (first-submission latch).

/// ★The latch's record stands in memory and sets dirty on any save `Err`★ — dropping it would lose this incarnation's session id and the next activation the conversation (ADR-0226).
#[test]
fn the_latch_commit_port_keeps_the_id_in_memory_and_marks_dirty_on_any_save_error() {
    for failure in FAILURES {
        let store = ScriptedStore::new();
        let profiles = Arc::new(crate::profile::ProfileRegistry::new(store.clone()));
        let p = AgentProfile::new(
            "raw".into(),
            codex(crate::profile::AgentOutputFormat::StreamJson),
            std::path::PathBuf::from("."),
            vec![],
            true,
        );
        let id = p.id;
        profiles.upsert(p);
        let epoch = profiles.epoch_for_spawn(id).expect("a profile just put in");
        store.set(failure);
        let sid = Uuid::new_v4();

        session_id_sink(profiles.clone(), id, epoch, None)(&sid.to_string());

        assert_eq!(
            profiles.get(id).and_then(|p| p.backend_session_id),
            Some(SessionId::from(sid)),
            "{failure:?}"
        );
        assert!(profiles.is_dirty(), "{failure:?}");
        assert_eq!(
            store.disk(id).and_then(|p| p.backend_session_id),
            None,
            "{failure:?}: not on disk yet"
        );
    }
}

/// ★During a refusal the disk bytes stay the same★ — with a real file store: if the profile file becomes a newer edition while running, the latch's record stands only in memory (dirty) and the file does not change by a byte.
#[test]
fn a_refused_latch_commit_leaves_the_profile_file_bytes_alone() {
    let dir = std::env::temp_dir().join(format!("engram-manager-latch-refused-{}", Uuid::new_v4()));
    let profiles = Arc::new(crate::profile::ProfileRegistry::new(Arc::new(
        FileProfileStore::new(dir.clone()),
    )));
    let p = AgentProfile::new(
        "raw".into(),
        codex(crate::profile::AgentOutputFormat::StreamJson),
        std::path::PathBuf::from("."),
        vec![],
        true,
    );
    let id = p.id;
    profiles.upsert(p);
    let epoch = profiles.epoch_for_spawn(id).expect("a profile just put in");
    let newer = r#"{"schema_version":2,"profiles":[]}"#;
    std::fs::write(dir.join(crate::persistence::PROFILES_FILE), newer)
        .expect("write a newer-edition file");
    let sid = Uuid::new_v4();

    session_id_sink(profiles.clone(), id, epoch, None)(&sid.to_string());

    assert_eq!(
        profiles.get(id).and_then(|p| p.backend_session_id),
        Some(SessionId::from(sid))
    );
    assert!(profiles.is_dirty());
    assert_eq!(
        std::fs::read_to_string(dir.join(crate::persistence::PROFILES_FILE)).expect("read"),
        newer,
        "during the refusal the dirty registry does not touch the newer-edition file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
