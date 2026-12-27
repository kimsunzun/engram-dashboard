use engram_dashboard_command::CommandError;

use super::harness_choice::door_id;
use super::{UsageGetArgs, UsageRefreshArgs, UsageRefreshOk, UsageVendorRow};
use crate::harness_lookup::HarnessLookup;
use crate::usage::UsageVendorKey;

/// **Everything** the `usage.*` handlers have the daemon's usage service do (a port) — the real thing = daemon `UsageService`.
///
/// ★Synchronous — called on a blocking pool thread (TRD S21 usage-limit-slot §3 #17)★: the daemon's common entry drives only handlers that finish at the first poll (`call_daemon_command`); an async handler that waits becomes `OUTCOME_UNKNOWN`.
///   So both methods wait for the query to end **on the calling thread** (cap 5 s) on a std channel — no async runtime here.
/// ★The field is found by [`usage_vendor_of`], not the incoming spelling★ — the bus word (`Claude`) and the wire word (`claude`) must hit one field (§3 #43).
/// `None` = this daemon holds no field of that backend — the handler answers `NOT_FOUND`.
// ADR-0155
// ADR-0012
pub trait UsageCommandHost: Send + Sync {
    /// The `Get` of the request table — before the next automatic query time, it answers with the current value without querying.
    fn get(&self, backend: &str) -> Option<UsageVendorRow>;
    /// The `Refresh` of the request table — within the refusal period, it answers with the current value without querying.
    fn refresh(&self, backend: &str) -> Option<UsageVendorRow>;
}

/// Bus word → the vendor key of the usage field; `None` = no usage vendor has that word.
///
/// ★Same path as the wire entry★ — both take the key from [`usage_vendor_key`](crate::backend::usage_vendor_key) (wire-side pair: daemon `connection_core`); a key from the incoming spelling would hit different fields.
// ADR-0004
pub fn usage_vendor_of(backend: &str) -> Option<UsageVendorKey> {
    crate::backend::usage_vendor_key(backend)
}

/// The return of `usage.refresh` — its fields are the same as `UsageVendorRow` (the declaration's comment). ★Moved by destructuring (without `..`)★ — if either
/// side gains a field, compilation stops here.
impl From<UsageVendorRow> for UsageRefreshOk {
    fn from(row: UsageVendorRow) -> Self {
        let UsageVendorRow {
            harness,
            account_key,
            plan,
            windows,
            in_flight,
            served,
            state,
            next_attempt_in_secs,
            retry_in_secs,
            detail_kind,
            detail_code,
            upstream,
        } = row;
        Self {
            harness,
            account_key,
            plan,
            windows,
            in_flight,
            served,
            state,
            next_attempt_in_secs,
            retry_in_secs,
            detail_kind,
            detail_code,
            upstream,
        }
    }
}

// ADR-0441: an id the registry does not accept is refused with the unknown-harness wording (it was a deserialization refusal of
//   the closed vocabulary); a known harness without a usage field is `NOT_FOUND`.
pub(super) fn verb_usage_get(
    usage: &dyn UsageCommandHost,
    harnesses: &dyn HarnessLookup,
    args: UsageGetArgs,
) -> Result<UsageVendorRow, CommandError> {
    let id = door_id(harnesses, &args.harness)?;
    usage.get(&id).ok_or_else(|| no_usage_limits(&id))
}

pub(super) fn verb_usage_refresh(
    usage: &dyn UsageCommandHost,
    harnesses: &dyn HarnessLookup,
    args: UsageRefreshArgs,
) -> Result<UsageRefreshOk, CommandError> {
    let id = door_id(harnesses, &args.harness)?;
    usage
        .refresh(&id)
        .map(UsageRefreshOk::from)
        .ok_or_else(|| no_usage_limits(&id))
}

/// A harness without a field — the same code (`NOT_FOUND`) as the same absence of wire ⟳ (`no_usage_text` of daemon
/// `connection_core`); the wire's sentence still says "backend" until T-263 rewrites the usage wire.
fn no_usage_limits(id: &str) -> CommandError {
    CommandError::not_found(format!(
        "this daemon keeps no usage limits for harness '{id}'"
    ))
}
