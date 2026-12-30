//! The trusted list and network settings — `peers.<account>.<machine>.json` in the daemon state folder — and its file rules.
//!
//! The file is `{version, mac, body}`: `body` = the list serialized as a JSON string, `mac` = its MAC under this account's identity key
//!   ([`super::mac`]) as 64 hex digits. ★The MAC is over the exact stored bytes of `body`★ — the body is never re-serialized before it is
//!   checked. The file follows base `file`'s rules (version key, cap, a newer version or a failed read = refuse to write, corrupt = set
//!   aside on the first write, the overwrite decision made again right before every write); a body that does not parse or breaks an
//!   entry rule is corrupt. Whether the MAC matches is not a file rule — the state decides what a mismatch means.
//!
//! Entry rules ([`check_entries`]): IDs unique — ★over the PCs and the phones together, so a key is in one of the two lists only★; names
//!   required, unique ignoring case within their list, no `@`, no whitespace or control characters (a phone's may have plain spaces inside); `permission` = `mail` only; a direct
//!   address has a non-zero port. Our own ID is refused by the state on add (it is not known here).

// ADR-0291, ADR-0389, ADR-0552

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::Path;

use engram_dashboard_base::file::{self, Claim, Loaded, Parsed, Refused, SaveError, Spec};
use engram_dashboard_base::text::hex_lower;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::gate::Visitor;
use super::id::{decode_hex32, PeerId};
use super::runtime::LinkSettings;
use crate::file_hooks::OS_HOOKS;

/// Default UDP listen port while `network.port` is absent — release builds.
pub(crate) const RELEASE_DEFAULT_PORT: u16 = 47_120;
/// Default UDP listen port for dev builds (data root `.engram-dev`) — differs from release so both daemons run on one PC.
pub(crate) const DEV_DEFAULT_PORT: u16 = 47_121;
/// Longest PC name, in bytes (the remote agent-name bound).
pub(crate) const MAX_NAME_BYTES: usize = 256;
/// Longest DNS host name and label, in characters.
const MAX_HOST_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;
/// Longest helper-server URL, in bytes.
const MAX_URL_BYTES: usize = 2048;

const FILE_VERSION: u64 = 1;
const VERSION_KEY: &str = "version";
const MAC_KEY: &str = "mac";
const BODY_KEY: &str = "body";

// ADR-0291 R1–R7: version key · cap · shape check inside `parse`.
pub(crate) const SPEC: Spec = Spec {
    version_key: VERSION_KEY,
    current: FILE_VERSION,
    cap: 1 << 20,
    shape,
};

/// A field whose own rule can refuse a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Relay,
    AddressLookup,
    Port,
    LanName,
    /// A PC's or a phone's.
    Name,
    /// A PC's direct address.
    Address,
}

impl Field {
    /// The `field` word of a refusal and of `endpoint_reason`.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::Relay => "relay",
            Self::AddressLookup => "address_lookup",
            Self::Port => "port",
            Self::LanName => "lan_name",
            Self::Name => "name",
            Self::Address => "address",
        }
    }
}

/// A value its field's own rule refuses, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BadValue {
    pub(crate) field: Field,
    pub(crate) why: String,
}

impl BadValue {
    pub(crate) fn new(field: Field, why: impl Into<String>) -> Self {
        Self {
            field,
            why: why.into(),
        }
    }
}

impl fmt::Display for BadValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

/// Why a change to the list or the settings is refused. ★A reader words it by the variant, never by the text★ (`commands.rs` `refused`).
// ADR-0586 decision 4
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Invalid {
    BadValue(BadValue),
    /// Another entry of that list has the name.
    NameTaken {
        kind: Visitor,
        why: String,
    },
    /// The ID is on the list already, as an entry of this kind.
    AlreadyListed {
        kind: Visitor,
        why: String,
    },
    /// This PC's own ID, given for an entry of this kind.
    OwnId(Visitor),
    Other(String),
}

impl From<BadValue> for Invalid {
    fn from(bad: BadValue) -> Self {
        Self::BadValue(bad)
    }
}

impl fmt::Display for Invalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadValue(bad) => bad.fmt(f),
            Self::NameTaken { why, .. } | Self::AlreadyListed { why, .. } | Self::Other(why) => {
                f.write_str(why)
            }
            Self::OwnId(_) => f.write_str("that is this PC's own ID"),
        }
    }
}

/// The list: the PCs, the phones and the network settings with both switches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredList", into = "StoredList")]
pub(crate) struct TrustedList {
    pub(crate) peers: Vec<TrustedPeer>,
    pub(crate) phones: Vec<TrustedPhone>,
    pub(crate) network: NetworkSettings,
}

/// [`TrustedList`] as stored in `body`: the phones and their switch stand beside `peers`, the switch not among the network settings, which it
///   belongs to in memory ([`NetworkSettings::phone_access`]). A later group record goes here as another top-level key.
#[derive(Clone, Default, Serialize, Deserialize)]
struct StoredList {
    #[serde(default)]
    peers: Vec<TrustedPeer>,
    #[serde(default)]
    phones: Vec<TrustedPhone>,
    #[serde(default)]
    phone_access: bool,
    #[serde(default)]
    network: NetworkSettings,
}

impl From<StoredList> for TrustedList {
    fn from(stored: StoredList) -> Self {
        Self {
            peers: stored.peers,
            phones: stored.phones,
            network: NetworkSettings {
                phone_access: stored.phone_access,
                ..stored.network
            },
        }
    }
}

impl From<TrustedList> for StoredList {
    fn from(list: TrustedList) -> Self {
        Self {
            peers: list.peers,
            phones: list.phones,
            phone_access: list.network.phone_access,
            network: list.network,
        }
    }
}

/// One trusted PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrustedPeer {
    pub(crate) id: PeerId,
    /// My label for that PC — the `name@pc` suffix.
    pub(crate) name: String,
    /// A direct `ip:port` to try besides relay and lookup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) address: Option<SocketAddr>,
    pub(crate) permission: Permission,
}

/// One phone that may connect as a client of this daemon. ★It then equals the PC's account★ (ADR-0552) — hence a list of its own, not a
///   permission of a [`TrustedPeer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TrustedPhone {
    pub(crate) id: PeerId,
    /// What the person at the PC calls it.
    pub(crate) name: String,
}

/// What a trusted PC may do here. Only `mail` exists in this version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Permission {
    Mail,
}

/// How this PC reaches others. ★Every switch is off by default★ — the two that say who may link, `enabled` (PCs) and `phone_access`, and
///   the four connection methods both share. A method switched off keeps its value (relay URL, port, lookup URL), used again when it is
///   switched back on.
///
/// ★Three questions, each reader asks its own★: [`NetworkSettings::endpoint_runs`] · [`NetworkSettings::pcs_may_link`] ·
///   [`NetworkSettings::phones_may_link`]. One switch on keeps the endpoint up for its own kind only.
// ADR-0463, ADR-0552
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NetworkSettings {
    /// Connect with other PCs.
    #[serde(default)]
    pub(crate) enabled: bool,
    /// Allow phones to connect — stored beside the phones ([`StoredList`]).
    #[serde(skip)]
    pub(crate) phone_access: bool,
    /// Local network: announce this PC (and its LAN name) and find nearby PCs by mDNS.
    #[serde(default)]
    pub(crate) lan: bool,
    #[serde(default)]
    pub(crate) relay_on: bool,
    #[serde(default)]
    pub(crate) relay: Helper,
    /// External direct connection: listen on the fixed port ([`NetworkSettings::listen_port`]) and dial each PC's typed address.
    #[serde(default)]
    pub(crate) direct: bool,
    /// The fixed UDP listen port; absent = the build's default ([`NetworkSettings::fixed_port`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) port: Option<u16>,
    #[serde(default)]
    pub(crate) lookup_on: bool,
    #[serde(default)]
    pub(crate) address_lookup: Helper,
    /// This PC's name on the same network; absent = the computer name ([`lan_name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) lan_name: Option<String>,
}

impl NetworkSettings {
    /// At least one connection method is on.
    pub(crate) fn any_method(&self) -> bool {
        self.lan || self.relay_on || self.direct || self.lookup_on
    }

    /// PCs or phones may link.
    fn any_switch(&self) -> bool {
        self.enabled || self.phone_access
    }

    /// Does the endpoint run with these settings (the peer state must also be ready)? With every method off nothing could reach it, so
    ///   nothing runs.
    // ADR-0463 decision 1, ADR-0552 decision 5
    pub(crate) fn endpoint_runs(&self) -> bool {
        self.any_switch() && self.any_method()
    }

    /// May other PCs link, and does this PC dial them? Says nothing about the methods.
    pub(crate) fn pcs_may_link(&self) -> bool {
        self.enabled
    }

    /// May the listed phones connect? Says nothing about the methods.
    pub(crate) fn phones_may_link(&self) -> bool {
        self.phone_access
    }

    /// The port External direct listens on — `port` if set, else the build's default (`dev` = the `.engram-dev` data root).
    pub(crate) fn fixed_port(&self, dev: bool) -> u16 {
        self.port.unwrap_or(if dev {
            DEV_DEFAULT_PORT
        } else {
            RELEASE_DEFAULT_PORT
        })
    }

    /// The port the endpoint binds: the fixed one only while External direct is on, else 0 (the OS picks one).
    // ADR-0463 decision 3
    pub(crate) fn listen_port(&self, dev: bool) -> u16 {
        if self.direct {
            self.fixed_port(dev)
        } else {
            0
        }
    }

    /// The relay the endpoint uses — `None` while its method is off (the kept value is not used).
    pub(crate) fn active_relay(&self) -> Option<&Helper> {
        self.relay_on.then_some(&self.relay)
    }

    /// The lookup server the endpoint uses — `None` while its method is off.
    pub(crate) fn active_lookup(&self) -> Option<&Helper> {
        self.lookup_on.then_some(&self.address_lookup)
    }

    /// What the endpoint reaches out with — nothing while both switches are off; else of each method on, the name it announces ([`lan_name`] with
    ///   `computer` and `id` — the effective name, not the stored choice), the server it contacts or the port it opens.
    pub(crate) fn exposure(&self, computer: Option<&str>, id: Option<PeerId>) -> Exposure {
        if !self.any_switch() {
            return Exposure::default();
        }
        Exposure {
            lan: self.lan.then(|| lan_name(self, computer, id)),
            relay: self.active_relay().cloned(),
            direct: self
                .direct
                .then(|| self.fixed_port(LinkSettings::dev_build())),
            lookup: self.active_lookup().cloned(),
        }
    }

    /// The form rules a stored file is read by (the URLs' own form is [`Helper::parse`]'s, at deserialization). The LAN name is not
    ///   checked here — a stored name that breaks [`check_name`] is ignored where it is used ([`lan_name`]), so it cannot turn the
    ///   list corrupt.
    fn check(&self) -> Result<(), BadValue> {
        if self.port == Some(0) {
            return Err(BadValue::new(Field::Port, "the listen port must not be 0"));
        }
        Ok(())
    }

    /// The helper URLs these settings would write over `before`, through the link adapter's own parse for each role (transport
    ///   `iroh::check_relay_url` / `check_lookup_url`): each one the endpoint will use (a switch and its method on), and each one this
    ///   write changes. An unchanged URL the endpoint will not use is not checked, so a stored one the adapter refuses never blocks a
    ///   change that leaves it unused — its method off or both switches off. Nor does one block PCs from being switched off while phones keep
    ///   the endpoint up.
    ///   ★Run on writes, not on load★: a later adapter or `url` upgrade that parses more strictly must not turn a stored list corrupt
    ///   (peers dropped, settings reset) — the store calls it when the settings change, and the endpoint build is where a stored setting
    ///   the adapter refuses shows up (an endpoint error).
    pub(crate) fn check_for_endpoint(&self, before: &NetworkSettings) -> Result<(), BadValue> {
        let only_pcs_off = NetworkSettings {
            enabled: false,
            ..before.clone()
        };
        if before.enabled && *self == only_pcs_off {
            return Ok(());
        }
        let runs = self.any_switch();
        let relay = ((runs && self.relay_on) || self.relay != before.relay).then_some(&self.relay);
        let lookup = ((runs && self.lookup_on) || self.address_lookup != before.address_lookup)
            .then_some(&self.address_lookup);
        check_helpers(relay, lookup)
    }
}

/// The relay and lookup URLs given through the link adapter's own parse for each role.
pub(crate) fn check_helpers(
    relay: Option<&Helper>,
    lookup: Option<&Helper>,
) -> Result<(), BadValue> {
    if let Some(Helper::Url(url)) = relay {
        engram_dashboard_transport::iroh::check_relay_url(url)
            .map_err(|why| BadValue::new(Field::Relay, why))?;
    }
    if let Some(Helper::Url(url)) = lookup {
        engram_dashboard_transport::iroh::check_lookup_url(url)
            .map_err(|why| BadValue::new(Field::AddressLookup, why))?;
    }
    Ok(())
}

/// [`NetworkSettings::exposure`] — the methods that run and what each contacts or opens.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Exposure {
    /// The name announced, while Local network is on — `None` inside only while there is no ID yet ([`lan_name`]).
    pub(crate) lan: Option<Option<String>>,
    /// The relay server, while relay is on.
    pub(crate) relay: Option<Helper>,
    /// The port it listens on — the effective one (`port`, else the build's default) — while External direct is on.
    pub(crate) direct: Option<u16>,
    /// The lookup server, while lookup is on.
    pub(crate) lookup: Option<Helper>,
}

/// What this PC's LAN name falls back to ([`lan_name`]) when a request was asked and when it is applied: the computer name (read once per
///   run) and this PC's ID at each moment — a new key in between changes the name `PC-` + the ID end.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NameBasis<'a> {
    pub(crate) computer: Option<&'a str>,
    pub(crate) asked_id: Option<PeerId>,
    pub(crate) now_id: Option<PeerId>,
}

/// An approved network request makes nothing live that its question did not show: `asked` = the settings the question was written from,
///   `now` = the settings the approval is applied to, `names` = what the LAN name falls back to then and now (the name compared is the one
///   announced). What is compared is the exposure, the switches included ([`NetworkSettings::exposure`]):
///   - a request that turns the switch on now must have turned it on when asked (else the question listed nothing as starting — the switch
///     was on then and went off since), and must start the same methods with the same LAN name, servers and port;
///   - otherwise each method the request names — by its flag or by its value — that is live after approving must be live exactly as the
///     question showed it. A server, port or name asked for while its method or the switch was off, and turned on since, is refused.
///   Checked under the store lock in the same step as the write, so nothing moves in between.
// ADR-0394 decision 6: approving never starts a method or contacts a server the question did not show.
pub(crate) fn check_as_asked(
    patch: &NetworkPatch,
    asked: &NetworkSettings,
    now: &NetworkSettings,
    names: NameBasis<'_>,
) -> Result<(), String> {
    let next = patch.applied_to(now);
    let shown = patch
        .applied_to(asked)
        .exposure(names.computer, names.asked_id);
    let started = next.exposure(names.computer, names.now_id);
    if patch.turns_on(now) {
        if !patch.turns_on(asked) {
            return Err("connecting with other PCs was on when this request was asked and is off now, so approving would turn it on without the question having shown what starts — nothing was applied".to_string());
        }
        if shown != started {
            return Err("the connection methods, their servers, the port or the name on the local network changed after this request was asked, so turning on would start something the question did not show — nothing was applied".to_string());
        }
        return Ok(());
    }
    let moved = |named: bool, live: bool, same: bool| named && live && !same;
    if moved(
        patch.lan.is_some() || patch.lan_name.is_some(),
        started.lan.is_some(),
        shown.lan == started.lan,
    ) || moved(
        patch.relay_on.is_some() || patch.relay.is_some(),
        started.relay.is_some(),
        shown.relay == started.relay,
    ) || moved(
        patch.direct.is_some() || patch.port.is_some(),
        started.direct.is_some(),
        shown.direct == started.direct,
    ) || moved(
        patch.lookup_on.is_some() || patch.address_lookup.is_some(),
        started.lookup.is_some(),
        shown.lookup == started.lookup,
    ) {
        return Err("connecting with other PCs, a connection method this request changes, or its server, port or name on the local network changed after it was asked, so approving would put something into use that the question did not show as in use — nothing was applied".to_string());
    }
    Ok(())
}

/// The longest LAN name this PC announces and shows, in bytes — a display choice (iroh's own cap is 245).
pub(crate) const MAX_LAN_NAME_BYTES: usize = 63;

/// This PC's name on the same network: `lan_name` if it is a valid PC name, else the computer name with the characters a PC name may
///   not have dropped, else `PC-` + the ID end; cut to [`MAX_LAN_NAME_BYTES`] at a complete character. `None` only while there is no
///   ID yet.
// ADR-0465 decision 5: never empty.
pub(crate) fn lan_name(
    network: &NetworkSettings,
    computer: Option<&str>,
    id: Option<PeerId>,
) -> Option<String> {
    let chosen = network
        .lan_name
        .as_deref()
        .filter(|name| check_name(name).is_ok())
        .map(str::to_string)
        .or_else(|| {
            let cleaned: String = computer?
                .chars()
                .filter(|c| *c != '@' && !c.is_whitespace() && !c.is_control() && !is_invisible(*c))
                .collect();
            (!cleaned.is_empty()).then_some(cleaned)
        })
        .or_else(|| id.map(|id| format!("PC-{}", id.end())))?;
    Some(chosen[..chosen.floor_char_boundary(MAX_LAN_NAME_BYTES)].to_string())
}

/// The network fields a change names — `None` leaves that field as the settings have it when the change is applied. The store merges
///   it with the settings of that moment under its lock ([`super::store::PeerStore::patch_network`]), so two changes to different
///   fields never undo each other.
// ADR-0394 decision 6: a new field needs its own line in `approvals/text.rs` `network_changes` — this struct is all-`Option`, so a field
//   missing there compiles and the question silently leaves out a value it would write.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NetworkPatch {
    pub(crate) enabled: Option<bool>,
    /// Set by a person's `phone.setAccess` only — no agent's request carries it (ADR-0553 decision 5).
    pub(crate) phone_access: Option<bool>,
    pub(crate) lan: Option<bool>,
    pub(crate) relay_on: Option<bool>,
    pub(crate) relay: Option<Helper>,
    pub(crate) direct: Option<bool>,
    /// `Some(None)` = back to the build's default port.
    pub(crate) port: Option<Option<u16>>,
    pub(crate) lookup_on: Option<bool>,
    pub(crate) address_lookup: Option<Helper>,
    /// `Some(None)` = back to the computer name.
    pub(crate) lan_name: Option<Option<String>>,
}

impl NetworkPatch {
    pub(crate) fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Names only `enabled: true` — the turn-on request, asked with its own question (approvals `Kind::Enable`).
    pub(crate) fn is_enable_only(&self) -> bool {
        *self
            == Self {
                enabled: Some(true),
                ..Self::default()
            }
    }

    /// Turns connecting with other PCs on over `from` (it was off there).
    pub(crate) fn turns_on(&self, from: &NetworkSettings) -> bool {
        !from.enabled && self.enabled == Some(true)
    }

    /// Turns phone access on over `from` (it was off there).
    fn turns_phones_on(&self, from: &NetworkSettings) -> bool {
        !from.phone_access && self.phone_access == Some(true)
    }

    /// `base` with the named fields replaced — and Local network on when this turns one of the two switches on and does not name `lan`,
    ///   whatever methods are on. ★The one place of that rule★: the page, the CLI, an agent's request and its question all read the result here.
    // ADR-0548 decision 5
    pub(crate) fn applied_to(&self, base: &NetworkSettings) -> NetworkSettings {
        let mut network = base.clone();
        if let Some(enabled) = self.enabled {
            network.enabled = enabled;
        }
        if let Some(phone_access) = self.phone_access {
            network.phone_access = phone_access;
        }
        if let Some(lan) = self.lan {
            network.lan = lan;
        }
        if let Some(relay_on) = self.relay_on {
            network.relay_on = relay_on;
        }
        if let Some(relay) = &self.relay {
            network.relay = relay.clone();
        }
        if let Some(direct) = self.direct {
            network.direct = direct;
        }
        if let Some(port) = self.port {
            network.port = port;
        }
        if let Some(lookup_on) = self.lookup_on {
            network.lookup_on = lookup_on;
        }
        if let Some(lookup) = &self.address_lookup {
            network.address_lookup = lookup.clone();
        }
        if let Some(lan_name) = &self.lan_name {
            network.lan_name = lan_name.clone();
        }
        if (self.turns_on(base) || self.turns_phones_on(base)) && self.lan.is_none() {
            network.lan = true;
        }
        network
    }

    /// The fields this patch names.
    pub(crate) fn named(&self) -> Vec<&'static str> {
        let base = NetworkSettings::default();
        self.fields(&base, &base)
            .into_iter()
            .filter(|(_, named, _)| *named)
            .map(|(field, _, _)| field)
            .collect()
    }

    /// The named fields whose value in `now` differs from `then` — what changed under a patch between two moments.
    pub(crate) fn moved(&self, then: &NetworkSettings, now: &NetworkSettings) -> Vec<&'static str> {
        self.fields(then, now)
            .into_iter()
            .filter(|(_, named, moved)| *named && *moved)
            .map(|(field, _, _)| field)
            .collect()
    }

    /// Every field: its name, whether this patch names it, and whether it differs between `then` and `now`.
    fn fields(
        &self,
        then: &NetworkSettings,
        now: &NetworkSettings,
    ) -> [(&'static str, bool, bool); 10] {
        [
            (
                "enabled",
                self.enabled.is_some(),
                then.enabled != now.enabled,
            ),
            (
                "phone_access",
                self.phone_access.is_some(),
                then.phone_access != now.phone_access,
            ),
            ("lan", self.lan.is_some(), then.lan != now.lan),
            (
                "relay_on",
                self.relay_on.is_some(),
                then.relay_on != now.relay_on,
            ),
            ("relay", self.relay.is_some(), then.relay != now.relay),
            ("direct", self.direct.is_some(), then.direct != now.direct),
            ("port", self.port.is_some(), then.port != now.port),
            (
                "lookup_on",
                self.lookup_on.is_some(),
                then.lookup_on != now.lookup_on,
            ),
            (
                "address_lookup",
                self.address_lookup.is_some(),
                then.address_lookup != now.address_lookup,
            ),
            (
                "lan_name",
                self.lan_name.is_some(),
                then.lan_name != now.lan_name,
            ),
        ]
    }
}

/// A helper server choice (relay or address lookup), stored as `"default"` | a URL. Whether the role is on is its flag in
///   [`NetworkSettings`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) enum Helper {
    /// n0's public servers.
    #[default]
    Default,
    /// The user's own server.
    Url(String),
}

impl Helper {
    /// `"default"`, or an `http://` / `https://` URL with a real host ([`authority_ok`]), no whitespace or control characters, at most
    ///   2048 bytes.
    pub(crate) fn parse(text: &str) -> Result<Self, String> {
        if text == "default" {
            return Ok(Self::Default);
        }
        let rest = text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("http://"));
        let authority = rest.map(|rest| rest.split(['/', '?', '#']).next().unwrap_or(""));
        if text.len() > MAX_URL_BYTES
            || !authority.is_some_and(authority_ok)
            || text.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("a helper server is \"default\" or an http(s) URL (its method's own switch turns it off)".to_string());
        }
        Ok(Self::Url(text.to_string()))
    }
}

/// A URL authority this module takes: a host — a DNS name (dot-separated labels of ASCII letters, digits and `-`, no label empty or
///   starting or ending with `-`, the last label not a number), an IPv4 address in plain dotted four-part form, or an IPv6 address in
///   brackets — and an optional `:port` from 1 to 65535. No user info.
fn authority_ok(authority: &str) -> bool {
    let (host_ok, port) = if let Some(inner) = authority.strip_prefix('[') {
        match inner.split_once(']') {
            Some((v6, rest)) => (v6.parse::<std::net::Ipv6Addr>().is_ok(), rest),
            None => return false,
        }
    } else {
        let (host, port) = match authority.find(':') {
            Some(i) => (&authority[..i], &authority[i..]),
            None => (authority, ""),
        };
        // DNS limits: 253 characters in all, 63 per label (RFC 1035) — a longer host is no real host and would only swell a question.
        let labels_ok = !host.is_empty()
            && host.len() <= MAX_HOST_LEN
            && host.split('.').all(|label| {
                !label.is_empty()
                    && label.len() <= MAX_LABEL_LEN
                    && !label.starts_with('-')
                    && !label.ends_with('-')
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            });
        // A host whose last label is a number (decimal, or `0x` hex) is read as an IPv4 address by URL parsers, shorthand included
        //   (`0` → 0.0.0.0, `1.2.3` → 1.2.0.3); only the plain dotted four-part form is taken, so the host stored is the host used.
        let last = host.rsplit('.').next().unwrap_or("");
        let numeric_last = !last.is_empty()
            && (last.bytes().all(|b| b.is_ascii_digit())
                || last.len() >= 2
                    && last[..2].eq_ignore_ascii_case("0x")
                    && last[2..].bytes().all(|b| b.is_ascii_hexdigit()));
        let host_ok = if numeric_last {
            host.parse::<std::net::Ipv4Addr>().is_ok()
        } else {
            labels_ok
        };
        (host_ok, port)
    };
    let port_ok = match port {
        "" => true,
        p => p
            .strip_prefix(':')
            .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse::<u16>().ok())
            .is_some_and(|n| n != 0),
    };
    host_ok && port_ok
}

/// The stored form. A stored `"none"` (a development file of the shape before the method flags) reads as `Default` — the flag of its
///   method, absent in such a file, is off.
// ADR-0463 decision 2 · ADR-0398: no migration for an unshipped format — this one arm only.
impl TryFrom<String> for Helper {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        if text == "none" {
            return Ok(Helper::Default);
        }
        Helper::parse(&text)
    }
}

impl From<Helper> for String {
    fn from(helper: Helper) -> Self {
        match helper {
            Helper::Default => "default".to_string(),
            Helper::Url(url) => url,
        }
    }
}

/// A PC name: required, at most [`MAX_NAME_BYTES`] bytes, with no `@`, whitespace, control characters or invisible formatting
///   characters ([`is_invisible`]).
/// Mirrored by `src/slots/settings/pcLink/pcName.ts` (the PC connection tab checks a name before sending it); `pcName.test.ts` pins
///   this function and `MAX_NAME_BYTES` — change both sides together.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("a PC name is required".to_string());
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(format!("a PC name is at most {MAX_NAME_BYTES} bytes"));
    }
    if name.contains('@')
        || name
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || is_invisible(c))
    {
        return Err(
            "a PC name has no '@', spaces, control or invisible formatting characters".to_string(),
        );
    }
    Ok(())
}

/// A phone's name: a PC name's rules ([`check_name`]), but plain spaces may stand between its words ("Galaxy S24") — no mail address is made of it.
pub(crate) fn check_phone_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("a phone name is required".to_string());
    }
    if name.starts_with(' ') || name.ends_with(' ') {
        return Err("a phone name does not start or end with a space".to_string());
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(format!("a phone name is at most {MAX_NAME_BYTES} bytes"));
    }
    check_name(&name.replace(' ', "")).map_err(|_| {
        "a phone name has no '@', no white space but plain spaces, and no control or invisible formatting characters".to_string()
    })
}

/// Invisible characters: Unicode general category Cf (format — zero-width, bidi controls, soft hyphen, tags …) together with the
///   Default_Ignorable_Code_Point property (variation selectors, Hangul fillers, Mongolian free variation selectors …). Two names that
///   look the same could otherwise pass the uniqueness check. Ranges merged from Unicode 16.0 (`DerivedCoreProperties.txt` and Python
///   `unicodedata` 16.0).
/// Mirrored by `src/slots/settings/pcLink/pcName.ts` (`INVISIBLE`); `pcName.test.ts` pins this function — change both sides together.
pub(crate) fn is_invisible(c: char) -> bool {
    const INVISIBLE: &[(u32, u32)] = &[
        (0x00AD, 0x00AD),
        (0x034F, 0x034F),
        (0x0600, 0x0605),
        (0x061C, 0x061C),
        (0x06DD, 0x06DD),
        (0x070F, 0x070F),
        (0x0890, 0x0891),
        (0x08E2, 0x08E2),
        (0x115F, 0x1160),
        (0x17B4, 0x17B5),
        (0x180B, 0x180F),
        (0x200B, 0x200F),
        (0x202A, 0x202E),
        (0x2060, 0x206F),
        (0x3164, 0x3164),
        (0xFE00, 0xFE0F),
        (0xFEFF, 0xFEFF),
        (0xFFA0, 0xFFA0),
        (0xFFF0, 0xFFFB),
        (0x110BD, 0x110BD),
        (0x110CD, 0x110CD),
        (0x13430, 0x1343F),
        (0x1BCA0, 0x1BCA3),
        (0x1D173, 0x1D17A),
        (0xE0000, 0xE0FFF),
    ];
    let c = c as u32;
    INVISIBLE.iter().any(|&(lo, hi)| (lo..=hi).contains(&c))
}

/// The entry rules over the whole list (module head).
pub(crate) fn check_entries(list: &TrustedList) -> Result<(), Invalid> {
    let bad_name = |why| BadValue::new(Field::Name, why);
    let mut ids = HashSet::new();
    let mut names = HashSet::new();
    for peer in &list.peers {
        check_name(&peer.name).map_err(bad_name)?;
        if !ids.insert(peer.id) {
            return Err(Invalid::AlreadyListed {
                kind: Visitor::Pc,
                why: format!("the ID {} is listed twice", peer.id),
            });
        }
        if !names.insert(peer.name.to_lowercase()) {
            return Err(Invalid::NameTaken {
                kind: Visitor::Pc,
                why: format!("the name \"{}\" is listed twice", peer.name),
            });
        }
        if peer.address.is_some_and(|a| a.port() == 0) {
            let why = format!("the address of \"{}\" has port 0", peer.name);
            return Err(BadValue::new(Field::Address, why).into());
        }
    }
    let mut phone_names = HashSet::new();
    for phone in &list.phones {
        check_phone_name(&phone.name).map_err(bad_name)?;
        if !ids.insert(phone.id) {
            let a_pc = list.peers.iter().any(|peer| peer.id == phone.id);
            return Err(Invalid::AlreadyListed {
                kind: if a_pc { Visitor::Pc } else { Visitor::Phone },
                why: format!("the ID {} is listed twice", phone.id),
            });
        }
        if !phone_names.insert(phone.name.to_lowercase()) {
            return Err(Invalid::NameTaken {
                kind: Visitor::Phone,
                why: format!("the phone name \"{}\" is used twice", phone.name),
            });
        }
    }
    Ok(list.network.check()?)
}

/// A list file as found on disk.
#[derive(Debug)]
pub(crate) enum ListFile {
    Missing,
    /// Readable and well-formed; the MAC is not checked here.
    Signed {
        list: TrustedList,
        body: String,
        mac: [u8; 32],
    },
    /// Unusable content (base `file`'s corrupt) — the reason.
    Corrupt(String),
    /// Must not be written over (newer version, failed read).
    Refused(ListRefusal),
}

impl ListFile {
    /// Does the file list at least one PC or phone (a corrupt or refused file is not known to).
    pub(crate) fn names_any(&self) -> bool {
        matches!(self, Self::Signed { list, .. } if !(list.peers.is_empty() && list.phones.is_empty()))
    }
}

/// Why the list file must not be written over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListRefusal {
    /// Written by a newer Engram.
    Newer { found: u64 },
    /// The read failed — what it holds is unknown.
    ReadFailed(String),
}

impl fmt::Display for ListRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Newer { found } => write!(
                f,
                "the trusted list file was written by a newer Engram (version {found}) and is left as it is"
            ),
            Self::ReadFailed(e) => write!(f, "the trusted list file could not be read: {e}"),
        }
    }
}

/// Reads the list file at `path`.
pub(crate) fn read_list(path: &Path) -> ListFile {
    match file::load(path, &SPEC, OS_HOOKS) {
        Loaded::Missing => ListFile::Missing,
        Loaded::Failed(e) => ListFile::Refused(ListRefusal::ReadFailed(e.to_string())),
        Loaded::Parsed(Parsed::Newer { found }) => ListFile::Refused(ListRefusal::Newer { found }),
        Loaded::Parsed(Parsed::Unusable(reason)) => ListFile::Corrupt(reason),
        // `shape` already passed this document, so these reads cannot fail; a failure is still reported as corrupt.
        Loaded::Parsed(Parsed::Usable { doc, .. }) => match signed_parts(&doc) {
            Ok((list, body, mac)) => ListFile::Signed { list, body, mac },
            Err(reason) => ListFile::Corrupt(reason),
        },
    }
}

// ADR-0291 R7: a body that does not parse or breaks an entry rule makes the whole file corrupt.
fn shape(_version: u64, doc: &Map<String, Value>) -> Result<(), String> {
    signed_parts(doc).map(drop)
}

fn signed_parts(doc: &Map<String, Value>) -> Result<(TrustedList, String, [u8; 32]), String> {
    let mac = doc
        .get(MAC_KEY)
        .and_then(Value::as_str)
        .and_then(decode_hex32)
        .ok_or("`mac` is not 64 hex digits")?;
    let body = doc
        .get(BODY_KEY)
        .and_then(Value::as_str)
        .ok_or("`body` is not a string")?;
    let list: TrustedList =
        serde_json::from_str(body).map_err(|e| format!("`body` is not a trusted list: {e}"))?;
    check_entries(&list).map_err(|e| e.to_string())?;
    Ok((list, body.to_string(), mac))
}

/// The body text of `list` — what the MAC is computed over.
pub(crate) fn body_of(list: &TrustedList) -> Result<String, String> {
    serde_json::to_string(list)
        .map_err(|e| format!("the trusted list could not be serialized: {e}"))
}

/// The whole file text for a body and its MAC.
pub(crate) fn file_text(body: &str, mac: &[u8; 32]) -> Result<String, String> {
    let mut doc = Map::new();
    doc.insert(VERSION_KEY.to_string(), Value::from(FILE_VERSION));
    doc.insert(MAC_KEY.to_string(), Value::from(hex_lower(mac)));
    doc.insert(BODY_KEY.to_string(), Value::from(body));
    serde_json::to_string_pretty(&Value::Object(doc))
        .map_err(|e| format!("the trusted list file could not be serialized: {e}"))
}

/// Why a list write did not happen.
#[derive(Debug)]
pub(crate) enum WriteError {
    /// The file must not be written over now (newer version, failed read) — the same answer until it changes.
    Refused(ListRefusal),
    /// The text is over the cap.
    TooLarge(String),
    /// The write or the set-aside failed.
    Io(io::Error),
}

/// Saves `text` at `path` (base `file::save`).
// ADR-0291 R6 · R8 · R16
pub(crate) fn write_list(path: &Path, text: &str, claim: Claim) -> Result<(), WriteError> {
    file::save(path, &SPEC, claim, text.as_bytes(), OS_HOOKS, |_| {}).map_err(|e| match e {
        SaveError::TooLarge(e) => WriteError::TooLarge(e.to_string()),
        SaveError::CopyAside(e) | SaveError::Write(e) => WriteError::Io(e),
        SaveError::Refused { why, current } => WriteError::Refused(match why {
            Refused::Newer { found } => ListRefusal::Newer { found },
            Refused::ReadFailed => ListRefusal::ReadFailed(match current {
                Loaded::Failed(e) => e.to_string(),
                _ => "unknown".to_string(),
            }),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> PeerId {
        PeerId::from_bytes([n; 32])
    }

    fn peer(n: u8, name: &str) -> TrustedPeer {
        TrustedPeer {
            id: id(n),
            name: name.to_string(),
            address: None,
            permission: Permission::Mail,
        }
    }

    #[test]
    fn names_follow_the_rules() {
        assert!(check_name("office-pc").is_ok());
        assert!(check_name(&"n".repeat(MAX_NAME_BYTES)).is_ok());
        // A Korean name, written as escapes (source text stays free of Hangul): letters of any script are fine.
        assert!(
            check_name("\u{C0AC}\u{BB34}\u{C2E4}-pc").is_ok(),
            "letters of any script are fine"
        );
        for bad in [
            String::new(),
            "a@b".to_string(),
            "a b".to_string(),
            "a\tb".to_string(),
            "a\u{7}b".to_string(),
            "n".repeat(MAX_NAME_BYTES + 1),
            "home\u{200B}".to_string(),
            "\u{202E}emoh".to_string(),
            "ho\u{00AD}me".to_string(),
            "home\u{FEFF}".to_string(),
            "home\u{E0041}".to_string(),
            "home\u{FE0F}".to_string(),
            "home\u{E0100}".to_string(),
            "ho\u{034F}me".to_string(),
            "\u{3164}".to_string(),
            "home\u{1160}".to_string(),
            "ho\u{FFA0}me".to_string(),
            "home\u{180B}".to_string(),
        ] {
            assert!(check_name(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn ids_and_names_are_unique_and_names_ignore_case() {
        let mut list = TrustedList {
            peers: vec![peer(1, "home"), peer(2, "office")],
            ..TrustedList::default()
        };
        assert!(check_entries(&list).is_ok());
        list.peers.push(peer(3, "HOME"));
        assert!(check_entries(&list).is_err());
        list.peers.pop();
        list.peers.push(peer(1, "laptop"));
        assert!(check_entries(&list).is_err());
    }

    #[test]
    fn a_helper_host_keeps_to_the_dns_length_limits() {
        let label63 = "a".repeat(63);
        assert!(Helper::parse(&format!("https://{label63}.example")).is_ok());
        assert!(
            Helper::parse(&format!("https://{label63}a.example")).is_err(),
            "a 64-char label"
        );
        let host253 = format!("{0}.{0}.{0}.{1}", label63, "b".repeat(61));
        assert_eq!(host253.len(), 253);
        assert!(Helper::parse(&format!("https://{host253}")).is_ok());
        assert!(
            Helper::parse(&format!("https://{host253}c")).is_err(),
            "254 characters"
        );
    }

    #[test]
    fn helpers_are_default_or_an_http_url_and_a_stored_none_reads_as_default() {
        assert_eq!(Helper::parse("default"), Ok(Helper::Default));
        assert!(
            Helper::parse("none").is_err(),
            "a method is switched off by its flag"
        );
        assert_eq!(
            serde_json::from_str::<Helper>("\"none\"").unwrap(),
            Helper::Default
        );
        assert_eq!(
            serde_json::to_string(&Helper::Default).unwrap(),
            "\"default\""
        );
        assert_eq!(
            Helper::parse("https://relay.example.net"),
            Ok(Helper::Url("https://relay.example.net".to_string()))
        );
        for good in [
            "https://xn--a.example",
            "https://relay.example.net:443/path?x=1#f",
            "http://10.0.0.1",
            "http://[::1]:8080/",
            "https://localhost",
        ] {
            assert_eq!(
                Helper::parse(good),
                Ok(Helper::Url(good.to_string())),
                "{good}"
            );
        }
        for bad in [
            "",
            "Default",
            "relay.example.net",
            "ftp://x",
            "https://",
            "https:///path",
            "https://?x",
            "https://#a",
            "https://:80",
            "https://user@host",
            "https://host:0",
            "https://host:99999",
            "https://host:",
            "https://a..b",
            "https://-a.b",
            "http://[::1",
            "http://[nope]",
            "https://999.999.999.999",
            "https://0",
            "https://1.2.3",
            "https://0x7f.1",
            "https://0x",
            "https://1.2.3.0x",
            "https://a.0X",
            "https://example.123",
            "https://a b",
            "https://a\nb",
        ] {
            assert!(Helper::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_fixed_port_defaults_differ_between_dev_and_release() {
        let mut network = NetworkSettings::default();
        assert_eq!(network.fixed_port(false), RELEASE_DEFAULT_PORT);
        assert_eq!(network.fixed_port(true), DEV_DEFAULT_PORT);
        assert_ne!(RELEASE_DEFAULT_PORT, DEV_DEFAULT_PORT);
        network.port = Some(5000);
        assert_eq!(network.fixed_port(true), 5000);
        network.port = Some(0);
        assert!(network.check().is_err());
        network.port = None;
        let stored = network.clone();
        network.relay = Helper::Url("https://relay.example.net".to_string());
        network.address_lookup = Helper::Url("https://dns.example.net/pkarr".to_string());
        assert!(network.check_for_endpoint(&stored).is_ok());
        // Built around the parser (as a hand-edited file could be): the adapter's own parse still refuses it — but only the endpoint
        //   check, never the read rule.
        network.relay = Helper::Url("https://999.999.999.999".to_string());
        assert!(
            network.check_for_endpoint(&stored).is_err(),
            "a URL this write changes"
        );
        assert!(network.check().is_ok());
        // Kept unchanged it is checked only while the endpoint uses it — the switch and its method on.
        network.enabled = true;
        let kept = network.clone();
        assert!(
            network.check_for_endpoint(&kept).is_ok(),
            "kept while relay is off"
        );
        network.relay_on = true;
        assert!(
            network.check_for_endpoint(&kept).is_err(),
            "relay turned on"
        );
        let used = network.clone();
        network.enabled = false;
        assert!(
            network.check_for_endpoint(&used).is_ok(),
            "the switch turned off, relay left on"
        );
    }

    #[test]
    fn the_listen_port_is_fixed_only_while_external_direct_is_on() {
        let mut network = NetworkSettings {
            port: Some(5000),
            ..NetworkSettings::default()
        };
        assert_eq!(network.listen_port(false), 0, "the OS picks one");
        network.direct = true;
        assert_eq!(network.listen_port(false), 5000);
        network.port = None;
        assert_eq!(network.listen_port(true), DEV_DEFAULT_PORT);
    }

    #[test]
    fn the_endpoint_runs_only_with_the_switch_and_a_method_on() {
        let mut network = NetworkSettings::default();
        assert!(!network.endpoint_runs(), "all off by default");
        network.enabled = true;
        assert!(!network.endpoint_runs(), "no method on");
        for method in 0..4 {
            let mut one = network.clone();
            match method {
                0 => one.lan = true,
                1 => one.relay_on = true,
                2 => one.direct = true,
                _ => one.lookup_on = true,
            }
            assert!(one.endpoint_runs(), "method {method}");
            one.enabled = false;
            assert!(!one.endpoint_runs(), "switch off, method {method} on");
        }
    }

    #[test]
    fn a_helper_kept_while_its_method_is_off_is_not_used() {
        let mut network = NetworkSettings {
            relay: Helper::Url("https://relay.example.net".to_string()),
            address_lookup: Helper::Default,
            ..NetworkSettings::default()
        };
        assert_eq!(network.active_relay(), None);
        assert_eq!(network.active_lookup(), None);
        network.relay_on = true;
        network.lookup_on = true;
        assert_eq!(
            network.active_relay(),
            Some(&Helper::Url("https://relay.example.net".to_string()))
        );
        assert_eq!(network.active_lookup(), Some(&Helper::Default));
    }

    #[test]
    fn the_body_round_trips_with_defaults_filled_in() {
        let list = TrustedList {
            peers: vec![TrustedPeer {
                address: Some("192.168.0.7:47120".parse().unwrap()),
                ..peer(1, "home")
            }],
            network: NetworkSettings {
                enabled: true,
                lan: true,
                relay_on: false,
                relay: Helper::Url("https://relay.example.net".to_string()),
                direct: true,
                port: Some(5000),
                lookup_on: true,
                address_lookup: Helper::Url("https://dns.example.net".to_string()),
                lan_name: Some("office".to_string()),
                phone_access: true,
            },
            phones: vec![TrustedPhone {
                id: id(2),
                name: "pixel".to_string(),
            }],
        };
        let body = body_of(&list).unwrap();
        assert_eq!(serde_json::from_str::<TrustedList>(&body).unwrap(), list);
        let stored: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(stored["phone_access"], true, "beside the PCs");
        assert_eq!(stored["phones"][0]["name"], "pixel");
        assert!(stored["network"].get("phone_access").is_none(), "{stored}");
        let bare: TrustedList = serde_json::from_str("{}").unwrap();
        assert_eq!(bare, TrustedList::default());
        assert!(!bare.network.endpoint_runs() && !bare.network.any_method());
        assert!(!bare.network.pcs_may_link() && !bare.network.phones_may_link());
    }

    #[test]
    fn a_body_of_the_shape_before_the_flags_reads_with_every_switch_off() {
        let body = r#"{"peers":[],"network":{"port":5000,"relay":"none","address_lookup":"https://dns.example.net","mdns":true}}"#;
        let list: TrustedList = serde_json::from_str(body).unwrap();
        assert_eq!(
            list.network,
            NetworkSettings {
                port: Some(5000),
                relay: Helper::Default,
                address_lookup: Helper::Url("https://dns.example.net".to_string()),
                ..NetworkSettings::default()
            },
            "mdns is ignored, none reads as default, every flag is off"
        );
        assert!(
            !body_of(&list).unwrap().contains("mdns"),
            "gone at the next save"
        );
    }

    #[test]
    fn the_lan_name_falls_back_to_the_computer_name_then_the_id_end() {
        let mut network = NetworkSettings::default();
        assert_eq!(lan_name(&network, None, None), None, "no ID yet");
        assert_eq!(
            lan_name(&network, None, Some(id(0xAB))).as_deref(),
            Some("PC-abababab")
        );
        assert_eq!(
            lan_name(&network, Some("DESKTOP 1@x\u{200B}"), Some(id(1))).as_deref(),
            Some("DESKTOP1x"),
            "the computer name with what a PC name may not have dropped"
        );
        assert_eq!(
            lan_name(&network, Some(" @ "), Some(id(1))).as_deref(),
            Some("PC-01010101"),
            "nothing left of the computer name"
        );
        network.lan_name = Some("office".to_string());
        assert_eq!(
            lan_name(&network, Some("DESKTOP"), Some(id(1))).as_deref(),
            Some("office")
        );
        network.lan_name = Some("bad name".to_string());
        assert_eq!(
            lan_name(&network, Some("DESKTOP"), Some(id(1))).as_deref(),
            Some("DESKTOP"),
            "a stored name that breaks the rules is ignored"
        );
        // 62 ASCII bytes, then a 3-byte character that would end past the cap.
        network.lan_name = Some(format!("{}\u{C0AC}x", "n".repeat(62)));
        let cut = lan_name(&network, None, Some(id(1))).unwrap();
        assert_eq!(cut, "n".repeat(62), "cut at a complete character");
    }

    #[test]
    fn a_turn_on_must_start_what_its_question_listed() {
        let asked = NetworkSettings {
            relay_on: true,
            ..NetworkSettings::default()
        };
        let enable = NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        };
        assert!(check_as_asked(&enable, &asked, &asked, NameBasis::default()).is_ok());
        // A kept value changing does not matter while its method is off — the LAN name too when the request keeps Local network off.
        let lookup_moved = NetworkSettings {
            address_lookup: Helper::Url("https://dns.example.net".to_string()),
            ..asked.clone()
        };
        assert!(check_as_asked(&enable, &asked, &lookup_moved, NameBasis::default()).is_ok());
        let renamed = NetworkSettings {
            lan_name: Some("office".to_string()),
            ..asked.clone()
        };
        let without_lan = NetworkPatch {
            lan: Some(false),
            ..enable.clone()
        };
        assert!(check_as_asked(&without_lan, &asked, &renamed, NameBasis::default()).is_ok());
        // Local network starts with the switch, so its going on meanwhile starts nothing new — and its name is part of what starts.
        let lan_since = NetworkSettings {
            lan: true,
            ..asked.clone()
        };
        assert!(check_as_asked(&enable, &asked, &lan_since, NameBasis::default()).is_ok());
        assert!(check_as_asked(&enable, &asked, &renamed, NameBasis::default()).is_err());
        for moved in [
            NetworkSettings {
                lookup_on: true,
                ..asked.clone()
            },
            NetworkSettings {
                direct: true,
                ..asked.clone()
            },
            NetworkSettings {
                relay: Helper::Url("https://relay.example.net".to_string()),
                ..asked.clone()
            },
        ] {
            assert!(
                check_as_asked(&enable, &asked, &moved, NameBasis::default()).is_err(),
                "{moved:?}"
            );
        }
        // A field the request names itself is what the question showed, whatever it is now.
        let mixed = NetworkPatch {
            lookup_on: Some(false),
            ..enable.clone()
        };
        let lookup_now = NetworkSettings {
            lookup_on: true,
            ..asked.clone()
        };
        assert!(check_as_asked(&mixed, &asked, &lookup_now, NameBasis::default()).is_ok());
        // On when asked and off by the approval: the question showed nothing as starting — refused.
        let on = NetworkSettings {
            enabled: true,
            ..asked.clone()
        };
        assert!(check_as_asked(&enable, &on, &asked, NameBasis::default()).is_err());
        assert!(check_as_asked(&mixed, &on, &lookup_now, NameBasis::default()).is_err());
        // On then and on now: not a turn-on; the switch-stays-on branch checks only the methods a request turns on, and `enable` turns
        // on none, so it passes (the moved fields are reported instead).
        let on_now = NetworkSettings {
            enabled: true,
            ..lookup_now.clone()
        };
        assert!(check_as_asked(&enable, &on, &on_now, NameBasis::default()).is_ok());
        // The port compared is the one listened on: the default spelled out is the same port.
        let direct = NetworkSettings {
            direct: true,
            ..asked.clone()
        };
        let spelled = NetworkSettings {
            port: Some(direct.fixed_port(LinkSettings::dev_build())),
            ..direct.clone()
        };
        assert!(check_as_asked(&enable, &direct, &spelled, NameBasis::default()).is_ok());
        let other_port = NetworkSettings {
            port: Some(1),
            ..direct.clone()
        };
        assert!(check_as_asked(&enable, &direct, &other_port, NameBasis::default()).is_err());
        let lan_renamed = NetworkSettings {
            lan_name: Some("office".to_string()),
            ..lan_since.clone()
        };
        assert!(check_as_asked(&enable, &lan_since, &lan_since, NameBasis::default()).is_ok());
        assert!(check_as_asked(&enable, &lan_since, &lan_renamed, NameBasis::default()).is_err());
    }

    /// ADR-0394 d6: the name compared is the one announced — with no computer name it is `PC-` + the ID end, so a new key between the
    ///   question and the approval announces a name the question did not show; a readable computer name does not depend on the ID.
    #[test]
    fn a_new_key_between_ask_and_approve_moves_the_announced_name_only_without_a_computer_name() {
        let enable = NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        };
        let lan = NetworkSettings {
            lan: true,
            ..NetworkSettings::default()
        };
        let rekeyed = NameBasis {
            computer: None,
            asked_id: Some(id(1)),
            now_id: Some(id(2)),
        };
        assert!(check_as_asked(&enable, &lan, &lan, rekeyed).is_err());
        let same_key = NameBasis {
            now_id: Some(id(1)),
            ..rekeyed
        };
        assert!(check_as_asked(&enable, &lan, &lan, same_key).is_ok());
        let named_computer = NameBasis {
            computer: Some("DESKTOP-1"),
            ..rekeyed
        };
        assert!(check_as_asked(&enable, &lan, &lan, named_computer).is_ok());
        let off = NetworkSettings {
            lan: false,
            direct: true,
            ..NetworkSettings::default()
        };
        assert!(
            check_as_asked(&enable, &off, &off, rekeyed).is_err(),
            "the switch turns Local network on, which announces it"
        );
        let without_lan = NetworkPatch {
            lan: Some(false),
            ..enable
        };
        assert!(
            check_as_asked(&without_lan, &off, &off, rekeyed).is_ok(),
            "Local network off announces nothing"
        );
    }

    /// ADR-0394 d6: with the switch staying on, a method the request switches on starts only with the name, server or port its
    ///   question showed; a method it does not switch on, or one switched on while nothing runs, is not held to it.
    #[test]
    fn a_method_switched_on_while_the_switch_stays_on_must_start_as_its_question_showed() {
        let asked = NetworkSettings {
            enabled: true,
            relay_on: true,
            ..NetworkSettings::default()
        };
        let cases = [
            (
                NetworkPatch {
                    lookup_on: Some(true),
                    ..NetworkPatch::default()
                },
                NetworkSettings {
                    address_lookup: Helper::Url("https://dns.example.net".to_string()),
                    ..asked.clone()
                },
            ),
            (
                NetworkPatch {
                    relay_on: Some(true),
                    ..NetworkPatch::default()
                },
                NetworkSettings {
                    relay: Helper::Url("https://relay.example.net".to_string()),
                    ..asked.clone()
                },
            ),
            (
                NetworkPatch {
                    direct: Some(true),
                    ..NetworkPatch::default()
                },
                NetworkSettings {
                    port: Some(1),
                    ..asked.clone()
                },
            ),
            (
                NetworkPatch {
                    lan: Some(true),
                    ..NetworkPatch::default()
                },
                NetworkSettings {
                    lan_name: Some("office".to_string()),
                    ..asked.clone()
                },
            ),
        ];
        for (patch, moved) in cases {
            assert!(
                check_as_asked(&patch, &asked, &asked, NameBasis::default()).is_ok(),
                "{patch:?}"
            );
            assert!(
                check_as_asked(&patch, &asked, &moved, NameBasis::default()).is_err(),
                "{patch:?} over {moved:?}"
            );
            // The same move under a request that switches no method on is not its question's to show.
            let other = NetworkPatch {
                enabled: Some(true),
                ..NetworkPatch::default()
            };
            assert!(
                check_as_asked(&other, &asked, &moved, NameBasis::default()).is_ok(),
                "{moved:?}"
            );
            // Nothing runs after approving (the switch went off): nothing starts, nothing to hold it to.
            let off = NetworkSettings {
                enabled: false,
                ..moved.clone()
            };
            assert!(
                check_as_asked(&patch, &asked, &off, NameBasis::default()).is_ok(),
                "{patch:?}"
            );
        }
        // A request naming the value itself shows it, whatever it is now.
        let named = NetworkPatch {
            lookup_on: Some(true),
            address_lookup: Some(Helper::Default),
            ..NetworkPatch::default()
        };
        let lookup_moved = NetworkSettings {
            address_lookup: Helper::Url("https://dns.example.net".to_string()),
            ..asked.clone()
        };
        assert!(check_as_asked(&named, &asked, &lookup_moved, NameBasis::default()).is_ok());
    }

    #[test]
    fn a_patch_names_and_moves_each_of_its_fields() {
        let full = NetworkPatch {
            enabled: Some(true),
            lan: Some(true),
            relay_on: Some(true),
            relay: Some(Helper::Url("https://relay.example.net".to_string())),
            direct: Some(true),
            port: Some(Some(5000)),
            lookup_on: Some(true),
            address_lookup: Some(Helper::Url("https://dns.example.net".to_string())),
            lan_name: Some(Some("office".to_string())),
            phone_access: Some(true),
        };
        let fields = [
            "enabled",
            "phone_access",
            "lan",
            "relay_on",
            "relay",
            "direct",
            "port",
            "lookup_on",
            "address_lookup",
            "lan_name",
        ];
        assert_eq!(full.named(), fields);
        let base = NetworkSettings::default();
        let applied = full.applied_to(&base);
        assert_eq!(full.moved(&base, &applied), fields, "every field moved");
        assert_eq!(full.moved(&applied, &applied), Vec::<&str>::new());
        assert!(!full.is_enable_only());
        assert!(NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        }
        .is_enable_only());
        assert!(!NetworkPatch {
            enabled: Some(false),
            ..NetworkPatch::default()
        }
        .is_enable_only());
    }

    /// ADR-0548 d5: off → on with `lan` not named turns Local network on, whatever methods are on or named — and nothing else ever does.
    #[test]
    fn the_switch_going_on_always_turns_same_network_on_unless_the_change_names_it() {
        let off = NetworkSettings::default();
        let on = NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        };
        let next = on.applied_to(&off);
        assert_eq!(
            next,
            NetworkSettings {
                enabled: true,
                lan: true,
                ..NetworkSettings::default()
            },
            "Local network only — never the relay, direct or lookup"
        );
        assert!(!on.named().contains(&"lan"), "it stays a turn-on request");

        let lan_after = |patch: &NetworkPatch, base: &NetworkSettings| patch.applied_to(base).lan;
        let without_lan = NetworkPatch {
            lan: Some(false),
            ..on.clone()
        };
        assert!(!lan_after(&without_lan, &off), "a named `lan` is obeyed");
        let lan_was_on = NetworkSettings {
            lan: true,
            ..NetworkSettings::default()
        };
        assert!(!lan_after(&without_lan, &lan_was_on));
        for named in [
            NetworkPatch {
                relay_on: Some(true),
                ..on.clone()
            },
            NetworkPatch {
                direct: Some(true),
                ..on.clone()
            },
            NetworkPatch {
                lookup_on: Some(true),
                ..on.clone()
            },
        ] {
            assert!(lan_after(&named, &off), "{named:?}");
        }
        let relay_was_on = NetworkSettings {
            relay_on: true,
            ..NetworkSettings::default()
        };
        assert_eq!(
            on.applied_to(&relay_was_on),
            NetworkSettings {
                enabled: true,
                lan: true,
                ..relay_was_on.clone()
            },
            "beside the methods that are on, which stay as they are"
        );
        let already_on = NetworkSettings {
            enabled: true,
            ..NetworkSettings::default()
        };
        assert!(!lan_after(&on, &already_on), "only off → on");
        assert!(!lan_after(&NetworkPatch::default(), &off));
    }

    /// ADR-0394 d6: a value asked for while nothing used it, and put into use since by the person turning its method or the switch on, is
    ///   refused — for every method, by its value and by its flag; while it is still not in use, or was when asked, it applies.
    #[test]
    fn a_value_that_came_into_use_since_it_was_asked_is_refused() {
        type Turn = fn(&mut NetworkSettings);
        let url = |host: &str| Some(Helper::Url(format!("https://{host}.example.net")));
        let cases: [(NetworkPatch, Turn); 4] = [
            (
                NetworkPatch {
                    relay: url("relay"),
                    ..NetworkPatch::default()
                },
                |n| n.relay_on = true,
            ),
            (
                NetworkPatch {
                    address_lookup: url("dns"),
                    ..NetworkPatch::default()
                },
                |n| n.lookup_on = true,
            ),
            (
                NetworkPatch {
                    port: Some(Some(5000)),
                    ..NetworkPatch::default()
                },
                |n| n.direct = true,
            ),
            (
                NetworkPatch {
                    lan_name: Some(Some("office".to_string())),
                    ..NetworkPatch::default()
                },
                |n| n.lan = true,
            ),
        ];
        let settings = |enabled: bool, turn: Option<Turn>| {
            let mut settings = NetworkSettings {
                enabled,
                ..NetworkSettings::default()
            };
            if let Some(turn) = turn {
                turn(&mut settings);
            }
            settings
        };
        let check = |patch: &NetworkPatch, asked: &NetworkSettings, now: &NetworkSettings| {
            check_as_asked(patch, asked, now, NameBasis::default())
        };
        for (patch, turn) in cases {
            let live = settings(true, Some(turn));
            let method_off = settings(true, None);
            let switch_off = settings(false, Some(turn));
            assert!(check(&patch, &method_off, &live).is_err(), "{patch:?}");
            assert!(check(&patch, &switch_off, &live).is_err(), "{patch:?}");
            for quiet in [&method_off, &switch_off] {
                assert!(check(&patch, quiet, quiet).is_ok(), "{patch:?}");
                assert!(check(&patch, &live, quiet).is_ok(), "{patch:?}");
            }
            assert!(check(&patch, &live, &live).is_ok(), "{patch:?}");
        }
        // The flag itself, asked for while the switch was off.
        for flag in [
            NetworkPatch {
                lan: Some(true),
                ..NetworkPatch::default()
            },
            NetworkPatch {
                relay_on: Some(true),
                ..NetworkPatch::default()
            },
            NetworkPatch {
                direct: Some(true),
                ..NetworkPatch::default()
            },
            NetworkPatch {
                lookup_on: Some(true),
                ..NetworkPatch::default()
            },
        ] {
            let (off, on) = (settings(false, None), settings(true, None));
            assert!(check(&flag, &off, &on).is_err(), "{flag:?}");
            assert!(check(&flag, &off, &off).is_ok(), "{flag:?}");
            assert!(check(&flag, &on, &on).is_ok(), "{flag:?}");
        }
    }

    fn phone(n: u8, name: &str) -> TrustedPhone {
        TrustedPhone {
            id: id(n),
            name: name.to_string(),
        }
    }

    /// ADR-0552 decision 3: a key is in one list only; a phone's name is unique among the phones and may be a PC's.
    #[test]
    fn a_key_is_in_one_list_only_and_phone_names_are_unique_among_phones() {
        let list = |peers: Vec<TrustedPeer>, phones: Vec<TrustedPhone>| TrustedList {
            peers,
            phones,
            ..TrustedList::default()
        };
        assert!(check_entries(&list(vec![peer(1, "home")], vec![phone(2, "home")])).is_ok());
        for (peers, phones) in [
            (vec![peer(1, "home")], vec![phone(1, "pixel")]),
            (vec![], vec![phone(1, "pixel"), phone(1, "other")]),
            (vec![], vec![phone(1, "pixel"), phone(2, "PIXEL")]),
            (vec![], vec![phone(1, "my\tphone")]),
            (vec![], vec![phone(1, "")]),
        ] {
            assert!(
                check_entries(&list(peers.clone(), phones.clone())).is_err(),
                "{peers:?} {phones:?}"
            );
        }
    }

    /// A phone is called what its maker calls it: plain spaces inside are part of the name, everything a PC's name may not have stays out.
    #[test]
    fn a_phones_name_may_have_plain_spaces_inside_and_nothing_else_a_pcs_may_not() {
        for good in ["pixel", "Galaxy S24", "my old phone", "\u{B0B4} \u{D3F0}"] {
            assert_eq!(check_phone_name(good), Ok(()), "{good}");
        }
        let longest = "a b".repeat(MAX_NAME_BYTES / 3);
        assert!(check_phone_name(&longest).is_ok());
        for bad in [
            "",
            " ",
            " pixel",
            "pixel ",
            "a\tb",
            "a\nb",
            "a\u{00A0}b",
            "a\u{3000}b",
            "a\u{200B}b",
            "a\u{202E}b",
            "a\u{1b}b",
            "a@b",
        ] {
            assert!(check_phone_name(bad).is_err(), "{bad:?}");
        }
        assert!(check_phone_name(&format!("{longest} and more")).is_err());
        assert!(
            check_name("Galaxy S24").is_err(),
            "a PC's name is a mail address"
        );
    }

    /// ADR-0552 decision 5: each switch answers its own question, and either one runs the endpoint with a method on.
    #[test]
    fn each_switch_runs_the_endpoint_and_lets_in_its_own_kind_only() {
        for (pcs, phones) in [(true, false), (false, true), (true, true), (false, false)] {
            let network = NetworkSettings {
                enabled: pcs,
                phone_access: phones,
                direct: true,
                ..NetworkSettings::default()
            };
            assert_eq!(network.pcs_may_link(), pcs);
            assert_eq!(network.phones_may_link(), phones);
            assert_eq!(network.endpoint_runs(), pcs || phones);
            assert_eq!(network.exposure(None, None).direct.is_some(), pcs || phones);
            let no_method = NetworkSettings {
                direct: false,
                ..network
            };
            assert!(!no_method.endpoint_runs());
        }
    }

    /// ADR-0548 decision 5 for the phones' switch: Local network goes on with it, whatever methods are on and whether PCs may link already.
    #[test]
    fn switching_phones_on_always_turns_same_network_on() {
        let on = NetworkPatch {
            phone_access: Some(true),
            ..NetworkPatch::default()
        };
        for before in [
            NetworkSettings::default(),
            NetworkSettings {
                enabled: true,
                ..NetworkSettings::default()
            },
            NetworkSettings {
                enabled: true,
                relay_on: true,
                ..NetworkSettings::default()
            },
        ] {
            assert_eq!(
                on.applied_to(&before),
                NetworkSettings {
                    phone_access: true,
                    lan: true,
                    ..before.clone()
                },
                "beside what was on"
            );
        }
        let already_on = NetworkSettings {
            phone_access: true,
            ..NetworkSettings::default()
        };
        assert!(!on.applied_to(&already_on).lan, "it did not go on now");
    }

    /// ADR-0552 decision 5: with phones on the endpoint runs already, and PCs are switched off without any check — on again checks.
    #[test]
    fn a_refused_url_in_use_by_phones_never_blocks_pcs_going_off() {
        let both = NetworkSettings {
            enabled: true,
            phone_access: true,
            relay_on: true,
            relay: Helper::Url("https://999.999.999.999".to_string()),
            ..NetworkSettings::default()
        };
        let phones_only = NetworkSettings {
            enabled: false,
            ..both.clone()
        };
        assert!(phones_only.check_for_endpoint(&both).is_ok());
        assert!(both.check_for_endpoint(&phones_only).is_err());
        let phones_first = NetworkSettings {
            phone_access: false,
            ..phones_only.clone()
        };
        assert!(
            phones_only.check_for_endpoint(&phones_first).is_err(),
            "switching phones on checks what will run"
        );
    }

    /// With phones on, a method an agent asked for while everything was off is live after approving — asked again (ADR-0549 decision 10).
    #[test]
    fn a_method_live_through_the_phones_switch_counts_as_live() {
        let relay = NetworkPatch {
            relay_on: Some(true),
            ..NetworkPatch::default()
        };
        let off = NetworkSettings::default();
        let phones_since = NetworkSettings {
            phone_access: true,
            ..NetworkSettings::default()
        };
        assert!(check_as_asked(&relay, &off, &phones_since, NameBasis::default()).is_err());
        assert!(check_as_asked(&relay, &phones_since, &phones_since, NameBasis::default()).is_ok());
    }

    /// The question of a turn-on shows Local network starting; approved after a method went on it would start another set — refused.
    #[test]
    fn a_turn_on_asked_with_same_network_is_refused_once_another_method_is_on() {
        let asked = NetworkSettings::default();
        let on = NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        };
        assert!(check_as_asked(&on, &asked, &asked, NameBasis::default()).is_ok());
        let relay_since = NetworkSettings {
            relay_on: true,
            ..NetworkSettings::default()
        };
        assert!(check_as_asked(&on, &asked, &relay_since, NameBasis::default()).is_err());
    }

    #[test]
    fn a_permission_other_than_mail_is_not_a_list() {
        let body = format!(
            r#"{{"peers":[{{"id":"{}","name":"a","permission":"control"}}]}}"#,
            id(1)
        );
        assert!(serde_json::from_str::<TrustedList>(&body).is_err());
    }
}
