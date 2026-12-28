//! The shell-side layout of a data folder — the folder and file names below its root ([`DataLayout`]). Where the root is comes from the caller.
//! The `daemon.json` place · `logs\` are copies of the daemon's `data_dir` — the shell has no production dependency on the daemon crate, so it keeps its own, and a same-path test (in `pc::discovery::layout`) binds whether the two copies yield the same path (ADR-0271 decision 4). Changing it changes both copies in the same change.
//! The shell folder names (`shell\…` · `webview\`) are canonical here and a disk contract — changed, the data of existing folders is left unread; no code moves it over (ADR-0264 — old data is discarded).
// ADR-0271 · ADR-0264

use std::path::{Path, PathBuf};

/// Connection and lock file name — the daemon writes it, the shell and scripts read it (ADR-0135: lock file = connection file).
pub(crate) const DAEMON_FILE: &str = "daemon.json";

const DAEMON_DIR: &str = "daemon";
const SHELL_DIR: &str = "shell";
const CONFIG_DIR: &str = "config";
const STATE_DIR: &str = "state";
/// Disposable contents: the lock + connection file · the per-account shell-token file · the spawn attachment files carrying agent tokens · the temp folder.
const RUN_DIR: &str = "run";
const WEBVIEW_DIR: &str = "webview";
const LOGS_DIR: &str = "logs";

/// The shell-side layout of one data folder (`root`) — only computes paths, never looks at the disk. The daemon folder is known only by the `daemon.json` place (a copy); the rest is the daemon's `data_dir::DataLayout` (ADR-0271 decision 4), and the shell does not create the daemon folder.
// ADR-0264 · ADR-0271
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataLayout {
    root: PathBuf,
}

impl DataLayout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The daemon's lock and connection file — the record clients read is published only here.
    pub fn daemon_file(&self) -> PathBuf {
        self.root.join(DAEMON_DIR).join(RUN_DIR).join(DAEMON_FILE)
    }

    /// `account`'s shell-token file next to [`Self::daemon_file`] — the name is protocol's, shared with the daemon (ADR-0395).
    pub fn token_file(&self, account: &str) -> PathBuf {
        self.root
            .join(DAEMON_DIR)
            .join(RUN_DIR)
            .join(engram_dashboard_protocol::token_file_name(account))
    }

    pub fn shell_config_dir(&self) -> PathBuf {
        self.root.join(SHELL_DIR).join(CONFIG_DIR)
    }

    pub fn shell_state_dir(&self) -> PathBuf {
        self.root.join(SHELL_DIR).join(STATE_DIR)
    }

    pub fn shell_run_dir(&self) -> PathBuf {
        self.root.join(SHELL_DIR).join(RUN_DIR)
    }

    pub fn webview_dir(&self) -> PathBuf {
        self.root.join(WEBVIEW_DIR)
    }

    /// ADR-0264
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join(LOGS_DIR)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shell_path_hangs_off_the_root_in_its_component_and_kind() {
        let root = PathBuf::from("R");
        let l = DataLayout::new(&root);
        assert_eq!(l.root(), root.as_path());
        assert_eq!(
            l.daemon_file(),
            root.join("daemon").join("run").join("daemon.json")
        );
        assert_eq!(
            l.token_file("S-1-5-21-9"),
            root.join("daemon")
                .join("run")
                .join("daemon-token.S-1-5-21-9")
        );
        assert_eq!(l.shell_config_dir(), root.join("shell").join("config"));
        assert_eq!(l.shell_state_dir(), root.join("shell").join("state"));
        assert_eq!(l.shell_run_dir(), root.join("shell").join("run"));
        assert_eq!(l.webview_dir(), root.join("webview"));
        assert_eq!(l.logs_dir(), root.join("logs"));
    }
}
