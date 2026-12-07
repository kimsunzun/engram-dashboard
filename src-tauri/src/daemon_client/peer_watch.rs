//! The shell's peer watch — what it tells the daemon with `PeerSubscribe { subscribed }`: `subscribed` = this app's UI is built
//!   (`ui_host` phase `Built` — every window shown, minimized or hidden to the tray alike; `Absent`, `Building` and `Failed` = not).
//!   The daemon then sends the peer state and routes approval questions to the app (the in-app popup in main and any open PC connection
//!   tab) instead of the OS dialog. The layout does not count. The wire flag keeps its name and one-flag shape. Detach is the
//!   connection's own end: the daemon reroutes when the connection drops, and the connection layer sends the last want again on every
//!   connection it opens.
//!
//! Pure — knows nothing of Tauri, sockets or clocks: [`PeerWatch::phase_changed`] returns what to send; the caller sends it
//!   (`super::DaemonClient::peer_ui_phase_changed`).

// ADR-0468 (amends ADR-0410), ADR-0394

use crate::ui_host::UiPhase;

/// What the daemon is told — the field of `AgentCommand::PeerSubscribe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PeerWant {
    pub subscribed: bool,
}

/// One shell's peer watch (module head).
#[derive(Debug, Default)]
pub struct PeerWatch {
    /// What was last handed out to be sent.
    sent: PeerWant,
}

/// What the UI phase wants (module head).
pub(crate) fn peer_want(phase: UiPhase) -> PeerWant {
    PeerWant {
        subscribed: phase == UiPhase::Built,
    }
}

impl PeerWatch {
    pub fn new() -> Self {
        Self::default()
    }

    /// The UI phase changed — `Some` = tell the daemon this now.
    pub(crate) fn phase_changed(&mut self, phase: UiPhase) -> Option<PeerWant> {
        let wanted = peer_want(phase);
        (wanted != self.sent).then(|| {
            self.sent = wanted;
            wanted
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ADR-0468 decision 1
    #[test]
    fn only_a_built_ui_subscribes() {
        for (phase, subscribed) in [
            (UiPhase::Absent, false),
            (UiPhase::Building, false),
            (UiPhase::Built, true),
            (UiPhase::Failed, false),
        ] {
            assert_eq!(peer_want(phase), PeerWant { subscribed }, "{phase:?}");
        }
    }

    #[test]
    fn only_a_change_is_sent() {
        let mut watch = PeerWatch::new();
        assert_eq!(
            watch.phase_changed(UiPhase::Absent),
            None,
            "starts unsubscribed"
        );
        assert_eq!(watch.phase_changed(UiPhase::Building), None);
        assert_eq!(
            watch.phase_changed(UiPhase::Built),
            Some(PeerWant { subscribed: true })
        );
        assert_eq!(
            watch.phase_changed(UiPhase::Built),
            None,
            "no change, nothing sent"
        );
    }

    #[test]
    fn a_failed_build_stays_unsubscribed() {
        let mut watch = PeerWatch::new();
        assert_eq!(watch.phase_changed(UiPhase::Building), None);
        assert_eq!(watch.phase_changed(UiPhase::Failed), None);
    }
}
