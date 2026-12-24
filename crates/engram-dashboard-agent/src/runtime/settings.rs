//! The daemon's `runtime.toml` (`<data>/daemon/config/runtime.toml`, ADR-0469 decision 6): the override folder and the
//! downloader's proxy. A preference file (ADR-0264): a missing file means the defaults, and a file that cannot be read or
//! parsed means the defaults after one warning.
//!
//! ```toml
//! [runtime]
//! override_dir = "D:/engram-runtime-copy"   # a copy of a store; checked by the store, not here
//! https_proxy = "http://proxy.example:8080"
//! no_proxy = ".corp.example"
//! ```
// ADR-0264
// ADR-0469

use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::fetch::ProxySettings;
use super::lock::toml_error;

/// The largest `runtime.toml` read; a bigger file is not a preference file.
pub const MAX_RUNTIME_TOML_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuntimeSettings {
    /// As written; the store checks it (absolute, outside the store) when it starts.
    pub override_dir: Option<PathBuf>,
    /// The file's own values; [`ProxySettings::effective`] puts them over the environment's.
    pub proxy: ProxySettings,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SettingsFile {
    runtime: Option<RuntimeSection>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeSection {
    override_dir: Option<String>,
    https_proxy: Option<String>,
    no_proxy: Option<String>,
}

/// Reads `path`; see the module header for what a missing, unreadable or broken file gives.
pub fn read_runtime_settings(path: &Path) -> RuntimeSettings {
    let text = match std::fs::File::open(path)
        .and_then(|file| engram_dashboard_base::file::read_capped(file, MAX_RUNTIME_TOML_BYTES))
    {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return RuntimeSettings::default(),
        Err(e) => {
            tracing::warn!(path = %path.display(), "runtime.toml not read; using defaults: {}", e.kind());
            return RuntimeSettings::default();
        }
    };
    match parse_runtime_settings(&text) {
        Ok(settings) => settings,
        Err(why) => {
            tracing::warn!(path = %path.display(), "runtime.toml not valid; using defaults: {why}");
            RuntimeSettings::default()
        }
    }
}

/// The error is a position and a fixed phrase, never the file's text — a proxy URL may hold a password.
pub fn parse_runtime_settings(text: &str) -> Result<RuntimeSettings, String> {
    let file: SettingsFile = toml::from_str(text).map_err(|e| toml_error(text, &e).to_string())?;
    let Some(section) = file.runtime else {
        return Ok(RuntimeSettings::default());
    };
    // An empty value is unset, as for the proxy environment variables.
    let set = |value: Option<String>| value.filter(|v| !v.trim().is_empty());
    Ok(RuntimeSettings {
        override_dir: set(section.override_dir).map(PathBuf::from),
        proxy: ProxySettings {
            https_proxy: set(section.https_proxy),
            no_proxy: set(section.no_proxy),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_capture::Capture;
    use std::sync::{Arc, Mutex};
    use tracing::Level;

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("engram-runtime-toml-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_runtime_section_gives_the_override_and_the_proxy() {
        let settings = parse_runtime_settings(
            "[runtime]\noverride_dir = \"D:/copy\"\nhttps_proxy = \"http://p:8080\"\nno_proxy = \".corp\"\n",
        )
        .unwrap();
        assert_eq!(settings.override_dir, Some(PathBuf::from("D:/copy")));
        assert_eq!(settings.proxy.https_proxy.as_deref(), Some("http://p:8080"));
        assert_eq!(settings.proxy.no_proxy.as_deref(), Some(".corp"));
        assert_eq!(
            parse_runtime_settings("").unwrap(),
            RuntimeSettings::default()
        );
        assert_eq!(
            parse_runtime_settings("[runtime]\noverride_dir = \" \"\n").unwrap(),
            RuntimeSettings::default()
        );
    }

    #[test]
    fn a_missing_file_is_the_defaults_without_a_warning() {
        let dir = scratch("missing");
        let lines = Arc::new(Mutex::new(Vec::new()));
        let settings = tracing::subscriber::with_default(Capture(lines.clone()), || {
            read_runtime_settings(&dir.join("runtime.toml"))
        });
        assert_eq!(settings, RuntimeSettings::default());
        assert!(lines.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ADR-0264: a broken preference file is the defaults, after one warning that repeats nothing from the file.
    #[test]
    fn a_broken_file_warns_once_and_gives_the_defaults() {
        let dir = scratch("broken");
        let path = dir.join("runtime.toml");
        for text in [
            "[runtime]\nhttps_proxy = \"http://user:secret@p:8080\"\nunknown_key = 1\n",
            "[runtime\nhttps_proxy = \"http://user:secret@p:8080\"\n",
            "[runtime]\noverride_dir = 5\n",
        ] {
            std::fs::write(&path, text).unwrap();
            let lines = Arc::new(Mutex::new(Vec::new()));
            let settings = tracing::subscriber::with_default(Capture(lines.clone()), || {
                read_runtime_settings(&path)
            });
            assert_eq!(settings, RuntimeSettings::default(), "{text}");
            let lines = lines.lock().unwrap();
            assert_eq!(lines.len(), 1, "{text}: {lines:?}");
            assert_eq!(lines[0].0, Level::WARN);
            let message = &lines[0].1["message"];
            assert!(message.starts_with("runtime.toml not valid"), "{message}");
            assert!(!message.contains("secret"), "{message}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
