//! The phones' side of the daemon's client link (ADR-0552). A phone speaks the PC app's protocol and is served by the same connection server,
//!   through a door of its own: [`super::server::Server::serve_phone`]. The peer link owns the endpoint both kinds of visitors reach; a link that
//!   came in on the phones' protocol is handed to that door with the admission it was accepted under (`crate::phone::admission`).
//!
//! The order at the door, each step covering a removal at any point before it:
//! 1. the admission is in the book under the phone's ID (`AdmissionBook::admit`), so a cut finds it from here on;
//! 2. the first frame's version is checked;
//! 3. [`PhoneGate`] is asked again — the list may have changed since the link was accepted;
//! 4. the connection is entered and greeted.
//!
//! ★Neither door is reached through the other★: a phone's link has no socket ends, which the local account check refuses, and this door has no
//!   token. The door is chosen by the protocol the link came in on, never by an empty token.
// ADR-0552, ADR-0553

use engram_dashboard_transport::{Close, Peer, Wire};

use super::peer::id::PeerId;
use crate::phone::admission::PhoneCut;

/// May this phone link now? Asked with the connection entered and before it is greeted; answers from memory, without blocking.
pub(crate) trait PhoneGate: Send + Sync {
    fn may_link(&self, phone: &PeerId) -> Result<(), PhoneCut>;
}

/// ★The one place that chooses how a phone is told why it is refused★.
///
/// Each reason has a close code of its own, which the phone reads back as a [`LinkRefusal`]; no text of ours decides anything there.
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
