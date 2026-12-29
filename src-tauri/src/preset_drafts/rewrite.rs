//! The structural rewrite of a draft's lists and the projection of a `preset.get` answer onto a draft's stored shape — pure JSON
//! functions. The shell knows no list name: a top-level field whose value is an array is a list, an object item carries its
//! library path in `path`, and a plain string item (`folders`) is no library path and is left alone. Paths compare by path key
//! (case folded as the OS does — platform `path_key`), name by name, as the daemon's own rewrite does (`LibPath::replace_prefix`).
// ADR-0270: no shell → agent dependency — no list names here.
// ADR-0525 decision 3

use std::collections::BTreeSet;
use std::path::Path;

use engram_dashboard_platform::fs::{path_key, PathKey};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use ts_rs::TS;

/// One old → new row of a structural reply (`library.move` · `rename` · `relink` · `copy` `mapping`), applied in order: each
/// maps what the rows before it made of a path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MapRow {
    pub from: String,
    pub to: String,
    /// Only `from` itself maps, nothing below it.
    pub exact: bool,
}

pub(crate) fn key(path: &str) -> PathKey {
    path_key(Path::new(path))
}

/// `path` with its leading names `from` replaced by `to`; `None` = `path` is neither `from` nor under it.
fn replace_prefix(path: &str, from: &str, to: &str) -> Option<String> {
    let mut names = path.split('/');
    for want in from.split('/') {
        let have = names.next()?;
        if key(have) != key(want) {
            return None;
        }
    }
    let mut moved = to.to_owned();
    for name in names {
        moved.push('/');
        moved.push_str(name);
    }
    Some(moved)
}

/// Whether `path` is `folder` or lies under it.
pub(crate) fn within(path: &str, folder: &str) -> bool {
    replace_prefix(path, folder, "").is_some()
}

fn row_maps(row: &MapRow, path: &str) -> Option<String> {
    if row.exact {
        (key(path) == key(&row.from)).then(|| row.to.clone())
    } else {
        replace_prefix(path, &row.from, &row.to)
    }
}

/// `path` after every row in order; `None` = it ends at the same spelling.
pub(crate) fn mapped(rows: &[MapRow], path: &str) -> Option<String> {
    let new = rows
        .iter()
        .fold(path.to_owned(), |at, row| row_maps(row, &at).unwrap_or(at));
    (new != path).then_some(new)
}

fn item_path(item: &Value) -> Option<&str> {
    item.as_object()?.get("path")?.as_str()
}

/// The lists of `doc` after a structural reply — `None` = nothing changed. In each list: an object item equal to or under a
/// `removed` path, or equal to a `removed_exact` one, goes (judged on the path it had), every other object item's `path` follows
/// `rows`, and a list that changed keeps only the first place of each path. Plain strings stay as they are.
// The daemon's rule (asset-library `ops/reference_fix.rs` `moved_lists`): drop first, then re-point, first place kept in a touched list only.
pub(crate) fn rewrite_lists(
    doc: &Map<String, Value>,
    rows: &[MapRow],
    removed: &[String],
    removed_exact: &[String],
) -> Option<Map<String, Value>> {
    let mut out = doc.clone();
    let mut any = false;
    for value in out.values_mut() {
        let Value::Array(items) = value else {
            continue;
        };
        let before = items.len();
        items.retain(|item| {
            !item_path(item).is_some_and(|path| {
                removed.iter().any(|gone| within(path, gone))
                    || removed_exact.iter().any(|gone| key(path) == key(gone))
            })
        });
        let mut changed = items.len() != before;
        for item in items.iter_mut() {
            if let Some(new) = item_path(item).and_then(|path| mapped(rows, path)) {
                item["path"] = Value::String(new);
                changed = true;
            }
        }
        if changed {
            let mut seen = BTreeSet::new();
            items.retain(|item| item_path(item).is_none_or(|path| seen.insert(key(path))));
            any = true;
        }
    }
    any.then_some(out)
}

/// The fields of a `preset.get` answer that `stored` holds, in the shape `stored` keeps them: per list, each read item cut to the
/// shape of the list's first stored item — a string takes the read item's `path`, an object takes exactly the stored item's
/// fields (absent = `null`). A stored list that is empty needs no shape: only an empty read list equals it.
pub(crate) fn project_read(
    read: &Map<String, Value>,
    stored: &Map<String, Value>,
) -> Map<String, Value> {
    stored
        .iter()
        .map(|(name, list)| {
            let read_value = read.get(name).cloned().unwrap_or(Value::Null);
            let projected = match (list.as_array().and_then(|items| items.first()), read_value) {
                (Some(shape), Value::Array(items)) => Value::Array(
                    items
                        .into_iter()
                        .map(|item| project_item(shape, item))
                        .collect(),
                ),
                (_, other) => other,
            };
            (name.clone(), projected)
        })
        .collect()
}

fn project_item(shape: &Value, item: Value) -> Value {
    match (shape, item) {
        (Value::String(_), item) => match item_path(&item) {
            Some(path) => Value::String(path.to_owned()),
            None => item,
        },
        (Value::Object(fields), Value::Object(read)) => Value::Object(
            fields
                .keys()
                .map(|name| (name.clone(), read.get(name).cloned().unwrap_or(Value::Null)))
                .collect(),
        ),
        (_, item) => item,
    }
}
