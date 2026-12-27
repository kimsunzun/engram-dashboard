//! The link of a phone that knows no PC yet: its endpoint source says so, which ends each connect at once (`Current::NoPcAdded`), and nothing is ever dialed.

use std::sync::Arc;

use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_transport::{
    Address, DialFailure, Dialer, LinkError, LinkRx, LinkTx, SocketEnds,
};
use futures_util::future::BoxFuture;

use crate::daemon_client::connection::AttachedSink;
use crate::daemon_client::link::account::{AccountRefusal, CheckFailure};
use crate::daemon_client::link::endpoint::{Current, EndpointSource};
use crate::daemon_client::LinkParts;

struct NoPc;

impl EndpointSource for NoPc {
    fn current(&self) -> Current {
        Current::NoPcAdded
    }

    fn verify_server(&self, _ends: Option<SocketEnds>) -> Result<(), CheckFailure> {
        Err(CheckFailure::Refused(AccountRefusal::Unverified))
    }
}

impl Dialer for NoPc {
    fn dial(
        &self,
        _addr: &Address,
    ) -> BoxFuture<'_, Result<(Box<dyn LinkTx>, Box<dyn LinkRx>), DialFailure>> {
        Box::pin(async { Err(LinkError::new("a phone without a PC dials nothing").into()) })
    }
}

/// Nobody starts a daemon here, so nobody waits for one that came up.
impl AttachedSink for NoPc {
    fn attached(&self, _daemon: ProcessIdentity) {}
}

pub(super) fn parts() -> LinkParts {
    LinkParts {
        dialer: Arc::new(NoPc),
        source: Arc::new(NoPc),
        attached: Arc::new(NoPc),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // What a connect makes of it (its own band, no retry) = `daemon_client::connection`'s tests.
    #[tokio::test]
    async fn a_phone_without_a_pc_says_so_and_dials_nothing() {
        let parts = parts();
        assert_eq!(parts.source.current(), Current::NoPcAdded);
        assert!(parts
            .dialer
            .dial(&Address::new("ws://127.0.0.1:1"))
            .await
            .is_err());
    }
}
