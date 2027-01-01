//! What the connected phones show: the live subscriptions of every phone connection, read when a terminal is closed — it runs on for a phone
//!   that still shows it (ADR-0603). The PC's app is not asked here: its own word counts, connected or not.
//!
//! ★A phone is asked, not a connection★: one that dialled anew can have an old connection here for a while, which is no second viewer.
//! ★Its word goes before its subscription★: a phone that has closed a terminal shows it no more, although its unsubscribe is still on the way —
//!   on none of its connections, until one of them subscribes to it again.
//! ★Only a connected phone counts★: a phone that hung up, or whose rights were taken away, shows nothing, whatever it showed before.
//!
//! Locks: a leaf mutex over the connections, then one connection's own leaf mutex over its subscriptions.
// ADR-0603

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::{AgentId, SinkId};
use engram_dashboard_base::sync::lock;

use crate::conn_port::ConnId;
use crate::link::peer::id::PeerId;
use crate::phone::admission::{Admission, Mark};

/// One connection's subscriptions, as its session keeps them.
type Subscriptions = Arc<Mutex<HashMap<AgentId, SinkId>>>;

/// One per daemon; a clone is the same one.
#[derive(Clone, Default)]
pub struct PhoneViews(Arc<Mutex<HashMap<ConnId, View>>>);

struct View {
    phone: PeerId,
    mark: Mark,
    subscriptions: Subscriptions,
    /// Closed by the phone since this connection last subscribed to them.
    closed: HashSet<AgentId>,
}

impl PhoneViews {
    pub(crate) fn attach(&self, conn: ConnId, subscriptions: Subscriptions, admission: &Admission) {
        let view = View {
            phone: *admission.phone(),
            mark: admission.mark_only(),
            subscriptions,
            closed: HashSet::new(),
        };
        lock(&self.0).insert(conn, view);
    }

    /// Any connection may be named.
    pub(crate) fn detach(&self, conn: ConnId) {
        lock(&self.0).remove(&conn);
    }

    /// The phone at `conn` has subscribed to `id`. Any connection may be named.
    pub(crate) fn shows(&self, conn: ConnId, id: AgentId) {
        if let Some(view) = lock(&self.0).get_mut(&conn) {
            view.closed.remove(&id);
        }
    }

    /// `phone` says that no slot of it shows `id` any more. ★Call it in the arrival order of its frames★, or a subscription that came after the
    ///   word is taken for an older one.
    pub(crate) fn closes(&self, phone: &PeerId, id: AgentId) {
        for view in lock(&self.0).values_mut() {
            if view.phone == *phone && lock(&view.subscriptions).contains_key(&id) {
                view.closed.insert(id);
            }
        }
    }

    /// Does a phone show `id` now, other than the one that asks? `asker` = `None`: the PC's app.
    pub(crate) fn shown_beside(&self, asker: Option<&PeerId>, id: AgentId) -> bool {
        lock(&self.0).values().any(|view| {
            Some(&view.phone) != asker
                && view.mark.get().is_none()
                && !view.closed.contains(&id)
                && lock(&view.subscriptions).contains_key(&id)
        })
    }
}
