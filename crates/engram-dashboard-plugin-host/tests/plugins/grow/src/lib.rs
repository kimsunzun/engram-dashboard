//! Test plugin `grow`: `overrides` allocates 1 MiB blocks until memory growth fails (past the 64 MiB store limit), so the plugin fails at load.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        let mut held: Vec<Vec<u8>> = Vec::new();
        loop {
            held.push(std::hint::black_box(vec![1u8; 1 << 20]));
        }
    }

    fn resume_failure_kind(_harness: String, _evidence: String) -> Option<String> {
        None
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
