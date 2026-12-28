use engram_dashboard_agent::backend::usage_vendor_key as vendor_key_of_word;
use engram_dashboard_agent::usage::UsageVendorKey;
use engram_dashboard_command::CommandError;
use engram_dashboard_protocol::{AgentBackendKind as WireBackendKind, RequestId};

use super::replies::{reply, send_error};
use super::session::ConnectionSession;
use super::{ConnectionCore, OutboundSink};
use crate::usage_service::book::RequestKind;

/// wire vendor → the vendor key of the usage entry. `None` = that vendor has no usage key.
///
/// The key is the agent table's key, not the incoming word: the bus entrance (uppercase word) and this one must converge on the
/// same key, so it goes through the wire word rather than matching the vendor.
// ADR-0004
pub(super) fn usage_vendor_key(vendor: WireBackendKind) -> Option<UsageVendorKey> {
    let word = serde_json::to_value(vendor).ok()?;
    vendor_key_of_word(word.as_str()?)
}

fn no_usage_text(vendor: WireBackendKind) -> String {
    let word = serde_json::to_value(vendor)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    CommandError::not_found(format!(
        "this daemon keeps no usage limits for backend '{word}'"
    ))
    .to_string()
}

impl ConnectionCore {
    // ── usage limits (TRD S21 usage-limit-slot §1-6) ───────────────────────────────────
    // The first sheet is sent by the service straight out this connection's outlet — it is not this line's answer.
    pub(super) fn handle_usage_subscribe(
        &self,
        vendors: Vec<WireBackendKind>,
        session: &ConnectionSession,
    ) {
        let vendors = vendors.into_iter().filter_map(usage_vendor_key).collect();
        self.usage.replace_subscription(session.conn_id, vendors);
    }

    // ★No entry is an `Error`, not an `Ack`★: a quiet `Ack` would be read by the shell as "looked up" and it would wait forever for a value.
    pub(super) async fn handle_refresh_usage_limits(
        &self,
        vendor: WireBackendKind,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        let answered = match usage_vendor_key(vendor) {
            Some(key) => self
                .usage
                .request(key, RequestKind::Refresh)
                .await
                .is_some(),
            None => false,
        };
        if answered {
            reply(sink, request_id, Ok(()));
        } else {
            send_error(sink, Some(request_id), no_usage_text(vendor));
        }
    }
}
