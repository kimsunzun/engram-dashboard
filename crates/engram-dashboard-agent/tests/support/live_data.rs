//! The data folder every live ACP lane shares (TRD S52.5 §16): its runtime store holds the pinned Node.js and the built-in
//! plugin's adapters, filled by the first of these lanes that needs them — the store downloads what is missing, about
//! 120 MB — and reused by every later run of any lane. No test removes it. The real-host runtime lane
//! (`tests/runtime_real_hosts.rs`) does not fill it: it installs into a folder of its own and removes it. `ENGRAM_ACP_LIVE_DATA` moves it; else
//! `<temp>/engram-acp-live/data`. Shared by the agent crate's `tests/acp_record.rs` and the daemon's
//! `tests/acp_chat_live.rs` (by `#[path]`).

use std::path::PathBuf;

/// The variable that names the shared data folder.
pub const LIVE_DATA_ENV: &str = "ENGRAM_ACP_LIVE_DATA";

/// The shared data folder (created when missing).
pub fn shared_data_dir() -> PathBuf {
    let dir = std::env::var_os(LIVE_DATA_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("engram-acp-live").join("data"));
    std::fs::create_dir_all(&dir).expect("the shared live data folder");
    dir
}
