//! What follows when the daemon refuses a connection: the runner's rule ([`RefusalRule`]), asked by routing at each refusal; the driver carries it out (`daemon_client::connection`).
//! - The PC's rule is [`StopAtOnce`]. A runner with another one hands it in with the link's other parts (`daemon_client::LinkRules`).
//! - Not asked about what this app itself would not dial or talk to (the version in the record, the listener's OS account, no PC added): that always stops.
// ADR-0346 · ADR-0551 · ADR-0554

use std::time::Duration;

use engram_dashboard_transport::LinkRefusal;

use crate::daemon_client::Band;

/// When a refused link is dialed again without anyone connecting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NextTry {
    /// Not at all.
    Never,
    /// Once when the app comes back to the front, or the network changes.
    OnReturn,
    /// After this wait, and at once on a return or a network change. Only while the app is in front.
    After(Duration),
}

/// The answer to one refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AfterRefusal {
    pub band: Band,
    pub next: NextTry,
}

pub trait RefusalRule: Send + Sync {
    /// Whether some refusal is asked again. `false` = every refusal is the last word, whatever [`Self::after`] says its band is: the handshake ends at the daemon's `Error` frame without waiting
    /// for the close code, and the transport itself dials no refusal again (`Policy::retry_refused`), so nothing depends on how fast the driver acts.
    fn asks_again(&self) -> bool {
        true
    }

    /// `refusal` = what the daemon said; `None` = a close code that names no refusal of ours. `asking_for` = how long this link has been getting the same answer.
    /// Runs on the connection driver, so it must not block.
    fn after(&self, refusal: Option<LinkRefusal>, asking_for: Duration) -> AfterRefusal;
}

/// No refusal gets better by asking again: the daemon and the app are on one machine.
// ADR-0346
#[derive(Debug, Clone, Copy, Default)]
pub struct StopAtOnce;

impl RefusalRule for StopAtOnce {
    fn asks_again(&self) -> bool {
        false
    }

    fn after(&self, _refusal: Option<LinkRefusal>, _asking_for: Duration) -> AfterRefusal {
        AfterRefusal {
            band: Band::NotConnected { refused: true },
            next: NextTry::Never,
        }
    }
}
