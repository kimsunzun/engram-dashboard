//! What the program in a terminal says of itself, by what it prints: the OSC sequences of its output, each read by the rules a
//!   harness's manifest picks with the vendor's values — [`WorkingRule`], whether it works, and [`InputReadyRule`], whether it takes
//!   input. [`ReportWatch`] keeps the last answer of the first in a flag and reports the first hit of the second.
//!
//! ★The output pump runs this, the only reader of the PTY★ (ADR-0216 decisions 2 - 4): it never panics, blocks, takes a lock or
//!   logs what a sequence says, and it only looks at the bytes the viewers get.
//! "Works" is advice: it decides whether a person's stop asks first. ★"Takes input" holds mail★: until its first hit no letter is written
//!   to the terminal. A sequence that is no report changes nothing.
// ADR-0004
// ADR-0579
// ADR-0590

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[cfg(test)]
mod tests;

/// A longer sequence, from its `ESC ]` to its terminator, is dropped: the limit of OSC 7501, and a title is far shorter.
const MAX_SEQUENCE: usize = 4096;
/// `ESC ]`.
const INTRODUCER: usize = 2;
/// What fits between the introducer and the shorter terminator.
const MAX_BODY: usize = MAX_SEQUENCE - INTRODUCER - 1;

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;
const ESC: u8 = 0x1b;

/// Which sequence says whether the program works, and how. A sequence it does not name is no report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingRule(Rule);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Rule {
    Osc7501,
    /// Inclusive ranges of the characters that mean "works".
    TitleSign(Vec<(char, char)>),
}

impl WorkingRule {
    /// `osc7501`: the program status protocol (https://www.superlogical.com/rex/docs/build/program-status). Only the record without
    ///   an `id` counts: the program itself, not a part of it.
    pub fn osc7501() -> Self {
        Self(Rule::Osc7501)
    }

    /// `title-sign`: the program works while its title (OSC 0 or 2) starts with a character of `signs` and a space. `Err` = no
    ///   range, or one whose ends are the wrong way round.
    pub fn title_sign(signs: Vec<(char, char)>) -> Result<Self, String> {
        Ok(Self(Rule::TitleSign(checked_signs(signs)?)))
    }

    /// Whether the program works by this sequence's body; `None` = the sequence is no report.
    fn read(&self, body: &[u8]) -> Option<bool> {
        match &self.0 {
            Rule::Osc7501 => program_status(body),
            Rule::TitleSign(signs) => title_sign(body, signs),
        }
    }
}

/// Which title says that the program takes input: one that starts with a character of these inclusive ranges and a space.
/// ★Only the first hit of an incarnation counts★ ([`ReportWatch`]): such a title can also stand later, while a question waits for the person.
// ADR-0590
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputReadyRule(Vec<(char, char)>);

impl InputReadyRule {
    /// `title-sign`, checked as [`WorkingRule::title_sign`].
    pub fn title_sign(signs: Vec<(char, char)>) -> Result<Self, String> {
        Ok(Self(checked_signs(signs)?))
    }

    fn takes_input(&self, body: &[u8]) -> bool {
        title_sign(body, &self.0) == Some(true)
    }
}

fn checked_signs(signs: Vec<(char, char)>) -> Result<Vec<(char, char)>, String> {
    if signs.is_empty() {
        return Err("title-sign names no sign".to_owned());
    }
    if let Some((from, to)) = signs.iter().find(|(from, to)| from > to) {
        return Err(format!(
            "title-sign range U+{:04X} - U+{:04X} is the wrong way round",
            u32::from(*from),
            u32::from(*to)
        ));
    }
    Ok(signs)
}

/// By the protocol whitespace around a key or a value is removed, a malformed pair is skipped, the last of a repeated key wins, and a report
///   without a state it knows is ignored. So is every report with an `id` key, ★a malformed one too★: it is about a part of the program and
///   must not pass for the program's own.
/// Not checked: the text of `msg` and `title` and the limits of a single key or value, for which the protocol discards a report — such a
///   report changes a question at most.
fn program_status(body: &[u8]) -> Option<bool> {
    let record = body.strip_prefix(b"7501;")?;
    let mut state = None;
    for pair in record.split(|&b| b == b':') {
        let mut halves = pair.splitn(2, |&b| b == b'=').map(<[u8]>::trim_ascii);
        match (halves.next(), halves.next()) {
            (Some(b"id"), _) => return None,
            (Some(b"state"), Some(value)) if value.iter().all(in_value_set) => state = Some(value),
            _ => {}
        }
    }
    match state? {
        b"working" | b"blocked" => Some(true),
        b"idle" | b"done" | b"error" | b"clear" => Some(false),
        _ => None,
    }
}

fn in_value_set(byte: &u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_.,+/=-".contains(byte)
}

fn title_sign(body: &[u8], signs: &[(char, char)]) -> Option<bool> {
    let title = body
        .strip_prefix(b"0;")
        .or_else(|| body.strip_prefix(b"2;"))?;
    let mut chars = title
        .utf8_chunks()
        .next()
        .map_or("", |chunk| chunk.valid())
        .chars();
    let listed = chars
        .next()
        .is_some_and(|c| signs.iter().any(|(from, to)| (*from..=*to).contains(&c)));
    Some(listed && chars.next() == Some(' '))
}

/// Reads one terminal's output, once, by the rules its harness has.
pub(crate) struct ReportWatch {
    osc: OscReader,
    works: Option<WorkingRule>,
    working: Arc<AtomicBool>,
    /// `None` = the harness names no sign, or the first hit was reported.
    input_ready: Option<InputReadyRule>,
}

impl ReportWatch {
    /// `None` = no rule, so nothing reads the output. What `works` answers goes into `working`.
    pub(crate) fn new(
        works: Option<WorkingRule>,
        input_ready: Option<InputReadyRule>,
        working: Arc<AtomicBool>,
    ) -> Option<Self> {
        (works.is_some() || input_ready.is_some()).then(|| Self {
            osc: OscReader::new(),
            works,
            working,
            input_ready,
        })
    }

    /// The next bytes of the output, cut anywhere. `true` = they hold the first sequence that says the program takes input; no later call
    ///   answers `true` again.
    // ADR-0590
    #[must_use]
    pub(crate) fn look(&mut self, bytes: &[u8]) -> bool {
        let (works, working, input_ready) = (&self.works, &self.working, &self.input_ready);
        let mut takes_input = false;
        self.osc.read(bytes, |body| {
            if let Some(works) = works.as_ref().and_then(|rule| rule.read(body)) {
                working.store(works, Ordering::Relaxed);
            }
            takes_input |= input_ready
                .as_ref()
                .is_some_and(|rule| rule.takes_input(body));
        });
        if takes_input {
            self.input_ready = None;
        }
        takes_input
    }
}

/// Finds the OSC sequences in a terminal's output, over any number of reads. A sequence ends with BEL or `ESC \`; one that is too long
///   or broken off by CAN, SUB or another escape sequence is dropped.
/// ★The one-byte terminator 0x9C is not taken★: in UTF-8 it is a part of characters, among them signs that titles start with.
struct OscReader {
    at: At,
    /// The body so far; it never grows past its first allocation.
    body: Vec<u8>,
}

#[derive(Clone, Copy)]
enum At {
    /// Outside a sequence, or in the rest of a dropped one.
    Outside,
    /// After an ESC outside a sequence.
    Escape,
    Body,
    /// After an ESC in a body: its terminator, or another sequence that breaks it off.
    BodyEscape,
}

impl OscReader {
    fn new() -> Self {
        Self {
            at: At::Outside,
            body: Vec::with_capacity(MAX_BODY),
        }
    }

    /// Hands the body of each sequence that ends in `bytes` to `found`.
    fn read(&mut self, bytes: &[u8], mut found: impl FnMut(&[u8])) {
        for &byte in bytes {
            self.at = match (self.at, byte) {
                (At::BodyEscape, b'\\') => {
                    if INTRODUCER + self.body.len() + 2 <= MAX_SEQUENCE {
                        found(&self.body);
                    }
                    At::Outside
                }
                (At::Escape | At::BodyEscape, b']') => {
                    self.body.clear();
                    At::Body
                }
                (At::Outside | At::Escape | At::BodyEscape, ESC) => At::Escape,
                (At::Outside | At::Escape | At::BodyEscape, _) => At::Outside,
                (At::Body, BEL) => {
                    found(&self.body);
                    At::Outside
                }
                (At::Body, ESC) => At::BodyEscape,
                (At::Body, CAN | SUB) => At::Outside,
                (At::Body, _) if self.body.len() == MAX_BODY => At::Outside,
                (At::Body, _) => {
                    self.body.push(byte);
                    At::Body
                }
            };
        }
    }
}
