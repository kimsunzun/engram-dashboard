//! Launch notices on their way to a reader: which of a launch's notices the reply carries and when the set counts as shown. What a
//!   launch has to say is decided before it (`prelaunch.rs`) or by its link.

use std::collections::HashMap;

use engram_dashboard_base::sync;

use super::{Activated, AgentManager};
use crate::launch::Notice;
use crate::types::{AgentId, AgentInfo};

#[cfg(test)]
mod tests;

/// Whether the caller of an activation shows the returned notices to a reader (a person, an LLM, the CLI), and when
/// the set counts as shown.
///
/// Notices are shown once per agent: only a set a reader was shown may be marked as seen, so only `Delivered` and an
/// acknowledged `OnAcknowledgement` record the notice fingerprint ([`crate::profile::AgentProfile::notice_fingerprint`]) — and an
/// `OnAcknowledgement` of a changed empty set, which has nothing to show. Either way the notices are returned and every
/// launch logs them.
// ADR-0341
// ADR-0491
// ADR-0503 d2
// TRD S25 §1-5 「Notices once per agent」
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeDelivery {
    /// The caller puts the notices on its success reply — a launch that started a process records their fingerprint.
    Delivered,
    /// The caller shows them later (the screen's popup): a launch that started a process with a changed set answers a
    /// token ([`Activated::notice_token`]), and the set is recorded only when [`AgentManager::notices_shown`] gets it
    /// back — a reply lost with its window records nothing. A changed empty set is recorded at once, with no token.
    OnAcknowledgement,
    /// The caller does not show them — nothing is recorded, so the next delivering caller still gets the set.
    Withheld,
}

/// A launch's notice set as the record compares and writes it ([`crate::profile::ProfileRegistry::record_notice_fingerprint`]).
// ADR-0341
struct ShownSet {
    epoch: u32,
    baseline: Option<String>,
    fingerprint: String,
}

/// A set handed to an acknowledging caller and not acknowledged yet, with the token that acknowledges it.
// ADR-0491
pub(super) struct PendingNotices {
    token: String,
    set: ShownSet,
}

/// Drops `id`'s waiting token unless it is a newer launch's (`newer`, [`AgentManager::newer_token_waits`]) — `true` = one
///   was dropped.
fn drop_older_token(
    table: &mut HashMap<AgentId, PendingNotices>,
    id: AgentId,
    newer: bool,
) -> bool {
    !newer && table.remove(&id).is_some()
}

/// The notices of a launch that started a process — only that call carries them out of the spawn; a moot spawn and
/// every failure carry none.
pub(super) struct LaunchNotices {
    /// The incarnation this launch started — the record lands only while it is current.
    pub(super) epoch: u32,
    pub(super) fingerprint: String,
    /// For the reply — empty when the stored fingerprint already equals `fingerprint` — then the link's run notices
    /// ([`AgentManager::with_run_notices`]), which the fingerprint does not cover.
    pub(super) notices: Vec<Notice>,
    /// The stored fingerprint `prelaunch` compared against — the record's compare-and-set baseline.
    pub(super) baseline: Option<String>,
}

impl AgentManager {
    /// The answer of a successful caller activation with its notices — and, by `delivery`, the record that this agent
    /// has been shown this set (`Delivered`, and `OnAcknowledgement` with a changed empty set — nothing to show) or the
    /// token that records it later (`OnAcknowledgement` with another changed set). A launch of the same agent replaces
    /// the token handed out before — unless that token is a newer launch's ([`AgentManager::newer_token_waits`]), which it
    /// leaves alone and hands out none; an agent deleted meanwhile gets no token. `launched` is `None` when the activation
    /// launched nothing.
    /// ★Call only on a success the caller is answered with★ — a failure must not mark the set as seen.
    // ADR-0341
    // ADR-0491
    // ADR-0503 d2
    pub(super) fn deliver_notices(
        &self,
        info: AgentInfo,
        launched: Option<LaunchNotices>,
        delivery: NoticeDelivery,
    ) -> Activated {
        let Some(launched) = launched else {
            return Activated::launched_nothing(info);
        };
        let id = info.id;
        let changed = launched.baseline.as_deref() != Some(launched.fingerprint.as_str());
        let set = ShownSet {
            epoch: launched.epoch,
            baseline: launched.baseline,
            fingerprint: launched.fingerprint,
        };
        // Run notices are outside the fingerprint, so a set with only run notices is the empty set too.
        let empty = set.fingerprint == crate::launch::notice_fingerprint(&[]);
        let mut table = sync::lock(&self.pending_notices);
        // ADR-0475: a launch completing after a newer launch of the agent handed out its token (a deferred open's notices,
        //   `manager/preparing.rs`) leaves that token to it — neither dropped nor replaced.
        let newer = self.newer_token_waits(&table, id, set.epoch);
        // `superseded` = this call dropped a set handed out earlier and not acknowledged yet. An unchanged answer reports
        //   it as a change: the screen drops a set it has not displayed only on a changed answer
        //   (`launchNoticeQueue.ts` `queueLaunchNotices`), and a launch that started nothing answers the same as an
        //   unchanged set but leaves the token valid, so the screen cannot tell the two apart itself.
        let (notice_token, superseded) = match delivery {
            NoticeDelivery::OnAcknowledgement if changed && !empty => {
                // `try_delete_agent` removes the profile, then the token under this lock — checked under it, a token is
                //   never inserted after that removal.
                if newer {
                    tracing::debug!(agent = %id, "notices pending: a newer launch's token waits — no token");
                    (None, false)
                } else if self.profiles.get(id).is_some() {
                    let token = uuid::Uuid::new_v4().to_string();
                    table.insert(
                        id,
                        PendingNotices {
                            token: token.clone(),
                            set,
                        },
                    );
                    (Some(token), false)
                } else {
                    tracing::debug!(agent = %id, "notices pending: the agent is gone — no token");
                    (None, false)
                }
            }
            NoticeDelivery::Delivered => {
                let superseded = drop_older_token(&mut table, id, newer);
                drop(table);
                self.record_shown(id, set);
                (None, superseded)
            }
            // ADR-0503 d2: a changed empty set has nothing to show, so it counts as shown at once.
            NoticeDelivery::OnAcknowledgement if changed => {
                drop_older_token(&mut table, id, newer);
                drop(table);
                self.record_shown(id, set);
                (None, false)
            }
            NoticeDelivery::OnAcknowledgement | NoticeDelivery::Withheld => {
                (None, drop_older_token(&mut table, id, newer))
            }
        };
        Activated {
            info,
            notices: launched.notices,
            notices_changed: changed || superseded,
            notice_token,
        }
    }

    /// Whether `id`'s waiting token belongs to a launch newer than the one of `epoch`. Incarnation tags are unordered
    ///   (ADR-0163), so newer = the token's launch is the agent's current incarnation and `epoch`'s is not — a newer launch
    ///   draws its tag before it inserts its token, and this reads both under the token table's lock
    ///   (`pending_notices → profiles`). A token of an earlier incarnation is out of date either way: its set can no longer be
    ///   recorded (`ProfileRegistry::record_notice_fingerprint` writes only for the current incarnation).
    // ADR-0491
    fn newer_token_waits(
        &self,
        table: &HashMap<AgentId, PendingNotices>,
        id: AgentId,
        epoch: u32,
    ) -> bool {
        table.get(&id).is_some_and(|pending| {
            pending.set.epoch != epoch
                && self
                    .profiles
                    .get(id)
                    .is_some_and(|profile| profile.epoch == pending.set.epoch)
        })
    }

    /// `agent.noticesShown`: records the set handed out with `token` as shown for `id` — `true` = the record changed.
    /// A token that is not the agent's latest (a later launch replaced it, it was used already, or the daemon
    /// restarted since) records nothing; the record itself is the compare-and-set of
    /// [`crate::profile::ProfileRegistry::record_notice_fingerprint`], so a set a later launch compared against is never overwritten.
    // ADR-0491
    pub fn notices_shown(&self, id: AgentId, token: &str) -> bool {
        let pending = {
            let mut table = sync::lock(&self.pending_notices);
            match table.get(&id) {
                Some(pending) if pending.token == token => table.remove(&id),
                _ => None,
            }
        };
        match pending {
            Some(pending) => self.record_shown(id, pending.set),
            None => {
                tracing::debug!(agent = %id, "notices shown: not the agent's latest token — nothing recorded");
                false
            }
        }
    }

    /// The one record of a shown set — [`crate::profile::ProfileRegistry::record_notice_fingerprint`] with what the launch compared.
    // ADR-0341
    fn record_shown(&self, id: AgentId, set: ShownSet) -> bool {
        self.profiles.record_notice_fingerprint(
            id,
            set.epoch,
            set.baseline.as_deref(),
            set.fingerprint,
        )
    }

    /// `launched` with the link's run notices appended — each logged first at `warn` (a run notice is an anomaly, and a
    /// boot restore or a caller without a reply only sees the log — ADR-0420, tracking T-136). They are not part of the
    /// fingerprint: [`AgentManager::deliver_notices`] records the plan's fingerprint as is, so they reach the reply on
    /// every launch they occur.
    // ADR-0341
    // ADR-0420
    pub(super) fn with_run_notices(
        id: AgentId,
        launched: Option<LaunchNotices>,
        notices: Vec<Notice>,
    ) -> Option<LaunchNotices> {
        for notice in &notices {
            tracing::warn!(
                agent = %id,
                code = %notice.code,
                args = %notice.args,
                "launch run notice"
            );
        }
        launched.map(|mut launched| {
            launched.notices.extend(notices);
            launched
        })
    }
}
