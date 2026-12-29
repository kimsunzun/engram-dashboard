//! Real-socket iroh adapter — behind feature `iroh` (ADR-0388). The link between daemons and between a phone and a daemon (ADR-0552): QUIC over iroh, peers
//! authenticated by their 32-byte node key.
//!
//! Owns one iroh endpoint ([`IrohEndpoint`], built from plain values in [`IrohConfig`]), its dialing side ([`IrohDialer`]), its accepting side
//! ([`IrohListener`] with [`IrohAcceptPolicy`]) and the framing of one link onto one QUIC stream. ★iroh types never leave this file★ — consumers see plain
//! values, raw key bytes and the crate's link seams, so the adapter stays replaceable and a consumer manifest needs no iroh dependency (ADR-0388 decision 1).
//! The key's text form belongs to the consumer: this file takes and returns raw bytes, and [`dial_address`] is an adapter-private encoding no one else parses.
//!
//! ## The link (ADR-0388 decision 2)
//!
//! - One QUIC connection per link and one long-lived bi-stream on it, opened by the dialer, which writes the one-byte [`PREAMBLE`] at once (QUIC shows the
//!   peer a stream only after its first byte). Separate QUIC streams are not ordered with each other, so everything rides that one stream.
//! - Frame = kind byte (text · binary · keepalive) + u32 big-endian payload length + payload. The payload cap is the consumer's, one per protocol
//!   ([`IrohProtocol::max_payload`], both directions). Inbound framing that breaks the format — unknown kind, length over the cap, a keepalive with a payload, text that is not UTF-8, the
//!   stream ending inside a frame, the stream reset, the stream ending at a frame boundary with no connection close within [`FIN_CLOSE_GRACE`], a wrong
//!   preamble or a stream that ends before it — closes the connection with [`CloseCode::PROTOCOL_ERROR`].
//! - ★A keepalive frame is one-way★ — nothing answers it. A supervisor silence cut over this link therefore needs both ends pinging with an `idle_timeout`
//!   above the peer's `ping_interval`; the peer link turns the supervisor keepalive off on both ends instead.
//! - ★[`LinkTx::send`] of a frame over the cap fails as a value★ (as `ws`), never a panic and never a write.
//! - An endpoint offers a list of protocols by ALPN ([`IrohConfig::protocols`], [`IrohEndpoint::set_protocols`]) and a dialer speaks one
//!   ([`IrohEndpoint::dialer`]) — offered or not: an endpoint that offers none only dials. A dialer of a protocol the other side does not offer is refused by the
//!   QUIC handshake itself: no gate, and [`DialFailure::Unreachable`] at the dialer.
//! - Each side lets its peer open one bidirectional stream and no unidirectional one (QUIC stream credit), so a peer cannot park streams on us.
//!
//! ## Close mapping (ADR-0388 decision 5)
//!
//! [`CloseCode`] ↔ the QUIC application error code; the reason is cut to [`MAX_CLOSE_REASON_BYTES`]. [`LinkTx::abort`] closes the connection at once with the
//! code — no FIN, no wait; an unacknowledged tail is lost (`Peer::abort`, for a peer that must be cut now). ★[`LinkTx::close`] delivers what was written first★: it
//! ends the stream (FIN), waits until the peer has acknowledged every byte, then sends the close — QUIC stops sending stream data at `CONNECTION_CLOSE`, so
//! closing at once would drop an unsent or unacknowledged tail (a [`crate::Peer::close_after_flush`] burst, a handshake `Reject { last }`). The wait is bounded
//! by the caller's deadline (the supervisor wraps every close in one); if that cuts it, the close still goes out. After a send that was cut mid-frame it closes
//! at once — a FIN there would end the stream inside a frame. The reading side treats a FIN at a frame boundary as "the peer is closing" and waits for its
//! close. On the reading side: a peer's application close with
//! code 0 → [`LinkRead::Closed`]`(None)` — the code a QUIC stack sends when the last handle drops and when an endpoint closes, so "going away", never a refusal;
//! any other code → `Closed(Some(..))`; ★every locally detected loss — idle-out of every path, a transport error, our own close — is `Err(LinkError)`, never
//! `Closed`★ (`link.rs`: `Closed` means the peer said so). ★A write into a connection the peer closed with a code returns `Ok`★: the code is the information,
//! and it reaches the supervisor through the read side — a write error there would turn a terminal refusal into "could not connect" (`handshake_once` maps a
//! write error to unreachable). Cost: until the reader reports the close, frames written meanwhile vanish uncounted — and while the consumer is not draining its inbox (the read side held back), that window lasts until it drains. ★The link closes only when both ends are dropped★ ([`LinkTx`] contract): the ends share the connection, and the last one to go
//! closes it with code 0 before its stream is released, so a peer never sees our stream end without the close.
//!
//! ## Accepting (ADR-0388 decision 4)
//!
//! One task takes QUIC connections; each runs on its own task: QUIC + TLS handshake under [`IrohAcceptPolicy::handshake_timeout`] (ALPN and the peer key are
//! checked there; missed → the half-open connection is dropped) → the consumer's
//! [`IrohAcceptPolicy::accept_if`] with the authenticated key and the protocol, ★before any stream is accepted★ — a [`LinkRefusal`] closes with its own code (the
//! dialer reads it back through [`crate::TransportEvent::refusal`]) → an accept permit, shared by all protocols ([`IrohAcceptPolicy::max_pending`]; none free → closed with
//! [`CloseCode::GOING_AWAY`], not a refusal) → bi-stream accept and the preamble under [`IrohAcceptPolicy::stream_accept_timeout`] (missed, wrong, or the
//! stream ended or reset first → closed with [`CloseCode::PROTOCOL_ERROR`], permit released) → the ready queue that [`Listener::accept`] reads, so `accept` stays cancel-safe. Neither a refused nor a
//! silent dialer holds a permit past that timeout. What `accept_if` attached to its yes ([`crate::Pass`]) goes with the link, or is dropped with it. [`LinkInfo::peer_key`] = the authenticated 32-byte key; [`LinkInfo::protocol`] = the ALPN it came
//! in on; [`LinkInfo::remote`] = the observed address (diagnostics only).
//!
//! ## Dialing
//!
//! [`IrohDialer`] reads the target from [`dial_address`]: the remote key and optional direct socket addresses, and adds every relay of this endpoint's relay
//! map (ADR-0464); iroh verifies the key during the TLS handshake, so a different node at that address fails the dial. ★No 0-RTT★ (ADR-0388 decision 3):
//! `Connecting::into_0rtt` is never called — 0-RTT data is replayable.
//! A peer that closes with a terminal code ([`RejectKind::of`]) while the dial is still connecting gives [`DialFailure::Refused`] with that code and text, the same
//! outcome the handshake would read; [`CloseCode::GOING_AWAY`] is marked in the [`LinkError`].
//!
//! ## Helpers and the same network (ADR-0464, ADR-0465)
//!
//! - The endpoint is always iroh's `Minimal` preset plus what [`IrohConfig`] names — relay map, address lookup, mDNS; ★no role is on unless set★. With
//!   the lookup server off nothing is published to or queried from a pkarr or DNS server, so beyond the LAN a peer is reached only through the relay
//!   map and the direct addresses a dial gives: two endpoints on different relay maps meet only by a direct address or with the lookup on. mDNS
//!   ([`IrohConfig::lan`]) is separate — when on, it still announces on the LAN and resolves LAN addresses for dials. ★An endpoint that does not announce
//!   ([`LanConfig::announce`]) runs mDNS only while iroh looks an address up★: from the beginning of a dial until that lookup ends by itself, at most about
//!   10 s, also when the link is up before that. Its service is made anew for each lookup; when that fails, [`IrohEndpoint::lan_error`] says why.
//! - ★The endpoint's user data stays empty★ (iroh would hand it to every lookup service, a lookup server included). The LAN name rides mDNS only: a
//!   wrapper around iroh's mDNS lookup puts [`LanConfig::name`] into what mDNS publishes, under the consumer's own service name, and republishes on
//!   [`IrohEndpoint::set_lan_name`].
//! - ★On Android iroh sees no network change by itself★ — the app reports it ([`IrohEndpoint::network_change`]).
//! - What the consumer can watch, all plain values: other endpoints on the LAN ([`IrohEndpoint::lan_events`]), this endpoint's own direct addresses
//!   changing ([`IrohEndpoint::local_addr_changes`]), the direct addresses a live peer is reached on ([`IrohEndpoint::remote_direct_addrs`]), and
//!   whether each live link runs directly or over a relay now ([`IrohEndpoint::link_paths`]).
//!
//! ## Guarantees / left to the consumer
//!
//! Guaranteed: the [`Frame`] round trip, close code and reason in both directions, the accept gate before any stream, raw-key identity. Left to the consumer:
//! the key's text form and storage, which keys to accept (`accept_if`), the accept loop and registry ([`Listener::accept`] → [`crate::Registry::attach`]),
//! reconnect and deadlines ([`crate::Policy`]; the dialer applies no deadline of its own), and whether to keep the supervisor's own ping / silence cut
//! ([`crate::Policy::supervisor_keepalive`] — the peer link turns it off and relies on QUIC liveness, ADR-0388 decision 6).
//!
//! ## Known limits (do not read as guarantees)
//!
//! - ★Refusals are not reported★ — unlike `ws` there is no refusal queue: a failed QUIC handshake, a full permit pool, a missed stream-accept deadline and a
//!   bad preamble only close the connection. A consumer that wants a log of refused keys logs from its `accept_if`.
//! - ★The tail before a close is delivered only within the caller's close deadline★ — past it the close goes out and unacknowledged data is lost; the peer
//!   then reads the close code without that tail.
//! - ★Half-open handshakes are not counted★ — each holds a task (no permit) until [`IrohAcceptPolicy::handshake_timeout`]; their number is not capped here.
//! - ★Drop the [`IrohListener`] only together with the endpoint★ — without it, new incoming connections are neither accepted nor refused, and their dialers
//!   wait out their own connect deadline.
//! - ★[`IrohEndpoint::close`] frees the UDP port only when every clone is gone★ — the dialers held by registries and the listener's accept task each keep one;
//!   a restart on the same fixed port must drop them first. ★A dropped endpoint without `close` also stalls our own held links★ (nothing drives them).
//! - ★mDNS ([`IrohConfig::lan`]) and the n0 helper servers ([`Helper::Default`]) are wired but not exercised by this crate's tests★ — they contact the LAN
//!   or the internet, and the suites make no network contact. The unit tests check what the endpoint is built from on loopback (a custom lookup server,
//!   and for the dialer's relay map a custom relay, each at a closed loopback port) and the mDNS side through the bind path with a recording stand-in in place of iroh's mDNS service; real LAN
//!   events and the live name on the wire are measured only between two PCs.
//! - ★The accepting side does not refuse 0-RTT data from a foreign dialer★ — only our dialer's behaviour is fixed.
//!
//! ## Link properties (facts of the outside world)
//!
//! - ★Liveness★: iroh 1.4.1 sends a keepalive every 5 s and abandons a path idle for 15 s (30 s over a relay) (`iroh` `socket.rs` · `endpoint/quic.rs`); the
//!   connection idle timeout is [`QUIC_IDLE_TIMEOUT`], set here. ★Measured on loopback with one direct path★ (`tests/iroh_link.rs`, 2026-11-20): a peer that
//!   stops answering ends the link 30.0 s after it went silent — the connection idle timeout, not the 15 s path idle. Over a relay or several paths it is
//!   unmeasured.
//! - ★A close reason is cut by bytes, not characters★, first here at [`MAX_CLOSE_REASON_BYTES`] on a character boundary, then by noq to the room left in the
//!   packet (`noq-proto` `ApplicationClose::encode`); the reading side decodes it lossily.
//! - ★A write stalls under QUIC flow control★ when the peer stops reading; `Policy::write_deadline` cuts it.
//! - ★[`LinkRx::recv`] cancel safety is not load-bearing★ — every canceller drops both ends right after (`peer.rs` `drop_link` · `handshake_once` ·
//!   `shake_hands`), as for `ws`.

// ADR-0388
use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::task::Poll;
use std::time::Duration;

use ::iroh::address_lookup::{
    AddressLookup, DnsAddressLookup, EndpointData, EndpointInfo, Error as LookupError,
    Item as LookupItem, PkarrPublisher, PkarrResolver, UserData,
};
use ::iroh::endpoint::{
    presets, ApplicationClose, BindError, BindOpts, Builder, ConnectError, ConnectingError,
    Connection, ConnectionError, IdleTimeout, Incoming, IncomingAddr, QuicTransportConfig,
    ReadError, ReadExactError, RecvStream, SendStream, TransportAddrUsage, VarInt, WriteError,
};
use ::iroh::{
    Endpoint, EndpointAddr, EndpointId, PublicKey, RelayMode, RelayUrl, SecretKey, TransportAddr,
    Watcher as _,
};
use futures_util::future::BoxFuture;
use futures_util::{Stream, StreamExt};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};

use crate::clock::{with_deadline, Clock, Elapsed};
use crate::frame::{Close, CloseCode, Frame};
use crate::link::{
    Accepted, Address, DialFailure, Dialer, LinkError, LinkInfo, LinkRead, LinkRefusal, LinkRx,
    LinkTx, Listener, Pass, PermitPool, RejectKind,
};
use crate::mask::mask_reason;

/// The first byte the dialer writes on the link's stream — the framing version below. Anything else closes with [`CloseCode::PROTOCOL_ERROR`].
pub const PREAMBLE: u8 = 1;

const KIND_TEXT: u8 = 1;
const KIND_BINARY: u8 = 2;
const KIND_KEEPALIVE: u8 = 3;

/// Kind byte + u32 big-endian length.
const HEADER_LEN: usize = 5;

/// Bytes a close reason may carry — ★bytes, not characters★. noq cuts the reason to the room left in the closing packet (`noq-proto`
/// `ApplicationClose::encode`): about 1.1 KiB at QUIC's 1200-byte minimum datagram, less beside ACK frames, and that cut may split a character. 512 stays
/// well inside it, so the reason normally arrives whole.
pub const MAX_CLOSE_REASON_BYTES: usize = 512;

const ADDRESS_PREFIX: &str = "iroh:";

/// The QUIC connection idle timeout — how long a silent peer keeps a link. ★Set explicitly★: it is noq's default today, but noq is not pinned by
/// `iroh =1.4.1`, and the peer link's loss detection is this value (measured 30.0 s — file header 「link properties」).
pub const QUIC_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// How long a reader waits for the connection close after the peer's FIN at a frame boundary. The closing side sends the close as soon as our ACK of its last
/// byte reaches it ([`LinkTx::close`]), so the gap is about one round trip; past this the stream end without a close is a protocol error.
pub const FIN_CLOSE_GRACE: Duration = Duration::from_secs(5);

/// A helper server choice — relay or address lookup ([`IrohConfig`]). Each role is off unless set — no preset turns one on (ADR-0464).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Helper {
    /// n0's public servers (iroh's defaults; for relays, n0's staging ones when `IROH_FORCE_STAGING_RELAYS` is set).
    Default,
    /// Off — nothing is contacted for this role.
    Disabled,
    /// The consumer's own server at this URL.
    Url(String),
}

/// The same network (mDNS) — how this endpoint finds and is found by others on the LAN ([`IrohConfig::lan`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanConfig {
    /// The mDNS service announced and listened for — only endpoints using the same one see each other. ★Not iroh's default (`irohv1`)★: every iroh
    /// application on the LAN shares that one (ADR-0465).
    pub service_name: String,
    /// The name announced with this node on mDNS only ([`IrohEndpoint::set_lan_name`] changes it live). Cut to [`LAN_NAME_MAX_BYTES`] on a character
    /// boundary; empty = no name announced — a name announced before goes with the next publish (`iroh-mdns-address-lookup` 0.6.1 rebuilds the record on
    /// every update and writes the name only when there is one).
    pub name: String,
    /// Whether this node tells the LAN it is there. `false` = it only looks others up: a node that takes no links has nothing to be found for. Its mDNS then runs for each lookup of a dial
    /// alone (about 10 s at most, `iroh-mdns-address-lookup` 0.6.1), and [`IrohEndpoint::lan_events`] reports nothing. A service that cannot start fails no [`IrohEndpoint::bind`] then, but shows in
    /// [`IrohEndpoint::lan_error`].
    pub announce: bool,
}

/// The most bytes of [`LanConfig::name`] that go out — iroh's cap on the data it carries beside a record (`UserData::MAX_LENGTH`).
pub const LAN_NAME_MAX_BYTES: usize = UserData::MAX_LENGTH;

/// One protocol spoken over an endpoint. Both ends must use the same values.
#[derive(Clone, PartialEq, Eq)]
pub struct IrohProtocol {
    /// Its name on the wire — the ALPN of the TLS handshake (e.g. `engram/peer/1`). Must not be empty.
    pub alpn: Vec<u8>,
    /// Byte cap of one frame payload on its links, both directions — the receive cap and the point where an outgoing frame becomes an error. At most
    /// `u32::MAX`.
    pub max_payload: usize,
}

impl fmt::Debug for IrohProtocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohProtocol")
            .field("alpn", &String::from_utf8_lossy(&self.alpn))
            .field("max_payload", &self.max_payload)
            .finish()
    }
}

fn check_protocol(protocol: &IrohProtocol) -> Result<(), LinkError> {
    if protocol.alpn.is_empty() {
        return Err(LinkError::new("iroh protocol: the ALPN is empty"));
    }
    if u32::try_from(protocol.max_payload).is_err() {
        return Err(LinkError::new(format!(
            "iroh protocol: max_payload {} does not fit the u32 frame length",
            protocol.max_payload
        )));
    }
    Ok(())
}

fn alpns(protocols: &[IrohProtocol]) -> Vec<Vec<u8>> {
    protocols.iter().map(|one| one.alpn.clone()).collect()
}

/// Everything the endpoint is built from — plain values only.
#[derive(Clone, PartialEq, Eq)]
pub struct IrohConfig {
    /// The node's 32-byte secret key; its public half is the node id ([`IrohEndpoint::id`]).
    pub secret_key: [u8; 32],
    /// The protocols this endpoint accepts at first ([`IrohEndpoint::set_protocols`] changes them live). Empty = it accepts nothing and only dials.
    pub protocols: Vec<IrohProtocol>,
    /// UDP port on every interface (IPv4 required, IPv6 when available); 0 = the OS picks one per family.
    pub listen_port: u16,
    /// Bind 127.0.0.1 only (IPv4) instead of every interface — for in-process suites and a dev daemon: no other machine can reach it and Windows raises no firewall prompt. ★Of the direct
    /// addresses a dial is given only the loopback ones are used★, and it fails when it is given some and none of them is one. The relays, the lookup server and mDNS are not touched by this: turn them off as well.
    pub loopback_only: bool,
    /// Relay servers. With [`Helper::Disabled`] only direct paths are tried.
    pub relay: Helper,
    /// The lookup server this node publishes its id and relay address to (its direct addresses stay out; the server sees the IP that asks) and looks peers up by id through (n0 = pkarr + DNS; a URL = a pkarr relay).
    /// ★[`Helper::Disabled`] = no lookup server★ — nothing goes to a pkarr or DNS server, so beyond the LAN a peer is reached only through the relay map
    /// and the direct addresses a dial gives. mDNS ([`IrohConfig::lan`]) is not part of this setting.
    pub address_lookup: Helper,
    /// Announce and discover nodes on the LAN by mDNS (`iroh-mdns-address-lookup`); `None` = off. ★With [`LanConfig::announce`] it announces this node's id, LAN addresses and
    /// [`LanConfig::name`] to the whole LAN★.
    pub lan: Option<LanConfig>,
}

/// `secret_key` is never printed.
impl fmt::Debug for IrohConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohConfig")
            .field("protocols", &self.protocols)
            .field("listen_port", &self.listen_port)
            .field("loopback_only", &self.loopback_only)
            .field("relay", &self.relay)
            .field("address_lookup", &self.address_lookup)
            .field("lan", &self.lan)
            .finish_non_exhaustive()
    }
}

/// The gate of [`IrohAcceptPolicy::accept_if`] — the peer's authenticated 32-byte key and the protocol (its ALPN) in, accept or why not out. A yes may
/// carry a [`Pass`]: it goes with that link to [`Accepted::take_pass`].
pub type AcceptIf = dyn Fn(&[u8; 32], &[u8]) -> Result<Option<Pass>, LinkRefusal> + Send + Sync;

/// The accepting side's policy. ★No `Default`★ — like `ws::AcceptPolicy`, every value is the consumer's choice.
#[derive(Clone)]
pub struct IrohAcceptPolicy {
    /// Called once per authenticated connection with the peer's 32-byte key and the protocol it came in on, before any stream is accepted; a refusal
    /// closes it with that refusal's code ([`LinkRefusal::close`]). ★Runs on each incoming connection's own gate task — keep it quick and non-blocking★ (a lookup in the consumer's own list).
    pub accept_if: Arc<AcceptIf>,
    /// From the first packet to the end of the QUIC + TLS handshake; past it the half-open connection is dropped. ★QUIC has no handshake deadline of its own★ —
    /// every packet of a dialer that never finishes resets the idle timer.
    pub handshake_timeout: Duration,
    /// From an accepted key to the link's stream and preamble; past it the connection is closed and its permit released. ★The auth deadline starts where this
    /// ends ([`Accepted::upgraded_at`]) — they add up★.
    pub stream_accept_timeout: Duration,
    /// Accept permits: taken after `accept_if`, released when the registered peer reaches the operating phase (or the [`Accepted`] is dropped). The ready queue
    /// counts against them. All used = the new connection is closed with [`CloseCode::GOING_AWAY`]. 0 = accept nothing.
    pub max_pending: usize,
}

impl fmt::Debug for IrohAcceptPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohAcceptPolicy")
            .field("handshake_timeout", &self.handshake_timeout)
            .field("stream_accept_timeout", &self.stream_accept_timeout)
            .field("max_pending", &self.max_pending)
            .finish_non_exhaustive()
    }
}

/// A new random secret key, from the OS generator ([`IrohConfig::secret_key`]).
pub fn generate_secret_key() -> [u8; 32] {
    SecretKey::generate().to_bytes()
}

/// The 32-byte public half of `secret_key` — the node id an endpoint built from that key gets ([`IrohEndpoint::id`]), without building
/// one (nothing is bound or contacted). Any 32 bytes are a valid secret key.
pub fn public_key(secret_key: &[u8; 32]) -> [u8; 32] {
    *SecretKey::from_bytes(secret_key).public().as_bytes()
}

/// The address [`IrohDialer`] reads: the remote's 32-byte key and optional direct socket addresses. ★An adapter-private encoding★ — build it here, never
/// parse or store it; the key's text form is the consumer's.
pub fn dial_address(peer_key: &[u8; 32], direct: &[SocketAddr]) -> Address {
    let mut text = String::with_capacity(ADDRESS_PREFIX.len() + 64);
    text.push_str(ADDRESS_PREFIX);
    for byte in peer_key {
        text.push_str(&format!("{byte:02x}"));
    }
    if !direct.is_empty() {
        let addrs: Vec<String> = direct.iter().map(SocketAddr::to_string).collect();
        text.push('@');
        text.push_str(&addrs.join(","));
    }
    Address::new(text)
}

/// Reads [`dial_address`]'s encoding back.
fn parse_dial_address(addr: &Address) -> Result<([u8; 32], Vec<SocketAddr>), LinkError> {
    let bad = || {
        LinkError::new(format!(
            "iroh address {:?}: not a dial_address",
            addr.as_str()
        ))
    };
    let rest = addr.as_str().strip_prefix(ADDRESS_PREFIX).ok_or_else(bad)?;
    let (hex, direct) = match rest.split_once('@') {
        Some((hex, direct)) => (hex, Some(direct)),
        None => (rest, None),
    };
    if hex.len() != 64 || !hex.is_ascii() {
        return Err(bad());
    }
    let mut key = [0u8; 32];
    for (i, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| bad())?;
    }
    let addrs = match direct {
        Some(list) => list
            .split(',')
            .map(|one| SocketAddr::from_str(one).map_err(|_| bad()))
            .collect::<Result<Vec<_>, _>>()?,
        None => Vec::new(),
    };
    Ok((key, addrs))
}

/// One iroh endpoint — one UDP port and one node key for both directions. Cheap to clone. ★Call [`IrohEndpoint::close`] before dropping the last clone★ —
/// it sends every open connection a close (code 0, read as going away); a dropped endpoint aborts without one and peers notice only at their idle-out.
#[derive(Clone)]
pub struct IrohEndpoint {
    inner: Arc<Shared>,
}

struct Shared {
    endpoint: Endpoint,
    offered: Offered,
    /// Every relay of the relay map this endpoint was built with — added to each dial (`dial_target`).
    relays: Vec<RelayUrl>,
    /// [`IrohConfig::loopback_only`]
    loopback_only: bool,
    /// The mDNS lookup when [`IrohConfig::lan`] is on — kept for the live name and the LAN events. ★Taken out at [`IrohEndpoint::close`]★: iroh drops its
    /// own handle on close, and a clone kept here (every dialer shares `Shared`) would keep the mDNS service announcing after it.
    lan: Mutex<Option<Arc<LanNamed>>>,
    /// [`IrohEndpoint::lan_error`]
    lan_error: Arc<watch::Sender<Option<String>>>,
    paths: PathBook,
}

/// The protocols an endpoint offers now, shared with its accepting side.
#[derive(Clone)]
struct Offered(Arc<Mutex<Vec<IrohProtocol>>>);

impl Offered {
    fn lock(&self) -> MutexGuard<'_, Vec<IrohProtocol>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `None` = not offered (any more).
    fn max_payload(&self, alpn: &[u8]) -> Option<usize> {
        self.lock()
            .iter()
            .find(|one| one.alpn == alpn)
            .map(|one| one.max_payload)
    }
}

impl IrohEndpoint {
    /// Builds and binds the endpoint and starts accepting; returns it with its only listener. ★`clock` must be the registry's clock★ — it stamps
    /// [`Accepted::upgraded_at`] (where the auth deadline starts) and drives the stream-accept deadline. Call inside a tokio runtime.
    pub async fn bind(
        config: IrohConfig,
        accept: IrohAcceptPolicy,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, IrohListener), LinkError> {
        Self::bind_with(config, accept, clock, |lan: &LanConfig, id| {
            let mdns = MdnsAddressLookup::builder()
                .service_name(lan.service_name.clone())
                .advertise(lan.announce)
                .build(id)
                .map_err(|e| LinkError::new(format!("iroh mDNS: {}", chain(&e))))?;
            Ok(Box::new(mdns))
        })
        .await
    }

    /// [`IrohEndpoint::bind`] with the mDNS service made by `lan_service` (only called when [`IrohConfig::lan`] is on).
    async fn bind_with(
        config: IrohConfig,
        accept: IrohAcceptPolicy,
        clock: Arc<dyn Clock>,
        lan_service: impl Fn(&LanConfig, PublicKey) -> Result<Box<dyn LanService>, LinkError>
            + Send
            + Sync
            + 'static,
    ) -> Result<(Self, IrohListener), LinkError> {
        config.protocols.iter().try_for_each(check_protocol)?;
        let relay = relay_mode(&config.relay)?;
        let relays = relay.relay_map().urls();
        let lan_error = Arc::new(watch::Sender::new(None));
        let lan = match &config.lan {
            Some(lan) => {
                let id = SecretKey::from_bytes(&config.secret_key).public();
                let service = if lan.announce {
                    lan_service(lan, id)?
                } else {
                    let lan = lan.clone();
                    Box::new(LanOnDemand {
                        make: Box::new(move || lan_service(&lan, id)),
                        error: lan_error.clone(),
                    })
                };
                Some(Arc::new(LanNamed::new(service, &lan.name)))
            }
            None => None,
        };
        let mut builder = builder(&config, relay)?;
        if let Some(lan) = &lan {
            builder = builder.address_lookup(lan.clone());
        }
        let endpoint = builder.bind().await.map_err(|e| LinkError {
            address_in_use: address_in_use(&e),
            ..LinkError::new(format!("iroh bind: {}", chain(&e)))
        })?;
        let paths = PathBook::new();
        let offered = Offered(Arc::new(Mutex::new(config.protocols)));
        let shared = Arc::new(Shared {
            endpoint: endpoint.clone(),
            offered: offered.clone(),
            relays,
            loopback_only: config.loopback_only,
            lan: Mutex::new(lan),
            lan_error,
            paths: paths.clone(),
        });
        let permits = PermitPool::new(accept.max_pending);
        // ★The ready queue never fills★ — queued length ≤ permits held ≤ this capacity.
        let (ready_tx, ready) = mpsc::channel(accept.max_pending.max(1));
        let gate = Arc::new(Gate {
            policy: accept,
            permits: permits.clone(),
            clock,
            offered,
            paths,
        });
        let driver = tokio::spawn(drive(endpoint, gate, ready_tx));
        Ok((
            Self { inner: shared },
            IrohListener {
                ready,
                permits,
                driver,
            },
        ))
    }

    /// This node's 32-byte public key — the id a peer dials and accepts.
    pub fn id(&self) -> [u8; 32] {
        *self.inner.endpoint.id().as_bytes()
    }

    /// The bound UDP sockets (with their real ports — a 0 port in the config is replaced by the OS choice).
    pub fn bound_addrs(&self) -> Vec<SocketAddr> {
        self.inner.endpoint.bound_sockets()
    }

    /// A dialer that speaks `protocol` — whether this endpoint also accepts it does not matter. A `protocol` with an empty name or a cap over `u32::MAX` fails
    /// every dial.
    pub fn dialer(&self, protocol: IrohProtocol) -> IrohDialer {
        IrohDialer {
            inner: self.inner.clone(),
            protocol,
        }
    }

    /// Changes the protocols this endpoint accepts, at once. ★Only new connections are affected★: a live link keeps its protocol and its cap — closing the
    /// links of a protocol taken off the list is the consumer's, including one that passes the gate while the list changes. `Err` = a protocol that cannot be
    /// offered; the list stays as it was. Does nothing on a closed endpoint.
    // ADR-0552
    pub fn set_protocols(&self, protocols: Vec<IrohProtocol>) -> Result<(), LinkError> {
        protocols.iter().try_for_each(check_protocol)?;
        // Both under the guard: a connection that came in on the new list finds its cap, and two calls cannot leave the two lists apart.
        let mut offered = self.inner.offered.lock();
        self.inner.endpoint.set_alpns(alpns(&protocols));
        *offered = protocols;
        Ok(())
    }

    /// Asks iroh to look at this machine's network interfaces again. ★Needed on Android★, where native code cannot see that they changed
    /// (`Endpoint::network_change` docs). ★The call only hands the request over★: iroh compares a moment after it returned, and ★does nothing when the
    /// interfaces are as they were★ — no new bind, no look for paths. It binds anew only when it takes the change for a major one. So a link that is dead over
    /// the same interfaces (back on the same Wi-Fi after a sleep) is not helped by this: ending that link and dialing again is what recovers it. Live links
    /// stay; a peer waiting out a backoff is the registry's ([`crate::Peer::reconnect_if_waiting`]).
    pub async fn network_change(&self) {
        self.inner.endpoint.network_change().await;
    }

    /// Closes every connection (code 0) and the endpoint; the listener then returns `Err`. Waits briefly for the closes to be acknowledged. ★The same-network
    /// announcement stops here★ — even while a dialer clone lives on; [`IrohEndpoint::set_lan_name`] does nothing afterwards.
    pub async fn close(&self) {
        drop(self.lan().take());
        self.inner.endpoint.close().await;
    }

    fn lan(&self) -> std::sync::MutexGuard<'_, Option<Arc<LanNamed>>> {
        self.inner.lan.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Changes the name announced on the same network ([`LanConfig::name`]) at once — no restart, no effect on links. Nothing to change when the endpoint was
    /// built with [`IrohConfig::lan`] off or is closed.
    pub fn set_lan_name(&self, name: &str) {
        // Under the guard, so a rename racing `close` either lands before it or not at all.
        if let Some(lan) = self.lan().as_ref() {
            lan.set_name(name);
        }
    }

    /// Other endpoints on the same network, as mDNS reports them — `None` when the endpoint was built with [`IrohConfig::lan`] off or is closed. Each call is
    /// its own subscription; what it does not see is listed at [`LanEvents`] — subscribe right after [`IrohEndpoint::bind`].
    pub async fn lan_events(&self) -> Option<LanEvents> {
        let mut closed = Closed::of(&self.inner.endpoint);
        let lan = self.lan().clone()?;
        // ★A close wins over a subscription still waiting★ (the mDNS service's mailbox is bounded): `lan`, held across that wait, would otherwise keep the
        //   service announcing after `close`.
        let events = tokio::select! {
            biased;
            () = closed.wait() => return None,
            events = lan.inner.events() => events,
        };
        Some(LanEvents {
            events,
            asked: Vec::new(),
            lan: Arc::downgrade(&lan),
            closed,
        })
    }

    /// Why the last mDNS service of an endpoint that does not announce ([`LanConfig::announce`]) could not start; `None` = it did, or none was needed yet. ★A failed dial does not say it
    /// when it had any other way to try★: iroh then drops the error of a single lookup service. Every call is a subscription of its own.
    pub fn lan_error(&self) -> watch::Receiver<Option<String>> {
        self.inner.lan_error.subscribe()
    }

    /// Reports `why` as [`IrohEndpoint::lan_error`] — a test has no network whose mDNS fails.
    #[cfg(feature = "test-support")]
    pub fn pretend_lan_error(&self, why: Option<&str>) {
        self.inner.lan_error.send_replace(why.map(str::to_owned));
    }

    /// Changes of this endpoint's own direct (IP) addresses — the signal that its network changed. The set at this call is the baseline (the watcher
    /// stream reads it here); ends when the endpoint is closed. ★That an interface change (Wi-Fi off / on) moves this set is unverified★ — iroh updates it from its own address discovery
    /// (`Endpoint::watch_addr`); if it does not, a network change goes unnoticed here and peers redial on their backoff only.
    pub fn local_addr_changes(&self) -> LocalAddrChanges {
        LocalAddrChanges {
            addrs: Box::pin(self.inner.endpoint.watch_addr().stream()),
            closed: Closed::of(&self.inner.endpoint),
            seen: DirectSet::default(),
        }
    }

    /// The direct (IP) addresses iroh is using now to reach `peer_key` — a snapshot of the addresses in active use (`Endpoint::remote_info`). Empty when
    /// that peer is reached only through a relay, or not at all. ★Right after a link comes up it may still be relay-only★ — iroh moves to a direct path
    /// once hole punching succeeds, so ask again later for a fuller answer.
    pub async fn remote_direct_addrs(&self, peer_key: &[u8; 32]) -> Vec<SocketAddr> {
        let Ok(id) = PublicKey::from_bytes(peer_key) else {
            return Vec::new();
        };
        let Some(info) = self.inner.endpoint.remote_info(id).await else {
            return Vec::new();
        };
        info.addrs()
            .filter(|addr| matches!(addr.usage(), TransportAddrUsage::Active))
            .filter_map(|addr| match addr.addr() {
                TransportAddr::Ip(ip) => Some(*ip),
                _ => None,
            })
            .collect()
    }

    /// The path each live link runs on, kept up to date (the links [`IrohDialer`] dialed and [`IrohListener`] handed out).
    pub fn link_paths(&self) -> LinkPaths {
        LinkPaths {
            table: self.inner.paths.table.subscribe(),
        }
    }

    /// Takes `lan` for this endpoint's mDNS service from here on: real mDNS reaches the LAN. iroh itself goes on without one.
    #[cfg(feature = "test-support")]
    pub fn pretend_lan(&self, lan: &PretendLan) {
        *self.lan() = Some(Arc::new(LanNamed::new(Box::new(lan.clone()), "")));
    }

    /// Reports `path` for `peer_key` as if a newer link ran on it — a relay path needs a relay server, which no test has.
    #[cfg(feature = "test-support")]
    pub fn pretend_path(&self, peer_key: &[u8; 32], path: LinkPath) {
        let entry = PathEntry {
            table: self.inner.paths.table.clone(),
            key: *peer_key,
            link: u64::MAX,
        };
        entry.note(Some(path));
        std::mem::forget(entry);
    }
}

impl fmt::Debug for IrohEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohEndpoint")
            .field("bound", &self.bound_addrs())
            .finish_non_exhaustive()
    }
}

/// Hands iroh the app's JVM and application context, from which its DNS resolver reads the system's name servers. Call it before the first
/// [`IrohEndpoint::bind`]: without it the resolver panics inside iroh, which catches that and falls back to other name servers — but a process whose panic hook
/// ends it (ADR-0292) does not get that far. A second call does nothing (the crate that keeps the context asserts it is set once, and an app's activity can
/// start anew in one process); the first context stays.
///
/// # Safety
///
/// `java_vm` must be the process's `JavaVM` and `application_context` a global reference to its `android.content.Context`; both must stay valid until the process
/// exits. Nothing else in the process may set `ndk-context`.
// ADR-0266: OS code outside the platform crate — it is iroh's own function, and the platform crate takes no iroh (ADR-0388: iroh stays in this file).
#[cfg(target_os = "android")]
pub unsafe fn install_android_jni_context(
    java_vm: *mut std::ffi::c_void,
    application_context: *mut std::ffi::c_void,
) {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    // SAFETY: the caller's contract is the callee's.
    INSTALLED.call_once(|| unsafe {
        ::iroh::dns::install_android_jni_context(java_vm, application_context);
    });
}

/// Whether `url` is accepted as a relay server by the endpoint build ([`IrohEndpoint::bind`]) — the same parse, so a consumer that checks
///   its settings with this never stores one the build would refuse. The text is the error.
pub fn check_relay_url(url: &str) -> Result<(), String> {
    parse_relay_url(url).map(drop).map_err(|e| e.to_string())
}

/// Whether `url` is accepted as an address-lookup (pkarr) server by the endpoint build — the same parse as [`check_relay_url`]'s rule.
pub fn check_lookup_url(url: &str) -> Result<(), String> {
    parse_lookup_url(url).map(drop).map_err(|e| e.to_string())
}

fn parse_relay_url(url: &str) -> Result<RelayUrl, LinkError> {
    RelayUrl::from_str(url)
        .map_err(|e| LinkError::new(format!("iroh relay URL {url:?}: {}", chain(&e))))
}

fn parse_lookup_url(url: &str) -> Result<url::Url, LinkError> {
    url::Url::parse(url).map_err(|e| LinkError::new(format!("iroh lookup URL {url:?}: {e}")))
}

fn relay_mode(relay: &Helper) -> Result<RelayMode, LinkError> {
    Ok(match relay {
        // As `presets::N0` did: n0's staging relays when `IROH_FORCE_STAGING_RELAYS` is set.
        Helper::Default => ::iroh::endpoint::default_relay_mode(),
        Helper::Disabled => RelayMode::Disabled,
        Helper::Url(url) => RelayMode::custom([parse_relay_url(url)?]),
    })
}

/// The endpoint builder for `config` with its relay mode, the mDNS lookup aside ([`IrohEndpoint::bind`] adds it).
// ADR-0464: always `Minimal` plus our own pieces — `presets::N0` would add n0's pkarr publisher and resolver whatever the lookup setting says.
// ADR-0465: never `user_data_for_address_lookup` — iroh hands the endpoint's user data to every lookup service, a lookup server included.
fn builder(config: &IrohConfig, relay: RelayMode) -> Result<Builder, LinkError> {
    let builder = Endpoint::builder(presets::Minimal).relay_mode(relay);
    let mut builder = match &config.address_lookup {
        Helper::Default => builder
            .address_lookup(PkarrPublisher::n0_dns())
            .address_lookup(PkarrResolver::n0_dns())
            .address_lookup(DnsAddressLookup::n0_dns()),
        Helper::Disabled => builder,
        Helper::Url(url) => {
            let url = parse_lookup_url(url)?;
            builder
                .address_lookup(PkarrPublisher::builder(url.clone()))
                .address_lookup(PkarrResolver::builder(url))
        }
    };
    let ipv4 = if config.loopback_only {
        Ipv4Addr::LOCALHOST
    } else {
        Ipv4Addr::UNSPECIFIED
    };
    builder = builder
        .clear_ip_transports()
        .bind_addr(SocketAddr::from((ipv4, config.listen_port)))
        .map_err(|e| LinkError::new(format!("iroh bind address: {}", chain(&e))))?;
    if !config.loopback_only {
        builder = builder
            .bind_addr_with_opts(
                SocketAddr::from((Ipv6Addr::UNSPECIFIED, config.listen_port)),
                BindOpts::default().set_is_required(false),
            )
            .map_err(|e| LinkError::new(format!("iroh bind address: {}", chain(&e))))?;
    }
    // One bi-stream per link, opened by the dialer: the peer may open one bi and no uni stream toward us.
    let transport = QuicTransportConfig::builder()
        .max_idle_timeout(Some(
            IdleTimeout::try_from(QUIC_IDLE_TIMEOUT).expect("30 s fits a QUIC varint"),
        ))
        .max_concurrent_bidi_streams(VarInt::from_u32(1))
        .max_concurrent_uni_streams(VarInt::from_u32(0))
        // Off on Android: a network driver may refuse batched sends (EIO; the emulator's Wi-Fi does). noq-udp then stops batching on that socket, but iroh 1.4.1 reads the
        //   batch limit once per connection (`Transports::create_sender`), so the connection that met it batches on and sends nothing more (measured 2026-12-27).
        .enable_segmentation_offload(!cfg!(target_os = "android"))
        .build();
    Ok(builder
        .secret_key(SecretKey::from_bytes(&config.secret_key))
        .alpns(alpns(&config.protocols))
        .transport_config(transport))
}

/// [`LinkError::address_in_use`] of a failed bind.
fn address_in_use(err: &BindError) -> bool {
    matches!(err, BindError::Sockets { source, .. } if source.kind() == std::io::ErrorKind::AddrInUse)
}

/// An error with its source chain — iroh's errors print only their top line on `Display`.
fn chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(next) = source {
        text.push_str(": ");
        text.push_str(&next.to_string());
        source = next.source();
    }
    text
}

fn close_code(code: CloseCode) -> VarInt {
    VarInt::from_u32(u32::from(code.0))
}

/// Cut to [`MAX_CLOSE_REASON_BYTES`] at a character boundary.
fn clamp_close_reason(reason: &str) -> &str {
    if reason.len() <= MAX_CLOSE_REASON_BYTES {
        return reason;
    }
    &reason[..reason.floor_char_boundary(MAX_CLOSE_REASON_BYTES)]
}

/// What a peer's application close reads as ([`LinkRead`] contract): 0 = a close without a code; a code beyond `u16` is not one of ours.
fn peer_close(code: u64, reason: &[u8]) -> Result<LinkRead, LinkError> {
    match code {
        0 => Ok(LinkRead::Closed(None)),
        code => match u16::try_from(code) {
            Ok(code) => Ok(LinkRead::Closed(Some(Close::new(
                CloseCode(code),
                String::from_utf8_lossy(reason).into_owned(),
            )))),
            Err(_) => Err(LinkError::new(format!(
                "iroh read: the peer closed with code {code}, outside the close-code range"
            ))),
        },
    }
}

// ── The same network (mDNS) and this endpoint's addresses ────────────────────

/// What the same network needs from its mDNS service besides publishing and resolving — the seam the unit tests fill with a stand-in, since real mDNS
/// reaches the LAN.
trait LanService: AddressLookup {
    fn events(&self) -> BoxFuture<'_, Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>>;
}

impl LanService for MdnsAddressLookup {
    fn events(&self) -> BoxFuture<'_, Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>> {
        Box::pin(async move {
            let events: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>> =
                Box::pin(self.subscribe().await);
            events
        })
    }
}

/// The mDNS service of an endpoint that does not announce: made for each lookup and gone with it, because a running one asks the LAN every 0.7 s whether anybody looks or not.
struct LanOnDemand {
    make: Box<dyn Fn() -> Result<Box<dyn LanService>, LinkError> + Send + Sync>,
    /// [`IrohEndpoint::lan_error`]
    error: Arc<watch::Sender<Option<String>>>,
}

impl fmt::Debug for LanOnDemand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LanOnDemand").finish_non_exhaustive()
    }
}

impl AddressLookup for LanOnDemand {
    fn resolve(
        &self,
        id: EndpointId,
    ) -> Option<Pin<Box<dyn Stream<Item = Result<LookupItem, LookupError>> + Send>>> {
        let made = (self.make)();
        let error = made.as_ref().err().map(|why| why.message.clone());
        self.error.send_if_modified(|last| {
            let changed = *last != error;
            *last = error;
            changed
        });
        let service = match made {
            Ok(service) => service,
            Err(why) => {
                let failed = Err(LookupError::from_err("mdns", why));
                return Some(Box::pin(futures_util::stream::iter([failed])));
            }
        };
        let found = service.resolve(id)?;
        Some(Box::pin(futures_util::stream::unfold(
            (found, service),
            |(mut found, service)| async move {
                let item = found.next().await?;
                Some((item, (found, service)))
            },
        )))
    }
}

impl LanService for LanOnDemand {
    fn events(&self) -> BoxFuture<'_, Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>> {
        Box::pin(async {
            let none: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>> =
                Box::pin(futures_util::stream::pending());
            none
        })
    }
}

/// The mDNS lookup with this node's LAN name put into what it publishes, and nowhere else (ADR-0465). iroh calls [`AddressLookup::publish`] only when
/// its own data changes, so a rename republishes the last data here.
#[derive(Debug)]
struct LanNamed {
    inner: Box<dyn LanService>,
    state: Mutex<LanState>,
}

#[derive(Debug)]
struct LanState {
    name: Option<UserData>,
    /// What iroh published last, without the name.
    last: Option<EndpointData>,
}

impl LanNamed {
    fn new(inner: Box<dyn LanService>, name: &str) -> Self {
        Self {
            inner,
            state: Mutex::new(LanState {
                name: lan_user_data(name),
                last: None,
            }),
        }
    }

    fn set_name(&self, name: &str) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.name = lan_user_data(name);
        // Before iroh's first publish there is nothing to republish; that publish carries the new name.
        if let Some(last) = &state.last {
            self.inner.publish(&with_name(last, &state.name));
        }
    }
}

impl AddressLookup for LanNamed {
    /// ★Under the lock★ so a rename and a publish reach the inner service in the order they were made; its `publish` only hands the data on.
    fn publish(&self, data: &EndpointData) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        self.inner.publish(&with_name(data, &state.name));
        state.last = Some(data.clone());
    }

    fn resolve(
        &self,
        id: EndpointId,
    ) -> Option<Pin<Box<dyn Stream<Item = Result<LookupItem, LookupError>> + Send>>> {
        self.inner.resolve(id)
    }
}

fn with_name(data: &EndpointData, name: &Option<UserData>) -> EndpointData {
    let mut named = data.clone();
    named.set_user_data(name.clone());
    named
}

/// [`LanConfig::name`] as it goes out: empty = none, else cut to [`LAN_NAME_MAX_BYTES`] on a character boundary.
fn lan_user_data(name: &str) -> Option<UserData> {
    if name.is_empty() {
        return None;
    }
    let cut = &name[..name.floor_char_boundary(LAN_NAME_MAX_BYTES)];
    Some(UserData::try_from(cut.to_string()).expect("cut to UserData::MAX_LENGTH"))
}

/// Another endpoint on the same network ([`IrohEndpoint::lan_events`]). ★Nothing in it is authenticated★ — any host on the LAN can announce any key, name
/// and addresses; the name is raw text from the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanEvent {
    /// Announced, or its record changed: its 32-byte key, the name it announces (`None` = none), its LAN socket addresses.
    Seen {
        key: [u8; 32],
        name: Option<String>,
        addrs: Vec<SocketAddr>,
    },
    /// Its record expired — it left the LAN or stopped announcing.
    Gone { key: [u8; 32] },
}

/// A subscription to [`LanEvent`]s ([`IrohEndpoint::lan_events`]); ends when the endpoint is closed.
///
/// ★Not every change arrives★ (`iroh-mdns-address-lookup` 0.6.1):
/// - records the service cached before this subscription are not replayed;
/// - a refresh that changes nothing is not reported;
/// - an endpoint this one is resolving at that moment (one it dials) is not reported — nor later, as long as its record stays the same: whoever wants it
///   then asks for it ([`LanEvents::ask_for`]);
/// - when a reader falls behind, the service drops what does not fit its 20-event queue, and a dropped `Seen` is not reported again until that record
///   changes or expires.
pub struct LanEvents {
    events: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>,
    asked: Vec<Asked>,
    /// Weak: a strong one would keep the service announcing after [`IrohEndpoint::close`].
    lan: Weak<LanNamed>,
    closed: Closed,
}

type Lookup = Pin<Box<dyn Stream<Item = Result<LookupItem, LookupError>> + Send>>;

/// An endpoint asked for.
struct Asked {
    id: EndpointId,
    /// What the service answers; `None` = it ended, but events sent before that may still be waiting in the event queue.
    answers: Option<Lookup>,
}

enum LanNext {
    Event(DiscoveryEvent),
    Answer(LookupItem),
}

impl LanEvents {
    pub async fn next(&mut self) -> Option<LanEvent> {
        loop {
            // Close first: an event already buffered when the endpoint closed is not handed out.
            let next = tokio::select! {
                biased;
                () = self.closed.wait() => return None,
                next = std::future::poll_fn(|cx| next_of(&mut self.events, &mut self.asked, cx)) => next?,
            };
            let event = match next {
                LanNext::Answer(item) => Some(seen(item.endpoint_info())),
                LanNext::Event(event) => {
                    if let DiscoveryEvent::Discovered {
                        endpoint_info: EndpointInfo { endpoint_id, .. },
                        ..
                    }
                    | DiscoveryEvent::Expired { endpoint_id } = &event
                    {
                        self.ask_anew(*endpoint_id);
                    }
                    lan_event(event)
                }
            };
            if event.is_some() {
                return event;
            }
        }
    }

    /// Asks the service for the endpoint `key`: the record it holds comes as a [`LanEvent::Seen`] — also one that was not reported because the endpoint was
    /// dialed when it was first heard (type doc). Nothing comes when it holds none; the endpoint's next announcement does then.
    /// ★The answer is read for as long as the service gives it★ (about 10 s): until then it reports that endpoint's changes there and nowhere else.
    pub fn ask_for(&mut self, key: &[u8; 32]) {
        if let Ok(id) = PublicKey::from_bytes(key) {
            self.asked.retain(|asked| asked.id != id);
            if let Some(lan) = self.lan.upgrade() {
                let answers = lan.inner.resolve(id);
                self.asked.push(Asked { id, answers });
            }
        }
    }

    /// An event about `id` was read. If `id` was asked for, whether the service said the event before or after what it answered is not known — they come on two
    /// queues, and neither carries a time: asked again, the service says what holds now, and that comes after the event.
    fn ask_anew(&mut self, id: EndpointId) {
        if self.asked.iter().any(|asked| asked.id == id) {
            self.ask_for(id.as_bytes());
        }
    }
}

/// The next event, else the next answer about an endpoint asked for. ★Events first★: an answer read before an older event would be overwritten by it, while an
/// event read before an older answer has that answer dropped and asked for anew ([`LanEvents::ask_anew`]). An endpoint whose answer ended counts as asked for
/// until no event is left that may have been sent before that end. Cancel-safe.
fn next_of(
    events: &mut (impl Stream<Item = DiscoveryEvent> + Unpin),
    asked: &mut Vec<Asked>,
    cx: &mut std::task::Context<'_>,
) -> Poll<Option<LanNext>> {
    loop {
        if let Poll::Ready(event) = events.poll_next_unpin(cx) {
            return Poll::Ready(event.map(LanNext::Event));
        }
        asked.retain(|asked| asked.answers.is_some());
        let mut ended = false;
        for asked in asked.iter_mut() {
            while let Some(answers) = &mut asked.answers {
                match answers.as_mut().poll_next(cx) {
                    Poll::Ready(Some(Ok(item))) => return Poll::Ready(Some(LanNext::Answer(item))),
                    // iroh's mDNS service sends no error on it.
                    Poll::Ready(Some(Err(_))) => {}
                    Poll::Ready(None) => {
                        asked.answers = None;
                        ended = true;
                    }
                    Poll::Pending => break,
                }
            }
        }
        if !ended {
            return Poll::Pending;
        }
    }
}

impl fmt::Debug for LanEvents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LanEvents").finish_non_exhaustive()
    }
}

fn seen(info: &EndpointInfo) -> LanEvent {
    LanEvent::Seen {
        key: *info.endpoint_id.as_bytes(),
        name: info.data.user_data().map(|name| name.as_ref().to_string()),
        addrs: info.data.ip_addrs().copied().collect(),
    }
}

/// `None` for a kind this version does not know (`DiscoveryEvent` is non-exhaustive).
fn lan_event(event: DiscoveryEvent) -> Option<LanEvent> {
    match event {
        DiscoveryEvent::Discovered { endpoint_info, .. } => Some(seen(&endpoint_info)),
        DiscoveryEvent::Expired { endpoint_id } => Some(LanEvent::Gone {
            key: *endpoint_id.as_bytes(),
        }),
        _ => None,
    }
}

/// iroh's mDNS service without a network, driven by hand: what the task of `iroh-mdns-address-lookup` 0.6.1 does with each message (the loop in
/// `MdnsAddressLookup::new`, read from its source), in the same order.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub struct PretendLan(Arc<Mutex<PretendLanTask>>);

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
struct PretendLanTask {
    records: HashMap<EndpointId, EndpointInfo>,
    /// Who resolves an endpoint now — one entry per resolve, kept until its time is up, also when nobody reads it any more.
    resolving: HashMap<EndpointId, Vec<mpsc::UnboundedSender<Result<LookupItem, LookupError>>>>,
    subscribers: Vec<mpsc::UnboundedSender<DiscoveryEvent>>,
}

#[cfg(any(test, feature = "test-support"))]
impl PretendLan {
    fn task(&self) -> MutexGuard<'_, PretendLanTask> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// An announcement of `key` arrived.
    pub fn heard(&self, key: &[u8; 32], name: &str, addrs: &[SocketAddr]) {
        let id = PublicKey::from_bytes(key).expect("a key");
        let mut data = EndpointData::from_iter(addrs.iter().copied().map(TransportAddr::Ip));
        data.set_user_data(lan_user_data(name));
        let info = EndpointInfo::from_parts(id, data);
        let mut task = self.task();
        if task.records.insert(id, info.clone()).as_ref() == Some(&info) {
            return;
        }
        if let Some(resolving) = task.resolving.get(&id) {
            for answer in resolving {
                let _ = answer.send(Ok(LookupItem::new(info.clone(), "mdns", None)));
            }
            return;
        }
        task.tell(DiscoveryEvent::Discovered {
            endpoint_info: info,
            last_updated: None,
        });
    }

    /// Nothing was heard from `key` for too long.
    pub fn expired(&self, key: &[u8; 32]) {
        let endpoint_id = PublicKey::from_bytes(key).expect("a key");
        let mut task = self.task();
        task.records.remove(&endpoint_id);
        task.tell(DiscoveryEvent::Expired { endpoint_id });
    }

    /// iroh began to dial `key` — it resolves it.
    pub fn dialed(&self, key: &[u8; 32]) {
        drop(self.resolve(PublicKey::from_bytes(key).expect("a key")));
    }

    /// The time of every resolve of `key` is up.
    pub fn resolves_ended(&self, key: &[u8; 32]) {
        let id = PublicKey::from_bytes(key).expect("a key");
        self.task().resolving.remove(&id);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PretendLanTask {
    fn tell(&mut self, event: DiscoveryEvent) {
        self.subscribers
            .retain(|subscriber| subscriber.send(event.clone()).is_ok());
    }
}

#[cfg(any(test, feature = "test-support"))]
impl AddressLookup for PretendLan {
    fn resolve(&self, id: EndpointId) -> Option<Lookup> {
        let (answer, answers) = mpsc::unbounded_channel();
        let mut task = self.task();
        if let Some(info) = task.records.get(&id) {
            let _ = answer.send(Ok(LookupItem::new(info.clone(), "mdns", None)));
        }
        task.resolving.entry(id).or_default().push(answer);
        Some(Box::pin(received(answers)))
    }
}

#[cfg(any(test, feature = "test-support"))]
impl LanService for PretendLan {
    fn events(&self) -> BoxFuture<'_, Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>> {
        let (subscriber, events) = mpsc::unbounded_channel();
        self.task().subscribers.push(subscriber);
        let events: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>> = Box::pin(received(events));
        Box::pin(std::future::ready(events))
    }
}

#[cfg(any(test, feature = "test-support"))]
fn received<T: Send>(queue: mpsc::UnboundedReceiver<T>) -> impl Stream<Item = T> + Send {
    futures_util::stream::unfold(queue, |mut queue| async move {
        let one = queue.recv().await?;
        Some((one, queue))
    })
}

/// Changes of this endpoint's direct addresses ([`IrohEndpoint::local_addr_changes`]).
pub struct LocalAddrChanges {
    addrs: Pin<Box<dyn Stream<Item = EndpointAddr> + Send>>,
    closed: Closed,
    seen: DirectSet,
}

impl LocalAddrChanges {
    /// The new set of direct addresses, each time it differs from the last one seen (a home-relay change alone is not one); `None` once the endpoint is
    /// closed.
    pub async fn next(&mut self) -> Option<Vec<SocketAddr>> {
        loop {
            // Close first, as in `LanEvents::next`.
            let addr = tokio::select! {
                biased;
                () = self.closed.wait() => return None,
                addr = self.addrs.next() => addr?,
            };
            if let Some(changed) = self.seen.note(&addr) {
                return Some(changed);
            }
        }
    }
}

impl fmt::Debug for LocalAddrChanges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalAddrChanges")
            .field("seen", &self.seen)
            .finish_non_exhaustive()
    }
}

// ── The path a link runs on ───────────────────────────────────────────────────

/// How a live link reaches the other endpoint now — the path iroh selected for its data. An open but unselected path (a relay kept beside a
/// direct one) is not one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPath {
    /// Directly, at this address of the peer.
    Direct(SocketAddr),
    Relay,
}

/// The links to one peer in the order their paths were first noted (each link's own task notes it, so of two that came up together either
/// can be first), each with its path (`None` = iroh has none selected, or one of another kind).
type PeerPaths = Vec<(u64, Option<LinkPath>)>;

/// The paths of an endpoint's live links ([`IrohEndpoint::link_paths`]).
#[derive(Debug, Clone)]
pub struct LinkPaths {
    table: watch::Receiver<HashMap<[u8; 32], PeerPaths>>,
}

impl LinkPaths {
    /// Every peer with a live link whose path is known. Two links to one peer (both sides dialed at once) = the last in that order; iroh selects one path
    /// per peer for all of them.
    pub fn now(&mut self) -> HashMap<[u8; 32], LinkPath> {
        self.table
            .borrow_and_update()
            .iter()
            .filter_map(|(key, links)| {
                Some((*key, links.iter().rev().find_map(|(_, path)| *path)?))
            })
            .collect()
    }

    /// Waits until a link came up, ended or moved to another path since the last [`LinkPaths::now`] — never ends by itself (pending once the
    /// endpoint and its dialers are gone). Cancel-safe.
    pub async fn changed(&mut self) {
        if self.table.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

/// Follows the path of every link of one endpoint. Cheap to clone.
#[derive(Clone)]
struct PathBook {
    table: Arc<watch::Sender<HashMap<[u8; 32], PeerPaths>>>,
    next: Arc<AtomicU64>,
}

impl PathBook {
    fn new() -> Self {
        Self {
            table: Arc::new(watch::Sender::new(HashMap::new())),
            next: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Notes `conn`'s path now and at every change until it closes. ★No poll★: iroh 1.4 reports each path opened, closed and selected
    /// (`Connection::path_events`). The task keeps nothing alive — a weak handle, and it ends with the connection.
    fn follow(&self, conn: &Connection) {
        let entry = PathEntry {
            table: self.table.clone(),
            key: *conn.remote_id().as_bytes(),
            link: self.next.fetch_add(1, Ordering::Relaxed),
        };
        // Subscribed before the first read, so a change in between is not lost.
        let mut events = conn.path_events();
        let conn = conn.weak_handle();
        let closed = conn.closed();
        tokio::spawn(async move {
            let mut closed = std::pin::pin!(closed);
            loop {
                let Some(live) = conn.upgrade() else { return };
                entry.note(selected(
                    live.paths()
                        .iter()
                        .map(|path| (path.is_selected(), path.remote_addr().clone())),
                ));
                drop(live);
                tokio::select! {
                    biased;
                    _ = &mut closed => return,
                    event = events.next() => if event.is_none() { return },
                }
            }
        });
    }
}

/// The path among a connection's open ones that carries its data.
fn selected(paths: impl Iterator<Item = (bool, TransportAddr)>) -> Option<LinkPath> {
    paths
        .filter(|(selected, _)| *selected)
        .find_map(|(_, addr)| match addr {
            TransportAddr::Ip(addr) => Some(LinkPath::Direct(addr)),
            TransportAddr::Relay(_) => Some(LinkPath::Relay),
            _ => None,
        })
}

/// One link's row in the table — gone when this is dropped.
struct PathEntry {
    table: Arc<watch::Sender<HashMap<[u8; 32], PeerPaths>>>,
    key: [u8; 32],
    link: u64,
}

impl PathEntry {
    fn note(&self, path: Option<LinkPath>) {
        self.table.send_if_modified(|table| {
            let links = table.entry(self.key).or_default();
            match links.iter_mut().find(|(link, _)| *link == self.link) {
                Some((_, noted)) if *noted == path => false,
                Some((_, noted)) => {
                    *noted = path;
                    true
                }
                None => {
                    links.push((self.link, path));
                    true
                }
            }
        });
    }
}

impl Drop for PathEntry {
    fn drop(&mut self) {
        self.table.send_if_modified(|table| {
            let Some(links) = table.get_mut(&self.key) else {
                return false;
            };
            links.retain(|(link, _)| *link != self.link);
            if links.is_empty() {
                table.remove(&self.key);
            }
            true
        });
    }
}

/// The endpoint's close as a future that may be awaited again after it fired.
struct Closed(Option<Pin<Box<dyn Future<Output = ()> + Send>>>);

impl Closed {
    fn of(endpoint: &Endpoint) -> Self {
        Self(Some(Box::pin(endpoint.closed())))
    }

    /// Ready once the endpoint is closed, and at once every time after. Cancel-safe.
    async fn wait(&mut self) {
        if let Some(closing) = &mut self.0 {
            closing.await;
            self.0 = None;
        }
    }
}

/// The last direct-address set seen; the first one is the baseline, not a change.
#[derive(Debug, Default)]
struct DirectSet {
    last: Option<Vec<SocketAddr>>,
}

impl DirectSet {
    fn note(&mut self, addr: &EndpointAddr) -> Option<Vec<SocketAddr>> {
        let now: Vec<SocketAddr> = addr.ip_addrs().copied().collect();
        match self.last.replace(now.clone()) {
            Some(before) if before != now => Some(now),
            _ => None,
        }
    }
}

// ── Dialing side ──────────────────────────────────────────────────────────────

/// A [`Dialer`] of one protocol over the endpoint's QUIC connections; [`Address`] = [`dial_address`]. ★Failures are [`DialFailure::Unreachable`]★, except a peer
/// close with a terminal code that lands while connecting ([`DialFailure::Refused`], see the file header).
#[derive(Clone)]
pub struct IrohDialer {
    inner: Arc<Shared>,
    protocol: IrohProtocol,
}

impl fmt::Debug for IrohDialer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohDialer")
            .field("protocol", &self.protocol)
            .finish_non_exhaustive()
    }
}

impl Dialer for IrohDialer {
    fn dial(
        &self,
        addr: &Address,
    ) -> BoxFuture<'_, Result<(Box<dyn LinkTx>, Box<dyn LinkRx>), DialFailure>> {
        let target = parse_dial_address(addr);
        Box::pin(async move {
            // ★The connection is made inside the future★ ([`Dialer`] contract: cancelled, nothing is left behind).
            check_protocol(&self.protocol)?;
            let (key, mut direct) = target?;
            if self.inner.loopback_only && !direct.is_empty() {
                direct.retain(|addr| addr.ip().is_loopback());
                if direct.is_empty() {
                    return Err(LinkError::new(
                        "iroh dial: loopback only, and no address of the peer is",
                    )
                    .into());
                }
            }
            let id = PublicKey::from_bytes(&key).map_err(|e| {
                LinkError::new(format!("iroh dial: invalid peer key: {}", chain(&e)))
            })?;
            let remote = dial_target(id, &direct, &self.inner.relays);
            // `connect` awaits the full handshake — `Connecting::into_0rtt` is never reached (ADR-0388 decision 3).
            let conn = match self
                .inner
                .endpoint
                .connect(remote, &self.protocol.alpn)
                .await
            {
                Ok(conn) => conn,
                Err(err) => return Err(dial_failure(&err)),
            };
            let (mut send, recv) = match conn.open_bi().await {
                Ok(streams) => streams,
                Err(err) => return Err(lost_while_dialing(&err)),
            };
            if let Err(err) = send.write_all(&[PREAMBLE]).await {
                // A peer close that already landed is read by the handshake from these ends (file header 「close mapping」).
                if !matches!(
                    err,
                    WriteError::ConnectionLost(ConnectionError::ApplicationClosed(_))
                ) {
                    return Err(LinkError::new(format!("iroh dial: preamble: {err}")).into());
                }
            }
            self.inner.paths.follow(&conn);
            Ok(split_link(conn, send, recv, self.protocol.max_payload))
        })
    }
}

/// What a dial gives iroh: the key, the given direct addresses, and every relay of this endpoint's relay map.
// ADR-0464: with no lookup service iroh dials only the relays and addresses given (`Endpoint::connect` docs) — so a peer on the same relay map is
// reachable by key alone; one on another map needs a direct address or the lookup.
fn dial_target(id: PublicKey, direct: &[SocketAddr], relays: &[RelayUrl]) -> EndpointAddr {
    EndpointAddr::from_parts(
        id,
        relays
            .iter()
            .cloned()
            .map(TransportAddr::Relay)
            .chain(direct.iter().copied().map(TransportAddr::Ip)),
    )
}

fn dial_failure(err: &ConnectError) -> DialFailure {
    let closed = match err {
        ConnectError::Connecting {
            source:
                ConnectingError::ConnectionError {
                    source: ConnectionError::ApplicationClosed(close),
                    ..
                },
            ..
        }
        | ConnectError::Connection {
            source: ConnectionError::ApplicationClosed(close),
            ..
        } => Some(close),
        _ => None,
    };
    let text = format!("iroh connect: {}", chain(err));
    match closed {
        Some(close) => closed_while_dialing(close, text),
        None => LinkError::new(text).into(),
    }
}

fn lost_while_dialing(err: &ConnectionError) -> DialFailure {
    let text = format!("iroh dial: open stream: {err}");
    match err {
        ConnectionError::ApplicationClosed(close) => closed_while_dialing(close, text),
        _ => LinkError::new(text).into(),
    }
}

/// The peer closed before the dial was done: a terminal code is a refusal, every other one (`text` says it) a failure to connect.
fn closed_while_dialing(close: &ApplicationClose, text: String) -> DialFailure {
    let code = u16::try_from(close.error_code.into_inner()).map(CloseCode);
    match code {
        Ok(code) if RejectKind::of(code) == Some(RejectKind::Terminal) => DialFailure::Refused {
            code,
            reason: String::from_utf8_lossy(&close.reason).into_owned(),
        },
        Ok(CloseCode::GOING_AWAY) => LinkError::going_away(text).into(),
        _ => LinkError::new(text).into(),
    }
}

// ── Accepting side ────────────────────────────────────────────────────────────

/// The endpoint's only [`Listener`] ([`IrohEndpoint::bind`]): one task takes connections, each is gated on its own task, finished ones wait in a ready queue
/// (holding their permit) for [`Listener::accept`]. ★Dropping it reaps those tasks and closes the queued links★ — the endpoint keeps dialing.
pub struct IrohListener {
    ready: mpsc::Receiver<Accepted>,
    permits: PermitPool,
    driver: JoinHandle<()>,
}

impl IrohListener {
    /// Accept permits currently held (stream-accept wait, ready queue, taken-not-released).
    pub fn permits_in_use(&self) -> usize {
        self.permits.in_use()
    }

    /// [`IrohAcceptPolicy::max_pending`].
    pub fn permit_limit(&self) -> usize {
        self.permits.limit()
    }

    pub fn queued(&self) -> usize {
        self.ready.len()
    }
}

impl fmt::Debug for IrohListener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IrohListener")
            .field("permits", &self.permits)
            .field("queued", &self.queued())
            .finish_non_exhaustive()
    }
}

impl Listener for IrohListener {
    fn accept(&mut self) -> BoxFuture<'_, Result<Accepted, LinkError>> {
        Box::pin(async move {
            self.ready
                .recv()
                .await
                .ok_or_else(|| LinkError::new("iroh listener: the endpoint is closed"))
        })
    }
}

impl Drop for IrohListener {
    fn drop(&mut self) {
        // The accept task holds the set of gate tasks, so they are reaped together (`drive`).
        self.driver.abort();
    }
}

struct Gate {
    policy: IrohAcceptPolicy,
    permits: PermitPool,
    clock: Arc<dyn Clock>,
    offered: Offered,
    paths: PathBook,
}

/// Takes connections until the endpoint closes. ★Never waits on one connection★ — each is gated on its own task, held by `gates` so reaping this reaps them.
async fn drive(endpoint: Endpoint, gate: Arc<Gate>, ready: mpsc::Sender<Accepted>) {
    let mut gates = JoinSet::new();
    loop {
        tokio::select! {
            incoming = endpoint.accept() => match incoming {
                Some(incoming) => {
                    gates.spawn(admit(incoming, gate.clone(), ready.clone()));
                }
                None => return,
            },
            Some(_) = gates.join_next(), if !gates.is_empty() => {}
        }
    }
}

/// One connection through the gate (file header 「accepting」). Every early return drops `conn` or closes it with a code.
async fn admit(incoming: Incoming, gate: Arc<Gate>, ready: mpsc::Sender<Accepted>) {
    let remote = match incoming.remote_addr() {
        IncomingAddr::Ip(addr) => Some(addr.to_string()),
        IncomingAddr::Relay { url, .. } => Some(format!("relay {url}")),
        _ => None,
    };
    let Ok(accepting) = incoming.accept() else {
        return;
    };
    // Dropping `accepting` at the deadline abandons the half-open connection. Past it, TLS has checked the ALPN and proven the peer's key.
    let Ok(Ok(conn)) = with_deadline(&*gate.clock, gate.policy.handshake_timeout, accepting).await
    else {
        return;
    };
    let key = *conn.remote_id().as_bytes();
    let protocol = conn.alpn().to_vec();
    // Taken off the list while this handshake ran — told as leaving, not as a refusal: the next dial finds the protocol gone.
    let Some(max_payload) = gate.offered.max_payload(&protocol) else {
        conn.close(close_code(CloseCode::GOING_AWAY), b"protocol not offered");
        return;
    };
    // Dropped with the connection on every way out below.
    let pass = match (gate.policy.accept_if)(&key, &protocol) {
        Ok(pass) => pass,
        Err(why) => {
            let close = why.close();
            conn.close(close_code(close.code), close.reason.as_bytes());
            return;
        }
    };
    let Some(permit) = gate.permits.try_take() else {
        conn.close(close_code(CloseCode::GOING_AWAY), b"accept queue full");
        return;
    };
    let opened = with_deadline(
        &*gate.clock,
        gate.policy.stream_accept_timeout,
        open_stream(&conn),
    )
    .await;
    let (send, recv) = match opened {
        Ok(Opened::Link(send, recv)) => (send, recv),
        Ok(Opened::BadPreamble) => {
            conn.close(close_code(CloseCode::PROTOCOL_ERROR), b"no preamble");
            return;
        }
        // `accept_bi` fails only when the connection is gone — nothing to close.
        Ok(Opened::Gone) => return,
        Err(Elapsed) => {
            conn.close(
                close_code(CloseCode::PROTOCOL_ERROR),
                b"no link stream within the accept deadline",
            );
            return;
        }
    };
    let upgraded_at = gate.clock.now();
    let info = LinkInfo {
        remote: remote.map(|text| mask_reason(&text)),
        origin: None,
        peer_key: Some(key.to_vec()),
        socket_ends: None,
        protocol: Some(protocol),
    };
    gate.paths.follow(&conn);
    let (tx, rx) = split_link(conn, send, recv, max_payload);
    let accepted = Accepted::new(tx, rx, info, upgraded_at, permit).with_pass(pass);
    // Full is unreachable (capacity comment in `IrohEndpoint::bind`); Closed = the listener was dropped. Either way the link closes here.
    let _ = ready.try_send(accepted);
}

enum Opened {
    Link(SendStream, RecvStream),
    /// A wrong preamble, or the stream ended or was reset before it (the connection may still be open).
    BadPreamble,
    /// The connection ended before a stream came.
    Gone,
}

/// The dialer's stream and its preamble.
async fn open_stream(conn: &Connection) -> Opened {
    let Ok((send, mut recv)) = conn.accept_bi().await else {
        return Opened::Gone;
    };
    let mut preamble = [0u8; 1];
    match recv.read_exact(&mut preamble).await {
        Ok(()) if preamble[0] == PREAMBLE => Opened::Link(send, recv),
        _ => Opened::BadPreamble,
    }
}

// ── The two link ends ─────────────────────────────────────────────────────────

/// What both ends of one link share. ★Dropping the last end closes the connection with code 0 before the streams go★ — a stream dropped first would send its
/// end (FIN / STOP_SENDING) ahead of the close, and the peer would read "stream ended" instead of a close.
struct LinkShared {
    conn: Connection,
    parked_send: Mutex<Option<SendStream>>,
    parked_recv: Mutex<Option<RecvStream>>,
}

impl Drop for LinkShared {
    fn drop(&mut self) {
        // A no-op if a close already went out; the parked streams drop after this, on a closed connection, so they send nothing.
        self.conn.close(VarInt::from_u32(0), b"");
    }
}

fn split_link(
    conn: Connection,
    send: SendStream,
    recv: RecvStream,
    max_payload: usize,
) -> (Box<dyn LinkTx>, Box<dyn LinkRx>) {
    let shared = Arc::new(LinkShared {
        conn,
        parked_send: Mutex::new(None),
        parked_recv: Mutex::new(None),
    });
    (
        Box::new(IrohTx {
            send: Some(send),
            shared: shared.clone(),
            max_payload,
            mid_frame: false,
        }),
        Box::new(IrohRx {
            recv: Some(recv),
            shared,
            max_payload,
            failed: false,
        }),
    )
}

/// The frame header, or `None` for a frame over `max_payload`.
fn encode_header(frame: &Frame, max_payload: usize) -> Option<[u8; HEADER_LEN]> {
    let (kind, len) = match frame {
        Frame::Text(text) => (KIND_TEXT, text.len()),
        Frame::Binary(bytes) => (KIND_BINARY, bytes.len()),
        Frame::Keepalive => (KIND_KEEPALIVE, 0),
    };
    if len > max_payload {
        return None;
    }
    let len = u32::try_from(len).ok()?;
    let mut header = [0u8; HEADER_LEN];
    header[0] = kind;
    header[1..].copy_from_slice(&len.to_be_bytes());
    Some(header)
}

/// A header read back: the kind byte and the payload length, or why the framing is broken.
fn parse_header(header: [u8; HEADER_LEN], max_payload: usize) -> Result<(u8, usize), String> {
    let mut len = [0u8; 4];
    len.copy_from_slice(&header[1..]);
    let len = u32::from_be_bytes(len) as usize;
    match header[0] {
        KIND_TEXT | KIND_BINARY if len > max_payload => Err(format!(
            "a frame of {len} bytes is over the {max_payload}-byte cap"
        )),
        KIND_TEXT | KIND_BINARY => Ok((header[0], len)),
        KIND_KEEPALIVE if len == 0 => Ok((KIND_KEEPALIVE, 0)),
        KIND_KEEPALIVE => Err(format!("a keepalive carries {len} bytes")),
        kind => Err(format!("unknown frame kind {kind}")),
    }
}

struct IrohTx {
    /// `None` only inside `drop` (parked into [`LinkShared`]).
    send: Option<SendStream>,
    shared: Arc<LinkShared>,
    max_payload: usize,
    /// A write was cut inside a frame (its future dropped) — the stream must not end there (`close`).
    mid_frame: bool,
}

impl IrohTx {
    async fn write(&mut self, frame: Frame) -> Result<(), LinkError> {
        // ★Over the cap fails as a value★ — never a write and never a panic (same reason as `ws` `WsTx::send`, ADR-0292).
        let header = encode_header(&frame, self.max_payload).ok_or_else(|| {
            LinkError::new(format!(
                "iroh write: the outgoing frame is over the {}-byte cap the receiver enforces",
                self.max_payload
            ))
        })?;
        let send = self.send.as_mut().expect("present until drop");
        self.mid_frame = true;
        let written = match send.write_all(&header).await {
            Ok(()) => match &frame {
                Frame::Text(text) => send.write_all(text.as_bytes()).await,
                Frame::Binary(bytes) => send.write_all(bytes).await,
                Frame::Keepalive => Ok(()),
            },
            Err(err) => Err(err),
        };
        self.mid_frame = false;
        match written {
            Ok(()) => Ok(()),
            // The peer said why it closed; the read side reports that code (file header 「close mapping」).
            Err(WriteError::ConnectionLost(ConnectionError::ApplicationClosed(_))) => Ok(()),
            Err(err) => Err(LinkError::new(format!("iroh write: {err}"))),
        }
    }
}

impl LinkTx for IrohTx {
    fn send(&mut self, frame: Frame) -> BoxFuture<'_, Result<(), LinkError>> {
        Box::pin(self.write(frame))
    }

    /// A keepalive frame — the peer's read side raises it as [`Frame::Keepalive`].
    fn ping(&mut self) -> BoxFuture<'_, Result<(), LinkError>> {
        Box::pin(self.write(Frame::Keepalive))
    }

    /// Delivers what was written, then closes (file header 「close mapping」). ★The close goes out even if this future is dropped★ (`CloseOnDrop`).
    fn close(&mut self, close: Close) -> BoxFuture<'_, ()> {
        // ★Built before the future★ — a future dropped before its first poll still sends the close.
        let closing = CloseOnDrop {
            conn: self.shared.conn.clone(),
            code: close_code(close.code),
            reason: clamp_close_reason(&close.reason).as_bytes().to_vec(),
        };
        Box::pin(async move {
            let _closing = closing;
            if self.mid_frame {
                return;
            }
            if let Some(send) = self.send.as_mut() {
                if send.finish().is_ok() {
                    // `Ok(None)` = every byte acknowledged; an error = the connection or stream already ended. Either way, close now.
                    let _ = send.stopped().await;
                }
            }
        })
    }

    /// Closes the QUIC connection at once with the code — no FIN, no wait for acknowledgements; what the peer has not acknowledged is lost.
    fn abort(&mut self, close: Close) -> BoxFuture<'_, ()> {
        self.shared.conn.close(
            close_code(close.code),
            clamp_close_reason(&close.reason).as_bytes(),
        );
        Box::pin(async {})
    }
}

impl Drop for IrohTx {
    fn drop(&mut self) {
        if let Some(send) = self.send.take() {
            *self
                .shared
                .parked_send
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(send);
        }
    }
}

/// Sends the close when dropped — at the end of [`IrohTx::close`] or when its caller's deadline drops that future.
struct CloseOnDrop {
    conn: Connection,
    code: VarInt,
    reason: Vec<u8>,
}

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.conn.close(self.code, &self.reason);
    }
}

struct IrohRx {
    /// `None` only inside `drop` (parked into [`LinkShared`]).
    recv: Option<RecvStream>,
    shared: Arc<LinkShared>,
    max_payload: usize,
    /// Reading already failed — ★keeps [`LinkRead::Closed`] meaning "the peer said so"★ ([`LinkRx::recv`] contract).
    failed: bool,
}

impl IrohRx {
    async fn read(&mut self) -> Result<LinkRead, LinkError> {
        if self.failed {
            return Err(LinkError::new("iroh read: link already failed"));
        }
        let recv = self.recv.as_mut().expect("present until drop");
        let mut header = [0u8; HEADER_LEN];
        match recv.read_exact(&mut header).await {
            Ok(()) => {}
            // The peer ended its stream at a frame boundary — it is closing; its close follows.
            Err(ReadExactError::FinishedEarly(0)) => return self.peer_finished().await,
            Err(err) => return self.read_failed(err),
        }
        let (kind, len) = match parse_header(header, self.max_payload) {
            Ok(parsed) => parsed,
            Err(why) => return Err(self.violation(&why)),
        };
        if kind == KIND_KEEPALIVE {
            return Ok(LinkRead::Frame(Frame::Keepalive));
        }
        let mut payload = vec![0u8; len];
        let recv = self.recv.as_mut().expect("present until drop");
        if let Err(err) = recv.read_exact(&mut payload).await {
            return self.read_failed(err);
        }
        if kind == KIND_BINARY {
            return Ok(LinkRead::Frame(Frame::Binary(payload)));
        }
        match String::from_utf8(payload) {
            Ok(text) => Ok(LinkRead::Frame(Frame::Text(text))),
            Err(_) => Err(self.violation("a text frame that is not UTF-8")),
        }
    }

    /// Broken framing: close with [`CloseCode::PROTOCOL_ERROR`] and fail from now on.
    fn violation(&mut self, why: &str) -> LinkError {
        self.failed = true;
        self.shared.conn.close(
            close_code(CloseCode::PROTOCOL_ERROR),
            clamp_close_reason(why).as_bytes(),
        );
        LinkError::new(format!("iroh read: {why}"))
    }

    /// A FIN at a frame boundary: wait (bounded) for the close our peer sends right after it ([`LinkTx::close`]).
    async fn peer_finished(&mut self) -> Result<LinkRead, LinkError> {
        match tokio::time::timeout(FIN_CLOSE_GRACE, self.shared.conn.closed()).await {
            Ok(lost) => self.connection_lost(lost),
            Err(_) => Err(self.violation("the link stream ended without a close")),
        }
    }

    fn read_failed(&mut self, err: ReadExactError) -> Result<LinkRead, LinkError> {
        match err {
            ReadExactError::ReadError(ReadError::ConnectionLost(lost)) => {
                self.connection_lost(lost)
            }
            // A frame boundary FIN never reaches here (`read`); our peer never resets the stream (`LinkShared`).
            ReadExactError::FinishedEarly(_) => {
                Err(self.violation("the link stream ended inside a frame"))
            }
            ReadExactError::ReadError(ReadError::Reset(code)) => {
                Err(self.violation(&format!("the link stream was reset (code {code})")))
            }
            ReadExactError::ReadError(err) => {
                self.failed = true;
                Err(LinkError::new(format!("iroh read: {err}")))
            }
        }
    }

    fn connection_lost(&mut self, lost: ConnectionError) -> Result<LinkRead, LinkError> {
        match lost {
            ConnectionError::ApplicationClosed(close) => {
                let read = peer_close(close.error_code.into_inner(), &close.reason);
                self.failed = read.is_err();
                read
            }
            // Idle-out, a transport error, our own close, a reset connection — locally detected, so never `Closed`.
            lost => {
                self.failed = true;
                Err(LinkError::new(format!("iroh read: {lost}")))
            }
        }
    }
}

impl LinkRx for IrohRx {
    fn recv(&mut self) -> BoxFuture<'_, Result<LinkRead, LinkError>> {
        Box::pin(self.read())
    }
}

impl Drop for IrohRx {
    fn drop(&mut self) {
        if let Some(recv) = self.recv.take() {
            *self
                .shared
                .parked_recv
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = Some(recv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only the path iroh selected counts: a link that starts over a relay is a relay link until the direct path is selected, also while
    /// both are open, and one with none selected is not known — never read as a relay.
    #[test]
    fn the_selected_path_says_how_a_link_runs() {
        let relay = || TransportAddr::Relay("https://relay.example.net".parse().unwrap());
        let ip: SocketAddr = "192.168.0.7:47120".parse().unwrap();
        let path = |paths: Vec<(bool, TransportAddr)>| selected(paths.into_iter());
        assert_eq!(path(vec![(true, relay())]), Some(LinkPath::Relay));
        assert_eq!(
            path(vec![(true, relay()), (false, TransportAddr::Ip(ip))]),
            Some(LinkPath::Relay)
        );
        assert_eq!(
            path(vec![(false, relay()), (true, TransportAddr::Ip(ip))]),
            Some(LinkPath::Direct(ip))
        );
        assert_eq!(path(vec![(false, relay())]), None);
        assert_eq!(path(vec![]), None);
    }

    /// Two links to one peer: the newer one's path is the peer's; when it ends the older one's stands, and the peer goes with its last
    /// link. A note that changes nothing wakes nobody.
    #[test]
    fn the_path_table_keeps_a_peer_until_its_last_link_ends() {
        let book = PathBook::new();
        let mut paths = LinkPaths {
            table: book.table.subscribe(),
        };
        let key = [7; 32];
        let entry = |link| PathEntry {
            table: book.table.clone(),
            key,
            link,
        };
        let ip: SocketAddr = "192.168.0.7:47120".parse().unwrap();
        let older = entry(1);
        older.note(Some(LinkPath::Relay));
        let newer = entry(2);
        newer.note(None);
        assert_eq!(paths.now().get(&key), Some(&LinkPath::Relay));
        newer.note(Some(LinkPath::Direct(ip)));
        assert!(paths.table.has_changed().unwrap());
        assert_eq!(paths.now().get(&key), Some(&LinkPath::Direct(ip)));
        newer.note(Some(LinkPath::Direct(ip)));
        assert!(!paths.table.has_changed().unwrap(), "the same path again");
        drop(newer);
        assert_eq!(paths.now().get(&key), Some(&LinkPath::Relay));
        drop(older);
        assert!(paths.now().is_empty());
        assert!(book.table.borrow().is_empty(), "nothing is kept for it");
    }

    #[test]
    fn a_dial_address_reads_back_its_key_and_direct_addresses() {
        let key: [u8; 32] = std::array::from_fn(|i| (i * 7) as u8);
        let direct: Vec<SocketAddr> = vec![
            "127.0.0.1:4433".parse().unwrap(),
            "[::1]:4433".parse().unwrap(),
        ];
        assert_eq!(
            parse_dial_address(&dial_address(&key, &direct)).unwrap(),
            (key, direct)
        );
        assert_eq!(
            parse_dial_address(&dial_address(&key, &[])).unwrap(),
            (key, Vec::new())
        );
    }

    /// A list change that lands while a connection still shakes hands on the old list: the TLS layer let the protocol through, the list has it no more. Told as
    /// leaving, before the gate and without a permit.
    // ADR-0552
    #[tokio::test]
    async fn a_protocol_taken_off_under_a_running_handshake_is_told_going_away_before_the_gate() {
        use std::sync::atomic::AtomicUsize;

        let protocol = IrohProtocol {
            alpn: b"engram/test/1".to_vec(),
            max_payload: 1024,
        };
        let asked = Arc::new(AtomicUsize::new(0));
        let bind = |seed: u8, protocols: Vec<IrohProtocol>| {
            let asked = asked.clone();
            IrohEndpoint::bind(
                IrohConfig {
                    secret_key: [seed; 32],
                    protocols,
                    listen_port: 0,
                    loopback_only: true,
                    relay: Helper::Disabled,
                    address_lookup: Helper::Disabled,
                    lan: None,
                },
                IrohAcceptPolicy {
                    accept_if: Arc::new(move |_: &[u8; 32], _: &[u8]| {
                        asked.fetch_add(1, Ordering::SeqCst);
                        Ok(None)
                    }),
                    handshake_timeout: Duration::from_secs(10),
                    stream_accept_timeout: Duration::from_secs(10),
                    max_pending: 1,
                },
                Arc::new(crate::clock::SystemClock),
            )
        };
        let (a, _a_listener) = bind(71, Vec::new()).await.unwrap();
        let (b, b_listener) = bind(72, vec![protocol.clone()]).await.unwrap();
        // Only our list: what the TLS layer offers stays, as for a handshake it began before the change.
        b.inner.offered.lock().clear();

        let target = dial_address(&b.id(), &b.bound_addrs());
        let closed = match a.dialer(protocol).dial(&target).await {
            Err(DialFailure::Unreachable(why)) => why.going_away,
            Err(refused) => panic!("told as a refusal: {refused:?}"),
            Ok((_tx, mut rx)) => matches!(
                rx.recv().await,
                Ok(LinkRead::Closed(Some(close))) if close.code == CloseCode::GOING_AWAY
            ),
        };
        assert!(closed, "going away");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "the gate was asked");
        assert_eq!((b_listener.permits_in_use(), b_listener.queued()), (0, 0));
    }

    #[test]
    fn anything_but_a_dial_address_is_refused() {
        let key = [0xab; 32];
        let good = dial_address(&key, &[]).as_str().to_string();
        for bad in [
            String::new(),
            "ws://127.0.0.1:1/".to_string(),
            good.replace("iroh:", "iroh;"),
            good[..good.len() - 2].to_string(),
            format!("{good}00"),
            good.replacen('a', "g", 1),
            format!("{good}@"),
            format!("{good}@127.0.0.1"),
            format!("iroh:{}", "é".repeat(32)),
        ] {
            assert!(
                parse_dial_address(&Address::new(bad.clone())).is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn each_frame_kind_round_trips_through_its_header() {
        for (frame, kind, len) in [
            (Frame::Text("hé".into()), KIND_TEXT, 3),
            (Frame::Binary(vec![1, 2]), KIND_BINARY, 2),
            (Frame::Keepalive, KIND_KEEPALIVE, 0),
        ] {
            let header = encode_header(&frame, 16).expect("under the cap");
            assert_eq!(parse_header(header, 16), Ok((kind, len)), "{frame:?}");
        }
    }

    #[test]
    fn a_frame_at_the_cap_passes_and_one_over_it_is_refused_both_ways() {
        assert!(encode_header(&Frame::Binary(vec![0; 8]), 8).is_some());
        assert!(encode_header(&Frame::Binary(vec![0; 9]), 8).is_none());
        let header = |kind: u8, len: u32| {
            let mut h = [kind, 0, 0, 0, 0];
            h[1..].copy_from_slice(&len.to_be_bytes());
            h
        };
        assert_eq!(parse_header(header(KIND_TEXT, 8), 8), Ok((KIND_TEXT, 8)));
        assert!(parse_header(header(KIND_TEXT, 9), 8).is_err());
        assert!(parse_header(header(KIND_BINARY, u32::MAX), 8).is_err());
    }

    #[test]
    fn a_broken_header_is_refused() {
        assert!(parse_header([0, 0, 0, 0, 0], 8).is_err(), "kind 0");
        assert!(parse_header([9, 0, 0, 0, 0], 8).is_err(), "unknown kind");
        assert!(
            parse_header([KIND_KEEPALIVE, 0, 0, 0, 1], 8).is_err(),
            "keepalive with a payload"
        );
    }

    #[test]
    fn a_peer_close_with_code_zero_is_a_close_without_a_code() {
        assert!(matches!(peer_close(0, b"bye"), Ok(LinkRead::Closed(None))));
    }

    #[test]
    fn a_peer_close_carries_its_code_and_reason() {
        match peer_close(4001, b"not paired") {
            Ok(LinkRead::Closed(Some(close))) => {
                assert_eq!(close.code, CloseCode::HANDSHAKE_REJECTED);
                assert_eq!(close.reason, "not paired");
            }
            other => panic!("{other:?}"),
        }
        match peer_close(4005, &[0xff, b'x']) {
            Ok(LinkRead::Closed(Some(close))) => assert_eq!(close.reason, "\u{fffd}x"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_peer_close_code_beyond_u16_is_a_read_error() {
        assert!(peer_close(u64::from(u16::MAX) + 1, b"").is_err());
        assert!(matches!(
            peer_close(u64::from(u16::MAX), b""),
            Ok(LinkRead::Closed(Some(_)))
        ));
    }

    #[test]
    fn a_long_close_reason_is_cut_on_a_character_boundary() {
        let short = "x".repeat(MAX_CLOSE_REASON_BYTES);
        assert_eq!(clamp_close_reason(&short), short);
        let long = format!("{}€", "x".repeat(MAX_CLOSE_REASON_BYTES - 1));
        let cut = clamp_close_reason(&long);
        assert_eq!(cut.len(), MAX_CLOSE_REASON_BYTES - 1);
        assert!(cut.chars().all(|c| c == 'x'));
    }

    #[test]
    fn helper_urls_are_checked_as_the_endpoint_build_parses_them() {
        for good in ["https://relay.example.net", "http://10.0.0.1:8080/x"] {
            assert!(check_relay_url(good).is_ok(), "{good}");
            assert!(check_lookup_url(good).is_ok(), "{good}");
        }
        // `xn--a` is not valid punycode — refused by the URL parser's IDNA step, though its characters look like a plain DNS label.
        for bad in [
            "https://999.999.999.999",
            "not a url",
            "https://",
            "https://xn--a.example",
        ] {
            assert!(check_relay_url(bad).is_err(), "{bad}");
            assert!(check_lookup_url(bad).is_err(), "{bad}");
        }
    }

    // ── Helpers and the same network (ADR-0464, ADR-0465) ──

    /// An address-lookup service that only records what it is handed.
    #[derive(Debug, Default)]
    struct Recorder {
        published: Mutex<Vec<EndpointData>>,
        resolved: std::sync::atomic::AtomicUsize,
        /// A lookup goes on until it is dropped; otherwise there is none.
        keeps_looking: std::sync::atomic::AtomicBool,
        /// Subscriptions started ([`LanService::events`]).
        subscribes: std::sync::atomic::AtomicUsize,
        /// A subscription never completes, as when the mDNS service's mailbox stays full.
        stall_subscribe: std::sync::atomic::AtomicBool,
        /// Events every subscription has ready at once.
        ready: Mutex<Vec<DiscoveryEvent>>,
    }

    impl Recorder {
        fn published(&self) -> Vec<EndpointData> {
            self.published.lock().unwrap().clone()
        }
    }

    impl AddressLookup for Recorder {
        fn publish(&self, data: &EndpointData) {
            self.published.lock().unwrap().push(data.clone());
        }

        fn resolve(
            &self,
            _id: EndpointId,
        ) -> Option<Pin<Box<dyn Stream<Item = Result<LookupItem, LookupError>> + Send>>> {
            self.resolved
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let looking = self.keeps_looking.load(std::sync::atomic::Ordering::SeqCst);
            looking.then(|| Box::pin(futures_util::stream::pending()) as _)
        }
    }

    /// The stand-in for iroh's mDNS service: records what it is handed; a subscription yields `ready` and then never ends by itself.
    impl LanService for Arc<Recorder> {
        fn events(&self) -> BoxFuture<'_, Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>>> {
            Box::pin(async move {
                self.subscribes
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self
                    .stall_subscribe
                    .load(std::sync::atomic::Ordering::SeqCst)
                {
                    futures_util::future::pending::<()>().await;
                }
                let ready = self.ready.lock().unwrap().clone();
                let events: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>> = Box::pin(
                    futures_util::stream::iter(ready).chain(futures_util::stream::pending()),
                );
                events
            })
        }
    }

    fn named(name: &str) -> (LanNamed, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        (LanNamed::new(Box::new(recorder.clone()), name), recorder)
    }

    fn ip_data(port: u16) -> EndpointData {
        EndpointData::from_iter([TransportAddr::Ip(SocketAddr::from((
            [192, 168, 1, 8],
            port,
        )))])
    }

    fn name_of(data: &EndpointData) -> Option<String> {
        data.user_data().map(|name| name.as_ref().to_string())
    }

    fn some_id() -> EndpointId {
        SecretKey::from_bytes(&[3; 32]).public()
    }

    #[test]
    fn the_lan_name_is_put_into_what_mdns_publishes() {
        let (lan, recorder) = named("office");
        let mut data = ip_data(4433);
        data.set_user_data(Some(UserData::try_from("from iroh".to_string()).unwrap()));
        lan.publish(&data);
        let published = recorder.published();
        assert_eq!(published.len(), 1);
        assert_eq!(name_of(&published[0]).as_deref(), Some("office"));
        assert_eq!(
            published[0].ip_addrs().collect::<Vec<_>>(),
            data.ip_addrs().collect::<Vec<_>>(),
            "the addresses pass through"
        );
    }

    #[test]
    fn a_rename_republishes_the_last_data_with_the_new_name() {
        let (lan, recorder) = named("office");
        lan.publish(&ip_data(1));
        lan.publish(&ip_data(2));
        lan.set_name("home");
        let published = recorder.published();
        assert_eq!(published.len(), 3);
        assert_eq!(name_of(&published[2]).as_deref(), Some("home"));
        assert_eq!(
            published[2].ip_addrs().collect::<Vec<_>>(),
            ip_data(2).ip_addrs().collect::<Vec<_>>(),
            "the last data iroh published, not an older one"
        );
    }

    #[test]
    fn a_rename_before_iroh_publishes_waits_for_that_publish() {
        let (lan, recorder) = named("office");
        lan.set_name("home");
        assert!(recorder.published().is_empty());
        lan.publish(&ip_data(1));
        assert_eq!(name_of(&recorder.published()[0]).as_deref(), Some("home"));
    }

    #[test]
    fn an_empty_name_announces_none_and_a_long_one_is_cut_on_a_character_boundary() {
        assert_eq!(lan_user_data(""), None);
        let long = format!("{}€", "x".repeat(LAN_NAME_MAX_BYTES - 1));
        let cut = lan_user_data(&long).expect("a name");
        assert_eq!(cut.as_ref(), "x".repeat(LAN_NAME_MAX_BYTES - 1));
        let exact = "y".repeat(LAN_NAME_MAX_BYTES);
        assert_eq!(lan_user_data(&exact).expect("a name").as_ref(), exact);
    }

    #[test]
    fn the_lan_wrapper_passes_lookups_through() {
        let (lan, recorder) = named("office");
        assert!(lan.resolve(some_id()).is_none());
        assert_eq!(
            recorder.resolved.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
    }

    #[test]
    fn mdns_events_become_lan_events() {
        let id = some_id();
        let mut data = ip_data(4433);
        data.set_user_data(Some(UserData::try_from("office".to_string()).unwrap()));
        let seen = lan_event(DiscoveryEvent::Discovered {
            endpoint_info: ::iroh::address_lookup::EndpointInfo::from_parts(id, data),
            last_updated: None,
        });
        assert_eq!(
            seen,
            Some(LanEvent::Seen {
                key: *id.as_bytes(),
                name: Some("office".to_string()),
                addrs: vec![SocketAddr::from(([192, 168, 1, 8], 4433))],
            })
        );
        let unnamed = lan_event(DiscoveryEvent::Discovered {
            endpoint_info: ::iroh::address_lookup::EndpointInfo::from_parts(id, ip_data(1)),
            last_updated: None,
        });
        assert!(matches!(unnamed, Some(LanEvent::Seen { name: None, .. })));
        assert_eq!(
            lan_event(DiscoveryEvent::Expired { endpoint_id: id }),
            Some(LanEvent::Gone {
                key: *id.as_bytes()
            })
        );
    }

    #[test]
    fn only_a_changed_direct_address_set_is_a_local_address_change() {
        let id = some_id();
        let relay: RelayUrl = "https://relay.example.net".parse().unwrap();
        let other_relay: RelayUrl = "https://other.example.net".parse().unwrap();
        let a = SocketAddr::from(([192, 168, 1, 8], 1));
        let b = SocketAddr::from(([10, 0, 0, 2], 1));
        let addr = |relay: &RelayUrl, ips: &[SocketAddr]| {
            EndpointAddr::from_parts(
                id,
                std::iter::once(TransportAddr::Relay(relay.clone()))
                    .chain(ips.iter().copied().map(TransportAddr::Ip)),
            )
        };
        let mut seen = DirectSet::default();
        assert_eq!(seen.note(&addr(&relay, &[a])), None, "the baseline");
        assert_eq!(seen.note(&addr(&relay, &[a])), None, "unchanged");
        assert_eq!(
            seen.note(&addr(&other_relay, &[a])),
            None,
            "a home relay change alone"
        );
        assert_eq!(seen.note(&addr(&relay, &[a, b])), Some(vec![b, a]));
        assert_eq!(seen.note(&addr(&relay, &[])), Some(Vec::new()));
    }

    #[test]
    fn a_dial_carries_every_relay_of_the_map_beside_the_direct_addresses() {
        let id = some_id();
        let direct = [SocketAddr::from(([192, 168, 1, 8], 4433))];
        let n0: Vec<RelayUrl> = relay_mode(&Helper::Default).unwrap().relay_map().urls();
        assert!(n0.len() > 1, "n0's map has several relays: {n0:?}");
        let target = dial_target(id, &direct, &n0);
        assert_eq!(target.id, id);
        let mut dialed: Vec<RelayUrl> = target.relay_urls().cloned().collect();
        let mut expected = n0.clone();
        dialed.sort();
        expected.sort();
        assert_eq!(dialed, expected);
        assert_eq!(target.ip_addrs().copied().collect::<Vec<_>>(), direct);

        let off: Vec<RelayUrl> = relay_mode(&Helper::Disabled).unwrap().relay_map().urls();
        assert!(off.is_empty());
        assert_eq!(dial_target(id, &direct, &off).relay_urls().count(), 0);
        let own: Vec<RelayUrl> = relay_mode(&Helper::Url("https://relay.example.net".into()))
            .unwrap()
            .relay_map()
            .urls();
        assert_eq!(
            own,
            vec!["https://relay.example.net".parse::<RelayUrl>().unwrap()]
        );
    }

    fn peer_protocol() -> IrohProtocol {
        IrohProtocol {
            alpn: b"engram/peer/1".to_vec(),
            max_payload: 8,
        }
    }

    fn loopback(seed: u8) -> IrohConfig {
        IrohConfig {
            secret_key: [seed; 32],
            protocols: vec![peer_protocol()],
            listen_port: 0,
            loopback_only: true,
            relay: Helper::Disabled,
            address_lookup: Helper::Disabled,
            lan: None,
        }
    }

    // Loopback binds with every helper off or pointed at a closed loopback port — no contact beyond this machine.
    #[tokio::test]
    async fn lookup_off_builds_no_lookup_service() {
        let endpoint = builder(&loopback(1), RelayMode::Disabled)
            .unwrap()
            .bind()
            .await
            .unwrap();
        assert_eq!(endpoint.address_lookup().unwrap().len(), 0);
        endpoint.close().await;
    }

    #[tokio::test]
    async fn a_lookup_url_builds_its_publisher_and_resolver() {
        let config = IrohConfig {
            address_lookup: Helper::Url("http://127.0.0.1:1/".into()),
            ..loopback(2)
        };
        let endpoint = builder(&config, RelayMode::Disabled)
            .unwrap()
            .bind()
            .await
            .unwrap();
        assert_eq!(endpoint.address_lookup().unwrap().len(), 2);
        endpoint.close().await;
    }

    #[tokio::test]
    async fn the_endpoint_publishes_no_user_data_to_its_lookup_services() {
        let recorder = Arc::new(Recorder::default());
        let endpoint = builder(&loopback(3), RelayMode::Disabled)
            .unwrap()
            .address_lookup(recorder.clone())
            .bind()
            .await
            .unwrap();
        // Real time only as a hang guard: iroh publishes once it knows its addresses.
        tokio::time::timeout(Duration::from_secs(10), async {
            while recorder.published().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("iroh published its addresses");
        let published = recorder.published();
        assert!(
            published.iter().all(|data| data.user_data().is_none()),
            "{published:?}"
        );
        assert!(published
            .iter()
            .any(|data| data.ip_addrs().next().is_some()));
        endpoint.close().await;
    }

    /// [`IrohEndpoint::bind`]'s own path with `recorder` standing in for iroh's mDNS service.
    async fn bind_with_lan(config: IrohConfig, recorder: &Arc<Recorder>) -> IrohEndpoint {
        let accept = IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let recorder = recorder.clone();
        let (endpoint, _listener) = IrohEndpoint::bind_with(
            config,
            accept,
            Arc::new(crate::clock::SystemClock),
            move |_, _| Ok(Box::new(recorder.clone())),
        )
        .await
        .expect("bind");
        endpoint
    }

    fn lan_on(seed: u8, name: &str) -> IrohConfig {
        IrohConfig {
            lan: Some(LanConfig {
                service_name: "engram-test".into(),
                name: name.into(),
                announce: true,
            }),
            ..loopback(seed)
        }
    }

    /// Real time only as a hang guard: iroh publishes once it knows its addresses.
    async fn first_publish(recorder: &Recorder) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while recorder.published().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("iroh published its addresses");
    }

    #[tokio::test]
    async fn through_bind_the_lan_name_reaches_only_the_mdns_service() {
        let recorder = Arc::new(Recorder::default());
        let config = IrohConfig {
            address_lookup: Helper::Url("http://127.0.0.1:1/".into()),
            ..lan_on(5, "office")
        };
        let endpoint = bind_with_lan(config, &recorder).await;
        assert_eq!(
            endpoint.inner.endpoint.address_lookup().unwrap().len(),
            3,
            "the lookup server's publisher and resolver, and the mDNS wrapper"
        );
        first_publish(&recorder).await;
        assert!(recorder
            .published()
            .iter()
            .all(|data| name_of(data).as_deref() == Some("office")));
        // iroh hands one and the same data to every lookup service (`AddressLookupServices::publish`) — what the wrapper got, before it adds the
        // name, is what the lookup server's publisher got.
        let lan = endpoint.lan().clone().expect("lan on");
        let handed = lan.state.lock().unwrap().last.clone().expect("published");
        assert_eq!(handed.user_data(), None);
        assert!(handed.ip_addrs().next().is_some());
        endpoint.close().await;
    }

    #[tokio::test]
    async fn closing_stops_the_lan_announcement_even_while_a_dialer_lives_on() {
        let recorder = Arc::new(Recorder::default());
        let endpoint = bind_with_lan(lan_on(6, "office"), &recorder).await;
        first_publish(&recorder).await;
        let mut events = endpoint.lan_events().await.expect("lan on");
        let dialer = endpoint.dialer(peer_protocol());

        endpoint.close().await;
        assert_eq!(
            Arc::strong_count(&recorder),
            1,
            "neither iroh nor the kept dialer holds the mDNS service"
        );
        let published = recorder.published().len();
        endpoint.set_lan_name("home");
        assert_eq!(
            recorder.published().len(),
            published,
            "no rename after close"
        );
        assert!(endpoint.lan_events().await.is_none());
        let ended = tokio::time::timeout(Duration::from_secs(10), events.next()).await;
        assert_eq!(ended, Ok(None), "the subscription ends with the endpoint");
        drop(dialer);
    }

    #[tokio::test]
    async fn a_close_wins_over_a_lan_subscription_still_waiting() {
        let recorder = Arc::new(Recorder::default());
        recorder
            .stall_subscribe
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let endpoint = bind_with_lan(lan_on(9, "office"), &recorder).await;
        let subscribing = tokio::spawn({
            let endpoint = endpoint.clone();
            async move { endpoint.lan_events().await.is_none() }
        });
        // Real time only as a hang guard.
        tokio::time::timeout(Duration::from_secs(10), async {
            while recorder
                .subscribes
                .load(std::sync::atomic::Ordering::SeqCst)
                == 0
            {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("the subscription started");

        endpoint.close().await;
        let ended = tokio::time::timeout(Duration::from_secs(10), subscribing)
            .await
            .expect("the waiting subscription gave up at the close")
            .unwrap();
        assert!(ended, "no subscription after close");
        assert_eq!(
            Arc::strong_count(&recorder),
            1,
            "nothing holds the mDNS service any more"
        );
    }

    /// [`bind_with_lan`] with iroh's mDNS service as its source has it.
    async fn bind_with_pretend_lan(seed: u8, lan: &PretendLan) -> IrohEndpoint {
        let accept = IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let lan = lan.clone();
        let (endpoint, _listener) = IrohEndpoint::bind_with(
            lan_on(seed, "office"),
            accept,
            Arc::new(crate::clock::SystemClock),
            move |_, _| Ok(Box::new(lan.clone())),
        )
        .await
        .expect("bind");
        endpoint
    }

    /// What is ready now — the stand-in queues at once, so nothing is on its way.
    fn ready_now(events: &mut LanEvents) -> Option<LanEvent> {
        use futures_util::FutureExt as _;
        events.next().now_or_never().flatten()
    }

    fn announced(key: &[u8; 32], name: &str, port: u16) -> LanEvent {
        LanEvent::Seen {
            key: *key,
            name: Some(name.to_string()),
            addrs: vec![SocketAddr::from(([192, 168, 1, 8], port))],
        }
    }

    // T-301
    #[tokio::test]
    async fn an_endpoint_first_heard_while_dialed_is_reported_only_when_asked_for() {
        let lan = PretendLan::default();
        let endpoint = bind_with_pretend_lan(17, &lan).await;
        let mut events = endpoint.lan_events().await.expect("lan on");
        let key = *some_id().as_bytes();
        let at = |port| [SocketAddr::from(([192, 168, 1, 8], port))];
        lan.dialed(&key);
        lan.heard(&key, "laptop", &at(1));
        assert_eq!(ready_now(&mut events), None, "its record goes to the dial");
        lan.resolves_ended(&key);
        lan.heard(&key, "laptop", &at(1));
        assert_eq!(ready_now(&mut events), None, "nor later: it is unchanged");

        events.ask_for(&key);
        assert_eq!(ready_now(&mut events), Some(announced(&key, "laptop", 1)));
        lan.heard(&key, "laptop", &at(2));
        assert_eq!(
            ready_now(&mut events),
            Some(announced(&key, "laptop", 2)),
            "a change while the answer goes on"
        );
        lan.resolves_ended(&key);
        lan.heard(&key, "laptop", &at(3));
        assert_eq!(
            ready_now(&mut events),
            Some(announced(&key, "laptop", 3)),
            "a change after it"
        );
        assert_eq!(
            ready_now(&mut events),
            Some(announced(&key, "laptop", 3)),
            "asked anew: the end of the answer had not been read yet"
        );
        assert_eq!(ready_now(&mut events), None);
        endpoint.close().await;
    }

    /// The answer and the expiry come on two queues: whichever was said last is what holds.
    #[tokio::test]
    async fn an_expiry_while_an_endpoint_is_asked_for_leaves_what_holds_now() {
        let lan = PretendLan::default();
        let endpoint = bind_with_pretend_lan(18, &lan).await;
        let mut events = endpoint.lan_events().await.expect("lan on");
        let key = *some_id().as_bytes();
        let at = |port| [SocketAddr::from(([192, 168, 1, 8], port))];
        let last = |events: &mut LanEvents| std::iter::from_fn(|| ready_now(events)).last();
        events.ask_for(&key);
        assert_eq!(ready_now(&mut events), None, "no record yet");

        lan.heard(&key, "laptop", &at(1));
        lan.expired(&key);
        assert_eq!(last(&mut events), Some(LanEvent::Gone { key }));
        lan.heard(&key, "laptop", &at(2));
        assert_eq!(last(&mut events), Some(announced(&key, "laptop", 2)));
        lan.expired(&key);
        lan.heard(&key, "laptop", &at(3));
        assert_eq!(last(&mut events), Some(announced(&key, "laptop", 3)));
        endpoint.close().await;
    }

    /// A reader that reads nothing for a while finds events and answers at once: in whatever order the service said them, the last one handed out is what
    /// it holds — also when the lookup ended meanwhile.
    // T-301
    #[tokio::test]
    async fn what_waits_unread_about_an_endpoint_asked_for_ends_with_what_holds_now() {
        let lan = PretendLan::default();
        let endpoint = bind_with_pretend_lan(21, &lan).await;
        let mut events = endpoint.lan_events().await.expect("lan on");
        let at = |port| [SocketAddr::from(([192, 168, 1, 8], port))];
        let last = |events: &mut LanEvents| std::iter::from_fn(|| ready_now(events)).last();
        let key = |seed: u8| public_key(&[seed; 32]);

        // An older announcement waits when the endpoint is asked for.
        let laptop = key(0x31);
        lan.heard(&laptop, "laptop", &at(1));
        lan.dialed(&laptop);
        lan.heard(&laptop, "laptop", &at(2));
        events.ask_for(&laptop);
        assert_eq!(last(&mut events), Some(announced(&laptop, "laptop", 2)));

        // Expired, announced again and the lookup's end.
        let laptop = key(0x32);
        lan.heard(&laptop, "laptop", &at(1));
        events.ask_for(&laptop);
        assert_eq!(last(&mut events), Some(announced(&laptop, "laptop", 1)));
        lan.expired(&laptop);
        lan.heard(&laptop, "laptop", &at(2));
        lan.resolves_ended(&laptop);
        assert_eq!(last(&mut events), Some(announced(&laptop, "laptop", 2)));

        // An answer waits, and after the lookup's end an event newer than it.
        let laptop = key(0x33);
        events.ask_for(&laptop);
        assert_eq!(ready_now(&mut events), None);
        lan.heard(&laptop, "laptop", &at(1));
        lan.resolves_ended(&laptop);
        lan.heard(&laptop, "laptop", &at(2));
        assert_eq!(last(&mut events), Some(announced(&laptop, "laptop", 2)));

        // Nothing waits any more: a lookup that ends is not kept.
        for seed in [0x31, 0x32, 0x33] {
            lan.resolves_ended(&key(seed));
        }
        assert_eq!(ready_now(&mut events), None);
        assert!(events.asked.is_empty());
        endpoint.close().await;
    }

    /// The service can say an event and end its answer after the event queue was found empty: that event is still one about an endpoint asked for.
    // T-301
    #[tokio::test]
    async fn an_endpoint_whose_answer_ended_is_asked_for_until_the_events_before_that_are_read() {
        let id = some_id();
        let (say, said) = mpsc::unbounded_channel();
        let mut events: Pin<Box<dyn Stream<Item = DiscoveryEvent> + Send>> =
            Box::pin(received(said));
        let kept = say.clone();
        let answers = futures_util::stream::poll_fn(move |_| {
            let _ = say.send(DiscoveryEvent::Expired { endpoint_id: id });
            Poll::Ready(None)
        });
        let mut asked = vec![Asked {
            id,
            answers: Some(Box::pin(answers)),
        }];
        let next = std::future::poll_fn(|cx| next_of(&mut events, &mut asked, cx)).await;
        assert!(matches!(
            next,
            Some(LanNext::Event(DiscoveryEvent::Expired { .. }))
        ));
        assert_eq!(asked.len(), 1);
        let nothing =
            std::future::poll_fn(|cx| Poll::Ready(next_of(&mut events, &mut asked, cx))).await;
        assert!(nothing.is_pending());
        assert!(asked.is_empty());
        drop(kept);
    }

    #[tokio::test]
    async fn only_a_port_another_socket_holds_is_an_address_in_use() {
        let accept = || IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let bind =
            |config| IrohEndpoint::bind(config, accept(), Arc::new(crate::clock::SystemClock));
        let held = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let taken = IrohConfig {
            listen_port: held.local_addr().unwrap().port(),
            ..loopback(19)
        };
        let refused = bind(taken).await.expect_err("the port is held");
        assert!(refused.address_in_use, "{refused}");
        let bad_server = IrohConfig {
            relay: Helper::Url("not a url".into()),
            ..loopback(20)
        };
        let refused = bind(bad_server).await.expect_err("no relay URL");
        assert!(!refused.address_in_use, "{refused}");
    }

    #[tokio::test]
    async fn an_event_buffered_when_the_endpoint_closes_is_not_handed_out() {
        let recorder = Arc::new(Recorder::default());
        *recorder.ready.lock().unwrap() = vec![DiscoveryEvent::Expired {
            endpoint_id: some_id(),
        }];
        let endpoint = bind_with_lan(lan_on(10, "office"), &recorder).await;
        // Several subscriptions, each with an event ready: an unordered choice between the event and the close would hand one out.
        let mut subscriptions = Vec::new();
        for _ in 0..16 {
            subscriptions.push(endpoint.lan_events().await.expect("lan on"));
        }
        endpoint.close().await;
        for events in &mut subscriptions {
            assert_eq!(events.next().await, None);
            assert_eq!(events.next().await, None, "and stays ended");
        }
    }

    // Counted by the recorder's references: iroh's mDNS service asks the LAN for as long as it lives.
    #[tokio::test]
    async fn an_endpoint_that_does_not_announce_runs_mdns_only_while_a_lookup_does() {
        let recorder = Arc::new(Recorder::default());
        recorder
            .keeps_looking
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut config = lan_on(11, "");
        config.lan.as_mut().expect("lan on").announce = false;
        let endpoint = bind_with_lan(config, &recorder).await;
        // The test's and the maker's.
        let idle = 2;
        assert_eq!(Arc::strong_count(&recorder), idle, "nobody looks yet");

        let lookups = endpoint.inner.endpoint.address_lookup().unwrap().clone();
        let looking = lookups.resolve(some_id());
        assert_eq!(Arc::strong_count(&recorder), idle + 1);
        drop(looking);
        assert_eq!(Arc::strong_count(&recorder), idle);
        assert!(recorder.published().is_empty());
        endpoint.close().await;
    }

    #[tokio::test]
    async fn an_mdns_service_that_cannot_start_is_told_also_when_the_dial_has_another_way() {
        let accept = || IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let clock = || Arc::new(crate::clock::SystemClock);
        let recorder = Arc::new(Recorder::default());
        let broken = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let mut config = lan_on(14, "");
        config.lan.as_mut().expect("lan on").announce = false;
        let (service, fails) = (recorder.clone(), broken.clone());
        let (own, _listener) = IrohEndpoint::bind_with(config, accept(), clock(), move |_, _| {
            if fails.load(std::sync::atomic::Ordering::SeqCst) {
                return Err(LinkError::new("no multicast socket"));
            }
            Ok(Box::new(service.clone()))
        })
        .await
        .expect("the endpoint is up without its mDNS");
        let mut error = own.lan_error();
        assert_eq!(*error.borrow(), None, "nobody looked yet");
        let (peer, _taking) = IrohEndpoint::bind(loopback(15), accept(), clock())
            .await
            .expect("bind");
        let dialer = own.dialer(peer_protocol());

        let direct = [peer.bound_addrs()[0]];
        let link = dialer.dial(&dial_address(&peer.id(), &direct)).await;
        assert!(link.is_ok(), "{:?}", link.err());
        assert!(error.has_changed().unwrap());
        assert_eq!(
            error.borrow_and_update().as_deref(),
            Some("no multicast socket")
        );

        // With no other way the failed dial says it by itself, and the same reason is no change.
        let nobody = dial_address(&public_key(&[16; 32]), &[]);
        let failed = dialer.dial(&nobody).await;
        assert!(
            matches!(&failed, Err(DialFailure::Unreachable(e)) if e.message.contains("no multicast socket")),
            "{:?}",
            failed.err()
        );
        assert!(!error.has_changed().unwrap());

        broken.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(dialer.dial(&nobody).await.is_err());
        assert_eq!(*error.borrow_and_update(), None, "the next one started");
        own.close().await;
        peer.close().await;
    }

    #[tokio::test]
    async fn a_loopback_endpoint_dials_no_address_beyond_this_machine() {
        let accept = || IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let clock = || Arc::new(crate::clock::SystemClock);
        let (peer, _taking) = IrohEndpoint::bind(loopback(12), accept(), clock())
            .await
            .expect("bind");
        let (own, _listener) = IrohEndpoint::bind(loopback(13), accept(), clock())
            .await
            .expect("bind");
        let id = PublicKey::from_bytes(&peer.id()).unwrap();
        // TEST-NET-1: nobody's address.
        let outside: SocketAddr = "192.0.2.7:47120".parse().unwrap();
        let dialer = own.dialer(peer_protocol());

        let refused = dialer.dial(&dial_address(&peer.id(), &[outside])).await;
        assert!(
            matches!(&refused, Err(DialFailure::Unreachable(e)) if e.message.contains("loopback only")),
            "{:?}",
            refused.err()
        );
        assert!(own.inner.endpoint.remote_info(id).await.is_none());

        let direct = [outside, peer.bound_addrs()[0]];
        let link = dialer.dial(&dial_address(&peer.id(), &direct)).await;
        assert!(link.is_ok(), "{:?}", link.err());
        let known = own.inner.endpoint.remote_info(id).await.expect("dialed");
        assert!(known
            .addrs()
            .all(|addr| addr.addr() != &TransportAddr::Ip(outside)));
        own.close().await;
        peer.close().await;
    }

    #[tokio::test]
    async fn the_dialer_hands_iroh_the_relay_map_it_was_built_with() {
        // A relay at a closed loopback port: nothing leaves the machine, and the dial cannot succeed — only what it was handed is looked at.
        let relay = "http://127.0.0.1:1/";
        let config = IrohConfig {
            relay: Helper::Url(relay.into()),
            ..loopback(7)
        };
        let accept = IrohAcceptPolicy {
            accept_if: Arc::new(|_: &[u8; 32], _: &[u8]| Ok(None)),
            handshake_timeout: Duration::from_secs(10),
            stream_accept_timeout: Duration::from_secs(10),
            max_pending: 4,
        };
        let (endpoint, _listener) =
            IrohEndpoint::bind(config, accept, Arc::new(crate::clock::SystemClock))
                .await
                .expect("bind");
        let peer = public_key(&[8; 32]);
        let id = PublicKey::from_bytes(&peer).unwrap();
        let dialer = endpoint.dialer(peer_protocol());
        let target = dial_address(&peer, &[]);
        let dialing = tokio::spawn(async move { dialer.dial(&target).await.is_ok() });
        let expected = TransportAddr::Relay(relay.parse().unwrap());
        let handed = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(info) = endpoint.inner.endpoint.remote_info(id).await {
                    if info.addrs().any(|addr| addr.addr() == &expected) {
                        return;
                    }
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        dialing.abort();
        assert!(handed.is_ok(), "the dial did not carry the relay");
        endpoint.close().await;
    }

    #[test]
    fn the_config_debug_never_shows_the_secret_key() {
        let config = IrohConfig {
            secret_key: [0x5a; 32],
            ..loopback(1)
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("90"), "{shown}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("engram/peer/1"), "{shown}");
    }
}
