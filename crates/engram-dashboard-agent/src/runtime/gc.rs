//! The store's `.tmp/` folder and GC (ADR-0469): staging folders, deletes that first move the folder into `.tmp/`, the start
//! sweep that empties `.tmp/`, and the GC that removes what no manifest names.
//!
//! - A delete renames the folder into `.tmp/` (no-replace, busy retries), then removes it there. A crash, a cancel or a
//!   failed removal leaves only `.tmp/` debris, which the next start sweeps; the folder is gone from its place either way.
//! - Removals check the cancel between entries and stop at it; the next start's sweep finishes them. GC's planning walk
//!   checks it between entries too.
//! - GC keeps `node/<pinned version>/`, each kept adapter's `adapters/<plugin>/<adapter>/<12 hex>/` and every folder the
//!   store used in this process, and removes everything else under `node/` and `adapters/`. Names are compared ignoring
//!   ASCII letter case: on a case-insensitive volume another spelling is the same folder, and keeping too much is safe.
//!   Whether it may run at all is the caller's decision (`store::RuntimeStore::gc`); a folder it cannot list stops it
//!   before it removes anything.
//! - The store root is resolved to its final path once, when the store starts (`store::RuntimeStore::new`): a root that
//!   is a link — a store moved to another drive — is used at its target, and the link checks start below it.
//! - Neither GC nor the sweep follows a link out of the store. GC deletes nothing when `node/`, `adapters/`, any plugin
//!   or adapter folder under it (used or not), `.tmp/` — or the root, become a link after the start — is a symbolic
//!   link or junction. The sweep checks only the root and `.tmp/` ([`sweep_tmp`]).
// ADR-0469

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use engram_dashboard_platform::fs::{
    is_busy, make_entries_removable, make_removable, rename_no_replace, retry_busy, Retry,
};

use super::cancel::Cancel;
use super::layout::{LockHash, StoreLayout};
use super::lock::shown;
use super::snapshot::RuntimeKey;

/// A rename into or out of the store: right after npm or an unpack wrote them, a virus scanner can hold files in the
/// folder (about 5 s).
pub(crate) const RENAME_RETRY: Retry = Retry {
    retries: 20,
    pause: Duration::from_millis(250),
};

/// Removing one entry: a scanner can still hold a file that was just written (about 200 ms).
const REMOVE_RETRY: Retry = Retry {
    retries: 19,
    pause: Duration::from_millis(10),
};

/// What one GC did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GcOutcome {
    /// Nothing was removed, for this reason.
    Skipped { reason: String },
    /// `removed` and `failed` are paths relative to the store, `/`-separated, each segment in [`shown`] form. A cancel
    /// stops it early: what it had not reached is in neither list.
    Done {
        removed: Vec<String>,
        failed: Vec<String>,
    },
}

/// Why a cancel-aware step stopped.
#[derive(Debug)]
pub(crate) enum Halt {
    Cancelled,
    Failed(io::Error),
}

impl std::fmt::Display for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Halt::Cancelled => write!(f, "cancelled"),
            Halt::Failed(e) => write!(f, "{e}"),
        }
    }
}

/// [`retry_busy`]'s rule — a busy failure is tried again after `retry.pause`, at most `retry.retries` times — with the
/// cancel checked before each attempt and waking each pause. The cancel check right before the attempt that succeeds is
/// the last one: a caller publishing with `attempt` publishes nothing after a cancel it saw.
pub(crate) fn retry_busy_or_cancel(
    retry: Retry,
    cancel: &Cancel,
    mut attempt: impl FnMut() -> io::Result<()>,
) -> Result<(), Halt> {
    let mut retries = 0;
    loop {
        if cancel.is_cancelled() {
            return Err(Halt::Cancelled);
        }
        match attempt() {
            Err(e) if is_busy(&e) && retries < retry.retries => {
                retries += 1;
                if cancel.wait(retry.pause) {
                    return Err(Halt::Cancelled);
                }
            }
            outcome => return outcome.map_err(Halt::Failed),
        }
    }
}

/// Creates `<tmp>/<prefix>-<12 hex>/` (and `tmp` when missing) — a name no other job holds.
pub(crate) fn unique_dir(tmp: &Path, prefix: &str) -> io::Result<PathBuf> {
    fs::create_dir_all(tmp)?;
    let mut attempts = 0;
    loop {
        let dir = tmp.join(format!("{prefix}-{}", short_id()));
        match fs::create_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 3 => attempts += 1,
            Err(e) => return Err(e),
        }
    }
}

fn short_id() -> String {
    let mut id = uuid::Uuid::new_v4().simple().to_string();
    id.truncate(12);
    id
}

/// Removes a folder, file or link — a link itself, never what it points to — entry by entry, checking the cancel before
/// each one. Each entry gets busy retries; a read-only file — an npm cache entry, say — refuses the removal on Windows
/// until its attribute is cleared, so that is tried once. On Unix a folder without its owner bits (unpacked or copied
/// 0555, say) keeps its entries: a listing or a removal refused for permissions makes that folder let them go
/// (`make_entries_removable`, which follows no link) and is tried once more. Missing = done.
pub(crate) fn remove_tree(path: &Path, cancel: &Cancel) -> Result<(), Halt> {
    if cancel.is_cancelled() {
        return Err(Halt::Cancelled);
    }
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        other => other.map_err(Halt::Failed)?,
    };
    // ADR-0469: a link (a junction too) is removed as itself; its target is never listed.
    if meta.file_type().is_symlink() {
        // A link to a folder is a directory entry on Windows and a file entry elsewhere.
        return remove_entry(path, || {
            fs::remove_file(path).or_else(|_| fs::remove_dir(path))
        });
    }
    if meta.is_dir() {
        let entries = match fs::read_dir(path) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) if denied(&e) && entries_made_removable(path) => {
                fs::read_dir(path).map_err(Halt::Failed)?
            }
            Err(e) => return Err(Halt::Failed(e)),
        };
        for entry in entries {
            remove_tree(&entry.map_err(Halt::Failed)?.path(), cancel)?;
        }
        return remove_entry(path, || fs::remove_dir(path));
    }
    remove_entry(path, || fs::remove_file(path))
}

fn remove_entry(path: &Path, remove: impl Fn() -> io::Result<()>) -> Result<(), Halt> {
    let attempt = || match remove() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    let mut outcome = retry_busy(REMOVE_RETRY, attempt);
    if outcome.is_err() && make_removable(path).is_ok() {
        outcome = retry_busy(REMOVE_RETRY, attempt);
    }
    // T-131: on Unix an entry's removal needs its parent folder's write bit, which `make_removable` on the entry never adds.
    if outcome.as_ref().is_err_and(denied) && path.parent().is_some_and(entries_made_removable) {
        outcome = retry_busy(REMOVE_RETRY, attempt);
    }
    outcome.map_err(Halt::Failed)
}

fn denied(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied
}

/// [`make_entries_removable`] on `dir`: true when it changed the folder, so a refused step is worth one more try.
fn entries_made_removable(dir: &Path) -> bool {
    make_entries_removable(dir).unwrap_or_else(|e| {
        tracing::debug!(path = %dir.display(), "runtime folder not made removable: {e}");
        false
    })
}

/// Moves `path` into `.tmp/` and removes it there. `Ok` once it is gone from its place; a removal that then fails or is
/// cancelled is left for the start sweep. `stop_after_rename` is the test seam of a crash between the two steps.
pub(crate) fn discard(
    layout: &StoreLayout,
    path: &Path,
    cancel: &Cancel,
    stop_after_rename: bool,
) -> Result<(), Halt> {
    let aside = unique_dir(&layout.tmp_dir(), "gone").map_err(Halt::Failed)?;
    let target = aside.join("x");
    if let Err(halt) =
        retry_busy_or_cancel(RENAME_RETRY, cancel, || rename_no_replace(path, &target))
    {
        if let Err(e) = fs::remove_dir(&aside) {
            tracing::debug!(path = %aside.display(), "runtime empty .tmp folder left for the sweep: {e}");
        }
        return Err(halt);
    }
    if !stop_after_rename {
        match remove_tree(&aside, cancel) {
            Ok(()) => {}
            Err(Halt::Cancelled) => {
                tracing::debug!(path = %aside.display(), "runtime removal cancelled; left for the sweep")
            }
            Err(e) => {
                tracing::warn!(path = %aside.display(), "runtime folder moved aside but not removed: {e}")
            }
        }
    }
    Ok(())
}

/// The first of `folders` (path, name relative to the store) that is a link, or `None`; an I/O error other than
/// "missing" counts as one (fail closed).
// ADR-0469: GC and the sweep delete through these folders; a link would point them outside the store.
fn first_link(folders: impl IntoIterator<Item = (PathBuf, &'static str)>) -> Option<String> {
    folders
        .into_iter()
        .find_map(|(path, name)| is_link(&path).err().map(|why| format!("{name} {why}")))
}

/// The store root as resolved at the start — a link only when it was swapped for one since.
fn root_folder(layout: &StoreLayout) -> (PathBuf, &'static str) {
    (layout.root().to_owned(), "the store folder")
}

/// `Ok` when `path` is missing or not a link.
fn is_link(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err("is a link".to_owned()),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("could not be inspected: {}", e.kind())),
    }
}

/// Empties `.tmp/` — what a crashed or cancelled job, or a removal that failed, left there. Runs before the store's first
/// job, when no job of this process uses `.tmp/`; deletes nothing when the root or `.tmp/` is a link, and stops at a
/// cancel. A link elsewhere in the store does not stop it: it only lists `.tmp/` and hands each child to [`remove_tree`],
/// which removes a link as itself and never lists through one, so nothing outside `.tmp/` is reached.
pub(crate) fn sweep_tmp(layout: &StoreLayout, cancel: &Cancel) {
    let tmp = layout.tmp_dir();
    if let Some(reason) = first_link([root_folder(layout), (tmp.clone(), ".tmp")]) {
        tracing::warn!("runtime .tmp sweep skipped: {reason}");
        return;
    }
    let entries = match fs::read_dir(&tmp) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return,
        Err(e) => {
            tracing::warn!(path = %tmp.display(), "runtime .tmp not listed: {e}");
            return;
        }
    };
    for entry in entries {
        match entry {
            Ok(entry) => {
                let path = entry.path();
                match remove_tree(&path, cancel) {
                    Ok(()) => {}
                    Err(Halt::Cancelled) => return,
                    Err(e) => {
                        tracing::warn!(path = %path.display(), "runtime .tmp entry not removed: {e}")
                    }
                }
            }
            Err(e) => tracing::warn!(path = %tmp.display(), "runtime .tmp entry not read: {e}"),
        }
    }
}

/// What GC keeps besides the pinned Node: per adapter key the lock-hash folder the plugins name, and every store folder
/// made ready or used in this process.
pub(crate) struct Keep<'a> {
    pub node_version: &'a str,
    pub adapters: &'a BTreeMap<RuntimeKey, LockHash>,
    pub used: &'a BTreeSet<PathBuf>,
}

impl Keep<'_> {
    fn holds_used(&self, dir: &Path) -> bool {
        let dir = folded(dir);
        self.used.iter().any(|used| folded(used).starts_with(&dir))
    }
}

/// A path with ASCII letters lowercased — the case-insensitive comparison of the module header.
fn folded(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_ascii_lowercase())
}

/// Removes what [`Keep`] does not name (module header). `stop_after_rename` = the [`discard`] test seam.
pub(crate) fn run(
    layout: &StoreLayout,
    keep: &Keep<'_>,
    cancel: &Cancel,
    stop_after_rename: bool,
) -> GcOutcome {
    let root = layout.root();
    let linked = first_link([
        root_folder(layout),
        (root.join("node"), "node"),
        (root.join("adapters"), "adapters"),
        (layout.tmp_dir(), ".tmp"),
    ]);
    if let Some(reason) = linked {
        return GcOutcome::Skipped { reason };
    }
    let doomed = match doomed(layout, keep, cancel) {
        Ok(doomed) => doomed,
        Err(reason) => return GcOutcome::Skipped { reason },
    };
    let mut removed = Vec::new();
    let mut failed = Vec::new();
    for (name, path) in doomed {
        match discard(layout, &path, cancel, stop_after_rename) {
            Ok(()) => removed.push(name),
            Err(Halt::Cancelled) => break,
            Err(Halt::Failed(e)) => {
                tracing::warn!(folder = %name, "runtime gc could not remove a folder: {e}");
                failed.push(name);
            }
        }
    }
    GcOutcome::Done { removed, failed }
}

/// Every folder GC removes, as (shown name, path). The whole walk happens before anything is removed, so a folder that
/// cannot be listed, a plugin or adapter folder that is a link — under a plugin or adapter GC would remove whole too —
/// or a cancel removes nothing; a cancel is `Err("cancelled")`.
fn doomed(
    layout: &StoreLayout,
    keep: &Keep<'_>,
    cancel: &Cancel,
) -> Result<Vec<(String, PathBuf)>, String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let go_on = || go_on(cancel);
    let mut doomed = Vec::new();
    for (name, path) in children(&layout.root().join("node"), "node", cancel)? {
        go_on()?;
        if !same(&name, keep.node_version) && !keep.holds_used(&path) {
            doomed.push((format!("node/{}", shown(&name)), path));
        }
    }
    for (plugin, plugin_dir) in children(&layout.root().join("adapters"), "adapters", cancel)? {
        go_on()?;
        let shown_plugin = format!("adapters/{}", shown(&plugin));
        // ADR-0469: every plugin and adapter folder is checked for a link before anything is planned, used or not.
        let adapters = folder_children(&plugin_dir, &shown_plugin, cancel)?;
        for (adapter, adapter_dir) in &adapters {
            go_on()?;
            is_link(adapter_dir)
                .map_err(|why| format!("{shown_plugin}/{} {why}", shown(adapter)))?;
        }
        let named = keep.adapters.keys().any(|key| same(key.plugin(), &plugin));
        if !named && !keep.holds_used(&plugin_dir) {
            doomed.push((shown_plugin, plugin_dir));
            continue;
        }
        for (adapter, adapter_dir) in adapters {
            go_on()?;
            let shown_adapter = format!("{shown_plugin}/{}", shown(&adapter));
            let kept = keep
                .adapters
                .iter()
                .find(|(key, _)| same(key.plugin(), &plugin) && same(key.adapter(), &adapter))
                .map(|(_, lock)| lock);
            if kept.is_none() && !keep.holds_used(&adapter_dir) {
                doomed.push((shown_adapter, adapter_dir));
                continue;
            }
            for (hash, hash_dir) in children(&adapter_dir, &shown_adapter, cancel)? {
                go_on()?;
                if kept.is_some_and(|lock| same(&lock.folder_name(), &hash))
                    || keep.holds_used(&hash_dir)
                {
                    continue;
                }
                doomed.push((format!("{shown_adapter}/{}", shown(&hash)), hash_dir));
            }
        }
    }
    Ok(doomed)
}

/// `Err("cancelled")` once the cancel is set.
fn go_on(cancel: &Cancel) -> Result<(), String> {
    match cancel.is_cancelled() {
        true => Err("cancelled".to_owned()),
        false => Ok(()),
    }
}

/// [`children`] of `path` when it is a folder, none when it is a file; `Err` when it is a link or cannot be inspected
/// (missing included) — the caller may remove `path` whole, so what is below it must have been seen.
// ADR-0469
fn folder_children(
    path: &Path,
    shown_path: &str,
    cancel: &Cancel,
) -> Result<Vec<(String, PathBuf)>, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(format!("{shown_path} is a link")),
        Ok(meta) if meta.is_dir() => children(path, shown_path, cancel),
        Ok(_) => Ok(Vec::new()),
        Err(e) => Err(format!("{shown_path} could not be inspected: {}", e.kind())),
    }
}

/// The entries of `dir` by name (a name that is not UTF-8 in its lossy form, which no kept name matches); a missing
/// folder has none. Checks the cancel before listing and between entries. `shown_dir` names it in the error.
fn children(
    dir: &Path,
    shown_dir: &str,
    cancel: &Cancel,
) -> Result<Vec<(String, PathBuf)>, String> {
    go_on(cancel)?;
    let not_listed = |e: io::Error| format!("{shown_dir} could not be listed: {}", e.kind());
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(not_listed(e)),
    };
    let mut listed = Vec::new();
    for entry in entries {
        go_on(cancel)?;
        let entry = entry.map_err(not_listed)?;
        listed.push((
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
        ));
    }
    Ok(listed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("engram-gc-unit-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    // A plugin folder GC would remove whole: anything but a plain file or a listed folder must stop the plan.
    #[test]
    fn folder_children_refuses_what_it_cannot_inspect_and_lists_only_a_folder() {
        let dir = scratch("folder-children");
        let cancel = Cancel::new();
        fs::create_dir_all(dir.join("plugin").join("a")).unwrap();
        fs::write(dir.join("file"), "x").unwrap();
        let listed = folder_children(&dir.join("plugin"), "adapters/plugin", &cancel).unwrap();
        assert_eq!(
            listed.into_iter().map(|(name, _)| name).collect::<Vec<_>>(),
            ["a"]
        );
        assert!(folder_children(&dir.join("file"), "adapters/file", &cancel)
            .unwrap()
            .is_empty());
        let missing = folder_children(&dir.join("gone"), "adapters/gone", &cancel).unwrap_err();
        assert!(
            missing.starts_with("adapters/gone could not be inspected"),
            "{missing}"
        );
        // A NUL in the name fails the metadata read itself on every OS.
        let unreadable = folder_children(&dir.join("x\0y"), "adapters/x", &cancel).unwrap_err();
        assert!(
            unreadable.starts_with("adapters/x could not be inspected"),
            "{unreadable}"
        );
        cancel.cancel();
        assert_eq!(
            folder_children(&dir.join("plugin"), "adapters/plugin", &cancel),
            Err("cancelled".to_owned())
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
