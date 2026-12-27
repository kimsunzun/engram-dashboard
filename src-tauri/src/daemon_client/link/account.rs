//! Why a connection was not used after the check of the listener's OS account (ADR-0395 decision 6), and the dial failure that becomes.
//!
//! - The check itself is the endpoint source's ([`EndpointSource::verify_server`](super::endpoint::EndpointSource::verify_server)); the one for this machine's daemon is `pc::daemon::account`.
//! - Where it is asked: the link's dialer asks the endpoint source after each dial (`link::dialer` — the refusal reaches the band through the
//!   registration's `RefusalSlot`).
// ADR-0395

use engram_dashboard_transport::{CloseCode, DialFailure, LinkError};

/// The English refusal texts — for logs and the `AuthRejected` answer; the band shows its own translated words (`src/i18n`).
pub const OTHER_ACCOUNT: &str =
    "this daemon belongs to another Windows account — use a separate folder per account";
pub const UNVERIFIED: &str = "could not verify the daemon's account — run the app and Engram the same way, both elevated or both not";
/// The failed attempt when the listener went away during its check.
pub const LISTENER_GONE: &str = "the daemon listener went away during its account check";

/// Why the shell refused to send its token on a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRefusal {
    /// The listener runs under another OS account.
    OtherAccount,
    /// Its account could not be read (fail closed).
    Unverified,
}

impl AccountRefusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::OtherAccount => OTHER_ACCOUNT,
            Self::Unverified => UNVERIFIED,
        }
    }
}

/// Why the account check did not pass. Either way nothing is sent on that connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckFailure {
    /// A terminal refusal — redialing meets the same listener.
    Refused(AccountRefusal),
    /// The connection or its owner went away during the lookup — one failed attempt.
    Vanished,
}

/// The dial failure for a failed check: a refusal is terminal (no redial), a vanished listener is one failed attempt.
pub fn dial_failure(failure: CheckFailure) -> DialFailure {
    match failure {
        CheckFailure::Refused(refusal) => DialFailure::Refused {
            code: CloseCode::HANDSHAKE_REJECTED,
            reason: refusal.message().to_owned(),
        },
        CheckFailure::Vanished => LinkError::new(LISTENER_GONE).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_is_terminal_and_a_vanished_listener_one_failed_attempt() {
        for (refusal, text) in [
            (AccountRefusal::OtherAccount, OTHER_ACCOUNT),
            (AccountRefusal::Unverified, UNVERIFIED),
        ] {
            assert_eq!(
                dial_failure(CheckFailure::Refused(refusal)),
                DialFailure::Refused {
                    code: CloseCode::HANDSHAKE_REJECTED,
                    reason: text.to_owned(),
                }
            );
        }
        assert!(matches!(
            dial_failure(CheckFailure::Vanished),
            DialFailure::Unreachable(e) if e.message == LISTENER_GONE
        ));
    }
}
