//! The daemon on this machine — finding its endpoint, checking whose it is, starting it and stopping it, around the shared client (`crate::daemon_client`), which owns the link only.
//! Vocabulary wall: `account` · `endpoint` · `link_stop` are the link's side here — no `tauri` path and no agent crate in them (CI `shell gate 4`).
// ADR-0551 · ADR-0310

// The check of the listener's OS account before a token goes out.
pub mod account;
// The daemon on / off calls the tray and the app's quit share (ADR-0012 seam).
pub mod control;
// Where this machine's daemon is and this account's token for it.
pub mod endpoint;
// The one-shot stop client (ADR-0310).
pub mod link_stop;
// ADR-0551: the daemon on this machine — starting and stopping it, around the client.
pub mod local;
// ADR-0444: the daemon operation in flight (starting · stopping) and the last stop flight's end, for the tray.
pub mod op;
// ADR-0343: the one stop path (single flight · identity-checked kill) — TRD S21 trd-3-2-u5 §3-3.
pub mod shutdown;
// ADR-0442 · ADR-0445: the one start (token · serialization · launch admission · spawned identities).
pub mod start;
