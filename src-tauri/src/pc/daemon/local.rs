//! The daemon on this machine, as the app turns it on and off: the one start (`start`), the one stop path (`shutdown`), their
//! operation watch (`op`), and the client whose link they work with. `DaemonClient` owns the link only and starts and ends no process.
//! - One [`LaunchAdmission`]: the link reports each daemon it reached to the instance the start holds. With two, a published daemon
//!   would look unpublished to Quit, which ends one that `daemon.json` does not name at that moment.
//! - The boot hold is this side's: [`LocalDaemon::on_link`] arms it, a client alone has none.
//! - Nothing here relies on a drop: Quit takes its steps through [`super::control::DaemonControl`], and the process ends with the
//!   client still alive (the command table holds it).
// ADR-0551 · ADR-0442 · ADR-0445

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_transport::ws::WsDialer;
use engram_dashboard_transport::Clock;
use tokio::runtime::Handle;

use super::endpoint::LocalEndpointSource;
use super::op::DaemonOps;
use super::shutdown::{StopPorts, Stopper};
use super::start::{LaunchAdmission, StartPorts, Starter};
use crate::daemon_client::connection::DAEMON;
use crate::daemon_client::link::DaemonKey;
#[cfg(test)]
use crate::daemon_client::AgentNamesSink;
use crate::daemon_client::{DaemonClient, LinkParts, LinkRules, DAEMON_MESSAGE_MAX_BYTES};

/// One per process (`Arc<LocalDaemon>`, managed in setup) — absent, like the client, when the client's runtime could not be made.
pub struct LocalDaemon {
    pub(super) client: Arc<DaemonClient>,
    /// The client's runtime.
    pub(super) rt: Handle,
    pub(super) stopper: Arc<Stopper>,
    /// The one start (ADR-0442): serialization, start tokens, launch admission.
    pub(super) starter: Starter,
}

/// The PC's half of the link [`Self::parts`] made: the folder that link reads and the admission it reports to. [`LocalDaemon::on_link`] takes both from here, so the start and the stop cannot work on another folder or with another admission.
// ADR-0551
pub(crate) struct LocalLink {
    data_dir: PathBuf,
    admission: Arc<LaunchAdmission>,
}

impl LocalLink {
    /// The link of a client to the daemon of `data_dir`, on that client's runtime and clock: ws dialer, that folder's endpoint record (`daemon.json`) — production's, driven in tests on a temporary folder.
    pub(crate) fn parts(rt: &Handle, clock: Arc<dyn Clock>, data_dir: &Path) -> (LinkParts, Self) {
        let admission = Arc::new(LaunchAdmission::new(rt.clone(), clock));
        let link = LinkParts {
            dialer: Arc::new(WsDialer::new(DAEMON_MESSAGE_MAX_BYTES)),
            source: Arc::new(LocalEndpointSource::new(
                DaemonKey::new(DAEMON),
                data_dir.to_path_buf(),
            )),
            attached: admission.clone(),
            rules: LinkRules::local(),
        };
        let local = Self {
            data_dir: data_dir.to_path_buf(),
            admission,
        };
        (link, local)
    }
}

impl LocalDaemon {
    /// Around `client`, whose link reports to `admission` ([`LinkParts::attached`]) — the same instance, or a daemon the link reached
    ///   stays unpublished for Quit. Arms no boot hold.
    fn around(
        client: Arc<DaemonClient>,
        stop: StopPorts,
        start: StartPorts,
        admission: Arc<LaunchAdmission>,
    ) -> Self {
        let rt = client.rt.clone();
        let ops = Arc::new(DaemonOps::new());
        let stopper = Stopper::new(
            rt.clone(),
            stop,
            client.link.control(),
            client.link.clock(),
            ops.clone(),
        );
        let starter = Starter::new(start, ops, admission);
        Self {
            client,
            rt,
            stopper,
            starter,
        }
    }

    /// The production constructor — the PC's runner calls it before any window exists. `client` = the one on the link [`LocalLink::parts`] made together with `local`; the start and the stop path read that link's folder.
    pub(crate) fn on_link(client: Arc<DaemonClient>, local: LocalLink) -> Self {
        let daemon = Self::around(
            client,
            StopPorts::local(&local.data_dir),
            StartPorts::local(&local.data_dir),
            local.admission,
        );
        daemon.hold_bands_for_boot_start();
        daemon
    }

    // ADR-0442: held until the launch start answers (or `attach_at_launch` with the setting off) — before any window exists, so no window's attach precedes it.
    pub(crate) fn hold_bands_for_boot_start(&self) {
        self.client.link.hold_bands_for_boot_start();
    }

    /// The client of this daemon's link.
    pub fn client(&self) -> &Arc<DaemonClient> {
        &self.client
    }
}

#[cfg(test)]
impl LocalDaemon {
    /// On a client over a test network ([`DaemonClient::new_on_link`]), with the stop path's and the start's ports given. No boot hold.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_on_link(
        rt: Handle,
        dialer: Arc<dyn engram_dashboard_transport::Dialer>,
        source: Arc<dyn crate::daemon_client::link::endpoint::EndpointSource>,
        clock: Arc<dyn Clock>,
        events: Arc<dyn crate::daemon_client::events::DaemonEvents>,
        names: Arc<dyn AgentNamesSink>,
        refusal_notice: Arc<dyn crate::daemon_client::refusal::RefusalNotice>,
        stop: StopPorts,
        start: StartPorts,
    ) -> Self {
        Self::new_with_rules(
            rt,
            dialer,
            source,
            clock,
            events,
            names,
            refusal_notice,
            stop,
            start,
            LinkRules::local(),
        )
    }

    /// [`Self::new_on_link`] with another runner's rules for the link.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_rules(
        rt: Handle,
        dialer: Arc<dyn engram_dashboard_transport::Dialer>,
        source: Arc<dyn crate::daemon_client::link::endpoint::EndpointSource>,
        clock: Arc<dyn Clock>,
        events: Arc<dyn crate::daemon_client::events::DaemonEvents>,
        names: Arc<dyn AgentNamesSink>,
        refusal_notice: Arc<dyn crate::daemon_client::refusal::RefusalNotice>,
        stop: StopPorts,
        start: StartPorts,
        rules: LinkRules,
    ) -> Self {
        let admission = Arc::new(LaunchAdmission::new(rt.clone(), clock.clone()));
        let link = LinkParts {
            dialer,
            source,
            attached: admission.clone(),
            rules,
        };
        let client = DaemonClient::new_on_link(rt, clock, link, events, names, refusal_notice);
        Self::around(Arc::new(client), stop, start, admission)
    }

    /// Never connected, with no daemon to start or stop — [`DaemonClient::unconnected`] with both inert.
    pub(crate) fn unconnected(rt: Handle) -> Self {
        let dialer = engram_dashboard_transport::testing::MemoryNetwork::new().dialer();
        Self::new_on_link(
            rt,
            dialer.clone(),
            Arc::new(crate::daemon_client::NoDaemonAnywhere),
            engram_dashboard_transport::testing::ManualClock::new().handle(),
            Arc::new(crate::daemon_client::events::NoDaemonEvents),
            Arc::new(crate::daemon_client::NoAgentNames),
            Arc::new(crate::daemon_client::refusal::NoRefusalNotice),
            super::shutdown::inert_ports(dialer),
            super::start::inert_ports(),
        )
    }
}
