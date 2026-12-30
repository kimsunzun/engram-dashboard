//! The last peer state and the last agent rows of the other PCs the shell relayed to the webviews — for a page that starts listening
//!   after the daemon's push: the daemon pushes when the shell subscribes (its UI built), usually before main's page listens, and main's
//!   approval popup (ADR-0468) and an agent tree (ADR-0550) would otherwise wait for the next change.
//! - The connection driver relays them only from the open connection, and writes them here right before it emits the same copy,
//!   on its one serialized relay path (`connection::relay_broadcast`) — so a read is never older than a copy a page already saw.
//! - That connection's end clears it, so a late copy of an ended connection is never served.
//! - A read is a copy and never asks the daemon: a `peer.*` call would make this PC's ID on first use (ADR-0389 d3).
// ADR-0468, ADR-0550

use std::sync::Mutex;

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{PeerAgents, PeerState};
use engram_dashboard_transport::Generation;

/// One relayed value with the connection it came from. The lock is a leaf.
#[derive(Debug)]
struct Last<T>(Mutex<Option<(Generation, T)>>);

impl<T> Default for Last<T> {
    fn default() -> Self {
        Self(Mutex::new(None))
    }
}

impl<T: Clone> Last<T> {
    fn relayed(&self, open: Option<Generation>, generation: Generation, value: &T) {
        if open == Some(generation) {
            *sync::lock(&self.0) = Some((generation, value.clone()));
        }
    }

    fn link_down(&self, generation: Generation) {
        let mut last = sync::lock(&self.0);
        if last.as_ref().is_some_and(|(kept, _)| *kept <= generation) {
            *last = None;
        }
    }

    fn current(&self) -> Option<T> {
        sync::lock(&self.0).as_ref().map(|(_, value)| value.clone())
    }
}

/// One shell's cached peer state and agent rows (module head).
#[derive(Debug, Default)]
pub(crate) struct PeerStateCache {
    state: Last<PeerState>,
    agents: Last<PeerAgents>,
}

impl PeerStateCache {
    /// `state` was relayed from connection `generation`; kept only while that is the `open` connection.
    pub(crate) fn relayed(
        &self,
        open: Option<Generation>,
        generation: Generation,
        state: &PeerState,
    ) {
        self.state.relayed(open, generation, state);
    }

    /// [`Self::relayed`] for the agent rows.
    pub(crate) fn relayed_agents(
        &self,
        open: Option<Generation>,
        generation: Generation,
        agents: &PeerAgents,
    ) {
        self.agents.relayed(open, generation, agents);
    }

    /// Connection `generation` ended — its copies (or older ones) go.
    pub(crate) fn link_down(&self, generation: Generation) {
        self.state.link_down(generation);
        self.agents.link_down(generation);
    }

    pub(crate) fn current(&self) -> Option<PeerState> {
        self.state.current()
    }

    pub(crate) fn current_agents(&self) -> Option<PeerAgents> {
        self.agents.current()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(word: &str) -> PeerState {
        PeerState {
            state: word.into(),
            retrying: false,
            reason: None,
            id: None,
            addresses: vec![],
            network: None,
            name: None,
            endpoint: "off".into(),
            endpoint_error: None,
            endpoint_reason: None,
            pcs: vec![],
            knocks: vec![],
            phone_access: false,
            phones: Vec::new(),
            nearby: vec![],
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
