//! The `session/request_permission` settlement table of one link generation and the answer policy.
//!
//! Every admitted request gets one entry keyed (link generation, JSON-RPC id), and exactly one settlement: in one state-lock
//!   section the request's absolute deadline (receipt + [`PERMISSION_DEADLINE`], on the link's clock) is checked — a guest
//!   answer settled after it becomes "Unavailable" whether or not the expiry timer ran — the entry is removed and the answer is
//!   queued for the writer, which keeps queue order on the wire. Whoever takes the state lock first is the one on the wire; a
//!   later answer finds nothing and is dropped. Each entry has its own admission number, and the worker's answer names it: a
//!   request that reuses a settled request's id is another entry, which an answer to the old one cannot settle. Settlers: the link worker (a guest answer), the pump (a request during a cancel
//!   hold, a harness with no override, a lane overflow, a screen hit), a cancel (every open entry, before `session/cancel` is
//!   queued) and the hold thread (expiry).
//! The response reserve counts an admitted request from receipt until its answer is written (write completion, not enqueue);
//!   answers never meet the writer queue's general bound, and a request that finds the reserve — or the queue bound it sits
//!   inside, which charges each open entry its worst-case answer size — used up ends the link. An option id over
//!   `MAX_REQUEST_ID_BYTES` is never selected, so that worst case stays small. So a continuing generation answers each admitted request exactly once, in settlement order;
//!   a restart or a terminal teardown discards the generation's open entries, unwritten answers and reserve together.
// ADR-0475 decision 18
// ADR-0475 decision 19

use std::collections::HashMap;
use std::time::{Duration, Instant};

use super::link::{Inner, State};
use super::rpc::{self, Id};
use super::schema::{
    PermissionOptionKind, PermissionOutcome, RequestPermissionRequest, RequestPermissionResponse,
};
use super::worker::{self, CONTROL_REPLY_BYTES, CONTROL_REPLY_LIMIT, MAX_REQUEST_ID_BYTES};

/// How long after receipt a request may wait for its answer.
// ADR-0475 decision 18
pub(super) const PERMISSION_DEADLINE: Duration = Duration::from_secs(5);

/// The most requests admitted and not yet answered on the wire.
// ADR-0475 decision 18
pub(super) const RESPONSE_RESERVE: usize = 32;

/// Why the link answers in the guest's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unavailable {
    /// The deadline passed before the guest answered.
    Expired,
    /// The worker's permission lane was full.
    Overflow,
    /// The request holds an issued value, so it was not sent to the guest.
    Screened,
    /// The guest call failed (`HarnessCallError::Refused`, a trap).
    Trapped,
    /// The guest was not available (`HarnessCallError::Unavailable`).
    Busy,
}

impl Unavailable {
    fn word(self) -> &'static str {
        match self {
            Self::Expired => "expired",
            Self::Overflow => "overflow",
            Self::Screened => "screened",
            Self::Trapped => "trapped",
            Self::Busy => "busy",
        }
    }
}

/// What a settler brings. No `Debug`: a guest answer is an option id from the peer's request.
pub(super) enum Answer {
    /// The guest's answer: an option id, or none (the host default).
    Guest(Option<String>),
    Unavailable(Unavailable),
    /// The prompt turn was cancelled (a cancel, or a request that arrived during the hold).
    Cancelled,
}

/// One open request. No `Debug`: the request carries peer text.
struct Entry {
    request: RequestPermissionRequest,
    deadline: Instant,
    /// The admission number: unique in the table, in receipt order — a cancel and an expiry settle in it.
    seq: u64,
    /// The longest answer line this entry can queue.
    reply_bound: usize,
}

/// This generation's table; the restart replaces it with an empty one.
#[derive(Default)]
pub(super) struct Table {
    entries: HashMap<(u64, Id), Entry>,
    /// Admitted requests whose answer is not yet written: the open entries plus their queued answers.
    reserved: usize,
    /// The open entries' worst-case answer bytes, charged against the queue's byte bound before they are queued.
    pending_bytes: usize,
    next_seq: u64,
}

impl Table {
    /// Open entries — each will queue one line, so the general replies leave room for them.
    pub(super) fn open(&self) -> usize {
        self.entries.len()
    }

    /// The open entries' worst-case answer bytes.
    pub(super) fn pending_bytes(&self) -> usize {
        self.pending_bytes
    }

    /// A reserved answer of this generation was written.
    pub(super) fn written(&mut self) {
        self.reserved = self.reserved.saturating_sub(1);
    }

    #[cfg(test)]
    pub(super) fn reserved(&self) -> usize {
        self.reserved
    }
}

/// What became of an incoming request.
pub(super) enum Admitted {
    /// Settled at once or handed to the worker.
    Taken,
    /// The reserve, or the queue bound it sits inside, is used up: the caller ends the link.
    Exhausted,
    /// An entry with this id is open; the caller answers it as an invalid request.
    Duplicate(Id),
}

/// Admits one request under the state lock: an entry with its deadline, then — during a cancel hold — `cancelled` at once;
///   for a harness that overrides the answer, a screen hit or a full lane settles it at once as "Unavailable" and anything else
///   goes to the worker; for one that does not, the host default at once. `screened` = the request holds an issued value.
pub(super) fn admit(
    inner: &Inner,
    st: &mut State,
    gen: u64,
    id: Id,
    request: RequestPermissionRequest,
    screened: bool,
) -> Admitted {
    let key = (gen, id);
    if st.perms.entries.contains_key(&key) {
        return Admitted::Duplicate(key.1);
    }
    let reply_bound = worst_reply_bytes(&key.1, &request);
    let room = st.perms.reserved < RESPONSE_RESERVE
        && st.outbox.len() + st.perms.open() < CONTROL_REPLY_LIMIT
        && st.outbox_bytes + st.perms.pending_bytes + reply_bound <= CONTROL_REPLY_BYTES;
    if !room {
        return Admitted::Exhausted;
    }
    tracing::debug!(agent = %inner.core().id(), id = ?key.1, options = request.options.len(), "acp: permission request");
    st.perms.reserved += 1;
    st.perms.pending_bytes += reply_bound;
    let seq = st.perms.next_seq;
    st.perms.next_seq += 1;
    let worker_request = inner.overrides_permission.then(|| request.clone());
    st.perms.entries.insert(
        key.clone(),
        Entry {
            request,
            deadline: inner.clock.now() + PERMISSION_DEADLINE,
            seq,
            reply_bound,
        },
    );
    let at_once = if st.turn.holding_cancel() {
        Some(Answer::Cancelled)
    } else if let Some(request) = worker_request {
        if screened {
            tracing::warn!(agent = %inner.core().id(), id = ?key.1, "acp: permission request holds an issued value; not sent to the guest");
            Some(Answer::Unavailable(Unavailable::Screened))
        } else if worker::offer_permission(inner, gen, key.1.clone(), seq, request) {
            None
        } else {
            Some(Answer::Unavailable(Unavailable::Overflow))
        }
    } else {
        Some(Answer::Guest(None))
    };
    if let Some(answer) = at_once {
        settle(inner, st, &key, None, answer);
    }
    Admitted::Taken
}

/// The longest answer line `request` can get: `cancelled`, or `selected` with one of its usable option ids.
fn worst_reply_bytes(id: &Id, request: &RequestPermissionRequest) -> usize {
    let line_len = |outcome: PermissionOutcome| {
        rpc::response_line(id, &RequestPermissionResponse { outcome }).map_or(0, |l| l.len())
    };
    request
        .options
        .iter()
        .filter(|o| usable_option(&o.option_id))
        .map(|o| {
            line_len(PermissionOutcome::Selected {
                option_id: o.option_id.clone(),
            })
        })
        .chain([line_len(PermissionOutcome::Cancelled)])
        .max()
        .unwrap_or(0)
}

/// An option id the link may select — the answer echoes it.
fn usable_option(option_id: &str) -> bool {
    option_id.len() <= MAX_REQUEST_ID_BYTES
}

/// Whether the worker should still ask the guest: the entry of this admission is open and before its deadline.
pub(super) fn awaits_guest(inner: &Inner, st: &State, gen: u64, id: &Id, admission: u64) -> bool {
    st.gen == gen
        && st
            .perms
            .entries
            .get(&(gen, id.clone()))
            .is_some_and(|e| e.seq == admission && inner.clock.now() < e.deadline)
}

/// Settles one entry with `answer` under the state lock — the deadline checked here for a guest answer — and queues the answer.
///   `admission` = the entry the answer is for (the worker's); `None` settles whatever entry holds the key (the pump, a cancel,
///   the expiry — each found it under this lock). A settled or discarded entry, or one admitted later under the same id, is
///   not touched: the late answer is dropped.
pub(super) fn settle(
    inner: &Inner,
    st: &mut State,
    key: &(u64, Id),
    admission: Option<u64>,
    answer: Answer,
) {
    let agent = inner.core().id();
    if st.gen != key.0 {
        tracing::debug!(%agent, id = ?key.1, "acp: permission answer for a retired generation dropped");
        return;
    }
    let current = st
        .perms
        .entries
        .get(key)
        .is_some_and(|e| admission.is_none_or(|n| n == e.seq));
    let Some(entry) = current.then(|| st.perms.entries.remove(key)).flatten() else {
        tracing::debug!(%agent, id = ?key.1, "acp: late permission answer dropped");
        return;
    };
    st.perms.pending_bytes -= entry.reply_bound;
    let answer = match answer {
        Answer::Guest(_) if inner.clock.now() >= entry.deadline => {
            Answer::Unavailable(Unavailable::Expired)
        }
        other => other,
    };
    let choice = choose(&entry.request, answer, inner.overrides_permission);
    match &choice.note {
        Note::Guest | Note::Default | Note::Cancelled => {}
        Note::UnknownOption => {
            tracing::warn!(%agent, id = ?key.1, "acp: permission answer names an option id that was not offered or is over 1 KiB; answered fail-closed")
        }
        Note::FailClosed(why) => {
            tracing::warn!(%agent, id = ?key.1, why, "acp: permission answered fail-closed")
        }
        Note::NoRejectOption(why) => {
            tracing::warn!(%agent, id = ?key.1, why, "acp: permission request without a reject option answered cancelled")
        }
    }
    if choice.link_rejected {
        st.turn
            .remember_refused(&entry.request.tool_call.tool_call_id);
    }
    let outcome_word = match &choice.outcome {
        PermissionOutcome::Cancelled => "cancelled",
        PermissionOutcome::Selected { .. } => "selected",
    };
    tracing::debug!(%agent, id = ?key.1, outcome = outcome_word, how = choice.note.word(), "acp: permission answer");
    match rpc::response_line(
        &key.1,
        &RequestPermissionResponse {
            outcome: choice.outcome,
        },
    ) {
        Ok(line) => st.queue_reserved_line(line),
        Err(e) => {
            // A response of strings cannot fail to serialize; if it ever did, the reserve slot is given back.
            st.perms.written();
            tracing::warn!(%agent, "acp: permission answer serialization failed: {e}");
        }
    }
    inner.wake.notify_all();
}

/// Every open entry of this generation settled `cancelled`, in receipt order — before the cancel queues `session/cancel`.
pub(super) fn cancel_all(inner: &Inner, st: &mut State) {
    for key in keys_in_receipt_order(st, |_| true) {
        settle(inner, st, &key, None, Answer::Cancelled);
    }
}

/// The hold thread's expiry: every open entry past its deadline settled "Unavailable", in receipt order, whatever the worker
///   is doing.
pub(super) fn expire(inner: &Inner, st: &mut State) {
    #[cfg(test)]
    if inner
        .seams
        .expiry_paused
        .load(std::sync::atomic::Ordering::SeqCst)
    {
        return;
    }
    if st.perms.entries.is_empty() {
        return;
    }
    let now = inner.clock.now();
    for key in keys_in_receipt_order(st, |e| now >= e.deadline) {
        settle(
            inner,
            st,
            &key,
            None,
            Answer::Unavailable(Unavailable::Expired),
        );
    }
}

fn keys_in_receipt_order(st: &State, wanted: impl Fn(&Entry) -> bool) -> Vec<(u64, Id)> {
    let mut keys: Vec<(u64, &(u64, Id))> = st
        .perms
        .entries
        .iter()
        .filter(|(_, e)| wanted(e))
        .map(|(k, e)| (e.seq, k))
        .collect();
    keys.sort_by_key(|(seq, _)| *seq);
    keys.into_iter().map(|(_, k)| k.clone()).collect()
}

/// How an answer was chosen, for the log.
enum Note {
    Guest,
    Default,
    Cancelled,
    UnknownOption,
    FailClosed(&'static str),
    NoRejectOption(&'static str),
}

impl Note {
    fn word(&self) -> &'static str {
        match self {
            Self::Guest => "guest",
            Self::Default => "default",
            Self::Cancelled => "cancelled",
            Self::UnknownOption | Self::FailClosed(_) | Self::NoRejectOption(_) => "fail-closed",
        }
    }
}

struct Choice {
    outcome: PermissionOutcome,
    /// The link itself sent a rejection — the tool's failed end shows `Refused` (ADR-0241 decision 7).
    link_rejected: bool,
    note: Note,
}

/// The answer policy: an option id the guest names that is in the request is selected; no answer is the host default (the
///   first `allow_once`, else `allow_always`); "Unavailable" or an unusable id from a harness that overrides the answer is
///   fail-closed (the first `reject_once`, else `reject_always`, else `cancelled`); for one that does not, "Unavailable" answers
///   the default. A request with no allow option gets the fail-closed choice. An option whose id is over
///   `MAX_REQUEST_ID_BYTES` counts as not offered.
// ADR-0475 decision 19
fn choose(request: &RequestPermissionRequest, answer: Answer, overrides: bool) -> Choice {
    let offered = || {
        request
            .options
            .iter()
            .filter(|o| usable_option(&o.option_id))
    };
    let first = |kinds: [PermissionOptionKind; 2]| {
        kinds
            .into_iter()
            .find_map(|kind| offered().find(|o| o.kind == kind))
    };
    let fail_closed = |why: &'static str, note: Note| match first([
        PermissionOptionKind::RejectOnce,
        PermissionOptionKind::RejectAlways,
    ]) {
        Some(option) => Choice {
            outcome: PermissionOutcome::Selected {
                option_id: option.option_id.clone(),
            },
            link_rejected: true,
            note,
        },
        None => Choice {
            outcome: PermissionOutcome::Cancelled,
            link_rejected: false,
            note: Note::NoRejectOption(why),
        },
    };
    let default = || match first([
        PermissionOptionKind::AllowOnce,
        PermissionOptionKind::AllowAlways,
    ]) {
        Some(option) => Choice {
            outcome: PermissionOutcome::Selected {
                option_id: option.option_id.clone(),
            },
            link_rejected: false,
            note: Note::Default,
        },
        None => fail_closed("no allow option", Note::FailClosed("no allow option")),
    };
    match answer {
        Answer::Cancelled => Choice {
            outcome: PermissionOutcome::Cancelled,
            link_rejected: false,
            note: Note::Cancelled,
        },
        Answer::Guest(Some(id)) => match offered().find(|o| o.option_id == id) {
            Some(option) => Choice {
                outcome: PermissionOutcome::Selected {
                    option_id: option.option_id.clone(),
                },
                link_rejected: false,
                note: Note::Guest,
            },
            None => fail_closed("unknown option id", Note::UnknownOption),
        },
        Answer::Guest(None) => default(),
        Answer::Unavailable(why) if overrides => {
            fail_closed(why.word(), Note::FailClosed(why.word()))
        }
        Answer::Unavailable(_) => default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(options: &[(&str, &str)]) -> RequestPermissionRequest {
        let options: Vec<serde_json::Value> = options
            .iter()
            .map(|(id, kind)| json!({ "optionId": id, "name": id, "kind": kind }))
            .collect();
        serde_json::from_value(json!({
            "sessionId": "s",
            "toolCall": { "toolCallId": "t" },
            "options": options,
        }))
        .unwrap()
    }

    fn picked(choice: &Choice) -> Option<&str> {
        match &choice.outcome {
            PermissionOutcome::Selected { option_id } => Some(option_id.as_str()),
            PermissionOutcome::Cancelled => None,
        }
    }

    const ALL: [(&str, &str); 4] = [
        ("deny-always", "reject_always"),
        ("allow-always", "allow_always"),
        ("deny", "reject_once"),
        ("allow", "allow_once"),
    ];

    #[test]
    fn a_guest_option_in_the_request_is_selected_and_an_unknown_one_is_fail_closed() {
        let req = request(&ALL);
        let chosen = choose(&req, Answer::Guest(Some("allow-always".into())), true);
        assert_eq!(picked(&chosen), Some("allow-always"));
        assert!(!chosen.link_rejected);
        let unknown = choose(&req, Answer::Guest(Some("nope".into())), true);
        assert_eq!(picked(&unknown), Some("deny"));
        assert!(unknown.link_rejected);
    }

    #[test]
    fn no_answer_is_the_first_allow_once_then_allow_always() {
        assert_eq!(
            picked(&choose(&request(&ALL), Answer::Guest(None), true)),
            Some("allow")
        );
        let always_only = request(&[("deny", "reject_once"), ("a", "allow_always")]);
        assert_eq!(
            picked(&choose(&always_only, Answer::Guest(None), false)),
            Some("a")
        );
    }

    #[test]
    fn unavailable_is_fail_closed_only_for_a_harness_that_overrides() {
        for why in [
            Unavailable::Expired,
            Unavailable::Overflow,
            Unavailable::Screened,
            Unavailable::Trapped,
            Unavailable::Busy,
        ] {
            let closed = choose(&request(&ALL), Answer::Unavailable(why), true);
            assert_eq!(picked(&closed), Some("deny"), "{why:?}");
            assert!(closed.link_rejected);
            let open = choose(&request(&ALL), Answer::Unavailable(why), false);
            assert_eq!(picked(&open), Some("allow"), "{why:?}");
            assert!(!open.link_rejected);
        }
    }

    #[test]
    fn fail_closed_takes_reject_always_without_reject_once_and_cancels_without_either() {
        let always = request(&[("allow", "allow_once"), ("never", "reject_always")]);
        assert_eq!(
            picked(&choose(
                &always,
                Answer::Unavailable(Unavailable::Busy),
                true
            )),
            Some("never")
        );
        let none = request(&[("allow", "allow_once")]);
        let cancelled = choose(&none, Answer::Unavailable(Unavailable::Busy), true);
        assert_eq!(picked(&cancelled), None);
        assert!(!cancelled.link_rejected);
    }

    #[test]
    fn a_request_with_no_allow_option_gets_the_fail_closed_choice() {
        let req = request(&[("deny", "reject_once")]);
        let chosen = choose(&req, Answer::Guest(None), false);
        assert_eq!(picked(&chosen), Some("deny"));
        assert!(chosen.link_rejected);
    }

    #[test]
    fn an_over_long_option_id_is_never_selected() {
        let long = "x".repeat(MAX_REQUEST_ID_BYTES + 1);
        let only_long = request(&[(&long, "allow_once"), (&long, "reject_once")]);
        assert_eq!(
            picked(&choose(&only_long, Answer::Guest(None), false)),
            None
        );
        assert_eq!(
            picked(&choose(&only_long, Answer::Guest(Some(long.clone())), true)),
            None,
            "a guest naming it gets the fail-closed choice"
        );
        let mixed = request(&[(&long, "allow_once"), ("ok", "allow_always")]);
        assert_eq!(
            picked(&choose(&mixed, Answer::Guest(None), false)),
            Some("ok")
        );
    }

    #[test]
    fn the_worst_answer_size_counts_only_usable_option_ids() {
        let long = "x".repeat(MAX_REQUEST_ID_BYTES + 1);
        let id = Id::Number(7);
        let cancelled = worst_reply_bytes(&id, &request(&[(&long, "allow_once")]));
        let short = worst_reply_bytes(&id, &request(&[("a", "allow_once")]));
        let fit = "y".repeat(MAX_REQUEST_ID_BYTES);
        let longest =
            worst_reply_bytes(&id, &request(&[("a", "allow_once"), (&fit, "reject_once")]));
        assert!(cancelled < MAX_REQUEST_ID_BYTES, "{cancelled}");
        assert!(
            short < longest && longest > MAX_REQUEST_ID_BYTES,
            "{short} {longest}"
        );
    }

    #[test]
    fn a_cancelled_turn_answers_cancelled() {
        let chosen = choose(&request(&ALL), Answer::Cancelled, true);
        assert_eq!(picked(&chosen), None);
        assert!(!chosen.link_rejected);
    }
}
