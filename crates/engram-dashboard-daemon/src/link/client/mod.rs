//! The phones' side of the daemon's client link (ADR-0552). A phone speaks the PC app's protocol and is served by the same connection server,
//!   through a door of its own: [`super::server::Server::serve_phone`]. The peer link owns the endpoint both kinds of visitors reach; a link that
//!   came in on the phones' protocol is handed to that door with the admission it was accepted under (`crate::phone::admission`).
//!
//! The order at the door, each step covering a removal at any point before it:
//! 1. the admission is in the book under the phone's ID since the accept gate asked the list (`AdmissionBook::admit`), so a cut finds it from there on;
//!    one that finds it before the link gets to the door is said in the handshake, with its reason;
//! 2. the first frame's version is checked;
//! 3. [`PhoneGate`] is asked again — the list may have changed since the link was accepted;
//! 4. the phone counts as connected, unless its admission was cut meanwhile, and the connection is entered;
//! 5. it is greeted, and no frame of the greeting is queued after a cut.
//!
//! The hand-over: the peer link holds a [`DoorSlot`], because it may be up before the server is. ★Until the server is bound, and once the daemon's
//!   stop began, the accept gate closes a phone's link with "going away"★; one already past the gate then is closed by the server
//!   ([`super::server::Server::run`]). The phone dials again either way.
//!
//! ★Neither door is reached through the other★: a phone's link has no socket ends, which the local account check refuses, and this door has no
//!   token. The door is chosen by the protocol the link came in on, never by an empty token.
// ADR-0552, ADR-0553

use std::any::Any;
use std::sync::{Arc, OnceLock};

use engram_dashboard_transport::{Accepted, Close, Peer, Wire};

use super::peer::id::PeerId;
use super::server::Server;
use crate::phone::admission::{Admission, AdmissionBook, PhoneCut};

/// The list of phones and its switch, as the door asks them. Answers from memory, without blocking.
pub(crate) trait PhoneGate: Send + Sync {
    /// May this phone link now? Asked once its first frame was accepted, before it counts as connected.
    fn may_link(&self, phone: &PeerId) -> Result<(), PhoneCut>;

    /// The phone was let in and is greeted now: it counts as connected until its admission is cut or the answer is dropped. Called with the admission's mark held open
    ///   (`admission::Mark::while_open`), so it neither waits nor cuts.
    fn linked(self: Arc<Self>, admission: &Admission) -> Box<dyn Any + Send>;
}

/// Where the peer link hands over a phone's link it accepted. A clone is the same slot.
#[derive(Clone, Default)]
pub(crate) struct DoorSlot(Arc<OnceLock<Arc<Server>>>);

impl DoorSlot {
    /// Once per daemon, as soon as the server exists.
    pub(crate) fn bind(&self, server: Arc<Server>) {
        if self.0.set(server).is_err() {
            tracing::error!("the phones' door was bound twice — the first server stays");
        }
    }

    pub(crate) fn is_bound(&self) -> bool {
        self.0.get().is_some()
    }

    /// Serves the link on a task of its own ([`Server::serve_phone`]). Call it inside the tokio runtime.
    pub(crate) fn hand_over(
        &self,
        accepted: Accepted,
        admission: Admission,
        gate: Arc<dyn PhoneGate>,
    ) {
        match self.0.get() {
            Some(server) => {
                tokio::spawn(server.serve_phone(accepted, admission, gate));
            }
            // The gate lets no phone in while the slot is empty, and a slot is never emptied. Dropping the link closes it.
            None => {
                tracing::error!("a phone's link was accepted before the door was bound — closed")
            }
        }
    }
}

/// What the peer link needs to let phones in: the daemon's one book of admissions and the door behind the accept gate.
#[derive(Clone, Default)]
pub(crate) struct Phones {
    pub(crate) admissions: AdmissionBook,
    pub(crate) door: DoorSlot,
}

/// ★The one place that chooses how a phone is told why it is refused★.
///
/// Each reason has a close code of its own, which a phone that is still dialing reads back as a [`LinkRefusal`]; no text of ours decides anything
///   there. ★A phone cut on a live link sees only that the link is gone★ and reads why at its next dial, from the accept gate.
// ADR-0554, ADR-0342
pub(crate) mod refusal {
    use engram_dashboard_transport::LinkRefusal;

    use crate::link::auth::Refusal;
    use crate::phone::admission::PhoneCut;

    pub(crate) fn of(why: PhoneCut) -> LinkRefusal {
        match why {
            PhoneCut::NotAdded => LinkRefusal::NotAdded,
            PhoneCut::AccessOff => LinkRefusal::AccessOff,
            PhoneCut::GoingAway => LinkRefusal::GoingAway,
        }
    }

    /// The first frame was refused — the version, or not a first frame at all (no phone of ours sends that).
    pub(crate) fn of_first_frame(refused: &Refusal) -> LinkRefusal {
        match refused.server_version {
            Some(number) => LinkRefusal::Version {
                number: Some(number),
            },
            None => LinkRefusal::NotAccepted,
        }
    }
}

/// Closes a phone's link that lost its rights. What was already sent goes out first only when the daemon itself is leaving; a phone that is not
///   let in any more gets nothing further.
pub(crate) fn close<W: Wire>(peer: &Peer<W>, why: PhoneCut) {
    let Close { code, reason } = refusal::of(why).close();
    match why {
        PhoneCut::NotAdded | PhoneCut::AccessOff => peer.abort(code, reason),
        PhoneCut::GoingAway => {
            let _closing = peer.close_after_flush(code, reason);
        }
    }
}
