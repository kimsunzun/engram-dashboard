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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_os_answers_windows_exactly_when_paths_use_windows_rules() {
        assert_eq!(host_os() == HostOs::Windows, windows_paths());
    }

    #[test]
    fn windows_paths_answers_whether_the_host_separates_paths_with_a_backslash() {
        assert_eq!(windows_paths(), std::path::MAIN_SEPARATOR == '\\');
    }
}
