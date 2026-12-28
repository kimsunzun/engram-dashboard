//! The spelling the shell takes of a library path (`<mount>/…`) — its shape and size only: no file is looked at, and whether the path exists is the daemon's answer.

/// Past it a path is refused, never cut. A list of `layout::library_view` at its own cap (`MAX_PATHS`) of paths this long about fills that module's `MAX_SAVED_BYTES`.
const MAX_PATH_CHARS: usize = 1024;

/// A virtual path: backslashes read as `/`, no leading · trailing `/`, no empty · `.` · `..` part, no control character. `Err` = the refusal's text, which names `field`.
pub(crate) fn virtual_path(field: &str, raw: &str) -> Result<String, String> {
    let path = raw.trim().replace('\\', "/");
    let path = path.trim_matches('/');
    if path.is_empty() {
        return Err(format!(
            "{field} is empty — give a path that starts with its folder (mount) name"
        ));
    }
    if path.chars().count() > MAX_PATH_CHARS {
        return Err(format!(
            "{field} is longer than {MAX_PATH_CHARS} characters"
        ));
    }
    if path.chars().any(char::is_control) {
        return Err(format!("{field} holds a control character"));
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(format!(
            "{field} {path:?} has an empty, \".\" or \"..\" part — give the path as the library shows it"
        ));
    }
    Ok(path.to_string())
}
