//! Test plugin `ok`: Two harnesses, `ok-a` and `ok-b`; only `ok-b` overrides `resume-failure-kind`, which answers `ok-b:` + the evidence.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        vec![("ok-b".into(), "resume-failure-kind".into())]
    }

    fn resume_failure_kind(_harness: String, evidence: String) -> Option<String> {
        Some(format!("ok-b:{evidence}"))
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
