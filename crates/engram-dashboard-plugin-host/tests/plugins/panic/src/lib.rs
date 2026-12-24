//! Test plugin `panic`: `overrides` panics, so the plugin fails at load.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        panic!("panic: overrides")
    }

    fn resume_failure_kind(_harness: String, _evidence: String) -> Option<String> {
        None
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
