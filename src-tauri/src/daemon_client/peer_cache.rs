//! The last peer state the shell relayed to the webviews — for a page that starts listening after the daemon's push: the daemon pushes
//!   when the shell subscribes (its UI built), usually before main's page listens, and main's approval popup would otherwise wait for
//!   the next change (ADR-0468).
//! - The connection driver relays a peer state only from the open connection, and writes it here right before it emits the same copy,
//!   on its one serialized relay path (`connection::relay_broadcast`) — so a read is never older than a peer state a page already saw.
//! - That connection's end clears it, so a late copy of an ended connection is never served.
//! - A read is a copy and never asks the daemon: a `peer.*` call would make this PC's ID on first use (ADR-0389 d3).
// ADR-0468

use std::sync::Mutex;

use engram_dashboard_base::sync;
use engram_dashboard_protocol::PeerState;
use engram_dashboard_transport::Generation;

/// One shell's cached peer state (module head). The lock is a leaf.
#[derive(Debug, Default)]
pub(crate) struct PeerStateCache {
    last: Mutex<Option<(Generation, PeerState)>>,
}

impl PeerStateCache {
    /// `state` was relayed from connection `generation`; kept only while that is the `open` connection.
    pub(crate) fn relayed(
        &self,
        open: Option<Generation>,
        generation: Generation,
        state: &PeerState,
    ) {
        if open == Some(generation) {
            *sync::lock(&self.last) = Some((generation, state.clone()));
        }
    }

    /// Connection `generation` ended — its copy (or an older one) goes.
    pub(crate) fn link_down(&self, generation: Generation) {
        let mut last = sync::lock(&self.last);
        if last.as_ref().is_some_and(|(kept, _)| *kept <= generation) {
            *last = None;
        }
    }

    pub(crate) fn current(&self) -> Option<PeerState> {
        sync::lock(&self.last)
            .as_ref()
            .map(|(_, state)| state.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(word: &str) -> PeerState {
        PeerState {
            state: word.into(),
            reason: None,
            id: None,
            addresses: vec![],
            network: None,
            name: None,
            endpoint: "off".into(),
            endpoint_error: None,
            pcs: vec![],
            knocks: vec![],
            nearby: vec![],
            accept_new: Default::default(),
            requests: vec![],
            actions: vec![],
        }
    }

    const G1: Generation = Generation(1);
    const G2: Generation = Generation(2);

    #[test]
    fn empty_until_the_open_connection_relays_one_and_the_last_copy_wins() {
        let cache = PeerStateCache::default();
        assert_eq!(cache.current(), None);
        cache.relayed(Some(G1), G1, &state("a"));
        assert_eq!(cache.current().map(|s| s.state), Some("a".into()));
        cache.relayed(Some(G1), G1, &state("b"));
        assert_eq!(cache.current().map(|s| s.state), Some("b".into()));
    }

    #[test]
    fn a_copy_from_a_connection_that_is_not_the_open_one_is_not_kept() {
        let cache = PeerStateCache::default();
        cache.relayed(None, G1, &state("tail"));
        assert_eq!(cache.current(), None, "no open connection");
        cache.relayed(Some(G2), G2, &state("new"));
        cache.relayed(Some(G2), G1, &state("old"));
        assert_eq!(cache.current().map(|s| s.state), Some("new".into()));
    }

    #[test]
    fn the_connection_s_end_clears_its_copy_but_not_a_newer_one() {
        let cache = PeerStateCache::default();
        cache.relayed(Some(G1), G1, &state("a"));
        cache.link_down(G1);
        assert_eq!(cache.current(), None);
        cache.relayed(Some(G2), G2, &state("b"));
        cache.link_down(G1);
        assert_eq!(
            cache.current().map(|s| s.state),
            Some("b".into()),
            "an older end leaves it"
        );
    }
}
