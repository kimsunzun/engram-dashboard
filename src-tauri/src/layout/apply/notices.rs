use uuid::Uuid;

use super::ports::{LayoutEvents, WindowTabsPayload};
use crate::layout::manager::ViewManager;
use crate::layout::types::ViewSnapshot;

// Window already gone → None → skip the tab notice (e.g. closing a popup's last tab just removed the entry).
pub(super) fn tabs_payload(mgr: &ViewManager, label: &str) -> Option<WindowTabsPayload> {
    mgr.list_tabs(label).ok().map(Into::into)
}

pub(super) fn owner_tabs(mgr: &ViewManager, view_id: Uuid) -> Option<WindowTabsPayload> {
    mgr.owner_of(view_id)
        .cloned()
        .and_then(|label| tabs_payload(mgr, &label))
}

pub(super) fn notify(
    events: &dyn LayoutEvents,
    layout: Option<ViewSnapshot>,
    tabs: Option<WindowTabsPayload>,
) {
    announce(events, layout.as_ref(), tabs.as_ref());
}

/// Emits the notice bundle of one write: layout snapshots → window tab lists. ★Call only after releasing the lock★. Every notifying write passes through here, the restore accept (`state::restore`) too.
pub(crate) fn announce<'a>(
    events: &dyn LayoutEvents,
    layouts: impl IntoIterator<Item = &'a ViewSnapshot>,
    tabs: impl IntoIterator<Item = &'a WindowTabsPayload>,
) {
    for snapshot in layouts {
        events.layout_updated(snapshot);
    }
    for payload in tabs {
        events.window_tabs_updated(payload);
    }
}
