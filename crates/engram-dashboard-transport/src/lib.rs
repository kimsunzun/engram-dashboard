//! # engram-dashboard-transport — reusable transport lib (ADR-0177)
//!
//! ★Owns★: frame boundaries · request/response correlation · stream bookkeeping (generation · sequence · resume · duplicate removal ·
//! hole finding and re-request) · connection setup and the **opaque handshake** · keepalive · write deadline · backoff + jitter reconnect ·
//! a registry of N peers with one supervisor per peer · backpressure · structured connection events (ADR-0182).
//! ★Does not know the consumer's packet vocabulary★ — hidden behind the associated types of [`Wire`]. The envelope, pairing-number
//! generation, address parsing and version negotiation are outside this crate (ADR-0177 decisions 4 · 5). Types are generic (`Wire`),
//! resources are `dyn` (dialer · listener · link · clock); the pure layer (`pending` · `stream` · `machine`) is split from the driving
//! layer by file, and gate ③ is that wall.
//!
//! ## Receiver-side invariants
//!
//! A slow receiver is never discarded on; this crate stops reading that peer (backpressure).
//!
//! - **(1)** ★Do not await [`Peer::request`] on the task that drains the [`Inbox`]★ — backpressure blocks the reply too, so it hangs until
//!   [`Policy::request_timeout`] (or the request's own `reply_deadline`). The same goes for [`Peer::close_after_flush`] ·
//!   [`Registry::close_all`]: a supervisor in cleanup stays until it has loaded everything it holds.
//! - **(5)** ★Drain the inbox to the end★ — the end is the `None` after [`TransportEvent::Closed`]; an undrained inbox stops reading that
//!   peer, including its close. Dropping the inbox or calling [`Inbox::close`] folds the supervisor at once and discards accepted outgoing
//!   work, so a receiver that wants to send and leave drains to `Closed` · `None` first (details: [`Inbox`]).
//!
//! ## Isolation gates — canonical commands and expected values; `ci.yml` `transport gate 1`–`4e` run them and hold their reasons
//!
//! **① Cap on direct workspace dependencies**:
//! `cargo tree -p engram-dashboard-transport --depth 1 --prefix none -e normal,dev,build --target all`
//! `--all-features | rg "^engram-dashboard" | sort -u` → **exactly 1 line = itself**. ★Two holes★ (members are identified by the
//! `engram-dashboard` **name prefix** — ADR-0151): a member without the prefix passes; and if this crate drops the prefix, other crates'
//! cap gates and the messaging name regex can no longer see edges to it.
//!
//! **② Tauri import 0** (ADR-0003): `rg "^\s*use tauri" crates/engram-dashboard-transport/src/` → **0 lines**.
//!
//! **③ Pure-layer isolation** (`pending.rs` · `stream.rs` · `machine.rs`):
//! `rg "^(?:[^/]|/[^/])*?\b(tokio|futures_util|futures|engram_dashboard_[a-z_]+|std\s*::\s*net)\s*::"`
//! `crates/engram-dashboard-transport/src/pending.rs crates/engram-dashboard-transport/src/stream.rs`
//! `crates/engram-dashboard-transport/src/machine.rs` → **0 lines**. ★No compiler backstop★ — this regex is the only wall. Known limit:
//! aliases (`use tokio as rt;`), final-segment imports (`use std::net;`) and multi-item groups are not seen (`docs/tracking.md` T-156).
//!
//! **④ Each of the four feature combinations compiles**, decided by **success**, not line count:
//! `cargo test -p engram-dashboard-transport` · `cargo test -p engram-dashboard-transport --all-features` ·
//! `cargo check -p engram-dashboard-transport --features ws` · `cargo check -p engram-dashboard-transport --features iroh`.
//! The two `check` lines measure that each adapter compiles **without the test-only harness** and without the other adapter; do not read
//! them as "0 tests".
//!
//! **⑤ The five real-socket suites are not empty** (`tests/`):
//! `cargo test -p engram-dashboard-transport --all-features --test <ws_dial|ws_reject|ws_write_deadline|ws_accept|iroh_link>`
//! `-- --list` → each has **at least 1 line ending in `: test`**. The suite-name list has three copies (this line · `transport gate 4c` in
//! `ci.yml` · `.claude/skill-bindings/qa-verify.md`) — change all three together.
//!
//! Consumer side: turn `test-support` on only in `[dev-dependencies]` (`ci.yml` `shell gate 5` holds the shell's release graph at 0).
//!
//! ## Known limits (do not read as guarantees — mechanics live at the named item)
//!
//! - ★**Late-reply misdelivery cannot be made impossible — and we do not try; do not "fix" it**★ ([`Pending`]). Overlapping live numbers
//!   fail both sides ([`RequestError::Superseded`]).
//! - A close code reaches the peer in few places ([`CloseCode`]); [`LinkRead::Closed`] is the only channel carrying it, and
//!   [`TransportEvent::Disconnected`] carries only [`DisconnectCause`].
//! - No `tracing` from this crate's own code — the event stream ([`TransportEvent`]) is that place; with no event reader no trace is left.
//! - Jitter is deterministic under a manual clock; its variance is observable only on a real socket.
//! - `oldest_valid` of [`TransportEvent::StreamTruncated`] is observed, not told by the peer; using the peer's value needs one more `Wire`
//!   field — ★a breaking contract change; needs the user's approval★.
//! - While a resume window holds, delivery is delayed up to [`Policy::resume_timeout`] + backpressure time; a hole beyond the window cap
//!   truncates at once (`budget.rs`). A window deadline passing during a write can close it before a replay already in the read-ahead
//!   queue (`peer.rs` `next_turn`).
//! - The stream ledger is cut at [`Policy::max_streams`]; a forgotten stream that reappears starts from scratch.
//! - The reconnect budget has two axes — "cannot connect" and "connects but does not last" ([`Policy::live_dwell`]); both use
//!   [`ReconnectPolicy::max_attempts`].
//! - Each handle has its own upward line; full = stop reading that peer, no discard, no disconnect ([`Policy::inbound_queue`],
//!   ADR-0180 decision 8). The one-message byte cap is the adapter's job.
//! - [`Peer::close`] has no completion signal — to wait, use the future [`Peer::close_after_flush`] returns.
//! - After the app closes by itself, the handle-side loss count drops out of the report (decided not to fix);
//!   [`TransportEvent::Dropped`] there carries only the supervisor-counted share.
//! - The harness settle family ([`testing::settle`] · [`testing::settle_until`]) is current_thread-only.
//! - The only receiving-side permit is the upgrade permit — [`Registry::attach`] holds it until the operating phase, so it also covers the
//!   auth wait.
//! - An accepted peer's label is assumed not reused: it restarts at generation 1 on re-attach (the daemon labels `accepted-<n>`).
//! - Two adapters, both opt-in: `ws` (the loopback shell link) and `iroh` (the daemon-to-daemon QUIC link, ADR-0388); their limits are in
//!   the `src/ws.rs` and `src/iroh.rs` headers.

// ADR-0177
// ADR-0180
// ADR-0181
// ADR-0182
// ADR-0183
// ADR-0310
// ADR-0388
mod budget;
pub mod clock;
pub mod event;
pub mod frame;
pub mod link;
pub mod machine;
mod mask;
pub mod peer;
pub mod pending;
pub mod policy;
pub mod registry;
pub mod stream;
pub mod wire;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(feature = "ws")]
pub mod ws;

#[cfg(feature = "iroh")]
pub mod iroh;

pub use clock::{with_deadline, Clock, Elapsed, SystemClock};
pub use event::{Arrival, Direction, Incoming, PeerId, TransportEvent};
pub use frame::{Close, CloseCode, Frame};
pub use link::{
    Accepted, Address, ConnPermit, DialFailure, Dialer, Handshake, HandshakeStep, LinkError,
    LinkInfo, LinkRead, LinkRx, LinkTx, Listener, PermitPool, RejectKind, SocketEnds,
};
pub use machine::{
    Action, ConnectFailure, DisconnectCause, GaveUpReason, Generation, Input, Machine,
    MachineEvent, PeerState,
};
pub use mask::mask_reason;
pub use peer::{Peer, SendError};
pub use pending::{Insert, Pending, RequestError};
pub use policy::{DecodeFailurePolicy, Policy, QueueFullPolicy, ReconnectPolicy};
pub use registry::{Inbox, Registry};
pub use stream::{StreamMark, Streams, Verdict};
pub use wire::{DecodeClass, Wire};
