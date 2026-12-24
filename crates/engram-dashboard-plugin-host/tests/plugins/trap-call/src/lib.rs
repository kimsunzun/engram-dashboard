//! Test plugin `trap-call`: loads fine; `resume-failure-kind` acts by the mode passed as its evidence: `panic` panics, `spin` loops on pure
//! compute forever, `log-loop` calls the `log` import forever, `list-dir-loop` calls `list-dir` forever (on the path after
//! `list-dir-loop:`, or on `.` when none is given — the guest cannot know its own folder), `grow` allocates until memory
//! growth fails, `sleep` sleeps 10 s through std (which waits on a WASI pollable), `count` answers how many `count` calls
//! this instance has seen (a new instance starts again at 1), `hold-until:<path>` logs `trap-call: holding` once and then
//! calls `read-file` on that path until it succeeds (the host creates the file to release it) and answers `held`; any
//! other mode is answered as itself.

#[macro_use]
#[path = "../../common.rs"]
mod common;

use std::sync::atomic::{AtomicU32, Ordering};

use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

static COUNT: AtomicU32 = AtomicU32::new(0);

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        vec![("trap-call".into(), "resume-failure-kind".into())]
    }

    fn resume_failure_kind(_harness: String, mode: String) -> Option<String> {
        match mode.as_str() {
            "panic" => panic!("trap-call: panic mode"),
            "spin" => spin(),
            "log-loop" => log_loop(),
            "list-dir-loop" => list_dir_loop("."),
            "grow" => grow(),
            "sleep" => {
                std::thread::sleep(std::time::Duration::from_secs(10));
                Some("slept".into())
            }
            "count" => Some((COUNT.fetch_add(1, Ordering::SeqCst) + 1).to_string()),
            _ => {
                if let Some(path) = mode.strip_prefix("list-dir-loop:") {
                    list_dir_loop(path)
                } else if let Some(path) = mode.strip_prefix("hold-until:") {
                    hold_until(path)
                } else {
                    Some(mode)
                }
            }
        }
    }

    cheap_exports!();
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);

fn spin() -> ! {
    let mut n: u64 = 0;
    loop {
        n = std::hint::black_box(n.wrapping_add(1));
    }
}

fn log_loop() -> ! {
    loop {
        common::host::log(common::host::LogLevel::Info, "trap-call: log-loop");
    }
}

fn list_dir_loop(path: &str) -> ! {
    loop {
        let _ = std::hint::black_box(common::host::list_dir(path));
    }
}

fn hold_until(path: &str) -> Option<String> {
    common::host::log(common::host::LogLevel::Info, "trap-call: holding");
    while common::host::read_file(path).is_err() {}
    Some("held".into())
}

fn grow() -> ! {
    let mut held: Vec<Vec<u8>> = Vec::new();
    loop {
        held.push(std::hint::black_box(vec![1u8; 1 << 20]));
    }
}
