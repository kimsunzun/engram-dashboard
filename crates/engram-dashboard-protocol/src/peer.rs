//! The peer state the app shows (the PC connection tab and main's approval popup) — the wire copy of the daemon's
//!   `peer.list` answer, carried by [`crate::AgentEvent::PeerStateUpdated`] to connections that subscribed
//!   ([`crate::AgentCommand::PeerSubscribe`]).
//!
//! ★Same field names and words as `peer.list`★ (the daemon's `PeerListOk` in `link/peer/commands.rs`): the app reads one shape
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
    /// The daemon tries again by itself to get out of `state`.
    // ADR-0586
    pub retrying: bool,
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
    /// What `endpoint_error` comes down to, where the daemon knows; absent = only its text.
    // ADR-0586 decision 4
    pub endpoint_reason: Option<PeerStateEndpointReason>,
    pub pcs: Vec<PeerStatePc>,
    pub knocks: Vec<PeerStateKnock>,
    /// The switch "Allow phones to connect" (ADR-0552). Absent from a daemon built before it (read as off).
    #[serde(default)]
    #[ts(as = "Option<bool>", optional)]
    pub phone_access: bool,
    /// The phones that may connect while that switch is on. Absent from a daemon built before them.
    #[serde(default)]
    #[ts(as = "Option<Vec<PeerStatePhone>>", optional)]
    pub phones: Vec<PeerStatePhone>,
    /// Engram PCs on the same network (this PC and the listed PCs left out), most recently heard first — at most 32; empty unless the
    /// peer link runs with Local network on and PCs may link ([`PeerStateNetwork::enabled`]).
    #[serde(default)]
    pub nearby: Vec<PeerStateNearby>,
    pub requests: Vec<PeerStateRequest>,
    /// What a human must do — sentences for an LLM reader; the app shows its own text per state.
    pub actions: Vec<String>,
}

/// Why the endpoint does not run, for the page to word.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateEndpointReason {
    /// bad_server (a stored server address is refused) | port_in_use (another program holds the port of External direct).
    pub reason: String,
    /// Whose address — relay | address_lookup; with `bad_server` only.
    #[ts(optional = nullable)]
    pub field: Option<String>,
    /// With `port_in_use` only.
    #[ts(optional = nullable, type = "number | null")]
    pub port: Option<u16>,
}

/// This PC's network settings: the switch "Connect with other PCs" and the four connection methods, each with the value it keeps
/// while off (ADR-0463).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateNetwork {
    /// Connect with other PCs — no PC links while off. Phones have a switch of their own ([`PeerState::phone_access`]).
    #[serde(default)]
    pub enabled: bool,
    /// Local network.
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
    /// daemon's broadcast leaves them empty (`peer.list --agents false`): the app gets them in [`PeerAgents`].
    #[serde(default)]
    pub agents: Vec<PeerStateAgent>,
    /// When it was last linked: the end of the last link, or its start while it runs and after a daemon that died with it (milliseconds since the
    /// Unix epoch, kept across restarts); absent = never, or its link was just cut and is still closing.
    // ADR-0600 decision 3
    #[serde(default)]
    #[ts(type = "number | null")]
    pub last_connected_ms: Option<i64>,
    /// How its live link runs now: direct | relay. Absent while it is not linked or the way is not known yet, and from a daemon built
    /// before it.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub route: Option<String>,
    /// The other PC's `ip:port` a direct link runs on — with `route` direct only.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub address_in_use: Option<String>,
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

/// The agents of the listed PCs, for the app's agent tree ([`crate::AgentEvent::PeerAgentsUpdated`]). Which PCs are listed, their names and
/// link states are [`PeerState::pcs`]'s to say: this message can be behind it.
// ADR-0550
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerAgents {
    pub pcs: Vec<PeerAgentsPc>,
}

/// One listed PC's agents. It stays while the PC is not connected, with the last list this daemon run got from it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerAgentsPc {
    /// The PC — [`PeerStatePc::id`].
    pub id: String,
    /// Sorted by name, cut at the daemon's bound; empty also when nothing came from it since the daemon started.
    pub agents: Vec<PeerStateAgent>,
    /// How many of its agents the cut left out.
    pub omitted: u32,
}

/// One listed phone. It can do everything the PC app does except what stays with the person at the PC (ADR-0553).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStatePhone {
    /// The phone's ID — its public key, as a PC's.
    pub id: String,
    /// Chosen by the person at the PC — render as text only.
    pub name: String,
    pub connected: bool,
    /// When it was last linked, as [`PeerStatePc::last_connected_ms`].
    #[serde(default)]
    #[ts(type = "number | null")]
    pub last_connected_ms: Option<i64>,
}

/// A PC or a phone refused at the accept gate this run (not on its list).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateKnock {
    /// What asked: pc | phone. Absent from a daemon built before phones (read as pc).
    #[serde(default = "knock_of_a_pc")]
    #[ts(as = "Option<String>", optional)]
    pub kind: String,
    pub id: String,
    /// The name that PC announces on the same network, when it does — unauthenticated, render as text only beside the ID. Never for a phone: its
    /// name is what the person at the PC gives it.
    #[serde(default)]
    pub name: Option<String>,
    #[ts(type = "number")]
    pub count: u64,
    #[ts(type = "number")]
    pub last_at_ms: i64,
}

fn knock_of_a_pc() -> String {
    "pc".to_string()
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

/// One line of what a request changes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateChange {
    /// Empty where the title already says what changes.
    pub label: String,
    /// Absent = nothing to compare with; only what it will be.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub from: Option<String>,
    pub to: String,
}

/// One line behind "Details" of a request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateDetail {
    pub label: String,
    pub value: String,
}

/// One request waiting for a human's answer — an agent's trust change or a question the peer state raised.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct PeerStateRequest {
    /// The id `peer.approve` / `peer.deny` take.
    pub request: String,
    /// add | setNetwork | enable | regenerateKey | rename | acceptList | adopt.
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
    /// This request is the one the daemon shows as the in-app popup now — at most one row; the daemon paces it (the agents' requests that wait
    /// when one comes up follow each other, then none for a minute — ADR-0586 decision 7). Absent from a daemon built before it (read as false).
    #[serde(default)]
    pub popup: bool,
    /// The same question in fields, in the words of `heading` and `lines` (ADR-0549): who wants to do what. Absent from a daemon built
    /// before the fields — then `heading` and `lines` are shown.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub title_text: Option<String>,
    /// What changes.
    #[serde(default)]
    #[ts(as = "Option<Vec<PeerStateChange>>", optional)]
    pub changes: Vec<PeerStateChange>,
    /// What follows from the yes.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub consequence: Option<String>,
    /// Always shown, not behind Details.
    #[serde(default)]
    #[ts(as = "Option<Vec<String>>", optional)]
    pub notes: Vec<String>,
    /// Behind Details: IDs and the request number. ★Nothing the answer rests on is only here★.
    #[serde(default)]
    #[ts(as = "Option<Vec<PeerStateDetail>>", optional)]
    pub details: Vec<PeerStateDetail>,
    /// The full ID of the PC the person has to compare — always shown, whole.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub compare_id: Option<String>,
    /// The user put the question off: later (it is asked again after about 10 minutes) | run (not again until the daemon restarts). Until then it is
    /// never the popup and is not counted as waiting, but it can be answered. Absent = not put off.
    // ADR-0586 decision 3
    #[ts(optional = nullable)]
    pub put_off: Option<String>,
    /// An agent's request that is not asked now: the state blocks it, and it comes forward once that ends. A yes to it is refused meanwhile, a no
    /// works.
    // ADR-0586 decision 6
    pub waits_for_ready: bool,
    /// The number of this asking — given back with the answer (`presentation` of `peer.approve` / `peer.deny`), it answers this asking or
    /// is refused (reason `question_changed`). A new one is drawn when the question is put off and when it is asked again. Absent from a
    /// daemon built before it — then it must not be sent either.
    #[serde(default)]
    #[ts(optional, type = "number | null")]
    pub presentation: Option<u64>,
    /// A yes can be given now. False = the daemon would refuse it, and `notes` say why; the other answers stand. Absent from a daemon built
    /// before it (read as true).
    #[serde(default = "takes_yes")]
    #[ts(as = "Option<bool>", optional)]
    pub takes_yes: bool,
}

fn takes_yes() -> bool {
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> PeerState {
        PeerState {
            state: "ready".into(),
            retrying: false,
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
            endpoint_reason: Some(PeerStateEndpointReason {
                reason: "port_in_use".into(),
                field: None,
                port: Some(47120),
            }),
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
                route: Some("direct".into()),
                address_in_use: Some("192.168.0.3:47120".into()),
            }],
            knocks: vec![
                PeerStateKnock {
                    kind: "phone".into(),
                    id: "pqr".into(),
                    name: None,
                    count: 1,
                    last_at_ms: 1_700_000_000_000,
                },
                PeerStateKnock {
                    kind: "pc".into(),
                    id: "ghi".into(),
                    name: Some("laptop".into()),
                    count: 2,
                    last_at_ms: 1_700_000_000_000,
                },
            ],
            phone_access: true,
            phones: vec![PeerStatePhone {
                id: "mno".into(),
                name: "pixel".into(),
                connected: true,
                last_connected_ms: Some(1_700_000_000_000),
            }],
            nearby: vec![PeerStateNearby {
                id: "jkl".into(),
                name: None,
                addresses: vec!["192.168.0.9:5000".into()],
                last_seen_ms: 1_700_000_000_000,
            }],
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
                title_text: Some("Agent \u{201C}worker\u{201D} wants to add a PC".into()),
                changes: vec![
                    PeerStateChange {
                        label: "PC name".into(),
                        from: None,
                        to: "\"office\"".into(),
                    },
                    PeerStateChange {
                        label: "Local network".into(),
                        from: Some("off".into()),
                        to: "on".into(),
                    },
                ],
                consequence: Some("c".into()),
                notes: vec!["n".into()],
                details: vec![PeerStateDetail {
                    label: "Request".into(),
                    value: "0123456789ab".into(),
                }],
                compare_id: Some("abcd efgh".into()),
                put_off: Some("later".into()),
                waits_for_ready: false,
                presentation: Some(3),
                takes_yes: true,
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
                "retrying": false,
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
                "endpoint_reason": { "reason": "port_in_use", "field": null, "port": 47120 },
                "pcs": [{
                    "id": "def",
                    "name": "office",
                    "address": null,
                    "online": "online",
                    "warning": null,
                    "directory": "connected",
                    "agents": [{ "name": "worker", "id": "a1", "state": "live" }],
                    "last_connected_ms": 1_700_000_000_000_i64,
                    "route": "direct",
                    "address_in_use": "192.168.0.3:47120"
                }],
                "knocks": [{
                    "kind": "phone",
                    "id": "pqr",
                    "name": null,
                    "count": 1,
                    "last_at_ms": 1_700_000_000_000_i64
                }, {
                    "kind": "pc",
                    "id": "ghi",
                    "name": "laptop",
                    "count": 2,
                    "last_at_ms": 1_700_000_000_000_i64
                }],
                "phone_access": true,
                "phones": [{
                    "id": "mno",
                    "name": "pixel",
                    "connected": true,
                    "last_connected_ms": 1_700_000_000_000_i64
                }],
                "nearby": [{
                    "id": "jkl",
                    "name": null,
                    "addresses": ["192.168.0.9:5000"],
                    "last_seen_ms": 1_700_000_000_000_i64
                }],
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
                    "popup": true,
                    "title_text": "Agent \u{201C}worker\u{201D} wants to add a PC",
                    "changes": [
                        { "label": "PC name", "from": null, "to": "\"office\"" },
                        { "label": "Local network", "from": "off", "to": "on" }
                    ],
                    "consequence": "c",
                    "notes": ["n"],
                    "details": [{ "label": "Request", "value": "0123456789ab" }],
                    "compare_id": "abcd efgh",
                    "put_off": "later",
                    "waits_for_ready": false,
                    "presentation": 3,
                    "takes_yes": true
                }],
                "actions": []
            })
        );
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert_eq!(back, sample());
    }

    /// ADR-0506 (TRD D6, why v11 stands): a daemon built while the accept-new window existed still sends `accept_new` — an unknown
    ///   field, dropped, so the state reads.
    #[test]
    fn a_state_with_the_removed_accept_window_still_reads() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json.as_object_mut().unwrap().insert(
            "accept_new".to_string(),
            serde_json::json!({ "open": true, "closes_in_s": 299 }),
        );
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert_eq!(back, sample());
    }

    /// ADR-0468: a daemon built before the in-app popup sends no `popup` — no row is the popup.
    #[test]
    fn a_request_without_the_popup_flag_reads_not_shown() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json["requests"][0].as_object_mut().unwrap().remove("popup");
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert!(!back.requests[0].popup);
    }

    /// ADR-0552: a daemon built before phones sends neither the switch, the list nor the kind of a knock — access off, no phone, a PC.
    #[test]
    fn a_state_from_before_phones_still_reads() {
        let mut json = serde_json::to_value(sample()).unwrap();
        for field in ["phone_access", "phones"] {
            json.as_object_mut().unwrap().remove(field).expect(field);
        }
        json["knocks"][0].as_object_mut().unwrap().remove("kind");
        let back: PeerState = serde_json::from_value(json).unwrap();
        assert!(!back.phone_access && back.phones.is_empty());
        assert_eq!(back.knocks[0].kind, "pc");
    }

    /// ADR-0549: a daemon built before the question fields, the put-off mark and the route still reads — no field, not put off, no route.
    #[test]
    fn a_state_from_before_the_question_fields_still_reads() {
        let mut json = serde_json::to_value(sample()).unwrap();
        let request = json["requests"][0].as_object_mut().unwrap();
        for field in [
            "title_text",
            "changes",
            "consequence",
            "notes",
            "details",
            "compare_id",
            "put_off",
            "presentation",
            "takes_yes",
        ] {
            request.remove(field).expect(field);
        }
        let pc = json["pcs"][0].as_object_mut().unwrap();
        for field in ["route", "address_in_use"] {
            pc.remove(field).expect(field);
        }
        let back: PeerState = serde_json::from_value(json).unwrap();
        let request = &back.requests[0];
        assert_eq!(request.title_text, None);
        assert!(request.changes.is_empty() && request.notes.is_empty());
        assert!(request.details.is_empty() && request.put_off.is_none());
        assert_eq!(request.presentation, None);
        assert!(
            request.takes_yes,
            "an older daemon refuses no yes in advance"
        );
        assert_eq!((&request.consequence, &request.compare_id), (&None, &None));
        assert_eq!(
            (&back.pcs[0].route, &back.pcs[0].address_in_use),
            (&None, &None)
        );
    }
}
