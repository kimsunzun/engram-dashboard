//! The ID of a PC or a phone, as the peer link names it — shared with the phone's shell (`engram_dashboard_protocol::peer_id`).

// ADR-0389

pub(super) use engram_dashboard_protocol::peer_id::decode_hex32;
pub(crate) use engram_dashboard_protocol::peer_id::PeerId;
