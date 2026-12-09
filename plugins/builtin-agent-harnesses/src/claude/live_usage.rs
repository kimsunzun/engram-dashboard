//! claude's live usage limits inside an ACP `usage_update`: claude-agent-acp puts the CLI's `rate_limit_event` info under
//! `_meta["_claude/rateLimit"]` as the CLI wrote it, so [`usage_from_meta`] reads it with the native rules (agent crate
//! `backend/claude/usage.rs` `observation_from_rate_limit_event`): the top-level `rateLimitType` window, overridden field
//! by field by `unifiedWindows`; utilization 0–1 → 0–100, the reset in epoch seconds. A wrong field drops only that field.
//! An agent whose profile env points it at another account than the daemon's default gives no observation (the native
//! account gate), so its numbers never land in the default account's slot.
// ADR-0004
// ADR-0475 decision 3

use engram_dashboard_agent_harness_api::{UsageObservation, WindowObs};
use serde_json::{Map, Value};

use crate::os::Os;
use crate::usage_text::{resets_at_from_epoch_secs, used_pct_from_percent};

/// The `_meta` key claude-agent-acp carries the rate-limit info under.
const RATE_LIMIT_KEY: &str = "_claude/rateLimit";

/// The env keys that can put claude on another account or endpoint than the daemon's default login (agent crate
/// `backend/claude/usage.rs` `ACCOUNT_ENV_KEYS`).
const ACCOUNT_ENV_KEYS: [&str; 7] = [
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
];

/// The observation in one `usage_update._meta`; `None` when it carries no window, does not parse, or the profile env sets
/// an account key to a value the daemon's own environment (`daemon_env`, the `env-var` import) does not have.
pub fn usage_from_meta(
    os: Os,
    meta_json: &str,
    profile_env: &[(String, String)],
    daemon_env: &dyn Fn(&str) -> Option<String>,
) -> Option<UsageObservation> {
    let other_account = ACCOUNT_ENV_KEYS.iter().any(|key| {
        profile_env
            .iter()
            .rev()
            .find(|(k, _)| os.env_key_eq(k, key))
            .is_some_and(|(_, value)| daemon_env(key).as_deref() != Some(value.as_str()))
    });
    if other_account {
        return None;
    }
    let meta: Value = serde_json::from_str(meta_json).ok()?;
    let info = meta.get(RATE_LIMIT_KEY)?.as_object()?;
    let empty = WindowObs {
        used_pct: None,
        resets_at: None,
    };
    let (mut five_hour, mut weekly) = (empty, empty);
    match info.get("rateLimitType").and_then(Value::as_str) {
        Some("five_hour") => five_hour = window_fields(info),
        Some("seven_day") => weekly = window_fields(info),
        _ => {}
    }
    if let Some(unified) = info.get("unifiedWindows").and_then(Value::as_object) {
        if let Some(w) = unified.get("five_hour").and_then(Value::as_object) {
            five_hour = prefer(window_fields(w), five_hour);
        }
        if let Some(w) = unified.get("seven_day").and_then(Value::as_object) {
            weekly = prefer(window_fields(w), weekly);
        }
    }
    let (five_hour, weekly) = (carried(five_hour), carried(weekly));
    if five_hour.is_none() && weekly.is_none() {
        return None;
    }
    Some(UsageObservation {
        five_hour,
        weekly,
        model_scoped: None,
        plan: None,
        limits_unavailable: None,
    })
}

fn window_fields(fields: &Map<String, Value>) -> WindowObs {
    WindowObs {
        used_pct: fields
            .get("utilization")
            .and_then(Value::as_f64)
            .and_then(|fraction| used_pct_from_percent(fraction * 100.0)),
        resets_at: fields
            .get("resetsAt")
            .and_then(|value| {
                value
                    .as_i64()
                    .or_else(|| i64::try_from(value.as_u64()?).ok())
            })
            .and_then(resets_at_from_epoch_secs),
    }
}

fn prefer(primary: WindowObs, fallback: WindowObs) -> WindowObs {
    WindowObs {
        used_pct: primary.used_pct.or(fallback.used_pct),
        resets_at: primary.resets_at.or(fallback.resets_at),
    }
}

/// A window with neither field is not carried — `None` leaves the receiver's held value in place.
fn carried(window: WindowObs) -> Option<WindowObs> {
    (window.used_pct.is_some() || window.resets_at.is_some()).then_some(window)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(meta: Value) -> Option<UsageObservation> {
        usage_from_meta(Os::Windows, &meta.to_string(), &[], &|_| None)
    }

    fn window(used_pct: Option<f64>, resets_at: Option<i64>) -> Option<WindowObs> {
        Some(WindowObs {
            used_pct,
            resets_at,
        })
    }

    /// The CLI's current shape: the top-level window, and both windows in `unifiedWindows`, which win field by field.
    #[test]
    fn the_rate_limit_info_gives_both_windows_with_unified_values_winning() {
        let obs = read(json!({ RATE_LIMIT_KEY: {
            "status": "allowed_warning",
            "rateLimitType": "seven_day",
            "utilization": 0.5,
            "resetsAt": 1_790_000_000,
            "unifiedWindows": {
                "five_hour": { "utilization": 0.67, "resetsAt": 1_790_425_800 },
                "seven_day": { "utilization": 0.83 }
            }
        } }))
        .expect("an observation");
        assert_eq!(obs.five_hour, window(Some(67.0), Some(1_790_425_800)));
        assert_eq!(obs.weekly, window(Some(83.0), Some(1_790_000_000)));
        assert_eq!(obs.model_scoped, None);
    }

    /// The shape claude-agent-acp 0.115.0 forwarded in the recording (`tests/fixtures/acp/claude/prompt-turn.jsonl` of the agent
    ///   crate): no top-level utilization — both windows' utilization only in `unifiedWindows`.
    #[test]
    fn the_recorded_rate_limit_info_gives_both_windows() {
        let obs = read(json!({ RATE_LIMIT_KEY: {
            "isUsingOverage": false,
            "overageDisabledReason": "org_level_disabled",
            "overageStatus": "rejected",
            "rateLimitType": "five_hour",
            "resetsAt": 1_796_836_200,
            "status": "allowed",
            "unifiedWindows": {
                "five_hour": { "resetsAt": 1_796_836_200, "status": "allowed", "utilization": 0.27 },
                "seven_day": { "resetsAt": 1_797_130_800, "status": "allowed", "utilization": 0.52 }
            }
        } }))
        .expect("an observation");
        assert_eq!(obs.five_hour, window(Some(27.0), Some(1_796_836_200)));
        assert_eq!(obs.weekly, window(Some(52.0), Some(1_797_130_800)));
    }

    /// The old shape (no utilization) still carries the reset; another window kind or an empty info carries nothing.
    #[test]
    fn a_partial_or_foreign_window_carries_only_what_it_holds() {
        let obs = read(
            json!({ RATE_LIMIT_KEY: { "rateLimitType": "five_hour", "resetsAt": 1_790_425_800 } }),
        )
        .expect("an observation");
        assert_eq!(obs.five_hour, window(None, Some(1_790_425_800)));
        assert_eq!(obs.weekly, None);
        assert_eq!(
            read(
                json!({ RATE_LIMIT_KEY: { "rateLimitType": "seven_day_opus", "utilization": 0.2 } })
            ),
            None
        );
        assert_eq!(read(json!({ RATE_LIMIT_KEY: {} })), None);
        assert_eq!(read(json!({ "_claude/origin": "x" })), None);
        assert_eq!(
            usage_from_meta(Os::Windows, "not json", &[], &|_| None),
            None
        );
    }

    /// The account gate: a profile account key the daemon does not share drops the observation; the same value keeps it.
    #[test]
    fn a_profile_on_another_account_gives_no_observation() {
        let meta = json!({ RATE_LIMIT_KEY: { "rateLimitType": "five_hour", "utilization": 0.1 } })
            .to_string();
        let profile = [("anthropic_base_url".to_owned(), "https://proxy".to_owned())];
        assert_eq!(
            usage_from_meta(Os::Windows, &meta, &profile, &|_| None),
            None
        );
        let same = |key: &str| (key == "ANTHROPIC_BASE_URL").then(|| "https://proxy".to_owned());
        assert!(usage_from_meta(Os::Windows, &meta, &profile, &same).is_some());
        assert!(usage_from_meta(Os::Linux, &meta, &profile, &|_| None).is_some());
    }
}
