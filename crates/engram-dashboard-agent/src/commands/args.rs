use engram_dashboard_command::CommandError;

/// A whitespace-only value is **rejected rather than folded into absence**.
///
/// ★An unset shell variable expanding to an empty argument (`--parent "$UNSET"`) realistically comes in★ — folding it as "not given" would turn one typo into a different action (hierarchy release etc.).
/// ★Emitted **all gathered**, not cut per field★: cutting at the first would make a caller sending three blanks repeat rejection and fix three times (like the entry's unknown-field check — `CommandTable::check_args`).
/// ★Guidance differs **per field** (load-bearing)★: a caller (especially an LLM) rejected again after doing as told circles the same place — telling a required field "may be omitted" gets the omitting retry rejected as 「missing」, and telling a field where `null` is an
/// active instruction only "fill in a value" hides that branch. Each field gets **the way that works for that field** ([`Blank`]).
pub(crate) fn reject_blanks(fields: &[(&str, Option<&str>, Blank)]) -> Result<(), CommandError> {
    let advice: Vec<String> = fields
        .iter()
        .filter(|(_, given, _)| is_blank(*given))
        .map(|(field, _, what)| match what {
            Blank::NeedsValue => format!("{field} needs a real value"),
            Blank::OrOmit => format!("{field} must either carry a value or be left out entirely"),
            Blank::OrElse(alternative) => format!("{field} needs {alternative}"),
        })
        .collect();
    if advice.is_empty() {
        return Ok(());
    }
    Err(CommandError::invalid_argument(format!(
        "blank value(s) — an empty argument is usually an unset shell variable: {}",
        advice.join("; ")
    )))
}

/// **What actually works** for a field that came blank.
pub(crate) enum Blank<'a> {
    /// A value is required (omitting it is rejected as 「missing」).
    NeedsValue,
    /// Putting a value in or omitting the field entirely works.
    OrOmit,
    /// There is a branch other than a value — that branch is carried in the text as is (e.g. a field where `null` is an active instruction).
    OrElse(&'a str),
}

pub(super) fn is_blank(given: Option<&str>) -> bool {
    given.is_some_and(|v| v.trim().is_empty())
}

/// All names of fields that came blank — used when **the verb writes** the rejection text directly (places where the constraint is a combination, not one field).
pub(super) fn blank_fields<'a>(fields: &[(&'a str, Option<&str>)]) -> Vec<&'a str> {
    fields
        .iter()
        .filter(|(_, given)| is_blank(*given))
        .map(|(field, _)| *field)
        .collect()
}
