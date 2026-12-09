//! The usage probe of a plugin harness ([`UsageProbe`]): the guest's `usage-probe-spec` describes the probe once, when
//! the prober is asked for; the host runs it over the receiver's spawner ([`run_probe_script`] — a guest never starts a
//! process); then the guest's `usage-parse` reads what the run saw, within a call budget of its own ([`CALL_CAP`] — the run
//! may have used its deadline up). A deadline before the answer is the host's own timeout, and `usage-parse` is not
//! called then.
// ADR-0438
// ADR-0439
// ADR-0441

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use engram_dashboard_agent::backend::{CallCtx, HarnessCallError};
use engram_dashboard_agent::usage::{
    run_probe_script, ProbeEnv, ProbeError, ProbeFailure, ProbeScript, UsageObservation,
    UsagePolicy, UsageProbe, UsageSource, UsageVendorKey,
};
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_platform::shell::resolve_program;

use crate::agent_impl::{answered, malformed};
use crate::convert;
use crate::harness::PluginHarness;
use crate::runtime::CALL_CAP;

pub struct PluginUsageProbe {
    harness: PluginHarness,
    key: UsageVendorKey,
    script: ProbeScript,
    policy: UsagePolicy,
}

impl PluginUsageProbe {
    /// The harness's prober: `Ok(None)` = the guest does not override `usage-probe-spec`, or answers that the harness has
    ///   no probe. The manifest `cli` goes to the guest as this process's PATH resolves it.
    pub(crate) fn for_harness(
        harness: &PluginHarness,
        ctx: &CallCtx,
    ) -> Result<Option<Arc<dyn UsageProbe>>, HarnessCallError> {
        let export = "usage-probe-spec";
        if !harness.overrides(export) {
            return Ok(None);
        }
        let resolved_cli = harness
            .manifest()
            .cli
            .as_deref()
            .and_then(|cli| resolve_program(cli, &[], &[], Path::new(".")).ok())
            .map(|resolved| convert::utf8(&resolved.path))
            .transpose()
            .map_err(|why| HarnessCallError::Refused(format!("{export}: {why}")))?;
        let req = api::ProbeReq { resolved_cli };
        harness.bearers().check(export, &[&req])?;
        let Some(spec) = answered(export, harness.guest_usage_probe_spec(req, ctx.deadline()))?
        else {
            return Ok(None);
        };
        let key = UsageVendorKey::new(
            convert::word(harness.plugin_id(), harness.id())
                .map_err(|why| malformed(export, why))?,
        );
        let (script, policy) = convert::probe_script(spec).map_err(|why| malformed(export, why))?;
        Ok(Some(Arc::new(Self {
            harness: harness.clone(),
            key,
            script,
            policy,
        })))
    }
}

/// A `usage-parse` that gave no readable answer: no data. [`ProbeError`] has no "harness unavailable" class, so it is an
///   io failure naming the reason.
fn unreadable(error: HarnessCallError) -> ProbeFailure {
    ProbeError::Io(error.to_string()).into()
}

impl UsageProbe for PluginUsageProbe {
    fn key(&self) -> UsageVendorKey {
        self.key
    }

    fn policy(&self) -> UsagePolicy {
        self.policy
    }

    fn query(&self, env: &ProbeEnv<'_>) -> Result<UsageObservation, ProbeFailure> {
        let export = "usage-parse";
        if !self.harness.overrides(export) {
            return Err(ProbeError::Unsupported.into());
        }
        let output = convert::probe_output(run_probe_script(&self.script, env)?);
        // The lines joined too: a token wrapped across stdout lines (a narrow terminal width) is caught as well.
        let joined = output.stdout_lines.concat();
        self.harness
            .bearers()
            .check(export, &[&output, &joined])
            .map_err(unreadable)?;
        // Its own budget: an answered run may end at `env.deadline` (grace, a blocked trailing write).
        let parse_deadline = Instant::now() + CALL_CAP;
        let plugin = self.harness.plugin_id();
        match answered(
            export,
            self.harness.guest_usage_parse(output, parse_deadline),
        )
        .map_err(unreadable)?
        {
            Ok(observation) => {
                convert::observation(plugin, self.key, observation, UsageSource::Active)
                    .map_err(|why| unreadable(malformed(export, why)))
            }
            Err(error) => Err(convert::probe_failure(plugin, error)
                .map_err(|why| unreadable(malformed(export, why)))?),
        }
    }
}
