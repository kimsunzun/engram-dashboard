//! The backend session id over one spawn: what a launch is handed (the stored handle or a newly drawn id) and the ports through which
//!   the incarnation's own id and its applied instructions hash reach the roster.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;

use crate::backend::{self, AgentHarness};
use crate::profile::{AgentLaunch, ProfileRegistry, SpawnMode};
use crate::session_id::SessionId;
use crate::session_id_latch::SessionIdLatch;
use crate::types::AgentId;

#[cfg(test)]
mod tests;

/// Whether a Fresh spawn **must start by clearing the stored session id**. Both required: **1. It is Fresh** (clearing on Resume loses the
/// resume handle — ADR-0083); **2. ★this incarnation has a path to fill that field★** (else a hand-planted value vanishes with nobody
/// refilling it).
///
/// ★The enumeration of 2 is **managed by hand**★: first-submission draw ([`backend::assigns_session_id`]) · link connection
/// ([`backend::declares_link`] — the handshake response feeds the latch) · control plane ([`backend::supports_control_channel`]). A fourth
/// path must be added here — the compiler cannot catch the omission. Today: claude · codex true, shell false.
/// ★codex's terminal mode is true **by chance**★ — its field is on for MCP mail (ADR-0214) while the real fill path is the child's writer
/// lock (ADR-0218); turning that field off for mail reasons would **silently** flip this to false. App-server mode stands on `declares_link`.
/// ★Without it (do not bring back)★: the previous incarnation's value stays in the field `resume_session_id` reads, so **the resume rewinds
/// to the previous conversation**; issuing backends write a new value only at the first submission, so an incarnation ending earlier leaves the old.
// ADR-0185
// ADR-0083
// ADR-0208
// ADR-0216
// ADR-0217
// ADR-0218
// ADR-0226
pub(super) fn fresh_spawn_release_session_id(
    harness: &dyn AgentHarness,
    command: &AgentLaunch,
    mode: SpawnMode,
) -> bool {
    matches!(mode, SpawnMode::Fresh)
        && (backend::assigns_session_id(harness, command)
            || backend::supports_control_channel(harness)
            || backend::declares_link(harness, command))
}

/// The **resume handle** this spawn hands to the backend — ★`None` on Fresh even if a value is stored★. This line makes 「`resume_session_id`
/// exists ⟺ resuming incarnation」 hold for two consumers that look at different arguments (argv assembly looks at `(mode, handle)`, the
/// reclamation decision at the handle only); only this place could produce "Fresh with a handle". Not passing the mode to the backend is the
/// `AgentHarness::open_spawn` contract, and this function is what makes that inexpressibility real.
// ADR-0185
// ADR-0218
pub(super) fn resume_handle_for(mode: SpawnMode, stored: Option<SessionId>) -> Option<SessionId> {
    match mode {
        SpawnMode::Resume => stored,
        SpawnMode::Fresh => None,
    }
}

/// Whether a spawn handed `resume_session_id` continues a conversation. Outside ACP a nil UUID ([`SessionId::is_nil_uuid`])
///   is no handle: a harness whose id the held-file capture discovers launches fresh on it, and one that resumes by the
///   stored id refuses it, so no spawn that came up resumed a nil id. Same rule as the plugin harness's `resume_handle`
///   (plugin-host `agent_impl.rs`) and the built-in guest's codex `resume_argument`
///   (`plugins/builtin-agent-harnesses/src/codex/mod.rs`). An ACP launch reopens whatever id it holds, so any handle continues.
// ADR-0218
// ADR-0475 decision 9
pub(super) fn continues_conversation(acp: bool, resume_session_id: Option<&SessionId>) -> bool {
    resume_session_id.is_some_and(|id| acp || !id.is_nil_uuid())
}

/// **Our side's session id** handed to the backend and the first-submission latch — `Some` only for issuing-axis backends (Fresh = newly
/// drawn · Resume = the stored value).
/// ★Decided by the issuing axis (`assigns_session_id`) — not the resume axis (ADR-0185)★: handing a value to a backend that issues its own
/// id (codex) would put it in the latch, the backend would drop it from argv and the real id would be rejected as the latch's second offer —
/// **every later resume silently fails** (ADR-0226).
// ADR-0185
// ADR-0226
pub(super) fn session_id_to_hand_over(
    harness: &dyn AgentHarness,
    command: &AgentLaunch,
    mode: SpawnMode,
    stored_handle: Option<SessionId>,
) -> Option<SessionId> {
    if !backend::assigns_session_id(harness, command) {
        return None;
    }
    match mode {
        SpawnMode::Resume => stored_handle,
        SpawnMode::Fresh => Some(ProfileRegistry::mint_session_id()),
    }
}

/// Builds the **commit port** writing this incarnation's session id into the roster — called by the first-submission latch
/// ([`SessionIdLatch`]) at most once per incarnation.
///
/// ★Compare-and-swap ([`ProfileRegistry::commit_session_id`])★: writes only if the field is `expected` (what this incarnation saw at start —
/// Fresh `None` after clearing · Resume the stored value) or already that value; ★not the overwrite `observe_session_id`★ (a claude file
/// watcher change before the first submission would be rewound). On success `expected` moves (defensive; production calls once).
/// The `String` → [`SessionId`] decoding is here (profile schema knowledge, not `backend/` — ADR-0004): an opaque id of 1–256 bytes
///   with no control character — a UUID of any version, or an ACP adapter's own id (ADR-0475 decision 9).
/// ★Unusable → logged and **dropped**, never a panic★: this call runs outside the containment marker, so a panic would let the hook end the
/// daemon over a format change (ADR-0292); a failed record just makes the resume fall to Fresh, honestly reported. ★The value is not logged★.
/// ★Pins the incarnation marker (ADR-0007/0163)★: bound to one spawn, a record arriving after **a newer incarnation stood** is refused; a
/// session that **only ended** keeps the marker, so this is no late-record block (that window: the link's `record_session_id` doc).
/// ★Three log outcomes★ (`docs/conventions/logging-conventions.md`): recorded (info) · refused (debug) · decode failure (warn); not-received
/// is the link's handshake log, held-for-lack-of-submission the latch's.
/// ★`true` ≠ persisted★ — only the in-memory roster changed; a failed disk save keeps it (the store logs). Lock order `latch → expected →
/// profiles → store-state`, one-way; only this port takes `expected`.
// ADR-0007
// ADR-0185
// ADR-0226
pub(super) fn session_id_sink(
    profiles: Arc<ProfileRegistry>,
    id: AgentId,
    incarnation: u32,
    expected: Option<SessionId>,
) -> backend::SessionIdSink {
    let expected = Mutex::new(expected);
    Arc::new(move |raw: &str| {
        // ★Do not put the record call in a match guard★ — a side-effecting guard runs 0 or 2 times if an arm slips in front; keep decision and branching apart.
        let sid = match SessionId::parse(raw) {
            Ok(sid) => sid,
            Err(e) => {
                tracing::warn!(
                    agent = %id,
                    epoch = incarnation,
                    "could not read the session id the backend gave, dropping it: {e}"
                );
                return;
            }
        };
        let mut seen = sync::lock(&expected);
        let written = profiles.commit_session_id(id, incarnation, seen.as_ref(), sid.clone());
        if written {
            *seen = Some(sid);
        }
        drop(seen);
        if written {
            tracing::info!(
                agent = %id,
                epoch = incarnation,
                "reflected the session id the backend gave into the profile roster"
            );
        } else {
            // ★The reason cannot be told apart — one `bool`★: marker mismatch · another writer changed it first · profile absent · already the same value all give `false`.
            tracing::debug!(
                agent = %id,
                epoch = incarnation,
                "the session id the backend gave was not reflected into the roster — one of incarnation marker mismatch · another writer · profile absent · same value"
            );
        }
    })
}

/// The first-turn port the transport gets: the latch's port ([`SessionIdLatch::first_turn_sink`]), then the applied
/// instructions hash — recorded at most once per incarnation, after the latch has run, and only when the latch's kept
/// first report says the instructions were delivered ([`SessionIdLatch::first_turn_delivered`] `Some(true)`). A
/// `false` first report records nothing for the whole incarnation, so the next launch still compares against the old
/// value and carries the instructions again. `hash` = the launch kit's instructions hash; `None` = nothing to record.
/// Separate from the session-id commit and backend-neutral (ADR-0004).
// ADR-0337
pub(super) fn first_turn_sink_recording_hash(
    latch: &Arc<SessionIdLatch>,
    profiles: Arc<ProfileRegistry>,
    id: AgentId,
    incarnation: u32,
    hash: Option<String>,
) -> backend::FirstTurnSink {
    let inner = latch.first_turn_sink();
    let Some(hash) = hash else {
        return inner;
    };
    let latch = Arc::clone(latch);
    let recorded = AtomicBool::new(false);
    Arc::new(move |delivered: bool| {
        inner(delivered);
        if latch.first_turn_delivered() == Some(true) && !recorded.swap(true, Ordering::AcqRel) {
            profiles.record_instructions_hash(id, incarnation, &hash);
        }
    })
}
