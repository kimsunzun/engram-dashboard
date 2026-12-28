use std::time::Duration;

use super::super::activation_verdict::{EarlyVerdict, LinkVerdict};
use super::super::tests::{agent_profile, bare_manager, link_epoch_fixture};
use super::*;
use crate::transport::LinkResolution;

/// ★The link's run notices ride the verdict and then the reply, whatever the fingerprint★ — a `Ready` carrying a
/// run notice becomes `EarlyVerdict::Ready` with it; appended after the plan's notices, it reaches the
/// reply also when the plan's set was already shown (empty plan notices, unchanged fingerprint), and the fingerprint
/// recorded stays the plan's. A launch that started nothing carries none (ADR-0341 decision 5 as amended).
// ADR-0341
// ADR-0420
#[test]
fn the_links_run_notices_ride_the_verdict_and_the_reply_whatever_the_fingerprint() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 4);
    let run = vec![Notice {
        code: crate::launch::CODEX_HOOKS_UNTRUSTED.to_string(),
        args: serde_json::json!({ "why": "untrusted", "hooks": ["team/hooks/a"] }),
        line: None,
    }];
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 4,
        resolution: LinkResolution::Ready {
            notices: run.clone(),
        },
    })
    .expect("deliver");
    let EarlyVerdict::Ready { notices } =
        manager.link_activation_verdict(id, 4, &rx, Duration::from_secs(6))
    else {
        panic!("the delivered ready signal was not read as success");
    };
    assert_eq!(notices, run);

    let plan_notice = Notice {
        code: "plan-notice".to_string(),
        args: serde_json::json!({}),
        line: None,
    };
    for (shown, expected) in [
        (Vec::new(), run.clone()),
        (vec![plan_notice.clone()], vec![plan_notice, run[0].clone()]),
    ] {
        let launched = LaunchNotices {
            epoch: 4,
            fingerprint: "plan".to_string(),
            notices: shown,
            baseline: Some("plan".to_string()),
        };
        let launched = AgentManager::with_run_notices(id, Some(launched), run.clone())
            .expect("a launch that started a process");
        assert_eq!(launched.fingerprint, "plan");
        let info = manager.agent_info_by_id(id).expect("the fixture's session");
        assert_eq!(
            manager
                .deliver_notices(info, Some(launched), NoticeDelivery::Delivered)
                .notices,
            expected
        );
    }
    assert!(AgentManager::with_run_notices(id, None, run).is_none());
}

/// The unacknowledged token `id` holds, if any.
fn pending_token(manager: &AgentManager, id: AgentId) -> Option<String> {
    sync::lock(&manager.pending_notices)
        .get(&id)
        .map(|pending| pending.token.clone())
}

/// A changed set launched by `epoch` against nothing recorded.
fn changed_set(epoch: u32, fingerprint: &str) -> LaunchNotices {
    LaunchNotices {
        epoch,
        fingerprint: fingerprint.to_string(),
        notices: Vec::new(),
        baseline: None,
    }
}

/// ★A launch that is not acknowledged drops the token handed out before★ — reply-recorded and withheld alike, in
/// the same incarnation (no epoch bump, so the record's compare-and-set alone would not stop the old token), and
/// so does deleting the agent; a launch that finishes after the delete hands out none.
// ADR-0491
#[test]
fn a_later_launch_or_a_delete_drops_the_unacknowledged_token() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 4);
    let mut profile = agent_profile("C:/notices", None);
    profile.id = id;
    manager
        .profiles
        .try_upsert(profile)
        .expect("the profile saves");
    let info = || manager.agent_info_by_id(id).expect("the fixture's session");
    for later in [NoticeDelivery::Delivered, NoticeDelivery::Withheld] {
        let token = manager
            .deliver_notices(
                info(),
                Some(changed_set(4, "x")),
                NoticeDelivery::OnAcknowledgement,
            )
            .notice_token
            .expect("a changed set has a token");
        assert_eq!(pending_token(&manager, id), Some(token.clone()));
        let answered = manager.deliver_notices(info(), Some(changed_set(4, "y")), later);
        assert_eq!(answered.notice_token, None, "{later:?}");
        assert_eq!(pending_token(&manager, id), None, "{later:?} drops it");
        assert!(!manager.notices_shown(id, &token), "{later:?}");
    }

    let token = manager
        .deliver_notices(
            info(),
            Some(changed_set(4, "x")),
            NoticeDelivery::OnAcknowledgement,
        )
        .notice_token
        .expect("a changed set has a token");
    assert_eq!(pending_token(&manager, id), Some(token));
    manager.try_delete_agent(id).expect("the delete saves");
    assert_eq!(pending_token(&manager, id), None, "the delete drops it");

    // An activation that waited past the delete (the session is still in the roster) answers its notices but
    //   leaves no token behind.
    let late = manager.deliver_notices(
        info(),
        Some(changed_set(4, "z")),
        NoticeDelivery::OnAcknowledgement,
    );
    assert_eq!(late.notice_token, None, "no token for a deleted agent");
    assert_eq!(pending_token(&manager, id), None, "no orphan token");
}

/// ADR-0491 · ADR-0475: a launch completing after a newer launch of the agent handed out its token leaves that token —
/// whatever its own delivery: an acknowledging one hands out none, the others drop nothing.
#[test]
fn a_stale_launch_leaves_a_newer_launchs_token() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 4);
    let mut profile = agent_profile("C:/notices", None);
    profile.id = id;
    profile.epoch = 5;
    manager
        .profiles
        .try_upsert(profile)
        .expect("the profile saves");
    let info = || manager.agent_info_by_id(id).expect("the fixture's session");
    let token = manager
        .deliver_notices(
            info(),
            Some(changed_set(5, "x")),
            NoticeDelivery::OnAcknowledgement,
        )
        .notice_token
        .expect("the current launch's changed set has a token");
    for stale in [
        NoticeDelivery::OnAcknowledgement,
        NoticeDelivery::Delivered,
        NoticeDelivery::Withheld,
    ] {
        let answered = manager.deliver_notices(info(), Some(changed_set(4, "y")), stale);
        assert_eq!(answered.notice_token, None, "{stale:?}");
        assert_eq!(
            pending_token(&manager, id),
            Some(token.clone()),
            "{stale:?} touched the newer token"
        );
    }
    assert!(manager.notices_shown(id, &token));
}

/// A changed empty set has nothing to show, so an acknowledging caller gets no token and the set is recorded at
/// once — also when the launch carries run notices, which are outside the fingerprint.
// ADR-0503 d2
#[test]
fn a_changed_empty_set_is_recorded_at_once_without_a_token() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 4);
    let mut profile = agent_profile("C:/notices", None);
    profile.id = id;
    profile.epoch = 4;
    profile.notice_fingerprint = Some("x".to_string());
    manager
        .profiles
        .try_upsert(profile)
        .expect("the profile saves");
    let run = Notice {
        code: crate::launch::CODEX_HOOKS_UNTRUSTED.to_string(),
        args: serde_json::json!({}),
        line: None,
    };
    let empty = LaunchNotices {
        epoch: 4,
        fingerprint: crate::launch::notice_fingerprint(&[]),
        notices: vec![run.clone()],
        baseline: Some("x".to_string()),
    };
    let info = manager.agent_info_by_id(id).expect("the fixture's session");
    let answered = manager.deliver_notices(info, Some(empty), NoticeDelivery::OnAcknowledgement);
    assert!(answered.notices_changed);
    assert_eq!(
        answered.notices,
        [run],
        "the run notices are still answered"
    );
    assert_eq!(answered.notice_token, None);
    assert_eq!(pending_token(&manager, id), None);
    assert_eq!(
        manager.profiles.get(id).and_then(|p| p.notice_fingerprint),
        Some(String::new()),
        "recorded at once"
    );
}

/// ★An unchanged set that drops a waiting token says so★ — a set handed out for acknowledgement and not acknowledged
/// yet is out of date once a later launch of the agent goes back to the recorded set: the token is dropped and the
/// answer reports `notices_changed`, so a screen still holding that set drops it instead of showing it later. With
/// nothing waiting, an unchanged set stays unchanged.
// ADR-0491
// ADR-0503 d2
#[test]
fn an_unchanged_set_that_drops_a_waiting_token_reports_a_change() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 4);
    let mut profile = agent_profile("C:/notices", None);
    profile.id = id;
    profile.epoch = 4;
    profile.notice_fingerprint = Some("x".to_string());
    manager
        .profiles
        .try_upsert(profile)
        .expect("the profile saves");
    let info = || manager.agent_info_by_id(id).expect("the fixture's session");
    let unchanged = || LaunchNotices {
        epoch: 4,
        fingerprint: "x".to_string(),
        notices: Vec::new(),
        baseline: Some("x".to_string()),
    };
    for later in [
        NoticeDelivery::OnAcknowledgement,
        NoticeDelivery::Withheld,
        NoticeDelivery::Delivered,
    ] {
        let quiet = manager.deliver_notices(info(), Some(unchanged()), later);
        assert!(!quiet.notices_changed, "{later:?}: nothing was waiting");
        let changed = LaunchNotices {
            baseline: Some("x".to_string()),
            ..changed_set(4, "y")
        };
        let token = manager
            .deliver_notices(info(), Some(changed), NoticeDelivery::OnAcknowledgement)
            .notice_token
            .expect("a changed set has a token");
        let answered = manager.deliver_notices(info(), Some(unchanged()), later);
        assert!(
            answered.notices_changed,
            "{later:?}: the waiting set is out of date"
        );
        assert!(answered.notices.is_empty(), "{later:?}");
        assert_eq!(answered.notice_token, None, "{later:?}");
        assert_eq!(pending_token(&manager, id), None, "{later:?} drops it");
        assert!(!manager.notices_shown(id, &token), "{later:?}");
        assert_eq!(
            manager.profiles.get(id).and_then(|p| p.notice_fingerprint),
            Some("x".to_string()),
            "{later:?}: the record stays the unchanged set"
        );
    }
}
