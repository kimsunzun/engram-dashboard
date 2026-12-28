//! Spare window webview ↔ shell wire (TRD S21-slot-docking §3-9) — ts-rs bakes it into `src-tauri/bindings/`.
//! The shell → webview event [`EVT_SPARE_ADOPTED`] is here; the answer of the window role query `window_role` is [`crate::window_facts::WindowRoleReply`].

use ts_rs::TS;

/// The spare window entered the model — shell → that window's webview (target = that window's label) · body = [`SpareAdopted`]. On receiving it the webview draws in normal mode and carries the body's adoption number in the first-paint notification after that (`webview_painted`) (webview-side name = `EVT_SPARE_ADOPTED` of `spareMode.ts`). The mode at mount time comes from `window_role`; only later changes come through this event. Emitter = commit ④ (the commit port of `pc::commands::spare` — TRD S21-slot-docking §3-9 「`committed`」).
pub const EVT_SPARE_ADOPTED: &str = "spare:adopted";

/// Body of the event `spare:adopted` (`EVT_SPARE_ADOPTED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct SpareAdopted {
    /// Adoption number of that handover (I26) — the shell accepts only those first-paint notifications of that window that carry this number.
    pub generation: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // The webview echoes this number in the first-paint notification — if the name is off, the adopted window is shown only by the deadline.
    #[test]
    fn the_adopted_event_carries_the_adoption_number() {
        assert_eq!(
            serde_json::to_value(SpareAdopted { generation: 7 }).unwrap(),
            json!({ "generation": 7 })
        );
    }
}
