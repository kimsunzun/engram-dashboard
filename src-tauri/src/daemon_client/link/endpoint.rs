//! Where a daemon is and which credential it takes (TRD S21 trd-3 §3-6 — the seam that replaced the old `DaemonDiscovery`).
//! - [`EndpointSource::current`] reads where the daemon is and never spawns one; every dial calls it (`link::dialer`). The link has no spawn path at all — only the one start does (`pc::daemon::start`, ADR-0442) — so no connect, reconnect or attach can wake a daemon by construction (ADR-0021).
//! - `current` returns why there is no usable endpoint instead of `None`, because the dialer treats the reasons differently (D25 ① · D20 ①): only a sharing violation falls back to the last-known address, a version mismatch and "no PC added" are terminal, everything else is one failed attempt.
//! - The credential is this account's token file, read after `daemon.json` (ADR-0395). A live record whose token file cannot be read is still
//!   dialed — the account check on that connection ([`EndpointSource::verify_server`]) is what tells "another account's daemon" apart; the
//!   dialer sends nothing and fails the attempt when the check passes but there is no credential.
// ADR-0021 · ADR-0310 · ADR-0395

use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_protocol::{DaemonInfo, Secret};
use engram_dashboard_transport::{Address, SocketEnds};

use super::account::CheckFailure;
use super::DaemonKey;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub key: DaemonKey,
    pub address: Address,
    /// This account's token for that daemon; `None` = its token file could not be read (the dialer still checks the listener's account,
    ///   then fails the attempt without sending anything).
    pub credential: Option<Secret>,
    /// The daemon the record names there — its pid and start time as recorded (`start_time` 0 = it could not read its own).
    pub daemon: ProcessIdentity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Current {
    Live(Endpoint),
    /// Another process holds the endpoint record without sharing it (virus scanner · indexer — Windows sharing violation). The owner that wrote it is likely still alive, so the last-known endpoint is worth one dial.
    Busy,
    Absent,
    /// This device knows no PC it could connect to — a phone nobody added one to. Nothing changes that by waiting, so unlike [`Self::Absent`] it ends the attempts.
    NoPcAdded,
    /// A record that cannot be used: empty · broken · a dead pid · access denied · any other read error. The text is a local diagnostic and quotes no file content.
    Unusable(String),
    /// A live daemon on another protocol version — dialing it can only be refused. `pid` / `start_time` = that daemon's identity from the record (`start_time` 0 = none).
    VersionMismatch {
        daemon: u32,
        pid: u32,
        start_time: u64,
    },
}

pub trait EndpointSource: Send + Sync {
    fn current(&self) -> Current;
    /// Whether the server end of a connection just dialed to this source's endpoint runs under this app's OS account — asked after every
    ///   dial, before the token goes out (ADR-0395). Blocking (OS tables). `ends` = the dialed link's TCP ends.
    fn verify_server(&self, ends: Option<SocketEnds>) -> Result<(), CheckFailure>;
    /// The endpoint the record `info` names for `key`, with this source's credential for it — the start's attach seeds its
    ///   registration with it (`LinkClient::attach_found`). Default: no credential (the dialer then fails the attempt without sending
    ///   anything and the next dial reads [`Self::current`]); the one of this machine (`pc::daemon::endpoint`) reads this account's token file (ADR-0395).
    fn endpoint_for(&self, key: DaemonKey, info: DaemonInfo) -> Endpoint {
        endpoint_of(key, info, None)
    }
}

/// The endpoint of `key` that a daemon record names, with `credential` — this account's token for it, read from the token file after
///   the record (ADR-0395); the record itself carries none.
pub(crate) fn endpoint_of(
    key: DaemonKey,
    info: DaemonInfo,
    credential: Option<Secret>,
) -> Endpoint {
    Endpoint {
        key,
        address: Address::new(format!("ws://{}:{}", info.host, info.port)),
        credential,
        daemon: ProcessIdentity {
            pid: info.pid,
            start_time: info.start_time,
        },
    }
}
