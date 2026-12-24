//! The host's OS rules as plain answers, for a caller whose own text follows them — no I/O.
// ADR-0266

/// Whether the host uses Windows path rules (`\` as a separator, a drive or UNC prefix). A caller that writes a path
/// into text another program reads (a script path, a config key) asks this instead of branching on the OS itself.
// ADR-0420
pub fn windows_paths() -> bool {
    cfg!(windows)
}

/// The OS family the host runs on, for a caller that must tell another program which path and environment-name rules
/// apply (a plugin's `host-os` import). Other unix-likes answer `Linux` — the nearest rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOs {
    Windows,
    Macos,
    Linux,
}

// ADR-0439
pub fn host_os() -> HostOs {
    if cfg!(windows) {
        HostOs::Windows
    } else if cfg!(target_vendor = "apple") {
        HostOs::Macos
    } else {
        HostOs::Linux
    }
}

/// The host's (OS, arch) pairs the runtime store has a Node.js build for, by Rust's `std::env::consts` names, and the key
/// each one goes by — Node's dist file names (`node-v<version>-<key>.<ext>`), which the host lock's artifact tables use.
// ADR-0469
const RUNTIME_PLATFORMS: [(&str, &str, &str); 4] = [
    ("windows", "x86_64", "win-x64"),
    ("linux", "x86_64", "linux-x64"),
    ("macos", "aarch64", "darwin-arm64"),
    ("macos", "x86_64", "darwin-x64"),
];

/// The key of the Node.js build for this host, or `None` on an OS or arch the runtime store has no build for — the caller
/// reports that as unavailable, naming the OS and arch.
// ADR-0469
pub fn runtime_platform_key() -> Option<&'static str> {
    runtime_platform_key_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// Every key [`runtime_platform_key`] can answer, so a lock file can be checked to cover them all.
// ADR-0469
pub fn runtime_platform_keys() -> impl Iterator<Item = &'static str> {
    RUNTIME_PLATFORMS.iter().map(|&(_, _, key)| key)
}

fn runtime_platform_key_for(os: &str, arch: &str) -> Option<&'static str> {
    RUNTIME_PLATFORMS
        .iter()
        .find(|&&(o, a, _)| o == os && a == arch)
        .map(|&(_, _, key)| key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_platform_key_names_the_node_build_of_each_supported_os_and_arch() {
        assert_eq!(
            runtime_platform_key_for("windows", "x86_64"),
            Some("win-x64")
        );
        assert_eq!(
            runtime_platform_key_for("linux", "x86_64"),
            Some("linux-x64")
        );
        assert_eq!(
            runtime_platform_key_for("macos", "aarch64"),
            Some("darwin-arm64")
        );
        assert_eq!(
            runtime_platform_key_for("macos", "x86_64"),
            Some("darwin-x64")
        );
    }

    #[test]
    fn runtime_platform_key_is_none_for_an_unsupported_os_or_arch() {
        for (os, arch) in [
            ("windows", "aarch64"),
            ("linux", "aarch64"),
            ("windows", "x86"),
            ("freebsd", "x86_64"),
            ("android", "aarch64"),
        ] {
            assert_eq!(runtime_platform_key_for(os, arch), None, "{os}-{arch}");
        }
    }

    #[test]
    fn runtime_platform_key_of_this_host_is_one_of_the_listed_keys_when_it_has_one() {
        if let Some(key) = runtime_platform_key() {
            assert!(runtime_platform_keys().any(|k| k == key), "{key}");
        }
        assert_eq!(runtime_platform_keys().count(), RUNTIME_PLATFORMS.len());
    }

    #[test]
    fn host_os_answers_windows_exactly_when_paths_use_windows_rules() {
        assert_eq!(host_os() == HostOs::Windows, windows_paths());
    }

    #[test]
    fn windows_paths_answers_whether_the_host_separates_paths_with_a_backslash() {
        assert_eq!(windows_paths(), std::path::MAIN_SEPARATOR == '\\');
    }
}
