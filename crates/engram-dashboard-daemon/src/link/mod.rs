//! The daemon's shell link on the transport crate (ADR-0177 · ADR-0310 · TRD S21 trd-3 §6-3 U4).
//!
//! This module is the daemon's edge of the transport: the packet vocabulary ([`wire::DaemonWire`] — raw pass-through),
//! the first-frame auth decision ([`auth`]), the handshake ([`handshake`]) and the accepting side that implements the
//! `conn_port` contract over accepted peers ([`server`]). The connection machine itself (WS upgrade · Origin · Host ·
//! auth deadline · single writer · keepalive · lossless per-peer inbox) is the transport crate's.
//!
//! ★Vocabulary wall★ — the agent vocabulary reaches this module only through the `conn_port` contract
//! (`ConnectionHandlerFactory::handshake_error_frame` · the handler calls); nothing here decodes a command.
//!
//! [`client`] is the phones' side of the same server (its own head · ADR-0552).
//!
//! [`peer`] is the separate daemon ↔ daemon link (its own head) — it shares nothing with the shell link above,
//! but its endpoint is also where the phones' links come in, which it hands to [`client`]'s door.
// ADR-0310, ADR-0389, ADR-0552

mod auth;
pub(crate) mod client;
mod handshake;
// The daemon starts and stops the peer link (`run`), the `peer.*` commands drive its trust operations, and mail and the agent directory
//   ride on it (`messaging_host`).
#[allow(dead_code)]
pub(crate) mod peer;
pub(crate) mod server;
mod wire;
