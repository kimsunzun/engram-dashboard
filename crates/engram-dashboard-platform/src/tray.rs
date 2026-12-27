//! What a click on the app's tray icon does on this OS, as a plain answer — no I/O.

/// What a click on the tray icon does. Named by what the person sees; the caller wires its menu and its texts to it.
// ADR-0541
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconClick {
    /// A left click opens the app's window; the menu is on the right click.
    LeftOpensWindow,
    /// A click opens the menu.
    OpensMenu,
    /// No click reaches the app: the desktop's panel opens the menu, and the menu is the only way in.
    MenuOnly,
}

/// The answer for the OS this is built for.
// ADR-0541: one arm per OS and no fallback — another `target_os` does not compile until it gets its own arm.
pub const fn icon_click() -> IconClick {
    #[cfg(target_os = "windows")]
    {
        IconClick::LeftOpensWindow
    }
    #[cfg(target_os = "macos")]
    {
        IconClick::OpensMenu
    }
    #[cfg(target_os = "linux")]
    {
        IconClick::MenuOnly
    }
    // A phone has no tray icon to click.
    #[cfg(target_os = "android")]
    {
        IconClick::MenuOnly
    }
    #[cfg(target_os = "ios")]
    {
        IconClick::MenuOnly
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_click_answers_the_value_decided_for_the_os_it_runs_on() {
        let decided = match std::env::consts::OS {
            "windows" => IconClick::LeftOpensWindow,
            "macos" => IconClick::OpensMenu,
            "linux" | "android" | "ios" => IconClick::MenuOnly,
            other => panic!("no decided tray click for {other}"),
        };
        assert_eq!(icon_click(), decided);
    }
}
