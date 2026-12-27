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

use engram_dashboard_transport::{Peer, Wire};

use super::peer::id::PeerId;
use crate::phone::admission::PhoneCut;

/// May this phone link now? Asked with the connection entered and before it is greeted; answers from memory, without blocking.
pub(crate) trait PhoneGate: Send + Sync {
    fn may_link(&self, phone: &PeerId) -> Result<(), PhoneCut>;
}

/// ★The one place that chooses how a phone is told why it is refused★.
///
/// Today's transport carries one terminal refusal ([`CloseCode::HANDSHAKE_REJECTED`]; the iroh dialer reads every other code as "could not
///   connect"), so "not added", "access off" and "version" share it and differ in the close text only, which a phone does not read. Codes of their
///   own, and the daemon's version number with the version refusal, come with the transport's piece (S75 L1) and are chosen here.
pub(crate) mod refusal {
    use engram_dashboard_transport::{CloseCode, RejectKind};

    use crate::phone::admission::PhoneCut;

    /// The first frame was refused — the version, or not a first frame at all.
    pub(crate) const FIRST_FRAME: RejectKind = RejectKind::Terminal;

    pub(crate) fn of(why: PhoneCut) -> (CloseCode, &'static str) {
        match why {
            PhoneCut::NotAdded => (CloseCode::HANDSHAKE_REJECTED, "not added"),
            PhoneCut::AccessOff => (CloseCode::HANDSHAKE_REJECTED, "access off"),
            PhoneCut::GoingAway => (CloseCode::GOING_AWAY, "going away"),
        }
    }
}

/// Closes a phone's link that lost its rights. What was already sent goes out first only when the daemon itself is leaving; a phone that is not
///   let in any more gets nothing further.
pub(crate) fn close<W: Wire>(peer: &Peer<W>, why: PhoneCut) {
    let (code, reason) = refusal::of(why);
    match why {
        PhoneCut::NotAdded | PhoneCut::AccessOff => peer.abort(code, reason),
        PhoneCut::GoingAway => {
            let _closing = peer.close_after_flush(code, reason);
        }
    }
}
