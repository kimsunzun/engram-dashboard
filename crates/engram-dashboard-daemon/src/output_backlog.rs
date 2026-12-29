//! What one output subscription has queued on its link and not yet written — the daemon's side of the pause of a terminal agent that
//!   outruns its viewer (the gate it reports to: agent `output_pause`).
//!
//! A frame is counted before it is offered to the queue, and its [`BacklogPermit`] travels in the queue item. Written, refused, or
//!   thrown away with the queue: every way a frame can end drops the permit. ★That drop is the only place a frame is taken off★ — a
//!   count left behind keeps the agent paused for good.
//!
//! ★The lock is a leaf, and it is released before the gate is told★ — a permit may drop anywhere: on the link's writer, under the
//!   subscribers lock (a refused replay frame), on whoever throws the queue away. Reports that cross on the way are put in order by
//!   their step, not by a lock around them.
// ADR-0562
// ADR-0006

use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;

/// When a subscription turns behind and when it is free again: behind once ★either★ measure passes its high mark, free once ★both★ are
///   at or under their low marks.
pub(crate) struct Marks {
    pub(crate) high_bytes: usize,
    pub(crate) low_bytes: usize,
    pub(crate) high_frames: usize,
    pub(crate) low_frames: usize,
}

/// Between VS Code's 100,000 characters and the 500K at most of xterm.js's guide; a viewer on the same PC stays far below them. `high_frames` is part of the sum of `link::server`'s `CONN_TX_CAP`: change both together.
// ADR-0562
pub(crate) const MARKS: Marks = Marks {
    high_bytes: 500_000,
    low_bytes: 100_000,
    high_frames: 1_024,
    low_frames: 256,
};

/// Where a phone's subscription ends while the PC's app views the same agent and so sets its speed: a whole replay (the agent ring's 4,096
///   events, 2 MiB) and a live share. Alone, a phone pauses its agent long before.
// ADR-0563
pub(crate) const PHONE_ENDS_AT: Backlogged = Backlogged {
    bytes: 2 * 1024 * 1024 + MARKS.high_bytes,
    frames: 4_096 + MARKS.high_frames,
};

/// An amount counted and not yet written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Backlogged {
    pub(crate) bytes: usize,
    pub(crate) frames: usize,
}

/// Takes a transition: its step number, which grows with each, and whether the subscription is now behind.
type Report = Arc<dyn Fn(u64, bool) + Send + Sync>;

pub(crate) struct OutputBacklog {
    marks: Marks,
    state: Mutex<State>,
}

/// ★One lock over all of it★ — were the counts and the latch apart, the writer could drain to zero just before the latch is set, and
///   nothing would clear it.
#[derive(Default)]
struct State {
    bytes: usize,
    frames: usize,
    behind: bool,
    step: u64,
    report: Option<Report>,
}

impl OutputBacklog {
    pub(crate) fn new(marks: Marks) -> Arc<Self> {
        Arc::new(Self {
            marks,
            state: Mutex::default(),
        })
    }

    /// Where the transitions go from here on.
    pub(crate) fn report_to(&self, report: impl Fn(u64, bool) + Send + Sync + 'static) {
        sync::lock(&self.state).report = Some(Arc::new(report));
    }

    /// Counts one frame of `bytes` payload bytes until the permit drops. ★Call it before the frame is offered★ — the writer can be done
    ///   with a frame before the offer returns.
    pub(crate) fn count(self: &Arc<Self>, bytes: usize) -> BacklogPermit {
        self.change(|state| {
            state.bytes += bytes;
            state.frames += 1;
        });
        BacklogPermit {
            backlog: self.clone(),
            bytes,
        }
    }

    /// Whether ★either★ measure is at `limit` or above it.
    pub(crate) fn reaches(&self, limit: Backlogged) -> bool {
        let state = sync::lock(&self.state);
        state.bytes >= limit.bytes || state.frames >= limit.frames
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let turned = {
            let mut state = sync::lock(&self.state);
            change(&mut state);
            let turns = if state.behind {
                state.bytes <= self.marks.low_bytes && state.frames <= self.marks.low_frames
            } else {
                state.bytes > self.marks.high_bytes || state.frames > self.marks.high_frames
            };
            if turns {
                state.behind = !state.behind;
                state.step += 1;
            }
            let report = state.report.clone().filter(|_| turns);
            report.map(|report| (report, state.step, state.behind))
        };
        if let Some((report, step, behind)) = turned {
            report(step, behind);
        }
    }

    #[cfg(test)]
    pub(crate) fn counted(&self) -> (usize, usize) {
        let state = sync::lock(&self.state);
        (state.bytes, state.frames)
    }

    #[cfg(test)]
    pub(crate) fn steps(&self) -> u64 {
        sync::lock(&self.state).step
    }
}

/// One counted frame. ★It holds the backlog alone★ — never the sink or the link: it sits in the link's own queue, so that would be a
///   cycle keeping both alive.
pub(crate) struct BacklogPermit {
    backlog: Arc<OutputBacklog>,
    bytes: usize,
}

impl Drop for BacklogPermit {
    fn drop(&mut self) {
        // Saturating although a count cannot go under: wrapped around, it would hold the agent for good.
        self.backlog.change(|state| {
            state.bytes = state.bytes.saturating_sub(self.bytes);
            state.frames = state.frames.saturating_sub(1);
        });
    }
}

#[cfg(test)]
pub(crate) mod tests;
