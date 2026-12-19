//! Create (`newFolder {parent?, name}` · `newFile {folder?, name, kind}`) — inherent [`LibraryService`] methods answering
//! the new path.
//!
//! ## Rules (invariants)
//!
//! - **Nothing at the top.** A create needs a parent folder: none (the virtual root) refuses `virtual-root-read-only`
//!   before anything else — a mount's top changes only through the mount commands (ADR-0400 decision 5). A mount's top
//!   is a parent like any folder.
//! - **One change, never an overwrite.** After the name rules, the first-scan entrance and the refusal of a mount that
//!   cannot be read (walked again first — ADR-0400 decision 6; its disk is never touched under the write lock), one
//!   [`LibraryService::change_at`] write lock holds, in this order: the parent folder's link admission (ADR-0365), the
//!   existence check, the create and the new item or folder entered into the catalog. The create itself refuses a name
//!   that is taken (`LibraryStore::create_new` · `create_dir` — the existence check is only a fast path), so a name
//!   that exists is refused, never replaced; a missing parent is refused, never created.
//! - **The catalog follows the create, not a read-back.** A new file's item is made from the bytes written, as a scan
//!   makes it (a `SKILL.md` makes its folder a skill); a new folder replaces whatever the catalog still held at or below
//!   its path (nothing is there on disk once it is made).
//! - **Templates parse.** A markdown file is empty; a settings or preset file holds `kind`, `version: 1` and an empty
//!   `description`, which the readers accept (a file without `version` does not read); a `hooks.json` holds
//!   `{"hooks": {}}`, the smallest shape the hook read accepts, and makes its folder a hook (ADR-0420). A hook is
//!   refused in a mount's top and beside a `SKILL.md`, where it would make none; its folder is listed before the write
//!   lock (ADR-0366 decision 1).
// ADR-0365
// ADR-0366
// ADR-0400

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_platform::fs::{same_path, PathKey};
use serde_json::json;

use crate::catalog::{
    hook_file_name, key, skill_file_name, within, Catalog, Item, ScanItem, ScanResult, SKILL_FILE,
};
use crate::edit::{dot_or_temp, lib_path, not_found, LIBRARY_WRITE_FAILED};
use crate::format::read::ITEM_PATH_INVALID;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{admits_inside, in_builtin, Mount, MountPath, Mounts};
use crate::path::LibPath;
use crate::store::{ContentTag, EntryKind, ScanEntry, ScanListing};
use crate::{
    mount_read_only, refuse_unusable_now, stale_root_generation, virtual_root_read_only,
    LibraryRefusal, LibraryService, RefusalClass, ROOT_GENERATION_STALE,
};

/// The code of a create whose name is already taken (`args` = `{path}`); nothing is replaced.
pub const NAME_EXISTS: &str = "name-exists";

/// What a `newFile` makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewFileKind {
    /// An instruction: an empty `.md`.
    Markdown,
    Settings,
    Preset,
    /// A hook's `hooks.json` (ADR-0420).
    Hook,
}

impl NewFileKind {
    /// The file's first bytes.
    fn template(self) -> &'static str {
        match self {
            NewFileKind::Markdown => "",
            NewFileKind::Settings => "kind: settings\nversion: 1\ndescription: \n",
            NewFileKind::Preset => "kind: preset\nversion: 1\ndescription: \n",
            NewFileKind::Hook => "{\"hooks\": {}}\n",
        }
    }
}

impl LibraryService {
    /// Creates folder `name` in `parent` and enters it into the catalog. Answers its path.
    ///
    /// Refusals, nothing created: a parent that is not a library path, a name that is not one path segment or is a dot
    /// or temp name `InvalidArgument` · `item-path-invalid`; plus the refusals every create can answer
    /// ([`LibraryService::new_file`]).
    pub fn new_folder(
        &self,
        parent: Option<&str>,
        name: &str,
        root_generation: Option<u64>,
    ) -> Result<LibPath, LibraryRefusal> {
        let parent = parent_of(parent)?;
        let path = child(&parent, name, name)?;
        self.create(&parent, &path, None, false, root_generation)
    }

    /// Creates file `name` of `kind` in `folder` from its template and enters its item into the catalog. A markdown
    /// name takes `.md`, a settings or preset name `.yaml` (`.yml` is kept), each appended unless the name already ends
    /// with it; a hook's name is `hooks.json`, in a folder below a mount's top that holds no `SKILL.md` — the folder
    /// becomes a hook. Answers its path.
    ///
    /// Refusals, nothing created: no folder (the virtual root) `InvalidArgument` · `virtual-root-read-only`; a folder
    /// that is not a library path, a name that is not one path segment, a dot or temp name, a name ending in the other
    /// kinds' extension, a hook name other than `hooks.json`, or a hook in a mount's top or in a skill folder
    /// `InvalidArgument` · `item-path-invalid`; a folder in the built-in mount `Conflict` · `mount-read-only`; no first
    /// scan applied `Unavailable` · `library-unavailable`; the new path's mount cannot be read `Unavailable` ·
    /// `library-unavailable` `{mount, message}`; a stale root generation `Conflict` · `root-generation-stale`; the
    /// parent at or below a link `InvalidArgument` · `path-through-link` (a probe error, or a hook folder that cannot
    /// be listed, `Unavailable` · `library-read-failed`); the name taken `Conflict` · [`NAME_EXISTS`]; the parent
    /// missing or not a folder, or in no registered mount, `NotFound` · `not-found`; another create or write failure
    /// `Unavailable` · `library-write-failed` (a failed write can leave a partial file at the new name — the store
    /// never removes it by name).
    pub fn new_file(
        &self,
        folder: Option<&str>,
        name: &str,
        kind: NewFileKind,
        root_generation: Option<u64>,
    ) -> Result<LibPath, LibraryRefusal> {
        let folder = parent_of(folder)?;
        let file_name = with_extension(name, kind)?;
        let path = child(&folder, name, &file_name)?;
        let hook = kind == NewFileKind::Hook;
        self.create(&folder, &path, Some(kind.template()), hook, root_generation)
    }

    /// One create (module header): a file from `template`, or a folder when `None`; `hook` = a `hooks.json`
    /// ([`LibraryService::create_hook`]).
    fn create(
        &self,
        parent: &LibPath,
        path: &LibPath,
        template: Option<&str>,
        hook: bool,
        root_generation: Option<u64>,
    ) -> Result<LibPath, LibraryRefusal> {
        // ADR-0400 decision 20: nothing is created in the built-in mount.
        if in_builtin(path) {
            return Err(mount_read_only(path.as_str()));
        }
        if !admits_inside(path) {
            return Err(dot_or_temp(path));
        }
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: no create in a mount that cannot be read — its disk is not touched under the write lock.
        self.refuse_unusable_mount(path)?;
        if !hook {
            return self.create_now(parent, path, template, None, root_generation);
        }
        // ADR-0420: a `hooks.json` in a mount's top makes no hook.
        if parent.parent().is_none() {
            return Err(hook_refused(path, HOOK_AT_MOUNT_TOP));
        }
        self.create_hook(parent, path, template, root_generation)
    }

    /// The create of a `hooks.json`: the mounts and their root generation read together, a caller's generation that is
    /// not that one refused `Conflict` · `root-generation-stale` before anything is observed, the folder listed outside
    /// the lock ([`LibraryService::observe_hook_folder`]), and the listing's answer — a refusal included — used only
    /// if the generation did not move meanwhile; the create then runs at that generation. A move refuses
    /// `root-generation-stale` (`given` = the caller's generation, `null` when it gave none); with no generation from
    /// the caller the first move lists again once instead.
    // ADR-0377
    // ADR-0366 decision 1
    fn create_hook(
        &self,
        parent: &LibPath,
        path: &LibPath,
        template: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<LibPath, LibraryRefusal> {
        let mut retry = root_generation.is_none();
        loop {
            let (mounts, root) =
                self.with_read(|state| (state.mounts.clone(), self.numbers().root));
            if let Some(given) = root_generation.filter(|&given| given != root) {
                return Err(stale_root_generation(Some(given), root));
            }
            let names = self.observe_hook_folder(&mounts, parent, path);
            let now = self.numbers().root;
            let answer = match now == root {
                false => Err(stale_root_generation(root_generation, now)),
                true => names.and_then(|names| {
                    match self.create_now(parent, path, template, Some(&names), Some(root)) {
                        Err(LibraryRefusal::Refused { reason, .. })
                            if reason.code == ROOT_GENERATION_STALE =>
                        {
                            Err(stale_root_generation(root_generation, self.numbers().root))
                        }
                        answer => answer,
                    }
                }),
            };
            match answer {
                Err(LibraryRefusal::Refused { reason, .. })
                    if retry && reason.code == ROOT_GENERATION_STALE =>
                {
                    retry = false;
                }
                answer => return answer,
            }
        }
    }

    /// Lists the folder `parent` a `hooks.json` (`path`) is made in, in `mounts`, holding no library lock (ADR-0366
    /// decision 1), after the link admission every read passes ([`LibraryService::admit`]), and answers the names of
    /// the files directly in it. Refuses a folder holding a `SKILL.md` — it would stay a skill (ADR-0420) —
    /// `InvalidArgument` · `item-path-invalid`; a folder missing or not a folder `NotFound` · `not-found`; another
    /// listing failure `Unavailable` · `library-read-failed`.
    fn observe_hook_folder(
        &self,
        mounts: &Mounts,
        parent: &LibPath,
        path: &LibPath,
    ) -> Result<Vec<String>, LibraryRefusal> {
        let disk = self.admit(mounts, parent)?;
        let listed = self.store.list(&disk).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => not_found(parent.as_str()),
            _ => read_failed(parent, &e),
        })?;
        let names: Vec<String> = listed
            .into_iter()
            .filter(|(_, kind)| *kind == EntryKind::File)
            .filter_map(|(name, _)| name.into_string().ok())
            .collect();
        if names.iter().any(|name| skill_file_name(name)) {
            return Err(hook_refused(path, HOOK_IN_SKILL));
        }
        Ok(names)
    }

    /// The write-lock part of [`LibraryService::create`] at `root_generation`; `hook_names` = the files the hook
    /// folder's listing saw.
    fn create_now(
        &self,
        parent: &LibPath,
        path: &LibPath,
        template: Option<&str>,
        hook_names: Option<&[String]>,
        root_generation: Option<u64>,
    ) -> Result<LibPath, LibraryRefusal> {
        self.change_at(root_generation, |catalog, mounts, seq| {
            // ADR-0400 decision 6: judged again from the recorded state, before any disk IO.
            if let Err(refusal) = refuse_unusable_now(mounts, path) {
                return (Err(refusal), Vec::new());
            }
            let mut touched = Vec::new();
            let answer = self.create_in(
                parent,
                path,
                template,
                hook_names,
                catalog,
                mounts,
                seq,
                &mut touched,
            );
            (answer, touched)
        })?
    }

    /// The steps of [`LibraryService::create`] inside the change; `touched` gathers every key applied.
    #[allow(clippy::too_many_arguments)]
    fn create_in(
        &self,
        parent: &LibPath,
        path: &LibPath,
        template: Option<&str>,
        folder_names: Option<&[String]>,
        catalog: &mut Catalog,
        mounts: &Mounts,
        seq: &dyn Fn() -> u64,
        touched: &mut Vec<PathKey>,
    ) -> Result<LibPath, LibraryRefusal> {
        // `path` is `parent` plus one name, so it lies below its mount's top.
        let Some((mount, Some(rest))) = mounts.locate(path) else {
            return Err(not_found(parent.as_str()));
        };
        // A mount's top is not admitted (it is no library item); its folder may itself be a link (ADR-0400).
        if parent.as_str().contains('/') {
            self.admit(mounts, parent)?;
        }
        let disk = rest.to_path(&mount.folder);
        // ADR-0420: one stat for a `SKILL.md` file made after the listing — also one a failed Engram write left on disk
        //   with no catalog item; the folder would stay a skill. A folder or link of that name is no marker.
        if folder_names.is_some() {
            match self.store.stat(&disk.with_file_name(SKILL_FILE)) {
                Ok(EntryKind::File) => return Err(hook_refused(path, HOOK_IN_SKILL)),
                Ok(EntryKind::Folder | EntryKind::Link) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(read_failed(parent, &e)),
            }
        }
        if self.store.exists(&disk) {
            return Err(name_exists(path));
        }
        let made_seq = seq();
        let made = match template {
            None => self.store.create_dir(&disk),
            Some(text) => self.store.create_new(&disk, text.as_bytes()),
        };
        made.map_err(|e| create_refused(parent, path, &e))?;
        match template {
            None => {
                let absent_at = seq();
                let stale: Vec<PathKey> = catalog
                    .items()
                    .filter(|item| within(&item.path, Some(path)))
                    .map(|item| key(&item.path))
                    .collect();
                for at in stale {
                    if catalog.remove(&at, absent_at) {
                        touched.push(at);
                    }
                }
                catalog.insert_folder(path.clone());
                tracing::info!(path = path.as_str(), "library folder created");
            }
            Some(text) => {
                let tag = self.tag_after_write(path, &disk, text.len());
                let items = self.items_of(mount, &rest, text, tag, folder_names, made_seq);
                // ADR-0420: a `SKILL.md` made in a hook folder makes it a skill — the apply drops its `hooks.json`.
                touched.extend(catalog.apply_items(items, true));
                tracing::info!(path = path.as_str(), "library file created");
            }
        }
        Ok(path.clone())
    }

    /// The items the file `rest` in `mount` holding `text` makes, decided as a scan decides them (`ScanResult::build`)
    /// with no disk read; their `read_seq` is `made_seq`, drawn before the create. `folder_names` = the names of the
    /// files beside it, listed before the lock — what a `hooks.json` needs to make its folder a hook (ADR-0420).
    fn items_of(
        &self,
        mount: &Mount,
        rest: &MountPath,
        text: &str,
        tag: ContentTag,
        folder_names: Option<&[String]>,
        made_seq: u64,
    ) -> Vec<Item> {
        let mut listing = ScanListing {
            root: mount.folder.clone(),
            files: vec![ScanEntry {
                rel: rest.clone(),
                tag,
                seq: made_seq,
            }],
            ..ScanListing::default()
        };
        if let (Some(names), Some(folder)) = (folder_names, rest.parent()) {
            listing.folder_files.insert(folder, names.to_vec());
        }
        let read = |_: &Path| Ok(text.as_bytes().to_vec());
        ScanResult::build(
            listing,
            &mount.name,
            Some(rest),
            &HashMap::new(),
            &read,
            &*self.values.backends,
            SystemTime::now(),
        )
        .entries
        .into_iter()
        .filter_map(|entry| match entry {
            ScanItem::Fresh(item) => Some(item),
            ScanItem::Unchanged(..) => None,
        })
        .collect()
    }
}

/// Why a hook is refused in a mount's top: a `hooks.json` there makes no hook (ADR-0420).
const HOOK_AT_MOUNT_TOP: &str = "a hook folder is a folder below a mount's top";
/// Why a hook is refused beside a `SKILL.md`: the folder stays a skill (ADR-0420).
const HOOK_IN_SKILL: &str = "this folder is a skill (SKILL.md)";

/// `Unavailable` · `library-read-failed` for the hook folder `parent` that could not be read.
fn read_failed(parent: &LibPath, e: &io::Error) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Unavailable,
        LIBRARY_READ_FAILED,
        json!({ "path": parent.as_str(), "why": escape_controls(&e.to_string()) }),
    )
}

/// `item-path-invalid` for the `hooks.json` at `path`, with `why`.
fn hook_refused(path: &LibPath, why: &str) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::InvalidArgument,
        ITEM_PATH_INVALID,
        json!({ "path": path.as_str(), "why": why }),
    )
}

/// `name` with `kind`'s extension (compared by the OS rule, as the catalog decides kinds), or `item-path-invalid` for
/// a name ending in the other kinds' extension or a hook name other than `hooks.json`.
fn with_extension(name: &str, kind: NewFileKind) -> Result<String, LibraryRefusal> {
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    let is = |want: &str| extension.is_some_and(|ext| same_path(Path::new(ext), Path::new(want)));
    let (markdown, yaml) = (is("md"), is("yaml") || is("yml"));
    let refuse = |why: &str| {
        Err(LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            ITEM_PATH_INVALID,
            json!({
                "path": escape_controls(name),
                "why": why,
            }),
        ))
    };
    let wrong = || refuse("the name ends in another kind's extension");
    match kind {
        NewFileKind::Markdown if markdown => Ok(name.to_owned()),
        NewFileKind::Markdown if yaml => wrong(),
        NewFileKind::Markdown => Ok(format!("{name}.md")),
        NewFileKind::Settings | NewFileKind::Preset if yaml => Ok(name.to_owned()),
        NewFileKind::Settings | NewFileKind::Preset if markdown => wrong(),
        NewFileKind::Settings | NewFileKind::Preset => Ok(format!("{name}.yaml")),
        NewFileKind::Hook if hook_file_name(name) => Ok(name.to_owned()),
        NewFileKind::Hook => refuse("a hook file is named hooks.json"),
    }
}

/// The folder a create makes its entry in: `parent` as a library path; none (the virtual root) refuses
/// `virtual-root-read-only` (module header), a spelling that is no library path `item-path-invalid`.
fn parent_of(parent: Option<&str>) -> Result<LibPath, LibraryRefusal> {
    match parent {
        Some(parent) => lib_path(parent),
        None => Err(virtual_root_read_only(None)),
    }
}

/// The library path of `name` in `parent`, or `item-path-invalid` naming `given` (the name as asked) — `name` must be
/// one path segment.
fn child(parent: &LibPath, given: &str, name: &str) -> Result<LibPath, LibraryRefusal> {
    let invalid = |why: String| {
        LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            ITEM_PATH_INVALID,
            json!({ "path": escape_controls(given), "why": why }),
        )
    };
    if name.contains('/') {
        return Err(invalid("a name is one path segment".to_owned()));
    }
    LibPath::parse(&format!("{}/{name}", parent.as_str())).map_err(|why| invalid(why.to_string()))
}

fn name_exists(path: &LibPath) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Conflict,
        NAME_EXISTS,
        json!({ "path": path.as_str() }),
    )
}

/// A create that failed: the name taken meanwhile `name-exists`, the parent missing or not a folder `not-found`
/// (naming the parent), anything else `library-write-failed`.
fn create_refused(parent: &LibPath, path: &LibPath, e: &io::Error) -> LibraryRefusal {
    match e.kind() {
        io::ErrorKind::AlreadyExists => name_exists(path),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => not_found(parent.as_str()),
        _ => LibraryRefusal::new(
            RefusalClass::Unavailable,
            LIBRARY_WRITE_FAILED,
            json!({ "path": path.as_str(), "why": e.to_string() }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    use engram_dashboard_agent::launch::Reason;
    use engram_dashboard_agent::profile::{
        ProfileRegistry, ProfileStore, StoreError, StoredProfiles,
    };
    use engram_dashboard_base::sync::lock;
    use engram_dashboard_platform::fs::{link_dir, unlink_dir};
    use tempfile::TempDir;

    use super::*;
    use crate::backends::AgentBackends;
    use crate::catalog::{key, ItemKind};
    use crate::config::{LibraryConfig, MountPlace};
    use crate::folder::{BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP};
    use crate::gate::NOT_FOUND;
    use crate::mounts::MountPath;
    use crate::store::{ContentTag, FsStore, LibraryStore, ScanListing, TrashBundle};
    use crate::{LibraryValues, PATH_THROUGH_LINK, VIRTUAL_ROOT_READ_ONLY};

    /// [`FsStore`] that fails every write and folder create while a test sets `fail`, answers every existence check
    /// "absent" while it sets `blind`, fails every read while it sets `unreadable` and every folder listing while it
    /// sets `unlistable`, runs `after_list` once after the next listing, and logs each create and listing with whether
    /// the library write lock was held.
    #[derive(Default)]
    struct Disk {
        fail: Mutex<bool>,
        blind: Mutex<bool>,
        unreadable: Mutex<bool>,
        unlistable: Mutex<bool>,
        after_list: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        svc: OnceLock<Weak<LibraryService>>,
        creates: Mutex<Vec<(PathBuf, bool)>>,
        lists: Mutex<Vec<(PathBuf, bool)>>,
    }

    impl Disk {
        fn failing(&self) -> io::Result<()> {
            match *lock(&self.fail) {
                true => Err(io::Error::other("injected failure")),
                false => Ok(()),
            }
        }

        /// Logs a create of `path` with whether the write lock is held.
        fn note(&self, path: &Path) {
            lock(&self.creates).push((path.to_path_buf(), self.held()));
        }

        /// Whether the library write lock is held; a read lock lets `try_read` through, so only the write lock counts.
        fn held(&self) -> bool {
            self.svc.get().and_then(Weak::upgrade).is_some_and(|svc| {
                let lib = svc.gate.lib();
                let held = lib.try_write().is_err() && lib.try_read().is_err();
                held
            })
        }
    }

    impl LibraryStore for Disk {
        fn scan(
            &self,
            root: &Path,
            under: Option<&MountPath>,
            seq: &dyn Fn() -> u64,
        ) -> io::Result<ScanListing> {
            FsStore.scan(root, under, seq)
        }
        fn first_link(&self, root: &Path, rel: &MountPath) -> io::Result<Option<MountPath>> {
            FsStore.first_link(root, rel)
        }
        fn read(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
            if *lock(&self.unreadable) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            FsStore.read(path, cap)
        }
        fn tag(&self, path: &Path) -> io::Result<ContentTag> {
            FsStore.tag(path)
        }
        fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            self.failing()?;
            FsStore.write_atomic(path, bytes)
        }
        fn create_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            self.note(path);
            self.failing()?;
            FsStore.create_new(path, bytes)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            self.note(path);
            self.failing()?;
            FsStore.create_dir(path)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.rename(from, to)
        }
        fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.copy(from, to)
        }
        fn trash(&self, root: &Path, path: &Path, bundle: &TrashBundle) -> io::Result<PathBuf> {
            FsStore.trash(root, path, bundle)
        }
        fn exists(&self, path: &Path) -> bool {
            !*lock(&self.blind) && FsStore.exists(path)
        }
        fn stat(&self, path: &Path) -> io::Result<crate::store::EntryKind> {
            FsStore.stat(path)
        }
        fn list(
            &self,
            path: &Path,
        ) -> io::Result<Vec<(std::ffi::OsString, crate::store::EntryKind)>> {
            lock(&self.lists).push((path.to_path_buf(), self.held()));
            let listed = match *lock(&self.unlistable) {
                true => Err(io::Error::other("injected listing failure")),
                false => FsStore.list(path),
            };
            let after = lock(&self.after_list).take();
            if let Some(after) = after {
                after();
            }
            listed
        }
        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_dir(path)
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_file(path)
        }
        fn remove_tree(&self, root: &Path, path: &Path) -> io::Result<()> {
            FsStore.remove_tree(root, path)
        }
    }

    struct NoAgents;

    impl ProfileStore for NoAgents {
        fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            Vec::new().into()
        }
    }

    /// A temp folder holding the library root `lib\` (published when `root`).
    struct World {
        _temp: TempDir,
        base: PathBuf,
        disk: Arc<Disk>,
        svc: Arc<LibraryService>,
    }

    impl World {
        fn new() -> World {
            World::make(true)
        }

        fn make(root: bool) -> World {
            let temp = tempfile::tempdir().unwrap();
            let base = dunce::canonicalize(temp.path()).unwrap();
            fs::create_dir_all(base.join("lib")).unwrap();
            let state = base.join("state");
            fs::create_dir_all(&state).unwrap();
            let config = match root {
                true => LibraryConfig::usable(&state, MountPlace::Explicit(base.join("lib"))),
                false => LibraryConfig::missing(&state),
            };
            let values = LibraryValues {
                registry: Arc::new(ProfileRegistry::new(Arc::new(NoAgents))),
                backends: Arc::new(AgentBackends),
                config,
                default_root: base.join("default-library"),
                daemon_id: "test-daemon".to_owned(),
                root_generation_base: 7,
                builtin_dir: None,
                shipped_dir: None,
                launch_root: base.join("launch"),
                home: None,
                env: Arc::new(|_| None),
            };
            let io = BoundedIo::new(
                IO_LIMIT,
                LaunchWaits::LAUNCH,
                LIST_CAP,
                Arc::new(StdFolderOps),
                Arc::new(ThreadSpawn),
            );
            let disk = Arc::new(Disk::default());
            let svc = Arc::new(LibraryService::new(
                values,
                Arc::clone(&disk) as Arc<dyn LibraryStore>,
                io,
            ));
            let _ = disk.svc.set(Arc::downgrade(&svc));
            World {
                _temp: temp,
                base,
                disk,
                svc,
            }
        }

        fn lib(&self, rel: &str) -> PathBuf {
            MountPath::parse(rel)
                .unwrap()
                .to_path(&self.base.join("lib"))
        }

        fn put(&self, rel: &str, text: &str) {
            let path = self.lib(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn file(
            &self,
            folder: Option<&str>,
            name: &str,
            kind: NewFileKind,
        ) -> Result<LibPath, LibraryRefusal> {
            self.svc.new_file(folder, name, kind, None)
        }

        fn kind_of(&self, rel: &str) -> Option<ItemKind> {
            self.svc.with_read(|state| {
                state
                    .catalog
                    .get(&key(&LibPath::parse(&format!("library/{rel}")).unwrap()))
                    .map(|item| item.kind.clone())
            })
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            let link = self.base.join("lib").join("team");
            if fs::symlink_metadata(&link).is_ok_and(|meta| meta.file_type().is_symlink()) {
                if let Err(e) = unlink_dir(&link) {
                    eprintln!("could not remove the test link {}: {e}", link.display());
                }
            }
        }
    }

    fn refused<T: std::fmt::Debug>(answer: Result<T, LibraryRefusal>) -> (RefusalClass, Reason) {
        match answer {
            Err(LibraryRefusal::Refused { class, reason }) => (class, reason),
            other => panic!("expected a refusal: {other:?}"),
        }
    }

    fn code<T: std::fmt::Debug>(answer: Result<T, LibraryRefusal>) -> (RefusalClass, String) {
        let (class, reason) = refused(answer);
        (class, reason.code)
    }

    #[test]
    fn each_template_parses_and_its_item_enters_the_catalog_in_the_same_change() {
        let w = World::new();
        w.put("rules/keep.md", "k");
        w.svc.first_scan_join().unwrap();
        let swap_ins = w.svc.numbers().swap_ins;
        let cases = [
            (
                "notes",
                NewFileKind::Markdown,
                "rules/notes.md",
                ItemKind::Instruction,
            ),
            (
                "team",
                NewFileKind::Settings,
                "rules/team.yaml",
                ItemKind::Settings,
            ),
            (
                "base",
                NewFileKind::Preset,
                "rules/base.yaml",
                ItemKind::Preset,
            ),
        ];
        for (name, kind, path, item) in cases {
            let made = w.file(Some("library/rules"), name, kind).unwrap();
            assert_eq!(made.as_str(), format!("library/{path}"));
            assert_eq!(fs::read_to_string(w.lib(path)).unwrap(), kind.template());
            assert_eq!(
                w.kind_of(path),
                Some(item),
                "{path} reads as its kind, not broken"
            );
        }
        assert_eq!(
            w.svc.numbers().swap_ins,
            swap_ins,
            "entered by the change, not by a scan"
        );
    }

    #[test]
    fn the_kinds_extension_is_appended_unless_present_and_the_other_kinds_is_refused() {
        let w = World::new();
        let made = |name: &str, kind| {
            w.file(Some("library"), name, kind)
                .map(|path| path.as_str().to_owned())
        };
        assert_eq!(made("a.md", NewFileKind::Markdown).unwrap(), "library/a.md");
        assert_eq!(
            made("b.yml", NewFileKind::Settings).unwrap(),
            "library/b.yml"
        );
        assert_eq!(
            made("c.yaml", NewFileKind::Preset).unwrap(),
            "library/c.yaml"
        );
        assert_eq!(made("d", NewFileKind::Preset).unwrap(), "library/d.yaml");
        for (name, kind) in [
            ("e.yaml", NewFileKind::Markdown),
            ("f.yml", NewFileKind::Markdown),
            ("g.md", NewFileKind::Settings),
            ("h.md", NewFileKind::Preset),
            ("i/j", NewFileKind::Markdown),
            (".hidden", NewFileKind::Markdown),
            ("", NewFileKind::Markdown),
        ] {
            assert_eq!(
                code(w.file(Some("library"), name, kind)),
                (RefusalClass::InvalidArgument, ITEM_PATH_INVALID.to_owned()),
                "{name:?}"
            );
        }
        assert!(!w.lib("e.yaml").exists() && !w.lib("g.md").exists());
    }

    /// ADR-0420: a new `hooks.json` holds the smallest shape the hook read accepts and makes its folder a hook in the
    /// same change; the folder was listed outside the write lock (ADR-0366 decision 1).
    #[test]
    fn a_new_hooks_json_makes_its_folder_a_hook_in_the_same_change() {
        let w = World::new();
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let swap_ins = w.svc.numbers().swap_ins;
        lock(&w.disk.lists).clear();

        let made = w
            .file(
                Some("library/hooks/notify"),
                "hooks.json",
                NewFileKind::Hook,
            )
            .unwrap();
        assert_eq!(made.as_str(), "library/hooks/notify/hooks.json");
        assert_eq!(
            fs::read_to_string(w.lib("hooks/notify/hooks.json")).unwrap(),
            "{\"hooks\": {}}\n"
        );
        assert_eq!(w.kind_of("hooks/notify"), Some(ItemKind::Hook));
        assert_eq!(
            w.kind_of("hooks/notify/hooks.json"),
            Some(ItemKind::HookFile)
        );
        assert_eq!(
            w.svc.numbers().swap_ins,
            swap_ins,
            "entered by the change, not by a scan"
        );
        assert_eq!(
            *lock(&w.disk.lists),
            [(w.lib("hooks/notify"), false)],
            "one listing, outside the write lock"
        );
    }

    /// ADR-0420: a hook is refused, nothing written, where it would make none — in a mount's top, beside a `SKILL.md`
    /// — and under any name but `hooks.json`, each `item-path-invalid` with its why.
    #[test]
    fn a_hook_is_refused_where_it_would_make_no_hook_and_under_another_name() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "skill");
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let refused_why = |folder: &str, name: &str| {
            let (class, reason) = refused(w.file(Some(folder), name, NewFileKind::Hook));
            assert_eq!(
                (class, reason.code.as_str()),
                (RefusalClass::InvalidArgument, ITEM_PATH_INVALID),
                "{folder} {name}"
            );
            reason.args["why"].as_str().unwrap_or_default().to_owned()
        };
        assert_eq!(refused_why("library", "hooks.json"), HOOK_AT_MOUNT_TOP);
        assert!(!w.lib("hooks.json").exists());
        assert_eq!(
            refused_why("library/skills/review", "hooks.json"),
            HOOK_IN_SKILL
        );
        assert!(!w.lib("skills/review/hooks.json").exists());
        assert_eq!(w.kind_of("skills/review"), Some(ItemKind::Skill));
        for name in ["hooks", "notify.json", "hooks.yaml", "a/hooks.json"] {
            refused_why("library/hooks/notify", name);
        }
        assert_eq!(
            refused_why("library/hooks/notify", "notify.json"),
            "a hook file is named hooks.json"
        );
        assert!(lock(&w.disk.creates).is_empty(), "nothing was written");
    }

    /// ADR-0366 decision 1: a hook folder that cannot be listed refuses before any write — a listing failure
    /// `Unavailable` · `library-read-failed`, a missing folder `NotFound` · `not-found`.
    #[test]
    fn a_hook_folder_that_cannot_be_listed_refuses_before_writing() {
        let w = World::new();
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        *lock(&w.disk.unlistable) = true;
        assert_eq!(
            code(w.file(
                Some("library/hooks/notify"),
                "hooks.json",
                NewFileKind::Hook
            )),
            (RefusalClass::Unavailable, LIBRARY_READ_FAILED.to_owned())
        );
        *lock(&w.disk.unlistable) = false;
        assert_eq!(
            code(w.file(Some("library/hooks/gone"), "hooks.json", NewFileKind::Hook)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert!(lock(&w.disk.creates).is_empty(), "nothing was written");
        assert!(!w.lib("hooks/notify/hooks.json").exists());
    }

    /// A `SKILL.md` made in the folder through Engram between the listing and the write lock refuses the hook under
    /// the lock, nothing written (ADR-0420).
    #[test]
    fn a_skill_made_after_the_listing_refuses_the_hook_under_the_lock() {
        let w = World::new();
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let svc = Arc::clone(&w.svc);
        *lock(&w.disk.after_list) = Some(Box::new(move || {
            svc.new_file(
                Some("library/hooks/notify"),
                "SKILL.md",
                NewFileKind::Markdown,
                None,
            )
            .unwrap();
        }));
        let (class, reason) = refused(w.file(
            Some("library/hooks/notify"),
            "hooks.json",
            NewFileKind::Hook,
        ));
        assert_eq!(
            (class, reason.code.as_str(), reason.args["why"].as_str()),
            (
                RefusalClass::InvalidArgument,
                ITEM_PATH_INVALID,
                Some(HOOK_IN_SKILL)
            )
        );
        assert!(!w.lib("hooks/notify/hooks.json").exists());
        assert_eq!(w.kind_of("hooks/notify"), Some(ItemKind::Skill));
    }

    /// A child folder named `SKILL.md` is no skill marker: the hook is made (ADR-0420).
    #[test]
    fn a_child_folder_named_skill_md_does_not_stop_a_hook() {
        let w = World::new();
        w.put("hooks/notify/SKILL.md/note.md", "n");
        w.svc.first_scan_join().unwrap();
        w.file(
            Some("library/hooks/notify"),
            "hooks.json",
            NewFileKind::Hook,
        )
        .unwrap();
        assert!(w.lib("hooks/notify/hooks.json").is_file());
        assert_eq!(w.kind_of("hooks/notify"), Some(ItemKind::Hook));
    }

    /// A `SKILL.md` left on disk with no catalog item — what a failed Engram write leaves — after the listing is found
    /// by the stat under the lock and refuses the hook, nothing written (ADR-0420).
    #[test]
    fn a_skill_file_left_after_the_listing_refuses_the_hook_under_the_lock() {
        let w = World::new();
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let marker = w.lib("hooks/notify/SKILL.md");
        *lock(&w.disk.after_list) = Some(Box::new(move || fs::write(marker, "skill").unwrap()));
        let (class, reason) = refused(w.file(
            Some("library/hooks/notify"),
            "hooks.json",
            NewFileKind::Hook,
        ));
        assert_eq!(
            (class, reason.code.as_str(), reason.args["why"].as_str()),
            (
                RefusalClass::InvalidArgument,
                ITEM_PATH_INVALID,
                Some(HOOK_IN_SKILL)
            )
        );
        assert!(!w.lib("hooks/notify/hooks.json").exists());
        assert_eq!(w.kind_of("hooks/notify"), None, "no hook entered");
    }

    /// The listing is bound to the mount generation it was made at (ADR-0377): with no generation from the caller one
    /// mount change lists again and a second refuses `root-generation-stale` with `given` null; a caller's generation
    /// is never retried.
    #[test]
    fn a_mount_change_after_the_listing_retries_once_then_refuses_stale() {
        let w = World::new();
        w.put("hooks/a/readme.md", "r");
        w.put("hooks/b/readme.md", "r");
        w.put("hooks/c/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let add = |name: &'static str, then: Option<Box<dyn FnOnce() + Send>>| {
            let (svc, disk, folder) = (Arc::clone(&w.svc), Arc::clone(&w.disk), w.base.join(name));
            Box::new(move || {
                svc.add_mount(name, &folder, true).unwrap();
                *lock(&disk.after_list) = then;
            }) as Box<dyn FnOnce() + Send>
        };

        lock(&w.disk.lists).clear();
        *lock(&w.disk.after_list) = Some(add("one", None));
        w.file(Some("library/hooks/a"), "hooks.json", NewFileKind::Hook)
            .unwrap();
        assert_eq!(w.kind_of("hooks/a"), Some(ItemKind::Hook));
        assert_eq!(lock(&w.disk.lists).len(), 2, "listed again once");

        lock(&w.disk.lists).clear();
        *lock(&w.disk.after_list) = Some(add("two", Some(add("three", None))));
        let (class, reason) =
            refused(w.file(Some("library/hooks/b"), "hooks.json", NewFileKind::Hook));
        assert_eq!(
            (class, reason.code.as_str(), &reason.args["given"]),
            (
                RefusalClass::Conflict,
                ROOT_GENERATION_STALE,
                &serde_json::Value::Null
            )
        );
        assert_eq!(lock(&w.disk.lists).len(), 2, "no third listing");
        assert!(!w.lib("hooks/b/hooks.json").exists());

        let generation = w.svc.status().root_generation;
        *lock(&w.disk.after_list) = Some(add("four", None));
        let (class, reason) = refused(w.svc.new_file(
            Some("library/hooks/c"),
            "hooks.json",
            NewFileKind::Hook,
            Some(generation),
        ));
        assert_eq!(
            (class, reason.code.as_str(), reason.args["given"].as_u64()),
            (
                RefusalClass::Conflict,
                ROOT_GENERATION_STALE,
                Some(generation)
            )
        );
        assert!(!w.lib("hooks/c/hooks.json").exists());
    }

    /// A caller's stale generation refuses `root-generation-stale` before the folder is listed — never `not-found` for a
    /// path the mount change made absent — and a failed listing under a moved generation is not answered as it stands:
    /// it is listed again (no caller generation) or refused stale (ADR-0377).
    #[test]
    fn a_stale_generation_refuses_before_listing_and_a_failed_listing_under_a_move_is_not_answered()
    {
        let w = World::new();
        w.put("hooks/notify/readme.md", "r");
        w.svc.first_scan_join().unwrap();
        let generation = w.svc.status().root_generation;
        w.svc.add_mount("team", &w.base.join("team"), true).unwrap();
        lock(&w.disk.lists).clear();
        assert_eq!(
            code(w.svc.new_file(
                Some("library/hooks/gone"),
                "hooks.json",
                NewFileKind::Hook,
                Some(generation),
            )),
            (RefusalClass::Conflict, ROOT_GENERATION_STALE.to_owned())
        );
        assert!(lock(&w.disk.lists).is_empty(), "refused before any listing");

        let add = |name: &'static str| {
            let (svc, folder) = (Arc::clone(&w.svc), w.base.join(name));
            Box::new(move || {
                svc.add_mount(name, &folder, true).unwrap();
            }) as Box<dyn FnOnce() + Send>
        };
        *lock(&w.disk.unlistable) = true;
        *lock(&w.disk.after_list) = Some(add("other"));
        assert_eq!(
            code(w.file(
                Some("library/hooks/notify"),
                "hooks.json",
                NewFileKind::Hook
            )),
            (RefusalClass::Unavailable, LIBRARY_READ_FAILED.to_owned())
        );
        assert_eq!(
            lock(&w.disk.lists).len(),
            2,
            "the failure under the move was listed again"
        );

        let generation = w.svc.status().root_generation;
        *lock(&w.disk.after_list) = Some(add("third"));
        assert_eq!(
            code(w.svc.new_file(
                Some("library/hooks/notify"),
                "hooks.json",
                NewFileKind::Hook,
                Some(generation),
            )),
            (RefusalClass::Conflict, ROOT_GENERATION_STALE.to_owned())
        );
        assert!(lock(&w.disk.creates).is_empty(), "nothing was written");
    }

    #[test]
    fn a_new_folder_enters_the_catalog_and_the_folder_tree() {
        let w = World::new();
        w.put("rules/a.md", "a");

        let made = w
            .svc
            .new_folder(Some("library/rules"), "team", None)
            .unwrap();

        assert_eq!(made.as_str(), "library/rules/team");
        assert!(w.lib("rules/team").is_dir());
        let folders: Vec<String> = w
            .svc
            .folders()
            .unwrap()
            .folders
            .into_iter()
            .map(|node| node.path)
            .collect();
        assert!(
            folders.contains(&"library/rules/team".to_owned()),
            "{folders:?}"
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library"), "a/b", None)),
            (RefusalClass::InvalidArgument, ITEM_PATH_INVALID.to_owned())
        );
    }

    #[test]
    fn an_existing_name_is_refused_and_never_replaced() {
        let w = World::new();
        w.put("rules/a.md", "mine");
        w.put("P.yaml", "kind: preset\nversion: 1\n");

        assert_eq!(
            code(w.file(Some("library/rules"), "a", NewFileKind::Markdown)),
            (RefusalClass::Conflict, NAME_EXISTS.to_owned())
        );
        assert_eq!(
            code(w.file(Some("library"), "P", NewFileKind::Preset)),
            (RefusalClass::Conflict, NAME_EXISTS.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library"), "rules", None)),
            (RefusalClass::Conflict, NAME_EXISTS.to_owned())
        );
        assert_eq!(fs::read_to_string(w.lib("rules/a.md")).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(w.lib("P.yaml")).unwrap(),
            "kind: preset\nversion: 1\n"
        );
    }

    #[test]
    fn a_missing_parent_is_refused_not_found_and_never_created() {
        let w = World::new();
        assert_eq!(
            code(w.file(Some("library/nope"), "a", NewFileKind::Markdown)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library/nope/deeper"), "team", None)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert!(!w.lib("nope").exists());
    }

    #[test]
    fn link_admission_on_the_parent_refuses_before_anything_is_created() {
        let w = World::new();
        let outside = w.base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        link_dir(&outside, &w.lib("team")).unwrap();

        assert_eq!(
            code(w.file(Some("library/team"), "a", NewFileKind::Markdown)),
            (RefusalClass::InvalidArgument, PATH_THROUGH_LINK.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library/team"), "sub", None)),
            (RefusalClass::InvalidArgument, PATH_THROUGH_LINK.to_owned())
        );
        assert_eq!(
            fs::read_dir(&outside).unwrap().count(),
            0,
            "nothing created through the link"
        );
    }

    #[test]
    fn a_failed_create_answers_library_write_failed_and_enters_nothing() {
        let w = World::new();
        *lock(&w.disk.fail) = true;

        assert_eq!(
            code(w.file(Some("library"), "a", NewFileKind::Markdown)),
            (RefusalClass::Unavailable, LIBRARY_WRITE_FAILED.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library"), "team", None)),
            (RefusalClass::Unavailable, LIBRARY_WRITE_FAILED.to_owned())
        );
        assert_eq!(w.kind_of("a.md"), None);
    }

    // ADR-0400 decision 4: with no mount registered the folder names no mount — absent.
    #[test]
    fn with_no_mount_a_create_answers_not_found() {
        let w = World::make(false);
        assert_eq!(
            code(w.file(Some("library"), "a", NewFileKind::Markdown)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library"), "team", None)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert!(!w.lib("a.md").exists() && !w.lib("team").exists());
    }

    // ADR-0400 decision 5: nothing is created at the virtual root; a mount's top is a parent like any folder.
    #[test]
    fn a_create_with_no_parent_is_refused_at_the_virtual_root_and_a_mounts_top_is_a_parent() {
        let w = World::new();
        assert_eq!(
            code(w.svc.new_folder(None, "team", None)),
            (
                RefusalClass::InvalidArgument,
                VIRTUAL_ROOT_READ_ONLY.to_owned()
            )
        );
        assert_eq!(
            code(w.file(None, "a", NewFileKind::Markdown)),
            (
                RefusalClass::InvalidArgument,
                VIRTUAL_ROOT_READ_ONLY.to_owned()
            )
        );
        assert!(!w.lib("team").exists() && !w.lib("a.md").exists());
        assert_eq!(
            w.svc
                .new_folder(Some("library"), "team", None)
                .unwrap()
                .as_str(),
            "library/team"
        );
        assert!(w.lib("team").is_dir());
    }

    // ── FIX round 1 ─────────────────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn a_taken_name_the_existence_check_misses_is_refused_by_the_create_itself() {
        let w = World::new();
        w.put("rules/a.md", "mine");
        w.put("rules/team/keep.md", "k");
        *lock(&w.disk.blind) = true;

        assert_eq!(
            code(w.file(Some("library/rules"), "a", NewFileKind::Markdown)),
            (RefusalClass::Conflict, NAME_EXISTS.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library/rules"), "team", None)),
            (RefusalClass::Conflict, NAME_EXISTS.to_owned())
        );
        assert_eq!(fs::read_to_string(w.lib("rules/a.md")).unwrap(), "mine");
        assert!(w.lib("rules/team/keep.md").exists());
    }

    #[test]
    fn a_new_file_enters_the_catalog_from_the_bytes_written_with_no_read_back() {
        let w = World::new();
        w.svc.first_scan_join().unwrap();
        *lock(&w.disk.unreadable) = true;

        w.file(Some("library"), "base", NewFileKind::Preset)
            .unwrap();
        w.file(Some("library"), "notes", NewFileKind::Markdown)
            .unwrap();

        assert_eq!(w.kind_of("base.yaml"), Some(ItemKind::Preset));
        assert_eq!(w.kind_of("notes.md"), Some(ItemKind::Instruction));
    }

    #[test]
    fn a_new_folder_replaces_what_the_catalog_still_held_at_its_path() {
        let w = World::new();
        w.put("skills/x/SKILL.md", "---\nname: x\ndescription: d\n---\n");
        w.put("skills/x/sub/a.md", "a");
        w.svc.first_scan_join().unwrap();
        assert_eq!(w.kind_of("skills/x"), Some(ItemKind::Skill));
        // Deleted outside Engram; the catalog has not seen it.
        fs::remove_dir_all(w.lib("skills/x")).unwrap();

        w.svc.new_folder(Some("library/skills"), "x", None).unwrap();

        assert_eq!(w.kind_of("skills/x"), None);
        assert_eq!(w.kind_of("skills/x/SKILL.md"), None);
        assert_eq!(w.kind_of("skills/x/sub/a.md"), None);
        let tree = w.svc.folders().unwrap().folders;
        let node = tree
            .iter()
            .find(|node| node.path == "library/skills/x")
            .expect("the new folder is in the tree");
        assert!(!node.skill, "a plain folder, not the old skill");
        assert!(
            !tree.iter().any(|node| node.path == "library/skills/x/sub"),
            "a stale subfolder goes too: {tree:?}"
        );
    }

    #[test]
    fn a_parent_that_is_a_file_answers_not_found() {
        let w = World::new();
        w.put("a.md", "a");

        assert_eq!(
            code(w.file(Some("library/a.md"), "x", NewFileKind::Markdown)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert_eq!(
            code(w.svc.new_folder(Some("library/a.md"), "sub", None)),
            (RefusalClass::NotFound, NOT_FOUND.to_owned())
        );
        assert_eq!(fs::read_to_string(w.lib("a.md")).unwrap(), "a");
    }

    #[test]
    fn the_create_runs_under_the_library_write_lock() {
        let w = World::new();
        w.svc.first_scan_join().unwrap();

        w.file(Some("library"), "notes", NewFileKind::Markdown)
            .unwrap();
        w.svc.new_folder(Some("library"), "team", None).unwrap();

        let creates = lock(&w.disk.creates).clone();
        assert_eq!(
            creates,
            [(w.lib("notes.md"), true), (w.lib("team"), true)],
            "each create inside the change"
        );
    }
}
