//! What the store takes from an invoke or a draft file — the module head's "Admission".

use serde_json::{Map, Value};

use super::disk::DraftFile;
use super::types::{refused, DraftRefusal, INVALID_ARGUMENT};

/// The largest list object a view may send, serialized — far above a real preset's lists, and under the file cap.
const MAX_LISTS_BYTES: usize = 1024 * 1024;
const MAX_LIST_FIELDS: usize = 32;
pub(super) const MAX_LIST_ITEMS: usize = 4096;
const MAX_DAEMON_ID_CHARS: usize = 256;
pub(super) const MAX_FILE_REV_CHARS: usize = 256;
/// Paths per argument of a structural reply (`mapping` · `removed` · `written` · `trashed`).
pub(super) const MAX_MAP_PATHS: usize = 65_536;
/// A restored `rev` above this is not ours — keeps the counter far from overflow and exact as a webview number.
pub(super) const MAX_REV: u64 = 1 << 52;

/// `preset.save`'s argument names that are not lists — never a draft field.
const RESERVED_FIELDS: [&str; 3] = ["path", "base_rev", "root_generation"];

pub(super) fn check_daemon_id(daemon_id: &str) -> Result<String, DraftRefusal> {
    let id = daemon_id.trim();
    if id.is_empty() || id.chars().count() > MAX_DAEMON_ID_CHARS || id.chars().any(char::is_control)
    {
        return Err(refused(
            INVALID_ARGUMENT,
            "daemon_id must be the library.status daemon_id",
        ));
    }
    Ok(id.to_owned())
}

pub(super) fn check_path(field: &str, path: &str) -> Result<String, DraftRefusal> {
    crate::library_path::virtual_path(field, path).map_err(|text| refused(INVALID_ARGUMENT, text))
}

pub(super) fn check_paths(field: &str, paths: &[String]) -> Result<Vec<String>, DraftRefusal> {
    if paths.len() > MAX_MAP_PATHS {
        return Err(refused(
            INVALID_ARGUMENT,
            format!("{field} holds more than {MAX_MAP_PATHS} paths"),
        ));
    }
    paths.iter().map(|path| check_path(field, path)).collect()
}

pub(super) fn check_rev(field: &str, rev: &str) -> Result<(), DraftRefusal> {
    if rev.chars().count() > MAX_FILE_REV_CHARS || rev.chars().any(char::is_control) {
        return Err(refused(
            INVALID_ARGUMENT,
            format!("{field} must be a file rev"),
        ));
    }
    Ok(())
}

/// What a key's address is: (daemon id, path as spelled).
pub(super) fn address(daemon_id: &str, path: &str) -> Result<(String, String), DraftRefusal> {
    Ok((check_daemon_id(daemon_id)?, check_path("path", path)?))
}

/// A list object: lists only (arrays of strings or of objects carrying a string `path`), none named as a `preset.save` argument,
/// sizes capped.
// The shell knows no list name (ADR-0270 · TRD M93); refusing the non-list argument names keeps a draft from steering the save.
pub(super) fn admit_lists(field: &str, lists: &Map<String, Value>) -> Result<(), DraftRefusal> {
    let invalid = |why: String| Err(refused(INVALID_ARGUMENT, format!("{field}: {why}")));
    if lists.len() > MAX_LIST_FIELDS {
        return invalid(format!("more than {MAX_LIST_FIELDS} fields"));
    }
    for (name, value) in lists {
        if RESERVED_FIELDS.contains(&name.as_str()) {
            return invalid(format!("{name:?} is not a list"));
        }
        let Value::Array(items) = value else {
            return invalid(format!("{name:?} is not a list"));
        };
        if items.len() > MAX_LIST_ITEMS {
            return invalid(format!("{name:?} holds more than {MAX_LIST_ITEMS} items"));
        }
        let well_formed = items.iter().all(|item| match item {
            Value::String(_) => true,
            Value::Object(fields) => fields.get("path").is_some_and(Value::is_string),
            _ => false,
        });
        if !well_formed {
            return invalid(format!(
                "{name:?} holds an item that is neither a string nor an object with a string path"
            ));
        }
    }
    let bytes = serde_json::to_vec(lists).map_or(usize::MAX, |bytes| bytes.len());
    if bytes > MAX_LISTS_BYTES {
        return invalid(format!("{bytes} bytes — the limit is {MAX_LISTS_BYTES}"));
    }
    Ok(())
}

/// A restored file passes the same checks as the invokes; its `rev` is capped.
pub(super) fn admit_file(draft: &DraftFile) -> Result<String, String> {
    let reason = |refusal: DraftRefusal| refusal.message;
    check_daemon_id(&draft.daemon_id).map_err(reason)?;
    let path = check_path("path", &draft.path).map_err(reason)?;
    admit_lists("current", &draft.current).map_err(reason)?;
    admit_lists("baseline", &draft.baseline).map_err(reason)?;
    if let Some(rev) = &draft.base_rev {
        check_rev("base_rev", rev).map_err(reason)?;
    }
    if draft.rev == 0 || draft.rev > MAX_REV {
        return Err(format!("rev {} is out of range", draft.rev));
    }
    Ok(path)
}
