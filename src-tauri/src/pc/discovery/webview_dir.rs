//! The write check of the webview data folder: [`check_data_dir_writable`] with its reason mapped for that folder. The shell hands it to its `webview_env::WebviewEnv`.

use std::path::Path;

use super::{check_data_dir_writable, DiscoveryError};

/// Does not create the folder (if it was created to try, it is undone) — the folder is created by Tauri when it creates the window.
pub(crate) fn fs_check(dir: &Path) -> Result<(), String> {
    check_data_dir_writable(dir).map_err(webview_reason)
}

// Take out only the failure reason — that error's text (「extract to a writable location」) is a remedy for the data root and does not suit the webview folder. The path is carried by the log's `dir` field.
fn webview_reason(e: DiscoveryError) -> String {
    match e {
        DiscoveryError::DataDirUnwritable { reason, .. } => reason,
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::webview_env::WebviewEnv;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engram-webview-env-{tag}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // ── Production check (discovery) as is ──

    #[test]
    fn real_check_chooses_an_existing_dir() {
        let root = scratch("ok");
        let dir = root.join("webview");
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(
            WebviewEnv::new(dir.clone(), fs_check).chosen_dir(),
            Some(dir.as_path())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_fallback_reason_is_the_cause_without_the_data_root_advice() {
        let reason = webview_reason(DiscoveryError::DataDirUnwritable {
            path: "R/webview".into(),
            reason: "access denied (test)".into(),
        });
        assert_eq!(reason, "access denied (test)");
    }

    #[test]
    fn real_check_falls_back_when_a_file_sits_in_the_folder_spot() {
        let root = scratch("file");
        let dir = root.join("webview");
        std::fs::write(&dir, b"not a folder").unwrap();
        assert_eq!(WebviewEnv::new(dir, fs_check).chosen_dir(), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    // A fresh install has neither the webview folder nor the data root above it.
    #[test]
    fn real_check_chooses_a_dir_that_does_not_exist_yet_and_leaves_no_folder() {
        let root = scratch("missing");
        let dir = root.join("data").join("webview");
        assert_eq!(
            WebviewEnv::new(dir.clone(), fs_check).chosen_dir(),
            Some(dir.as_path())
        );
        assert!(!root.join("data").exists(), "what the check made is undone");
        let _ = std::fs::remove_dir_all(&root);
    }
}
