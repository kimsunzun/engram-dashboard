//! Test plugin `reads-data-dir`: `resume-failure-kind` reads the path given as its evidence with the `read-file` import and answers `ok` or `err:` + the error text.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        vec![("reads-data-dir".into(), "resume-failure-kind".into())]
    }

    fn resume_failure_kind(_harness: String, path: String) -> Option<String> {
        match common::host::read_file(&path) {
            Ok(_) => Some("ok".into()),
            Err(e) => Some(format!("err:{e}")),
        }
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
