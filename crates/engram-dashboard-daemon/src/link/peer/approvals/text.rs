//! The words of the approval questions, in each UI language the app has (English source, Korean translation — ADR-0372). Every
//!   question is built in both languages when it is asked; the seam picks one when the dialog shows.
//!
//! ★What a string from outside looks like here★ ([`visible`], [`quote`]): an agent or a file can put any character in a name, an
//!   address or a URL, so every such string is shown on one line with `"` and `\` escaped and every whitespace other than a plain space,
//!   every control character and every invisible format character (bidi overrides, zero-width — `trusted::is_invisible`) replaced by a
//!   visible U+FFFD — the system-written labels around it cannot be imitated or reordered. In an agent request's body the system-written
//!   agent id comes before the agent's own name. A helper URL shows its host and port in full (ASCII by its parse rule) and caps only the path and query, so a long
//!   host cannot hide its real domain. The other PC's ID is always the full grouped ID, never a short fingerprint.
//!
//! An agent request's heading reads as one sentence — "Allow agent “{agent}” to …?" and its Korean form — with the agent's own name
//!   (else its id prefix) and a PC name between the language's marks ([`marked`]: “ ” / 「 」); ★[`visible`] escapes
//!   those marks (“ ” 「 」 among the quote look-alikes)★, so a name cannot close them and write the rest of the sentence. The heading
//!   names the agent; the body starts with the system-written id, then the agent's own name.

// ADR-0394, ADR-0467, ADR-0372

use std::net::SocketAddr;

use super::super::id::PeerId;
use super::super::runtime::LinkSettings;
use super::super::trusted::{is_invisible, Helper, NetworkSettings, TrustedPeer};
use unicode_segmentation::UnicodeSegmentation;

use super::super::accept::ACCEPT_WINDOW;
use super::super::trusted::NetworkPatch;
use crate::ask_user::{Lang, Question, QuestionClass, QuestionText};

/// Characters of an outside string shown (more is cut with `…`).
pub(crate) const QUOTE_CAP: usize = 80;
/// Characters of a URL's path and query shown.
const PATH_CAP: usize = 40;
/// Characters of an agent id shown.
const AGENT_ID_PREFIX: usize = 8;
/// Stacking combining marks kept per user-perceived character.
pub(crate) const MAX_MARKS: usize = 2;
/// Code points kept per user-perceived character — marks outside the stacking blocks (Thai, Arabic, Hebrew …) are bounded by this; a
///   syllable in conjoining jamo, an Indic conjunct and most emoji ZWJ sequences fit (a long one — e.g. a family with skin tones — is cut).
pub(crate) const MAX_CLUSTER_CHARS: usize = 8;

/// A combining mark from the blocks whose marks stack above or below a letter (Combining Diacritical Marks and its Extended and
///   Supplement blocks, Combining Marks for Symbols — the enclosing marks among them — and Combining Half Marks). Script-specific marks
///   (Indic vowel signs, viramas) are not counted: a syllable needs them, and they do not stack without end.
fn is_stacking_mark(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
    )
}
/// Trusted PCs listed in the accept-list question; the rest are counted.
pub(crate) const LISTED_PCS: usize = 5;

const LANGS: [Lang; 2] = [Lang::En, Lang::Ko];

// The Korean text of this table sits in the block below (the Hangul check allows it here only).
// hangul-ok-begin

/// `text` made safe to show: one line, `"` (and the quote look-alikes) and `\` escaped, every other whitespace, control or invisible
///   character a visible U+FFFD, each user-perceived character keeping at most [`MAX_MARKS`] stacking combining marks and at most
///   [`MAX_CLUSTER_CHARS`] code points in all (what is dropped shows as one U+FFFD per character — a stack of marks cannot draw over
///   the line above or below), cut at `cap` such characters.
pub(crate) fn visible(text: &str, cap: usize) -> String {
    let mut out = String::new();
    let mut clusters = text.graphemes(true);
    for cluster in clusters.by_ref().take(cap) {
        let mut marks = 0;
        let mut kept = 0;
        let mut dropped = false;
        for c in cluster.chars() {
            if is_stacking_mark(c) {
                marks += 1;
                if marks > MAX_MARKS {
                    dropped = true;
                    continue;
                }
            }
            if kept == MAX_CLUSTER_CHARS {
                dropped = true;
                continue;
            }
            kept += 1;
            match c {
                '"' | '\u{2018}' | '\u{2019}' | '\u{201C}' | '\u{201D}' | '\u{201E}'
                | '\u{201F}' | '\u{00AB}' | '\u{00BB}' | '\u{2033}' | '\u{2036}' | '\u{275D}'
                | '\u{275E}' | '\u{301D}' | '\u{301E}' | '\u{301F}' | '\u{FF02}' | '\u{02BA}'
                | '\u{3003}' | '\u{300C}' | '\u{300D}' | '\u{300E}' | '\u{300F}' | '\u{FE41}'
                | '\u{FE42}' | '\u{FE43}' | '\u{FE44}' | '\u{FF62}' | '\u{FF63}' | '\u{02EE}'
                | '\u{231C}' | '\u{231D}' | '\u{231E}' | '\u{231F}' | '\u{2E22}' | '\u{2E23}'
                | '\u{2E24}' | '\u{2E25}' | '\u{250C}' | '\u{2510}' | '\u{2514}' | '\u{2518}' => {
                    out.push_str("\\\"")
                }
                '\\' => out.push_str("\\\\"),
                ' ' => out.push(' '),
                c if c.is_whitespace() || c.is_control() || is_invisible(c) => out.push('\u{FFFD}'),
                c => out.push(c),
            }
        }
        if dropped {
            out.push('\u{FFFD}');
        }
    }
    if clusters.next().is_some() {
        out.push('…');
    }
    out
}

/// An outside string in quotes ([`visible`], capped at [`QUOTE_CAP`]).
pub(crate) fn quote(text: &str) -> String {
    format!("\"{}\"", visible(text, QUOTE_CAP))
}

/// A helper URL: `scheme://host:port` in full, then the path and query quoted and capped.
pub(crate) fn url_text(url: &str) -> String {
    let (scheme, rest) = match url.split_once("://") {
        Some(split) => split,
        None => return quote(url),
    };
    let cut = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(cut);
    let head = format!(
        "{}://{}",
        visible(scheme, QUOTE_CAP),
        visible(authority, usize::MAX)
    );
    if tail.is_empty() || tail == "/" {
        head
    } else {
        format!("{head} {}", format!("\"{}\"", visible(tail, PATH_CAP)))
    }
}

/// An outside string between the marks of `lang` — “…” / 「…」 — made visible and capped like [`quote`].
fn marked(lang: Lang, text: &str) -> String {
    match lang {
        Lang::En => format!("\u{201C}{}\u{201D}", visible(text, QUOTE_CAP)),
        Lang::Ko => format!("\u{300C}{}\u{300D}", visible(text, QUOTE_CAP)),
    }
}

/// The agent as an agent request's heading names it: its own name in marks, else the system-written id prefix.
fn agent_mark(lang: Lang, agent_id: &str, agent_name: Option<&str>) -> String {
    match agent_name {
        Some(name) => marked(lang, name),
        None => format!(
            "{}…",
            visible(
                &agent_id.chars().take(AGENT_ID_PREFIX).collect::<String>(),
                AGENT_ID_PREFIX
            )
        ),
    }
}

/// An agent request's heading: "Allow agent {who} to {en}?" / "에이전트 {who}에서 {ko}도록 허용하시겠습니까?" — `ko` is the phrase up to the
///   stem that takes 도록 (추가하 · 만들 · 바꾸).
fn allow_heading(lang: Lang, who: &str, en: &str, ko: &str) -> String {
    match lang {
        Lang::En => format!("Allow agent {who} to {en}?"),
        Lang::Ko => format!("에이전트 {who}에서 {ko}도록 허용하시겠습니까?"),
    }
}

fn pick(lang: Lang, en: &str, ko: &str) -> String {
    match lang {
        Lang::En => en.to_string(),
        Lang::Ko => ko.to_string(),
    }
}

fn helper_text(lang: Lang, helper: &Helper) -> String {
    match helper {
        Helper::Default => pick(
            lang,
            "n0's public servers (default)",
            "n0 공용 서버(기본값)",
        ),
        Helper::Url(url) => url_text(url),
    }
}

fn port_text(lang: Lang, port: Option<u16>) -> String {
    match port {
        Some(port) => port.to_string(),
        None => pick(lang, "default", "기본값"), // hangul-ok
    }
}

fn lan_name_text(lang: Lang, name: Option<&str>) -> String {
    match name {
        Some(name) => quote(name),
        None => pick(lang, "the computer name (default)", "컴퓨터 이름(기본값)"),
    }
}

/// The name Same network announces, as that method's value — `name` = [`super::super::trusted::lan_name`] of the settings approving
///   makes; `None` only while neither a name nor the computer name is known and there is no ID yet (the ID approving creates names it).
fn announced_text(lang: Lang, name: Option<&str>) -> String {
    match (lang, name) {
        (Lang::En, Some(name)) => format!("announced as {}", quote(name)),
        (Lang::Ko, Some(name)) => format!("{}(으)로 알림", quote(name)),
        (Lang::En, None) => "announced as \"PC-\" and the end of the ID this PC gets".to_string(),
        (Lang::Ko, None) => "\"PC-\"와 이 PC가 받을 ID의 끝자리로 알림".to_string(),
    }
}

/// A method's switch with the value it uses: "on — {value}" while on, "off (kept: {value})" while off — a kept value never reads as
///   in use.
fn method_text(lang: Lang, on: bool, value: &str) -> String {
    match (lang, on) {
        (Lang::En, true) => format!("on — {value}"),
        (Lang::En, false) => format!("off (kept: {value})"),
        (Lang::Ko, true) => format!("켬 — {value}"),
        (Lang::Ko, false) => format!("끔 (보관된 값: {value})"),
    }
}

fn on_off(lang: Lang, on: bool) -> String {
    match (lang, on) {
        (Lang::En, true) => "on".to_string(),
        (Lang::En, false) => "off".to_string(),
        (Lang::Ko, true) => "켬".to_string(),  // hangul-ok
        (Lang::Ko, false) => "끔".to_string(), // hangul-ok
    }
}

fn address_text(lang: Lang, address: Option<SocketAddr>) -> String {
    match address {
        Some(address) => quote(&address.to_string()),
        None => pick(lang, "none", "없음"), // hangul-ok
    }
}

struct Labels {
    name: &'static str,
    id: &'static str,
    address: &'static str,
    enabled: &'static str,
    lan: &'static str,
    relay_on: &'static str,
    relay: &'static str,
    direct: &'static str,
    port: &'static str,
    lookup_on: &'static str,
    lookup: &'static str,
    lan_name: &'static str,
}

const LABELS_EN: Labels = Labels {
    name: "PC name",
    id: "PC ID",
    address: "Direct address",
    enabled: "Connect with other PCs",
    lan: "Same network",
    relay_on: "Relay server",
    relay: "Relay server address",
    direct: "External direct connection",
    port: "Listen port",
    lookup_on: "Address lookup server",
    lookup: "Address lookup server address",
    lan_name: "This PC's name on the same network",
};

const LABELS_KO: Labels = Labels {
    name: "PC 이름",
    id: "PC ID",
    address: "직접 주소",
    enabled: "다른 PC와 연결",
    lan: "같은 네트워크",
    relay_on: "릴레이 서버",
    relay: "릴레이 서버 주소",
    direct: "외부 직접 연결",
    port: "수신 포트",
    lookup_on: "주소 조회 서버",
    lookup: "주소 조회 서버 주소",
    lan_name: "같은 네트워크에 알리는 이 PC 이름",
};

fn labels(lang: Lang) -> &'static Labels {
    match lang {
        Lang::En => &LABELS_EN,
        Lang::Ko => &LABELS_KO,
    }
}

fn peer_lines(lang: Lang, peer: &TrustedPeer) -> String {
    let l = labels(lang);
    format!(
        "{}: {}\n{}: {}\n{}: {}",
        l.name,
        quote(&peer.name),
        l.id,
        peer.id.grouped(),
        l.address,
        address_text(lang, peer.address)
    )
}

/// The settings as the accept-list question shows them: the switch, each method with the value it uses or keeps, the LAN name.
fn network_lines(lang: Lang, network: &NetworkSettings) -> String {
    let l = labels(lang);
    let port = direct_port_text(lang, network);
    [
        format!("{}: {}", l.enabled, on_off(lang, network.enabled)),
        format!("{}: {}", l.lan, on_off(lang, network.lan)),
        format!(
            "{}: {}",
            l.relay_on,
            method_text(lang, network.relay_on, &helper_text(lang, &network.relay))
        ),
        format!("{}: {}", l.direct, method_text(lang, network.direct, &port)),
        format!(
            "{}: {}",
            l.lookup_on,
            method_text(
                lang,
                network.lookup_on,
                &helper_text(lang, &network.address_lookup)
            )
        ),
        format!(
            "{}: {}",
            l.lan_name,
            lan_name_text(lang, network.lan_name.as_deref())
        ),
    ]
    .join("\n")
}

/// The port External direct opens with these settings — the number, also when it is the build's default.
fn direct_port_text(lang: Lang, network: &NetworkSettings) -> String {
    let port = network.fixed_port(LinkSettings::dev_build());
    match lang {
        Lang::En => format!("port {port}"),
        Lang::Ko => format!("포트 {port}"), // hangul-ok
    }
}

/// The methods that start when the switch goes on, one line each with what it announces, contacts or opens — or a line saying none
///   is on. `lan_name` = the name Same network announces ([`announced_text`]).
fn methods_starting(lang: Lang, network: &NetworkSettings, lan_name: Option<&str>) -> String {
    let l = labels(lang);
    let mut lines = Vec::new();
    if network.lan {
        lines.push(format!("{} — {}", l.lan, announced_text(lang, lan_name)));
    }
    if network.relay_on {
        lines.push(format!(
            "{} — {}",
            l.relay_on,
            helper_text(lang, &network.relay)
        ));
    }
    if network.direct {
        lines.push(format!(
            "{} — {}",
            l.direct,
            direct_port_text(lang, network)
        ));
    }
    if network.lookup_on {
        lines.push(format!(
            "{} — {}",
            l.lookup_on,
            helper_text(lang, &network.address_lookup)
        ));
    }
    if lines.is_empty() {
        return pick(
            lang,
            "No connection method is on — nothing starts until one is turned on.",
            "켜진 연결 방법이 없습니다 — 연결 방법을 하나 켜기 전에는 아무것도 시작되지 않습니다.", // hangul-ok
        );
    }
    let head = pick(
        lang,
        "Connection methods that start:",
        "시작되는 연결 방법:",
    ); // hangul-ok
    format!("{head}\n{}", lines.join("\n"))
}

/// What the agent's change does, as the question shows it (approvals fills it from the state at request time).
pub(crate) enum Asked<'a> {
    Add {
        peer: &'a TrustedPeer,
        /// That ID knocked (tried to link while not listed) this run.
        knocked: bool,
        /// Another ID held this name earlier this run.
        name_was: Option<PeerId>,
    },
    SetNetwork {
        from: &'a NetworkSettings,
        patch: &'a NetworkPatch,
        /// The name Same network announces with the settings approving makes ([`announced_text`]).
        lan_name: Option<&'a str>,
    },
    /// A network change naming only `enabled: true` — the switch, asked as its own question.
    Enable {
        from: &'a NetworkSettings,
        /// The name Same network announces ([`announced_text`]).
        lan_name: Option<&'a str>,
    },
    RegenerateKey {
        /// The adopt question is open — this abandons the saved identity instead.
        instead_of_adopting: bool,
    },
    Rename {
        id: PeerId,
        from_name: Option<&'a str>,
        to_name: Option<&'a str>,
        from_address: Option<SocketAddr>,
        to_address: Option<Option<SocketAddr>>,
    },
    /// Opening the accept-new window.
    AcceptNew,
}

impl Asked<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Asked::Add { .. } => "add",
            Asked::SetNetwork { .. } => "setNetwork",
            Asked::Enable { .. } => "enable",
            Asked::RegenerateKey { .. } => "regenerateKey",
            Asked::Rename { .. } => "rename",
            Asked::AcceptNew => "acceptNew",
        }
    }
}

/// The agent behind a request: the system-written id first, then its own name.
fn agent_line(
    lang: Lang,
    agent_id: &str,
    agent_name: Option<&str>,
    origin: Option<&str>,
) -> String {
    let prefix = visible(
        &agent_id.chars().take(AGENT_ID_PREFIX).collect::<String>(),
        AGENT_ID_PREFIX,
    );
    let mut line = match (lang, agent_name) {
        (Lang::En, Some(name)) => {
            format!("An agent (id {prefix}…) asks. Its name: {}", quote(name))
        }
        (Lang::En, None) => format!("An agent (id {prefix}…) asks."),
        (Lang::Ko, Some(name)) => {
            format!("에이전트(id {prefix}…)가 요청합니다. 이름: {}", quote(name))
        } // hangul-ok
        (Lang::Ko, None) => format!("에이전트(id {prefix}…)가 요청합니다."), // hangul-ok
    };
    if let Some(pc) = origin {
        match lang {
            Lang::En => line.push_str(&format!(" It asks after mail from PC {}.", quote(pc))),
            Lang::Ko => line.push_str(&format!(" PC {}에서 온 우편 다음의 요청입니다.", quote(pc))), // hangul-ok
        }
    }
    line
}

fn change_text(
    lang: Lang,
    asked: &Asked<'_>,
    agent_id: &str,
    agent_name: Option<&str>,
    origin: Option<&str>,
    request: &str,
) -> QuestionText {
    let l = labels(lang);
    let who = agent_mark(lang, agent_id, agent_name);
    let (heading, detail, allows): (String, String, String) = match asked {
        Asked::Add {
            peer,
            knocked,
            name_was,
        } => {
            let mut detail = peer_lines(lang, peer);
            if *knocked {
                detail.push('\n');
                detail.push_str(&pick(
                    lang,
                    "Note: that PC tried to link to this one while it was not on the trusted list.",
                    "참고: 그 PC는 신뢰 목록에 없을 때 이 PC에 연결을 시도했습니다.", // hangul-ok
                ));
            }
            if let Some(other) = name_was {
                detail.push('\n');
                detail.push_str(&match lang {
                    Lang::En => format!(
                        "Note: earlier in this run the name {} belonged to another PC (ID {}).",
                        quote(&peer.name),
                        other.grouped()
                    ),
                    Lang::Ko => format!(
                        "참고: 이번 실행 앞부분에서 이름 {}은(는) 다른 PC(ID {})의 것이었습니다.", // hangul-ok
                        quote(&peer.name),
                        other.grouped()
                    ),
                });
            }
            (
                allow_heading(
                    lang,
                    &who,
                    &format!("add PC {}", marked(lang, &peer.name)),
                    &format!("PC {}를 추가하", marked(lang, &peer.name)),
                ),
                detail,
                pick(
                    lang,
                    "Approving adds it to this PC's trusted list: that PC may link to this one and send mail to its agents.",
                    "승인하면 이 PC의 신뢰 목록에 추가됩니다: 그 PC가 이 PC에 연결해 이 PC의 에이전트에게 우편을 보낼 수 있습니다.", // hangul-ok
                ),
            )
        }
        Asked::SetNetwork {
            from,
            patch,
            lan_name: announced,
        } => {
            // ADR-0394 decision 6: every field the request names, from → to — also one equal now: the human sees each value approving
            //   will write. One explicit line per `NetworkPatch` field (all-`Option`, so a field left out here would compile silently).
            //   A method switched on shows what it announces, contacts or opens ("on — {name|server|port}"), from the settings approving
            //   makes.
            let next = patch.applied_to(from);
            let mut lines = Vec::new();
            let line = |label: &str, from: String, to: String| format!("{label}: {from} → {to}");
            if let Some(enabled) = patch.enabled {
                lines.push(line(l.enabled, on_off(lang, from.enabled), on_off(lang, enabled)));
            }
            if let Some(lan) = patch.lan {
                let to = match lan {
                    true => method_text(lang, true, &announced_text(lang, *announced)),
                    false => on_off(lang, false),
                };
                lines.push(line(l.lan, on_off(lang, from.lan), to));
            }
            if let Some(relay_on) = patch.relay_on {
                lines.push(line(
                    l.relay_on,
                    on_off(lang, from.relay_on),
                    method_text(lang, relay_on, &helper_text(lang, &next.relay)),
                ));
            }
            if let Some(relay) = &patch.relay {
                lines.push(line(l.relay, helper_text(lang, &from.relay), helper_text(lang, relay)));
            }
            if let Some(direct) = patch.direct {
                lines.push(line(
                    l.direct,
                    on_off(lang, from.direct),
                    method_text(lang, direct, &direct_port_text(lang, &next)),
                ));
            }
            if let Some(port) = patch.port {
                lines.push(line(l.port, port_text(lang, from.port), port_text(lang, port)));
            }
            if let Some(lookup_on) = patch.lookup_on {
                lines.push(line(
                    l.lookup_on,
                    on_off(lang, from.lookup_on),
                    method_text(lang, lookup_on, &helper_text(lang, &next.address_lookup)),
                ));
            }
            if let Some(lookup) = &patch.address_lookup {
                lines.push(line(
                    l.lookup,
                    helper_text(lang, &from.address_lookup),
                    helper_text(lang, lookup),
                ));
            }
            if let Some(lan_name) = &patch.lan_name {
                lines.push(line(
                    l.lan_name,
                    lan_name_text(lang, from.lan_name.as_deref()),
                    lan_name_text(lang, lan_name.as_deref()),
                ));
            }
            let mut detail = lines.join("\n");
            // A change that turns the switch on starts every method on in the result — also ones it does not name (kept on).
            if patch.turns_on(from) {
                detail.push_str("\n\n");
                detail.push_str(&methods_starting(lang, &next, *announced));
            }
            (
                allow_heading(lang, &who, "change the network settings", "네트워크 설정을 변경하"),
                detail,
                pick(
                    lang,
                    "Approving applies these settings; a change of a connection method, the port or a server restarts the peer link. Relay and address-lookup servers see this PC's ID and public address.",
                    "승인하면 이 설정이 적용됩니다. 연결 방법·포트·서버를 바꾸면 피어 링크가 다시 시작됩니다. 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 봅니다.", // hangul-ok
                ),
            )
        }
        Asked::Enable { from, lan_name } => (
            allow_heading(
                lang,
                &who,
                "turn on connecting with other PCs",
                "다른 PC와 연결을 켜",
            ),
            methods_starting(lang, from, *lan_name),
            pick(
                lang,
                "Approving turns on connecting with other PCs: this PC links with the PCs on its trusted list through these methods, and relay and address-lookup servers among them see this PC's ID and public address.",
                "승인하면 다른 PC와 연결이 켜집니다: 이 PC가 이 연결 방법으로 신뢰 목록의 PC와 연결하고, 그중 릴레이 서버와 주소 조회 서버는 이 PC의 ID와 공인 주소를 봅니다.", // hangul-ok
            ),
        ),
        Asked::RegenerateKey {
            instead_of_adopting: false,
        } => (
            allow_heading(lang, &who, "make a new ID key", "새 ID 키를 만들"),
            String::new(),
            pick(
                lang,
                "Approving gives this PC a new ID: every other PC must remove the old ID and pair with the new one.",
                "승인하면 이 PC의 ID가 바뀝니다: 다른 PC마다 옛 ID를 지우고 새 ID와 다시 짝지어야 합니다.", // hangul-ok
            ),
        ),
        Asked::RegenerateKey {
            instead_of_adopting: true,
        } => (
            allow_heading(
                lang,
                &who,
                "make a new ID key instead of adopting the saved identity",
                "저장된 신원을 넘겨받는 대신 새 ID 키를 만들",
            ),
            String::new(),
            pick(
                lang,
                "Approving abandons the identity this account saved under another machine id, and every pairing it has: the other PCs must pair with the new ID.",
                "승인하면 이 계정이 다른 기기 ID로 저장해 둔 신원과 그 짝지음을 모두 버립니다: 다른 PC들이 새 ID와 다시 짝지어야 합니다.", // hangul-ok
            ),
        ),
        Asked::AcceptNew => {
            let minutes = ACCEPT_WINDOW.as_secs() / 60;
            (
                allow_heading(lang, &who, "allow new PCs", "새 PC 연결을 허용하"),
                String::new(),
                match lang {
                    Lang::En => format!(
                        "Approving lets PCs that are not on the trusted list ask to connect for the next {minutes} minutes: each one that tries shows in the app as a card with its full ID, and none is added unless the user adds it. Outside that time they are only recorded."
                    ),
                    Lang::Ko => format!(
                        "승인하면 앞으로 {minutes}분 동안 신뢰 목록에 없는 PC가 연결을 요청할 수 있습니다: 연결을 시도한 PC마다 전체 ID와 함께 앱에 카드로 표시되고, 사용자가 추가하지 않으면 아무 PC도 추가되지 않습니다. 그 밖의 시간에는 기록만 됩니다."
                    ),
                },
            )
        }
        Asked::Rename {
            id,
            from_name,
            to_name,
            from_address,
            to_address,
        } => {
            let mut detail = format!("{}: {}", l.id, id.grouped());
            let old = from_name.map(quote).unwrap_or_else(|| pick(lang, "(unknown)", "(알 수 없음)")); // hangul-ok
            if let Some(new) = to_name {
                detail.push_str(&format!("\n{}: {old} → {}", l.name, quote(new)));
            }
            if let Some(to) = to_address {
                detail.push_str(&format!(
                    "\n{}: {} → {}",
                    l.address,
                    address_text(lang, *from_address),
                    address_text(lang, *to)
                ));
            }
            let old_bare = from_name.map(|n| visible(n, QUOTE_CAP)).unwrap_or_default();
            // A PC not on the list has no name to show — the grouped ID (system-written) stands in.
            let pc = from_name.map_or_else(|| id.grouped(), |n| marked(lang, n));
            (
                allow_heading(
                    lang,
                    &who,
                    &format!("rename PC {pc}"),
                    &format!("PC {pc}의 이름을 바꾸"),
                ),
                detail,
                match lang {
                    Lang::En => format!(
                        "Approving changes the name mail uses for that PC: addresses written name@{old_bare} stop resolving."
                    ),
                    Lang::Ko => format!(
                        "승인하면 그 PC에 우편을 보낼 때 쓰는 이름이 바뀝니다: name@{old_bare}(으)로 쓴 주소는 더 이상 닿지 않습니다." // hangul-ok
                    ),
                },
            )
        }
    };
    let mut body = agent_line(lang, agent_id, agent_name, origin);
    if !detail.is_empty() {
        body.push_str("\n\n");
        body.push_str(&detail);
    }
    let footer = match lang {
        Lang::En => format!("Request {request}."),
        Lang::Ko => format!("요청 {request}."), // hangul-ok
    };
    // ADR-0467 decision 4: the third choice lasts until the daemon restarts and there is no unblock — the question says so.
    let stop = pick(
        lang,
        "\u{201C}Deny & don't ask again\u{201D} lasts until the daemon restarts.",
        "\u{300C}거부 및 다시 묻지 않음\u{300D}은 데몬을 다시 시작할 때까지 유지됩니다.",
    );
    body.push_str(&format!("\n\n{allows}\n\n{stop}\n\n{footer}"));
    QuestionText {
        title: pick(lang, "Engram — approval needed", "Engram — 승인 필요"),
        heading,
        body,
        approve: pick(lang, "Allow", "허용"),
        deny: pick(lang, "Deny", "거부"),
        // `&&` = a literal `&` in a dialog button label (`QuestionText`).
        deny_and_stop: pick(lang, "Deny && don't ask again", "거부 및 다시 묻지 않음"),
    }
}

/// An agent's request, in every language.
pub(crate) fn change_question(
    asked: &Asked<'_>,
    agent_id: &str,
    agent_name: Option<&str>,
    origin: Option<&str>,
    request: &str,
) -> Question {
    let [en, ko] =
        LANGS.map(|lang| change_text(lang, asked, agent_id, agent_name, origin, request));
    Question {
        kind: asked.kind(),
        class: QuestionClass::Any,
        en,
        ko,
    }
}

/// The accept-list question: the list was changed outside Engram (`corrupt` = the file is damaged and accepting starts an empty list).
pub(crate) fn accept_list_question(
    corrupt: bool,
    peers: &[TrustedPeer],
    network: Option<&NetworkSettings>,
    request: &str,
) -> Question {
    let [en, ko] = LANGS.map(|lang| {
        let heading = match corrupt {
            false => pick(lang, "The trusted list was changed outside Engram", "신뢰 목록이 Engram 밖에서 바뀌었습니다"), // hangul-ok
            true => pick(lang, "The trusted list file is damaged", "신뢰 목록 파일이 손상되었습니다"), // hangul-ok
        };
        let mut body = match lang {
            Lang::En => format!("Trusted PCs: {}", peers.len()),
            Lang::Ko => format!("신뢰하는 PC: {}대", peers.len()), // hangul-ok
        };
        for peer in peers.iter().take(LISTED_PCS) {
            body.push_str("\n\n");
            body.push_str(&peer_lines(lang, peer));
        }
        let more = peers.len().saturating_sub(LISTED_PCS);
        if more > 0 {
            body.push_str("\n\n");
            body.push_str(&match lang {
                Lang::En => format!("{more} more — review them in the app or with peer.list before accepting."),
                Lang::Ko => format!("외 {more}대 — 받아들이기 전에 앱이나 peer.list로 확인하세요."), // hangul-ok
            });
        }
        if let Some(network) = network {
            body.push_str("\n\n");
            body.push_str(&network_lines(lang, network));
        }
        // "Turns peer links on" only where accepting does: the settings shown have the switch and a method on (a damaged file restarts
        //   from the defaults, whose switch is off).
        let enabled = !corrupt && network.is_some_and(NetworkSettings::runs);
        let allows = match (corrupt, enabled) {
            (false, true) => pick(
                lang,
                "Accepting turns peer links on with this list as it is now. Peer links stay off until it is accepted.",
                "받아들이면 지금 이 목록 그대로 피어 링크가 켜집니다. 받아들이기 전에는 피어 링크가 꺼져 있습니다.", // hangul-ok
            ),
            (false, false) => pick(
                lang,
                "Accepting keeps this list as it is now. Peer links stay off until \u{201C}Connect with other PCs\u{201D} and a connection method are turned on.",
                "받아들이면 지금 이 목록 그대로 유지됩니다. \u{300C}다른 PC와 연결\u{300D}과 연결 방법을 켜기 전에는 피어 링크가 꺼져 있습니다.", // hangul-ok
            ),
            (true, _) => pick(
                lang,
                "Accepting starts an empty list with default network settings (the damaged file is set aside). Peer links stay off until \u{201C}Connect with other PCs\u{201D} and a connection method are turned on.",
                "받아들이면 빈 목록과 기본 네트워크 설정으로 시작합니다(손상된 파일은 따로 보관). \u{300C}다른 PC와 연결\u{300D}과 연결 방법을 켜기 전에는 피어 링크가 꺼져 있습니다.", // hangul-ok
            ),
        };
        let footer = match lang {
            Lang::En => format!("Request {request}."),
            Lang::Ko => format!("요청 {request}."), // hangul-ok
        };
        QuestionText {
            title: pick(lang, "Engram — accept the trusted list?", "Engram — 신뢰 목록을 받아들일까요?"), // hangul-ok
            heading,
            body: format!("{body}\n\n{allows}\n\n{footer}"),
            approve: pick(lang, "Accept the list", "목록 받아들이기"), // hangul-ok
            deny: pick(lang, "Not now", "나중에"),                    // hangul-ok
            deny_and_stop: pick(lang, "Not this run", "이번 실행에서는 묻지 않기"), // hangul-ok
        }
    });
    Question {
        kind: "acceptList",
        class: QuestionClass::Any,
        en,
        ko,
    }
}

/// The adopt question for one machine id (`others` = how many more machine ids hold an identity of this account). Its third choice is
///   "Start fresh".
pub(crate) fn adopt_question(machine: &str, others: usize, request: &str) -> Question {
    let [en, ko] = LANGS.map(|lang| {
        let mut body = match lang {
            Lang::En => format!("Machine id: {}", quote(machine)),
            Lang::Ko => format!("기기 ID: {}", quote(machine)), // hangul-ok
        };
        if others > 0 {
            body.push('\n');
            body.push_str(&match lang {
                Lang::En => format!("{others} other machine ids also hold an identity of this account — this question asks about one at a time."),
                Lang::Ko => format!("다른 기기 ID {others}개에도 이 계정의 신원이 있습니다 — 하나씩 묻습니다."), // hangul-ok
            });
        }
        let explain = pick(
            lang,
            "Adopt makes it this PC's identity (its ID and trusted list). If that identity still runs on another PC, two PCs would share one ID — then choose Start fresh: a new ID that every other PC must pair with.",
            "넘겨받으면 그 신원(ID와 신뢰 목록)이 이 PC의 것이 됩니다. 그 신원이 다른 PC에서 아직 쓰이고 있다면 두 PC가 한 ID를 함께 쓰게 됩니다 — 그럴 땐 새로 시작을 고르세요: 다른 PC들이 새 ID와 다시 짝지어야 합니다.", // hangul-ok
        );
        let footer = match lang {
            Lang::En => format!("Request {request}."),
            Lang::Ko => format!("요청 {request}."), // hangul-ok
        };
        QuestionText {
            title: pick(lang, "Engram — adopt this PC's identity?", "Engram — 이 PC의 신원을 넘겨받을까요?"), // hangul-ok
            heading: pick(
                lang,
                "This Windows account has a peer identity saved under another machine id",
                "이 Windows 계정에 다른 기기 ID로 저장된 피어 신원이 있습니다", // hangul-ok
            ),
            body: format!("{body}\n\n{explain}\n\n{footer}"),
            approve: pick(lang, "Adopt", "넘겨받기"), // hangul-ok
            deny: pick(lang, "Not this run", "이번 실행에서는 묻지 않기"), // hangul-ok
            deny_and_stop: pick(lang, "Start fresh", "새로 시작"), // hangul-ok
        }
    });
    Question {
        kind: "adopt",
        class: QuestionClass::Any,
        en,
        ko,
    }
}

/// An incoming card: the PC `id` tried to connect while new PCs were allowed; `name` = the name the card shows (the one it announces
///   on the same network — unauthenticated — or its ID end). The full grouped ID is what the user checks.
// ADR-0468 decision 4: app only — the OS dialog's three answers do not fit a card's two (ADR-0466 rejected alternatives).
pub(crate) fn incoming_question(name: &str, id: &PeerId, request: &str) -> Question {
    let [en, ko] = LANGS.map(|lang| {
        let l = labels(lang);
        let heading = match lang {
            Lang::En => format!("{} asked to connect. Add this PC?", marked(lang, name)),
            Lang::Ko => format!(
                "{}에서 연결을 요청했습니다. 이 PC를 추가하시겠습니까?",
                marked(lang, name)
            ),
        };
        let check = pick(
            lang,
            "Check that it matches the ID under \u{201C}This PC\u{201D} in the other PC's settings. Add it only if it is your PC.",
            "상대 PC 설정의 \u{300C}현재 PC\u{300D} ID와 같은지 확인하세요. 내 PC가 맞는 경우에만 추가하세요.",
        );
        let footer = match lang {
            Lang::En => format!("Request {request}."),
            Lang::Ko => format!("요청 {request}."),
        };
        QuestionText {
            title: pick(lang, "Engram — approval needed", "Engram — 승인 필요"),
            heading,
            body: format!("{}: {}\n\n{check}\n\n{footer}", l.id, id.grouped()),
            approve: pick(lang, "Add", "추가"),
            deny: pick(lang, "Ignore", "무시"),
            // `peer.deny --stop_asking` on a card is the same per-window ignore.
            deny_and_stop: pick(lang, "Ignore", "무시"),
        }
    });
    Question {
        kind: "incoming",
        class: QuestionClass::AppOnly,
        en,
        ko,
    }
}
// hangul-ok-end
