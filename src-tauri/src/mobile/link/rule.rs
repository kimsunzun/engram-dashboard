//! What the phone does after each answer of the PC's door ([`PhoneRule`]).
// ADR-0554

use std::sync::Arc;
use std::time::Duration;

use engram_dashboard_protocol::PROTOCOL_VERSION;
use engram_dashboard_transport::LinkRefusal;

use super::store::Store;
use crate::daemon_client::link::after_refusal::{AfterRefusal, NextTry, RefusalRule};
use crate::daemon_client::{Band, OlderSide};

/// A phone that waits to be added asks this often, for [`EAGER_FOR`].
pub(super) const EAGER: Duration = Duration::from_secs(4);
pub(super) const EAGER_FOR: Duration = Duration::from_secs(10 * 60);
/// After that, and while phone access is off.
pub(super) const SLOW: Duration = Duration::from_secs(60);

pub(super) struct PhoneRule {
    pub(super) store: Arc<Store>,
}

impl RefusalRule for PhoneRule {
    fn after(&self, refusal: Option<LinkRefusal>, asking_for: Duration) -> AfterRefusal {
        let (band, next) = match refusal {
            Some(LinkRefusal::NotAdded) if self.store.connected_before() => {
                (Band::NotAdded { removed: true }, NextTry::Never)
            }
            Some(LinkRefusal::NotAdded) => (
                Band::NotAdded { removed: false },
                NextTry::After(if asking_for < EAGER_FOR { EAGER } else { SLOW }),
            ),
            Some(LinkRefusal::AccessOff) => (Band::AccessOff, NextTry::After(SLOW)),
            Some(LinkRefusal::Version { number }) => (
                Band::OtherVersion {
                    older: number.and_then(older_side),
                },
                NextTry::OnReturn,
            ),
            Some(LinkRefusal::NotAccepted) => {
                (Band::NotConnected { refused: true }, NextTry::OnReturn)
            }
            // No word about this phone: the PC cannot take links now, or closed for a reason of the link itself.
            Some(LinkRefusal::GoingAway) | None => {
                (Band::NotConnected { refused: false }, NextTry::After(SLOW))
            }
        };
        AfterRefusal { band, next }
    }
}

/// The side to update, when the PC speaks version `pc`.
fn older_side(pc: u32) -> Option<OlderSide> {
    match pc.cmp(&PROTOCOL_VERSION) {
        std::cmp::Ordering::Less => Some(OlderSide::Pc),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(OlderSide::App),
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::tests::{pc, store};
    use super::super::store::Edit;
    use super::*;

    const START: Duration = Duration::ZERO;

    // Table 5.1 of the phone link's design, row by row.
    #[test]
    fn each_answer_has_its_band_and_its_next_try() {
        let (_dir, store) = store();
        store.set(Edit::Pc(pc(1)));
        let rule = PhoneRule {
            store: store.clone(),
        };
        let after = |refusal, asking_for| {
            let AfterRefusal { band, next } = rule.after(refusal, asking_for);
            (band, next)
        };
        let waiting = Band::NotAdded { removed: false };
        let not_added = Some(LinkRefusal::NotAdded);
        assert_eq!(after(not_added, START), (waiting, NextTry::After(EAGER)));
        assert_eq!(
            after(not_added, EAGER_FOR - Duration::from_millis(1)),
            (waiting, NextTry::After(EAGER))
        );
        assert_eq!(after(not_added, EAGER_FOR), (waiting, NextTry::After(SLOW)));

        for asking_for in [START, EAGER_FOR] {
            assert_eq!(
                after(Some(LinkRefusal::AccessOff), asking_for),
                (Band::AccessOff, NextTry::After(SLOW))
            );
        }
        for (number, older) in [
            (Some(PROTOCOL_VERSION - 1), Some(OlderSide::Pc)),
            (Some(PROTOCOL_VERSION + 1), Some(OlderSide::App)),
            (Some(PROTOCOL_VERSION), None),
            (None, None),
        ] {
            assert_eq!(
                after(Some(LinkRefusal::Version { number }), START),
                (Band::OtherVersion { older }, NextTry::OnReturn),
                "{number:?}"
            );
        }

        assert!(store.connected(store.admission()));
        assert_eq!(
            after(not_added, START),
            (Band::NotAdded { removed: true }, NextTry::Never)
        );
        // Asked again by the person: waiting, as if never connected.
        store.set(Edit::AskAgain);
        assert_eq!(after(not_added, START), (waiting, NextTry::After(EAGER)));
    }
}
