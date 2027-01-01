//! The `peer.*` and `phone.*` commands — the daemon's own command table, declared beside its producer and joined into the daemon table behind
//!   `control::commands::call_daemon_command` (the only entrance: argument check, then [`PeerCommands::call`] — this module's approval gate,
//!   then the handler). The table is private: no other path reaches a handler.
//!
//! Who may call what (ADR-0394 decision 1), decided from the typed caller — never an argument, never the entrance label — by one rule per
//!   name ([`agent_policy`]; a name without a rule is refused for agents):
//! - open to agents: `peer.list`, `peer.remove` (it narrows trust), `peer.edit` of an address, `peer.redial` (no trust change),
//!   `peer.ignore` (it narrows — ADR-0506 decision 5; each call logs its caller);
//! - gated: `peer.add`, `peer.setNetwork`, `peer.regenerateKey`, `peer.edit` with a new name — an agent's call records a pending request
//!   and is answered at once ("requested"); a human's call applies at once;
//! - human-only: `peer.approve` / `peer.deny` — the answers to requests, including the system questions (accept the trusted list, adopt —
//!   whose third answer is `peer.approve --start_fresh true`).
//! - phones (ADR-0553 decision 5): `phone.list`, `phone.remove` and switching phone access off are open to agents; `phone.add`,
//!   `phone.rename`, `phone.ignore` and switching access on are for a person only — ★an agent is refused, no request is recorded★: one yes would
//!   give full control of this PC to a key the agent chose. Every change logs its caller.
//! - What a phone's own connection may call is decided before this table (`phone::rights`); `peer.list` leaves the open questions out for it.
//!
//! The first `peer.*` call of a PC without an identity makes it (ADR-0389 d3: once, on first need), whoever calls — this PC's own key
//!   widens no trust — so `peer.list` shows an ID to pair with.
//!
//! ★Every handler finishes on its first poll★ (the daemon table drives blocking handlers only): the trust operations run on the caller's
//!   blocking-pool thread and never wait for a link — endpoint and link results show in `peer.list`. An agent's gated call never waits
//!   for the human either.
//!
//! The answers are for an LLM caller (`docs/conventions/llm-command-conventions.md`): one query for the whole area (`peer.list`, filter by
//!   one PC), a PC named by `--name` or `--id` (separate arguments), refusals that say what to do next, and `actions` in `peer.list`
//!   naming every state that needs a human.

// ADR-0394, ADR-0390, ADR-0389, ADR-0307, ADR-0506, ADR-0553

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use engram_dashboard_protocol::{
    PeerAgents, PeerAgentsPc, PeerState, PeerStateAgent, PeerStateChange, PeerStateDetail,
    PeerStateEndpointReason, PeerStateKnock, PeerStateNearby, PeerStateNetwork, PeerStatePc,
    PeerStatePhone, PeerStateRequest,
};
use engram_dashboard_transport::iroh::LinkPath;

use engram_dashboard_command::{
    blocking_handler, declare_commands, CommandDecl, CommandError, CommandFuture, CommandSpec,
    CommandTable, ErrorCode,
};

use super::approvals::{
    apply, quote, Answered, Applied, Approvals, Change, Decision, Kind, Moved, NetworkPatch,
    NoRequest, PendingRow, PutOff, Refusal, Requested, TrustOps, MAX_PENDING,
};
pub(crate) use super::approvals::{PeerCaller, Requester};
use super::book::{Online, Warning};
use super::gate::{Knock, Visitor};
use super::id::PeerId;
use super::interfaces::{cached_interface_ips, my_addresses};
use super::runtime::{
    EndpointError, EndpointView, LinkSettings, PeerRow, PeerSnapshot, PhoneRow, Redialed,
};
use super::store::{Blocked, ListUnderNewKey, NotRunning, PeerEdit, PeerError, PeerStatus};
use super::trusted::{check_name, Field, Helper, Invalid, Permission, TrustedPeer};
use super::wire::{AgentState, DuplicateKind};
use crate::peer_state::Reader;

mod phones;

declare_commands! {
    // v1: the first daemon-declared table (ADR-0394). v2: `peer.list` rows carry each trusted PC's agent directory (`directory`,
    //   `agents`, `--agents` — ADR-0391); and for the app's PC list slot `peer.approve` answers `moved`, a request row carries the
    //   question as the dialog shows it (`title` · `heading` · `lines`), and its agent name and origin are made visible. v3: the switch
    //   and the method flags (`network`, `peer.setNetwork` — ADR-0463), this PC's LAN `name`, `nearby`, `pcs[].last_connected_ms`,
    //   `knocks[].name`, the `enable` request kind, `peer.redial`, `peer.add`'s `entry` and `peer.remove --entry`, a request row's
    //   `popup` (ADR-0468). v4: `peer.ignore` (ADR-0506); the accept-new window (`peer.acceptNew`, `accept_new`, the `acceptNew` and
    //   `incoming` request kinds) removed; `peer.regenerateKey` and `peer.approve` answer `id_change`. v5: a request row's question in
    //   fields, `put_off` and `presentation` (ADR-0549), which `peer.approve` / `peer.deny` take back; `peer.deny` answers `put_off` for
    //   a question only put off; `pcs[].route` · `address_in_use`; `peer.setNetwork --enabled true` turns Local network on
    //   (ADR-0548). v6: `phone.*` (ADR-0552, ADR-0553); `peer.list` carries `phone_access`, `phones` and `knocks[].kind`;
    //   a request row carries `takes_yes`. v7: `put_off` is a word (later | run) and a system question stays listed after every no;
    //   `waits_for_ready`, `retrying`, `endpoint_reason` (ADR-0586).
    catalog_version: 7;

    /// This PC's network settings — the switch and the four connection methods; a method switched off keeps its value.
    struct PeerNetworkRow {
        /// Connect with other PCs.
        enabled: bool,
        /// Local network.
        lan: bool,
        relay_on: bool,
        /// default | a URL.
        relay: String,
        /// External direct connection.
        direct: bool,
        /// The fixed listen port; absent = the build's default (`listen_port` says which).
        port: Option<u16>,
        /// The port External direct listens on — while it is off the peer link binds a port the OS picks.
        listen_port: u16,
        lookup_on: bool,
        /// default | a URL.
        address_lookup: String,
        /// This PC's name on the local network as set; absent = the computer name (also when a stored one breaks the name rules).
        lan_name: Option<String>,
    }

    /// An Engram PC on the local network — what it announces, unauthenticated.
    struct PeerNearbyRow {
        id: String,
        /// The name it announces (made visible, at most 63 bytes); absent = none.
        name: Option<String>,
        addresses: Vec<String>,
        last_seen_ms: i64,
    }

    /// An agent on a trusted PC, as that PC's directory lists it.
    struct PeerAgentRow {
        name: String,
        id: String,
        /// live | sleeping.
        state: String,
    }

    /// One trusted PC.
    struct PeerPcRow {
        id: String,
        name: String,
        address: Option<String>,
        /// online | offline | refused | version_mismatch | duplicate_identity | endpoint_error.
        online: String,
        warning: Option<String>,
        /// Its agent list here: connected (up to date) | disconnected (as of the link's end) | unknown (not linked since this daemon
        /// started — bare names do not reach it; write `name@pc`).
        directory: String,
        /// Its agents, sorted by name — reach one as `name@pc` (or by bare name when no other PC has it). Empty with `--agents false`.
        agents: Vec<PeerAgentRow>,
        /// When it was last linked: the end of the last link, or its start while it runs and after a daemon that died with it (milliseconds since
        /// the Unix epoch, kept across restarts); absent = never linked, or its link was just cut and is still closing.
        last_connected_ms: Option<i64>,
        /// How its live link runs now: direct | relay; absent = not linked, or not known yet.
        route: Option<String>,
        /// Its ip:port a direct link runs on.
        address_in_use: Option<String>,
    }

    /// One phone on the list: it can do everything the PC app does.
    struct PeerPhoneRow {
        id: String,
        name: String,
        connected: bool,
        /// When it was last linked, absent as a PC's is.
        last_connected_ms: Option<i64>,
    }

    /// A PC or a phone refused at the accept gate this run (not on its list) — `peer.ignore` hides a PC until the daemon restarts,
    /// `phone.ignore` a phone.
    struct PeerKnockRow {
        /// pc | phone.
        kind: String,
        id: String,
        /// The name that PC announces on the local network, if it does (unauthenticated); never for a phone — the user names it when adding it.
        name: Option<String>,
        count: u64,
        last_at_ms: i64,
    }

    /// One line of what a request changes; `label` empty = the title says it, `from` absent = nothing to compare with.
    struct PeerChangeRow {
        label: String,
        from: Option<String>,
        to: String,
    }

    /// One line behind the question's details.
    struct PeerDetailRow {
        label: String,
        value: String,
    }

    /// One request waiting for a human's answer.
    struct PeerRequestRow {
        request: String,
        /// add | setNetwork | enable | regenerateKey | rename | acceptList | adopt.
        kind: String,
        summary: String,
        /// The requesting agent — absent for a question the peer state raised.
        agent_id: Option<String>,
        /// Agent-supplied: quoted, escaped, one line, capped — as the dialog shows it.
        agent_name: Option<String>,
        /// The PC whose mail most recently reached that agent (a hint) — quoted, escaped, one line, capped.
        origin: Option<String>,
        asked_at_ms: i64,
        expires_in_s: Option<u64>,
        /// The question as the approval dialog shows it, in the user's UI language: title, heading, and the body's lines (an empty
        /// line separates paragraphs) — what is asked, every value it would write, and what approving allows.
        title: String,
        heading: String,
        lines: Vec<String>,
        /// The one request the app shows as its popup now — at most one. The agents' requests that wait when a popup comes up follow each other;
        /// then none comes up for a minute (an OS dialog: one per kind a minute).
        popup: bool,
        /// The same question in fields: who wants to do what.
        title_text: Option<String>,
        changes: Vec<PeerChangeRow>,
        /// What follows from the yes.
        consequence: Option<String>,
        notes: Vec<String>,
        details: Vec<PeerDetailRow>,
        /// The full ID the user has to compare.
        compare_id: Option<String>,
        /// The user put this question off: later (asked again after about 10 minutes) | run (not again until the daemon restarts). It still
        /// waits and can be answered; absent = not put off.
        put_off: Option<String>,
        /// An agent's request the state blocks: the user is asked once the state is ready. Until then peer.approve refuses it (it stays) and
        /// peer.deny works.
        waits_for_ready: bool,
        /// The number of this asking — `peer.approve` / `peer.deny --presentation` answers exactly it. A new one is drawn when the
        /// question is put off and when it is asked again.
        presentation: Option<u64>,
        /// Whether `peer.approve` can apply it now — false: it would be refused, `notes` say why (the other answers stand).
        takes_yes: bool,
    }

    /// Why the endpoint does not run, where it is known.
    struct PeerEndpointReason {
        /// bad_server | port_in_use.
        reason: String,
        /// bad_server: whose address, relay | address_lookup.
        field: Option<String>,
        /// port_in_use: the port another program holds.
        port: Option<u16>,
    }

    /// The peer area in one query — this PC's ID, name and direct addresses, the network settings, the endpoint, every trusted PC with
    /// its link state, warnings, agents and when it was last linked, the phones, PCs nearby on the local network, refused PCs and phones, requests
    /// waiting for a human, and the actions a human must take. `--name` / `--id` narrow it to one PC (`--id` also to one phone);
    /// `--agents false` leaves the agent rows out.
    #[effect(Read)]
    #[since(1)]
    "peer.list" => args PeerListArgs {
        name: Option<String>,
        id: Option<String>,
        agents: Option<bool>,
    } -> ok PeerListOk {
        /// ready | not_started | no_identity | key_unreadable | key_transient | adopt_or_fresh | identity_in_use | list_refused |
        /// list_changed_outside | list_corrupt | unavailable.
        state: String,
        /// The daemon tries again by itself to get out of that state.
        retrying: bool,
        reason: Option<String>,
        id: Option<String>,
        addresses: Vec<String>,
        network: Option<PeerNetworkRow>,
        /// This PC's name on the local network — `lan_name`, else the computer name, else `PC-` + the ID end; absent while the network
        /// settings are not known, or while there is neither an ID nor a readable computer name.
        name: Option<String>,
        /// off | up | error.
        endpoint: String,
        endpoint_error: Option<String>,
        endpoint_reason: Option<PeerEndpointReason>,
        pcs: Vec<PeerPcRow>,
        /// Allow phones to connect.
        phone_access: bool,
        phones: Vec<PeerPhoneRow>,
        knocks: Vec<PeerKnockRow>,
        /// Engram PCs on the local network, not listed here — empty unless the endpoint runs with Local network on and PCs may link.
        nearby: Vec<PeerNearbyRow>,
        requests: Vec<PeerRequestRow>,
        actions: Vec<String>,
    } errors [NOT_FOUND];

    /// Pairs a PC by its ID. An agent's call only requests it — a human approves.
    #[effect(Write)]
    #[since(1)]
    "peer.add" => args PeerAddArgs {
        id: String,
        name: String,
        address: Option<String>,
    } -> ok PeerAddOk {
        /// applied | requested.
        outcome: String,
        request: Option<String>,
        message: String,
        /// Names the entry this add inserted (this daemon run only) — `peer.remove --id <ID> --entry <entry>` removes exactly it. Absent
        /// for a request.
        entry: Option<String>,
    } errors [CONFLICT];

    /// Changes a PC's direct address (`--address ip:port` or `none`) and / or its name (`--new_name` — an agent's rename only requests it).
    #[effect(Write)]
    #[since(1)]
    "peer.edit" => args PeerEditArgs {
        name: Option<String>,
        id: Option<String>,
        new_name: Option<String>,
        address: Option<String>,
    } -> ok PeerEditOk {
        /// applied | requested.
        outcome: String,
        request: Option<String>,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Removes a PC from the trusted list at once (its links close); a refused save is reported and the removal holds for this run.
    /// `--entry` (with `--id`) removes it only while it is still the entry `peer.add` answered: NOT_FOUND when that ID is not listed,
    /// CONFLICT when it is listed by another add (or since before this daemon started) — nothing is removed then.
    #[effect(Write)]
    #[since(1)]
    "peer.remove" => args PeerRemoveArgs {
        name: Option<String>,
        id: Option<String>,
        entry: Option<String>,
    } -> ok PeerRemoveOk {
        id: String,
        name: String,
        saved: bool,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Changes how this PC reaches others; absent fields keep their value. A method switched off keeps its value. `--enabled true` over a
    /// switch that is off turns Local network on too unless `--lan` is given; if phones could connect without it, their connections restart.
    /// An agent's call only requests it.
    #[effect(Write)]
    #[since(1)]
    "peer.setNetwork" => args PeerSetNetworkArgs {
        /// Connect with other PCs.
        enabled: Option<bool>,
        /// Local network.
        lan: Option<bool>,
        relay_on: Option<bool>,
        /// default | an http(s) URL.
        relay: Option<String>,
        /// External direct connection.
        direct: Option<bool>,
        /// A UDP port or `default`.
        port: Option<String>,
        lookup_on: Option<bool>,
        /// default | an http(s) URL.
        address_lookup: Option<String>,
        /// This PC's name on the local network, or `default` (the computer name).
        lan_name: Option<String>,
    } -> ok PeerSetNetworkOk {
        /// applied | requested.
        outcome: String,
        request: Option<String>,
        message: String,
    } errors [CONFLICT];

    /// Asks a listed PC's dialing to try now — a refused one is tried again, one waiting out its backoff dials at once; a PC with a live
    /// link or an attempt in progress is left alone (`not_needed`). No trust change.
    #[effect(Write)]
    #[since(3)]
    "peer.redial" => args PeerRedialArgs {
        name: Option<String>,
        id: Option<String>,
    } -> ok PeerRedialOk {
        /// requested | not_needed.
        redial: String,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Ignores a PC that tried to connect (a `knocks` row, by its ID) until the daemon restarts: its row goes and its later attempts are
    /// refused without one. NOT_FOUND when no row has that ID; CONFLICT when too many PCs are ignored this run
    /// (nothing changes — restarting the daemon clears the list), or for a row left for a PC just added. Adding the PC (`peer.add`) ends its ignore.
    #[effect(Write)]
    #[since(4)]
    "peer.ignore" => args PeerIgnoreArgs {
        id: String,
    } -> ok PeerIgnoreOk {
        ignored: bool,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Makes a new identity key for this PC (every other PC must pair again) — or, while the adopt question is open, a fresh identity
    /// instead of adopting. An agent's call only requests it.
    #[effect(Write)]
    #[since(1)]
    "peer.regenerateKey" => args PeerRegenerateKeyArgs {}
        -> ok PeerRegenerateKeyOk {
        /// applied | requested.
        outcome: String,
        request: Option<String>,
        message: String,
        /// This PC's ID after the change.
        id: Option<String>,
        /// How this PC got that ID: fresh (a new identity and an empty trusted list instead of adopting — the identity under the other
        /// machine id stays) | new_key (a new key replaced this PC's key — every other PC must remove the old ID and pair again).
        id_change: Option<String>,
    } errors [CONFLICT];

    /// Approves a waiting request — a human only. `--start_fresh true` answers the adopt request with a fresh identity instead. A new-key
    /// request asked while this PC had another ID, or a network request that would now
    /// put something into use its question did not show, applies nothing: CONFLICT, and it is asked again under a new request id. While the state
    /// blocks changes, an agent's request is refused with reason blocked and still waits.
    #[effect(Write)]
    #[since(1)]
    "peer.approve" => args PeerApproveArgs {
        request: String,
        start_fresh: Option<bool>,
        /// The asking the user saw (a request row's `presentation`): CONFLICT with reason question_changed when it is not the one
        /// listed now. Absent = whichever is listed.
        presentation: Option<u64>,
    } -> ok PeerApproveOk {
        /// applied.
        outcome: String,
        message: String,
        /// This PC's ID when the approved change made a new one.
        id: Option<String>,
        /// How this PC got that ID: fresh | new_key (as `peer.regenerateKey` answers).
        id_change: Option<String>,
        /// The network fields an approved network request replaced although they had changed since it was asked (empty otherwise).
        moved: Vec<String>,
    } errors [NOT_FOUND, CONFLICT];

    /// Denies a waiting request — a human only. `--stop_asking true` also refuses that agent's requests until the daemon restarts. The
    /// trusted-list and adopt questions are only put off and stay listed: the first is asked again after about 10 minutes, unless
    /// `--stop_asking true`; the second not until the daemon restarts.
    #[effect(Write)]
    #[since(1)]
    "peer.deny" => args PeerDenyArgs {
        request: String,
        stop_asking: Option<bool>,
        /// As `peer.approve`'s.
        presentation: Option<u64>,
    } -> ok PeerDenyOk {
        /// denied | put_off.
        outcome: String,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// The phones that may use this PC's app: the switch, each phone with whether it is connected, the phones that ask to be added, and what
    /// a human must do. `id` is what the person types into the phone.
    #[effect(Read)]
    #[since(6)]
    "phone.list" => args PhoneListArgs {} -> ok PhoneListOk {
        /// Allow phones to connect.
        access: bool,
        /// This PC's ID.
        id: Option<String>,
        /// As `peer.list`'s; phones connect only while it is ready.
        state: String,
        reason: Option<String>,
        /// off | up | error.
        endpoint: String,
        endpoint_error: Option<String>,
        phones: Vec<PeerPhoneRow>,
        knocks: Vec<PeerKnockRow>,
        actions: Vec<String>,
    } errors [];

    /// Adds a phone by its ID — a human only. While phone access is on it can then do everything the PC app does.
    #[effect(Write)]
    #[since(6)]
    "phone.add" => args PhoneAddArgs {
        id: String,
        /// What the user calls it; plain spaces are allowed ("Galaxy S24").
        name: String,
    } -> ok PhoneAddOk {
        id: String,
        name: String,
        message: String,
    } errors [CONFLICT];

    /// Gives a phone another name — a human only: the name is what a lost phone is found by.
    #[effect(Write)]
    #[since(6)]
    "phone.rename" => args PhoneRenameArgs {
        name: Option<String>,
        id: Option<String>,
        new_name: String,
    } -> ok PhoneRenameOk {
        id: String,
        name: String,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Removes a phone at once: its connection closes and nothing it still had waiting starts. A refused save is reported (`saved` false) and
    /// the removal holds for this run.
    #[effect(Write)]
    #[since(6)]
    "phone.remove" => args PhoneRemoveArgs {
        name: Option<String>,
        id: Option<String>,
    } -> ok PhoneRemoveOk {
        id: String,
        name: String,
        saved: bool,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Ignores a phone that asked to connect (a `knocks` row of kind phone, by its ID) until the daemon restarts — a human only. Otherwise as
    /// `peer.ignore`.
    #[effect(Write)]
    #[since(6)]
    "phone.ignore" => args PhoneIgnoreArgs {
        id: String,
    } -> ok PhoneIgnoreOk {
        ignored: bool,
        message: String,
    } errors [NOT_FOUND, CONFLICT];

    /// Allows phones to connect, or not. Off closes every phone's connection at once and keeps the list; an agent may switch it off, only a
    /// human on. On turns Local network on too, whatever connection methods are on; if it was off, the links to other
    /// PCs restart. A refused save of off is reported (`saved` false) and access stays off for this run.
    #[effect(Write)]
    #[since(6)]
    "phone.setAccess" => args PhoneSetAccessArgs {
        enabled: bool,
    } -> ok PhoneSetAccessOk {
        access: bool,
        saved: bool,
        message: String,
    } errors [CONFLICT];
}

const LIST: &str = "peer.list";
const ADD: &str = "peer.add";
const EDIT: &str = "peer.edit";
const REMOVE: &str = "peer.remove";
const SET_NETWORK: &str = "peer.setNetwork";
const REDIAL: &str = "peer.redial";
const IGNORE: &str = "peer.ignore";
const REGENERATE_KEY: &str = "peer.regenerateKey";
const APPROVE: &str = "peer.approve";
const DENY: &str = "peer.deny";
const PHONE_LIST: &str = "phone.list";
const PHONE_ADD: &str = "phone.add";
const PHONE_RENAME: &str = "phone.rename";
const PHONE_REMOVE: &str = "phone.remove";
const PHONE_IGNORE: &str = "phone.ignore";
const PHONE_SET_ACCESS: &str = "phone.setAccess";

/// The answer to an agent calling a human-only command.
const HUMAN_ONLY: &str = "only a human answers a request — the user approves or denies it in the Engram app or the dialog that shows it; agents cannot (peer.list shows what waits)";
const NOT_RUNNING: &str = "the peer link is not running on this daemon (it is starting, or it failed to start — see the daemon log); nothing was changed";

/// The answer to an agent calling a command that is for the person at this PC.
const PERSON_ONLY: &str = "only the user can do this, in the Engram app on this PC — a phone that is let in can do everything the app does. Nothing was recorded or changed; ask the user (phone.list shows the phones and the switch)";

/// What an agent may do with a `peer.*` or `phone.*` name (ADR-0394 decision 1, ADR-0553 decision 5). ★Every declared name has one★ — a name without one is refused for
///   agents (fail closed), and a test checks every declaration is classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentPolicy {
    /// Runs for agents.
    Open,
    /// Runs for agents unless it renames (`--new_name`), which is gated.
    OpenUnlessRename,
    /// An agent's call records a pending request.
    Gated,
    /// Agents are refused.
    HumanOnly,
    /// Agents are refused, and pointed to the user — not turned into a request.
    PersonOnly,
    /// Runs for agents when it switches off; switching on is [`AgentPolicy::PersonOnly`].
    OffOnly,
}

fn agent_policy(name: &str) -> Option<AgentPolicy> {
    match name {
        // ADR-0506 decision 5: `peer.ignore` only narrows, like `peer.remove` (ADR-0394 decision 1).
        LIST | REMOVE | REDIAL | IGNORE => Some(AgentPolicy::Open),
        EDIT => Some(AgentPolicy::OpenUnlessRename),
        ADD | SET_NETWORK | REGENERATE_KEY => Some(AgentPolicy::Gated),
        APPROVE | DENY => Some(AgentPolicy::HumanOnly),
        PHONE_LIST | PHONE_REMOVE => Some(AgentPolicy::Open),
        PHONE_ADD | PHONE_RENAME | PHONE_IGNORE => Some(AgentPolicy::PersonOnly),
        PHONE_SET_ACCESS => Some(AgentPolicy::OffOnly),
        _ => None,
    }
}

/// What a call came to.
pub(crate) enum PeerCall {
    /// Answered without a handler — an agent's gated call became a pending request.
    Answered(serde_json::Value),
    /// The handler's future — blocking, finished on its first poll by the caller.
    Run(CommandFuture),
}

/// The `peer.*` table and its approval gate. ★The table is not handed out★: the only way to run a handler is [`PeerCommands::call`],
///   which applies the gate first.
pub(crate) struct PeerCommands {
    table: CommandTable,
    approvals: Arc<Approvals>,
}

impl PeerCommands {
    pub(crate) fn new(approvals: Arc<Approvals>) -> Self {
        let mut table = CommandTable::new(COMMAND_SPECS);
        let a = approvals.clone();
        // Blow up at assembly: an insert refusal is a build-decided value (the agent table's rule).
        table
            .insert(
                LIST,
                blocking_handler(move |args: PeerListArgs| list(&a, args, Reader::App)),
            )
            .expect("could not plug peer.list into the table");
        let a = approvals.clone();
        table
            .insert(
                ADD,
                blocking_handler(move |args: PeerAddArgs| {
                    let ops = running(&a)?;
                    let peer = add_of(args, Some(&ops.snapshot()))?;
                    let entry = ops.add(peer).map_err(refused)?;
                    Ok(PeerAddOk {
                        outcome: "applied".to_string(),
                        request: None,
                        message: applied_message(&Applied::Done),
                        entry: Some(entry),
                    })
                }),
            )
            .expect("could not plug peer.add into the table");
        let a = approvals.clone();
        table
            .insert(
                EDIT,
                blocking_handler(move |args: PeerEditArgs| {
                    let ops = running(&a)?;
                    let (id, edit) = edit_of(args, &ops.snapshot())?;
                    ops.edit(&id, edit).map_err(refused)?;
                    Ok(PeerEditOk {
                        outcome: "applied".to_string(),
                        request: None,
                        message: format!("changed PC {id} — peer.list shows it"),
                    })
                }),
            )
            .expect("could not plug peer.edit into the table");
        let a = approvals.clone();
        table
            .insert(
                REMOVE,
                blocking_handler(move |args: PeerRemoveArgs| {
                    let ops = running(&a)?;
                    let removal = match args.entry.as_deref() {
                        // The row and its entry are checked under the store lock, not against this read (`PeerLink::remove_entry`).
                        Some(entry) => {
                            let (None, Some(id)) = (&args.name, &args.id) else {
                                return Err(CommandError::invalid_argument(
                                    "--entry goes with --id (the ID peer.add was given), not --name",
                                ));
                            };
                            ops.remove_entry(&parse_id(id)?, entry.trim())
                        }
                        None => {
                            let id =
                                pick(&ops.snapshot(), args.name.as_deref(), args.id.as_deref())?;
                            ops.remove(&id)
                        }
                    }
                    .map_err(refused)?;
                    let (saved, message) = match removal.saved {
                        Ok(()) => (
                            true,
                            format!(
                                "removed PC {} — its links are closed and it is refused from now on",
                                quote(&removal.removed.name)
                            ),
                        ),
                        // ADR-0390 d4: the revocation holds for this run even though the file kept the PC.
                        Err(e) => (
                            false,
                            format!(
                                "removed PC {} for this run — its links are closed and it is refused — but the trusted list could not be saved ({e}), so it is listed again after a restart unless a later save succeeds",
                                quote(&removal.removed.name)
                            ),
                        ),
                    };
                    Ok(PeerRemoveOk {
                        id: removal.removed.id.to_text(),
                        name: removal.removed.name,
                        saved,
                        message,
                    })
                }),
            )
            .expect("could not plug peer.remove into the table");
        let a = approvals.clone();
        table
            .insert(
                SET_NETWORK,
                blocking_handler(move |args: PeerSetNetworkArgs| {
                    let ops = running(&a)?;
                    let patch = patch_of(args, &ops.snapshot())?;
                    let before = ops.patch_network(&patch).map_err(refused)?;
                    let mut message = applied_message(&Applied::Done);
                    // As an agent's question says it (`approvals/text.rs`): with PCs off, an endpoint that ran ran for the phones.
                    if patch.turns_on(&before)
                        && before.endpoint_runs()
                        && !before.lan
                        && patch.applied_to(&before).lan
                    {
                        message.push_str("; the connections to phones restart, because Local network was turned on with it");
                    }
                    Ok(PeerSetNetworkOk {
                        outcome: "applied".to_string(),
                        request: None,
                        message,
                    })
                }),
            )
            .expect("could not plug peer.setNetwork into the table");
        let a = approvals.clone();
        table
            .insert(
                REDIAL,
                blocking_handler(move |args: PeerRedialArgs| {
                    let ops = running(&a)?;
                    let snapshot = ops.snapshot();
                    let id = pick(&snapshot, args.name.as_deref(), args.id.as_deref())?;
                    let (word, message) = match ops.redial(&id).map_err(refused)? {
                        Redialed::Requested => (
                            "requested",
                            "asked — that PC is dialed now; peer.list shows the result",
                        ),
                        Redialed::NotNeeded => (
                            "not_needed",
                            "nothing to do — that PC has a live link or an attempt in progress (peer.list shows its state)",
                        ),
                    };
                    Ok(PeerRedialOk {
                        redial: word.to_string(),
                        message: message.to_string(),
                    })
                }),
            )
            .expect("could not plug peer.redial into the table");
        let a = approvals.clone();
        table
            .insert(
                IGNORE,
                blocking_handler(move |args: PeerIgnoreArgs| {
                    let ops = running(&a)?;
                    let id = parse_id(&args.id)?;
                    ops.ignore(Visitor::Pc, &id).map_err(|e| match e {
                        PeerError::NotFound(_) => CommandError::not_found(format!(
                            "no PC that tried to connect has the ID {id} — peer.list lists them under knocks (it may have been added, ignored already, or pushed out by newer ones)"
                        )),
                        other => refused(other),
                    })?;
                    Ok(PeerIgnoreOk {
                        ignored: true,
                        message: format!(
                            "ignored PC {} until the daemon restarts — its attempts are refused without a row; peer.add ends the ignore",
                            id.grouped()
                        ),
                    })
                }),
            )
            .expect("could not plug peer.ignore into the table");
        let a = approvals.clone();
        table
            .insert(
                REGENERATE_KEY,
                blocking_handler(move |_: PeerRegenerateKeyArgs| {
                    let ops = running(&a)?;
                    let applied = apply(ops, &Change::RegenerateKey).map_err(refused)?;
                    Ok(PeerRegenerateKeyOk {
                        outcome: "applied".to_string(),
                        request: None,
                        message: applied_message(&applied),
                        id: new_id(&applied),
                        id_change: id_change(&applied),
                    })
                }),
            )
            .expect("could not plug peer.regenerateKey into the table");
        let a = approvals.clone();
        table
            .insert(
                APPROVE,
                blocking_handler(move |args: PeerApproveArgs| {
                    let decision = if args.start_fresh == Some(true) {
                        Decision::StartFresh
                    } else {
                        Decision::Approve
                    };
                    match a.answer(args.request.trim(), decision, args.presentation) {
                        Ok(Answered::Applied(applied)) => Ok(PeerApproveOk {
                            outcome: "applied".to_string(),
                            message: applied_message(&applied),
                            id: new_id(&applied),
                            id_change: id_change(&applied),
                            moved: moved_fields(&applied),
                        }),
                        Ok(Answered::Reasked { now, again }) => Err(reasked(now, again)),
                        Ok(Answered::Failed(e)) => Err(applied_failed(e)),
                        Ok(Answered::Denied | Answered::PutOff(_)) => {
                            Err(CommandError::internal("an approval was recorded as a deny"))
                        }
                        Err(missing) => Err(no_request(&args.request, missing)),
                    }
                }),
            )
            .expect("could not plug peer.approve into the table");
        let a = approvals.clone();
        table
            .insert(
                DENY,
                blocking_handler(move |args: PeerDenyArgs| {
                    let decision = if args.stop_asking == Some(true) {
                        Decision::DenyAndStop
                    } else {
                        Decision::Deny
                    };
                    match a.answer(args.request.trim(), decision, args.presentation) {
                        Ok(Answered::PutOff(PutOff::Run)) => Ok(PeerDenyOk {
                            outcome: "denied".to_string(),
                            message: format!(
                                "request {} is not asked again until the daemon restarts — it stays listed and can still be answered; nothing was changed",
                                quote(args.request.trim())
                            ),
                        }),
                        Ok(Answered::PutOff(PutOff::Later)) => Ok(PeerDenyOk {
                            outcome: "put_off".to_string(),
                            message: format!(
                                "put off request {} — it still waits and is asked again after about 10 minutes (--stop_asking true: not again until the daemon restarts); nothing was changed",
                                quote(args.request.trim())
                            ),
                        }),
                        Ok(_) => Ok(PeerDenyOk {
                            outcome: "denied".to_string(),
                            message: format!(
                                "denied request {} — nothing was changed",
                                quote(args.request.trim())
                            ),
                        }),
                        Err(missing) => Err(no_request(&args.request, missing)),
                    }
                }),
            )
            .expect("could not plug peer.deny into the table");
        phones::plug(&mut table, &approvals);
        Self { table, approvals }
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.table.contains(name)
    }

    pub(crate) fn specs(&self) -> impl Iterator<Item = &'static CommandSpec> + '_ {
        self.table.specs()
    }

    pub(crate) fn decls(&self) -> Vec<CommandDecl> {
        self.table.decls()
    }

    /// The declaration's argument check (ADR-0157) — the entrance runs it before [`PeerCommands::call`]. A `peer.ignore` it rejects is
    ///   logged with `caller` here; `call` logs the rest (ADR-0506 decision 5).
    pub(crate) fn check_args(
        &self,
        name: &str,
        args: &serde_json::Value,
        caller: &PeerCaller,
    ) -> Result<(), CommandError> {
        let checked = self.table.check_args(name, args);
        if let (Err(rejection), true) = (&checked, name == IGNORE) {
            log_ignore_outcome(
                &caller_word(caller),
                &pc_word(ignored_pc(args)),
                Some(rejection),
            );
        }
        checked
    }

    /// Runs `name` for `caller` (ADR-0394 decisions 1 · 2 · 4): this PC's identity is made first if it has none yet (any caller — its
    ///   own key widens no trust); then a human runs every command, an agent runs the open ones, is refused the human-only ones, and its
    ///   gated calls become a pending request answered at once. ★Blocking★ — on the blocking pool, like every handler here.
    pub(crate) fn call(
        &self,
        name: &str,
        args: &mut serde_json::Value,
        caller: &PeerCaller,
    ) -> Result<PeerCall, CommandError> {
        self.ensure_identity();
        // Read before the table takes the arguments.
        let no_text = field_without_text(name, args);
        match caller {
            PeerCaller::Agent(agent) => {
                let gated = self.gate(name, args, agent);
                if let Some(answer) = gated.map_err(|e| name_the_field(e, no_text))? {
                    return Ok(PeerCall::Answered(answer));
                }
            }
            // ADR-0553 decision 4
            PeerCaller::Phone if name == LIST => {
                let listed = list(&self.approvals, parse(args)?, Reader::Phone)?;
                return serde_json::to_value(listed)
                    .map(PeerCall::Answered)
                    .map_err(|e| CommandError::internal(e.to_string()));
            }
            PeerCaller::Human | PeerCaller::Phone => {}
        }
        // Both read before the table takes the arguments.
        let phone_change = phones::is_change(name).then(|| phones::Change::of(name, args, caller));
        let ignored = (name == IGNORE).then(|| ignored_pc(args));
        // Names reach here only after `contains`, and the table does not change.
        let run = self
            .table
            .call(name, args)
            .ok_or_else(|| CommandError::internal(format!("'{name}' is not in the peer table")))?;
        let run: CommandFuture =
            Box::pin(async move { run.await.map_err(|e| name_the_field(e, no_text)) });
        Ok(PeerCall::Run(match (ignored, phone_change) {
            (Some(pc), _) => log_ignore(run, caller, pc),
            (None, Some(change)) => change.logged(run),
            (None, None) => run,
        }))
    }

    /// ADR-0389 d3: the key is made once, on first need — the first `peer.*` call.
    fn ensure_identity(&self) {
        let Some(ops) = self.approvals.ops() else {
            return;
        };
        if ops.snapshot().status != PeerStatus::NoIdentityYet {
            return;
        }
        match ops.ensure_identity() {
            Ok(id) => tracing::info!(pc = %id, "this PC's peer identity was created"),
            Err(e) => tracing::warn!("this PC's peer identity could not be created: {e}"),
        }
    }

    /// An agent's call: `None` = run the handler on `args`, `Some` = answered here (a pending request), `Err` = refused.
    fn gate(
        &self,
        name: &str,
        args: &mut serde_json::Value,
        agent: &Requester,
    ) -> Result<Option<serde_json::Value>, CommandError> {
        let (change, snapshot) = match agent_policy(name) {
            Some(AgentPolicy::Open) => return Ok(None),
            Some(AgentPolicy::OpenUnlessRename) => {
                let asked: PeerEditArgs = parse(args)?;
                if asked.new_name.is_none() {
                    return Ok(None);
                }
                let snapshot = running(&self.approvals)?.snapshot();
                let (id, edit) = edit_of(asked, &snapshot)?;
                let named_so = snapshot
                    .peers
                    .iter()
                    .any(|row| row.peer.id == id && Some(&row.peer.name) == edit.name.as_ref());
                if named_so {
                    if let Some(given) = args.as_object_mut() {
                        // ADR-0394: the handler reads the list again, so a name left in would undo a rename a person makes meanwhile — unasked.
                        given.remove("new_name");
                        return Ok(None);
                    }
                }
                (Change::Edit { id, edit }, snapshot)
            }
            // One read of the state: the change is checked against it and the request is written from it.
            Some(AgentPolicy::Gated) => {
                let snapshot = running(&self.approvals)?.snapshot();
                let change = match name {
                    ADD => Change::Add(add_of(parse(args)?, Some(&snapshot))?),
                    SET_NETWORK => Change::SetNetwork(patch_of(parse(args)?, &snapshot)?),
                    REGENERATE_KEY => Change::RegenerateKey,
                    _ => return Err(unclassified(name, agent)),
                };
                (change, snapshot)
            }
            Some(AgentPolicy::HumanOnly) => {
                tracing::warn!(agent = %agent.id, command = name, "an agent tried to answer an approval request — refused");
                return Err(CommandError::of(ErrorCode::Conflict, HUMAN_ONLY));
            }
            Some(AgentPolicy::OffOnly) => {
                let args: PhoneSetAccessArgs = parse(args)?;
                if args.enabled {
                    return Err(person_only(name, agent));
                }
                return Ok(None);
            }
            Some(AgentPolicy::PersonOnly) => return Err(person_only(name, agent)),
            None => return Err(unclassified(name, agent)),
        };
        let requested = self
            .approvals
            .request_seen(change, agent.clone(), Some(snapshot))
            .map_err(request_refused)?;
        requested_answer(name, &requested).map(Some)
    }
}

// ADR-0553 decision 5: a recorded exception to ADR-0307.
fn person_only(name: &str, agent: &Requester) -> CommandError {
    tracing::warn!(agent = %agent.id, command = name, "an agent called a command that is for the person at this PC — refused");
    CommandError::of(ErrorCode::Conflict, PERSON_ONLY)
}

/// A name no agent rule covers — refused (fail closed).
fn unclassified(name: &str, agent: &Requester) -> CommandError {
    tracing::error!(agent = %agent.id, command = name, "a peer command has no agent rule — refused for agents");
    CommandError::of(
        ErrorCode::Conflict,
        format!("'{name}' is not open to agents — ask the user"),
    )
}

/// The PC a `peer.ignore` call names, as logged — only an ID that parses (the argument is an outside string; the handler refuses the
///   rest).
fn ignored_pc(args: &serde_json::Value) -> Option<PeerId> {
    args.get("id")
        .and_then(serde_json::Value::as_str)
        .and_then(|text| PeerId::parse(text.trim()).ok())
}

/// ADR-0506 decision 5: every `peer.ignore` logs its caller (the agent id, or "human") with its outcome — here, because the handler sees
///   only its arguments; a call the argument check rejects is logged by [`PeerCommands::check_args`].
fn log_ignore(run: CommandFuture, caller: &PeerCaller, pc: Option<PeerId>) -> CommandFuture {
    let caller = caller_word(caller);
    let pc = pc_word(pc);
    Box::pin(async move {
        let out = run.await;
        log_ignore_outcome(&caller, &pc, out.as_ref().err());
        out
    })
}

/// A `peer.ignore` caller as logged.
fn caller_word(caller: &PeerCaller) -> String {
    match caller {
        PeerCaller::Human => "human".to_string(),
        PeerCaller::Phone => "phone".to_string(),
        PeerCaller::Agent(agent) => agent.id.clone(),
    }
}

/// The PC a `peer.ignore` call names as logged — empty when its ID does not parse.
fn pc_word(pc: Option<PeerId>) -> String {
    pc.map(|pc| pc.to_text()).unwrap_or_default()
}

/// One line per `peer.ignore` call: its caller, its PC and, when refused, the code.
fn log_ignore_outcome(caller: &str, pc: &str, refused: Option<&CommandError>) {
    match refused {
        None => tracing::info!(caller = %caller, pc = %pc, "peer.ignore applied"),
        Some(e) => {
            tracing::info!(caller = %caller, pc = %pc, code = ?e.code(), "peer.ignore refused")
        }
    }
}

/// The trust operations, or the refusal while the peer link has not started.
fn running(approvals: &Approvals) -> Result<&dyn TrustOps, CommandError> {
    approvals.ops().ok_or_else(not_installed)
}

/// The refusal while the peer link was never installed (still starting, or it failed to start).
fn not_installed() -> CommandError {
    CommandError::of(ErrorCode::Conflict, NOT_RUNNING).with_args(reason(LINK_DOWN))
}

fn parse<T: serde::de::DeserializeOwned>(args: &serde_json::Value) -> Result<T, CommandError> {
    serde_json::from_value(args.clone()).map_err(|e| CommandError::invalid_argument(e.to_string()))
}

/// The arguments that carry a value of a [`Field`], and whether the command needs them.
fn value_arguments(name: &str) -> &'static [(&'static str, Field, bool)] {
    match name {
        ADD => &[
            ("name", Field::Name, true),
            ("address", Field::Address, false),
        ],
        EDIT => &[
            ("new_name", Field::Name, false),
            ("address", Field::Address, false),
        ],
        SET_NETWORK => &[
            ("relay", Field::Relay, false),
            ("address_lookup", Field::AddressLookup, false),
            ("port", Field::Port, false),
            ("lan_name", Field::LanName, false),
        ],
        PHONE_ADD => &[("name", Field::Name, true)],
        PHONE_RENAME => &[("new_name", Field::Name, true)],
        _ => &[],
    }
}

/// The field whose value the arguments' parse refuses because it is no text (every one of these is a string on the wire).
fn field_without_text(name: &str, args: &serde_json::Value) -> Option<Field> {
    value_arguments(name)
        .iter()
        .find(|(argument, _, needed)| match args.get(argument) {
            Some(serde_json::Value::String(_)) | None => false,
            Some(serde_json::Value::Null) => *needed,
            Some(_) => true,
        })
        .map(|(_, field, _)| *field)
}

/// `e` as a refusal of `no_text`'s value when it is the parse's: nothing else refuses such a call with this code and without a reason.
fn name_the_field(e: CommandError, no_text: Option<Field>) -> CommandError {
    match no_text {
        Some(field) if e.code() == ErrorCode::InvalidArgument && e.args().is_none() => {
            e.with_args(bad_value_args(field))
        }
        _ => e,
    }
}

const BLOCKED: &str = "blocked";
const LIST_NOT_WRITABLE: &str = "list_not_writable";
const LINK_BUSY: &str = "link_busy";
const BAD_VALUE: &str = "bad_value";
const NAME_TAKEN: &str = "name_taken";
const ALREADY_LISTED: &str = "already_listed";
const OWN_ID: &str = "own_id";
const LINK_OFF: &str = "link_off";
const LINK_DOWN: &str = "link_down";
const REASKED: &str = "reasked";
const APPLIED_FAILED: &str = "applied_failed";
const QUESTION_CHANGED: &str = "question_changed";

/// `args` carrying one `reason` word.
fn reason(word: &str) -> serde_json::Map<String, serde_json::Value> {
    serde_json::Map::from_iter([("reason".to_string(), word.into())])
}

fn bad_value_args(field: Field) -> serde_json::Map<String, serde_json::Value> {
    let mut args = reason(BAD_VALUE);
    args.insert("field".to_string(), field.word().into());
    args
}

/// A value `field`'s own rule refuses.
fn bad_value(field: Field, why: impl Into<String>) -> CommandError {
    CommandError::invalid_argument(why).with_args(bad_value_args(field))
}

/// `word` with what kind of entry it is about.
fn entry_args(word: &str, kind: Visitor) -> serde_json::Map<String, serde_json::Value> {
    let mut args = reason(word);
    args.insert("kind".to_string(), kind.word().into());
    args
}

/// A refusal the state alone makes. ★Only for one that blocks★ ([`PeerStatus::blocks`]): the page leaves these refusals out while it says the state.
fn blocked(status: &PeerStatus, why: impl Into<String>) -> CommandError {
    let mut args = reason(BLOCKED);
    args.insert("state".to_string(), state_word(status).into());
    CommandError::of(ErrorCode::Conflict, why).with_args(args)
}

fn invalid(why: Invalid) -> CommandError {
    let text = why.to_string();
    match why {
        Invalid::BadValue(bad) => bad_value(bad.field, text),
        Invalid::NameTaken { kind, .. } => {
            CommandError::invalid_argument(text).with_args(entry_args(NAME_TAKEN, kind))
        }
        Invalid::AlreadyListed { kind, .. } => {
            CommandError::invalid_argument(text).with_args(entry_args(ALREADY_LISTED, kind))
        }
        Invalid::OwnId(kind) => {
            CommandError::invalid_argument(text).with_args(entry_args(OWN_ID, kind))
        }
        Invalid::Other(_) => CommandError::invalid_argument(text),
    }
}

/// A refusal of the peer state → the command error vocabulary.
///
/// `args.reason` names the refusals a reader words by cause, set from typed values only, never from the message:
/// - `blocked` with `state` (as `peer.list`'s) — the peer state refuses every change now; ★from nothing else★;
/// - `bad_value` with `field` (`relay` | `address_lookup` | `port` | `lan_name` | `name` | `address`) — the field's own rule refuses the value;
/// - `name_taken` · `already_listed` · `own_id` with `kind` (`pc` | `phone`) — what the list has under that name or ID; for `own_id` what was to be
///   added;
/// - `list_not_writable` — the state is ready and the list's file must not be written now; the detail says why;
/// - `link_busy` — the peer link did not take a redial in time;
/// - `link_off` — the link is not running and the saved settings have the switch or every connection method off;
/// - `link_down` — it is not running for any other reason: never installed, endpoint failed, a status stop, a restart, its task gone,
///   or the daemon stopping;
/// - `reasked` with `reask` (`asked` | `pending` | `not_asked`) and `request` (the request id, when there is one) — an approved
///   new-key or network request that would now do something else ([`reasked`]);
/// - `question_changed` — an answer named another asking than the one listed now ([`NoRequest::Changed`]);
/// - `applied_failed` — an approved request used up whose apply failed, on whatever code this gives.
///
/// Any other refusal carries no reason. A new word goes here, and in the app's list (`REASON_CODES`, `peerUi.tsx`) when a person can do something about it.
// ADR-0519, ADR-0586 decision 4
fn refused(e: PeerError) -> CommandError {
    match e {
        PeerError::Invalid(why) => invalid(why),
        PeerError::Blocked(Blocked::State(status)) => blocked(&status, status.to_string()),
        PeerError::Blocked(Blocked::Busy) => {
            CommandError::of(ErrorCode::Conflict, Blocked::Busy.to_string())
                .with_args(reason(LINK_BUSY))
        }
        PeerError::ListNotWritable(why) => {
            CommandError::of(ErrorCode::Conflict, why).with_args(reason(LIST_NOT_WRITABLE))
        }
        PeerError::NotFound(id) => CommandError::not_found(format!(
            "no trusted PC has the ID {id} — peer.list lists them"
        )),
        PeerError::PhoneNotFound(id) => CommandError::not_found(format!(
            "no phone on the list has the ID {id} — phone.list lists them"
        )),
        PeerError::Blocked(Blocked::Other(why))
        | PeerError::Conflict(why)
        | PeerError::NotOffered(why)
        | PeerError::NotAsShown(why) => CommandError::of(ErrorCode::Conflict, why),
        PeerError::Io(why) => CommandError::internal(why),
        PeerError::NotRunning(kind) => {
            let word = match kind {
                NotRunning::Off => LINK_OFF,
                NotRunning::Down | NotRunning::Stopping => LINK_DOWN,
            };
            CommandError::of(ErrorCode::Conflict, kind.to_string()).with_args(reason(word))
        }
    }
}

/// The refusal of an approved request used up whose apply failed — on the code the failure has; its reason replaces any the failure
///   carried.
fn applied_failed(e: PeerError) -> CommandError {
    let mut error = refused(e);
    let message = format!(
        "the request was approved and is used up, but applying it failed: {}",
        error.message()
    );
    error.set_message(message);
    error.with_args(reason(APPLIED_FAILED))
}

fn request_refused(refusal: Refusal) -> CommandError {
    let message = match refusal {
        Refusal::Stopped => "the user asked not to be asked again for this agent's trust changes until the daemon restarts — nothing was recorded; ask the user directly".to_string(),
        Refusal::Stopping => "the daemon is shutting down — nothing was recorded".to_string(),
        Refusal::NetworkUnknown => "the current network settings are not known — nothing was recorded; peer.list shows the state".to_string(),
        Refusal::Full => format!(
            "{MAX_PENDING} trust-change requests already wait for the user's approval — nothing was recorded; ask the user to answer them first (peer.list lists them)"
        ),
    };
    CommandError::of(ErrorCode::Conflict, message)
}

fn no_request(request: &str, missing: NoRequest) -> CommandError {
    match missing {
        NoRequest::Unknown => CommandError::not_found(format!(
            "no request {} is waiting — it was answered already, expired, dropped (nothing left to ask, or the user stopped that agent's requests), or never made (peer.list lists the waiting ones)",
            quote(request.trim())
        )),
        NoRequest::NotRunning => not_installed(),
        NoRequest::Blocked(status) => blocked(
            &status,
            format!(
                "request {} was not applied: the peer state blocks changes now ({status}) — nothing was changed, and it still waits (peer.list shows it); it can be approved once the state is ready",
                quote(request.trim())
            ),
        ),
        NoRequest::NotAdopt => CommandError::invalid_argument(
            "start_fresh answers only the adopt request — approve or deny this one; the request still waits",
        ),
        NoRequest::Changed => CommandError::of(
            ErrorCode::Conflict,
            format!(
                "the question of request {} changed since it was shown — it was put off or asked again; nothing was changed, and it still waits (peer.list shows it as it is now)",
                quote(request.trim())
            ),
        )
        .with_args(reason(QUESTION_CHANGED)),
    }
}

/// The answer to an agent's gated call (ADR-0394 decision 4), in the command's declared answer shape.
fn requested_answer(name: &str, requested: &Requested) -> Result<serde_json::Value, CommandError> {
    // Dropped unanswered: `approvals.rs` `expire`, `consume`, `sync_edits`, `settle`.
    let goes = match name {
        EDIT => "it also goes unanswered when it expires, the user stops your requests, or the PC is gone or already has the values",
        REGENERATE_KEY => "it also goes unanswered when it expires, the user stops your requests, or this PC gets a new ID while the peer state blocks the request",
        _ => "it also goes unanswered when it expires or the user stops your requests",
    };
    // ADR-0586 decision 6
    let asked = if requested.waits_for_ready {
        "; the user is asked once the peer state is ready — it blocks changes now (peer.list state and actions)"
    } else {
        ""
    };
    let message = if requested.existing {
        format!(
            "already requested — waiting for the user's approval (request {}){asked}; do not call again, peer.list shows it while it waits; {goes}",
            requested.id
        )
    } else {
        format!(
            "requested — waiting for the user's approval (request {}){asked}; nothing changes until the user approves it, and peer.list shows it while it waits; {goes}",
            requested.id
        )
    };
    let (outcome, request) = ("requested".to_string(), Some(requested.id.clone()));
    let value = match name {
        ADD => serde_json::to_value(PeerAddOk {
            outcome,
            request,
            message,
            entry: None,
        }),
        EDIT => serde_json::to_value(PeerEditOk {
            outcome,
            request,
            message,
        }),
        SET_NETWORK => serde_json::to_value(PeerSetNetworkOk {
            outcome,
            request,
            message,
        }),
        REGENERATE_KEY => serde_json::to_value(PeerRegenerateKeyOk {
            outcome,
            request,
            message,
            id: None,
            id_change: None,
        }),
        other => {
            return Err(CommandError::internal(format!(
                "'{other}' has no requested answer"
            )))
        }
    };
    value.map_err(|e| CommandError::internal(e.to_string()))
}

fn applied_message(applied: &Applied) -> String {
    match applied {
        Applied::Done => "applied — peer.list shows the state; link results come later".to_string(),
        Applied::Regenerated(regenerated) => {
            let old = regenerated
                .old
                .map(|old| format!(" (the old ID was {})", old.grouped()))
                .unwrap_or_default();
            let list = match &regenerated.list {
                ListUnderNewKey::InUse => {
                    "The trusted list and the network settings stay as they were.".to_string()
                }
                ListUnderNewKey::Waits => {
                    "Peer links stay off until a human accepts the trusted list (peer.list says how)."
                        .to_string()
                }
                ListUnderNewKey::NotWritten(why) => format!(
                    "But the trusted list could not be signed with the new key ({why}), so peer links stay off until a human settles that (peer.list says how)."
                ),
            };
            format!(
                "this PC's ID is now {}{old}. Every other PC must remove this PC's old ID and pair with the new one, and every phone must be given the new ID. {list}",
                regenerated.id.grouped()
            )
        }
        Applied::Fresh(id) => format!(
            "this PC has a new identity of its own: {} — pair it with the other PCs (the other machine's identity was left as it is)",
            id.grouped()
        ),
        Applied::NetworkMoved(fields) => format!(
            "applied — note: {} changed after the request was made, and the request's values replaced them; peer.list shows the settings now",
            fields.join(", ")
        ),
    }
}

fn moved_fields(applied: &Applied) -> Vec<String> {
    match applied {
        Applied::NetworkMoved(fields) => fields.iter().map(|f| f.to_string()).collect(),
        Applied::Done | Applied::Regenerated(_) | Applied::Fresh(_) => Vec::new(),
    }
}

fn new_id(applied: &Applied) -> Option<String> {
    match applied {
        Applied::Done | Applied::NetworkMoved(_) => None,
        Applied::Regenerated(regenerated) => Some(regenerated.id.to_text()),
        Applied::Fresh(id) => Some(id.to_text()),
    }
}

/// How this PC got the new ID an applied change made — the `id_change` word.
fn id_change(applied: &Applied) -> Option<String> {
    match applied {
        Applied::Done | Applied::NetworkMoved(_) => None,
        Applied::Regenerated(_) => Some("new_key".to_string()),
        Applied::Fresh(_) => Some("fresh".to_string()),
    }
}

/// The refusal of an approved request that would now do something else than it was asked as ([`Answered::Reasked`]).
fn reasked(now: Moved, again: Result<Requested, Refusal>) -> CommandError {
    let (asked, would) = match now {
        Moved::Id => (
            "make a new ID key for this PC",
            "replace another ID than the one this PC had then, because its ID changed meanwhile",
        ),
        Moved::Network => (
            "change the network settings",
            "put something into use that its question did not show as in use, because the settings changed meanwhile",
        ),
    };
    let mut args = reason(REASKED);
    let (reask, next) = match again {
        Ok(requested) if requested.existing => {
            let next = format!(
                "the same change already waits as request {} (peer.list shows it)",
                requested.id
            );
            args.insert("request".to_string(), requested.id.into());
            ("pending", next)
        }
        Ok(requested) => {
            let next = format!(
                "it is asked again as request {} (peer.list shows it)",
                requested.id
            );
            args.insert("request".to_string(), requested.id.into());
            ("asked", next)
        }
        Err(refusal) => (
            "not_asked",
            format!(
                "it was not asked again: {}",
                request_refused(refusal).message()
            ),
        ),
    };
    args.insert("reask".to_string(), reask.into());
    CommandError::of(
        ErrorCode::Conflict,
        format!("nothing was changed — the request was asked as \"{asked}\", but approving it now would {would}; {next}"),
    )
    .with_args(args)
}

fn parse_id(text: &str) -> Result<PeerId, CommandError> {
    PeerId::parse(text.trim()).map_err(|e| CommandError::invalid_argument(format!("id: {e}")))
}

fn parse_address(text: &str) -> Result<SocketAddr, CommandError> {
    text.trim().parse::<SocketAddr>().map_err(|_| {
        let why = format!(
            "address: {} is not ip:port (e.g. 192.168.0.7:{})",
            quote(text),
            super::trusted::RELEASE_DEFAULT_PORT
        );
        bad_value(Field::Address, why)
    })
}

/// The trusted PC an argument pair names — exactly one of `name` (any case) and `id`.
fn pick(
    snapshot: &PeerSnapshot,
    name: Option<&str>,
    id: Option<&str>,
) -> Result<PeerId, CommandError> {
    let found = match (name, id) {
        (Some(_), Some(_)) | (None, None) => {
            return Err(CommandError::invalid_argument(
                "name the PC with exactly one of --name or --id",
            ))
        }
        (Some(name), None) => snapshot
            .peers
            .iter()
            .find(|row| row.peer.name.to_lowercase() == name.trim().to_lowercase()),
        (None, Some(id)) => {
            let id = parse_id(id)?;
            snapshot.peers.iter().find(|row| row.peer.id == id)
        }
    };
    found
        .map(|row| row.peer.id)
        .ok_or_else(|| not_listed(snapshot))
}

fn not_listed(snapshot: &PeerSnapshot) -> CommandError {
    let names: Vec<String> = snapshot
        .peers
        .iter()
        .map(|row| quote(&row.peer.name))
        .collect();
    let candidates = if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    };
    CommandError::not_found(format!(
        "no trusted PC is named that — candidates: {candidates}"
    ))
}

/// A new trusted PC from `peer.add`'s arguments, checked as far as the current state allows (the store checks again when it applies).
fn add_of(args: PeerAddArgs, snapshot: Option<&PeerSnapshot>) -> Result<TrustedPeer, CommandError> {
    let id = parse_id(&args.id)?;
    let name = args.name.trim().to_string();
    check_name(&name).map_err(|why| bad_value(Field::Name, format!("name: {why}")))?;
    let address = args.address.as_deref().map(parse_address).transpose()?;
    if let Some(snapshot) = snapshot {
        if snapshot.id == Some(id) {
            return Err(CommandError::invalid_argument(
                "that is this PC's own ID — add the ID shown by peer.list on the other PC",
            )
            .with_args(entry_args(OWN_ID, Visitor::Pc)));
        }
        if let Some(row) = snapshot.peers.iter().find(|row| row.peer.id == id) {
            return Err(CommandError::of(
                ErrorCode::Conflict,
                format!("that PC is already trusted as {}", quote(&row.peer.name)),
            )
            .with_args(entry_args(ALREADY_LISTED, Visitor::Pc)));
        }
        if let Some(row) = snapshot.phones.iter().find(|row| row.phone.id == id) {
            return Err(CommandError::of(
                ErrorCode::Conflict,
                format!(
                    "that ID is a phone's, already listed as {}",
                    quote(&row.phone.name)
                ),
            )
            .with_args(entry_args(ALREADY_LISTED, Visitor::Phone)));
        }
        if let Some(row) = snapshot
            .peers
            .iter()
            .find(|row| row.peer.name.to_lowercase() == name.to_lowercase())
        {
            return Err(CommandError::of(
                ErrorCode::Conflict,
                format!(
                    "the name {} is already used by PC {} — choose another name",
                    quote(&row.peer.name),
                    row.peer.id
                ),
            )
            .with_args(entry_args(NAME_TAKEN, Visitor::Pc)));
        }
    }
    Ok(TrustedPeer {
        id,
        name,
        address,
        permission: Permission::Mail,
    })
}

/// The PC and the change `peer.edit` names.
fn edit_of(
    args: PeerEditArgs,
    snapshot: &PeerSnapshot,
) -> Result<(PeerId, PeerEdit), CommandError> {
    let id = pick(snapshot, args.name.as_deref(), args.id.as_deref())?;
    let name = match args.new_name {
        Some(name) => {
            let name = name.trim().to_string();
            check_name(&name).map_err(|why| bad_value(Field::Name, format!("new_name: {why}")))?;
            Some(name)
        }
        None => None,
    };
    let address = match args.address.as_deref().map(str::trim) {
        None => None,
        Some("none") => Some(None),
        Some(text) => Some(Some(parse_address(text)?)),
    };
    if name.is_none() && address.is_none() {
        return Err(CommandError::invalid_argument(
            "nothing to change — give --new_name and / or --address (ip:port, or none to clear it)",
        ));
    }
    Ok((id, PeerEdit { name, address }))
}

/// The fields `peer.setNetwork` names, checked: each value's form, and the settings they make with the current ones against the link
///   adapter (merged again with the settings of the moment it is applied).
fn patch_of(
    args: PeerSetNetworkArgs,
    snapshot: &PeerSnapshot,
) -> Result<NetworkPatch, CommandError> {
    let mut patch = NetworkPatch {
        enabled: args.enabled,
        lan: args.lan,
        relay_on: args.relay_on,
        direct: args.direct,
        lookup_on: args.lookup_on,
        ..NetworkPatch::default()
    };
    if let Some(port) = args.port.as_deref().map(str::trim) {
        patch.port = Some(match port {
            "default" => None,
            text => match text.parse::<u16>() {
                Ok(port) if port != 0 => Some(port),
                _ => {
                    return Err(bad_value(
                        Field::Port,
                        "port: a UDP port from 1 to 65535, or default",
                    ))
                }
            },
        });
    }
    if let Some(relay) = args.relay.as_deref() {
        patch.relay = Some(
            Helper::parse(relay.trim())
                .map_err(|why| bad_value(Field::Relay, format!("relay: {why}")))?,
        );
    }
    if let Some(lookup) = args.address_lookup.as_deref() {
        patch.address_lookup =
            Some(Helper::parse(lookup.trim()).map_err(|why| {
                bad_value(Field::AddressLookup, format!("address_lookup: {why}"))
            })?);
    }
    if let Some(name) = args.lan_name.as_deref().map(str::trim) {
        patch.lan_name = Some(match name {
            "default" => None,
            name => {
                check_name(name)
                    .map_err(|why| bad_value(Field::LanName, format!("lan_name: {why}")))?;
                Some(name.to_string())
            }
        });
    }
    if patch.is_empty() {
        return Err(CommandError::invalid_argument(
            "nothing to change — give one or more of --enabled, --lan, --relay_on, --relay, --direct, --port, --lookup_on, --address_lookup, --lan_name",
        ));
    }
    // Without the settings of this moment (the list file could not be read) the question could show no true "from" — refused.
    let Some(current) = &snapshot.network else {
        let why = format!(
            "the current network settings are not known ({}) — nothing was recorded or changed; peer.list shows the state",
            snapshot.status
        );
        return Err(match snapshot.status.blocks() {
            true => blocked(&snapshot.status, why),
            false => CommandError::of(ErrorCode::Conflict, why),
        });
    };
    let merged = patch.applied_to(current);
    merged
        .check_for_endpoint(current)
        .map_err(|bad| bad_value(bad.field, format!("the link refuses that server: {bad}")))?;
    Ok(patch)
}

// ── peer.list ──

/// `reader`: a phone gets no open question and no word of one (ADR-0553 decision 4).
fn list(
    approvals: &Approvals,
    args: PeerListArgs,
    reader: Reader,
) -> Result<PeerListOk, CommandError> {
    let pending = match reader {
        Reader::App => approvals.pending(),
        Reader::Phone => Vec::new(),
    };
    let requests: Vec<PeerRequestRow> = pending.iter().map(request_row).collect();
    let Some(ops) = approvals.ops() else {
        return Ok(PeerListOk {
            state: "not_started".to_string(),
            retrying: false,
            reason: Some(NOT_RUNNING.to_string()),
            id: None,
            addresses: Vec::new(),
            network: None,
            name: None,
            endpoint: "off".to_string(),
            endpoint_error: None,
            endpoint_reason: None,
            pcs: Vec::new(),
            phone_access: false,
            phones: Vec::new(),
            knocks: Vec::new(),
            nearby: Vec::new(),
            requests,
            actions: Vec::new(),
        });
    };
    let snapshot = ops.snapshot();
    let only: Option<PeerId> = match (&args.name, &args.id) {
        (None, None) => None,
        (Some(_), Some(_)) => {
            return Err(CommandError::invalid_argument(
                "narrow to one PC with exactly one of --name or --id",
            ))
        }
        (Some(name), None) => Some(pick(&snapshot, Some(name), None)?),
        // An ID may name a trusted PC, a listed phone, or one of either kind that only knocked.
        (None, Some(id)) => {
            let id = parse_id(id)?;
            if !snapshot.peers.iter().any(|row| row.peer.id == id)
                && !snapshot.phones.iter().any(|row| row.phone.id == id)
                && !snapshot.knocks.iter().any(|knock| knock.id == id)
            {
                return Err(CommandError::not_found(format!(
                    "no trusted PC, no phone on the list and no refused PC or phone shown now has the ID {id}"
                )));
            }
            Some(id)
        }
    };
    let mut actions = actions(&snapshot, &pending, reader);
    actions.extend(phones::actions(&snapshot));
    let with_agents = args.agents.unwrap_or(true);
    let pcs = snapshot
        .peers
        .iter()
        .filter(|row| only.map_or(true, |id| row.peer.id == id))
        .map(|row| PeerPcRow {
            id: row.peer.id.to_text(),
            name: row.peer.name.clone(),
            address: row.peer.address.map(|a| a.to_string()),
            online: online_word(row.online).to_string(),
            warning: row.warning.map(warning_text),
            directory: directory_word(row).to_string(),
            agents: if with_agents {
                agent_rows(row)
            } else {
                Vec::new()
            },
            last_connected_ms: row.last_connected_ms,
            route: row.path.map(|path| path_word(path).to_string()),
            address_in_use: match row.path {
                Some(LinkPath::Direct(addr)) => Some(addr.to_string()),
                Some(LinkPath::Relay) | None => None,
            },
        })
        .collect();
    let knocks = snapshot
        .knocks
        .iter()
        .filter(|knock| only.map_or(true, |id| knock.id == id))
        .map(|knock| knock_row(&snapshot, knock))
        .collect();
    let phones = snapshot
        .phones
        .iter()
        .filter(|row| only.map_or(true, |id| row.phone.id == id))
        .map(phone_row)
        .collect();
    let nearby = snapshot
        .nearby
        .iter()
        .map(|pc| PeerNearbyRow {
            id: pc.id.to_text(),
            name: pc.name.clone(),
            addresses: pc.addrs.iter().map(SocketAddr::to_string).collect(),
            last_seen_ms: epoch_ms(pc.last_seen),
        })
        .collect();
    let (endpoint, endpoint_error) = endpoint_words(&snapshot.endpoint);
    let addresses = match &snapshot.endpoint {
        EndpointView::Up { addrs } => my_addresses(addrs, &cached_interface_ips()),
        _ => Vec::new(),
    };
    Ok(PeerListOk {
        state: state_word(&snapshot.status).to_string(),
        retrying: snapshot.retrying,
        reason: (snapshot.status != PeerStatus::Ready).then(|| snapshot.status.to_string()),
        id: snapshot.id.map(|id| id.to_text()),
        addresses,
        network: snapshot.network.as_ref().map(|network| PeerNetworkRow {
            enabled: network.enabled,
            lan: network.lan,
            relay_on: network.relay_on,
            relay: helper_word(&network.relay),
            direct: network.direct,
            port: network.port,
            listen_port: network.fixed_port(LinkSettings::dev_build()),
            lookup_on: network.lookup_on,
            address_lookup: helper_word(&network.address_lookup),
            // A stored name that breaks the name rules (a hand-edited file) is not shown — it is not the one in use either.
            lan_name: network
                .lan_name
                .clone()
                .filter(|name| check_name(name).is_ok()),
        }),
        name: snapshot.name.clone(),
        endpoint: endpoint.to_string(),
        endpoint_error,
        endpoint_reason: endpoint_reason(&snapshot.endpoint),
        pcs,
        phone_access: access(&snapshot),
        phones,
        knocks,
        nearby,
        requests,
        actions,
    })
}

fn access(snapshot: &PeerSnapshot) -> bool {
    snapshot
        .network
        .as_ref()
        .is_some_and(|network| network.phones_may_link())
}

fn endpoint_words(endpoint: &EndpointView) -> (&'static str, Option<String>) {
    match endpoint {
        EndpointView::Off => ("off", None),
        EndpointView::Up { .. } => ("up", None),
        EndpointView::Error(e) => ("error", Some(endpoint_error_text(e))),
    }
}

/// What an endpoint error comes down to, where the types say it.
// ADR-0586 decision 4
fn endpoint_reason(endpoint: &EndpointView) -> Option<PeerEndpointReason> {
    match endpoint {
        EndpointView::Error(EndpointError::HelperRefused(bad)) => Some(PeerEndpointReason {
            reason: "bad_server".to_string(),
            field: Some(bad.field.word().to_string()),
            port: None,
        }),
        EndpointView::Error(EndpointError::Bind(failure)) => {
            failure.port_in_use.map(|port| PeerEndpointReason {
                reason: "port_in_use".to_string(),
                field: None,
                port: Some(port),
            })
        }
        EndpointView::Off | EndpointView::Up { .. } => None,
    }
}

fn knock_row(snapshot: &PeerSnapshot, knock: &Knock) -> PeerKnockRow {
    PeerKnockRow {
        kind: knock.visitor.word().to_string(),
        id: knock.id.to_text(),
        // ADR-0552 decision 4: a phone's row has its kind and its ID — a name comes from the person who adds it.
        name: match knock.visitor {
            Visitor::Pc => snapshot
                .nearby
                .iter()
                .find(|pc| pc.id == knock.id)
                .and_then(|pc| pc.name.clone()),
            Visitor::Phone => None,
        },
        count: knock.count,
        last_at_ms: epoch_ms(knock.last_at),
    }
}

fn phone_row(row: &PhoneRow) -> PeerPhoneRow {
    PeerPhoneRow {
        id: row.phone.id.to_text(),
        name: row.phone.name.clone(),
        connected: row.connected,
        last_connected_ms: row.last_connected_ms,
    }
}

/// ADR-0391: a copy is kept while its PC is offline (`disconnected`); no copy this run = `unknown`.
fn directory_word(row: &PeerRow) -> &'static str {
    match (&row.agents, row.online) {
        (None, _) => "unknown",
        (Some(_), Online::Online) => "connected",
        (Some(_), _) => "disconnected",
    }
}

/// The PC's agents sorted by name (the copy keeps that order).
fn agent_rows(row: &PeerRow) -> Vec<PeerAgentRow> {
    row.agents
        .iter()
        .flatten()
        .map(|agent| PeerAgentRow {
            name: agent.name.clone(),
            id: agent.id.clone(),
            state: match agent.state {
                AgentState::Live => "live",
                AgentState::Sleeping => "sleeping",
            }
            .to_string(),
        })
        .collect()
}

/// At most this many agent rows per PC go to the app; the rest is counted (`omitted`). Not measured: a row is a few hundred bytes at
///   most, so many PCs stay far under the 16 MiB frame.
// ADR-0550
const APP_AGENT_ROWS: usize = 200;

/// The app's view of the peer area (ADR-0394): `peer.list --agents false` without a filter, as the protocol's [`PeerState`] the shell
///   relays to the app (the PC connection tab and main's approval popup) — the same words and fields, so the app reads one shape from
///   both. Also the seam's listener for the app route. ★No agent rows in the state★ (each PC's `directory` word stays): every PC's rows in
///   every push could grow one frame past the shell's message cap — then the peer state and the approvals would stop reaching the app.
///   The rows go in a message of their own ([`PeerAgents`], bounded by [`APP_AGENT_ROWS`]).
// ADR-0394, ADR-0550
pub(crate) struct AppPeerState {
    approvals: Arc<Approvals>,
}

impl AppPeerState {
    pub(crate) fn new(approvals: Arc<Approvals>) -> Self {
        Self { approvals }
    }
}

impl crate::peer_state::PeerStateSource for AppPeerState {
    fn state(&self, reader: Reader) -> PeerState {
        // ADR-0389 d3: `list` directly, never `PeerCommands::call` — `call` makes this PC's identity on first need, and a push to the app
        //   must not (the shell's `daemon_client::peer_cache` relies on it, so app start makes no ID).
        match list(
            &self.approvals,
            PeerListArgs {
                name: None,
                id: None,
                agents: Some(false),
            },
            reader,
        ) {
            Ok(ok) => app_state(ok),
            // Unreachable without a filter; still a state the app can show, never a silent gap.
            Err(e) => PeerState {
                state: "unavailable".to_string(),
                retrying: false,
                reason: Some(e.to_string()),
                id: None,
                addresses: Vec::new(),
                network: None,
                name: None,
                endpoint: "off".to_string(),
                endpoint_error: None,
                endpoint_reason: None,
                pcs: Vec::new(),
                knocks: Vec::new(),
                phone_access: false,
                phones: Vec::new(),
                nearby: Vec::new(),
                requests: Vec::new(),
                actions: Vec::new(),
            },
        }
    }

    fn agents(&self) -> Option<PeerAgents> {
        // The peer link still loads (or never came up): which PCs are listed is not known, which is not "none".
        let ops = self.approvals.ops()?;
        let pcs = ops
            .snapshot()
            .peers
            .iter()
            .map(|row| {
                let mut agents = app_agents(agent_rows(row));
                let omitted = agents.len().saturating_sub(APP_AGENT_ROWS);
                agents.truncate(APP_AGENT_ROWS);
                PeerAgentsPc {
                    id: row.peer.id.to_text(),
                    agents,
                    omitted: u32::try_from(omitted).unwrap_or(u32::MAX),
                }
            })
            .collect();
        Some(PeerAgents { pcs })
    }

    fn route_changed(&self) {
        self.approvals.route_changed();
    }
}

fn app_agents(rows: Vec<PeerAgentRow>) -> Vec<PeerStateAgent> {
    rows.into_iter()
        .map(|agent| PeerStateAgent {
            name: agent.name,
            id: agent.id,
            state: agent.state,
        })
        .collect()
}

/// `peer.list`'s answer as the protocol type — field for field (a test holds the two serializations equal).
fn app_state(ok: PeerListOk) -> PeerState {
    PeerState {
        state: ok.state,
        retrying: ok.retrying,
        reason: ok.reason,
        id: ok.id,
        addresses: ok.addresses,
        network: ok.network.map(|n| PeerStateNetwork {
            enabled: n.enabled,
            lan: n.lan,
            relay_on: n.relay_on,
            relay: n.relay,
            direct: n.direct,
            port: n.port,
            listen_port: n.listen_port,
            lookup_on: n.lookup_on,
            address_lookup: n.address_lookup,
            lan_name: n.lan_name,
        }),
        name: ok.name,
        endpoint: ok.endpoint,
        endpoint_error: ok.endpoint_error,
        endpoint_reason: ok.endpoint_reason.map(|r| PeerStateEndpointReason {
            reason: r.reason,
            field: r.field,
            port: r.port,
        }),
        pcs: ok
            .pcs
            .into_iter()
            .map(|pc| PeerStatePc {
                id: pc.id,
                name: pc.name,
                address: pc.address,
                online: pc.online,
                warning: pc.warning,
                directory: pc.directory,
                agents: app_agents(pc.agents),
                last_connected_ms: pc.last_connected_ms,
                route: pc.route,
                address_in_use: pc.address_in_use,
            })
            .collect(),
        knocks: ok
            .knocks
            .into_iter()
            .map(|k| PeerStateKnock {
                kind: k.kind,
                id: k.id,
                name: k.name,
                count: k.count,
                last_at_ms: k.last_at_ms,
            })
            .collect(),
        phone_access: ok.phone_access,
        phones: ok
            .phones
            .into_iter()
            .map(|phone| PeerStatePhone {
                id: phone.id,
                name: phone.name,
                connected: phone.connected,
                last_connected_ms: phone.last_connected_ms,
            })
            .collect(),
        nearby: ok
            .nearby
            .into_iter()
            .map(|pc| PeerStateNearby {
                id: pc.id,
                name: pc.name,
                addresses: pc.addresses,
                last_seen_ms: pc.last_seen_ms,
            })
            .collect(),
        requests: ok
            .requests
            .into_iter()
            .map(|r| PeerStateRequest {
                request: r.request,
                kind: r.kind,
                summary: r.summary,
                agent_id: r.agent_id,
                agent_name: r.agent_name,
                origin: r.origin,
                asked_at_ms: r.asked_at_ms,
                expires_in_s: r.expires_in_s,
                title: r.title,
                heading: r.heading,
                lines: r.lines,
                popup: r.popup,
                title_text: r.title_text,
                changes: r
                    .changes
                    .into_iter()
                    .map(|c| PeerStateChange {
                        label: c.label,
                        from: c.from,
                        to: c.to,
                    })
                    .collect(),
                consequence: r.consequence,
                notes: r.notes,
                details: r
                    .details
                    .into_iter()
                    .map(|d| PeerStateDetail {
                        label: d.label,
                        value: d.value,
                    })
                    .collect(),
                compare_id: r.compare_id,
                put_off: r.put_off,
                waits_for_ready: r.waits_for_ready,
                presentation: r.presentation,
                takes_yes: r.takes_yes,
            })
            .collect(),
        actions: ok.actions,
    }
}

fn request_row(row: &PendingRow) -> PeerRequestRow {
    let wording = &row.wording;
    PeerRequestRow {
        request: row.id.clone(),
        kind: row.kind.word().to_string(),
        summary: row.summary.clone(),
        agent_id: row.agent.as_ref().map(|agent| agent.id.clone()),
        // ADR-0394 d6: outside strings leave the daemon quoted, visible and bounded, as the dialog shows them — a name cannot read as a
        //   sentence of Engram's own.
        agent_name: row
            .agent
            .as_ref()
            .and_then(|agent| agent.name.as_deref())
            .map(quote),
        origin: row.origin.as_deref().map(quote),
        asked_at_ms: epoch_ms(row.asked_at),
        expires_in_s: row.expires_in.map(|left| left.as_secs()),
        title: row.text.title.clone(),
        heading: row.text.heading.clone(),
        lines: row.text.body.split('\n').map(str::to_string).collect(),
        popup: row.popup,
        title_text: Some(wording.title.clone()),
        changes: wording
            .changes
            .iter()
            .map(|change| PeerChangeRow {
                label: change.label.to_string(),
                from: change.from.clone(),
                to: change.to.clone(),
            })
            .collect(),
        consequence: Some(wording.consequence.clone()),
        notes: wording.notes(),
        details: wording
            .details
            .iter()
            .map(|detail| PeerDetailRow {
                label: detail.label.to_string(),
                value: detail.value.clone(),
            })
            .collect(),
        compare_id: wording.compare_id.clone(),
        put_off: row.put_off.map(|put_off| {
            match put_off {
                PutOff::Later => "later",
                PutOff::Run => "run",
            }
            .to_string()
        }),
        waits_for_ready: row.waits_for_ready,
        presentation: Some(row.presentation),
        takes_yes: wording.takes_yes(),
    }
}

/// Every state of the link between PCs that needs a human, with what to do ([`phones::actions`] has the phones'). A question the user put off
///   is said to be put off, not pointed at. A phone hears of no question: it is not connected in a state that raises one.
fn actions(snapshot: &PeerSnapshot, pending: &[PendingRow], reader: Reader) -> Vec<String> {
    let waiting = |kind: Kind| {
        pending
            .iter()
            .find(|row| row.kind == kind)
            .map(|row| (row.id.clone(), row.put_off, row.wording.takes_yes()))
    };
    let mut out = Vec::new();
    match &snapshot.status {
        PeerStatus::AdoptOrFresh { .. }
        | PeerStatus::ListChangedOutside
        | PeerStatus::ListCorrupt(_)
            if reader == Reader::Phone => {}
        PeerStatus::KeyUnreadable(_) => out.push("this PC's identity key cannot be used — a human makes a new one with peer.regenerateKey (every other PC must pair again)".to_string()),
        PeerStatus::AdoptOrFresh { .. } => out.push(match waiting(Kind::Adopt) {
            Some((id, put_off, takes_yes)) => {
                let answers = match takes_yes {
                    true => format!("this account's identity was found under another machine id — a human answers request {id}: adopt it (peer.approve), or start fresh (peer.approve --start_fresh true)"),
                    false => format!("this account's identity was found under another machine id, but it cannot be adopted now (the request's notes say why) — a human waits, or answers request {id} by starting fresh (peer.approve --start_fresh true)"),
                };
                match put_off {
                    Some(_) => format!("{answers}; {NOT_ASKED_AGAIN}"),
                    None => answers,
                }
            }
            None => "this account's identity was found under another machine id — the user's answer is being applied, or the question is about to be asked".to_string(),
        }),
        PeerStatus::ListChangedOutside | PeerStatus::ListCorrupt(_) => out.push(match waiting(Kind::AcceptList) {
            Some((id, None, _)) => format!("peer links stay off until a human accepts the trusted list — request {id}, in the app (its popup, or Settings › PC connection; the dialog only points there)"),
            Some((id, Some(PutOff::Later), _)) => format!("peer links stay off until a human accepts the trusted list — the user put the question off (request {id}, still in the app's settings); it comes back after about 10 minutes"),
            Some((id, Some(PutOff::Run), _)) => format!("peer links stay off until a human accepts the trusted list — request {id}, in the app's settings; {NOT_ASKED_AGAIN}"),
            None => "peer links stay off until a human accepts the trusted list — the user's answer is being applied, or the question is about to be asked".to_string(),
        }),
        PeerStatus::IdentityInUse => out.push("another Engram copy on this PC uses this identity — stop that copy; this one retries by itself".to_string()),
        PeerStatus::ListRefused(_) => out.push("the trusted list file cannot be written (reason) — fix or move it; peer changes answer CONFLICT until then".to_string()),
        _ => {}
    }
    match &snapshot.endpoint {
        EndpointView::Error(EndpointError::HelperRefused(_)) => out.push("a stored relay or address-lookup URL is refused — a human changes it with peer.setNetwork".to_string()),
        EndpointView::Error(EndpointError::Bind(failure)) if failure.port_in_use.is_some() => out.push("another program holds the listen port — retried every minute; peer.setNetwork --port changes it".to_string()),
        EndpointView::Error(EndpointError::Bind(_)) => out.push("the listen port cannot be bound (in use?) — retried every minute; peer.setNetwork --port changes it".to_string()),
        _ => {}
    }
    for row in &snapshot.peers {
        if row.warning.is_some() {
            out.push(format!(
                "PC {} sees this PC's identity running twice — look for a second running copy of Engram with this identity (a copied data folder, a cloned VM); if there is none, peer.regenerateKey makes a new one (every other PC must pair again)",
                quote(&row.peer.name)
            ));
        }
    }
    if snapshot
        .knocks
        .iter()
        .any(|knock| knock.visitor == Visitor::Pc)
    {
        out.push("PCs not on the trusted list tried to link (knocks) — a human pairs one only after its owner confirms its ID another way; an unknown ID is not a reason to add it (peer.ignore --id hides one until the daemon restarts)".to_string());
    }
    let of_agents = || pending.iter().filter(|row| row.agent.is_some());
    let not_asked = of_agents().filter(|row| row.waits_for_ready).count();
    let asked = of_agents().count() - not_asked;
    if asked > 0 {
        out.push(format!(
            "{asked} request(s) from agents wait for a human's answer (the app or the dialog) — agents cannot answer them"
        ));
    }
    if not_asked > 0 {
        out.push(format!(
            "{not_asked} request(s) from agents are not shown to the user yet — the state blocks them; the app or the dialog asks once it is ready"
        ));
    }
    out
}

/// What a question put off for the run adds to an action.
const NOT_ASKED_AGAIN: &str =
    "the user put the question off for this run, so nothing asks it again until the daemon restarts";

fn state_word(status: &PeerStatus) -> &'static str {
    match status {
        PeerStatus::Ready => "ready",
        PeerStatus::NoIdentityYet => "no_identity",
        PeerStatus::KeyUnreadable(_) => "key_unreadable",
        PeerStatus::KeyTransient(_) => "key_transient",
        PeerStatus::AdoptOrFresh { .. } => "adopt_or_fresh",
        PeerStatus::IdentityInUse => "identity_in_use",
        PeerStatus::ListRefused(_) => "list_refused",
        PeerStatus::ListChangedOutside => "list_changed_outside",
        PeerStatus::ListCorrupt(_) => "list_corrupt",
        PeerStatus::Unavailable(_) => "unavailable",
    }
}

fn path_word(path: LinkPath) -> &'static str {
    match path {
        LinkPath::Direct(_) => "direct",
        LinkPath::Relay => "relay",
    }
}

fn online_word(online: Online) -> &'static str {
    match online {
        Online::Online => "online",
        Online::Offline => "offline",
        Online::Refused => "refused",
        Online::VersionMismatch => "version_mismatch",
        Online::DuplicateIdentity => "duplicate_identity",
        Online::EndpointError => "endpoint_error",
    }
}

fn warning_text(warning: Warning) -> String {
    let what = match warning.kind {
        DuplicateKind::Duplicate => "duplicate identity — two running copies of this PC's identity",
        DuplicateKind::Suspected => {
            "suspected duplicate identity — this PC's link to it keeps being replaced"
        }
    };
    if warning.reported {
        format!("{what} (reported by that PC)")
    } else {
        what.to_string()
    }
}

fn endpoint_error_text(error: &EndpointError) -> String {
    match error {
        EndpointError::HelperRefused(why) => {
            format!("a stored helper server URL is refused: {why}")
        }
        EndpointError::Bind(failure) => {
            format!("could not bind the listen port: {}", failure.why)
        }
    }
}

fn helper_word(helper: &Helper) -> String {
    match helper {
        Helper::Default => "default".to_string(),
        Helper::Url(url) => url.clone(),
    }
}

fn epoch_ms(at: std::time::SystemTime) -> i64 {
    at.duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests;
