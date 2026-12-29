//! The frames that wait for the page, one short wait per window — a plain value: the time is passed in and what leaves goes to the caller's `send`. The connection driver holds the one instance, ends the waits on its clock and flushes before it does anything else the page can see (`connection.rs` module doc).
//!
//! - ★Format of one Channel message, always★: a sequence of `[length: u32 big endian][frame bytes]`; one frame is a sequence of one. Frame bytes are untouched — daemon output frames and replay markers alike. The page takes it apart in one place, `splitOutputMessage` (`src/api/outputBatch.ts`); `output_batch_golden.json` is checked by both sides.
//! - ★Limit★: a message of more than one frame stays under [`MESSAGE_LIMIT`], length prefixes counted. Tauri evaluates a Channel body below that size as a script, in line with the events; the page fetches a larger one in a second round trip, which has no order against them. A frame that reaches the limit by itself goes alone, as it would without a batch.
//! - ★Order★: the frames of one window leave in the order they came, none skipped or doubled. A window's wait never holds another window's frames.
// ADR-0560

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::output_router::WindowLabel;

/// How long the frames behind one that left are collected — VS Code's value (ADR-0560).
pub(super) const OUTPUT_WAIT: Duration = Duration::from_millis(5);

/// The Channel body size from which the page fetches the body instead of getting it in the script (tauri 2.11.3 `ipc/channel.rs`).
const MESSAGE_LIMIT: usize = 1024;

const LENGTH_PREFIX: usize = size_of::<u32>();

/// One window's running wait: a message left less than [`OUTPUT_WAIT`] before `ends`.
struct Wait {
    ends: Instant,
    /// The message built so far; empty while nothing waits.
    held: Vec<u8>,
}

impl Wait {
    fn hold(&mut self, frame: &[u8]) {
        // The daemon link's frame limit is far below 4 GiB.
        self.held
            .extend_from_slice(&(frame.len() as u32).to_be_bytes());
        self.held.extend_from_slice(frame);
    }

    /// Sends what waits; `false` when nothing did. The wait itself goes on.
    fn send(&mut self, label: &WindowLabel, send: &mut dyn FnMut(&WindowLabel, &[u8])) -> bool {
        if self.held.is_empty() {
            return false;
        }
        send(label, &self.held);
        self.held.clear();
        // A large frame must not stay behind as spare capacity.
        self.held.shrink_to(MESSAGE_LIMIT);
        true
    }
}

#[derive(Default)]
pub(super) struct OutputBatch {
    /// The windows with a running wait.
    waits: HashMap<WindowLabel, Wait>,
}

impl OutputBatch {
    /// Takes one frame for the windows `labels`: at once to a window with no running wait, which opens one; otherwise it waits, and
    /// what waited before it goes first when both would not fit in one message. Waits already over are ended first, so frames that
    /// keep coming cannot hold a due message back.
    pub(super) fn push(
        &mut self,
        labels: &[WindowLabel],
        frame: &[u8],
        now: Instant,
        send: &mut dyn FnMut(&WindowLabel, &[u8]),
    ) {
        self.send_due(now, send);
        for label in labels {
            match self.waits.get_mut(label) {
                None => {
                    let mut wait = Wait {
                        ends: now + OUTPUT_WAIT,
                        held: Vec::with_capacity(LENGTH_PREFIX + frame.len()),
                    };
                    wait.hold(frame);
                    wait.send(label, send);
                    self.waits.insert(label.clone(), wait);
                }
                Some(wait) => {
                    if wait.held.len() + LENGTH_PREFIX + frame.len() >= MESSAGE_LIMIT {
                        wait.send(label, send);
                    }
                    wait.hold(frame);
                    if wait.held.len() >= MESSAGE_LIMIT {
                        wait.send(label, send);
                    }
                }
            }
        }
    }

    /// Ends the waits that are over at `now`: what waited leaves and opens a new wait; a wait with nothing in it closes.
    pub(super) fn send_due(&mut self, now: Instant, send: &mut dyn FnMut(&WindowLabel, &[u8])) {
        self.waits.retain(|label, wait| {
            if wait.ends > now {
                return true;
            }
            wait.ends = now + OUTPUT_WAIT;
            wait.send(label, send)
        });
    }

    /// Sends everything that waits; the running waits go on.
    pub(super) fn flush(&mut self, send: &mut dyn FnMut(&WindowLabel, &[u8])) {
        for (label, wait) in &mut self.waits {
            wait.send(label, send);
        }
    }

    /// When the next wait ends — call [`Self::send_due`] then. `None` = no wait runs.
    pub(super) fn next_due(&self) -> Option<Instant> {
        self.waits.values().map(|wait| wait.ends).min()
    }
}

/// The frames of one Channel message — the page's `splitOutputMessage`, for tests of what the driver sends.
#[cfg(test)]
pub(super) fn frames_in(message: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    let mut rest = message;
    while !rest.is_empty() {
        let (length, behind) = rest.split_at(LENGTH_PREFIX);
        let length = u32::from_be_bytes(length.try_into().unwrap()) as usize;
        let (frame, behind) = behind.split_at(length);
        frames.push(frame.to_vec());
        rest = behind;
    }
    frames
}

#[cfg(test)]
mod tests {
    use engram_dashboard_protocol::{encode_structured_frame, encode_terminal_frame, AgentId};

    use super::*;
    use crate::daemon_client::replay_flight::{encode_marker_frame, Marker, PtyFacts, PtySizeFrom};

    /// The batch with its own time and what it sent: `(window, frames of the message)` per message.
    struct Bench {
        batch: OutputBatch,
        now: Instant,
        sent: Vec<(WindowLabel, Vec<Vec<u8>>)>,
    }

    impl Bench {
        fn new() -> Self {
            Self {
                batch: OutputBatch::default(),
                now: Instant::now(),
                sent: Vec::new(),
            }
        }

        fn push(&mut self, label: &str, frame: &[u8]) {
            self.push_to(&[label], frame);
        }

        fn push_to(&mut self, labels: &[&str], frame: &[u8]) {
            let labels: Vec<WindowLabel> = labels.iter().map(|l| l.to_string()).collect();
            let sent = &mut self.sent;
            self.batch.push(&labels, frame, self.now, &mut |label, m| {
                sent.push((label.clone(), frames_in(m)))
            });
        }

        fn advance(&mut self, by: Duration) {
            self.now += by;
        }

        fn send_due(&mut self) {
            let sent = &mut self.sent;
            self.batch.send_due(self.now, &mut |label, m| {
                sent.push((label.clone(), frames_in(m)))
            });
        }

        fn flush(&mut self) {
            let sent = &mut self.sent;
            self.batch
                .flush(&mut |label, m| sent.push((label.clone(), frames_in(m))));
        }

        /// The messages sent since the last look, each as its window and its frames as text.
        fn sent(&mut self) -> Vec<String> {
            self.sent
                .drain(..)
                .map(|(label, frames)| {
                    let frames: Vec<_> = frames
                        .iter()
                        .map(|frame| String::from_utf8_lossy(frame).into_owned())
                        .collect();
                    format!("{label}:{}", frames.join(","))
                })
                .collect()
        }

        /// The frame lengths of the messages sent since the last look.
        fn sent_lengths(&mut self) -> Vec<Vec<usize>> {
            self.sent
                .drain(..)
                .map(|(_, frames)| frames.iter().map(Vec::len).collect())
                .collect()
        }
    }

    const MOMENT: Duration = Duration::from_micros(1);

    #[test]
    fn the_first_frame_leaves_at_once_and_the_ones_behind_it_leave_together_when_the_wait_ends() {
        let mut b = Bench::new();
        assert_eq!(b.batch.next_due(), None);
        b.push("main", b"a");
        assert_eq!(b.sent(), ["main:a"]);
        assert_eq!(b.batch.next_due(), Some(b.now + OUTPUT_WAIT));

        b.push("main", b"b");
        b.push("main", b"c");
        b.advance(OUTPUT_WAIT - MOMENT);
        b.send_due();
        assert_eq!(b.sent(), [""; 0], "the wait still runs");
        b.advance(MOMENT);
        b.send_due();
        assert_eq!(b.sent(), ["main:b,c"]);

        b.push("main", b"d");
        assert_eq!(b.sent(), [""; 0], "what left opened a new wait");
        b.advance(OUTPUT_WAIT);
        b.send_due();
        assert_eq!(b.sent(), ["main:d"]);
        b.advance(OUTPUT_WAIT);
        b.send_due();
        assert_eq!(b.batch.next_due(), None, "nothing waited — it closed");
        b.push("main", b"e");
        assert_eq!(b.sent(), ["main:e"], "at once again");
    }

    #[test]
    fn a_frame_that_comes_after_the_wait_ended_sends_what_is_due_first() {
        let mut b = Bench::new();
        b.push("main", b"a");
        b.push("main", b"b");
        b.push("popup-1", b"x");
        b.push("popup-1", b"y");
        b.sent();
        b.advance(OUTPUT_WAIT);
        b.push("main", b"c");
        let mut sent = b.sent();
        sent.sort();
        assert_eq!(
            sent,
            ["main:b", "popup-1:y"],
            "due in every window; c waits in the wait that b opened"
        );
        b.advance(OUTPUT_WAIT);
        b.push("main", b"d");
        assert_eq!(b.sent(), ["main:c"]);
    }

    #[test]
    fn a_message_of_several_frames_stays_under_the_limit_and_a_frame_that_reaches_it_goes_alone() {
        let frame = |length: usize| vec![b'x'; length];
        // [frames behind the first one] → [messages], as frame lengths.
        let cases: [(&[usize], &[&[usize]]); 6] = [
            (&[1019, 1], &[&[1019], &[1]]),
            (&[1020, 1], &[&[1020], &[1]]),
            // 4 + 500 + 4 + 515 = 1,023, then 1,024.
            (&[500, 515], &[&[500, 515]]),
            (&[500, 516], &[&[500], &[516]]),
            (&[10, 5000, 11, 12], &[&[10], &[5000], &[11, 12]]),
            (&[5000, 5000], &[&[5000], &[5000]]),
        ];
        for (pushed, expected) in cases {
            let mut b = Bench::new();
            b.push("main", &frame(1));
            b.sent();
            let due = b.batch.next_due();
            for length in pushed {
                b.push("main", &frame(*length));
            }
            assert_eq!(
                b.batch.next_due(),
                due,
                "{pushed:?}: an early send leaves the wait"
            );
            b.advance(OUTPUT_WAIT);
            b.send_due();
            assert_eq!(b.sent_lengths(), expected, "{pushed:?}");
        }
    }

    // What the edge above cannot tell apart by itself: a lone frame of 1,019 bytes waits, one of 1,020 does not.
    #[test]
    fn a_lone_frame_waits_only_while_its_message_is_under_the_limit() {
        for (length, waits) in [(1019, true), (1020, false)] {
            let mut b = Bench::new();
            b.push("main", b"a");
            b.sent();
            b.push("main", &vec![b'x'; length]);
            assert_eq!(b.sent_lengths().is_empty(), waits, "{length}");
        }
    }

    #[test]
    fn two_windows_have_waits_of_their_own() {
        let mut b = Bench::new();
        b.push("main", b"a");
        b.advance(OUTPUT_WAIT / 2);
        b.push_to(&["main", "popup-1"], b"b");
        assert_eq!(
            b.sent(),
            ["main:a", "popup-1:b"],
            "main's wait does not delay the popup"
        );
        b.push("popup-1", b"c");
        assert_eq!(b.batch.next_due(), Some(b.now + OUTPUT_WAIT / 2));
        b.advance(OUTPUT_WAIT / 2);
        b.send_due();
        assert_eq!(b.sent(), ["main:b"], "only main's wait is over");
        assert_eq!(b.batch.next_due(), Some(b.now + OUTPUT_WAIT / 2));
        b.advance(OUTPUT_WAIT / 2);
        b.send_due();
        assert_eq!(b.sent(), ["popup-1:c"]);
    }

    #[test]
    fn a_flush_leaves_nothing_behind_and_the_wait_running() {
        let mut b = Bench::new();
        b.push("main", b"a");
        b.push("main", b"b");
        b.push("main", b"c");
        b.sent();
        let due = b.batch.next_due();
        b.flush();
        assert_eq!(b.sent(), ["main:b,c"]);
        b.flush();
        assert_eq!(b.sent(), [""; 0]);
        assert_eq!(b.batch.next_due(), due);
        b.push("main", b"d");
        assert_eq!(b.sent(), [""; 0], "the wait still runs");
        b.advance(OUTPUT_WAIT);
        b.send_due();
        assert_eq!(b.sent(), ["main:d"]);
    }

    #[test]
    fn no_window_no_wait() {
        let mut b = Bench::new();
        b.push_to(&[], b"a");
        assert_eq!(b.sent(), [""; 0]);
        assert_eq!(b.batch.next_due(), None);
    }

    /// `output_batch_golden.json` — `src/api/outputBatch.test.ts` reads the same file.
    #[derive(serde::Deserialize)]
    struct Golden {
        agent_id: AgentId,
        frames: Vec<String>,
        message: String,
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    // The marker stands between the frames as it came, so the page meets it in its place.
    #[test]
    fn the_message_is_byte_for_byte_the_golden_one_the_page_reads() {
        let golden: Golden = serde_json::from_str(include_str!("output_batch_golden.json"))
            .expect("the golden file reads");
        let frames = [
            encode_terminal_frame(golden.agent_id, 3, 5, b"one"),
            encode_marker_frame(
                golden.agent_id,
                3,
                Marker {
                    generation: 9,
                    truncated: true,
                    failed: false,
                    continues_conversation: false,
                    replay_from: 5,
                    pty: Some(PtyFacts {
                        cols: 120,
                        rows: 36,
                        conpty: true,
                    }),
                    pty_sizes: vec![
                        PtySizeFrom {
                            from_seq: 5,
                            cols: 80,
                            rows: 24,
                        },
                        PtySizeFrom {
                            from_seq: 6,
                            cols: 120,
                            rows: 36,
                        },
                    ],
                },
            ),
            encode_structured_frame(golden.agent_id, 3, 6, b"{}"),
        ];
        assert_eq!(frames.each_ref().map(|f| hex(f)).to_vec(), golden.frames);

        let main = ["main".to_owned()];
        let now = Instant::now();
        let mut batch = OutputBatch::default();
        batch.push(&main, b"opens the wait", now, &mut |_, _| {});
        for frame in &frames {
            batch.push(&main, frame, now, &mut |_, m| panic!("sent early: {m:?}"));
        }
        let mut messages = Vec::new();
        batch.flush(&mut |_, message| messages.push(hex(message)));
        assert_eq!(messages, [golden.message]);
    }
}
