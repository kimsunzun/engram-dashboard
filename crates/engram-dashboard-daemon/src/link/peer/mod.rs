//! The peer link — daemons of one user on different PCs (beside the shell link in `link/`): this PC's identity and the trusted list
//!   ([`id`], [`identity`], [`trusted`], [`mac`], [`os`], [`store`]), the last direct addresses per PC ([`addrs`]), the PeerWire
//!   vocabulary ([`wire`]), the `Hello` handshake ([`handshake`]), the per-PC link book — tie-break, re-arm, duplicate identity
//!   ([`book`]) — the refused-knock list and the network's change-signal limiter ([`gate`]), the PCs nearby on the same network ([`nearby`]) and the running link ([`runtime::PeerLink`]: trust operations, endpoint lifecycle, accept gate, registry), the approvals — pending requests
//!   and the questions the peer state raises, asked through the daemon's `ask_user` seam ([`approvals`]) — and the `peer.*` command table
//!   with its approval gate ([`commands`]). Mail ([`mail`]) and the agent directory ([`directory`]) ride on [`runtime::PeerLink`] in
//!   PeerWire terms only; what they mean to the agents is the daemon's mail host behind [`mail::MailInbox`].
//!
//! The list, the switches, the refused knocks, the endpoint and the commands are the phones' too (`phone.*`, ADR-0552): a phone is a client of the
//!   daemon, not a peer, so its link is only accepted here and served behind `link::client`.
//!
//! ★Link adapter types never come here★ — the key scheme is reached only through transport's raw-bytes `iroh` functions and the endpoint
//!   is built from plain values, so a replaced adapter keeps every stored ID.

// ADR-0388, ADR-0389, ADR-0394, ADR-0552

pub(crate) mod addrs;
pub(crate) mod approvals;
pub(crate) mod book;
pub(crate) mod commands;
pub(crate) mod directory;
pub(crate) mod gate;
pub(crate) mod handshake;
pub(crate) mod id;
pub(crate) mod identity;
pub(crate) mod interfaces;
pub(crate) mod mac;
pub(crate) mod mail;
pub(crate) mod nearby;
pub(crate) mod os;
pub(crate) mod runtime;
pub(crate) mod store;
#[cfg(test)]
pub(crate) mod testing;
pub(crate) mod trusted;
pub(crate) mod wire;
