//! Test plugin `spin-imports`: `overrides` calls the `log` import forever (the wall-clock cap ends it), so the plugin fails at load.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        loop {
            common::host::log(common::host::LogLevel::Info, "spin-imports: overrides");
        }
    }

    fn resume_failure_kind(_harness: String, _evidence: String) -> Option<String> {
        None
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
