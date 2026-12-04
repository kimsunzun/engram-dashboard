//! The host OS's path and environment-name rules, as plain answers over text. The guest runs in wasm, where `std::path`
//! follows unix rules whatever the host is, so every path the guest builds or reads goes through these functions with
//! the OS the `host-os` import names. Host-target tests pass the OS the goldens were recorded on.
// ADR-0436
// ADR-0439

/// The OS the host runs on (the `host-os` import).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Macos,
    Linux,
}

impl Os {
    /// Whether paths use Windows rules (`\` and `/` both separate, a drive or UNC prefix).
    pub fn windows_paths(self) -> bool {
        self == Os::Windows
    }

    fn is_separator(self, c: char) -> bool {
        c == '/' || (self.windows_paths() && c == '\\')
    }

    /// `base` joined with one plain `part` as `PathBuf::join` does on that OS: one separator between them unless `base`
    /// already ends with one, so an empty `part` leaves a trailing separator.
    pub fn join(self, base: &str, part: &str) -> String {
        let mut out = String::with_capacity(base.len() + 1 + part.len());
        out.push_str(base);
        if !base.is_empty() && !base.ends_with(|c| self.is_separator(c)) {
            out.push(if self.windows_paths() { '\\' } else { '/' });
        }
        out.push_str(part);
        out
    }

    /// Whether two paths are the same name for the OS. On Windows only ASCII letters fold: the host compares with the
    /// OS uppercase table (platform `same_path`), under which no non-ASCII character folds to an ASCII one, so the two
    /// agree whenever one side is ASCII — every use here compares a listed name with a fixed ASCII name, or two paths
    /// whose differing part is ASCII. Two non-ASCII spellings that differ only in case read as different here.
    pub fn same_path(self, a: &str, b: &str) -> bool {
        if self.windows_paths() {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    }

    /// Whether two environment-variable names are the same variable — Windows folds ASCII case (platform `env_key_eq`).
    pub fn env_key_eq(self, a: &str, b: &str) -> bool {
        if self.windows_paths() {
            a.eq_ignore_ascii_case(b)
        } else {
            a == b
        }
    }

    /// `path` with `/` as its separator: on Windows each `\` becomes `/`; other OSes keep it (platform
    /// `forward_slash_text`).
    pub fn forward_slash_text(self, path: &str) -> String {
        if self.windows_paths() {
            path.replace('\\', "/")
        } else {
            path.to_owned()
        }
    }

    /// Whether `path` is absolute for the OS (`Path::is_absolute`): on Windows a drive letter, `:` and a separator, or
    /// two leading separators (a UNC or verbatim prefix); elsewhere a leading `/`.
    pub fn is_absolute(self, path: &str) -> bool {
        if !self.windows_paths() {
            return path.starts_with('/');
        }
        let mut chars = path.chars();
        match (chars.next(), chars.next(), chars.next()) {
            (Some(drive), Some(':'), Some(sep)) => {
                drive.is_ascii_alphabetic() && self.is_separator(sep)
            }
            (Some(a), Some(b), Some(_)) => self.is_separator(a) && self.is_separator(b),
            _ => false,
        }
    }

    /// The components of a relative listed path as `Path::components` yields them on that OS — `None` when one is not a
    /// normal component (a root, a drive prefix, `..`, or a leading `.`). Empty components and a `.` after the first
    /// are dropped, as `Path::components` drops them.
    pub fn normal_parts(self, path: &str) -> Option<Vec<&str>> {
        if path.starts_with(|c| self.is_separator(c)) {
            return None;
        }
        if self.windows_paths() {
            let bytes = path.as_bytes();
            if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
                return None;
            }
        }
        let mut parts = Vec::new();
        for (index, part) in path.split(|c| self.is_separator(c)).enumerate() {
            match part {
                "" => {}
                "." if index == 0 => return None,
                "." => {}
                ".." => return None,
                part => parts.push(part),
            }
        }
        Some(parts)
    }
}

/// Characters `cmd.exe /c` may interpret in an argument: `%NAME%` expands even inside quotes, and `& ^ | < >` act
/// outside quotes.
// ADR-0092
const CMD_UNSAFE_CHARS: &[char] = &['%', '&', '^', '|', '<', '>'];

/// Whether a text reaches a CLI behind the Windows console wrapping unchanged: none of the cmd characters and no
/// control character (platform `text_is_cli_safe`).
// ADR-0092
pub fn text_is_cli_safe(text: &str) -> bool {
    !text
        .chars()
        .any(|c| CMD_UNSAFE_CHARS.contains(&c) || c.is_control())
}

/// Whether a path reaches a CLI behind the Windows console wrapping unchanged — the same rule on every OS, so a path
/// that passes here passes on Windows (platform `path_is_cli_safe`; a guest string is always UTF-8).
// ADR-0092
pub fn path_is_cli_safe(path: &str) -> bool {
    !path.contains(CMD_UNSAFE_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_adds_one_separator_of_the_os() {
        assert_eq!(Os::Windows.join(r"\\h\s\a", "b"), r"\\h\s\a\b");
        assert_eq!(Os::Windows.join(r"C:\a\", "b"), r"C:\a\b");
        assert_eq!(Os::Windows.join("C:/a/", "b"), "C:/a/b");
        assert_eq!(Os::Windows.join(r"C:\a", ""), r"C:\a\");
        assert_eq!(Os::Linux.join("/a", "b"), "/a/b");
        assert_eq!(Os::Linux.join(r"/a\", "b"), r"/a\/b");
    }

    #[test]
    fn same_path_folds_ascii_case_on_windows_only() {
        assert!(Os::Windows.same_path("CLAUDE.md", "claude.MD"));
        assert!(!Os::Linux.same_path("CLAUDE.md", "claude.MD"));
        assert!(!Os::Windows.same_path("\u{131}", "I"));
        assert!(!Os::Windows.same_path("\u{212A}", "k"));
    }

    #[test]
    fn normal_parts_follow_path_components() {
        assert_eq!(
            Os::Windows.normal_parts(r".claude\rules/a.md"),
            Some(vec![".claude", "rules", "a.md"])
        );
        assert_eq!(
            Os::Linux.normal_parts(r".claude\rules"),
            Some(vec![r".claude\rules"])
        );
        assert_eq!(
            Os::Windows.normal_parts("a//b/./c/"),
            Some(vec!["a", "b", "c"])
        );
        for odd in ["./a", "../a", "a/../b", "/a", r"\a", "C:a", "C:/a"] {
            assert_eq!(Os::Windows.normal_parts(odd), None, "{odd}");
        }
        assert_eq!(Os::Linux.normal_parts("C:a"), Some(vec!["C:a"]));
    }

    #[test]
    fn absolute_paths_follow_the_os_rule() {
        for absolute in [r"C:\a", "C:/a", r"\\h\s\a", "//h/s/a"] {
            assert!(Os::Windows.is_absolute(absolute), "{absolute}");
        }
        for relative in [r"\a", "C:a", "a/b", "", "C:"] {
            assert!(!Os::Windows.is_absolute(relative), "{relative}");
        }
        assert!(Os::Linux.is_absolute("/a"));
        assert!(!Os::Linux.is_absolute(r"C:\a"));
    }

    #[test]
    fn cli_safe_text_also_refuses_control_characters() {
        assert!(text_is_cli_safe("a b (c)!"));
        assert!(!text_is_cli_safe("a\tb"));
        assert!(!text_is_cli_safe("a%b"));
        assert!(path_is_cli_safe("a\tb"));
    }

    #[test]
    fn cli_safe_paths_hold_none_of_the_cmd_characters() {
        assert!(path_is_cli_safe(r"D:\a (b)!"));
        for c in CMD_UNSAFE_CHARS {
            assert!(!path_is_cli_safe(&format!(r"D:\a{c}b")), "{c}");
        }
    }
}
