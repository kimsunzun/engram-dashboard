use uuid::Uuid;

use super::super::tests::{
    agent_profile, bare_manager, create, manager_sources, put_session_with_link, scripted_manager,
    squashed_production_body,
};
use super::*;
use crate::launch::{LaunchArtifacts, LaunchPorts};
use crate::profile::AgentLaunch;

#[cfg(windows)]
fn probe_spec() -> CommandSpec {
    CommandSpec {
        program: "cmd.exe".into(),
        args: vec!["/c".into(), "echo select-probe".into()],
        env: vec![],
        cwd: std::path::PathBuf::from("."),
        console_line: None,
        env_remove: Vec::new(),
    }
}

// ── ADR-0191: what the link the backend handed over carries ──────────────────────────────
//
// ★Measured by the caps the link reports, not its **type**★. `probe_spec` launches an immediately-ending probe through that
//   backend's link choice and looks only at which implementation was chosen (ADR-0012).

// ── Regression ──
#[cfg(windows)]
#[test]
fn terminal_backend_hands_over_pty() {
    // A `Program` launch: the one terminal-mode launch a native harness still opens (the built-in ids' terminal mode is the
    //   built-in plugin's since S52.3b — plugin-host `PluginHarness::open_spawn` opens its PTY).
    let program = crate::profile::AgentLaunch::Program {
        program: "cmd.exe".to_string(),
        args: vec![],
    };
    let parts = backend::open_spawn(
        crate::backend::stand_in::harness_for(&program).expect("a test harness"),
        &program,
        &probe_spec(),
        DEFAULT_COLS,
        DEFAULT_ROWS,
        None,
        None,
        None,
        None,
        None,
        &LaunchArtifacts::default(),
    )
    .expect("open_spawn");
    let caps = parts.transport.capabilities();
    assert!(
        caps.output.terminal_bytes && !caps.output.structured,
        "terminal mode → PTY (terminal bytes, not structured)"
    );
    assert!(caps.control.resize, "PTY can resize");
    parts.transport.shutdown();
}

/// ★While an activation has no outcome yet, `spawn_agent` too does not answer 「it is up」★ (its `activate_profile` pair:
/// `activation::tests::an_unresolved_activation_is_not_reported_to_a_second_caller_as_running`) — the order of looking at the reservation **before** the roster lookup
/// is caught here.
#[test]
fn a_spawn_request_during_an_unresolved_activation_does_not_hand_back_the_live_session() {
    let manager = bare_manager();
    let profile = create(
        &manager,
        "C:/moot-vs-establishing",
        Some("moot-vs-establishing"),
    );
    let id = profile.id;
    let (_core, _kills) = put_session_with_link(&manager, id, 6);

    let settled = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("a duplicate request is not an error");
    assert_eq!(
        settled.into_info().map(|i| i.id),
        Some(id),
        "premise: an incarnation with an outcome returns that information even if moot"
    );

    let _held = SpawnReservation::reserve(manager.spawning.clone(), id, ReservationHolder::Launch)
        .expect("reservation");
    let during = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("a duplicate request is not an error");
    assert!(
        during.into_info().is_none(),
        "returned an incarnation whose connection has not stood yet as up — this answer comes out if the roster lookup precedes the reservation"
    );
}

/// ★Measures **the half that `a_spawn_request_during_an_unresolved_activation_does_not_hand_back_the_live_session` and
/// `activation::tests::an_unresolved_activation_is_not_reported_to_a_second_caller_as_running` cannot**★ — that the interval lasts **until the connection outcome**: they hold the reservation by hand and stay green even if production releases it where spawn
/// ends. ★Measured in the source★ (needs a real agent process holding the handshake). ★Cannot catch★ a waiter taking only the mailbox from the value (e.g. `watch.map(|w| w.rx)`), silently releasing the
/// reservation — only both callers holding `watch` whole prevents that.
#[test]
fn the_link_watch_holds_the_spawn_reservation_until_the_verdict() {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");

    let declaration = production
        .split("struct LinkWatch {")
        .nth(1)
        .expect("`LinkWatch` declaration")
        .split('}')
        .next()
        .expect("declaration body");
    assert!(
        declaration.contains("_reservation: SpawnReservation"),
        "the mailbox no longer holds the reservation — then the reservation is released the moment the session goes onto the roster, and a second request coming in while the connection stands answers up again: {declaration}"
    );

    let spawning = production
        .split("fn spawn_agent_watching_link(")
        .nth(1)
        .expect("`spawn_agent_watching_link` body")
        .split("fn spawn_session(")
        .next()
        .expect("up to the next function");
    assert!(
        spawning.contains("_reservation: reservation"),
        "the reservation is not carried in the mailbox — it is released the moment this function returns: {spawning}"
    );
}

/// ★Pins **the order of three verbs** inside `spawn_agent` — the race-freedom of the resume value★: 1. `epoch_for_spawn` **right after** `register_for_spawn` — the latter **keeps** the live marker (ADR-0084), so in
/// between **the previous incarnation's marker** stands and a late record of it is **not refused**; cwd normalization (a syscall) or the Fresh clearing (whole profile-file write) in between would open the interval.
/// 2. The resume handle read is **after** `epoch_for_spawn`: until this spawn hands over the record port no record passes, so the roster value is frozen and 「read = resumed」 holds.
/// ★The read must be **from the roster**★ — the caller snapshot would miss the thread id the peer gave meanwhile. ★Measured in the source★: running needs a real codex and a window for a late record; a divergence is
/// **a low-probability silent miswrite**.
#[test]
fn the_resume_handle_is_read_from_the_roster_after_the_incarnation_tag_is_stamped() {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");

    // ★Before cutting out the body, check **that what is cut out is right**★: the two boundary names are free text, and a function moved above `spawn_agent` would grow the lump so the order assertions go green over
    //   unrelated code; these two lines block that silent pass.
    assert_eq!(
        production.matches("pub fn spawn_agent(").count(),
        1,
        "the `spawn_agent` name appears twice or more in the production section — it is unknown which one the cut below caught"
    );
    let body = production
        .split("pub fn spawn_agent(")
        .nth(1)
        .expect("`spawn_agent` body")
        .split("fn spawn_session(")
        .next()
        .expect("up to the next function");
    assert!(
        !body.contains("pub fn "),
        "the cut lump contains another `pub fn` — the boundary function moved and the range overflowed"
    );

    // ★Looked at as **the list of executed lines**, not byte offsets★ — rustfmt splits chains, so a single-lump string search breaks on one formatting (it did).
    let code: Vec<&str> = body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .collect();
    let only = |needle: &str| -> usize {
        let hits: Vec<usize> = code
            .iter()
            .enumerate()
            .filter(|(_, l)| l.contains(needle))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            hits.len(),
            1,
            "`{needle}` is caught {} times in `spawn_agent` — it must be exactly one for this entry to pin down the place",
            hits.len()
        );
        hits[0]
    };

    let registered = only("self.register_for_spawn(profile, entry)?;");
    let stamped = only(".epoch_for_spawn(profile.id)");
    // ★The anchor is **the line reading from the roster**★ — one more line follows (`resume_handle_for` clearing Fresh); the order assertion measures the place of 「the read」.
    let resume_read = only("let stored_handle = match mode {");
    let handle_gated = only("let resume_session_id = resume_handle_for(");
    let spec_built = only("None => backend::build_command_spec(");
    let chat_built = only(".chat_launch(");

    // ★The read must be **before** the spec assembly (ADR-0208)★ — a command-line-resuming backend (codex terminal `resume <id>`) takes the value at argv assembly; pushed after, the resume **silently becomes a new
    //   conversation** in that mode only.
    assert!(
        resume_read < spec_built,
        "the handle read is after the spec assembly (read {resume_read} · assembly {spec_built}) — the backend resuming by command \
         line loses the value it would receive"
    );
    // Reading but not passing would let a state where only the order above matches and the value is `None` pass green.
    let spec_call_end = code[spec_built..]
        .iter()
        .position(|l| *l == ")" || l.starts_with(");"))
        .expect("end of the spec assembly call");
    let spec_call = &code[spec_built..spec_built + spec_call_end];
    assert!(
        spec_call.iter().any(|l| l.contains("resume_session_id")),
        "the spec assembly does not receive the resume handle — the terminal-mode codex cannot emit `resume <id>`: \
         {spec_call:?}"
    );
    // ADR-0475 decision 8: the ACP launch's assembly takes the same handle, read before it — the handshake reopens it.
    assert!(
        resume_read < chat_built,
        "the handle read is after the chat launch assembly (read {resume_read} · assembly {chat_built})"
    );
    let chat_call_end = code[chat_built..]
        .iter()
        .position(|l| *l == ")" || l.starts_with(");"))
        .expect("end of the chat launch call");
    assert!(
        code[chat_built..chat_built + chat_call_end]
            .iter()
            .any(|l| l.contains("resume_session_id")),
        "the chat launch assembly does not receive the resume handle — an ACP chat could never reopen its session"
    );

    assert!(
        registered < stamped && stamped < resume_read,
        "the order of the three verbs diverged (registration {registered} · marker {stamped} · handle read {resume_read}) — \
         if the marker precedes the registration, the registration revives the previous incarnation's marker, and if the handle read precedes the marker, the roster value of that \
         interval is open to the previous incarnation's late records"
    );

    // The **very next executed line** after registration must be the start of the marker binding (only comments, blank lines and the
    //   closing brace of the guard that skips the merge for a just-inserted id allowed in between).
    let after_registration = match code[registered + 1] {
        "}" => registered + 2,
        _ => registered + 1,
    };
    assert!(
        code[after_registration].starts_with("let epoch"),
        "the executed line after `register_for_spawn` is not the marker binding — the interval where the previous incarnation's marker stands in the roster \
         widens by that much, and a late record arriving in that interval sits in the cleared field and makes this incarnation's first submission \
         commit refused: {:?}",
        code[after_registration]
    );

    // ★The door clearing Fresh must be **between** the read and the spec assembly★ — without it a Fresh spawn carries the stored handle out and the consumer reading only that value (codex terminal session id
    //   reclamation — ADR-0218 decision 5) misjudges a new conversation as 「resuming」 and skips reclamation.
    assert!(
        resume_read < handle_gated && handle_gated < spec_built,
        "the place of the door clearing Fresh diverged (read {resume_read} · door {handle_gated} · assembly \n             {spec_built})"
    );

    let binding_end = code[resume_read..]
        .iter()
        .position(|l| *l == "};")
        .expect("end of the resume binding (`};`)");
    let binding = &code[resume_read..resume_read + binding_end];
    assert!(
        !binding.iter().any(|l| l.contains("profile.backend_session_id")),
        "it reads the resume handle from the caller snapshot — it misses the thread id the other side gave after the snapshot and \
         resumes a stale thread: {binding:?}"
    );
    assert!(
        binding.iter().any(|l| l.contains(".get(profile.id)")),
        "it does not read the resume handle from the roster: {binding:?}"
    );
    // ★Absence is not swallowed★ — a deleted profile with `None` flowing on would silently make the resume a new conversation (see the comment on that line above).
    assert!(
        binding.iter().any(|l| l.contains("profile_vanished_mid_spawn")),
        "it does not cut on profile absence — swallowed with `and_then`, the resume silently becomes a new conversation: {binding:?}"
    );
}

/// ★The queued input registry is carried on the spawn path (ADR-0231)★ — wiring pinned in the source: the core gets this incarnation's new registry + the manager's waiting-list table, registered **before** the sessions
/// map insert. Omitting either compiles; the symptom is the user list invisible to mail (mail reaches stdin before user text).
#[test]
fn the_queued_registry_and_pending_table_are_wired_through_the_spawn_path() {
    let session = squashed_production_body("fn spawn_session(", "fn activation_in_flight(");
    assert!(
        session.contains(
            ".with_queued(QueuedWiring{registry:Arc::new(QueuedInputs::new()),pending:self.inputs_pending.clone()})"
        ),
        "the spawn core is not plugged with this incarnation's new registry + the manager's waiting-list table"
    );
    assert!(
        session.contains(".with_mid_turn(mid_turn)"),
        "the mid-turn input policy the backend reported is not carried on the session — all input goes to today's path"
    );
    let register = session
        .find("self.inputs_pending.register(id,epoch);")
        .expect("this incarnation is not registered in the waiting-list table — the table drops all of that incarnation's writes");
    let insert = session
        .find("self.sessions.write()")
        .expect("sessions map insert");
    assert!(
        register < insert,
        "the registration is after the sessions insert — the filled of the first list event in between is dropped"
    );
}

/// ★The start of the program is marked before mail can see the session (ADR-0590)★ — wiring pinned in the source: after the insert, a letter that comes in between is written
/// to a program that takes no input yet, and no signal brings the omission to light. Real pair: `late_sign` in the daemon's `tests/control_send.rs`.
#[test]
fn a_start_is_marked_after_the_registration_and_before_the_session_is_visible() {
    let session = squashed_production_body("fn spawn_session(", "fn activation_in_flight(");
    let at = |code: &str| {
        session
            .find(code)
            .unwrap_or_else(|| panic!("`{code}` is not in `spawn_session`"))
    };
    let register = at("self.turns.register(id,epoch);");
    let start = at("ifstarts_unready{self.turns.begin_starting(id,epoch);}");
    let insert = at("self.sessions.write()");
    assert!(register < start, "the registration replaces the entry");
    assert!(start < insert);
}

/// ★The first-submission latch is carried on the spawn path (ADR-0226)★ — wiring pinned in the source: ① `open_spawn`'s record port slot is the latch's `offer_sink` (no old port writing the roster) ② the `offer` of the
/// issued value is **before** `open_spawn` and went through `session_id_to_hand_over` (input is accepted from the roster registration) ③ the same latch goes to `spawn_session`, which destructures `SpawnIncarnation`
/// **by name** and calls **both** `.with_incarnation(` and `.with_session_id_latch(`; no old issue-and-persist verb. ★Do not remove ③'s `.with_session_id_latch(` assertion★ — the required argument cannot force
/// carrying the latch into the session (`{ latch: _, .. }` compiles); without it no submission is counted and **every resume silently disappears**. Real-process pair: `tests/activation.rs`
/// `d1_a_fresh_claude_persists_its_minted_id_only_after_the_first_submission`.
#[test]
fn the_first_submission_latch_is_wired_through_the_spawn_path() {
    let spawning = squashed_production_body("fn spawn_agent_watching_link(", "fn spawn_session(");
    assert!(
        spawning.contains("Some(latch.offer_sink())"),
        "the record port of `open_spawn` is not the latch's receiving port — the fetched id bypasses the latch"
    );
    // ★Submissions of the mode where the link owns the turn (chat over ACP) come only through this port★ — missing, no incarnation of that mode can persist its id (the session does not count there — ADR-0226 amendment).
    // The latch's port reaches the transport inside the hash-recording wrapper, bound to this incarnation and the
    //   kit's hash (what the wrapper does = `first_turn_sink_recording_hash` tests).
    assert!(
        spawning.contains(
            "letfirst_turn_sink=first_turn_sink_recording_hash(&latch,self.profiles.clone(),profile.id,epoch,kit.instructions_hash.clone());"
        ) && spawning.contains("Some(first_turn_sink)"),
        "the latch's first-turn port is not carried on `open_spawn` — the id of the mode where the link owns the turn is never persisted"
    );
    // ADR-0475 decision 13: an ACP link owns the turn too — its sinks are the same latch's ports.
    assert!(
        spawning.contains("session_id:latch.offer_sink()")
            && spawning.contains("first_turn:first_turn_sink"),
        "the ACP link does not get the latch's ports — an ACP chat never persists its session id"
    );
    assert!(
        !spawning.contains("Some(session_id_sink("),
        "the port writing straight to the roster is handed to the link again — the id of a 0-turn incarnation is persisted"
    );
    assert!(
        spawning.contains(
            "letlatch=SessionIdLatch::new(profile.id,epoch,session_id_sink(self.profiles.clone(),profile.id,epoch,stored_handle))"
        ),
        "the latch's commit port is not bound to this incarnation's marker and start-time value"
    );
    // The value put into the latch must have gone through the issuing-axis decision — that decision itself is
    //   measured by `only_a_backend_that_assigns_ids_gets_one_handed_over`.
    assert!(
        spawning
            .contains("letsid=session_id_to_hand_over(harness,&profile.command,mode,stored_handle.clone());"),
        "the sid to put into the latch does not go through the issuing-axis decision (`session_id_to_hand_over`)"
    );
    let offer = spawning.find("ifletSome(s)=&sid{latch.offer(").expect(
        "there is no line putting the issued value into the latch — the id of an issuing backend is never committed",
    );
    let open = spawning
        .find("backend::open_spawn(")
        .expect("`open_spawn` call");
    assert!(
        offer < open,
        "the offer of the issued value is after `open_spawn` — the first submission may go out without knowing the id"
    );
    let open_acp = spawning.find("self.open_acp(").expect("`open_acp` call");
    assert!(
        offer < open_acp,
        "the offer of the issued value is after the ACP link opens — the first submission may go out without knowing the id"
    );
    assert!(
        spawning.contains(
            "SpawnIncarnation{continues_conversation:continues_conversation(acp,resume_session_id.as_ref()),latch,launch_lease:kit_guard.lease(),handshake_hold:acp}"
        ),
        "the latch spawn made · the materials lease of the source that prepared are not carried in `SpawnIncarnation`"
    );
    assert!(
        spawning
            .contains("self.spawn_session(profile.id,spec,parts,epoch,incarnation,publication)"),
        "`SpawnIncarnation` does not go to `spawn_session`"
    );

    let session = squashed_production_body("fn spawn_session(", "fn activation_in_flight(");
    let head = session
        .find("letSpawnIncarnation{continues_conversation,latch,launch_lease,handshake_hold}=incarnation;")
        .expect("`spawn_session` does not destructure `SpawnIncarnation` by name");
    let parts = session
        .find("letbackend::SpawnParts{")
        .expect("`SpawnParts` destructuring");
    assert!(
        head < parts,
        "the `SpawnIncarnation` destructuring is not at the function head"
    );
    assert!(
        session.contains(".with_incarnation(continues_conversation)"),
        "the incarnation facts are not carried on the session"
    );
    assert!(
        session.contains(".with_session_id_latch(latch)"),
        "the latch is not carried on the session — no submission is ever counted, and every resume silently disappears"
    );
    // TRD S25 §5-2 4 (c2) ②: without it the reaper cannot reclaim the launched incarnation's materials (no error).
    assert!(
        session.contains(".with_launch_lease(launch_lease)"),
        "the session carries no materials reclaim lease — nobody reclaims the launched incarnation's volatile folder"
    );

    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    let code: String = production
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect();
    for verb in [".ensure_session_id(", ".new_session_id("] {
        assert!(
            !code.contains(verb),
            "the old verb `{verb}` issuing and persisting at spawn came back to the production section"
        );
    }
}

/// ★Why it is looked at with a real process★: marker issuing is inside `spawn_agent`, and only a real spawn says whether it
/// passes that place.
#[cfg(windows)]
#[test]
fn a_fresh_respawn_of_a_reaped_agent_never_reuses_the_prior_epoch() {
    let manager = bare_manager();
    let profile = create(
        &manager,
        &std::env::temp_dir().to_string_lossy(),
        Some("epoch-reuse"),
    );
    let first = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("first spawn")
        .into_started()
        .expect("this call actually launches (not a duplicate request)");
    manager.kill_agent(first.id).ok();
    // Until the reaper collects it from the map — only after that does the second spawn pass the double-spawn guard.
    let reaped = (0..200).any(|_| {
        if manager.list_agents().is_empty() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
        false
    });
    assert!(reaped, "the session must be collected after kill (premise)");

    let second = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("Fresh respawn")
        .into_started()
        .expect("this call actually launches (not a duplicate request)");
    assert_ne!(
        second.epoch, first.epoch,
        "a Fresh respawn must not reuse the dead incarnation's marker"
    );
    manager.kill_agent(second.id).ok();
}

// ── ADR-0337: the stored instructions hash reaches the harness's materials ──

/// A real kit hashed `k` whose merged instructions file is `.0`; `prepare` leaves the stored hash `None`, as
/// every kit source does.
struct HashedKits(std::path::PathBuf);

impl crate::launch::LaunchKitSource for HashedKits {
    fn check(
        &self,
        profile: &AgentProfile,
    ) -> Result<crate::launch::LaunchPlan, crate::launch::LaunchBlocked> {
        crate::launch::NoopLaunchKits.check(profile)
    }

    fn prepare(
        &self,
        plan: crate::launch::LaunchPlan,
        id: AgentId,
        epoch: u32,
    ) -> Result<crate::launch::LaunchKit, crate::launch::PrepareError> {
        let mut kit = crate::launch::NoopLaunchKits.prepare(plan, id, epoch)?;
        kit.plan.real = true;
        kit.instructions_hash = Some("k".to_string());
        kit.instructions_file = Some(self.0.clone());
        assert_eq!(kit.last_applied_instructions_hash, None);
        Ok(kit)
    }

    fn release(&self, _id: AgentId, _epoch: u32) {}
}

/// ★The manager fills the kit's stored hash from the registry re-read★, not from the caller's copy — observed
/// through the stand-in harness's `materialize`: a stored `h` against the kit's `k` is a change, a stored `k` is not. The
/// caller's copy holds the other hash each time (the registration keeps the live value), so reading it fails.
// ADR-0337
#[test]
fn the_stored_instructions_hash_reaches_the_harness_materials() {
    let instructions =
        std::env::temp_dir().join(format!("engram-hash-instructions-{}.md", Uuid::new_v4()));
    std::fs::write(&instructions, "merged instructions").unwrap();
    for (stored, caller_copy, changed) in [("h", "k", true), ("k", "h", false)] {
        let (manager, _store) = scripted_manager();
        let manager = manager.with_launch_ports(LaunchPorts {
            kits: Arc::new(HashedKits(instructions.clone())),
            fs: Arc::new(crate::launch::MemLaunchFs::default()),
        });
        let (tx, specs) = std::sync::mpsc::channel();
        *engram_dashboard_base::sync::lock(&manager.spec_probe) = Some(tx);
        let mut profile = agent_profile("C:/hash/work", Some("hash"));
        profile.command = AgentLaunch::harness(
            "codex",
            crate::profile::AgentOutputFormat::StreamJson,
            Vec::new(),
        );
        profile.last_applied_instructions_hash = Some(stored.to_string());
        manager.profiles.upsert(profile.clone());
        profile.last_applied_instructions_hash = Some(caller_copy.to_string());

        let _ = manager.activate_profile(&profile, SpawnMode::Fresh);
        let (_, artifacts) = specs.try_recv().expect("the spawn assembled its command");
        assert!(artifacts.real, "{stored}");
        assert_eq!(
            artifacts.instructions_text.as_deref(),
            Some("merged instructions")
        );
        assert_eq!(artifacts.instructions_changed, changed, "{stored}");
    }
    let _ = std::fs::remove_file(instructions);
}
