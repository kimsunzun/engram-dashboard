//! Labels of the pop-out / runtime windows — the prefix that marks one, this run's marker and the counter that issues them ([`PopupCounter`], the real label issuing port of the apply service).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use uuid::Uuid;

use super::LabelSource;

// Popup/runtime window label prefix. Paired with the `"slot-popup-*"` glob of capabilities/popup.json · usage-links.json (change them together). Covers create_window too (ADR-0057/G8): the Destroyed cleanup gate `is_popup_label` is reused, and with another label cleanup is skipped → routing/subscription/Channel leak.
pub(crate) const POPUP_LABEL_PREFIX: &str = "slot-popup-";

// Run marker — 8 lowercase hex characters drawn once per process (TRD S26-window-chrome §4-5 · main decision M8). The sequence number restarts from 1 each run, so without the marker a bus caller holding a previous run's label would pick a different window of this run. A same-marker collision with a previous run (2⁻³²) is accepted.
pub(crate) fn run_marker() -> &'static str {
    static RUN: OnceLock<String> = OnceLock::new();
    RUN.get_or_init(|| Uuid::new_v4().simple().to_string()[..8].to_string())
}

pub fn popup_label(n: u64) -> String {
    format!("{POPUP_LABEL_PREFIX}{}-{n}", run_marker())
}

// Monotonic counter issuing popup/runtime window labels, app-level shared (app.manage). No-reuse invariant: `fetch_add` only increases and is not rolled back when a window closes (avoids a closed-label re-build error).
#[derive(Default)]
pub struct PopupCounter(pub AtomicU64);

impl PopupCounter {
    // ADR-0302 — window state command (no reuse of pop-out labels)
    fn next_label(&self) -> String {
        popup_label(self.0.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

impl LabelSource for PopupCounter {
    fn next_label(&self) -> String {
        PopupCounter::next_label(self)
    }
}

pub fn is_popup_label(label: &str) -> bool {
    label.starts_with(POPUP_LABEL_PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_counter_monotonic_never_reuses() {
        let c = PopupCounter::default();
        let a = c.next_label();
        let b = c.next_label();
        assert_eq!(a, popup_label(1));
        assert_eq!(b, popup_label(2));
        assert_ne!(a, b, "labels must not be reused — monotonic increase");
    }

    // TRD S26-window-chrome §4-5 · §10-1 — `slot-popup-<lowercase hex 8>-<n>` (8 lowercase hex digits) · the marker is one per run even with several issuers.
    #[test]
    fn popup_labels_carry_one_run_marker_per_process() {
        let a = PopupCounter::default().next_label();
        let b = PopupCounter::default().next_label();
        assert_eq!(
            a, b,
            "the first label of the two issuers is the same — one marker per process"
        );
        let (run, n) = a
            .strip_prefix(POPUP_LABEL_PREFIX)
            .and_then(|rest| rest.split_once('-'))
            .expect("prefix · marker · sequence number");
        assert_eq!(n, "1");
        assert_eq!(run.len(), 8, "{a}");
        assert!(
            run.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
            "lowercase hex: {a}"
        );
        assert_eq!(run, run_marker());
    }

    // Boot · runtime restore line pop-outs up by (length, characters) order to recover issue order (`pc::windows::placement` · `state::restore`) — with the run marker attached that is still issue order, including when the digit count grows (9 → 10).
    #[test]
    fn popup_labels_sorted_by_length_then_text_come_back_in_issue_order() {
        let c = PopupCounter::default();
        let issued: Vec<String> = (0..12).map(|_| c.next_label()).collect();
        let mut sorted = issued.clone();
        sorted.reverse();
        sorted.sort_by_key(|label| (label.len(), label.clone()));
        assert_eq!(sorted, issued);
    }

    #[test]
    fn is_popup_label_matches_prefix_only() {
        assert!(is_popup_label(&popup_label(1)));
        assert!(is_popup_label("slot-popup-1"));
        assert!(is_popup_label("slot-popup-42"));
        assert!(!is_popup_label("main"));
        assert!(!is_popup_label("x-slot-popup-1"));
    }
}
