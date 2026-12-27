//! The locked write path: one edit of a preset file, and the rewrite a relink, a mount rename and a move, rename or delete
//! run per file. The edits = `changes.rs`, the answer view, built inside the change and settled after it = `view.rs`.
//!
//! ## Rules (invariants)
//!
//! - **One edit, one change.** An edit passes the first-scan entrance (its failure `library-unavailable`) and is
//!   refused when its preset's mount cannot be read (walked again first — ADR-0400 decision 6), so its disk is never
//!   touched under the write lock; the folders an `add` names are stat'ed before the change, outside every lock; then one
//!   [`LibraryService::change_at`] runs, under its write lock and in this order: link admission
//!   (`LibraryService::admit`) before any read, the store read of the file's current bytes, the parse, the `baseRev`
//!   check against the `rev` of those bytes, the operation over [`PresetLists`] keeping every kept item's origin, no
//!   write when the lists come out unchanged, `format::rewrite_lists`, the link admission and the file's tag again
//!   (moved since the read over other bytes, no longer admitted, or not readable again: `rev-mismatch`, nothing
//!   written), `LibraryStore::write_atomic`, and the item made from the written bytes applied per item.
//! - **Never re-created.** A file or parent missing at the read answers `not-found` before anything is written.
//! - **Bytes read are applied also on a refusal.** When the bytes read differ from the catalog item, the item made from
//!   them is applied before the edit can refuse, so the next edit is judged against them.
//!
//! ## Refusals every edit can answer
//!
//! A path of one name (a mount's top, or a name at the virtual root) `InvalidArgument` · `virtual-root-read-only`,
//! before anything else about the target (ADR-0400 decision 5); no first scan applied `Unavailable` ·
//! `library-unavailable`; the preset's mount cannot be read `Unavailable` · `library-unavailable` `{mount, message}`
//! (ADR-0400 decision 6); a stale root generation `Conflict` · `root-generation-stale`; a dot or temp name below the
//! mount's top `InvalidArgument` · `item-path-invalid`; a name that is not `.yaml` / `.yml` `InvalidArgument` ·
//! `wrong-kind`; a path in no registered mount `NotFound` · `not-found`; a link at or above the file `InvalidArgument`
//! · `path-through-link`; the file or a parent missing `NotFound` · `not-found` (nothing is re-created); another read
//! error or a link probe error `Unavailable` · `library-read-failed`; the file changed outside Engram between its read
//! and the write (its tag moved and its bytes differ) `Conflict` · `rev-mismatch` with the current `rev` — `null` when
//! it no longer passes its admission or cannot be read again —, the file as it was; a file that does not read as a
//! preset, or one the writer cannot rewrite exactly, `InvalidArgument` with the reader's or writer's code
//! (`WriteError::to_reason`), the file untouched; a failed write `Unavailable` · [`LIBRARY_WRITE_FAILED`], the file as
//! it was.
// ADR-0324
// ADR-0341
// ADR-0358
// ADR-0365
// ADR-0366
// ADR-0378
// ADR-0400

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_platform::fs::PathKey;
use serde_json::{json, Value};

use super::view::PendingView;
use super::{
    as_read, dot_or_temp, invalid, lists_ref, not_found, read_refused, ITEM_LISTS,
    LIBRARY_WRITE_FAILED, REV_MISMATCH,
};
use crate::catalog::{key, yaml_file, yaml_item, Catalog, Item, ItemContent};
use crate::format::read::WRONG_KIND;
use crate::format::{parse_preset, rewrite_lists, ParseError, PresetDoc, PresetLists, YAML_SYNTAX};
use crate::launch::{sha256_hex, LIBRARY_READ_FAILED};
use crate::mounts::{admits_inside, Mounts};
use crate::path::{LibPath, PresetItem};
use crate::store::ContentTag;
use crate::{
    refuse_unusable_now, virtual_root_read_only, LibraryRefusal, LibraryService, MountsNow,
    RefusalClass, LIBRARY_READ_CAP, PATH_THROUGH_LINK,
};

/// What an edit's operation sees inside the change: the file as just read and the catalog with it applied.
pub(crate) struct Edit<'a> {
    pub(crate) doc: &'a PresetDoc,
    pub(crate) catalog: &'a Catalog,
    pub(crate) mounts: &'a Mounts,
}

/// What [`LibraryService::rewrite_in`] committed: `op`'s answer, the preset as committed (the file as read when its
/// lists came out unchanged) with its `rev`, and whether the file was written.
pub(crate) struct Rewritten<T> {
    pub(crate) answer: T,
    pub(crate) doc: PresetDoc,
    pub(crate) rev: String,
    pub(crate) written: bool,
}

impl LibraryService {
    /// One edit of library preset `preset` (module header): the first-scan entrance, then `op` inside one
    /// [`LibraryService::change_at`] over the file as just read; `op` answers the new lists and its own answer. The
    /// answer view of the preset as committed is built inside the same change. Refusals: those every edit can answer
    /// (module header), `base_rev` other than the `rev` read `Conflict` · [`REV_MISMATCH`], and `op`'s own.
    pub(super) fn edit<T>(
        &self,
        preset: &LibPath,
        root_generation: Option<u64>,
        base_rev: Option<&str>,
        op: impl FnOnce(&Edit<'_>) -> Result<(PresetLists, T), LibraryRefusal>,
    ) -> Result<(T, PendingView), LibraryRefusal> {
        self.refuse_unadmitted_target(preset)?;
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: no write into a mount that cannot be read — its disk is not touched under the write lock.
        self.refuse_unusable_mount(preset)?;
        self.change_at(root_generation, |catalog, mounts, seq| {
            // ADR-0400 decision 6: judged again from the recorded state, before any disk IO.
            if let Err(refusal) = refuse_unusable_now(mounts, preset) {
                return (Err(refusal), Vec::new());
            }
            let mut touched = Vec::new();
            let answer = self.edit_in(preset, base_rev, catalog, mounts, seq, op, &mut touched);
            (answer, touched)
        })?
    }

    /// The checks of an edit target by name alone, before any mount lookup: a path of one name
    /// `virtual-root-read-only`, a dot or temp name below the mount's top `item-path-invalid` (as
    /// [`LibraryService::admit`] refuses them), then a name that is not `.yaml` / `.yml` — the only files that hold
    /// presets — `wrong-kind`.
    // ADR-0400 decision 5
    pub(super) fn refuse_unadmitted_target(&self, preset: &LibPath) -> Result<(), LibraryRefusal> {
        if preset.parent().is_none() {
            return Err(virtual_root_read_only(Some(preset)));
        }
        if !admits_inside(preset) {
            return Err(dot_or_temp(preset));
        }
        match yaml_file(preset) {
            true => Ok(()),
            false => Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                WRONG_KIND,
                json!({ "path": preset.as_str() }),
            )),
        }
    }

    /// The steps of [`LibraryService::edit`] inside the change; `touched` gathers every key applied.
    #[allow(clippy::too_many_arguments)]
    fn edit_in<T>(
        &self,
        preset: &LibPath,
        base_rev: Option<&str>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        seq: &dyn Fn() -> u64,
        op: impl FnOnce(&Edit<'_>) -> Result<(PresetLists, T), LibraryRefusal>,
        touched: &mut Vec<PathKey>,
    ) -> Result<(T, PendingView), LibraryRefusal> {
        let done = self.rewrite_in(preset, base_rev, catalog, mounts, seq, op, touched)?;
        let pending = self.pending_view(catalog, mounts, preset, &done.doc, &done.rev);
        Ok((done.answer, pending))
    }

    /// One preset file's rewrite inside a change (module header, from the link admission to the per-item apply), with
    /// no answer view — what an edit and each file of a relink run. `touched` gathers every key applied, also when it
    /// refuses. Refusals: those every edit can answer (module header) but the first two, `base_rev` other than the
    /// `rev` read `Conflict` · [`REV_MISMATCH`], the file changed between the read and the write (its tag moved and its
    /// bytes differ) `Conflict` · [`REV_MISMATCH`] (the current bytes applied, nothing written — or, when it no longer
    /// passes its admission or its tag or bytes cannot be read again, `rev` `null` and nothing applied), and `op`'s
    /// own.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rewrite_in<T>(
        &self,
        preset: &LibPath,
        base_rev: Option<&str>,
        catalog: &mut Catalog,
        mounts: &Mounts,
        seq: &dyn Fn() -> u64,
        op: impl FnOnce(&Edit<'_>) -> Result<(PresetLists, T), LibraryRefusal>,
        touched: &mut Vec<PathKey>,
    ) -> Result<Rewritten<T>, LibraryRefusal> {
        let file = self.admit(mounts, preset)?;
        let read_seq = seq();
        let (tag, bytes) = self
            .store
            .tag(&file)
            .and_then(|tag| Ok((tag, self.store.read(&file, LIBRARY_READ_CAP)?)))
            .map_err(|e| read_refused(preset, &e))?;
        let rev = sha256_hex(&bytes);
        let holds = matches!(
            catalog.get(&key(preset)).map(|item| &item.content),
            Some(ItemContent::Preset { rev: held, .. }) if *held == rev
        );
        if !holds {
            touched.extend(self.apply_bytes(catalog, preset, &bytes, tag, read_seq));
        }
        let backends = &*self.values.backends;
        let text = std::str::from_utf8(&bytes).map_err(|_| {
            invalid(ParseError::new(YAML_SYNTAX, "the file is not valid UTF-8", None).to_reason())
        })?;
        let doc = parse_preset(text.strip_prefix('\u{feff}').unwrap_or(text), backends)
            .map_err(|e| invalid(e.to_reason()))?;
        // A file that parses but declares its `kind` where the scan does not see it (a flow mapping) is no catalog item:
        //   the apply above removed it, and an edit answering for it would describe a preset `preset.get` cannot find.
        if !matches!(
            catalog.get(&key(preset)).map(|item| &item.content),
            Some(ItemContent::Preset { .. })
        ) {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                WRONG_KIND,
                json!({ "path": preset.as_str() }),
            ));
        }
        if base_rev.is_some_and(|base| base != rev) {
            return Err(LibraryRefusal::new(
                RefusalClass::Conflict,
                REV_MISMATCH,
                json!({ "rev": rev }),
            ));
        }
        let (lists, answer) = op(&Edit {
            doc: &doc,
            catalog,
            mounts,
        })?;
        if same_lists(&as_read(&doc), &lists) {
            return Ok(Rewritten {
                answer,
                doc,
                rev,
                written: false,
            });
        }
        let written = rewrite_lists(text, &lists, backends).map_err(|e| invalid(e.to_reason()))?;
        // The answer describes the written file, so it must read as a preset — checked before the write, a writer
        //   refusal like the others (the file untouched).
        let written_doc = parse_preset(
            written.strip_prefix('\u{feff}').unwrap_or(&written),
            backends,
        )
        .map_err(|e| invalid(e.to_reason()))?;
        // T-123: the tag read again under the same hold, so an outside edit since the read is not overwritten; a moved
        //   tag over the same bytes (a touch, a sync tool) is no edit. A write between this check and the rename is still
        //   lost (no file lock across processes).
        // ADR-0365: the re-check passes the first read's admission again, so a name that became a link is never followed.
        let changed = |rev: Value| {
            LibraryRefusal::new(RefusalClass::Conflict, REV_MISMATCH, json!({ "rev": rev }))
        };
        let now = match self.admit(mounts, preset) {
            Ok(_) => self.store.tag(&file).map_err(|e| format!("{e}")),
            Err(refusal) => Err(format!("{refusal:?}")),
        };
        let unread = |why: &str| {
            tracing::debug!(
                preset = preset.as_str(),
                "preset check before the write failed; not written: {}",
                escape_controls(why)
            );
            changed(Value::Null)
        };
        match now {
            Ok(now) if now == tag => {}
            Ok(now) => {
                let current_seq = seq();
                let current = match self.store.read(&file, LIBRARY_READ_CAP) {
                    Ok(current) => current,
                    Err(e) => return Err(unread(&e.to_string())),
                };
                let current_rev = sha256_hex(&current);
                if current_rev != rev {
                    touched.extend(self.apply_bytes(catalog, preset, &current, now, current_seq));
                    return Err(changed(json!(current_rev)));
                }
            }
            Err(why) => return Err(unread(&why)),
        }
        let written_seq = seq();
        self.store
            .write_atomic(&file, written.as_bytes())
            .map_err(|e| {
                LibraryRefusal::new(
                    RefusalClass::Unavailable,
                    LIBRARY_WRITE_FAILED,
                    json!({ "path": preset.as_str(), "why": e.to_string() }),
                )
            })?;
        let tag = self.tag_after_write(preset, &file, written.len());
        touched.extend(self.apply_bytes(catalog, preset, written.as_bytes(), tag, written_seq));
        tracing::info!(preset = preset.as_str(), "preset written");
        Ok(Rewritten {
            answer,
            doc: written_doc,
            rev: sha256_hex(written.as_bytes()),
            written: true,
        })
    }

    /// The tag of `file` (library path `path`) just written with `len` bytes, or a stand-in when it cannot be read: the
    /// item is applied racy whatever its tag (`Catalog::apply_items`), so a stand-in only costs a re-read.
    pub(crate) fn tag_after_write(&self, path: &LibPath, file: &Path, len: usize) -> ContentTag {
        self.store.tag(file).unwrap_or_else(|e| {
            tracing::debug!(
                path = path.as_str(),
                "tag after write failed; applying a stand-in tag: {e}"
            );
            ContentTag {
                modified: SystemTime::now(),
                size: len as u64,
                identity: None,
            }
        })
    }

    /// Link admission for a new way into the catalog, answering `path`'s disk path in its mount's folder: `path` must
    /// lie below a mount's top (a path of one name `InvalidArgument` · `virtual-root-read-only`, judged first), pass
    /// [`admits_inside`] (else
    /// `InvalidArgument` · `item-path-invalid`), lie in a registered mount (else `NotFound` · `not-found`), and lie
    /// below no link inside the mount (else `InvalidArgument` · [`PATH_THROUGH_LINK`]; a probe
    /// error `Unavailable` · `library-read-failed`). A name that is missing or under a file passes: nothing below it
    /// can be a link, and the read that follows answers it. `LibraryStore` read and write follow links, so it runs
    /// before any read or write of `path`.
    // ADR-0365
    // ADR-0400
    pub(crate) fn admit(&self, mounts: &Mounts, path: &LibPath) -> Result<PathBuf, LibraryRefusal> {
        if path.parent().is_none() {
            return Err(virtual_root_read_only(Some(path)));
        }
        if !admits_inside(path) {
            return Err(dot_or_temp(path));
        }
        let (mount, Some(rest)) = mounts
            .locate(path)
            .ok_or_else(|| not_found(path.as_str()))?
        else {
            unreachable!("a path of two names or more has a rest in its mount");
        };
        let file = rest.to_path(&mount.folder);
        match self.store.first_link(&mount.folder, &rest) {
            Ok(None) => Ok(file),
            Ok(Some(_)) => Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                PATH_THROUGH_LINK,
                json!({ "path": path.as_str() }),
            )),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                Ok(file)
            }
            Err(e) => Err(LibraryRefusal::new(
                RefusalClass::Unavailable,
                LIBRARY_READ_FAILED,
                json!({ "path": path.as_str(), "why": e.to_string() }),
            )),
        }
    }

    /// Applies the item `bytes` make at `path` (read after `read_seq`); bytes that declare no `kind` remove the item, as
    /// a scan would.
    fn apply_bytes(
        &self,
        catalog: &mut Catalog,
        path: &LibPath,
        bytes: &[u8],
        tag: ContentTag,
        read_seq: u64,
    ) -> Vec<PathKey> {
        match yaml_item(bytes, &*self.values.backends, None) {
            Some((kind, content)) => catalog.apply_items(
                vec![Item {
                    path: path.clone(),
                    kind,
                    tag,
                    read_seq,
                    digest: sha256_hex(bytes),
                    content,
                }],
                true,
            ),
            None => {
                let at = key(path);
                match catalog.remove(&at, read_seq) {
                    true => vec![at],
                    false => Vec::new(),
                }
            }
        }
    }
}

/// Whether `a` and `b` write the same lists: per item its spelling, tag and origin (not its line), per folder its
/// path and origin, and the dropped old tag keys. Where the unmodeled entries go is left out: with the same entries both
/// placements give the file's order.
fn same_lists(a: &PresetLists, b: &PresetLists) -> bool {
    let items =
        |list: &[PresetItem]| -> Vec<(String, Option<String>, Option<crate::path::ItemOrigin>)> {
            list.iter()
                .map(|item| (item.target.spelling(), item.backend.clone(), item.origin))
                .collect()
        };
    ITEM_LISTS
        .into_iter()
        .all(|list| items(lists_ref(a, list)) == items(lists_ref(b, list)))
        && a.folders == b.folders
        && a.drop_old_tag_key == b.drop_old_tag_key
}
