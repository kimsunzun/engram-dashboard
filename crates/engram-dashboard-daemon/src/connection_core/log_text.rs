/// Trims a client-given string for a log — both length and shape.
///
/// Length: the wire has no frame size cap; cuts at a character boundary. Shape: escapes control characters — the log layer uses the
/// Display value as is, so a newline in a name would split a line and forge an entry. Range: `char::is_control` (C0/C1); U+2028 passes
/// and the fmt layer does not split on it.
/// The width fits one piece of a name. ★Do not widen it★.
///
/// Scope is this crate's log fields; do not widen this to "everything" (three earlier editions did and each had counterexamples):
/// - Guards: an unverified peer's string in a log field — the socket layer (`connection_core`), delivery (`command_delivery::deliver`), roster
///   disconnect (`logged_names` of `command_roster`), the control routes (`control::mcp_server` · `control::registry`), the messaging host.
/// - Exception 1, values the daemon made (like the `conn-<id>` owner token, `previous_owner` of `command_roster::CommandRoster::attach`):
///   that place carries a trigger — the commit changing the stored value must fix that line too.
/// - Exception 2, typed values (`Uuid` · `ErrorCode` · `http::Method` · `Path`): the type carries the shape.
/// - Exception 3, outside this crate: the `Origin` · `Host` of a refused WS upgrade are masked by the transport (`AcceptRefusal`, logged by `link::server`).
/// - Not covered: the `: {e}` interpolation at the end of a message string (the logging convention allows only that).
///
/// `control::agent::preview` is for response wording only and lets control characters through.
pub(crate) fn sanitize_for_log(text: &str) -> String {
    const MAX_CHARS: usize = 64;
    let mut out = String::new();
    for ch in text.chars().take(MAX_CHARS) {
        if ch.is_control() {
            out.extend(ch.escape_debug());
        } else {
            out.push(ch);
        }
    }
    if text.chars().nth(MAX_CHARS).is_some() {
        out.push('…');
    }
    out
}
