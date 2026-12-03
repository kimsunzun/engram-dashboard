//! Test plugin `api-mismatch`: A healthy guest whose manifest names `api = "9.9.9"`; its `engram:api-version` section carries the real API version.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        Vec::new()
    }

    fn resume_failure_kind(_harness: String, _evidence: String) -> Option<String> {
        None
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
