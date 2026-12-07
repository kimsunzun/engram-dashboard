//! The peer state the app shows (the PC connection tab, the PC list slot and main's approval popup) — the wire copy of the daemon's
//!   `peer.list` answer, carried by [`crate::AgentEvent::PeerStateUpdated`] to connections that subscribed
//!   ([`crate::AgentCommand::PeerSubscribe`]).
//!
//! ★Same field names and words as `peer.list`★ (the daemon's `PeerListOk` in `link/peer/commands.rs`): the slot reads one shape
//!   whether it came from this broadcast (or the shell's copy of the last one) or from its own `peer.list` call, and a daemon test holds the two serializations equal.
//! ★The word fields are not raised to enums★ (the `QueuedInputRow` rule): when the daemon grows a word, an old app shows that one
//!   row with an unknown word instead of failing to read the whole state.
//! Daemon ↔ daemon vocabulary is not here (it lives in the daemon — ADR-0310 D2) — only what the app shows.

// ADR-0394
use ts_rs::TS;

/// The whole peer area — `peer.list` without a filter.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerState {
    /// ready | not_started | no_identity | key_unreadable | key_transient | adopt_or_fresh | identity_in_use | list_refused |
    /// list_changed_outside | list_corrupt | unavailable.
    pub state: String,
    pub reason: Option<String>,
    /// This PC's ID (its full text — the app groups it for reading).
    pub id: Option<String>,
    /// This PC's direct `ip:port` addresses another PC can type in.
    pub addresses: Vec<String>,
    pub network: Option<PeerStateNetwork>,
    /// This PC's name on the same network — the network setting `lan_name`, else the computer name, else `PC-` + the ID end; absent
    /// while the network settings are not known, or while there is neither an ID nor a readable computer name. At most 63 bytes.
    #[serde(default)]
    pub name: Option<String>,
    /// off | up | error.
    pub endpoint: String,
    pub endpoint_error: Option<String>,
    pub pcs: Vec<PeerStatePc>,
    pub knocks: Vec<PeerStateKnock>,
    /// Engram PCs on the same network (this PC and the listed PCs left out), most recently heard first — at most 32; empty unless the
    /// peer link runs with Same network on.
    #[serde(default)]
    pub nearby: Vec<PeerStateNearby>,
    /// The accept-new window (ADR-0466) — closed in a state from a daemon built before it.
    #[serde(default)]
    pub accept_new: PeerStateAcceptNew,
    pub requests: Vec<PeerStateRequest>,
    /// What a human must do — sentences for an LLM reader; the app shows its own text per state.
    pub actions: Vec<String>,
}

/// This PC's network settings: the switch "Connect with other PCs" and the four connection methods, each with the value it keeps
/// while off (ADR-0463).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateNetwork {
    /// Connect with other PCs — nothing runs while off.
    #[serde(default)]
    pub enabled: bool,
    /// Same network.
    #[serde(default)]
    pub lan: bool,
    #[serde(default)]
    pub relay_on: bool,
    /// default | a URL — kept while `relay_on` is off.
    pub relay: String,
    /// External direct connection.
    #[serde(default)]
    pub direct: bool,
    /// The fixed listen port; absent = the build's default (`listen_port` says which).
    #[ts(type = "number | null")]
    pub port: Option<u16>,
    /// The port External direct listens on (`port` or the build's default) — while `direct` is off the peer link binds a port the OS
    /// picks.
    #[ts(type = "number")]
    pub listen_port: u16,
    #[serde(default)]
    pub lookup_on: bool,
    /// default | a URL — kept while `lookup_on` is off.
    pub address_lookup: String,
    /// This PC's name on the same network as set; absent = the computer name, also when a stored one breaks the name rules (the
    /// effective name is [`PeerState::name`]).
    #[serde(default)]
    pub lan_name: Option<String>,
}

/// One trusted PC.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStatePc {
    pub id: String,
    /// Chosen by a human or an agent's approved request — render as text only.
    pub name: String,
    pub address: Option<String>,
    /// online | offline | refused | version_mismatch | duplicate_identity | endpoint_error.
    pub online: String,
    pub warning: Option<String>,
    /// Its agent list here: connected | disconnected | unknown (ADR-0391). Absent from a daemon built before it (read as empty).
    #[serde(default)]
    pub directory: String,
    /// Its agents, sorted by name — names and ids are that PC's, render as text only. Absent from a daemon built before them. The
    /// daemon's broadcast leaves them empty (`peer.list --agents false`) until the app shows them.
    #[serde(default)]
    pub agents: Vec<PeerStateAgent>,
    /// The last time a link with it came up (milliseconds since the Unix epoch, kept across restarts); absent = never.
    #[serde(default)]
    #[ts(type = "number | null")]
    pub last_connected_ms: Option<i64>,
}

/// An agent on a trusted PC, as that PC's directory lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateAgent {
    pub name: String,
    pub id: String,
    /// live | sleeping.
    pub state: String,
}

/// A PC refused at the accept gate this run (not on the trusted list).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateKnock {
    pub id: String,
    /// The name that ID announces on the same network, when it does — unauthenticated, render as text only beside the ID.
    #[serde(default)]
    pub name: Option<String>,
    #[ts(type = "number")]
    pub count: u64,
    #[ts(type = "number")]
    pub last_at_ms: i64,
}

/// An Engram PC on the same network, as its mDNS announcement says — ★unauthenticated★: any host on the LAN can announce any ID and
/// name. Render as text only, the ID beside the name.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateNearby {
    pub id: String,
    /// The name it announces (daemon-made visible, at most 63 bytes); absent = none.
    pub name: Option<String>,
    /// Its LAN `ip:port` addresses (at most 8).
    pub addresses: Vec<String>,
    #[ts(type = "number")]
    pub last_seen_ms: i64,
}

/// The window in which a PC not on the trusted list that tries to connect becomes an incoming request (kind `incoming`) the user adds
/// or ignores; outside it such PCs are only recorded under `knocks`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateAcceptNew {
    pub open: bool,
    /// Seconds until it closes, as of this state; absent while closed.
    #[ts(type = "number | null")]
    pub closes_in_s: Option<u64>,
}

/// One request waiting for a human's answer — an agent's trust change or a question the peer state raised.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateRequest {
    /// The id `peer.approve` / `peer.deny` take.
    pub request: String,
    /// add | setNetwork | enable | regenerateKey | rename | acceptList | adopt | acceptNew | incoming (a PC that tried to connect while
    /// the accept-new window was open — no `agent_id`; approving adds it).
    pub kind: String,
    /// One line saying what is asked (outside strings quoted by the daemon) — render as text only.
    pub summary: String,
    /// The requesting agent — absent for a question the peer state raised.
    pub agent_id: Option<String>,
    /// Agent-supplied — render as text only.
    pub agent_name: Option<String>,
    /// The PC whose mail most recently reached that agent (a hint, not a boundary).
    pub origin: Option<String>,
    #[ts(type = "number")]
    pub asked_at_ms: i64,
    #[ts(type = "number | null")]
    pub expires_in_s: Option<u64>,
    /// The question as the daemon's approval dialog shows it, in the UI language the shell told the daemon: title, heading and
    /// the body's lines (an empty line separates paragraphs). Daemon-written; outside strings in it are already quoted and made
    /// visible — render as text only. Absent from a daemon built before them (read as empty).
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub lines: Vec<String>,
    /// This request is the one the daemon shows as the in-app popup now — at most one row; the daemon paces it (one new showing per
    /// kind per minute, shared with its OS dialog). Absent from a daemon built before it (read as false).
    #[serde(default)]
    pub popup: bool,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> PeerState {
        PeerState {
            state: "ready".into(),
            reason: None,
            id: Some("abc".into()),
            addresses: vec!["192.168.0.2:47120".into()],
            network: Some(PeerStateNetwork {
                enabled: true,
                lan: true,
                relay_on: false,
                relay: "default".into(),
                direct: true,
                port: None,
                listen_port: 47120,
                lookup_on: false,
                address_lookup: "https://dns.example".into(),
                lan_name: None,
            }),
            name: Some("DESKTOP-1".into()),
            endpoint: "up".into(),
            endpoint_error: None,
            pcs: vec![PeerStatePc {
                id: "def".into(),
                name: "office".into(),
                address: None,
                online: "online".into(),
                warning: None,
                directory: "connected".into(),
                agents: vec![PeerStateAgent {
                    name: "worker".into(),
                    id: "a1".into(),
                    state: "live".into(),
                }],
                last_connected_ms: Some(1_700_000_000_000),
            }],
            knocks: vec![PeerStateKnock {
                id: "ghi".into(),
                name: Some("laptop".into()),
                count: 2,
                last_at_ms: 1_700_000_000_000,
            }],
            nearby: vec![PeerStateNearby {
                id: "jkl".into(),
                name: None,
                addresses: vec!["192.168.0.9:5000".into()],
                last_seen_ms: 1_700_000_000_000,
            }],
            accept_new: PeerStateAcceptNew {
                open: true,
                closes_in_s: Some(299),
            },
            requests: vec![PeerStateRequest {
                request: "0123456789ab".into(),
                kind: "add".into(),
                summary: "add PC \"office\"".into(),
                agent_id: Some("a1".into()),
                agent_name: Some("worker".into()),
                origin: None,
                asked_at_ms: 1_700_000_000_000,
                expires_in_s: Some(86_000),
                title: "Engram".into(),
                heading: "Allow agent \u{201C}worker\u{201D} to add PC \u{201C}office\u{201D}?"
                    .into(),
                lines: vec![
                    "ID: abcd".into(),
                    String::new(),
                    "Request 0123456789ab.".into(),
                ],
                popup: true,
            }],
            actions: vec![],
        }
    }

    #[test]
    fn peer_state_json_golden_and_roundtrip() {
        let json = serde_json::to_value(sample()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "state": "ready",
                "reason": null,
                "id": "abc",
                "addresses": ["192.168.0.2:47120"],
                "network": {
                    "enabled": true,
                    "lan": true,
                    "relay_on": false,
                    "relay": "default",
                    "direct": true,
                    "port": null,
                    "listen_port": 47120,
                    "lookup_on": false,
                    "address_lookup": "https://dns.example",
                    "lan_name": null
                },
                "name": "DESKTOP-1",
                "endpoint": "up",
                "endpoint_error": null,
                "pcs": [{
                    "id": "def",
                    "name": "office",
                    "address": null,
                    "online": "online",
                    "warning": null,
                    "directory": "connected",
                    "agents": [{ "name": "worker", "id": "a1", "state": "live" }],
                    "last_connected_ms": 1_700_000_000_000_i64
                }],
                "knocks": [{ "id": "ghi", "name": "laptop", "count": 2, "last_at_ms": 1_700_000_000_000_i64 }],
                "nearby": [{
                    "id": "jkl",
                    "name": null,
                    "addresses": ["192.168.0.9:5000"],
                    "last_seen_ms": 1_700_000_000_000_i64
                }],
                "accept_new": { "open": true, "closes_in_s": 299 },
                "requests": [{
                    "request": "0123456789ab",
                    "kind": "add",
                    "summary": "add PC \"office\"",
                    "agent_id": "a1",
                    "agent_name": "worker",
                    "origin": null,
                    "asked_at_ms": 1_700_000_000_000_i64,
                    "expires_in_s": 86000,
                    "title": "Engram",
                    "heading": "Allow agent \u{201C}worker\u{201D} to add PC \u{201C}office\u{201D}?",
                    "lines": ["ID: abcd", "", "Request 0123456789ab."],
                    "popup": true
                }],
                "actions": []
            })
        );
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert_eq!(back, sample());
    }

    /// ADR-0466: a daemon built before the accept-new window sends no `accept_new` — read as closed.
    #[test]
    fn a_state_without_the_accept_window_reads_it_closed() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json.as_object_mut().unwrap().remove("accept_new");
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert_eq!(back.accept_new, PeerStateAcceptNew::default());
        assert!(!back.accept_new.open);
    }

    /// ADR-0468: a daemon built before the in-app popup sends no `popup` — no row is the popup.
    #[test]
    fn a_request_without_the_popup_flag_reads_not_shown() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json["requests"][0].as_object_mut().unwrap().remove("popup");
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert!(!back.requests[0].popup);
    }
}
