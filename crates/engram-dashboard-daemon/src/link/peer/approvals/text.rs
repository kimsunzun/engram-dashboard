//! The words of the approval questions, in each UI language the app has (English source, Korean translation — ADR-0372). Every
//!   question is built in both languages when it is asked; the seam picks one when the dialog shows.
//!
//! ★One model per question★ ([`Wording`]): the fields the app draws and the finished text of the OS dialog ([`Wording::finished`]) come
//!   from the same strings, so the two never say different things. What a person needs to decide is in the title, the changes, the ID to
//!   compare, the consequence or a note — ★never only in [`Wording::details`]★, which the app folds away.
//!
//! ★What a string from outside looks like here★ ([`visible`], [`quote`]): an agent or a file can put any character in a name, an
//!   address or a URL, so every such string is shown on one line with `"` and `\` escaped and every whitespace other than a plain space,
//!   every control character and every invisible format character (bidi overrides, zero-width — `trusted::is_invisible`) replaced by a
//!   visible U+FFFD — the system-written labels around it cannot be imitated or reordered. In the details the system-written agent id
//!   comes before the agent's own name. A helper URL shows its host and port in full (ASCII by its parse rule) and caps only the path and query, so a long
//!   host cannot hide its real domain. The other PC's ID is always the full grouped ID, never a short fingerprint —
//!   except in the OS dialog of a long trusted list, which shows the later PCs by the ID's end, or only counts them
//!   ([`accept_list_question`]); the app always gets the full IDs. ★A phone is never shortened★ ([`phone_lines`]): a yes to a list lets it do
//!   everything the app does, so a dialog without room for every phone takes no yes at all.
//!
//! An agent request's title reads as one sentence — "Agent “{agent}” wants to …" and its Korean form — with the agent's own name
//!   (else its id prefix) between the language's marks ([`marked`]: “ ” / 「 」), and the old name of a PC to rename likewise; ★[`visible`]
//!   escapes those marks (“ ” 「 」 among the quote look-alikes)★, so a name cannot close them and write the rest of the sentence, and the
//!   words "agent" and "PC" stay beside the names, so a name cannot pass for the system.

// ADR-0394, ADR-0549, ADR-0372, ADR-0552, ADR-0573

use std::net::SocketAddr;

use super::super::id::PeerId;
use super::super::runtime::LinkSettings;
use super::super::store::SavedPhones;
use super::super::trusted::{
    is_invisible, Helper, ListRefusal, NetworkSettings, TrustedPeer, TrustedPhone,
};
use unicode_segmentation::UnicodeSegmentation;

use super::super::trusted::NetworkPatch;
use crate::ask_user::{Lang, Question, QuestionText};
use engram_dashboard_base::ko::{particle, Particle};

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
/// Trusted PCs the OS dialog of the accept-list question shows with their full ID and address; the rest by name and ID end.
pub(crate) const LISTED_PCS: usize = 5;
/// PCs that dialog shows by name and ID end after those; past them it only counts, and takes no accept. The Task Dialog does not scroll:
///   measured with five full PCs and ten of these it is 651 px high, 966 px with every name at [`QUOTE_CAP`] (Windows 11, 2026-12-27).
pub(crate) const SHORT_PCS: usize = 10;
/// Phones a dialog shows; past them it only counts, and takes no yes. Each takes the room of one of the [`LISTED_PCS`], so the dialog stays about
///   as high as it was measured.
pub(crate) const LISTED_PHONES: usize = 5;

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

/// [`quote`] of `text` followed by the Korean `pair` in the form the shown value takes.
// ADR-0509: picked from the value inside the quotes — the ASCII `"` is not one of the rule's closing marks, so the quoted string
//   would always take the pair form.
fn quote_then(text: &str, pair: Particle) -> String {
    format!(
        "{}{}",
        quote(text),
        particle(&visible(text, QUOTE_CAP), pair)
    )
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

/// The agent as an agent request's title names it: its own name in marks, else the system-written id prefix.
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

/// An agent request's title: "Agent {who} wants to {en}" / "{who} 에이전트가 {ko}려고 합니다" — `ko` is the phrase up to the stem that takes
///   려고 (추가하 · 만들 · 바꾸).
fn wants_title(lang: Lang, who: &str, en: &str, ko: &str) -> String {
    match lang {
        Lang::En => format!("Agent {who} wants to {en}"),
        Lang::Ko => format!("{who} 에이전트가 {ko}려고 합니다"),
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
            "n0 공개 서버(기본값)",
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

/// The name Local network announces, as that method's value — `name` = [`super::super::trusted::lan_name`] of the settings approving
///   makes; `None` only while neither a name nor the computer name is known and there is no ID yet (the ID approving creates names it).
fn announced_text(lang: Lang, name: Option<&str>) -> String {
    match (lang, name) {
        (Lang::En, Some(name)) => format!("announced as {}", quote(name)),
        (Lang::Ko, Some(name)) => format!("{} 알림", quote_then(name, Particle::Direction)),
        (Lang::En, None) => "announced as \"PC-\" and the end of the ID this PC gets".to_string(),
        (Lang::Ko, None) => "\"PC-\"와 새 ID의 끝자리로 알림".to_string(),
    }
}

/// A method's switch with the value it uses: "on — {value}" while on, "off (kept: {value})" while off — a kept value never reads as
///   in use.
fn method_text(lang: Lang, on: bool, value: &str) -> String {
    match (lang, on) {
        (Lang::En, true) => format!("on — {value}"),
        (Lang::En, false) => format!("off (kept: {value})"),
        (Lang::Ko, true) => format!("켜짐 — {value}"),
        (Lang::Ko, false) => format!("꺼짐 (보관된 값: {value})"),
    }
}

fn on_off(lang: Lang, on: bool) -> String {
    match (lang, on) {
        (Lang::En, true) => "on".to_string(),
        (Lang::En, false) => "off".to_string(),
        (Lang::Ko, true) => "켜짐".to_string(),
        (Lang::Ko, false) => "꺼짐".to_string(),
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
    trusted: &'static str,
    more: &'static str,
    phones: &'static str,
    phone: &'static str,
    phone_id: &'static str,
    phone_access: &'static str,
    earlier: &'static str,
    machine: &'static str,
    agent: &'static str,
    request: &'static str,
}

const LABELS_EN: Labels = Labels {
    name: "PC name",
    id: "PC ID",
    address: "Direct address",
    enabled: "Connect with other PCs",
    lan: "Local network",
    relay_on: "Relay server",
    relay: "Relay server address",
    direct: "External direct connection",
    port: "This PC's port",
    lookup_on: "Address lookup server",
    lookup: "Address lookup server address",
    lan_name: "This PC's name on the local network",
    trusted: "Trusted PCs",
    more: "More PCs",
    phones: "Phones",
    phone: "Phone",
    phone_id: "Phone ID",
    phone_access: "Allow phones to connect",
    earlier: "Earlier PC with that name",
    machine: "Machine ID",
    agent: "Agent",
    request: "Request",
};

const LABELS_KO: Labels = Labels {
    name: "PC 이름",
    id: "PC ID",
    address: "직접 주소",
    enabled: "다른 PC와 연결",
    lan: "로컬 네트워크",
    relay_on: "릴레이 서버",
    relay: "릴레이 서버 주소",
    direct: "외부 직접 연결",
    port: "내 포트",
    lookup_on: "주소 조회 서버",
    lookup: "주소 조회 서버 주소",
    lan_name: "로컬 네트워크에 알리는 이름",
    trusted: "신뢰하는 PC",
    more: "나머지 PC",
    phones: "휴대폰",
    phone: "휴대폰",
    phone_id: "휴대폰 ID",
    phone_access: "휴대폰 연결 허용",
    earlier: "전에 이 이름을 쓴 PC",
    machine: "기기 ID",
    agent: "에이전트",
    request: "요청 번호",
};

fn labels(lang: Lang) -> &'static Labels {
    match lang {
        Lang::En => &LABELS_EN,
        Lang::Ko => &LABELS_KO,
    }
}

/// One line of a question's change block: a value going from → to, or only what it will be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChangeLine {
    /// Empty where the title already says what changes.
    pub(crate) label: &'static str,
    pub(crate) from: Option<String>,
    pub(crate) to: String,
}

impl ChangeLine {
    fn new(label: &'static str, from: String, to: String) -> Self {
        Self {
            label,
            from: Some(from),
            to,
        }
    }

    fn only(label: &'static str, to: String) -> Self {
        Self {
            label,
            from: None,
            to,
        }
    }

    fn text(&self) -> String {
        let value = match &self.from {
            Some(from) => format!("{from} → {}", self.to),
            None => self.to.clone(),
        };
        match self.label {
            "" => value,
            label => format!("{label}: {value}"),
        }
    }
}

/// One line of what the app folds behind "Details".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DetailLine {
    pub(crate) label: &'static str,
    pub(crate) value: String,
}

impl DetailLine {
    fn text(&self) -> String {
        format!("{}: {}", self.label, self.value)
    }
}

/// Where a question takes its yes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Yes {
    /// Everywhere; the OS dialog's button.
    Anywhere(String),
    /// The OS dialog cannot show all of it, so the yes is given in the app only.
    InApp,
    /// Nowhere: the store would refuse it now.
    Refused,
}

/// One question in one language (module head).
// ADR-0549 decision 2
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wording {
    lang: Lang,
    /// The OS dialog's window caption.
    caption: String,
    /// Who wants to do what — the OS dialog's bold line.
    pub(crate) title: String,
    /// Why this question is asked a second time ([`asked_again`]) — it leads the dialog's text and the app's notes.
    asked_again: Option<String>,
    pub(crate) changes: Vec<ChangeLine>,
    /// The OS dialog shows these lines instead of the changes in each range — it has no room for them all; the app gets every one. In the
    ///   order of the ranges, which do not overlap.
    shortened: Vec<(std::ops::Range<usize>, Vec<String>)>,
    /// The full grouped ID of the PC the person has to compare (or, for a rename, the only thing that names it).
    pub(crate) compare_id: Option<String>,
    /// What follows from the yes.
    pub(crate) consequence: String,
    notes: Vec<String>,
    pub(crate) details: Vec<DetailLine>,
    approve: Yes,
    deny: String,
    third: Option<String>,
}

impl Wording {
    /// Whether a yes can be given at all, in the app or the dialog.
    pub(crate) fn takes_yes(&self) -> bool {
        self.approve != Yes::Refused
    }

    /// What the app always shows beside the change.
    pub(crate) fn notes(&self) -> Vec<String> {
        self.asked_again
            .iter()
            .chain(&self.notes)
            .cloned()
            .collect()
    }

    /// The finished text — what the OS dialog shows, and the app's `title`, `heading` and `lines`.
    pub(crate) fn finished(&self) -> QuestionText {
        let mut change: Vec<String> = self.changes.iter().map(ChangeLine::text).collect();
        // From the back, so the ranges before stay where they are.
        for (range, lines) in self.shortened.iter().rev() {
            change.splice(range.clone(), lines.iter().cloned());
        }
        change.extend(
            self.compare_id
                .iter()
                .map(|id| format!("{}: {id}", labels(self.lang).id)),
        );
        let details: Vec<String> = self.details.iter().map(DetailLine::text).collect();
        let blocks = [
            self.asked_again.clone().unwrap_or_default(),
            change.join("\n"),
            self.consequence.clone(),
            self.notes.join("\n"),
            details.join("\n"),
        ];
        QuestionText {
            title: self.caption.clone(),
            heading: self.title.clone(),
            body: blocks
                .into_iter()
                .filter(|block| !block.is_empty())
                .collect::<Vec<_>>()
                .join("\n\n"),
            approve: match &self.approve {
                Yes::Anywhere(label) => Some(label.clone()),
                Yes::InApp | Yes::Refused => None,
            },
            deny: self.deny.clone(),
            third: self.third.clone(),
        }
    }
}

/// One question in every language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Worded {
    /// The rate-limit key (`Question::kind`).
    pub(crate) kind: &'static str,
    pub(crate) en: Wording,
    pub(crate) ko: Wording,
}

impl Worded {
    fn new(kind: &'static str, word: impl Fn(Lang) -> Wording) -> Self {
        Self {
            kind,
            en: word(Lang::En),
            ko: word(Lang::Ko),
        }
    }

    pub(crate) fn wording(&self, lang: Lang) -> &Wording {
        match lang {
            Lang::En => &self.en,
            Lang::Ko => &self.ko,
        }
    }

    /// What the seam shows.
    pub(crate) fn question(&self) -> Question {
        Question {
            kind: self.kind,
            en: self.en.finished(),
            ko: self.ko.finished(),
        }
    }
}

/// The phones of a list as a question shows them: how many, and each with what it can do and its whole ID. Returns the lines, and the
///   line a dialog shows instead of the phones it has no room for (none while it has room for all); `only_there` = what the person can do
///   in the app alone then.
fn phone_lines(
    lang: Lang,
    phones: &[TrustedPhone],
    only_there: &str,
) -> (Vec<ChangeLine>, Option<PhonesLeftOut>) {
    let l = labels(lang);
    if phones.is_empty() {
        return (Vec::new(), None);
    }
    let mut lines = vec![ChangeLine::only(
        l.phones,
        match lang {
            Lang::En => phones.len().to_string(),
            Lang::Ko => format!("{}대", phones.len()),
        },
    )];
    let mut shown = lines.len();
    for (i, phone) in phones.iter().enumerate() {
        let name = quote(&phone.name);
        lines.push(ChangeLine::only(
            l.phone,
            match lang {
                Lang::En => format!("{name} — can do everything this app does"),
                Lang::Ko => format!("{name} — Engram의 모든 기능을 쓸 수 있음"),
            },
        ));
        lines.push(ChangeLine::only(l.phone_id, phone.id.grouped()));
        if i < LISTED_PHONES {
            shown = lines.len();
        }
    }
    let left_out = phones.len().saturating_sub(LISTED_PHONES);
    let hidden = (left_out > 0).then(|| PhonesLeftOut {
        lines: shown..lines.len(),
        text: match (lang, left_out) {
            (Lang::En, 1) => format!("1 more phone is not shown here. Open Engram to see every phone — {only_there}"),
            (Lang::En, n) => format!("{n} more phones are not shown here. Open Engram to see every phone — {only_there}"),
            (Lang::Ko, n) => format!("휴대폰 {n}대는 여기에 더 표시하지 않았습니다. 모든 휴대폰은 Engram에서 보세요 — {only_there}"),
        },
    });
    (lines, hidden)
}

/// The phones a dialog does not show.
struct PhonesLeftOut {
    /// Their lines among those of [`phone_lines`].
    lines: std::ops::Range<usize>,
    text: String,
}

/// What a yes to a list means for the phones on it.
fn phones_follow(lang: Lang, access: bool) -> String {
    match access {
        true => pick(
            lang,
            "Every phone shown can then connect to this PC and do everything this app does.",
            "그러면 표시된 모든 휴대폰이 현재 PC에 연결해 Engram의 모든 기능을 쓸 수 있습니다.",
        ),
        false => pick(
            lang,
            "The phones shown stay on the list, but none can connect while \u{201C}Allow phones to connect\u{201D} is off.",
            "표시된 휴대폰은 목록에 남지만, \u{300C}휴대폰 연결 허용\u{300D}이 꺼져 있는 동안에는 연결할 수 없습니다.",
        ),
    }
}

/// The settings as the accept-list question shows them: both switches, each method with the value it uses or keeps, the LAN name.
fn network_lines(lang: Lang, network: &NetworkSettings) -> Vec<ChangeLine> {
    let l = labels(lang);
    let port = direct_port_text(lang, network);
    vec![
        ChangeLine::only(l.enabled, on_off(lang, network.pcs_may_link())),
        ChangeLine::only(l.phone_access, on_off(lang, network.phones_may_link())),
        ChangeLine::only(l.lan, on_off(lang, network.lan)),
        ChangeLine::only(
            l.relay_on,
            method_text(lang, network.relay_on, &helper_text(lang, &network.relay)),
        ),
        ChangeLine::only(l.direct, method_text(lang, network.direct, &port)),
        ChangeLine::only(
            l.lookup_on,
            method_text(
                lang,
                network.lookup_on,
                &helper_text(lang, &network.address_lookup),
            ),
        ),
        ChangeLine::only(l.lan_name, lan_name_text(lang, network.lan_name.as_deref())),
    ]
}

/// The port External direct opens with these settings — the number, also when it is the build's default.
fn direct_port_text(lang: Lang, network: &NetworkSettings) -> String {
    let port = network.fixed_port(LinkSettings::dev_build());
    match lang {
        Lang::En => format!("port {port}"),
        Lang::Ko => format!("포트 {port}"), // hangul-ok
    }
}

/// What a network change does, one line per field it names, from → to — also one equal now: the human sees each value approving will
///   write. A method switched on shows what it announces, contacts or opens ("on — {name|server|port}"), from the settings approving
///   makes. ★A change that turns the switch on starts every method on in the result★, so the ones it does not name get a line too: kept
///   on, or Local network turned on with the switch ([`NetworkPatch::applied_to`]). `announced` = the name Local network announces
///   ([`announced_text`]).
// ADR-0394 decision 6: one explicit line per `NetworkPatch` field (all-`Option`, so a field left out here would compile silently).
fn network_changes(
    lang: Lang,
    from: &NetworkSettings,
    patch: &NetworkPatch,
    announced: Option<&str>,
) -> Vec<ChangeLine> {
    let l = labels(lang);
    let next = patch.applied_to(from);
    let mut lines = Vec::new();
    if let Some(enabled) = patch.enabled {
        lines.push(ChangeLine::new(
            l.enabled,
            on_off(lang, from.enabled),
            on_off(lang, enabled),
        ));
    }
    if let Some(phone_access) = patch.phone_access {
        lines.push(ChangeLine::new(
            l.phone_access,
            on_off(lang, from.phone_access),
            on_off(lang, phone_access),
        ));
    }
    if let Some(lan) = patch.lan {
        let to = match lan {
            true => method_text(lang, true, &announced_text(lang, announced)),
            false => on_off(lang, false),
        };
        lines.push(ChangeLine::new(l.lan, on_off(lang, from.lan), to));
    }
    if let Some(relay_on) = patch.relay_on {
        lines.push(ChangeLine::new(
            l.relay_on,
            on_off(lang, from.relay_on),
            method_text(lang, relay_on, &helper_text(lang, &next.relay)),
        ));
    }
    if let Some(relay) = &patch.relay {
        lines.push(ChangeLine::new(
            l.relay,
            helper_text(lang, &from.relay),
            helper_text(lang, relay),
        ));
    }
    if let Some(direct) = patch.direct {
        lines.push(ChangeLine::new(
            l.direct,
            on_off(lang, from.direct),
            method_text(lang, direct, &direct_port_text(lang, &next)),
        ));
    }
    if let Some(port) = patch.port {
        lines.push(ChangeLine::new(
            l.port,
            port_text(lang, from.port),
            port_text(lang, port),
        ));
    }
    if let Some(lookup_on) = patch.lookup_on {
        lines.push(ChangeLine::new(
            l.lookup_on,
            on_off(lang, from.lookup_on),
            method_text(lang, lookup_on, &helper_text(lang, &next.address_lookup)),
        ));
    }
    if let Some(lookup) = &patch.address_lookup {
        lines.push(ChangeLine::new(
            l.lookup,
            helper_text(lang, &from.address_lookup),
            helper_text(lang, lookup),
        ));
    }
    if let Some(lan_name) = &patch.lan_name {
        lines.push(ChangeLine::new(
            l.lan_name,
            lan_name_text(lang, from.lan_name.as_deref()),
            lan_name_text(lang, lan_name.as_deref()),
        ));
    }
    if patch.turns_on(from) {
        let unnamed = [
            (
                l.lan,
                patch.lan.is_none(),
                from.lan,
                next.lan,
                announced_text(lang, announced),
            ),
            (
                l.relay_on,
                patch.relay_on.is_none(),
                from.relay_on,
                next.relay_on,
                helper_text(lang, &next.relay),
            ),
            (
                l.direct,
                patch.direct.is_none(),
                from.direct,
                next.direct,
                direct_port_text(lang, &next),
            ),
            (
                l.lookup_on,
                patch.lookup_on.is_none(),
                from.lookup_on,
                next.lookup_on,
                helper_text(lang, &next.address_lookup),
            ),
        ];
        for (label, unnamed, was_on, on, value) in unnamed {
            if unnamed && on {
                let to = method_text(lang, true, &value);
                lines.push(match was_on {
                    true => ChangeLine::only(label, to),
                    false => ChangeLine::new(label, on_off(lang, false), to),
                });
            }
        }
    }
    lines
}

/// What others see once a network change is applied: this PC's name and ID on the local network when announcing them starts with it,
///   its ID and public address on the helper servers when the change has to do with them.
fn exposure_sentences(lang: Lang, from: &NetworkSettings, patch: &NetworkPatch) -> Vec<String> {
    let next = patch.applied_to(from);
    let mut out = Vec::new();
    let announces = |network: &NetworkSettings| network.endpoint_runs() && network.lan;
    if announces(&next) && !announces(from) {
        out.push(pick(
            lang,
            "Other devices on the local network can then see this PC's name and ID.",
            "로컬 네트워크의 다른 기기에서 현재 PC의 이름과 ID를 볼 수 있게 됩니다.",
        ));
    }
    if next.relay_on || next.lookup_on || patch.relay.is_some() || patch.address_lookup.is_some() {
        out.push(pick(
            lang,
            "Relay and address-lookup servers can see this PC's ID and public address.",
            "릴레이 서버와 주소 조회 서버에서 ID와 공인 주소를 볼 수 있습니다.",
        ));
    }
    out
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
        /// The name Local network announces with the settings approving makes ([`announced_text`]).
        lan_name: Option<&'a str>,
    },
    /// A network change naming only `enabled: true` — the switch, asked as its own question.
    Enable {
        from: &'a NetworkSettings,
        /// The name Local network announces ([`announced_text`]).
        lan_name: Option<&'a str>,
    },
    RegenerateKey {
        /// The adopt question is open — this abandons the saved identity instead.
        instead_of_adopting: bool,
        /// Phones are listed — each knows this PC by the ID that goes.
        phones: bool,
    },
    /// Asked only with a name other than the listed one: an agent changes an address alone without a question (`PeerCommands::gate`).
    Rename {
        id: PeerId,
        from_name: Option<&'a str>,
        to_name: Option<&'a str>,
        from_address: Option<SocketAddr>,
        to_address: Option<Option<SocketAddr>>,
    },
}

impl Asked<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Asked::Add { .. } => "add",
            Asked::SetNetwork { .. } => "setNetwork",
            Asked::Enable { .. } => "enable",
            Asked::RegenerateKey { .. } => "regenerateKey",
            Asked::Rename { .. } => "rename",
        }
    }
}

fn change_wording(
    lang: Lang,
    asked: &Asked<'_>,
    agent_id: &str,
    agent_name: Option<&str>,
    origin: Option<&str>,
    request: &str,
) -> Wording {
    let l = labels(lang);
    let who = agent_mark(lang, agent_id, agent_name);
    let mut changes = Vec::new();
    let mut compare_id = None;
    let mut notes = Vec::new();
    let mut details = Vec::new();
    let (title, consequence) = match asked {
        Asked::Add {
            peer,
            knocked,
            name_was,
        } => {
            changes.push(ChangeLine::only(l.name, quote(&peer.name)));
            changes.push(ChangeLine::only(
                l.address,
                address_text(lang, peer.address),
            ));
            // ADR-0549 decision 1: always shown — the person compares it with the one on that PC.
            compare_id = Some(peer.id.grouped());
            if *knocked {
                notes.push(pick(
                    lang,
                    "Note: that PC tried to link to this one while it was not on the trusted list.",
                    "참고: 해당 PC는 신뢰 PC 목록에 없을 때 연결을 시도했습니다.",
                ));
            }
            if let Some(other) = name_was {
                notes.push(match lang {
                    Lang::En => format!(
                        "Note: earlier in this run the name {} belonged to another PC.",
                        quote(&peer.name)
                    ),
                    Lang::Ko => format!(
                        "참고: 이번 실행 앞부분에서 이름 {} 다른 PC의 것이었습니다.",
                        quote_then(&peer.name, Particle::Topic)
                    ),
                });
                details.push(DetailLine {
                    label: l.earlier,
                    value: other.grouped(),
                });
            }
            (
                wants_title(lang, &who, "add a PC", "PC를 추가하"),
                pick(
                    lang,
                    "Allowing adds it to this PC's trusted list: that PC may link to this one and send mail to its agents. Check that the ID matches the one shown on that PC.",
                    "허용하면 신뢰 PC 목록에 추가됩니다. 해당 PC가 현재 PC에 연결하고 현재 PC의 에이전트에게 메일을 보낼 수 있습니다. 해당 PC에 표시된 ID와 같은지 확인하세요.",
                ),
            )
        }
        Asked::SetNetwork {
            from,
            patch,
            lan_name: announced,
        } => {
            changes = network_changes(lang, from, patch, *announced);
            let mut sentences = vec![if from.phones_may_link() {
                pick(
                    lang,
                    "Allowing applies these settings; a change of a connection method, the port or a server restarts the connections to other PCs and to phones.",
                    "허용하면 이 설정이 적용됩니다. 연결 방법·포트·서버를 바꾸면 다른 PC·휴대폰과의 연결이 다시 시작됩니다.",
                )
            } else {
                pick(
                    lang,
                    "Allowing applies these settings; a change of a connection method, the port or a server restarts the connections to other PCs.",
                    "허용하면 이 설정이 적용됩니다. 연결 방법·포트·서버를 바꾸면 다른 PC와의 연결이 다시 시작됩니다.",
                )
            }];
            if patch.turns_on(from) {
                if patch.applied_to(from).any_method() {
                    sentences.push(pick(
                        lang,
                        "Connecting with other PCs starts with every method shown as on.",
                        "켜짐으로 표시된 연결 방법으로 다른 PC와 연결이 시작됩니다.",
                    ));
                } else {
                    notes.push(pick(
                        lang,
                        "No connection method is on — nothing starts until one is turned on.",
                        "켜진 연결 방법이 없습니다 — 연결 방법을 하나 켜기 전에는 아무것도 시작되지 않습니다.",
                    ));
                }
            }
            sentences.extend(exposure_sentences(lang, from, patch));
            (
                wants_title(
                    lang,
                    &who,
                    "change the PC connection settings",
                    "PC 연결 설정을 바꾸",
                ),
                sentences.join(" "),
            )
        }
        Asked::Enable { from, lan_name } => {
            let patch = NetworkPatch {
                enabled: Some(true),
                ..NetworkPatch::default()
            };
            changes = network_changes(lang, from, &patch, *lan_name);
            let mut sentences = vec![if patch.turns_on(from) {
                pick(
                    lang,
                    "Allowing turns on connecting with other PCs: this PC links with the PCs on its trusted list through these methods.",
                    "허용하면 다른 PC와 연결이 켜집니다. 표시된 연결 방법으로 신뢰 PC 목록의 PC와 연결합니다.",
                )
            } else {
                // Approved while still on it changes nothing; approved after it went off it is refused (`trusted::check_as_asked`).
                pick(
                    lang,
                    "It is already on — allowing changes nothing.",
                    "이미 켜져 있습니다 — 허용해도 바뀌는 것이 없습니다.",
                )
            }];
            if patch.turns_on(from) {
                // Phones run the endpoint already; Local network going on with the switch (ADR-0548 d5) makes a new one.
                if from.endpoint_runs() && !from.lan {
                    sentences.push(pick(
                        lang,
                        "The connections to phones restart.",
                        "휴대폰과의 연결이 다시 시작됩니다.",
                    ));
                }
                sentences.extend(exposure_sentences(lang, from, &patch));
            }
            (
                wants_title(
                    lang,
                    &who,
                    "turn on connecting with other PCs",
                    "다른 PC와 연결을 켜",
                ),
                sentences.join(" "),
            )
        }
        Asked::RegenerateKey {
            instead_of_adopting: false,
            phones,
        } => (
            wants_title(lang, &who, "make a new ID key", "새 ID 키를 만들"),
            {
                let mut sentences = vec![pick(
                    lang,
                    "Allowing gives this PC a new ID: every other PC must remove the old ID and add this PC again.",
                    "허용하면 현재 PC의 ID가 바뀝니다. 다른 모든 PC에서 옛 ID를 지우고 새 ID를 추가해야 합니다.",
                )];
                if *phones {
                    sentences.push(pick(
                        lang,
                        "Phones are disconnected and need the new ID too.",
                        "휴대폰도 연결이 끊기며, 새 ID를 다시 입력해야 합니다.",
                    ));
                }
                sentences.join(" ")
            },
        ),
        Asked::RegenerateKey {
            instead_of_adopting: true,
            phones: _,
        } => (
            wants_title(
                lang,
                &who,
                "make a new ID key instead of adopting the saved identity",
                "저장된 신원을 넘겨받는 대신 새 ID 키를 만들",
            ),
            pick(
                lang,
                "Allowing gives this PC a new ID and an empty trusted list; the identity this account saved under another machine id stays as it is. Then add the other PCs here, and this PC's new ID on each of them.",
                "허용하면 현재 PC에 새 ID와 빈 신뢰 PC 목록이 생깁니다. 다른 기기 ID로 저장된 신원은 그대로 남습니다. 그런 다음 연결할 PC를 여기에서 추가하고, 각 PC에서도 새 ID를 추가하세요.",
            ),
        ),
        Asked::Rename {
            id,
            from_name,
            to_name,
            from_address,
            to_address,
        } => {
            if let Some(new) = to_name {
                let old = from_name
                    .map(quote)
                    .unwrap_or_else(|| pick(lang, "(unknown)", "(알 수 없음)"));
                let label = if to_address.is_some() { l.name } else { "" };
                // ADR-0573: the quotes stay without a label too — a PC name can hold `"` or `→` (`trusted::check_name`).
                changes.push(ChangeLine::new(label, old, quote(new)));
            }
            if let Some(to) = to_address {
                changes.push(ChangeLine::new(
                    l.address,
                    address_text(lang, *from_address),
                    address_text(lang, *to),
                ));
            }
            match from_name {
                Some(_) => details.push(DetailLine {
                    label: l.id,
                    value: id.grouped(),
                }),
                // A PC not on the list has no name to show — only its ID says which one it is.
                None => compare_id = Some(id.grouped()),
            }
            let changes_mail = pick(
                lang,
                "Allowing changes its mail address too.",
                "허용하면 메일 주소도 바뀝니다.",
            );
            match from_name {
                Some(old) => {
                    let named = marked(lang, old);
                    // Mail finds a PC by its name in any letter case (`resolve_at_pc` in the messaging crate's `service/addressing.rs`), so a
                    //   rename that changes only the case stops no address.
                    let still_found =
                        to_name.is_some_and(|new| new.to_lowercase() == old.to_lowercase());
                    let old = visible(old, QUOTE_CAP);
                    let consequence = match lang {
                        _ if still_found => changes_mail,
                        Lang::En => {
                            format!("{changes_mail} Mail can no longer be sent to agent@{old}.")
                        }
                        Lang::Ko => format!(
                            "{changes_mail} 에이전트@{old}{}는 더 이상 메일을 보낼 수 없습니다.",
                            particle(&old, Particle::Direction)
                        ),
                    };
                    (
                        wants_title(
                            lang,
                            &who,
                            &format!("rename the PC {named}"),
                            &format!("{named} PC의 이름을 바꾸"),
                        ),
                        consequence,
                    )
                }
                None => (
                    wants_title(lang, &who, "rename a PC", "PC 이름을 바꾸"),
                    changes_mail,
                ),
            }
        }
    };
    if let Some(pc) = origin {
        notes.push(match lang {
            Lang::En => format!("It asks after mail from PC {}.", quote(pc)),
            Lang::Ko => format!("PC {}에서 메일을 받은 뒤의 요청입니다.", quote(pc)),
        });
    }
    // The system-written id first, then the name the agent gave itself.
    let id_prefix = agent_mark(lang, agent_id, None);
    details.push(DetailLine {
        label: l.agent,
        value: match agent_name {
            Some(name) => format!("{id_prefix} · {}", quote(name)),
            None => id_prefix,
        },
    });
    details.push(request_detail(lang, request));
    Wording {
        lang,
        caption: pick(lang, "Engram — approval needed", "Engram — 승인 필요"),
        title,
        asked_again: None,
        changes,
        shortened: Vec::new(),
        compare_id,
        consequence,
        notes,
        details,
        approve: Yes::Anywhere(pick(lang, "Allow", "허용")),
        deny: pick(lang, "Deny", "거부"),
        // ADR-0549 decision 3: two answers — refusing the agent for the run is `peer.deny --stop_asking`, a command without a button.
        third: None,
    }
}

fn request_detail(lang: Lang, request: &str) -> DetailLine {
    DetailLine {
        label: labels(lang).request,
        value: request.to_string(),
    }
}

/// An agent's request, in every language.
pub(crate) fn change_question(
    asked: &Asked<'_>,
    agent_id: &str,
    agent_name: Option<&str>,
    origin: Option<&str>,
    request: &str,
) -> Worded {
    Worded::new(asked.kind(), |lang| {
        change_wording(lang, asked, agent_id, agent_name, origin, request)
    })
}

/// [`change_question`] for a request asked again because approving the earlier one would now do another operation — its text leads
///   with why, in every language.
// ADR-0519
pub(crate) fn asked_again(mut question: Worded) -> Worded {
    for wording in [&mut question.en, &mut question.ko] {
        wording.asked_again = Some(pick(
            wording.lang,
            "Asked again — approving the earlier question would have done something else, so nothing was changed.",
            "다시 묻습니다 — 앞의 질문을 승인했다면 다른 작업이 실행되었을 것이므로 아무것도 바꾸지 않았습니다.",
        ));
    }
    question
}

/// The accept-list question: the list was changed outside Engram (`corrupt` = the file is damaged and accepting starts an empty list).
///   ★Every PC's full ID is in the changes, not in the details★: an ID swapped under a known name is what this question is there to show.
///   The OS dialog names the PCs after the first [`LISTED_PCS`] by name and ID end — an end can be ground to match, so the line under
///   them sends the person to the full IDs. ★It never takes a yes to PCs it does not show★: past [`SHORT_PCS`] more it counts them and
///   offers only "Later"; the list is accepted in the app. ★The phones come first, and never shortened★ ([`phone_lines`]).
pub(crate) fn accept_list_question(
    corrupt: bool,
    peers: &[TrustedPeer],
    phones: &[TrustedPhone],
    network: Option<&NetworkSettings>,
    request: &str,
) -> Worded {
    Worded::new("acceptList", |lang| {
        let l = labels(lang);
        let (mut changes, phones_left_out) = phone_lines(
            lang,
            phones,
            &pick(
                lang,
                "the list can be accepted only there.",
                "목록 받아들이기도 Engram에서만 할 수 있습니다.",
            ),
        );
        let mut approve_in_app = false;
        let mut shortened = Vec::new();
        if let Some(hidden) = phones_left_out {
            approve_in_app = true;
            shortened.push((hidden.lines, vec![hidden.text]));
        }
        changes.push(ChangeLine::only(
            l.trusted,
            match lang {
                Lang::En => peers.len().to_string(),
                Lang::Ko => format!("{}대", peers.len()),
            },
        ));
        let in_full = LISTED_PCS - phones.len().min(LISTED_PCS);
        let mut rest = changes.len();
        for (i, peer) in peers.iter().enumerate() {
            changes.push(ChangeLine::only(l.name, quote(&peer.name)));
            changes.push(ChangeLine::only(l.id, peer.id.grouped()));
            changes.push(ChangeLine::only(
                l.address,
                address_text(lang, peer.address),
            ));
            if i < in_full {
                rest = changes.len();
            }
        }
        let more = peers.get(in_full..).unwrap_or_default();
        let hidden = more.len().saturating_sub(SHORT_PCS);
        approve_in_app |= hidden > 0;
        if !more.is_empty() {
            let named: Vec<String> = more
                .iter()
                .take(SHORT_PCS)
                .map(|peer| format!("{} …{}", quote(&peer.name), peer.id.end()))
                .collect();
            let compare = match (lang, named.len()) {
                (Lang::En, 1) => "The PC on the line above is shown with the end of its ID only, and an end can be made to match. Compare its full ID in Engram before accepting.".to_string(),
                (Lang::En, n) => format!("The {n} PCs on the line above are shown with the end of their ID only, and an end can be made to match. Compare their full IDs in Engram before accepting."),
                (Lang::Ko, n) => format!("바로 위 줄의 PC {n}대는 ID의 끝자리만 표시했고, 끝자리는 같게 만들 수 있습니다. 받아들이기 전에 Engram에서 전체 ID를 비교하세요."),
            };
            let mut lines = vec![format!("{}: {}", l.more, named.join(", ")), compare];
            if hidden > 0 {
                lines.push(match (lang, hidden) {
                    (Lang::En, 1) => "1 more PC is not shown here. Open Engram to see the whole list — it can be accepted only there.".to_string(),
                    (Lang::En, n) => format!("{n} more PCs are not shown here. Open Engram to see the whole list — it can be accepted only there."),
                    (Lang::Ko, n) => format!("PC {n}대는 여기에 더 표시하지 않았습니다. 전체 목록은 Engram에서 보세요 — 받아들이기도 Engram에서만 할 수 있습니다."),
                });
            }
            shortened.push((rest..changes.len(), lines));
        }
        if let Some(network) = network {
            changes.extend(network_lines(lang, network));
        }
        // "Turns on connections to other PCs" only where accepting does: the settings shown have the switch and a method on (a damaged file restarts
        //   from the defaults, whose switch is off).
        let enabled = !corrupt && network.is_some_and(|n| n.pcs_may_link() && n.endpoint_runs());
        let mut consequence = match (corrupt, enabled) {
            (false, true) => pick(
                lang,
                "Accepting turns on connections to other PCs, with this list as it is now. They stay off until it is accepted.",
                "받아들이면 지금 목록 그대로 다른 PC와의 연결이 켜집니다. 받아들이기 전에는 다른 PC와의 연결이 꺼져 있습니다.",
            ),
            (false, false) => pick(
                lang,
                "Accepting keeps this list as it is now. Connections to other PCs stay off until you turn on \u{201C}Connect with other PCs\u{201D} or, if it is on, a connection method.",
                "받아들이면 지금 목록이 그대로 유지됩니다. 다른 PC와의 연결은 꺼져 있습니다. 연결하려면 \u{300C}다른 PC와 연결\u{300D}을 켜세요. 이미 켜져 있으면 연결 방법을 하나 켜세요.",
            ),
            (true, _) => pick(
                lang,
                "Accepting starts an empty list with default network settings (the damaged file is set aside). Connections to other PCs stay off until you turn on \u{201C}Connect with other PCs\u{201D}.",
                "받아들이면 빈 목록과 기본 네트워크 설정으로 시작합니다(손상된 파일은 따로 보관됩니다). 다른 PC와의 연결은 꺼져 있습니다. 연결하려면 \u{300C}다른 PC와 연결\u{300D}을 켜세요.",
            ),
        };
        if !phones.is_empty() {
            let access = network.is_some_and(NetworkSettings::phones_may_link);
            consequence = format!("{consequence} {}", phones_follow(lang, access));
        }
        Wording {
            lang,
            caption: pick(
                lang,
                "Engram — accept the trusted list?",
                "Engram — 신뢰 PC 목록을 받아들이시겠습니까?",
            ),
            title: match corrupt {
                false => pick(
                    lang,
                    "The trusted list was changed outside Engram",
                    "신뢰 PC 목록이 Engram 밖에서 바뀌었습니다",
                ),
                true => pick(
                    lang,
                    "The trusted list file is damaged",
                    "신뢰 PC 목록 파일이 손상되었습니다",
                ),
            },
            asked_again: None,
            changes,
            shortened,
            compare_id: None,
            consequence,
            notes: Vec::new(),
            details: vec![request_detail(lang, request)],
            approve: match approve_in_app {
                true => Yes::InApp,
                false => Yes::Anywhere(pick(lang, "Accept", "받아들이기")),
            },
            deny: pick(lang, "Later", "나중에"),
            // ADR-0549 decision 5: "not this run" is on its card in Settings only.
            third: None,
        }
    })
}

/// The adopt question for one machine id (`others` = how many more machine ids hold an identity of this account; `saved` = the phones that
///   identity's list lets in). ★A list that cannot be read takes no yes★ — which phones it would let in cannot be shown, and the store refuses it
///   ([`super::super::store::PeerStore::adopt`]). Its third choice is "Start fresh" — ★the only question with three★ (ADR-0549 decision 7).
// ADR-0552 decision 3: one yes must not let in a phone nobody showed.
pub(crate) fn adopt_question(
    machine: &str,
    others: usize,
    saved: &SavedPhones,
    request: &str,
) -> Worded {
    Worded::new("adopt", |lang| {
        let l = labels(lang);
        let mut notes = Vec::new();
        let mut changes = vec![ChangeLine::only(l.machine, quote(machine))];
        let mut shortened = Vec::new();
        let mut follows = None;
        match saved {
            SavedPhones::Listed { phones, access } => {
                let (lines, left_out) = phone_lines(
                    lang,
                    phones,
                    &pick(
                        lang,
                        "the identity can be adopted only there.",
                        "신원 넘겨받기도 Engram에서만 할 수 있습니다.",
                    ),
                );
                if let Some(hidden) = left_out {
                    let at = changes.len();
                    shortened.push((
                        at + hidden.lines.start..at + hidden.lines.end,
                        vec![hidden.text],
                    ));
                }
                if !lines.is_empty() {
                    follows = Some(phones_follow(lang, *access));
                }
                changes.extend(lines);
                changes.push(ChangeLine::only(l.phone_access, on_off(lang, *access)));
            }
            SavedPhones::Damaged => notes.push(pick(
                lang,
                "The list saved with that identity is damaged, so the phones on it are not known. Adopting brings none of them along: you are then asked to start an empty list.",
                "그 신원과 함께 저장된 목록이 손상되어 거기에 있는 휴대폰을 알 수 없습니다. 넘겨받아도 그 휴대폰들은 따라오지 않습니다 — 이어서 빈 목록으로 시작할지 묻습니다.",
            )),
            SavedPhones::Unreadable(ListRefusal::ReadFailed(_)) => notes.push(pick(
                lang,
                "The list saved with that identity cannot be read right now, so the phones on it are not known and it cannot be adopted. Engram keeps trying, and asks again once the list can be read.",
                "그 신원과 함께 저장된 목록을 지금 읽을 수 없어 거기에 있는 휴대폰을 알 수 없고, 넘겨받을 수도 없습니다. Engram이 계속 다시 시도하며, 목록을 읽을 수 있게 되면 다시 묻습니다.",
            )),
            SavedPhones::Unreadable(ListRefusal::Newer { .. }) => notes.push(pick(
                lang,
                "The list saved with that identity was written by a newer Engram, so the phones on it are not known and this version cannot adopt it. Update Engram to adopt it.",
                "그 신원과 함께 저장된 목록은 더 새로운 Engram이 만든 것이라 거기에 있는 휴대폰을 알 수 없고, 이 버전으로는 넘겨받을 수 없습니다. 넘겨받으려면 Engram을 업데이트하세요.",
            )),
        }
        let consequence = match saved {
            SavedPhones::Unreadable(_) => pick(
                lang,
                "The saved identity cannot be adopted now. Start fresh gives this PC a new ID and an empty trusted list; the saved identity stays as it is, and you add the other PCs here and this PC's new ID on each of them.",
                "저장된 신원을 지금은 넘겨받을 수 없습니다. \u{300C}새로 시작\u{300D}을 고르면 현재 PC에 새 ID와 빈 신뢰 PC 목록이 생기고 저장된 신원은 그대로 남습니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 새 ID를 추가하세요.",
            ),
            SavedPhones::Listed { .. } | SavedPhones::Damaged => pick(
                lang,
                "Adopt makes it this PC's identity (its ID and trusted list). If that identity still runs on another PC, two PCs would share one ID — then choose Start fresh: this PC gets a new ID and an empty trusted list, the saved identity stays as it is, and you add the other PCs here and this PC's new ID on each of them.",
                "넘겨받으면 그 신원(ID와 신뢰 PC 목록)이 현재 PC의 것이 됩니다. 그 신원이 다른 PC에서 아직 쓰이고 있다면 두 PC가 한 ID를 함께 쓰게 됩니다 — 그럴 때는 \u{300C}새로 시작\u{300D}을 고르세요: 현재 PC에 새 ID와 빈 신뢰 PC 목록이 생기고 저장된 신원은 그대로 남습니다. 연결할 PC를 여기에서 추가하고, 각 PC에서도 새 ID를 추가하세요.",
            ),
        };
        let approve = match (saved, shortened.is_empty()) {
            (SavedPhones::Unreadable(_), _) => Yes::Refused,
            (_, false) => Yes::InApp,
            (_, true) => Yes::Anywhere(pick(lang, "Adopt", "넘겨받기")),
        };
        if others > 0 {
            notes.push(match lang {
                Lang::En => format!("{others} other machine ids also hold an identity of this account — this question asks about one at a time."),
                Lang::Ko => format!("다른 기기 ID {others}개에도 이 계정의 신원이 있습니다 — 하나씩 묻습니다."),
            });
        }
        Wording {
            lang,
            caption: pick(
                lang,
                "Engram — adopt the saved identity?",
                "Engram — 저장된 신원을 넘겨받으시겠습니까?",
            ),
            title: pick(
                lang,
                "This Windows account has an identity saved under another machine id",
                "현재 Windows 계정에 다른 기기 ID로 저장된 신원이 있습니다",
            ),
            asked_again: None,
            changes,
            shortened,
            compare_id: None,
            consequence: [Some(consequence), follows]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            notes,
            details: vec![request_detail(lang, request)],
            approve,
            deny: pick(lang, "Not this run", "이번 실행에서는 묻지 않기"),
            third: Some(pick(lang, "Start fresh", "새로 시작")),
        }
    })
}

// hangul-ok-end
