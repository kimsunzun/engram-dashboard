//! The data folder every live ACP lane shares (TRD S52.5 §16): its runtime store holds the pinned Node.js and the built-in
//! plugin's adapters, filled by the first of these lanes that needs them — the store downloads what is missing, about
//! 120 MB — and reused by every later run of any lane. No test removes it. The real-host runtime lane
//! (`tests/runtime_real_hosts.rs`) does not fill it: it installs into a folder of its own and removes it. `ENGRAM_ACP_LIVE_DATA` moves it; else
//! `<temp>/engram-acp-live/data`. Shared by the agent crate's `tests/acp_record.rs` and the daemon's
//! `tests/acp_chat_live.rs` (by `#[path]`). A run holds the folder's [`RUN_LOCK`] from its first call until its process ends,
//! so two live runs — of any lane, from any worktree or session — never overlap on it: each spawns adapters from the same
//! scripts and installs into the same store.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;

/// The variable that names the shared data folder.
pub const LIVE_DATA_ENV: &str = "ENGRAM_ACP_LIVE_DATA";

/// The file in the shared data folder a live run holds locked while it runs.
pub const RUN_LOCK: &str = "live-run.lock";

/// How long a run waits for another run's [`RUN_LOCK`]: a hang guard — a whole live suite takes well under it.
const RUN_LOCK_GUARD: Duration = Duration::from_secs(60 * 60);

/// The shared data folder (created when missing), its [`RUN_LOCK`] held by this process — waited for while another run holds it.
pub fn shared_data_dir() -> PathBuf {
    let dir = std::env::var_os(LIVE_DATA_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("engram-acp-live").join("data"));
    std::fs::create_dir_all(&dir).expect("the shared live data folder");
    hold_run_lock(&dir);
    dir
}

/// Locks `dir`'s [`RUN_LOCK`] once for the rest of this process; the OS lets it go when the process ends, however it ends. A
///   held lock is said on stderr — written directly, so a test's captured output does not hide it — then waited for up to
///   [`RUN_LOCK_GUARD`].
fn hold_run_lock(dir: &Path) {
    static HELD: OnceLock<File> = OnceLock::new();
    HELD.get_or_init(|| {
        let path = dir.join(RUN_LOCK);
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .unwrap_or_else(|e| panic!("open {}: {e}", path.display()));
        let mut said = false;
        let mut failed = None;
        let locked = wait_until(RUN_LOCK_GUARD, || match file.try_lock() {
            Ok(()) => true,
            Err(TryLockError::WouldBlock) => {
                if !said {
                    said = true;
                    let notice = format!(
                        "another live run holds {}; waiting for it to end (up to {RUN_LOCK_GUARD:?})\n",
                        path.display()
                    );
                    let _ = std::io::stderr().write_all(notice.as_bytes());
                }
                false
            }
            Err(TryLockError::Error(e)) => {
                failed = Some(e);
                true
            }
        });
        if let Some(e) = failed {
            panic!("lock {}: {e}", path.display());
        }
        assert!(
            locked,
            "another live run held {} for {RUN_LOCK_GUARD:?} — is it hung?",
            path.display()
        );
        file
    });
}
