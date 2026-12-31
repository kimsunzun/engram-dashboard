//! What the connected phones show: the live subscriptions of every phone connection, read when a terminal is closed — it runs on for a phone
//!   that still shows it (ADR-0603). The PC's app is not asked here: its own word counts, connected or not.
//!
//! ★Only a connected phone counts★: a phone that hung up, or whose rights were taken away, shows nothing, whatever it showed before.
//!
//! Locks: a leaf mutex over the connections, then one connection's own leaf mutex over its subscriptions.
// ADR-0603

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::{AgentId, SinkId};
use engram_dashboard_base::sync::lock;

use crate::conn_port::ConnId;
use crate::phone::admission::{Admission, Mark};

/// One connection's subscriptions, as its session keeps them.
type Subscriptions = Arc<Mutex<HashMap<AgentId, SinkId>>>;

/// One per daemon; a clone is the same one.
#[derive(Clone, Default)]
pub struct PhoneViews(Arc<Mutex<HashMap<ConnId, Phone>>>);

struct Phone {
    subscriptions: Subscriptions,
    mark: Mark,
}

impl PhoneViews {
    pub(crate) fn attach(&self, conn: ConnId, subscriptions: Subscriptions, admission: &Admission) {
        let phone = Phone {
            subscriptions,
            mark: admission.mark_only(),
        };
        lock(&self.0).insert(conn, phone);
    }

    /// Any connection may be named.
    pub(crate) fn detach(&self, conn: ConnId) {
        lock(&self.0).remove(&conn);
    }

    /// Does a phone other than `sender` show `id` now?
    pub(crate) fn shown_beside(&self, sender: ConnId, id: AgentId) -> bool {
        lock(&self.0).iter().any(|(conn, phone)| {
            *conn != sender
                && phone.mark.get().is_none()
                && lock(&phone.subscriptions).contains_key(&id)
        })
    }
}
