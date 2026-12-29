//! Whether a terminal's program has bracketed paste (mode 2004) switched on, read from console bytes the replay ring has dropped.
//!
//! A program that runs for long loses its `ESC[?2004h` with the ring's old output. A viewer attached after that would take it for one without
//!   the mode and send it a pasted text with bare line breaks, which run. So the ring feeds every dropped chunk in here and puts
//!   [`BracketedPaste::lead_in`] in front of what is left.
//!
//! Reads what xterm.js reads, no more: the mode set or reset also among other modes of one sequence, and both resets (`ESC c`, `ESC[!p`).
//!   An ESC starts a sequence anywhere, also inside a title or another string, so strings need no state of their own.
//! Not read: the one-character form of `ESC[` (U+009B). No program was seen to use it.
// ADR-0584

const ESC: u8 = 0x1b;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// A sequence longer than this is given up: it is no mode switch, and a program could send one without an end.
const OPEN_SEQUENCE_MAX: usize = 256;

#[derive(Default)]
pub(crate) struct BracketedPaste {
    /// `None` = the program never switched it.
    on: Option<bool>,
    /// The start of a sequence whose end is not here yet, from its ESC on. Empty = outside one.
    open: Vec<u8>,
}

impl BracketedPaste {
    pub fn feed(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.open.is_empty() {
                let Some(at) = bytes.iter().position(|&b| b == ESC) else {
                    return;
                };
                self.open.push(ESC);
                bytes = &bytes[at + 1..];
            } else {
                self.step(bytes[0]);
                bytes = &bytes[1..];
            }
        }
    }

    /// One byte inside a sequence.
    fn step(&mut self, byte: u8) {
        match byte {
            ESC => {
                self.open.clear();
                self.open.push(ESC);
            }
            CAN | SUB => self.open.clear(),
            // Carried out where it stands; the sequence goes on.
            0x00..=0x1f | 0x7f => {}
            0x20..=0x7e if self.is_open_after(byte) => {
                if self.open.len() < OPEN_SEQUENCE_MAX {
                    self.open.push(byte);
                } else {
                    self.open.clear();
                }
            }
            _ => {
                if byte < 0x80 {
                    self.close(byte);
                }
                self.open.clear();
            }
        }
    }

    fn is_open_after(&self, byte: u8) -> bool {
        match self.open.get(1) {
            None => byte == b'[' || byte < 0x30,
            Some(b'[') => byte < 0x40,
            // `ESC ( c` names a character set: the bytes between belong to it.
            Some(_) => byte < 0x30,
        }
    }

    fn close(&mut self, last: u8) {
        let switched = match (&self.open[1..], last) {
            ([], b'c') => Some(false),
            ([b'[', b'?', modes @ ..], b'h' | b'l') if names_bracketed_paste(modes) => {
                Some(last == b'h')
            }
            ([b'[', numbers @ .., b'!'], b'p') if numbers.iter().all(|b| is_number_part(*b)) => {
                Some(false)
            }
            _ => None,
        };
        // A reset of a program that never switched the mode leaves nothing to say.
        if let Some(on) = switched.filter(|on| *on || self.on.is_some()) {
            self.on = Some(on);
        }
    }

    /// What a viewer needs in front of the bytes that follow the dropped ones: the mode as it stands there, then the sequence the cut went
    ///   through. "Off" is said too: a viewer that was away for longer than the ring reaches back still has the mode of before.
    pub fn lead_in(&self) -> Vec<u8> {
        let mode: &[u8] = match self.on {
            None => b"",
            Some(true) => b"\x1b[?2004h",
            Some(false) => b"\x1b[?2004l",
        };
        [mode, &self.open].concat()
    }
}

fn is_number_part(byte: u8) -> bool {
    matches!(byte, b'0'..=b'9' | b';' | b':')
}

fn names_bracketed_paste(modes: &[u8]) -> bool {
    modes.iter().all(|b| is_number_part(*b))
        && modes.split(|b| *b == b';').any(|mode| {
            std::str::from_utf8(mode)
                .ok()
                .and_then(|mode| mode.parse::<u32>().ok())
                == Some(2004)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &[u8] = b"\x1b[?2004h";
    const OFF: &[u8] = b"\x1b[?2004l";

    fn after(chunks: &[&[u8]]) -> Vec<u8> {
        let mut paste = BracketedPaste::default();
        for chunk in chunks {
            paste.feed(chunk);
        }
        paste.lead_in()
    }

    #[test]
    fn the_last_switch_counts() {
        for (bytes, lead_in) in [
            (&b"plain text"[..], &b""[..]),
            (b"\x1b[?2004h", ON),
            (b"prompt\x1b[?2004h$ ", ON),
            (b"\x1b[?2004h$ ls\x1b[?2004l\r\n", OFF),
            (b"\x1b[?2004h\x1b[?2004l\x1b[?2004h", ON),
            (b"\x1b[?1049;2004h", ON),
            (b"\x1b[?2004;25h", ON),
            (b"\x1b[?2004h\x1b[?25;2004;1l", OFF),
            (b"\x1b[?2\n004h", ON),
        ] {
            assert_eq!(after(&[bytes]), lead_in, "{}", bytes.escape_ascii());
        }
    }

    #[test]
    fn what_only_looks_like_a_switch_does_not_count() {
        for bytes in [
            &b"[?2004h"[..],
            b"\x1b[2004h",
            b"\x1b[?20041h",
            b"\x1b[?12004h",
            b"\x1b[?1;25h",
            b"\x1b[?2004$p",
            b"\x1b[?2004\x18h",
            b"\x1b[?20\x1b[?04h",
            b"\x1b]0;[?2004h\x07",
        ] {
            assert_eq!(after(&[bytes]), b"", "{}", bytes.escape_ascii());
        }
    }

    #[test]
    fn both_resets_switch_it_off_and_nothing_near_them_does() {
        for reset in [&b"\x1bc"[..], b"\x1b[!p", b"\x1b[0!p"] {
            assert_eq!(after(&[ON, reset]), OFF, "{}", reset.escape_ascii());
            assert_eq!(after(&[reset]), b"", "never on: {}", reset.escape_ascii());
        }
        for other in [
            &b"\x1b(c"[..],
            b"\x1b[c",
            b"\x1b[?1$p",
            b"\x1b[p",
            b"\x1b]c\x07",
        ] {
            assert_eq!(after(&[ON, other]), ON, "{}", other.escape_ascii());
        }
    }

    #[test]
    fn a_switch_cut_anywhere_is_whole_with_the_bytes_that_follow() {
        for cut in 1..ON.len() {
            assert_eq!(after(&[&ON[..cut], &ON[cut..]]), ON, "cut at {cut}");
            assert_eq!(after(&[&ON[..cut]]), &ON[..cut], "the end is still to come");
            assert_eq!(
                after(&[ON, &OFF[..cut]]),
                [ON, &OFF[..cut]].concat(),
                "the mode of before, then the open sequence"
            );
        }
    }

    #[test]
    fn a_sequence_without_an_end_is_given_up() {
        let endless = [b"\x1b[?".to_vec(), vec![b'1'; OPEN_SEQUENCE_MAX * 4]].concat();
        assert_eq!(after(&[ON, &endless]), ON);
        assert_eq!(after(&[&endless, ON]), ON);
    }
}
