use std::fs;
use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use engram_dashboard_agent::profile::{
    AgentLaunch, AgentProfile, AttachedPreset, NewAgentPreset, ProfileRegistry, ProfileStore,
    StoreError, StoredProfiles,
};
use engram_dashboard_agent::profile_edit::{
    Attachments, PresetPathRename, ProfileEditError, ProfileEditPort, Rewritten, WorkspaceLock,
};
use engram_dashboard_base::file::is_temp_name;
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{link_dir, unlink_dir};
use engram_dashboard_platform::fs::{path_key, same_path};
use tempfile::TempDir;

use super::copies::AFTER_JUDGEMENT;
use super::trashing::WANTED_BUNDLE;
use super::*;
use crate::backends::fake::Registry;
use crate::catalog::{ItemContent, ItemKind};
use crate::config::{LibraryConfig, MountPlace, MountSetting};
use crate::create::NAME_EXISTS;
use crate::edit::{AddEntries, NewItem, LIBRARY_WRITE_FAILED};
use crate::folder::{
    BoundedIo, FolderListing, FolderOps, FolderStatus, LaunchWaits, SettledSpawn, Spawn,
    StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP,
};
use crate::format::hooks::HOOK_SHAPE_INVALID;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::MountName;
use crate::store::{
    ContentTag, CopyFailure, EntryKind, FsStore, LibraryStore, ScanListing, TreeCopy,
};
use crate::store::{AFTER_REMOVABLE, DENY_FIRST_REMOVAL, REMOVABLE_ANSWERS};
use crate::trash::{
    read_record, BundleId, BundleOutcome, Emptied, EmptyAnswer, ListedBundle, RecordRead,
    RootState, RowKind, RowSource, TrashListing, RECORD_NAME, TRASH_NOT_RESERVED, TRASH_UNUSABLE,
};
use crate::{
    LibraryService, LibraryValues, RefusalClass, LIBRARY_UNAVAILABLE, PATH_THROUGH_LINK,
    ROOT_GENERATION_STALE, VIRTUAL_ROOT_READ_ONLY,
};

/// A stat that parks: it tells the sender, then waits for the receiver.
type Door = (PathBuf, Sender<()>, Receiver<()>);

/// What runs right after a rename from this path (or a stat of it).
type AfterRename = (PathBuf, Box<dyn FnOnce() + Send>);

/// [`FsStore`] with seams: the record publication fails (a no-replace rename onto the record name) while
/// `fail_record` is set, a write of a `fail_write` path fails, a rename from a `fail_renames` path fails after its
/// passes, `after_rename` runs once right after a rename from its path, `after_stat` once right after a stat of
/// its path, a `remove_dir` (or `remove_empty`) of a `fail_remove` path fails, the next stat of the door's path
/// parks, every stat of `fail_stat`'s path fails, and `identity_of` `(at, as)` answers the identity of `as` for
/// `at`; a rename into or out of the `volume` folder answers `CrossesDevices`, a rename from a base temp name fails as `fail_temp_rename` says after its passes,
/// a rename of a base temp name out of the `cross_from` folder (a volume probe) answers `CrossesDevices`,
/// `after_copy` runs once right after a tree copy, a tree copy answers a part-way failure while `fail_copy` is set and
/// links while `links_copy` is, a `remove_dir` of a folder it made fails while `fail_remove_made` is set,
/// hashing `fail_hash`'s path fails, `before_hash` runs once right before hashing its path, the next removal of the
/// `remove_door`'s path parks; `identities` counts the
/// identity probes, `lists` logs the folders listed, `made` the folders made, `copies` counts the tree copies,
/// `hashes` logs the files hashed.
#[derive(Default)]
struct Disk {
    fail_record: AtomicBool,
    /// A write of one of these paths fails.
    fail_write: Mutex<Vec<PathBuf>>,
    /// A rename from `.0` fails once `.1` renames from it have passed.
    fail_renames: Mutex<Vec<(PathBuf, u32)>>,
    /// Runs once right after a rename from `.0` went through.
    after_rename: Mutex<Option<AfterRename>>,
    /// Runs once right after a stat of `.0`, before its answer is returned.
    after_stat: Mutex<Option<AfterRename>>,
    /// A `remove_dir` of one of these paths fails.
    fail_remove: Mutex<Vec<PathBuf>>,
    stat_door: Mutex<Option<Door>>,
    fail_stat: Mutex<Option<PathBuf>>,
    identity_of: Mutex<Option<(PathBuf, PathBuf)>>,
    identities: std::sync::atomic::AtomicUsize,
    lists: Mutex<Vec<PathBuf>>,
    /// Another volume: a rename from inside it to outside, or the reverse, answers `CrossesDevices`.
    volume: Mutex<Option<PathBuf>>,
    /// A rename from a base temp name fails once with this kind after `.0` such renames passed (a rename the
    ///   `volume` refuses first is not counted).
    fail_temp_rename: Mutex<Option<(u32, io::ErrorKind)>>,
    /// A rename of a base temp name out of this folder answers `CrossesDevices`.
    cross_from: Mutex<Option<PathBuf>>,
    made: Mutex<Vec<PathBuf>>,
    after_copy: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    fail_copy: AtomicBool,
    copies: std::sync::atomic::AtomicUsize,
    hashes: Mutex<Vec<PathBuf>>,
    fail_hash: Mutex<Option<PathBuf>>,
    /// Runs once right before the file `.0` is hashed.
    before_hash: Mutex<Option<AfterRename>>,
    /// A tree copy answers links (its top) with nothing made.
    links_copy: AtomicBool,
    /// A `remove_dir` of a folder this store made (`made`) fails.
    fail_remove_made: AtomicBool,
    /// The next removal (`remove_tree`) of this path parks.
    remove_door: Mutex<Option<Door>>,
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
        FsStore.read(path, cap)
    }
    fn tag(&self, path: &Path) -> io::Result<ContentTag> {
        FsStore.tag(path)
    }
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        if lock(&self.fail_write).iter().any(|failing| failing == path) {
            return Err(io::Error::other("injected write failure"));
        }
        FsStore.write_atomic(path, bytes)
    }
    fn create_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        FsStore.create_new(path, bytes)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
        lock(&self.made).push(path.to_path_buf());
        FsStore.create_dir(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if let Some(volume) = lock(&self.volume).as_ref() {
            if from.starts_with(volume) != to.starts_with(volume) {
                return Err(io::Error::from(io::ErrorKind::CrossesDevices));
            }
        }
        let temp = from
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_temp_name);
        if temp && from.parent() == lock(&self.cross_from).as_deref() {
            return Err(io::Error::from(io::ErrorKind::CrossesDevices));
        }
        let mut failing = lock(&self.fail_temp_rename);
        if let Some((passes, kind)) = failing.as_mut().filter(|_| temp) {
            match passes {
                0 => {
                    let kind = *kind;
                    *failing = None;
                    return Err(io::Error::new(kind, "injected temp rename failure"));
                }
                passes => *passes -= 1,
            }
        }
        drop(failing);
        if let Some((_, passes)) = lock(&self.fail_renames)
            .iter_mut()
            .find(|(failing, _)| failing == from)
        {
            match passes {
                0 => return Err(io::Error::other("injected rename failure")),
                passes => *passes -= 1,
            }
        }
        if self.fail_record.load(Ordering::SeqCst)
            && to.file_name().is_some_and(|name| name == RECORD_NAME)
        {
            return Err(io::Error::other("injected record publication failure"));
        }
        FsStore.rename(from, to)?;
        let after = {
            let mut after = lock(&self.after_rename);
            match after.as_ref() {
                Some((at, _)) if at == from => after.take(),
                _ => None,
            }
        };
        if let Some((_, hook)) = after {
            hook();
        }
        Ok(())
    }
    fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        FsStore.copy(from, to)
    }
    fn exists(&self, path: &Path) -> bool {
        FsStore.exists(path)
    }
    fn stat(&self, path: &Path) -> io::Result<EntryKind> {
        let door = {
            let mut door = lock(&self.stat_door);
            match door.as_ref() {
                Some((at, _, _)) if at == path => door.take(),
                _ => None,
            }
        };
        if let Some((_, entered, release)) = door {
            entered.send(()).unwrap();
            let _ = release.recv_timeout(Duration::from_secs(20));
        }
        if lock(&self.fail_stat).as_deref() == Some(path) {
            return Err(io::Error::other("injected stat failure"));
        }
        let stat = FsStore.stat(path);
        let after = {
            let mut after = lock(&self.after_stat);
            match after.as_ref() {
                Some((at, _)) if at == path => after.take(),
                _ => None,
            }
        };
        if let Some((_, hook)) = after {
            hook();
        }
        stat
    }
    fn list(&self, path: &Path) -> io::Result<Vec<(std::ffi::OsString, EntryKind)>> {
        lock(&self.lists).push(path.to_path_buf());
        FsStore.list(path)
    }
    fn remove_dir(&self, path: &Path) -> io::Result<()> {
        if lock(&self.fail_remove)
            .iter()
            .any(|failing| failing == path)
        {
            return Err(io::Error::other("injected remove failure"));
        }
        if self.fail_remove_made.load(Ordering::SeqCst)
            && lock(&self.made).iter().any(|made| made == path)
        {
            return Err(io::Error::other("injected remove failure"));
        }
        FsStore.remove_dir(path)
    }
    fn remove_empty(&self, root: &Path, path: &Path) -> io::Result<()> {
        if lock(&self.fail_remove)
            .iter()
            .any(|failing| failing == path)
        {
            return Err(io::Error::other("injected remove failure"));
        }
        FsStore.remove_empty(root, path)
    }
    fn make_entries_removable(&self, root: &Path, path: &Path) -> io::Result<bool> {
        FsStore.make_entries_removable(root, path)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        FsStore.remove_file(path)
    }
    fn remove_tree(&self, root: &Path, path: &Path) -> io::Result<()> {
        let door = {
            let mut door = lock(&self.remove_door);
            match door.as_ref() {
                Some((at, _, _)) if at == path => door.take(),
                _ => None,
            }
        };
        if let Some((_, entered, release)) = door {
            entered.send(()).unwrap();
            let _ = release.recv_timeout(Duration::from_secs(20));
        }
        FsStore.remove_tree(root, path)
    }
    fn identity(&self, path: &Path) -> io::Result<engram_dashboard_platform::fs::FileIdentity> {
        self.identities.fetch_add(1, Ordering::SeqCst);
        match lock(&self.identity_of).as_ref() {
            Some((at, other)) if at == path => FsStore.identity(other),
            _ => FsStore.identity(path),
        }
    }
    fn copy_tree(&self, root: &Path, from: &Path, to: &Path) -> Result<TreeCopy, CopyFailure> {
        self.copies.fetch_add(1, Ordering::SeqCst);
        if self.links_copy.load(Ordering::SeqCst) {
            return Err(CopyFailure::Links(vec![PathBuf::new()]));
        }
        let copy = FsStore.copy_tree(root, from, to)?;
        let after = lock(&self.after_copy).take();
        if let Some(hook) = after {
            hook();
        }
        if self.fail_copy.load(Ordering::SeqCst) {
            let error = io::Error::other("injected copy failure");
            let at = copy.entries.last().expect("the top").entry.rel.clone();
            return Err(CopyFailure::Failed {
                error,
                made: true,
                at,
            });
        }
        Ok(copy)
    }
    fn content_hash(
        &self,
        root: &Path,
        top: &Path,
        rel: &Path,
        listed: &ContentTag,
    ) -> io::Result<Option<crate::store::ContentHash>> {
        let path = crate::store::tree_path(top, rel);
        lock(&self.hashes).push(path.clone());
        if lock(&self.fail_hash).as_deref() == Some(path.as_path()) {
            return Err(io::Error::other("injected hash failure"));
        }
        let before = {
            let mut before = lock(&self.before_hash);
            match before.as_ref() {
                Some((at, _)) if *at == path => before.take(),
                _ => None,
            }
        };
        if let Some((_, hook)) = before {
            hook();
        }
        FsStore.content_hash(root, top, rel, listed)
    }
}

/// [`StdFolderOps`] that logs every path whose canonical path is asked — the overlap probes; `canonical_as` `(at,
/// as)` answers the canonical path of `as` for `at` (an alias the spelling does not show), `no_identity` answers no
/// identity and `fail_canonical` fails every canonical path; `stats` logs every folder stat'ed.
#[derive(Default)]
struct Probes {
    stats: Mutex<Vec<PathBuf>>,
    canonical: Mutex<Vec<PathBuf>>,
    canonical_as: Mutex<Option<(PathBuf, PathBuf)>>,
    /// No file identity (a volume that gives none): every identity answers `Unsupported`.
    no_identity: AtomicBool,
    /// Every canonical path fails.
    fail_canonical: AtomicBool,
}

impl FolderOps for Probes {
    fn stat(&self, p: &Path) -> FolderStatus {
        lock(&self.stats).push(p.to_path_buf());
        StdFolderOps.stat(p)
    }
    fn list(&self, p: &Path, cap: usize) -> Result<FolderListing, FolderStatus> {
        StdFolderOps.list(p, cap)
    }
    fn canonical(&self, p: &Path) -> io::Result<PathBuf> {
        lock(&self.canonical).push(p.to_path_buf());
        if self.fail_canonical.load(Ordering::SeqCst) {
            return Err(io::Error::other("injected canonical failure"));
        }
        match lock(&self.canonical_as).as_ref() {
            Some((at, alias)) if at == p => StdFolderOps.canonical(alias),
            _ => StdFolderOps.canonical(p),
        }
    }
    fn identity(&self, p: &Path) -> io::Result<engram_dashboard_platform::fs::FileIdentity> {
        if self.no_identity.load(Ordering::SeqCst) {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        StdFolderOps.identity(p)
    }
    fn read(&self, p: &Path, cap: u64) -> io::Result<String> {
        StdFolderOps.read(p, cap)
    }
}

/// A profile-edit port over the service's registry: an attachment write or a path rewrite goes through the
/// registry's public update, the paths an attachment write drops and each rewrite's lines are logged; `entered` is
/// told when a write starts, which then waits for `release` (when set).
struct Port {
    registry: Arc<ProfileRegistry>,
    removed: Mutex<Vec<Vec<String>>>,
    renamed: Mutex<Vec<Vec<PresetPathRename>>>,
    entered: Mutex<Option<Sender<()>>>,
    release: Mutex<Option<Receiver<()>>>,
    /// The writes of these agents fail, as a store that cannot save; the nil id = every path rewrite and the reset of
    /// the setting.
    fail: Mutex<Vec<AgentId>>,
}

impl Port {
    fn save(&self, id: AgentId) -> Result<(), ProfileEditError> {
        match lock(&self.fail).contains(&id) {
            true => Err(StoreError::Io(io::Error::other("disk full")).into()),
            false => Ok(()),
        }
    }
}

impl ProfileEditPort for Port {
    fn set_attachments(&self, id: AgentId, next: Attachments) -> Result<(), ProfileEditError> {
        self.save(id)?;
        if let Some(entered) = lock(&self.entered).take() {
            entered.send(()).unwrap();
        }
        if let Some(release) = lock(&self.release).take() {
            release
                .recv_timeout(Duration::from_secs(20))
                .expect("the test releases the agents pass");
        }
        let before = self
            .registry
            .get(id)
            .ok_or(ProfileEditError::NotFound(id))?
            .presets;
        let dropped: Vec<String> = before
            .iter()
            .filter(|attached| !next.presets.contains(attached))
            .map(|attached| attached.path.clone())
            .collect();
        lock(&self.removed).push(dropped);
        self.registry.try_update_with(id, |stored| {
            stored.default_preset = next.default_preset;
            stored.presets = next.presets;
        })?;
        Ok(())
    }

    fn rewrite_preset_paths(
        &self,
        renames: &[PresetPathRename],
    ) -> Result<Rewritten, ProfileEditError> {
        self.save(AgentId::nil())?;
        if let Some(entered) = lock(&self.entered).take() {
            entered.send(()).unwrap();
        }
        if let Some(release) = lock(&self.release).take() {
            release
                .recv_timeout(Duration::from_secs(20))
                .expect("the test releases the agents pass");
        }
        lock(&self.renamed).push(renames.to_vec());
        let mut changed = Vec::new();
        for profile in self.registry.list() {
            let mut seen = std::collections::HashSet::new();
            let next: Vec<AttachedPreset> = profile
                .presets
                .iter()
                .map(|attached| {
                    match renames.iter().find(|rename| {
                        same_path(Path::new(&rename.from), Path::new(&attached.path))
                    }) {
                        Some(rename) => AttachedPreset {
                            path: rename.to.clone(),
                        },
                        None => attached.clone(),
                    }
                })
                .filter(|attached| seen.insert(path_key(Path::new(&attached.path))))
                .collect();
            if next != profile.presets {
                self.registry
                    .try_update_with(profile.id, |stored| stored.presets = next)?;
                changed.push(profile.id);
            }
        }
        changed.sort_unstable();
        // As the manager does: the setting by the same mapping.
        let mut new_agent_preset = None;
        if let NewAgentPreset::Path(path) = self.registry.new_agent_preset() {
            if let Some(rename) = renames
                .iter()
                .find(|rename| same_path(Path::new(&rename.from), Path::new(&path)))
            {
                let next = NewAgentPreset::Path(rename.to.clone());
                self.registry.try_set_new_agent_preset(next.clone())?;
                new_agent_preset = Some(next);
            }
        }
        Ok(Rewritten {
            agents: changed,
            new_agent_preset,
        })
    }

    fn remove_preset_paths(&self, _: &[String]) -> Result<Vec<AgentId>, ProfileEditError> {
        unreachable!("a delete writes the confirmed agents one by one")
    }

    /// As the manager does: reset only while the setting still names `observed`.
    fn reset_new_agent_preset(&self, observed: &str) -> Result<bool, ProfileEditError> {
        self.save(AgentId::nil())?;
        let still = matches!(
            self.registry.new_agent_preset(),
            NewAgentPreset::Path(path) if same_path(Path::new(&path), Path::new(observed))
        );
        if still {
            self.registry
                .try_set_new_agent_preset(NewAgentPreset::Unset)?;
        }
        Ok(still)
    }

    fn workspace_lock(&self, _: AgentId) -> Result<Option<WorkspaceLock>, ProfileEditError> {
        Ok(None)
    }
}

struct Fixed(Vec<AgentProfile>);

impl ProfileStore for Fixed {
    fn save(&self, _: &StoredProfiles) -> Result<(), engram_dashboard_agent::profile::StoreError> {
        Ok(())
    }
    fn load(&self) -> StoredProfiles {
        self.0.clone().into()
    }
}

fn agent(presets: &[&str]) -> AgentProfile {
    let command = AgentLaunch::Program {
        program: "sh".to_owned(),
        args: Vec::new(),
    };
    let mut profile = AgentProfile::new(
        "a".to_owned(),
        command,
        PathBuf::from("/work"),
        Vec::new(),
        false,
    );
    profile.presets = presets
        .iter()
        .map(|path| AttachedPreset {
            path: (*path).to_owned(),
        })
        .collect();
    profile
}

fn preset(body: &str) -> String {
    format!("kind: preset\nversion: 1\n{body}")
}

fn lp(text: &str) -> LibPath {
    LibPath::parse(text).unwrap()
}

/// Two mounts in a temp folder — `library` at `lib` and `team` at `lib2` — on [`Disk`] and [`Probes`], with the
/// port plugged.
struct World {
    _temp: TempDir,
    base: PathBuf,
    links: Mutex<Vec<PathBuf>>,
    /// `team`'s folder when it is on another volume ([`World::across`]).
    _elsewhere: Option<TempDir>,
    disk: Arc<Disk>,
    probes: Arc<Probes>,
    port: Arc<Port>,
    svc: Arc<LibraryService>,
}

impl World {
    fn new() -> World {
        World::make(Vec::new(), IO_LIMIT)
    }

    fn with(profiles: Vec<AgentProfile>) -> World {
        World::make(profiles, IO_LIMIT)
    }

    fn make(profiles: Vec<AgentProfile>, limit: Duration) -> World {
        World::make_with(profiles, limit, None, None, Arc::new(ThreadSpawn))
    }

    /// As [`World::new`], its bounded IO workers settled ([`SettledSpawn`]) — for a test that changes what a probe
    /// answers between two asks of one folder.
    fn settled() -> World {
        World::make_with(Vec::new(), IO_LIMIT, None, None, Arc::new(SettledSpawn))
    }

    /// As [`World::new`], with the built-in folder `builtin`.
    fn with_builtin(builtin: &Path) -> World {
        World::make_with(
            Vec::new(),
            IO_LIMIT,
            None,
            Some(builtin),
            Arc::new(ThreadSpawn),
        )
    }

    /// As [`World::new`], with `team`'s folder in a fresh temp folder inside `elsewhere` (another volume) and `lib2`
    /// a link to it.
    fn across(elsewhere: &Path) -> World {
        let team = tempfile::tempdir_in(elsewhere).unwrap();
        World::make_with(
            Vec::new(),
            IO_LIMIT,
            Some(team),
            None,
            Arc::new(ThreadSpawn),
        )
    }

    fn make_with(
        profiles: Vec<AgentProfile>,
        limit: Duration,
        team: Option<TempDir>,
        builtin: Option<&Path>,
        spawn: Arc<dyn Spawn>,
    ) -> World {
        World::make_full(profiles, limit, team, builtin, None, spawn)
    }

    /// As [`World::new`], with the built-in copy at `<temp>/copy` synced from `shipped` at "start" as the daemon
    /// syncs it (its record in the state folder), and `shipped` as the shipped originals.
    fn with_shipped(shipped: &Path) -> World {
        World::make_full(
            Vec::new(),
            IO_LIMIT,
            None,
            None,
            Some(shipped),
            Arc::new(ThreadSpawn),
        )
    }

    fn make_full(
        profiles: Vec<AgentProfile>,
        limit: Duration,
        team: Option<TempDir>,
        builtin: Option<&Path>,
        shipped: Option<&Path>,
        spawn: Arc<dyn Spawn>,
    ) -> World {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        for dir in ["lib", "state", "keep"] {
            fs::create_dir_all(base.join(dir)).unwrap();
        }
        // Elsewhere: `lib2` is a link to it, so the test reaches it by the same names.
        let team_folder = match &team {
            Some(team) => {
                let folder = dunce::canonicalize(team.path()).unwrap();
                link_dir(&folder, &base.join("lib2")).unwrap();
                folder
            }
            None => {
                fs::create_dir_all(base.join("lib2")).unwrap();
                base.join("lib2")
            }
        };
        let config = LibraryConfig::mounted(
            &base.join("state"),
            vec![
                MountSetting {
                    name: MountName::parse("library").unwrap(),
                    place: MountPlace::Explicit(base.join("lib")),
                },
                MountSetting {
                    name: MountName::parse("team").unwrap(),
                    place: MountPlace::Explicit(team_folder),
                },
            ],
        );
        let registry = Arc::new(ProfileRegistry::new(Arc::new(Fixed(profiles))));
        // ADR-0515: the daemon syncs the copy before the service is made, over the state folder `library.json` is in.
        let (builtin_dir, shipped_digests) = match shipped {
            Some(shipped) => {
                let copy = base.join("copy");
                let digests = crate::defaults::sync(Some(shipped), &copy, &base.join("state"));
                (Some(copy), digests)
            }
            None => (builtin.map(Path::to_path_buf), Default::default()),
        };
        let values = LibraryValues {
            registry: Arc::clone(&registry),
            backends: Arc::new(Registry::builtin_like()),
            config,
            default_root: base.join("default-library"),
            daemon_id: "test-daemon".to_owned(),
            root_generation_base: 7,
            builtin_dir,
            shipped_dir: shipped.map(Path::to_path_buf),
            shipped_digests,
            launch_root: base.join("launch"),
            home: None,
            env: Arc::new(|_| None),
        };
        let probes = Arc::new(Probes::default());
        let io = BoundedIo::new(
            limit,
            LaunchWaits::LAUNCH,
            LIST_CAP,
            Arc::clone(&probes) as Arc<dyn FolderOps>,
            spawn,
        );
        let disk = Arc::new(Disk::default());
        let svc = Arc::new(LibraryService::new(
            values,
            Arc::clone(&disk) as Arc<dyn LibraryStore>,
            io,
        ));
        let port = Arc::new(Port {
            registry,
            removed: Mutex::new(Vec::new()),
            renamed: Mutex::new(Vec::new()),
            entered: Mutex::new(None),
            release: Mutex::new(None),
            fail: Mutex::new(Vec::new()),
        });
        let weak: Weak<Port> = Arc::downgrade(&port);
        svc.plug_profile_edit(weak);
        let links = team.iter().map(|_| base.join("lib2")).collect();
        World {
            _temp: temp,
            base,
            links: Mutex::new(links),
            _elsewhere: team,
            disk,
            probes,
            port,
            svc,
        }
    }

    /// `rel` (`/` names) below the temp folder.
    fn at(&self, rel: &str) -> PathBuf {
        rel.split('/')
            .fold(self.base.clone(), |path, name| path.join(name))
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.at(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn text(&self, rel: &str) -> String {
        fs::read_to_string(self.at(rel)).unwrap()
    }

    fn there(&self, rel: &str) -> bool {
        fs::symlink_metadata(self.at(rel)).is_ok()
    }

    /// A link at `rel` to the folder `to` (both below the temp folder) — removed on drop.
    fn link(&self, to: &str, rel: &str) {
        link_dir(&self.at(to), &self.at(rel)).unwrap();
        lock(&self.links).push(self.at(rel));
    }

    fn scan(&self) {
        self.svc.first_scan_join().unwrap();
    }

    fn kind(&self, path: &str) -> Option<ItemKind> {
        self.svc.with_read(|state| {
            state
                .catalog
                .get(&key(&lp(path)))
                .map(|item| item.kind.clone())
        })
    }

    fn delete(&self, paths: &[&str]) -> DeleteAnswer {
        self.svc.delete(paths, false, false, None, None).unwrap()
    }

    fn presets_of(&self, id: AgentId) -> Vec<String> {
        self.svc
            .values
            .registry
            .get(id)
            .unwrap()
            .presets
            .into_iter()
            .map(|attached| attached.path)
            .collect()
    }

    fn removed(&self) -> Vec<Vec<String>> {
        lock(&self.port.removed).clone()
    }

    fn mv(&self, paths: &[&str], to: &str, on_conflict: Option<OnConflict>) -> MoveAnswer {
        self.svc
            .move_items(paths, to, on_conflict, false, false, None, None)
            .unwrap()
    }

    /// [`World::mv`] with the client's `root_generation`.
    fn mv_at(
        &self,
        paths: &[&str],
        to: &str,
        generation: u64,
    ) -> Result<MoveAnswer, LibraryRefusal> {
        self.svc
            .move_items(paths, to, None, false, false, None, Some(generation))
    }

    fn cp(&self, paths: &[&str], to: &str, on_conflict: Option<OnConflict>) -> CopyAnswer {
        self.svc.copy_items(paths, to, on_conflict, None).unwrap()
    }

    fn rename(&self, path: &str, name: &str) -> MoveAnswer {
        self.svc
            .rename(path, name, false, false, None, None)
            .unwrap()
    }

    /// The name and folder of the skill item at `path`.
    fn skill(&self, path: &str) -> (String, String) {
        self.svc.with_read(|state| {
            match state.catalog.get(&key(&lp(path))).map(|item| &item.content) {
                Some(ItemContent::Skill { name, folder, .. }) => (name.clone(), folder.clone()),
                other => panic!("{path} is no skill: {other:?}"),
            }
        })
    }

    /// The presets the catalog has listing `path`, by path.
    fn listing(&self, path: &str) -> Vec<String> {
        self.svc.with_read(|state| {
            state
                .catalog
                .presets_listing(&key(&lp(path)))
                .iter()
                .map(|item| item.path.as_str().to_owned())
                .collect()
        })
    }

    fn view(&self) -> TrashListing {
        self.svc.trash_view()
    }

    /// `team` (`lib2`) on another volume: a rename into or out of it answers `CrossesDevices`.
    fn cross(&self) {
        *lock(&self.disk.volume) = Some(self.at("lib2"));
    }

    /// The base temp names in the folder `rel`.
    fn temps(&self, rel: &str) -> Vec<String> {
        fs::read_dir(self.at(rel))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| is_temp_name(name))
            .collect()
    }

    /// The disk path of a staging left where it was made, as the answer names it (`staging_disk`), checked to be
    /// a base temp name below a `team` path as made (`staging`).
    fn staging(&self, args: &Value) -> PathBuf {
        let path = args["staging"].as_str().expect("the staging named");
        assert!(path.starts_with("team/"), "{path}");
        let disk = PathBuf::from(args["staging_disk"].as_str().expect("its disk path"));
        let name = disk.file_name().and_then(|name| name.to_str()).unwrap();
        assert!(
            is_temp_name(name) && path.ends_with(name),
            "{path} at {name}"
        );
        disk
    }

    /// The text of the file a staging named in `args` is (or of `rel` below the staging folder).
    fn staged_text(&self, args: &Value, rel: &str) -> String {
        let staging = self.staging(args);
        let file = match rel {
            "" => staging,
            rel => rel.split('/').fold(staging, |path, name| path.join(name)),
        };
        fs::read_to_string(file).unwrap()
    }

    /// Sets the file `rel`'s modified time to `then`.
    fn touch(&self, rel: &str, then: SystemTime) {
        fs::File::options()
            .write(true)
            .open(self.at(rel))
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(then))
            .unwrap();
    }

    fn modified(&self, rel: &str) -> SystemTime {
        fs::metadata(self.at(rel)).unwrap().modified().unwrap()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for link in lock(&self.links).iter() {
            if fs::symlink_metadata(link).is_ok() {
                if let Err(e) = unlink_dir(link) {
                    eprintln!("could not remove the test link {}: {e}", link.display());
                }
            }
        }
    }
}

fn done<T: Clone + std::fmt::Debug>(outcome: &Outcome<T>) -> T {
    match outcome {
        Outcome::Done(value) => value.clone(),
        other => panic!("not done: {other:?}"),
    }
}

fn failed_code<T: std::fmt::Debug>(outcome: &Outcome<T>) -> String {
    match outcome {
        Outcome::Failed(reason) => reason.code.clone(),
        other => panic!("not failed: {other:?}"),
    }
}

/// The refusal's code and args.
fn refused<T: std::fmt::Debug>(answer: Result<T, LibraryRefusal>) -> (String, Value) {
    match answer {
        Err(LibraryRefusal::Refused { reason, .. }) => (reason.code, reason.args),
        other => panic!("not refused: {other:?}"),
    }
}

fn digest_of(args: &Value) -> String {
    args["plan_digest"].as_str().unwrap().to_owned()
}

fn on_thread<T: Send + 'static>(
    svc: &Arc<LibraryService>,
    f: impl FnOnce(&LibraryService) -> T + Send + 'static,
) -> JoinHandle<T> {
    let svc = Arc::clone(svc);
    thread::spawn(move || f(&svc))
}

// ── delete ──

// ADR-0409 decisions 5–8 · ADR-0400 decision 23: each item goes into its own mount's trash at its path there, one
//   bundle id for the operation, a record naming the roots; the catalog loses them; the view shows both mounts.
#[test]
fn a_delete_moves_each_item_into_its_own_mounts_trash_under_one_bundle_id_with_a_record() {
    let world = World::new();
    world.put("lib/rules/a.md", "a");
    world.put("lib2/b.md", "b");
    world.scan();

    let answer = world.delete(&["library/rules/a.md", "team/b.md"]);

    let (a, b) = (
        done(&answer.items[0].outcome),
        done(&answer.items[1].outcome),
    );
    assert_eq!(
        (a.mount.as_str(), a.path.as_str()),
        ("library", "rules/a.md")
    );
    assert_eq!((b.mount.as_str(), b.path.as_str()), ("team", "b.md"));
    assert_eq!(a.bundle, b.bundle, "one id per operation");
    assert!(BundleId::parse(&a.bundle).is_some());
    assert_eq!(
        world.text(&format!("lib/.trash/{}/rules/a.md", a.bundle)),
        "a"
    );
    assert_eq!(world.text(&format!("lib2/.trash/{}/b.md", b.bundle)), "b");
    assert!(!world.there("lib/rules/a.md") && !world.there("lib2/b.md"));
    assert!(world.there("lib/rules"), "only the item moved");
    let id = BundleId::parse(&a.bundle).unwrap();
    match read_record(&FsStore, &world.at("lib"), &id) {
        RecordRead::Roots(roots) => {
            let paths: Vec<&str> = roots.iter().map(|root| root.root.path.as_str()).collect();
            assert_eq!(paths, ["rules/a.md"]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(world.kind("library/rules/a.md"), None);
    assert_eq!(world.kind("team/b.md"), None);

    let view = world.view();
    let names: Vec<&str> = view
        .mounts
        .iter()
        .map(|mount| mount.mount.as_str())
        .collect();
    assert_eq!(names, ["library", "team"], "one combined view");
    let library = &view.mounts[0];
    let bundles = library.view.as_ref().unwrap();
    assert_eq!(bundles.len(), 1);
    assert_eq!(bundles[0].id, id);
    assert_eq!(bundles[0].source, RowSource::Record);
    assert_eq!(
        library.original(&bundles[0].rows[0]).as_str(),
        "library/rules/a.md"
    );
    let team = view.mounts[1].view.as_ref().unwrap();
    assert_eq!(team[0].rows[0].path.as_str(), "b.md");
}

#[test]
fn a_bundle_id_taken_in_a_later_mount_draws_a_new_one_there() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib2/b.md", "b");
    world.scan();
    let wanted = BundleId::parse("20261123T081500Z-a1b2c3").unwrap();
    fs::create_dir_all(world.at(&format!("lib2/.trash/{}", wanted.as_str()))).unwrap();
    WANTED_BUNDLE.with(|id| *id.borrow_mut() = Some(wanted.clone()));

    let answer = world.delete(&["library/a.md", "team/b.md"]);

    let (a, b) = (
        done(&answer.items[0].outcome),
        done(&answer.items[1].outcome),
    );
    assert_eq!(a.bundle, wanted.as_str());
    assert_ne!(b.bundle, wanted.as_str());
    assert_eq!(
        BundleId::parse(&b.bundle).unwrap().deleted_at(),
        wanted.deleted_at(),
        "the new id keeps the operation's time"
    );
    assert_eq!(
        fs::read_dir(world.at(&format!("lib2/.trash/{}", wanted.as_str())))
            .unwrap()
            .count(),
        0
    );
}

// P5 · ADR-0400 decision 5 · ADR-0320: per item — a mount's top, a path under .trash and a path that is not there
//   refuse; a child given with its folder is skipped; the rest goes.
#[test]
fn a_delete_answers_per_item_and_refuses_tops_trash_paths_and_children_of_given_folders() {
    let world = World::new();
    world.put("lib/d/x.md", "x");
    world.put("lib/keep.md", "k");
    world.put("lib/.trash/20261123T081500Z-a1b2c3/old.md", "trashed");
    world.scan();

    let answer = world.delete(&[
        "library",
        "library/.trash/20261123T081500Z-a1b2c3/old.md",
        "library/d/x.md",
        "library/d",
        "library/missing.md",
        "library/keep.md",
        "../x",
    ]);

    let items = &answer.items;
    assert_eq!(failed_code(&items[0].outcome), VIRTUAL_ROOT_READ_ONLY);
    assert_eq!(failed_code(&items[1].outcome), ITEM_PATH_INVALID);
    assert_eq!(
        items[2].outcome,
        Outcome::Skipped(Skip::Inside("library/d".to_owned()))
    );
    assert_eq!(done(&items[3].outcome).path, "d");
    assert_eq!(failed_code(&items[4].outcome), NOT_FOUND);
    assert_eq!(done(&items[5].outcome).path, "keep.md");
    assert_eq!(failed_code(&items[6].outcome), ITEM_PATH_INVALID);
    assert!(world.there("lib/.trash/20261123T081500Z-a1b2c3/old.md"));
    let bundle = done(&items[3].outcome).bundle;
    assert_eq!(world.text(&format!("lib/.trash/{bundle}/d/x.md")), "x");
}

// ADR-0339 · ADR-0409 decision 2: referenced and no yes — one conflict with the plan and the two forms, nothing moved;
//   plain yes moves it and keeps the references (they read as not found until restored).
#[test]
fn a_referenced_delete_without_yes_is_refused_with_the_plan_and_plain_yes_keeps_the_references() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.scan();

    let (code, args) = refused(
        world
            .svc
            .delete(&["library/a.md"], false, false, None, None),
    );
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert_eq!(args["forms"]["keep"], json!({ "yes": true }));
    assert_eq!(args["forms"]["detach"]["plan_digest"], args["plan_digest"]);
    assert!(world.there("lib/a.md"));
    let (code, _) = refused(world.svc.delete(
        &["library/a.md"],
        false,
        true,
        Some(&digest_of(&args)),
        None,
    ));
    assert_eq!(
        code, DELETE_UNCONFIRMED,
        "detach_refs without yes is no yes"
    );

    let before = world.text("lib/P.yaml");
    let answer = world
        .svc
        .delete(&["library/a.md"], true, false, None, None)
        .unwrap();

    done(&answer.items[0].outcome);
    assert!(!world.there("lib/a.md"));
    assert_eq!(world.text("lib/P.yaml"), before, "the reference is kept");
    assert!(answer.written.is_empty() && answer.detached.is_empty());
    let listing: Vec<String> = world.svc.with_read(|state| {
        state
            .catalog
            .presets_listing(&key(&lp("library/a.md")))
            .iter()
            .map(|item| item.path.as_str().to_owned())
            .collect()
    });
    assert_eq!(listing, ["library/P.yaml"]);
    assert_eq!(
        world.kind("library/a.md"),
        None,
        "the reference now reads as not found"
    );
}

// ADR-0339 M105 · ADR-0409: detach_refs drops the lines of every deleted path (a folder: everything inside), leaves a
//   preset trashed in the same operation as it is, and hands only the deleted preset paths to the port.
#[test]
fn a_delete_with_detach_refs_drops_every_deleted_path_and_hands_only_preset_paths_to_the_port() {
    let attached = agent(&["library/d/inner.yaml", "library/P.yaml"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put("lib/d/x.md", "x");
    let inner = preset("instructions:\n- library/d/x.md\n");
    world.put("lib/d/inner.yaml", &inner);
    world.put("lib/keep.md", "k");
    world.put(
        "lib/P.yaml",
        &preset("presets:\n- library/d/inner.yaml\ninstructions:\n- library/d/x.md\n- library/keep.md\n"),
    );
    world.scan();

    let (code, args) = refused(world.svc.delete(&["library/d"], true, true, None, None));
    assert_eq!(
        code, DELETE_UNCONFIRMED,
        "the detach form carries the digest"
    );
    assert_eq!(
        args["plan"]["presets"],
        json!(["library/P.yaml"]),
        "a preset deleted with it is no referrer"
    );
    assert_eq!(args["plan"]["agents"][0]["id"], json!(id.to_string()));

    let answer = world
        .svc
        .delete(&["library/d"], true, true, Some(&digest_of(&args)), None)
        .unwrap();

    let bundle = done(&answer.items[0].outcome).bundle;
    assert_eq!(answer.detached, ["library/d"]);
    assert!(answer.detached_exact.is_empty());
    assert_eq!(answer.written, ["library/P.yaml"]);
    assert_eq!(answer.agents, [id]);
    assert!(answer.stopped.is_none() && answer.skipped.is_empty());
    assert_eq!(answer.unfixed, None);
    let p = world.text("lib/P.yaml");
    assert!(!p.contains("library/d/"), "{p}");
    assert!(p.contains("library/keep.md"), "{p}");
    assert_eq!(
        world.text(&format!("lib/.trash/{bundle}/d/inner.yaml")),
        inner,
        "not rewritten in the trash"
    );
    assert_eq!(world.removed(), [vec!["library/d/inner.yaml".to_owned()]]);
    assert!(
        lock(&world.port.renamed).is_empty(),
        "a delete re-points nothing"
    );
    assert_eq!(world.presets_of(id), ["library/P.yaml"]);
}

// ADR-0426: a delete that drops references from preset files and agents is one hold — one signal; the refusal that
//   asks for the digest none. So is a move that re-points them.
#[test]
fn a_delete_or_a_move_rewriting_references_signals_once_and_a_refusal_not_at_all() {
    let attached = agent(&["library/d/inner.yaml", "library/r/P.yaml"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put("lib/d/x.md", "x");
    world.put(
        "lib/d/inner.yaml",
        &preset("instructions:\n- library/d/x.md\n"),
    );
    world.put("lib/r/a.md", "a");
    world.put(
        "lib/r/P.yaml",
        &preset("presets:\n- library/d/inner.yaml\ninstructions:\n- library/r/a.md\n"),
    );
    world.scan();
    let calls = world.svc.count_changes();
    let count = || calls.load(std::sync::atomic::Ordering::SeqCst);

    let (code, args) = refused(world.svc.delete(&["library/d"], true, true, None, None));
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(count(), 0, "the refusal asking for the digest");
    world
        .svc
        .delete(&["library/d"], true, true, Some(&digest_of(&args)), None)
        .unwrap();
    assert_eq!(count(), 1, "the delete");
    assert_eq!(world.presets_of(id), ["library/r/P.yaml"]);

    let answer = world.mv(&["library/r"], "team", None);
    assert_eq!(answer.agents, [id]);
    assert_eq!(count(), 2, "the move");
    assert_eq!(world.presets_of(id), ["team/r/P.yaml"]);
}

// ADR-0339 (a lone SKILL.md counts its skill folder's references; agents never) · ADR-0409 M3: the folder is no skill
//   in the catalog right after the call, without a refresh.
#[test]
fn a_lone_skill_md_takes_its_folders_references_never_calls_the_port_and_the_folder_is_no_skill_at_once(
) {
    let attached = agent(&["library/P.yaml", "library/s/SKILL.md"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put(
        "lib/s/SKILL.md",
        "---\nname: s\ndescription: d\n---\nbody\n",
    );
    world.put("lib/s/ref.md", "r");
    world.put(
        "lib/P.yaml",
        &preset("instructions:\n- library/s/ref.md\nskills:\n- library/s\n"),
    );
    world.scan();
    assert_eq!(world.kind("library/s"), Some(ItemKind::Skill));

    let (_, args) = refused(
        world
            .svc
            .delete(&["library/s/SKILL.md"], false, false, None, None),
    );
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert_eq!(args["plan"]["agents"], json!([]));

    let answer = world
        .svc
        .delete(
            &["library/s/SKILL.md"],
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/s"), None, "no skill any more");
    assert_eq!(world.kind("library/s/ref.md"), Some(ItemKind::Instruction));
    let p = world.text("lib/P.yaml");
    assert!(!p.contains("- library/s\n"), "{p}");
    assert!(p.contains("library/s/ref.md"), "{p}");
    assert!(
        world.removed().is_empty() && lock(&world.port.renamed).is_empty(),
        "a SKILL.md case never calls the port"
    );
    assert!(answer.agents.is_empty());
    assert_eq!(
        world.presets_of(id),
        ["library/P.yaml", "library/s/SKILL.md"],
        "an attached SKILL.md is no agent reference of the delete"
    );
}

// ADR-0339 · ADR-0525 decision 3: the answer names what it removed so that a reader who drops the paths of `detached` with
//   all under them and those of `detached_exact` alone is left with the lines the file has — of a lone SKILL.md or
//   hooks.json deleted, renamed or moved out, the folder's line and the file's own go, the other files' lines stay.
#[test]
fn an_answer_that_detached_a_lone_marker_names_exactly_the_lines_the_file_lost() {
    let skill = "---\nname: s\ndescription: d\n---\n";
    for (list, marker, text) in [("skills", "SKILL.md", skill), ("hooks", "hooks.json", HOOK)] {
        for verb in ["delete", "rename", "move"] {
            let world = World::new();
            world.put(&format!("lib/s/{marker}"), text);
            world.put("lib/s/ref.md", "r");
            world.put("lib/keep.md", "k");
            world.put("lib/to/x.md", "x");
            let of_list = |list: &str, paths: &[&str]| {
                let lines: Vec<String> = paths.iter().map(|path| format!("- {path}\n")).collect();
                format!("{list}:\n{}", lines.concat())
            };
            let file = format!("library/s/{marker}");
            let refs = ["library/s/ref.md", file.as_str(), "library/keep.md"];
            world.put(
                "lib/P.yaml",
                &preset(&(of_list("instructions", &refs) + &of_list(list, &["library/s"]))),
            );
            world.scan();
            let call = |detach: bool, digest: Option<&str>| {
                let answered = match verb {
                    "delete" => world
                        .svc
                        .delete(&[&file], detach, detach, digest, None)
                        .map(|answer| (answer.detached, answer.detached_exact)),
                    "rename" => world
                        .svc
                        .rename(&file, "other.txt", detach, detach, digest, None)
                        .map(|answer| (answer.detached, answer.detached_exact)),
                    _ => world
                        .svc
                        .move_items(&[&file], "library/to", None, detach, detach, digest, None)
                        .map(|answer| (answer.detached, answer.detached_exact)),
                };
                answered
            };

            let (_, args) = refused(call(false, None));
            let (detached, exact) = call(true, Some(&digest_of(&args))).unwrap();

            assert_eq!(detached, [file.as_str()], "{verb} {marker}");
            assert_eq!(exact, ["library/s"], "{verb} {marker}");
            let p = world.text("lib/P.yaml");
            let left: Vec<&str> = p
                .lines()
                .filter_map(|line| line.strip_prefix("- "))
                .collect();
            assert_eq!(
                left,
                ["library/s/ref.md", "library/keep.md"],
                "{verb} {marker}: {p}"
            );
        }
    }
}

// ADR-0420 decision 14 · ADR-0339: a lone hooks.json counts its hook folder's references as a lone SKILL.md does —
//   the delete asks with the preset listing the folder, and yes + detach_refs + the digest drops that line; the
//   folder is no hook right after the call.
#[test]
fn a_lone_hooks_json_deleted_takes_its_folders_references() {
    let attached = agent(&["library/P.yaml", "library/h/hooks.json"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put("lib/h/hooks.json", HOOK);
    world.put("lib/h/run.js", "js");
    world.put("lib/P.yaml", &preset("hooks:\n- library/h\n"));
    world.scan();

    let (code, args) =
        refused(
            world
                .svc
                .delete(&["library/h/hooks.json"], false, false, None, None),
        );
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert_eq!(args["plan"]["agents"], json!([]));
    assert!(world.there("lib/h/hooks.json"));

    let answer = world
        .svc
        .delete(
            &["library/h/hooks.json"],
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/h"), None, "no hook any more");
    assert!(!world.text("lib/P.yaml").contains("library/h"));
    assert!(
        world.removed().is_empty() && lock(&world.port.renamed).is_empty(),
        "a hooks.json case never calls the port"
    );
    assert!(answer.agents.is_empty());
    assert_eq!(
        world.presets_of(id),
        ["library/P.yaml", "library/h/hooks.json"],
        "an attached hooks.json is no agent reference of the delete"
    );
}

// ADR-0490 decision 6: "Preset attached to new agents" naming a deleted preset is a referrer of the delete — the plan
//   lists it with what a detach does, and the confirmed detach resets it to the default.
#[test]
fn a_delete_lists_the_new_agent_preset_and_its_detach_resets_it() {
    let world = World::new();
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let registry = Arc::clone(&world.port.registry);
    registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/S.yaml".into()))
        .unwrap();

    let (code, args) = refused(
        world
            .svc
            .delete(&["library/S.yaml"], false, false, None, None),
    );
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        args["plan"]["new_agent_preset"],
        json!({ "path": "library/S.yaml", "detach_resets_to": "built-in/presets/default.yaml" })
    );

    let answer = world
        .svc
        .delete(
            &["library/S.yaml"],
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();
    assert_eq!(registry.new_agent_preset(), NewAgentPreset::Unset);
    assert!(!world.there("lib/S.yaml"));
    // R1: the reply carries the reset.
    assert_eq!(answer.new_agent_preset, Some(NewAgentPreset::Unset));
}

// ADR-0520 decision 6 · ADR-0490 decision 3: a delete of the default preset lists the agents whose Default slot is
//   on and the unset "Preset attached to new agents", inside the digest; neither is rewritten by the confirmed
//   detach — the slot stays on and the setting stays unset.
#[test]
fn a_delete_of_the_default_preset_lists_the_default_slot_and_the_unset_setting_unrewritten() {
    let builtin = crate::defaults::fixtures::full();
    let mut on = agent(&[]);
    on.default_preset = true;
    let mut off = agent(&[]);
    off.default_preset = false;
    let (on_id, on_name) = (on.id, on.canonical_name_when_live());
    let world = World::make_with(
        vec![on, off],
        IO_LIMIT,
        None,
        Some(builtin.path()),
        Arc::new(ThreadSpawn),
    );
    world.scan();
    let registry = Arc::clone(&world.port.registry);

    let (code, args) = refused(
        world
            .svc
            .delete(&["built-in/presets"], false, false, None, None),
    );
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        args["plan"]["default_slot"],
        json!([{ "id": on_id.to_string(), "name": on_name }])
    );
    assert_eq!(args["plan"]["new_agent_preset_unset"], json!(true));
    assert_eq!(args["plan"]["agents"], json!([]));
    assert!(args["plan"].get("roles").is_none(), "{args}");

    // The digest pins the lines: the slot turned off after the conflict makes the old digest stale.
    assert!(registry.update_with(on_id, |profile| profile.default_preset = false));
    let (code, fresh) = refused(world.svc.delete(
        &["built-in/presets"],
        true,
        true,
        Some(&digest_of(&args)),
        None,
    ));
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_ne!(digest_of(&fresh), digest_of(&args));
    assert!(registry.update_with(on_id, |profile| profile.default_preset = true));

    world
        .svc
        .delete(
            &["built-in/presets"],
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();
    assert!(!builtin.path().join("presets").exists());
    assert!(
        registry.get(on_id).unwrap().default_preset,
        "the slot stays on"
    );
    assert_eq!(registry.new_agent_preset(), NewAgentPreset::Unset);
}

// ADR-0520 decision 6: a move or rename taking the default settings or the priming away lists its role line inside
//   the digest and refuses `well-known-unconfirmed`; `yes` goes on, and `detach_refs` has nothing to detach.
#[test]
fn a_move_or_rename_of_a_well_known_path_lists_its_role_and_goes_on_with_yes() {
    let builtin = crate::defaults::fixtures::full();
    let world = World::with_builtin(builtin.path());
    world.scan();

    let (code, args) = refused(world.svc.move_items(
        &["built-in/settings"],
        "library",
        None,
        false,
        false,
        None,
        None,
    ));
    assert_eq!(code, WELL_KNOWN_UNCONFIRMED);
    assert_eq!(
        args["plan"]["roles"],
        json!([{ "role": "default-settings", "path": "built-in/settings/default.yaml" }])
    );
    // Only the forms the call accepts: it takes no lone marker, so `detach_refs` would be `detach-refs-invalid`.
    assert_eq!(args["forms"], json!({ "keep": { "yes": true } }));
    let (code, renamed) = refused(world.svc.rename(
        "built-in/instructions/priming.md",
        "mine.md",
        false,
        false,
        None,
        None,
    ));
    assert_eq!(code, WELL_KNOWN_UNCONFIRMED);
    assert_eq!(
        renamed["plan"]["roles"],
        json!([{ "role": "priming", "path": "built-in/instructions/priming.md" }])
    );
    assert_ne!(digest_of(&args), digest_of(&renamed));
    let (code, _) = refused(world.svc.move_items(
        &["built-in/settings"],
        "library",
        None,
        true,
        true,
        Some(&digest_of(&args)),
        None,
    ));
    assert_eq!(code, DETACH_REFS_INVALID);
    assert!(builtin
        .path()
        .join("settings")
        .join("default.yaml")
        .is_file());

    let answer = world
        .svc
        .move_items(
            &["built-in/settings"],
            "library",
            None,
            true,
            false,
            None,
            None,
        )
        .unwrap();
    assert_eq!(done(&answer.items[0].outcome).to, "library/settings");
    assert_eq!(world.kind("built-in/settings/default.yaml"), None);
    assert_eq!(
        world.kind("library/settings/default.yaml"),
        Some(ItemKind::Settings)
    );
}

// ADR-0490 decision 6: the plan digest carries the observed value — a setting changed after the conflict makes the
//   old digest stale, nothing deleted; keeping references leaves the setting as it is.
#[test]
fn a_changed_new_agent_preset_makes_the_delete_plan_stale_and_a_kept_reference_stays() {
    let world = World::new();
    world.put("lib/d/A.yaml", &preset(""));
    world.put("lib/d/B.yaml", &preset(""));
    world.scan();
    let registry = Arc::clone(&world.port.registry);
    registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/d/A.yaml".into()))
        .unwrap();
    let (_, args) = refused(world.svc.delete(&["library/d"], false, false, None, None));
    registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/d/B.yaml".into()))
        .unwrap();

    let (code, fresh) =
        refused(
            world
                .svc
                .delete(&["library/d"], true, true, Some(&digest_of(&args)), None),
        );
    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        fresh["plan"]["new_agent_preset"]["path"],
        json!("library/d/B.yaml")
    );
    assert_ne!(digest_of(&fresh), digest_of(&args));
    assert!(world.there("lib/d/A.yaml"), "nothing deleted");

    world
        .svc
        .delete(&["library/d"], true, false, None, None)
        .unwrap();
    assert_eq!(
        registry.new_agent_preset(),
        NewAgentPreset::Path("library/d/B.yaml".into()),
        "kept: it now reads as not found"
    );
}

// ADR-0490 decision 6: the reset follows what went, not the plan — a setting naming a target whose delete failed
//   stays as it is while the other target goes.
#[test]
fn a_detach_keeps_the_new_agent_preset_when_its_target_did_not_go() {
    let world = World::new();
    world.put("lib/X.yaml", &preset(""));
    world.put("lib2/d/S.yaml", &preset(""));
    world.put("lib2/.trash", "a file where the trash folder goes");
    world.scan();
    let registry = Arc::clone(&world.port.registry);
    registry
        .try_set_new_agent_preset(NewAgentPreset::Path("team/d/S.yaml".into()))
        .unwrap();
    let paths = ["library/X.yaml", "team/d"];
    let (_, args) = refused(world.svc.delete(&paths, false, false, None, None));
    assert_eq!(
        args["plan"]["new_agent_preset"]["path"],
        json!("team/d/S.yaml")
    );

    let answer = world
        .svc
        .delete(&paths, true, true, Some(&digest_of(&args)), None)
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(failed_code(&answer.items[1].outcome), TRASH_UNUSABLE);
    assert_eq!(
        registry.new_agent_preset(),
        NewAgentPreset::Path("team/d/S.yaml".into()),
        "its target did not go"
    );
}

// ADR-0490 decision 6: a move re-points the setting like an agent's attachment — the port is asked even when no
//   agent attaches the moved preset.
#[test]
fn a_move_hands_the_new_agent_presets_path_to_the_port() {
    let world = World::new();
    world.put("lib/S.yaml", &preset(""));
    fs::create_dir_all(world.at("lib/d")).unwrap();
    world.scan();
    world
        .port
        .registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/S.yaml".into()))
        .unwrap();

    let answer = world.mv(&["library/S.yaml"], "library/d", None);

    done(&answer.items[0].outcome);
    assert_eq!(
        *lock(&world.port.renamed),
        [vec![PresetPathRename {
            from: "library/S.yaml".to_owned(),
            to: "library/d/S.yaml".to_owned(),
        }]]
    );
    // R1: the reply carries the setting the same save changed.
    assert_eq!(
        answer.new_agent_preset,
        Some(NewAgentPreset::Path("library/d/S.yaml".into()))
    );
}

// ADR-0490 decision 6: a rename with no agent and no preset file naming the item re-points "Preset attached to new
//   agents" when only it names the item, and the reply carries the new value.
#[test]
fn a_rename_re_points_the_new_agent_preset_when_only_it_names_the_item() {
    let world = World::new();
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let registry = Arc::clone(&world.port.registry);
    registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/S.yaml".into()))
        .unwrap();

    let answer = world.rename("library/S.yaml", "T.yaml");

    done(&answer.items[0].outcome);
    let now = NewAgentPreset::Path("library/T.yaml".into());
    assert_eq!(registry.new_agent_preset(), now);
    assert_eq!(answer.new_agent_preset, Some(now));
    assert!(answer.agents.is_empty(), "no agent");
}

// ADR-0409 decision 2 (UD2): a preset that came to reference the item after the conflict makes the old digest stale.
#[test]
fn a_detach_whose_plan_grew_after_the_conflict_is_asked_again_with_the_fresh_plan() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.put("lib/R.yaml", &preset(""));
    world.scan();
    let (_, args) = refused(
        world
            .svc
            .delete(&["library/a.md"], false, false, None, None),
    );
    let entries = AddEntries::Items(vec![NewItem {
        path: "library/a.md".to_owned(),
        backend: None,
    }]);
    world
        .svc
        .preset_add(&lp("library/R.yaml"), &entries, None, None)
        .unwrap();
    let (p, r) = (world.text("lib/P.yaml"), world.text("lib/R.yaml"));

    let (code, fresh) =
        refused(
            world
                .svc
                .delete(&["library/a.md"], true, true, Some(&digest_of(&args)), None),
        );

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        fresh["plan"]["presets"],
        json!(["library/P.yaml", "library/R.yaml"])
    );
    assert_ne!(digest_of(&fresh), digest_of(&args));
    assert!(world.there("lib/a.md"));
    assert_eq!(
        (world.text("lib/P.yaml"), world.text("lib/R.yaml")),
        (p, r),
        "nothing written"
    );
}

// ADR-0405 decision 1 · ADR-0409 decision 2: an edit landing between the confirming call's plan and its hold is seen
//   inside the hold — the conflict again, nothing moved or written.
#[test]
fn a_detach_whose_plan_changed_before_its_hold_is_asked_again_and_writes_nothing() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let (_, args) = refused(
        world
            .svc
            .delete(&["library/a.md"], false, false, None, None),
    );
    let svc = Arc::clone(&world.svc);
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let entries = AddEntries::Items(vec![NewItem {
                path: "library/a.md".to_owned(),
                backend: None,
            }]);
            svc.preset_add(&lp("library/S.yaml"), &entries, None, None)
                .unwrap();
        }));
    });
    let p = world.text("lib/P.yaml");

    let (code, fresh) =
        refused(
            world
                .svc
                .delete(&["library/a.md"], true, true, Some(&digest_of(&args)), None),
        );

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        fresh["plan"]["presets"],
        json!(["library/P.yaml", "library/S.yaml"])
    );
    assert!(world.there("lib/a.md"), "nothing moved");
    assert!(!world.there("lib/.trash"), "no bundle made");
    assert_eq!(world.text("lib/P.yaml"), p, "nothing written");
    assert_eq!(world.svc.gate.trash().waiting(), 0);
}

// ADR-0400 decision 18: an agent.new inserted before the delete loses the preset in the agents pass; one judged before
//   it and inserted while the pass runs (after the raise) finds the number moved, judges again and gets not-found.
#[test]
fn an_agent_new_judged_before_a_detaching_delete_loses_the_preset_or_judges_again() {
    let world = World::new();
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let svc = &world.svc;
    let presets = ["library/S.yaml".to_owned()];
    let judged = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    let mut early = agent(&[]);
    early.presets = judged.attachments.presets.clone();
    let early_id = early.id;
    let at = judged.change.unwrap();
    assert!(svc
        .values
        .registry
        .try_upsert_if(early, || svc.change_number() == at)
        .unwrap());
    let (_, args) = refused(svc.delete(&["library/S.yaml"], false, false, None, None));
    let digest = digest_of(&args);
    let late_judged = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    let late_at = late_judged.change.unwrap();
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *lock(&world.port.entered) = Some(entered_tx);
    *lock(&world.port.release) = Some(release_rx);

    let delete = on_thread(svc, move |svc| {
        svc.delete(&["library/S.yaml"], true, true, Some(&digest), None)
    });
    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut late = agent(&[]);
    late.presets = late_judged.attachments.presets;
    let late_id = late.id;
    assert!(
        !svc.values
            .registry
            .try_upsert_if(late, || svc.change_number() == late_at)
            .unwrap(),
        "the raised number refuses the insert"
    );
    release.send(()).unwrap();
    let answer = delete.join().unwrap().unwrap();

    assert_eq!(answer.agents, [early_id]);
    assert!(world.presets_of(early_id).is_empty());
    assert!(svc.values.registry.get(late_id).is_none());
    let again = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    assert!(again.attachments.presets.is_empty());
    assert_eq!(again.skipped[0].reason.code, NOT_FOUND);
}

// ADR-0409 decision 2: the reference fix keeps to the confirmed plan — a preset inside a target that failed to move
//   was no referrer then and is not rewritten (its comment survives); the confirmed referrer is.
#[test]
fn a_detach_rewrites_only_the_confirmed_presets_never_one_inside_a_target_that_stayed() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/P.yaml", &preset("instructions:\n- library/a.md\n"));
    let inner = preset("instructions:\n- library/a.md\n# kept only if never rewritten\n");
    world.put("lib2/d/Q.yaml", &inner);
    world.put("lib2/.trash", "a file where the trash folder goes");
    world.scan();
    let paths = ["library/a.md", "team/d"];
    let (_, args) = refused(world.svc.delete(&paths, false, false, None, None));
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));

    let answer = world
        .svc
        .delete(&paths, true, true, Some(&digest_of(&args)), None)
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(failed_code(&answer.items[1].outcome), TRASH_UNUSABLE);
    assert_eq!(answer.written, ["library/P.yaml"]);
    assert!(!world.text("lib/P.yaml").contains("library/a.md"));
    assert_eq!(world.text("lib2/d/Q.yaml"), inner, "never rewritten");
}

// ADR-0409 decision 2 · ADR-0400 decision 18: an agent inserted after the hold's judgement and before its raise (an
//   agent.new judged before the delete) is no agent of the confirmed plan — it keeps its attachment; the confirmed
//   one loses it.
#[test]
fn an_agent_inserted_after_the_holds_judgement_keeps_its_attachment_and_the_confirmed_one_loses_it()
{
    let confirmed = agent(&["library/S.yaml"]);
    let confirmed_id = confirmed.id;
    let world = World::with(vec![confirmed]);
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let svc = &world.svc;
    let (_, args) = refused(svc.delete(&["library/S.yaml"], false, false, None, None));
    let digest = digest_of(&args);
    let presets = ["library/S.yaml".to_owned()];
    let judged = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    let at = judged.change.unwrap();
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    // The hold's no-follow stat of the item comes after its judgement and before its raise.
    *lock(&world.disk.stat_door) = Some((world.at("lib/S.yaml"), entered_tx, release_rx));

    let delete = on_thread(svc, move |svc| {
        svc.delete(&["library/S.yaml"], true, true, Some(&digest), None)
    });
    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut late = agent(&[]);
    late.presets = judged.attachments.presets;
    let late_id = late.id;
    assert!(
        svc.values
            .registry
            .try_upsert_if(late, || svc.change_number() == at)
            .unwrap(),
        "inserted before the raise"
    );
    release.send(()).unwrap();
    let answer = delete.join().unwrap().unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.agents, [confirmed_id]);
    assert!(world.presets_of(confirmed_id).is_empty());
    assert_eq!(world.presets_of(late_id), ["library/S.yaml"]);
}

// ADR-0339: a folder named SKILL.md is a folder — what is inside it is referenced through it (agents included), and a
//   reference to the folder above is none of its references.
#[test]
fn a_folder_named_skill_md_is_deleted_as_a_folder_not_as_a_lone_skill_file() {
    let attached = agent(&["library/s/SKILL.md/inner.yaml"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put("lib/s/SKILL.md/x.md", "x");
    world.put("lib/s/SKILL.md/inner.yaml", &preset(""));
    world.put(
        "lib/P.yaml",
        &preset("instructions:\n- library/s/SKILL.md/x.md\n"),
    );
    world.put("lib/Q.yaml", &preset("skills:\n- library/s\n"));
    world.scan();

    let (code, args) = refused(
        world
            .svc
            .delete(&["library/s/SKILL.md"], false, false, None, None),
    );

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert_eq!(args["plan"]["agents"][0]["id"], json!(id.to_string()));
}

// ADR-0409 decision 2: the digest pins the items too — one answered for [a] does not confirm [a, b].
#[test]
fn a_digest_answered_for_some_items_does_not_confirm_a_call_with_more() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/b.md", "b");
    world.put("lib/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.scan();
    let (_, args) = refused(
        world
            .svc
            .delete(&["library/a.md"], false, false, None, None),
    );

    let (code, fresh) = refused(world.svc.delete(
        &["library/a.md", "library/b.md"],
        true,
        true,
        Some(&digest_of(&args)),
        None,
    ));

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_ne!(digest_of(&fresh), digest_of(&args));
    assert!(world.there("lib/a.md") && world.there("lib/b.md"));
}

// ADR-0409 decision 8: the trash row and the record keep the catalog's spelling and a restore brings the record's
//   spelling back, whatever case the caller used — where names compare without case (the platform's rule).
#[test]
fn a_delete_and_a_restore_keep_the_names_as_the_library_spells_them() {
    if !same_path(Path::new("A"), Path::new("a")) {
        // Names compare by case here: another spelling names another item.
        return;
    }
    let world = World::new();
    world.put("lib/Rules/A.md", "a");
    world.scan();
    let names = |rel: &str| {
        let mut names: Vec<String> = fs::read_dir(world.at(rel))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name != RECORD_NAME)
            .collect();
        names.sort();
        names
    };

    let address = done(&world.delete(&["library/rules/a.md"]).items[0].outcome);

    assert_eq!(address.path, "Rules/A.md");
    assert_eq!(names(&format!("lib/.trash/{}", address.bundle)), ["Rules"]);
    fs::remove_dir(world.at("lib/Rules")).unwrap();
    let row = TrashAddress {
        path: "rules/a.md".to_owned(),
        ..address
    };
    let answer = world.svc.restore(&[row], false, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/Rules/A.md");
    assert_eq!(names("lib"), [".trash", "Rules"]);
    assert_eq!(names("lib/Rules"), ["A.md"]);
}

// ADR-0339 · ADR-0409 decision 2: the hold reads the lone-SKILL.md kind again — a SKILL.md that became its folder's
//   skill file after the call's plan (restored and walked in between) brings the folder's references into the hold's
//   judgement: the conflict again with the fresh plan, nothing moved.
#[test]
fn a_skill_md_that_became_a_skills_after_the_plan_is_judged_as_one_in_the_hold() {
    let world = World::new();
    world.put("lib/s/ref.md", "r");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();
    let svc = Arc::clone(&world.svc);
    let skill_md = world.at("lib/s/SKILL.md");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            fs::write(&skill_md, "---\nname: s\ndescription: d\n---\nbody\n").unwrap();
            svc.refresh(Some(&lp("library/s")));
        }));
    });

    let (code, fresh) =
        refused(
            world
                .svc
                .delete(&["library/s/SKILL.md"], false, false, None, None),
        );

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/s/SKILL.md"), "nothing moved");
    assert!(!world.there("lib/.trash"), "no bundle made");
    assert_eq!(world.kind("library/s"), Some(ItemKind::Skill));
}

// Where two disk entries could share one catalog key, the delete acts on the entry it was given: the catalog's
//   spelling is taken only when the store says both spellings are one entry (here the store answers another identity
//   for the catalog's spelling). Only where names compare without case (the platform's rule).
#[test]
fn a_delete_keeps_the_given_spelling_when_the_catalogs_names_another_entry() {
    if !same_path(Path::new("A"), Path::new("a")) {
        // Names compare by case here: another spelling names another item.
        return;
    }
    let world = World::new();
    world.put("lib/Rules/A.md", "a");
    world.put("keep/other.md", "another entry");
    world.scan();
    *lock(&world.disk.identity_of) = Some((world.at("lib/Rules/A.md"), world.at("keep/other.md")));

    let address = done(&world.delete(&["library/rules/a.md"]).items[0].outcome);

    assert_eq!(address.path, "rules/a.md");
}

// ADR-0365: a case-variant delete whose catalogued parent became a link is refused path-through-link by the
//   no-follow admission before any link-following identity probe runs.
#[test]
fn a_case_variant_delete_through_a_parent_that_became_a_link_is_refused_before_any_identity_probe()
{
    if !same_path(Path::new("A"), Path::new("a")) {
        // Names compare by case here: another spelling names another item.
        return;
    }
    let world = World::new();
    world.put("lib/Rules/A.md", "a");
    world.put("keep/A.md", "kept");
    world.scan();
    fs::remove_dir_all(world.at("lib/Rules")).unwrap();
    world.link("keep", "lib/Rules");

    let answer = world.delete(&["library/rules/a.md"]);

    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    assert_eq!(world.disk.identities.load(Ordering::SeqCst), 0, "no probe");
    assert_eq!(world.text("keep/A.md"), "kept");
}

// ADR-0409 decision 14: a delete and a restore raise the waiting count just before their ticket (here: held at the
//   write lock) and lower it after; a refusal inside the gate lowers it too.
#[test]
fn a_trash_step_raises_the_waiting_count_just_before_its_ticket_and_lowers_it_after_or_on_a_refusal(
) {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let trash = || world.svc.gate.trash();

    let (code, _) = refused(
        world
            .svc
            .delete(&["library/a.md"], false, false, None, Some(1)),
    );
    assert_eq!(code, ROOT_GENERATION_STALE);
    assert_eq!(trash().waiting(), 0, "released on the stale generation");
    assert!(world.there("lib/a.md"));

    // The op runs on a worker; its hook (after the call's judgement, right before its ticket) answers the waiting count
    //   there, then the op meets the held write lock with the count raised.
    let held_at_lock = |op: Box<dyn FnOnce(&LibraryService) -> Option<TrashAddress> + Send>| {
        let (at_hook, reached) = mpsc::channel::<usize>();
        let (go, proceed) = mpsc::channel::<()>();
        let svc = Arc::clone(&world.svc);
        let worker = on_thread(&world.svc, move |on| {
            BEFORE_HOLD.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move || {
                    at_hook.send(svc.gate.trash().waiting()).unwrap();
                    proceed.recv_timeout(Duration::from_secs(20)).unwrap();
                }));
            });
            op(on)
        });
        let before = reached.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(before, 0, "not raised before the ticket");
        let guard = world.svc.gate.lib().write().unwrap();
        go.send(()).unwrap();
        trash().wait_until("the step waits at its write lock", |view| view.waiting == 1);
        assert!(!worker.is_finished());
        (guard, worker)
    };

    let (guard, worker) = held_at_lock(Box::new(|svc| {
        let answer = svc
            .delete(&["library/a.md"], false, false, None, None)
            .unwrap();
        Some(done(&answer.items[0].outcome))
    }));
    assert!(world.there("lib/a.md"), "nothing moved before the ticket");
    drop(guard);
    let address = worker.join().unwrap().expect("the delete answers its row");
    assert_eq!(trash().waiting(), 0, "lowered after the hold");
    assert!(!world.there("lib/a.md"));

    let (guard, worker) = held_at_lock(Box::new(move |svc| {
        let answer = svc.restore(&[address], false, None).unwrap();
        done(&answer.items[0].outcome);
        None
    }));
    assert!(!world.there("lib/a.md"));
    drop(guard);
    worker.join().unwrap();
    assert_eq!(trash().waiting(), 0, "lowered after the hold");
    assert_eq!(world.text("lib/a.md"), "a");
}

// ── the preview of a delete ──

/// Everything below the temp folder, no link followed: the path, a file's bytes and time, a folder's or link's nothing.
fn disk_state(world: &World) -> Vec<(PathBuf, Option<(Vec<u8>, SystemTime)>)> {
    let mut state = Vec::new();
    let mut open = vec![world.base.clone()];
    while let Some(folder) = open.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            let link = meta.file_type().is_symlink();
            if meta.is_dir() && !link {
                open.push(path.clone());
            }
            let file = (!meta.is_dir() && !link)
                .then(|| (fs::read(&path).unwrap(), meta.modified().unwrap()));
            state.push((path, file));
        }
    }
    state.sort();
    state
}

/// A library and one call's paths; the folder a `World` borrows is kept with it.
struct PlanCase {
    what: &'static str,
    make: fn() -> (World, Option<TempDir>),
    paths: &'static [&'static str],
}

/// An agent attaching `library/P.yaml` and `library/d/inner.yaml`, presets listing one another's items, a skill, a hook
/// and a file the library does not list; "Preset attached to new agents" names `library/P.yaml`.
fn referenced_world() -> (World, Option<TempDir>) {
    let world = World::with(vec![
        agent(&["library/P.yaml", "library/d/inner.yaml"]),
        agent(&["library/Q.yaml"]),
    ]);
    world.put("lib/a.md", "a");
    world.put("lib/lone.md", "l");
    world.put("lib/picture.png", "png");
    world.put("lib/d/x.md", "x");
    world.put(
        "lib/d/inner.yaml",
        &preset("instructions:\n- library/d/x.md\n"),
    );
    world.put(
        "lib/s/SKILL.md",
        "---\nname: s\ndescription: d\n---\nbody\n",
    );
    world.put("lib/h/hooks.json", HOOK);
    world.put(
        "lib/P.yaml",
        &preset(
            "presets:\n- library/d/inner.yaml\ninstructions:\n- library/a.md\n- library/gone.md\nskills:\n- library/s\nhooks:\n- library/h\n",
        ),
    );
    world.put("lib/Q.yaml", &preset("instructions:\n- library/a.md\n"));
    world.put("lib2/b.md", "b");
    world.scan();
    world
        .port
        .registry
        .try_set_new_agent_preset(NewAgentPreset::Path("library/P.yaml".into()))
        .unwrap();
    (world, None)
}

/// The built-in mount as shipped, an agent whose Default slot is on, "Preset attached to new agents" not set.
fn built_in_world() -> (World, Option<TempDir>) {
    let builtin = crate::defaults::fixtures::full();
    let mut on = agent(&[]);
    on.default_preset = true;
    let world = World::make_with(
        vec![on],
        IO_LIMIT,
        None,
        Some(builtin.path()),
        Arc::new(ThreadSpawn),
    );
    world.put("lib/a.md", "a");
    world.scan();
    (world, Some(builtin))
}

/// [`referenced_world`] with `team` gone from the disk.
fn mount_away_world() -> (World, Option<TempDir>) {
    let (world, keep) = referenced_world();
    fs::rename(world.at("lib2"), world.at("lib2-away")).unwrap();
    world.svc.refresh(Some(&lp("team")));
    (world, keep)
}

/// [`referenced_world`] with a link in it.
fn linked_world() -> (World, Option<TempDir>) {
    let (world, keep) = referenced_world();
    world.put("keep/x.md", "kept");
    world.link("keep", "lib/link");
    (world, keep)
}

const PLAN_CASES: &[PlanCase] = &[
    PlanCase {
        what: "nothing refers",
        make: referenced_world,
        paths: &["library/lone.md", "team/b.md"],
    },
    PlanCase {
        what: "two presets refer",
        make: referenced_world,
        paths: &["library/a.md"],
    },
    PlanCase {
        what: "referenced and not, mixed",
        make: referenced_world,
        paths: &["library/a.md", "library/lone.md", "library/d"],
    },
    PlanCase {
        what: "an item with one of the presets that list it",
        make: referenced_world,
        paths: &["library/P.yaml", "library/a.md"],
    },
    PlanCase {
        what: "an item with every preset that lists it",
        make: referenced_world,
        paths: &["library/a.md", "library/P.yaml", "library/Q.yaml"],
    },
    PlanCase {
        what: "a lone SKILL.md and a lone hooks.json",
        make: referenced_world,
        paths: &["library/s/SKILL.md", "library/h/hooks.json"],
    },
    PlanCase {
        what: "a path twice",
        make: referenced_world,
        paths: &["library/lone.md", "library/lone.md"],
    },
    PlanCase {
        what: "paths inside a given folder",
        make: referenced_world,
        paths: &["library/d/x.md", "library/d", "library/d/inner.yaml"],
    },
    PlanCase {
        what: "paths no delete takes, with one it does",
        make: referenced_world,
        paths: &[
            "library",
            "built-in",
            "../x",
            "",
            "library/.trash/20261123T081500Z-a1b2c3/old.md",
            "library/lone.md",
        ],
    },
    PlanCase {
        what: "only paths no delete takes",
        make: referenced_world,
        paths: &["library", ""],
    },
    PlanCase {
        what: "paths that are not there",
        make: referenced_world,
        paths: &["library/missing.md", "nomount/a.md", "library/lone.md"],
    },
    PlanCase {
        what: "a path that is not there and is referred to",
        make: referenced_world,
        paths: &["library/gone.md"],
    },
    PlanCase {
        what: "a file the library does not list",
        make: referenced_world,
        paths: &["library/picture.png"],
    },
    PlanCase {
        what: "no path",
        make: referenced_world,
        paths: &[],
    },
    PlanCase {
        what: "the default preset",
        make: built_in_world,
        paths: &["built-in/presets/default.yaml"],
    },
    PlanCase {
        what: "the folders of the built-in mount, one with a role each",
        make: built_in_world,
        paths: &["built-in/settings", "built-in/priming", "library/a.md"],
    },
    PlanCase {
        what: "a mount that cannot be read",
        make: mount_away_world,
        paths: &["team/b.md", "library/a.md"],
    },
    PlanCase {
        what: "a link and a path through it",
        make: linked_world,
        paths: &["library/link/x.md", "library/lone.md"],
    },
];

/// A delete's row with what it came to left out — what the preview can say of it.
fn without_address(outcome: &Outcome<TrashAddress>) -> Outcome<()> {
    match outcome.clone() {
        Outcome::Done(_) => Outcome::Done(()),
        Outcome::Skipped(skip) => Outcome::Skipped(skip),
        Outcome::Conflict(why) => Outcome::Conflict(why),
        Outcome::Failed(why) => Outcome::Failed(why),
    }
}

// ADR-0581 decision 3: for the same paths and state the delete does what the preview said — it asks with that very plan
//   when something refers and goes on at once when nothing does; confirmed, by plain yes and by the detach form with the
//   preview's digest, each path's row is the one foreseen.
#[test]
fn a_delete_does_what_its_preview_said() {
    for PlanCase { what, make, paths } in PLAN_CASES {
        for detach in [false, true] {
            let (world, _keep) = make();
            let generation = Some(world.svc.status().root_generation);
            let preview = world.svc.plan_delete(paths, generation).unwrap();
            let shown = preview.plan.to_json();
            let lines = shown["plan"].as_object().unwrap();
            let referenced = lines.iter().any(|(_, line)| *line != json!([]));

            let first = world.svc.delete(paths, false, false, None, generation);
            assert_eq!(first.is_err(), referenced, "{what}: {first:?}");
            let answer = match first {
                Ok(answer) => answer,
                Err(LibraryRefusal::Refused { reason, .. }) => {
                    assert_eq!(reason.code, DELETE_UNCONFIRMED, "{what}");
                    assert_eq!(reason.args, shown, "{what}: the plan it asks with");
                    let digest = preview.plan.plan_digest.as_str();
                    world
                        .svc
                        .delete(paths, true, detach, detach.then_some(digest), generation)
                        .unwrap_or_else(|e| panic!("{what}: {e:?}"))
                }
                Err(e) => panic!("{what}: {e:?}"),
            };

            let foreseen: Vec<_> = preview
                .items
                .iter()
                .map(|item| (item.path.clone(), item.outcome.clone()))
                .collect();
            let came: Vec<_> = answer
                .items
                .iter()
                .map(|item| (item.path.clone(), without_address(&item.outcome)))
                .collect();
            assert_eq!(came, foreseen, "{what}");
        }
    }
}

// ADR-0581 decision 3: each path's own plan is its share — together they name what the whole plan names, no more.
#[test]
fn the_plans_of_the_items_together_are_the_plan_of_the_call() {
    for PlanCase { what, make, paths } in PLAN_CASES {
        let (world, _keep) = make();
        let DeletePreview { items, plan } = world.svc.plan_delete(paths, None).unwrap();
        let own: Vec<&DeletePlan> = items.iter().filter_map(|item| item.plan.as_ref()).collect();
        let sorted = |mut all: Vec<String>| {
            all.sort();
            all.dedup();
            all
        };
        let agents = |agents: &[(AgentId, String)]| -> Vec<String> {
            agents.iter().map(|(id, _)| id.to_string()).collect()
        };
        assert_eq!(
            sorted(own.iter().flat_map(|own| own.presets.clone()).collect()),
            sorted(plan.presets.clone()),
            "{what}"
        );
        assert_eq!(
            sorted(own.iter().flat_map(|own| agents(&own.agents)).collect()),
            sorted(agents(&plan.agents)),
            "{what}"
        );
        assert_eq!(
            sorted(
                own.iter()
                    .flat_map(|own| agents(&own.default_slot))
                    .collect()
            ),
            sorted(agents(&plan.default_slot)),
            "{what}"
        );
        assert_eq!(
            own.iter().find_map(|own| own.new_agent_preset.clone()),
            plan.new_agent_preset,
            "{what}"
        );
        assert_eq!(
            own.iter().any(|own| own.new_agent_preset_unset),
            plan.new_agent_preset_unset,
            "{what}"
        );
        let mut roles: Vec<&str> = own
            .iter()
            .flat_map(|own| own.roles.iter().map(|role| role.word()))
            .collect();
        roles.sort_unstable();
        let mut whole: Vec<&str> = plan.roles.iter().map(|role| role.word()).collect();
        whole.sort_unstable();
        assert_eq!(roles, whole, "{what}");
    }
}

// ADR-0581 decision 3 · PRD R18: the referrers stand under the path they refer to; a preset that goes in the same call is
//   nobody's referrer.
#[test]
fn a_delete_preview_names_each_paths_own_referrers_and_no_preset_that_goes_too() {
    let (world, _) = referenced_world();
    let presets = |paths: &[&str]| -> Vec<Option<Vec<String>>> {
        world
            .svc
            .plan_delete(paths, None)
            .unwrap()
            .items
            .into_iter()
            .map(|item| item.plan.map(|plan| plan.presets))
            .collect()
    };
    let named = |paths: &[&str]| Some(paths.iter().map(|path| (*path).to_owned()).collect());

    assert_eq!(
        presets(&["library/a.md", "library/lone.md", "library/d"]),
        [
            named(&["library/P.yaml", "library/Q.yaml"]),
            None,
            named(&["library/P.yaml"]),
        ]
    );
    assert_eq!(
        presets(&["library/P.yaml", "library/a.md"]),
        [named(&[]), named(&["library/Q.yaml"])],
        "P.yaml goes too; what refers to it is an agent and the setting"
    );
    assert_eq!(
        presets(&["library/a.md", "library/P.yaml", "library/Q.yaml"])[0],
        None,
        "both presets listing it go"
    );
    let p = &world
        .svc
        .plan_delete(&["library/P.yaml"], None)
        .unwrap()
        .items[0];
    let p = p.plan.as_ref().unwrap();
    assert_eq!(p.agents.len(), 1);
    assert_eq!(p.new_agent_preset.as_deref(), Some("library/P.yaml"));
}

// ADR-0581 decision 3: nothing changes — no file, no trash folder, no exclude line, no preset, agent or setting, no
//   changed signal, no change number, no wait of an emptying.
#[test]
fn a_delete_preview_changes_nothing() {
    for PlanCase { what, make, paths } in PLAN_CASES {
        let (world, _keep) = make();
        world.put("lib/.git/HEAD", "ref: refs/heads/main\n");
        let registry = &world.port.registry;
        let agents = || {
            let mut agents = registry.attachments();
            agents.sort_by_key(|(id, _)| *id);
            (agents, registry.new_agent_preset())
        };
        let calls = world.svc.count_changes();
        let before = (disk_state(&world), agents(), world.svc.change_number());

        world.svc.plan_delete(paths, None).unwrap();

        let after = (disk_state(&world), agents(), world.svc.change_number());
        assert_eq!(after, before, "{what}");
        assert_eq!(calls.load(Ordering::SeqCst), 0, "{what}: signalled");
        assert!(lock(&world.disk.made).is_empty(), "{what}: a folder made");
        assert_eq!(world.svc.gate.trash().waiting(), 0, "{what}");
    }
}

// ADR-0377 · ADR-0581 decision 2: a generation of before a mount change refuses, as the delete does — which compares it
//   only when a path passed its entrance.
#[test]
fn a_delete_preview_with_a_stale_root_generation_is_refused_as_the_delete_is() {
    let (world, _) = referenced_world();
    let old = world.svc.status().root_generation;
    world
        .svc
        .plan_delete(&["library/lone.md"], Some(old))
        .unwrap();
    world
        .svc
        .add_mount("third", &world.at("third"), true)
        .unwrap();

    let (code, args) = refused(world.svc.plan_delete(&["library/lone.md"], Some(old)));
    assert_eq!(code, ROOT_GENERATION_STALE);
    let deleted = world
        .svc
        .delete(&["library/lone.md"], false, false, None, Some(old));
    assert_eq!(refused(deleted), (code, args));

    let preview = world.svc.plan_delete(&["library"], Some(old)).unwrap();
    assert_eq!(
        failed_code(&preview.items[0].outcome),
        VIRTUAL_ROOT_READ_ONLY
    );
    let deleted = world
        .svc
        .delete(&["library"], false, false, None, Some(old))
        .unwrap();
    assert_eq!(
        failed_code(&deleted.items[0].outcome),
        VIRTUAL_ROOT_READ_ONLY
    );
}

// ADR-0400 decision 6: a mount that cannot be read is looked at once per call, however many of the paths lie in it —
//   each look can last a whole wait — and every one of them answers its refusal.
#[test]
fn a_delete_and_its_preview_look_at_an_unreadable_mount_once_whatever_the_number_of_paths() {
    let (world, _) = referenced_world();
    for (from, to) in [("lib", "lib-away"), ("lib2", "lib2-away")] {
        fs::rename(world.at(from), world.at(to)).unwrap();
    }
    for mount in ["library", "team"] {
        world.svc.refresh(Some(&lp(mount)));
    }
    let paths = [
        "team/b.md",
        "library/a.md",
        "team/c.md",
        "library/lone.md",
        "team/d/e.md",
    ];
    let looks = || {
        let stats = std::mem::take(&mut *lock(&world.probes.stats));
        ["lib", "lib2"].map(|folder| stats.iter().filter(|at| **at == world.at(folder)).count())
    };
    looks();

    let preview = world.svc.plan_delete(&paths, None).unwrap();
    assert_eq!(looks(), [1, 1], "the preview");
    let deleted = world.delete(&paths);
    assert_eq!(looks(), [1, 1], "the delete");

    for (i, path) in paths.iter().enumerate() {
        let foreseen = failure(&preview.items[i].outcome);
        assert_eq!(foreseen.code, LIBRARY_UNAVAILABLE, "{path}");
        assert_eq!(
            foreseen.args["mount"],
            json!(path.split('/').next().unwrap())
        );
        assert_eq!(failure(&deleted.items[i].outcome), foreseen, "{path}");
    }
}

// ADR-0409 decision 2: the preview's digest confirms a detach only while its plan stands — a preset that came to refer
//   meanwhile makes the delete ask again, nothing applied.
#[test]
fn a_detach_with_the_previews_digest_is_asked_again_after_a_change() {
    let (world, _) = referenced_world();
    let digest = world
        .svc
        .plan_delete(&["library/a.md"], None)
        .unwrap()
        .plan
        .plan_digest;
    world.put("lib/R.yaml", &preset("instructions:\n- library/a.md\n"));
    world.svc.refresh(Some(&lp("library")));

    let (code, args) =
        refused(
            world
                .svc
                .delete(&["library/a.md"], true, true, Some(&digest), None),
        );

    assert_eq!(code, DELETE_UNCONFIRMED);
    assert_eq!(
        args["plan"]["presets"],
        json!(["library/P.yaml", "library/Q.yaml", "library/R.yaml"])
    );
    assert!(world.there("lib/a.md"));
    assert!(world.text("lib/P.yaml").contains("library/a.md"));
}

// ADR-0581 decision 3: the disk checks of a preview hold no library lock and no ticket — a delete runs to its end while
//   one waits for a disk that does not answer.
#[test]
fn a_write_does_not_wait_for_a_delete_preview_at_the_disk() {
    let (world, _) = referenced_world();
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *lock(&world.disk.stat_door) = Some((world.at("lib/a.md"), entered_tx, release_rx));
    let preview = on_thread(&world.svc, |svc| svc.plan_delete(&["library/a.md"], None));
    entered.recv_timeout(Duration::from_secs(10)).unwrap();

    done(&world.delete(&["library/lone.md"]).items[0].outcome);

    assert!(!preview.is_finished(), "still at the disk");
    release.send(()).unwrap();
    let preview = preview.join().unwrap().unwrap();
    assert_eq!(preview.items[0].outcome, Outcome::Done(()));
}

// ── restore ──

// ADR-0409 decisions 8 and 9 · G11: the row goes back to its path, missing parents made; the nested root's bundle
//   folder is gone after; the catalog has it again at once.
#[test]
fn a_restore_puts_a_row_back_making_missing_parents_and_the_emptied_bundle_goes() {
    let world = World::new();
    world.put("lib/d/e/f.md", "f");
    world.scan();
    let address = done(&world.delete(&["library/d/e/f.md"]).items[0].outcome);
    // The folders leave the disk and the catalog.
    done(&world.delete(&["library/d"]).items[0].outcome);

    let answer = world.svc.restore(&[address.clone()], false, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/d/e/f.md");
    assert_eq!(world.text("lib/d/e/f.md"), "f");
    assert!(
        !world.there(&format!("lib/.trash/{}", address.bundle)),
        "the bundle folder is gone"
    );
    assert_eq!(world.kind("library/d/e/f.md"), Some(ItemKind::Instruction));
    let folders: Vec<String> = world.svc.with_read(|state| {
        state
            .catalog
            .folders()
            .map(|folder| folder.as_str().to_owned())
            .collect()
    });
    for made in ["library/d", "library/d/e"] {
        assert!(
            folders.iter().any(|folder| folder == made),
            "{made} in {folders:?}"
        );
    }
}

// G11 · M26: a taken name is that row's conflict and nothing is overwritten; keep-both restores it as (2).
#[test]
fn a_taken_name_is_that_rows_conflict_never_overwritten_and_keep_both_restores_it_as_2() {
    let world = World::new();
    world.put("lib/a.md", "old");
    world.put("lib/b.md", "b");
    world.scan();
    let answer = world.delete(&["library/a.md", "library/b.md"]);
    let (a, b) = (
        done(&answer.items[0].outcome),
        done(&answer.items[1].outcome),
    );
    world.put("lib/a.md", "new");

    let answer = world.svc.restore(&[a.clone(), b], false, None).unwrap();

    match &answer.items[0].outcome {
        Outcome::Conflict(reason) => assert_eq!(reason.code, NAME_EXISTS),
        other => panic!("{other:?}"),
    }
    assert_eq!(done(&answer.items[1].outcome), "library/b.md");
    assert_eq!(world.text("lib/a.md"), "new", "never overwritten");
    assert_eq!(world.text(&format!("lib/.trash/{}/a.md", a.bundle)), "old");

    let answer = world.svc.restore(&[a.clone()], true, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/a (2).md");
    assert_eq!(world.text("lib/a (2).md"), "old");
    assert_eq!(world.text("lib/a.md"), "new");
    assert_eq!(world.kind("library/a (2).md"), Some(ItemKind::Instruction));
    assert!(
        !world.there(&format!("lib/.trash/{}", a.bundle)),
        "the last root went: the bundle with it"
    );
}

// ADR-0400 decision 23: the bundle lives in the mount folder, so a row restores into the renamed mount.
#[test]
fn a_restore_after_a_mount_rename_returns_into_the_renamed_mount() {
    let world = World::new();
    world.put("lib2/b.md", "b");
    world.scan();
    let address = done(&world.delete(&["team/b.md"]).items[0].outcome);
    world
        .svc
        .rename_mount("team", "crew", false, None, None)
        .unwrap();

    let row = TrashAddress {
        mount: "crew".to_owned(),
        ..address
    };
    let answer = world.svc.restore(&[row], false, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "crew/b.md");
    assert_eq!(world.text("lib2/b.md"), "b");
}

// ADR-0409 decisions 6 and 8: a path inside a root, an other row, a temp name and a foreign bundle name are never
//   restored.
#[test]
fn rows_inside_a_root_other_rows_temp_names_and_foreign_bundles_are_not_restored() {
    let world = World::new();
    world.put("lib/dir/x.md", "x");
    world.scan();
    let address = done(&world.delete(&["library/dir"]).items[0].outcome);
    let bundle = address.bundle.clone();
    world.put(&format!("lib/.trash/{bundle}/Thumbs.db"), "litter");
    world.put("lib/.trash/Obsidian/dir/x.md", "another app's");
    let row = |bundle: &str, path: &str| TrashAddress {
        mount: "library".to_owned(),
        bundle: bundle.to_owned(),
        path: path.to_owned(),
    };

    let answer = world
        .svc
        .restore(
            &[
                row(&bundle, "dir/x.md"),
                row(&bundle, "Thumbs.db"),
                row(&bundle, "dir.tmp12.3"),
                row("Obsidian", "dir/x.md"),
                row(&bundle, "nope.md"),
            ],
            false,
            None,
        )
        .unwrap();

    let codes: Vec<String> = answer
        .items
        .iter()
        .map(|item| failed_code(&item.outcome))
        .collect();
    assert_eq!(
        codes,
        [
            INSIDE_ROOT,
            NOT_RESTORABLE,
            NOT_RESTORABLE,
            NOT_FOUND,
            NOT_FOUND
        ]
    );
    assert!(world.there(&format!("lib/.trash/{bundle}/dir/x.md")));
    assert!(world.there(&format!("lib/.trash/{bundle}/Thumbs.db")));
    assert!(!world.there("lib/dir"));
}

// ADR-0409 decision 8: a record that failed to publish after the moves — the bundle shows its files and they restore.
#[test]
fn a_bundle_whose_record_failed_to_publish_shows_its_files_and_they_restore() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.disk.fail_record.store(true, Ordering::SeqCst);
    let address = done(&world.delete(&["library/a.md"]).items[0].outcome);
    world.disk.fail_record.store(false, Ordering::SeqCst);
    assert!(!world.there(&format!("lib/.trash/{}/{RECORD_NAME}", address.bundle)));

    let view = world.view();
    let bundles = view.mounts[0].view.as_ref().unwrap();
    assert_eq!(bundles[0].source, RowSource::NoRecord);
    let rows: Vec<(&str, RowKind)> = bundles[0]
        .rows
        .iter()
        .map(|row| (row.path.as_str(), row.kind))
        .collect();
    assert_eq!(rows, [("a.md", RowKind::Found)]);

    let answer = world.svc.restore(&[address.clone()], false, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/a.md");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there(&format!("lib/.trash/{}", address.bundle)));
}

// ADR-0409 decision 8: a bundle read without its record is walked once per call — two of its rows restore in one
//   call, and a row given twice comes back once (the second is not found, not a conflict with the first).
#[test]
fn rows_of_a_bundle_without_a_record_restore_together_and_a_repeated_row_once() {
    let world = World::new();
    for name in ["a", "b", "c"] {
        world.put(&format!("lib/{name}.md"), name);
    }
    world.scan();
    world.disk.fail_record.store(true, Ordering::SeqCst);
    let answer = world.delete(&["library/a.md", "library/b.md", "library/c.md"]);
    world.disk.fail_record.store(false, Ordering::SeqCst);
    let (a, b) = (
        done(&answer.items[0].outcome),
        done(&answer.items[1].outcome),
    );

    let answer = world
        .svc
        .restore(&[a.clone(), b, a.clone()], false, None)
        .unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/a.md");
    assert_eq!(done(&answer.items[1].outcome), "library/b.md");
    assert_eq!(failed_code(&answer.items[2].outcome), NOT_FOUND);
    assert_eq!(
        world.text(&format!("lib/.trash/{}/c.md", a.bundle)),
        "c",
        "the bundle keeps its other row"
    );
}

// ADR-0409 decision 8: a bundle whose check fails with an IO error is no absence — the view names it with the error
//   and its restore fails with it, the row left where it is.
#[test]
fn a_bundle_whose_check_fails_is_named_in_the_view_and_its_restore_fails_not_not_found() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let address = done(&world.delete(&["library/a.md"]).items[0].outcome);
    *lock(&world.disk.fail_stat) = Some(world.at(&format!("lib/.trash/{}", address.bundle)));

    let view = world.view();
    let answer = world.svc.restore(&[address.clone()], false, None).unwrap();

    let bundles = view.mounts[0].view.as_ref().unwrap();
    assert_eq!(bundles[0].id.as_str(), address.bundle);
    assert_eq!(bundles[0].source, RowSource::Unchecked);
    assert!(bundles[0]
        .trouble
        .as_deref()
        .is_some_and(|why| why.contains("injected")));
    assert_eq!(failed_code(&answer.items[0].outcome), LIBRARY_READ_FAILED);
    assert_eq!(
        world.text(&format!("lib/.trash/{}/a.md", address.bundle)),
        "a"
    );
}

// ── foreign content and links (real disk) ──

// ADR-0409 decision 6: another app's files, a loose file, a link and a badly named folder in .trash are absent from the
//   view, refused by address and survive a delete beside them.
#[test]
fn foreign_content_in_the_trash_is_not_listed_not_restored_and_survives() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("keep/a.md", "kept");
    world.put("lib/.trash/notes.txt", "loose");
    world.put("lib/.trash/Obsidian/page.md", "another app's");
    world.put("lib/.trash/20261399T000000Z-000003/z.md", "badly named");
    world.link("keep", "lib/.trash/20261125T000000Z-000002");
    world.scan();

    let address = done(&world.delete(&["library/a.md"]).items[0].outcome);

    let view = world.view();
    let ids: Vec<&str> = view.mounts[0]
        .view
        .as_ref()
        .unwrap()
        .iter()
        .map(|bundle| bundle.id.as_str())
        .collect();
    assert_eq!(ids, [address.bundle.as_str()]);
    let row = |bundle: &str, path: &str| TrashAddress {
        mount: "library".to_owned(),
        bundle: bundle.to_owned(),
        path: path.to_owned(),
    };
    let answer = world
        .svc
        .restore(
            &[
                row("20261125T000000Z-000002", "a.md"),
                row("Obsidian", "page.md"),
                row("20261399T000000Z-000003", "z.md"),
            ],
            false,
            None,
        )
        .unwrap();
    for item in &answer.items {
        assert_eq!(failed_code(&item.outcome), NOT_FOUND, "{:?}", item.row);
    }
    for rel in [
        "lib/.trash/notes.txt",
        "lib/.trash/Obsidian/page.md",
        "lib/.trash/20261399T000000Z-000003/z.md",
        "keep/a.md",
    ] {
        assert!(world.there(rel), "{rel}");
    }
    assert!(
        fs::symlink_metadata(world.at("lib/.trash/20261125T000000Z-000002"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        !world.there("lib/a.md"),
        "nothing came back through the link"
    );
}

// ADR-0365 · ADR-0409 decision 9 — link safety (2): a link two folders down inside a deleted folder is moved with it,
//   viewed inside its one row and restored as a link; what it points at is untouched.
#[test]
fn a_link_inside_a_deleted_folder_moves_and_restores_as_a_link() {
    let world = World::new();
    world.put("lib/d/x/note.md", "n");
    world.put("keep/z.md", "kept");
    world.link("keep", "lib/d/x/y");
    world.scan();

    let address = done(&world.delete(&["library/d"]).items[0].outcome);
    lock(&world.links).push(world.at(&format!("lib/.trash/{}/d/x/y", address.bundle)));

    let view = world.view();
    let bundles = view.mounts[0].view.as_ref().unwrap();
    let rows: Vec<&str> = bundles[0]
        .rows
        .iter()
        .map(|row| row.path.as_str())
        .collect();
    assert_eq!(rows, ["d"]);
    let answer = world.svc.restore(&[address], false, None).unwrap();
    done(&answer.items[0].outcome);
    assert!(fs::symlink_metadata(world.at("lib/d/x/y"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(world.text("keep/z.md"), "kept");
    assert_eq!(fs::read_dir(world.at("keep")).unwrap().count(), 1);
}

// Link safety (3): a bundle folder replaced by a link is foreign — not viewed, not restored through.
#[test]
fn a_bundle_folder_replaced_by_a_link_is_not_viewed_or_restored_through() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("keep/a.md", "kept");
    world.scan();
    let address = done(&world.delete(&["library/a.md"]).items[0].outcome);
    let bundle = format!("lib/.trash/{}", address.bundle);
    fs::remove_dir_all(world.at(&bundle)).unwrap();
    world.link("keep", &bundle);

    let view = world.view();
    assert!(view.mounts[0].view.as_ref().unwrap().is_empty());
    let answer = world.svc.restore(&[address], false, None).unwrap();

    assert_eq!(failed_code(&answer.items[0].outcome), NOT_FOUND);
    assert_eq!(world.text("keep/a.md"), "kept");
    assert!(!world.there("lib/a.md"));
}

// Link safety (4) · ADR-0409 decision 5: .trash itself a link — the delete refuses, the view names the mount, nothing is
//   restored, and nothing lands behind the link.
#[test]
fn a_trash_folder_that_is_a_link_refuses_the_delete_and_the_restore_and_the_view_names_it() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("keep/20261123T081500Z-a1b2c3/a.md", "kept");
    world.link("keep", "lib/.trash");
    world.scan();

    let answer = world.delete(&["library/a.md"]);

    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(world.text("lib/a.md"), "a");
    let view = world.view();
    assert_eq!(
        view.mounts[0].view.as_ref().unwrap_err().code,
        TRASH_UNUSABLE
    );
    let row = TrashAddress {
        mount: "library".to_owned(),
        bundle: "20261123T081500Z-a1b2c3".to_owned(),
        path: "a.md".to_owned(),
    };
    let answer = world.svc.restore(&[row], false, None).unwrap();
    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(world.text("keep/20261123T081500Z-a1b2c3/a.md"), "kept");
    assert_eq!(
        fs::read_dir(world.at("keep")).unwrap().count(),
        1,
        "nothing made behind the link"
    );
}

// ADR-0365 · ADR-0409 decision 9 — link safety: a folder on the way back that is a link now is never restored
//   through — the row answers path-through-link and stays in its bundle.
#[test]
fn a_restore_whose_destination_folder_is_a_link_writes_nothing_behind_it() {
    let world = World::new();
    world.put("lib/d/f.md", "f");
    world.put("keep/k.md", "kept");
    world.scan();
    let address = done(&world.delete(&["library/d/f.md"]).items[0].outcome);
    fs::remove_dir(world.at("lib/d")).unwrap();
    world.link("keep", "lib/d");

    let answer = world.svc.restore(&[address.clone()], false, None).unwrap();

    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    assert_eq!(
        fs::read_dir(world.at("keep")).unwrap().count(),
        1,
        "nothing written behind the link"
    );
    assert_eq!(
        world.text(&format!("lib/.trash/{}/d/f.md", address.bundle)),
        "f"
    );
}

// Link safety (3): a link between the bundle and a row — a root of the record or not — refuses the row
//   path-through-link; what the link points at is untouched.
#[test]
fn a_link_between_the_bundle_and_a_row_refuses_the_restore_and_leaves_its_target() {
    let world = World::new();
    world.put("lib/d/x.md", "x");
    world.put("keep/x.md", "kept");
    world.put("keep/y.md", "kept too");
    world.scan();
    let address = done(&world.delete(&["library/d/x.md"]).items[0].outcome);
    let folder = format!("lib/.trash/{}/d", address.bundle);
    fs::remove_dir_all(world.at(&folder)).unwrap();
    world.link("keep", &folder);
    let other = TrashAddress {
        path: "d/y.md".to_owned(),
        ..address.clone()
    };

    let answer = world.svc.restore(&[address, other], false, None).unwrap();

    for item in &answer.items {
        assert_eq!(
            failed_code(&item.outcome),
            PATH_THROUGH_LINK,
            "{:?}",
            item.row
        );
    }
    assert_eq!(world.text("keep/x.md"), "kept");
    assert_eq!(world.text("keep/y.md"), "kept too");
    assert!(!world.there("lib/d/x.md") && !world.there("lib/d/y.md"));
}

// ADR-0409 M15: the view reads each mount on a bounded job — a mount that does not answer is named, the others listed.
#[test]
fn a_mount_whose_trash_does_not_answer_is_named_and_the_others_are_viewed() {
    let world = World::make(Vec::new(), Duration::from_millis(300));
    world.put("lib/a.md", "a");
    world.scan();
    done(&world.delete(&["library/a.md"]).items[0].outcome);
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *lock(&world.disk.stat_door) = Some((world.at("lib2"), entered_tx, release_rx));

    let view = world.view();

    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(view.mounts[0].view.as_ref().unwrap().len(), 1);
    let team = view.mounts[1].view.as_ref().unwrap_err();
    assert_eq!(team.code, LIBRARY_UNAVAILABLE);
    assert_eq!(team.args["mount"], json!("team"));
    release.send(()).unwrap();
}
// ── move and rename ──

fn conflict_code<T: std::fmt::Debug>(outcome: &Outcome<T>) -> String {
    match outcome {
        Outcome::Conflict(reason) => reason.code.clone(),
        other => panic!("not a conflict: {other:?}"),
    }
}

fn pairs(answer: &MoveAnswer) -> Vec<(&str, &str)> {
    answer
        .mapping
        .iter()
        .map(|(old, new, _)| (old.as_str(), new.as_str()))
        .collect()
}

// ADR-0409 M3: a rename to SKILL.md makes the folder a skill and the file its SKILL.md at once, and the rename back
//   makes them a plain folder and an instruction — no refresh in between.
#[test]
fn a_rename_to_skill_md_and_back_changes_the_kinds_without_a_refresh() {
    let world = World::new();
    world.put(
        "lib/s/x.md",
        "---\nname: named\ndescription: d\n---\nbody\n",
    );
    world.scan();
    assert_eq!(world.kind("library/s"), None);

    let answer = world.rename("library/s/x.md", "SKILL.md");

    assert_eq!(done(&answer.items[0].outcome).to, "library/s/SKILL.md");
    assert_eq!(world.kind("library/s"), Some(ItemKind::Skill));
    assert_eq!(world.kind("library/s/SKILL.md"), Some(ItemKind::SkillFile));
    assert_eq!(world.kind("library/s/x.md"), None);
    assert_eq!(world.skill("library/s").0, "named");

    let answer = world.rename("library/s/SKILL.md", "x.md");

    assert_eq!(done(&answer.items[0].outcome).to, "library/s/x.md");
    assert_eq!(world.kind("library/s"), None, "no skill any more");
    assert_eq!(world.kind("library/s/x.md"), Some(ItemKind::Instruction));
    assert_eq!(world.kind("library/s/SKILL.md"), None);
}

// ADR-0409 M3: a SKILL.md moved from a mount's top (an instruction there) into a folder makes the folder a skill;
//   moved back out it is an instruction again and the folder no skill.
#[test]
fn a_skill_md_moved_into_a_folder_and_out_again_changes_the_kinds_without_a_refresh() {
    let world = World::new();
    world.put("lib/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/f/keep.md", "k");
    world.scan();
    assert_eq!(world.kind("library/SKILL.md"), Some(ItemKind::Instruction));

    done(&world.mv(&["library/SKILL.md"], "library/f", None).items[0].outcome);

    assert_eq!(world.kind("library/f"), Some(ItemKind::Skill));
    assert_eq!(world.kind("library/f/SKILL.md"), Some(ItemKind::SkillFile));
    assert_eq!(world.kind("library/SKILL.md"), None);

    done(&world.mv(&["library/f/SKILL.md"], "library", None).items[0].outcome);

    assert_eq!(world.kind("library/f"), None);
    assert_eq!(world.kind("library/SKILL.md"), Some(ItemKind::Instruction));
    assert_eq!(world.kind("library/f/keep.md"), Some(ItemKind::Instruction));
}

// ── hook folders (ADR-0420) ──

const HOOK: &str = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "x"}]}]}}"#;

// ADR-0420: a rename to hooks.json makes the folder a hook and the file its hooks.json at once; the rename back
//   makes it a plain folder again — no refresh in between.
#[test]
fn a_rename_to_hooks_json_and_back_changes_the_kinds_without_a_refresh() {
    let world = World::new();
    world.put("lib/h/x.json", HOOK);
    world.scan();
    assert_eq!(world.kind("library/h"), None);

    done(&world.rename("library/h/x.json", "hooks.json").items[0].outcome);

    assert_eq!(world.kind("library/h"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/h/hooks.json"), Some(ItemKind::HookFile));

    done(&world.rename("library/h/hooks.json", "x.json").items[0].outcome);

    assert_eq!(world.kind("library/h"), None);
    assert_eq!(world.kind("library/h/hooks.json"), None);
    assert_eq!(world.kind("library/h/x.json"), None);
}

// ADR-0420: the folder-level rule without a refresh — a SKILL.md arriving in a hook folder makes it a skill (its
//   hooks.json no item), leaving it gives the hook back; the hooks.json deleted leaves no folder item.
#[test]
fn a_skill_md_in_a_hook_folder_takes_precedence_and_its_leaving_gives_the_hook_back() {
    let world = World::new();
    world.put("lib/h/hooks.json", HOOK);
    world.put("lib/h/x.md", "---\nname: h\ndescription: d\n---\n");
    world.scan();
    assert_eq!(world.kind("library/h"), Some(ItemKind::Hook));

    done(&world.rename("library/h/x.md", "SKILL.md").items[0].outcome);

    assert_eq!(world.kind("library/h"), Some(ItemKind::Skill));
    assert_eq!(world.kind("library/h/SKILL.md"), Some(ItemKind::SkillFile));
    assert_eq!(world.kind("library/h/hooks.json"), None);

    done(&world.rename("library/h/SKILL.md", "x.md").items[0].outcome);

    assert_eq!(world.kind("library/h"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/h/hooks.json"), Some(ItemKind::HookFile));
    assert_eq!(world.kind("library/h/x.md"), Some(ItemKind::Instruction));

    done(&world.delete(&["library/h/hooks.json"]).items[0].outcome);

    assert_eq!(world.kind("library/h"), None, "no hook any more");
    assert_eq!(world.kind("library/h/x.md"), Some(ItemKind::Instruction));
}

// ADR-0420: a referenced hook folder renamed keeps its kind and its hooks.json, and the preset lists the new path;
//   a move into itself is refused; deleted and restored, it is a hook again.
#[test]
fn a_referenced_hook_folder_renamed_keeps_its_kind_and_its_reference_follows() {
    let world = World::new();
    world.put("lib/hooks/h/hooks.json", HOOK);
    world.put("lib/hooks/h/sub/run.js", "js");
    world.put("lib/P.yaml", &preset("hooks:\n- library/hooks/h\n"));
    world.scan();

    let answer = world.rename("library/hooks/h", "g");

    assert_eq!(pairs(&answer), [("library/hooks/h", "library/hooks/g")]);
    assert_eq!(world.kind("library/hooks/g"), Some(ItemKind::Hook));
    assert_eq!(
        world.kind("library/hooks/g/hooks.json"),
        Some(ItemKind::HookFile)
    );
    assert_eq!(world.kind("library/hooks/h"), None);
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line == "- library/hooks/g"), "{p}");
    assert_eq!(world.listing("library/hooks/g"), ["library/P.yaml"]);

    let answer = world.mv(&["library/hooks/g"], "library/hooks/g/sub", None);
    assert_eq!(failed_code(&answer.items[0].outcome), INTO_ITSELF);
    assert!(world.there("lib/hooks/g/hooks.json"));

    world.put("lib/x/H/hooks.json", HOOK);
    world.scan();
    let address = done(&world.delete(&["library/x/H"]).items[0].outcome);
    assert_eq!(world.kind("library/x/H"), None);
    let answer = world.svc.restore(&[address], false, None).unwrap();
    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/x/H"), Some(ItemKind::Hook));
}

// ADR-0420: a merge that takes a hook's hooks.json along makes the destination the hook, so its references follow
//   the exact pair. ADR-0420 decision 14: merged into a folder holding a SKILL.md the destination is a skill and
//   the hook folder would go — it asks first (hook-unconfirmed, nothing moved); yes + detach_refs + the digest moves
//   it and drops the line.
#[test]
fn a_merged_hook_folder_takes_its_references_where_its_hooks_json_made_a_hook_and_asks_where_it_would_not(
) {
    let world = World::new();
    world.put("lib/a/H/hooks.json", HOOK);
    world.put("lib/a/H/run.js", "a");
    world.put("lib/t/H/other.md", "o");
    world.put("lib/b/H/hooks.json", HOOK);
    world.put("lib/s/H/SKILL.md", "---\nname: H\ndescription: d\n---\n");
    world.put(
        "lib/P.yaml",
        &preset("hooks:\n- library/a/H\n- library/b/H\n"),
    );
    world.scan();

    let answer = world.mv(&["library/a/H"], "library/t", Some(OnConflict::Skip));

    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/t/H"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/a/H"), None);
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line == "- library/t/H"), "{p}");

    let skip = Some(OnConflict::Skip);
    let (code, args) = refused(world.svc.move_items(
        &["library/b/H"],
        "library/s",
        skip,
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/b/H/hooks.json") && !world.there("lib/s/H/hooks.json"));

    let answer = world
        .svc
        .move_items(
            &["library/b/H"],
            "library/s",
            skip,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/s/H"), Some(ItemKind::Skill));
    assert_eq!(world.kind("library/s/H/hooks.json"), None);
    assert!(!world.there("lib/b/H"));
    assert_eq!(answer.detached, ["library/b/H/hooks.json"]);
    assert_eq!(answer.detached_exact, ["library/b/H"]);
    let p = world.text("lib/P.yaml");
    assert!(!p.contains("library/b/H"), "{p}");
    assert!(p.lines().any(|line| line == "- library/t/H"), "{p}");
}

// ADR-0420: a hooks.json that arrives in a skill folder one file at a time — copied, restored, read by a list or a
//   refresh of that one path — leaves the folder a skill: the folder's own listing holds a SKILL.md, so the file is
//   no item. Alone in its folder, restored or listed, it makes the hook.
#[test]
fn a_hooks_json_copied_restored_or_listed_into_a_skill_folder_leaves_it_a_skill() {
    let world = World::new();
    let skill = "---\nname: s\ndescription: d\n---\n";
    world.put("lib/s/SKILL.md", skill);
    world.put("lib/hooks/h/hooks.json", HOOK);
    world.put("lib/r/SKILL.md", skill);
    world.put("lib/r/hooks.json", HOOK);
    world.put("lib/l/SKILL.md", skill);
    world.scan();
    let skill_only = |folder: &str| {
        assert_eq!(world.kind(folder), Some(ItemKind::Skill), "{folder}");
        let file = |name: &str| world.kind(&format!("{folder}/{name}"));
        assert_eq!(file("SKILL.md"), Some(ItemKind::SkillFile), "{folder}");
        assert_eq!(file("hooks.json"), None, "{folder}");
    };

    world.cp(&["library/hooks/h/hooks.json"], "library/s", None);
    assert!(world.there("lib/s/hooks.json"));
    skill_only("library/s");

    let address = done(&world.delete(&["library/r/hooks.json"]).items[0].outcome);
    let answer = world.svc.restore(&[address], false, None).unwrap();
    done(&answer.items[0].outcome);
    assert!(world.there("lib/r/hooks.json"));
    skill_only("library/r");

    world.put("lib/l/hooks.json", HOOK);
    let _ = world.svc.list(Some(&lp("library/l/hooks.json")));
    skill_only("library/l");
    let report = world.svc.refresh(Some(&lp("library/l/hooks.json")));
    assert!(report.errors.is_empty(), "{report:?}");
    skill_only("library/l");

    world.put("lib/p/hooks.json", HOOK);
    world.svc.refresh(Some(&lp("library/p")));
    let address = done(&world.delete(&["library/p/hooks.json"]).items[0].outcome);
    assert_eq!(world.kind("library/p"), None);
    let answer = world.svc.restore(&[address], false, None).unwrap();
    done(&answer.items[0].outcome);
    assert_eq!(world.kind("library/p"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/p/hooks.json"), Some(ItemKind::HookFile));
    world.put("lib/n/hooks.json", HOOK);
    let _ = world.svc.list(Some(&lp("library/n/hooks.json")));
    assert_eq!(world.kind("library/n"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/n/hooks.json"), Some(ItemKind::HookFile));
}

// ADR-0420: a SKILL.md that arrives in a hook folder one file at a time — copied, restored, read by a list of that
//   one path — makes the folder a skill, and the hooks.json item goes with the hook.
#[test]
fn a_skill_md_copied_restored_or_listed_into_a_hook_folder_makes_a_skill_without_its_hook_file() {
    let world = World::new();
    let skill = "---\nname: s\ndescription: d\n---\n";
    world.put("lib/c/hooks.json", HOOK);
    world.put("lib/skills/x/SKILL.md", skill);
    world.put("lib/r/hooks.json", HOOK);
    world.put("lib/r/SKILL.md", skill);
    world.put("lib/l/hooks.json", HOOK);
    world.scan();
    let skill_only = |folder: &str| {
        assert_eq!(world.kind(folder), Some(ItemKind::Skill), "{folder}");
        let file = |name: &str| world.kind(&format!("{folder}/{name}"));
        assert_eq!(file("SKILL.md"), Some(ItemKind::SkillFile), "{folder}");
        assert_eq!(file("hooks.json"), None, "{folder}");
    };

    world.cp(&["library/skills/x/SKILL.md"], "library/c", None);
    assert!(world.there("lib/c/SKILL.md"));
    skill_only("library/c");

    let address = done(&world.delete(&["library/r/SKILL.md"]).items[0].outcome);
    assert_eq!(world.kind("library/r"), Some(ItemKind::Hook));
    assert_eq!(world.kind("library/r/hooks.json"), Some(ItemKind::HookFile));
    let answer = world.svc.restore(&[address], false, None).unwrap();
    done(&answer.items[0].outcome);
    skill_only("library/r");

    world.put("lib/l/SKILL.md", skill);
    let _ = world.svc.list(Some(&lp("library/l/SKILL.md")));
    skill_only("library/l");
}

// ADR-0420: a misshapen hook keeps its refusal through a rename or a move of a folder above it, naming the path it
//   is at now (it is re-keyed, not re-read).
#[test]
fn a_misshapen_hook_moved_with_a_folder_above_it_names_its_new_path() {
    let world = World::new();
    world.put("lib/a/h/hooks.json", r#"{"hooks": []}"#);
    world.put("lib/t/keep.md", "k");
    world.scan();
    let refusal = |folder: &str| {
        let rows = world.svc.list(Some(&lp(folder))).unwrap().rows;
        let row = rows
            .iter()
            .find(|row| row.kind == ItemKind::Hook)
            .expect("the hook");
        let reason = row.state.clone().expect("refused");
        assert_eq!(reason.code, HOOK_SHAPE_INVALID);
        (row.path.clone(), reason.args["path"].clone())
    };
    assert_eq!(
        refusal("library/a"),
        ("library/a/h".to_owned(), json!("library/a/h"))
    );

    done(&world.rename("library/a", "b").items[0].outcome);
    assert_eq!(
        refusal("library/b"),
        ("library/b/h".to_owned(), json!("library/b/h"))
    );

    done(&world.mv(&["library/b"], "library/t", None).items[0].outcome);
    assert_eq!(
        refusal("library/t/b"),
        ("library/t/b/h".to_owned(), json!("library/t/b/h"))
    );
}

// ADR-0420 decision 14 · ADR-0339 M110: a referenced hook's hooks.json moved out of it — into its own subfolder too —
//   asks first with its own code and the plan; detach_refs without yes is no yes, nor is a digest of another plan;
//   yes + detach_refs + the digest moves it and drops the preset line naming the folder, no agent step. A rename away
//   from hooks.json asks too — to SKILL.md as well (the folder becomes a skill, no hook) — and plain yes keeps the
//   reference.
#[test]
fn a_hooks_json_leaving_its_referenced_hook_asks_hook_unconfirmed_and_detaches_only_with_the_digest(
) {
    let world = World::new();
    world.put("lib/h/hooks.json", HOOK);
    world.put("lib/h/sub/run.js", "js");
    world.put("lib/P.yaml", &preset("hooks:\n- library/h\n"));
    world.scan();
    let to_sub = |yes: bool, detach: bool, digest: Option<&str>| {
        world.svc.move_items(
            &["library/h/hooks.json"],
            "library/h/sub",
            None,
            yes,
            detach,
            digest,
            None,
        )
    };

    let (code, args) = refused(to_sub(false, false, None));
    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    let (code, _) = refused(to_sub(false, true, Some(&digest_of(&args))));
    assert_eq!(code, HOOK_UNCONFIRMED, "detach_refs without yes is no yes");
    let (code, _) = refused(to_sub(true, true, Some("not-the-plans-digest")));
    assert_eq!(
        code, HOOK_UNCONFIRMED,
        "detach_refs needs the plan's digest"
    );
    assert!(world.there("lib/h/hooks.json"));

    let answer = to_sub(true, true, Some(&digest_of(&args))).unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.detached, ["library/h/hooks.json"]);
    assert_eq!(answer.detached_exact, ["library/h"]);
    assert!(!world.text("lib/P.yaml").contains("library/h"));
    assert!(lock(&world.port.renamed).is_empty(), "no agent step");
    assert_eq!(world.kind("library/h"), None);
    assert_eq!(world.kind("library/h/sub"), Some(ItemKind::Hook));

    for name in ["notes.json", "SKILL.md"] {
        let world = World::new();
        world.put("lib/h/hooks.json", HOOK);
        world.put("lib/P.yaml", &preset("hooks:\n- library/h\n"));
        world.scan();
        let (code, _) =
            refused(
                world
                    .svc
                    .rename("library/h/hooks.json", name, false, false, None, None),
            );
        assert_eq!(code, HOOK_UNCONFIRMED, "a rename to {name} asks too");
        let before = world.text("lib/P.yaml");

        let answer = world
            .svc
            .rename("library/h/hooks.json", name, true, false, None, None)
            .unwrap();

        done(&answer.items[0].outcome);
        assert_eq!(
            world.text("lib/P.yaml"),
            before,
            "plain yes keeps the reference"
        );
        assert_ne!(world.kind("library/h"), Some(ItemKind::Hook), "{name}");
    }
}

// ADR-0420 decision 14: one call answers one code — hook-unconfirmed only when every referenced lone marker is a
//   hook's; a referenced skill among them makes it skill-unconfirmed. The plan names the presets of both.
#[test]
fn a_call_taking_a_skill_md_and_a_hooks_json_is_hook_unconfirmed_only_when_only_the_hook_is_referenced(
) {
    let ask = |skill_referenced: bool| {
        let world = World::new();
        world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
        world.put("lib/h/hooks.json", HOOK);
        world.put("lib/d/keep.md", "k");
        world.put("lib/P.yaml", &preset("hooks:\n- library/h\n"));
        if skill_referenced {
            world.put("lib/Q.yaml", &preset("skills:\n- library/s\n"));
        }
        world.scan();
        let paths = ["library/s/SKILL.md", "library/h/hooks.json"];
        let asked =
            refused(
                world
                    .svc
                    .move_items(&paths, "library/d", None, false, false, None, None),
            );
        assert!(world.there("lib/s/SKILL.md") && world.there("lib/h/hooks.json"));
        asked
    };

    let (code, args) = ask(false);
    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));

    let (code, args) = ask(true);
    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(
        args["plan"]["presets"],
        json!(["library/P.yaml", "library/Q.yaml"])
    );
}

// ADR-0420 decision 14 · ADR-0415 decision 2: a merge that would take a referenced hook's hooks.json while an entry
//   of its folder stays behind asks first (hook-unconfirmed, nothing moved); plain yes moves it and keeps the
//   reference; yes + detach_refs + the digest moves it and drops the line.
#[test]
fn a_merge_leaving_a_referenced_hook_without_its_hooks_json_asks_first() {
    let setup = || {
        let world = World::new();
        world.put("lib/a/H/hooks.json", HOOK);
        world.put("lib/a/H/run.js", "mine");
        world.put("lib/t/H/run.js", "theirs");
        world.put("lib/P.yaml", &preset("hooks:\n- library/a/H\n"));
        world.scan();
        world
    };
    let skip = Some(OnConflict::Skip);
    let ask = |world: &World| {
        refused(world.svc.move_items(
            &["library/a/H"],
            "library/t",
            skip,
            false,
            false,
            None,
            None,
        ))
    };
    let world = setup();

    let (code, args) = ask(&world);

    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/a/H/hooks.json") && !world.there("lib/t/H/hooks.json"));
    let before = world.text("lib/P.yaml");

    let answer = world
        .svc
        .move_items(&["library/a/H"], "library/t", skip, true, false, None, None)
        .unwrap();

    let moved = done(&answer.items[0].outcome);
    let left: Vec<(&str, &str)> = moved
        .left
        .iter()
        .map(|(at, why)| (at.as_str(), why.code.as_str()))
        .collect();
    assert_eq!(left, [("library/a/H/run.js", NAME_EXISTS)]);
    assert!(world.there("lib/t/H/hooks.json") && world.there("lib/a/H/run.js"));
    assert_eq!(
        world.text("lib/P.yaml"),
        before,
        "plain yes keeps the reference"
    );
    assert_eq!(world.kind("library/a/H"), None);
    assert_eq!(world.kind("library/t/H"), Some(ItemKind::Hook));

    let world = setup();
    let (_, args) = ask(&world);

    let answer = world
        .svc
        .move_items(
            &["library/a/H"],
            "library/t",
            skip,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.detached, ["library/a/H/hooks.json"]);
    assert_eq!(answer.detached_exact, ["library/a/H"]);
    assert_eq!(answer.written, ["library/P.yaml"]);
    assert!(!world.text("lib/P.yaml").contains("library/a/H"));
}

// ADR-0420 decision 14 · ADR-0415 decision 3: a merge moves a hook's hooks.json last — when an earlier item of the
//   call made an entry stay behind that the judgement did not plan (no ask), the hooks.json stays too (left
//   hook-unconfirmed) and the hook keeps its references.
#[test]
fn a_merge_keeps_a_hooks_json_whose_folder_an_earlier_item_left_holding_an_entry() {
    let world = World::new();
    world.put("lib/a/H/x.md", "a");
    world.put("lib/b/H/hooks.json", HOOK);
    world.put("lib/b/H/x.md", "b");
    world.put("lib/t/keep.md", "k");
    world.put("lib/P.yaml", &preset("hooks:\n- library/b/H\n"));
    world.scan();
    let before = world.text("lib/P.yaml");

    let answer = world.mv(
        &["library/a/H", "library/b/H"],
        "library/t",
        Some(OnConflict::Skip),
    );

    assert_eq!(done(&answer.items[0].outcome).to, "library/t/H");
    let moved = done(&answer.items[1].outcome);
    let left: Vec<(&str, &str)> = moved
        .left
        .iter()
        .map(|(at, why)| (at.as_str(), why.code.as_str()))
        .collect();
    assert_eq!(
        left,
        [
            ("library/b/H/x.md", NAME_EXISTS),
            ("library/b/H/hooks.json", HOOK_UNCONFIRMED)
        ]
    );
    assert!(world.there("lib/b/H/hooks.json") && !world.there("lib/t/H/hooks.json"));
    assert_eq!(world.kind("library/b/H"), Some(ItemKind::Hook));
    assert_eq!(world.text("lib/P.yaml"), before);
}

// ADR-0409 M3: a skill without `name:` takes its folder's name — re-keying alone would keep the old one; its
//   SKILL.md is re-read in the hold, for the skill folder renamed and for it moved to a keep-both name.
#[test]
fn a_skill_folder_without_a_name_renamed_or_moved_shows_its_new_name_and_folder_at_once() {
    let world = World::new();
    world.put("lib/up/s/SKILL.md", "---\ndescription: d\n---\nbody\n");
    world.put("lib/d/t", "a file of the skill's name");
    world.scan();
    assert_eq!(
        world.skill("library/up/s"),
        ("s".to_owned(), "s".to_owned())
    );

    done(&world.rename("library/up/s", "t").items[0].outcome);

    assert_eq!(world.kind("library/up/s"), None);
    assert_eq!(
        world.skill("library/up/t"),
        ("t".to_owned(), "t".to_owned())
    );
    assert_eq!(
        world.kind("library/up/t/SKILL.md"),
        Some(ItemKind::SkillFile)
    );

    let answer = world.mv(&["library/up/t"], "library/d", Some(OnConflict::KeepBoth));

    assert_eq!(pairs(&answer), [("library/up/t", "library/d/t (2)")]);
    assert_eq!(
        world.skill("library/d/t (2)"),
        ("t (2)".to_owned(), "t (2)".to_owned())
    );
    assert_eq!(world.kind("library/up/t"), None);
}

// ADR-0409 (P5): a taken name without on_conflict is that item's conflict and nothing is replaced; a child given
//   with its folder is skipped; a move into the folder it is in is skipped; into itself is refused.
#[test]
fn a_move_answers_per_item_by_the_explorer_rules() {
    let world = World::new();
    world.put("lib/a.md", "mine");
    world.put("lib/d/b.md", "b");
    world.put("lib/d/e/c.md", "c");
    world.put("lib/t/a.md", "theirs");
    world.scan();

    let answer = world.mv(
        &["library/a.md", "library/d", "library/d/b.md"],
        "library/t",
        None,
    );

    assert_eq!(conflict_code(&answer.items[0].outcome), NAME_EXISTS);
    assert_eq!(world.text("lib/a.md"), "mine");
    assert_eq!(world.text("lib/t/a.md"), "theirs", "nothing replaced");
    assert_eq!(done(&answer.items[1].outcome).to, "library/t/d");
    assert_eq!(
        answer.items[2].outcome,
        Outcome::Skipped(Skip::Inside("library/d".to_owned()))
    );
    assert_eq!(world.text("lib/t/d/e/c.md"), "c");
    assert_eq!(
        world.kind("library/t/d/e/c.md"),
        Some(ItemKind::Instruction)
    );
    assert_eq!(world.kind("library/d/b.md"), None);

    let answer = world.mv(&["library/t/d"], "library/t", None);
    assert_eq!(answer.items[0].outcome, Outcome::Skipped(Skip::InPlace));

    let answer = world.mv(&["library/t", "library/t/d"], "library/t/d/e", None);
    assert_eq!(failed_code(&answer.items[0].outcome), INTO_ITSELF);
    assert_eq!(
        answer.items[1].outcome,
        Outcome::Skipped(Skip::Inside("library/t".to_owned()))
    );
    let answer = world.mv(&["library/t/d"], "library/t/d/e", None);
    assert_eq!(failed_code(&answer.items[0].outcome), INTO_ITSELF);
    assert!(world.there("lib/t/d/e/c.md"));
}

// ADR-0339 decision 1 · ADR-0409 decision 8: skip leaves both, keep both takes `name (2)`, overwrite puts the old
//   entry in the destination mount's trash with its record, the bundle row in the view.
#[test]
fn on_conflict_skip_keep_both_and_overwrite_answer_a_taken_name() {
    let world = World::new();
    world.put("lib/a.md", "first");
    world.put("lib/b/a.md", "second");
    world.put("lib/t/a.md", "old");
    world.scan();

    let answer = world.mv(&["library/a.md"], "library/t", Some(OnConflict::Skip));
    assert_eq!(
        answer.items[0].outcome,
        Outcome::Skipped(Skip::Taken("library/t/a.md".to_owned()))
    );
    assert_eq!(world.text("lib/a.md"), "first");

    let answer = world.mv(&["library/a.md"], "library/t", Some(OnConflict::KeepBoth));
    assert_eq!(done(&answer.items[0].outcome).to, "library/t/a (2).md");
    assert_eq!(world.text("lib/t/a (2).md"), "first");
    assert_eq!(world.text("lib/t/a.md"), "old");
    assert_eq!(
        world.kind("library/t/a (2).md"),
        Some(ItemKind::Instruction)
    );

    let answer = world.mv(
        &["library/b/a.md"],
        "library/t",
        Some(OnConflict::Overwrite),
    );

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.to, "library/t/a.md");
    assert_eq!(world.text("lib/t/a.md"), "second");
    assert!(!world.there("lib/b/a.md"));
    let row = &moved.trashed[0];
    assert_eq!(
        (row.mount.as_str(), row.path.as_str()),
        ("library", "t/a.md")
    );
    assert_eq!(
        world.text(&format!("lib/.trash/{}/t/a.md", row.bundle)),
        "old"
    );
    let view = world.view();
    let bundles = view.mounts[0].view.as_ref().unwrap();
    assert_eq!(bundles[0].source, RowSource::Record);
    assert_eq!(bundles[0].rows[0].path.as_str(), "t/a.md");
    assert_eq!(world.kind("library/t/a.md"), Some(ItemKind::Instruction));
}

// ADR-0409 M7: same-name folders merge entry by entry under overwrite; the emptied source folder goes and the
//   mapping holds each entry moved whole (the folder itself is no skill, so it maps nowhere); with skip a colliding
//   file stays and so does its folder.
#[test]
fn same_name_folders_merge_entry_by_entry_and_only_an_emptied_source_folder_goes() {
    let world = World::new();
    world.put("lib/src/d/x.md", "x1");
    world.put("lib/src/d/y.md", "y1");
    world.put("lib/src/d/sub/z.md", "z");
    world.put("lib/t/d/x.md", "x0");
    world.put("lib/t/d/w.md", "w");
    world.scan();

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Overwrite));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.to, "library/t/d");
    assert!(moved.left.is_empty(), "{:?}", moved.left);
    assert_eq!(moved.trashed.len(), 1);
    assert_eq!(moved.trashed[0].path, "t/d/x.md");
    assert_eq!(
        pairs(&answer),
        [
            ("library/src/d/sub", "library/t/d/sub"),
            ("library/src/d/x.md", "library/t/d/x.md"),
            ("library/src/d/y.md", "library/t/d/y.md"),
        ]
    );
    assert!(!world.there("lib/src/d"), "the emptied source folder went");
    assert_eq!(world.text("lib/t/d/x.md"), "x1");
    assert_eq!(world.text("lib/t/d/w.md"), "w");
    assert_eq!(world.text("lib/t/d/sub/z.md"), "z");
    assert_eq!(
        world.kind("library/t/d/sub/z.md"),
        Some(ItemKind::Instruction)
    );
    assert_eq!(world.kind("library/src/d/y.md"), None);

    let world = World::new();
    world.put("lib/src/d/x.md", "x1");
    world.put("lib/src/d/y.md", "y1");
    world.put("lib/t/d/x.md", "x0");
    world.scan();

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Skip));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left.len(), 1);
    assert_eq!(moved.left[0].0, "library/src/d/x.md");
    assert_eq!(moved.left[0].1.code, NAME_EXISTS);
    assert_eq!(world.text("lib/src/d/x.md"), "x1", "the skipped file stays");
    assert_eq!(world.text("lib/t/d/x.md"), "x0");
    assert_eq!(world.text("lib/t/d/y.md"), "y1");
    assert_eq!(pairs(&answer), [("library/src/d/y.md", "library/t/d/y.md")]);
    assert_eq!(
        world.kind("library/src/d/x.md"),
        Some(ItemKind::Instruction)
    );
}

// ADR-0409 M8: a file onto a folder of its name under overwrite is that item's conflict, nothing moved; under keep
//   both it takes the next name like any collision.
#[test]
fn a_file_onto_a_folder_of_its_name_is_kind_mismatch_under_overwrite_and_renamed_under_keep_both() {
    let world = World::new();
    world.put("lib/src/doc", "file");
    world.put("lib/t/doc/in.md", "in");
    world.scan();

    let answer = world.mv(
        &["library/src/doc"],
        "library/t",
        Some(OnConflict::Overwrite),
    );
    assert_eq!(conflict_code(&answer.items[0].outcome), KIND_MISMATCH);
    assert_eq!(world.text("lib/src/doc"), "file");
    assert_eq!(world.text("lib/t/doc/in.md"), "in");
    assert!(!world.there("lib/.trash"), "nothing went to the trash");

    let answer = world.mv(
        &["library/src/doc"],
        "library/t",
        Some(OnConflict::KeepBoth),
    );
    assert_eq!(done(&answer.items[0].outcome).to, "library/t/doc (2)");
    assert_eq!(world.text("lib/t/doc (2)"), "file");
}

// ADR-0409 decision 4 · ADR-0339: a folder moved to another mount on the same volume takes every reference along —
//   by the path-key prefix mapper, in the moved preset itself too, each touched list keeping the first place — and
//   the agents once; the answer names the files and the mount's working tree.
#[test]
fn references_follow_a_folder_moved_across_mounts_and_a_touched_list_keeps_the_first_place() {
    let attached = agent(&["library/r/P.yaml"]);
    let id = attached.id;
    let world = World::with(vec![attached]);
    world.put("lib/r/a.md", "a");
    world.put("lib/r/P.yaml", &preset("instructions:\n- library/r/a.md\n"));
    world.put(
        "lib2/Q.yaml",
        &preset("instructions:\n- path: library/r/a.md\n  harness: codex\n- team/r/a.md\n"),
    );
    world.scan();

    let answer = world.mv(&["library/r"], "team", None);

    assert_eq!(done(&answer.items[0].outcome).to, "team/r");
    assert_eq!(pairs(&answer), [("library/r", "team/r")]);
    assert_eq!(answer.written, ["team/Q.yaml", "team/r/P.yaml"]);
    assert!(answer.stopped.is_none());
    let q = world.text("lib2/Q.yaml");
    assert_eq!(q.matches("team/r/a.md").count(), 1, "{q}");
    assert!(
        q.contains("harness: codex"),
        "the first place stays, with its tag: {q}"
    );
    assert!(!q.contains("library/r"), "{q}");
    assert!(world.text("lib2/r/P.yaml").contains("- team/r/a.md"));
    assert_eq!(answer.agents, [id]);
    assert_eq!(world.presets_of(id), ["team/r/P.yaml"]);
    assert_eq!(world.kind("team/r/a.md"), Some(ItemKind::Instruction));
    assert_eq!(world.kind("library/r/a.md"), None);
    assert_eq!(
        world.listing("team/r/a.md"),
        ["team/Q.yaml", "team/r/P.yaml"]
    );
    assert_eq!(answer.trees.len(), 1);
    assert_eq!(answer.trees[0].0, "team");
}

// ADR-0400 decision 6: a referencing file in a mount that cannot be read is skipped with `library-unavailable`,
//   its disk untouched; the move itself goes.
#[test]
fn a_referencing_file_in_a_mount_that_cannot_be_read_is_skipped() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/d/keep.md", "k");
    world.put("lib2/Q.yaml", &preset("instructions:\n- library/a.md\n"));
    world.scan();
    fs::rename(world.at("lib2"), world.at("lib2-away")).unwrap();
    // The scan records the mount it cannot read (relink's rule: the recorded state decides).
    world.svc.refresh(Some(&lp("team")));

    let answer = world.mv(&["library/a.md"], "library/d", None);

    assert_eq!(done(&answer.items[0].outcome).to, "library/d/a.md");
    assert_eq!(answer.skipped.len(), 1, "{:?}", answer.skipped);
    assert_eq!(answer.skipped[0].path, "team/Q.yaml");
    assert_eq!(answer.skipped[0].reason.code, LIBRARY_UNAVAILABLE);
    assert!(answer.written.is_empty());
    assert!(world.text("lib2-away/Q.yaml").contains("library/a.md"));
}

// ADR-0400 decision 18 · ADR-0414 decision 2: the move's hold raises the change number before its agents pass — an
//   `agent.new` judged before the move and inserted while the agents pass is refused by the number and judges again;
//   one inserted before the move is re-pointed.
#[test]
fn an_agent_new_judged_before_a_move_is_re_pointed_or_judges_again() {
    let world = World::new();
    world.put("lib/S.yaml", &preset(""));
    world.put("lib/d/keep.md", "k");
    world.scan();
    let svc = &world.svc;
    let presets = ["library/S.yaml".to_owned()];
    let judged = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    let mut early = agent(&[]);
    early.presets = judged.attachments.presets.clone();
    let early_id = early.id;
    let at = judged.change.unwrap();
    assert!(svc
        .values
        .registry
        .try_upsert_if(early, || svc.change_number() == at)
        .unwrap());
    let late_judged = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    let late_at = late_judged.change.unwrap();
    let (entered_tx, entered) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    *lock(&world.port.entered) = Some(entered_tx);
    *lock(&world.port.release) = Some(release_rx);

    let moving = on_thread(svc, |svc| {
        svc.move_items(
            &["library/S.yaml"],
            "library/d",
            None,
            false,
            false,
            None,
            None,
        )
    });
    entered.recv_timeout(Duration::from_secs(10)).unwrap();
    let mut late = agent(&[]);
    late.presets = late_judged.attachments.presets;
    let late_id = late.id;
    assert!(
        !svc.values
            .registry
            .try_upsert_if(late, || svc.change_number() == late_at)
            .unwrap(),
        "the raised number refuses the insert"
    );
    release.send(()).unwrap();
    let answer = moving.join().unwrap().unwrap();

    assert_eq!(answer.agents, [early_id]);
    assert_eq!(world.presets_of(early_id), ["library/d/S.yaml"]);
    assert!(svc.values.registry.get(late_id).is_none());
    let again = svc.judge_new_presets(&agent(&[]), &presets, None).unwrap();
    assert!(again.attachments.presets.is_empty());
    assert_eq!(again.skipped[0].reason.code, NOT_FOUND);
}

// ADR-0384 decision 8 (the stop) · ADR-0339 M104: a preset file that cannot be written stops the fix, and the answer names
//   everything the stop left — the later files, the agents, the setting —, so nobody takes the one file for all of it.
#[test]
fn a_stop_at_a_preset_file_names_every_reference_it_left() {
    for verb in ["delete", "rename", "move"] {
        let attached = agent(&["library/n.yaml"]);
        let id = attached.id;
        let world = World::with(vec![attached, agent(&["library/zz.yaml"])]);
        world.put("lib/n.yaml", &preset(""));
        world.put("lib/to/x.md", "x");
        for p in ["aa", "ro", "xx", "zz"] {
            world.put(
                &format!("lib/{p}.yaml"),
                &preset("presets:\n- library/n.yaml\n"),
            );
        }
        world.scan();
        world
            .port
            .registry
            .try_set_new_agent_preset(NewAgentPreset::Path("library/n.yaml".into()))
            .unwrap();
        lock(&world.disk.fail_write).push(world.at("lib/ro.yaml"));

        let (written, stopped, unfixed) = match verb {
            "delete" => {
                let paths = ["library/n.yaml"];
                let (_, args) = refused(world.svc.delete(&paths, true, true, None, None));
                let answer = world
                    .svc
                    .delete(&paths, true, true, Some(&digest_of(&args)), None)
                    .unwrap();
                done(&answer.items[0].outcome);
                assert!(answer.agents.is_empty());
                (answer.written, answer.stopped, answer.unfixed)
            }
            verb => {
                let answer = match verb {
                    "rename" => world.rename("library/n.yaml", "m.yaml"),
                    _ => world.mv(&["library/n.yaml"], "library/to", None),
                };
                done(&answer.items[0].outcome);
                assert!(answer.agents.is_empty());
                (answer.written, answer.stopped, answer.unfixed)
            }
        };

        assert_eq!(written, ["library/aa.yaml"], "{verb}");
        assert_eq!(stopped.unwrap().path.as_deref(), Some("library/ro.yaml"));
        assert_eq!(
            unfixed,
            Some(Unfixed {
                presets: vec!["library/xx.yaml".into(), "library/zz.yaml".into()],
                agents: vec![id],
                new_agent_preset: true,
            }),
            "{verb}"
        );
        assert_eq!(world.presets_of(id), ["library/n.yaml"], "{verb}");
    }
}

// As above for a stop at the agents: the one whose write failed and the ones after it, or, of a move, which rewrites
//   them in one save, all of them.
#[test]
fn a_stop_at_the_agents_names_the_ones_it_left() {
    let mut attached: Vec<AgentProfile> = (0..3).map(|_| agent(&["library/n.yaml"])).collect();
    attached.sort_by_key(|profile| profile.id);
    let ids: Vec<AgentId> = attached.iter().map(|profile| profile.id).collect();
    let world = World::with(attached.clone());
    world.put("lib/n.yaml", &preset(""));
    world.scan();
    lock(&world.port.fail).push(ids[1]);
    let paths = ["library/n.yaml"];
    let (_, args) = refused(world.svc.delete(&paths, true, true, None, None));

    let answer = world
        .svc
        .delete(&paths, true, true, Some(&digest_of(&args)), None)
        .unwrap();

    assert_eq!(answer.agents, ids[..1]);
    assert_eq!(answer.stopped.unwrap().path, None);
    let left = answer.unfixed.unwrap();
    assert_eq!(left.agents, ids[1..]);
    assert!(left.presets.is_empty() && !left.new_agent_preset);

    let world = World::with(attached);
    world.put("lib/n.yaml", &preset(""));
    world.scan();
    lock(&world.port.fail).push(AgentId::nil());

    let answer = world.rename("library/n.yaml", "m.yaml");

    assert!(answer.agents.is_empty() && answer.stopped.is_some());
    assert_eq!(answer.unfixed.unwrap().agents, ids);
}

// ADR-0335 decision 2: a move interrupted after its disk step (at the first preset file) or after k of N files
//   journals nothing — the files not fixed still name the old path, which reads as not found, and one relink of it
//   fixes them.
#[test]
fn an_interrupted_move_leaves_unfixed_lines_not_found_and_one_relink_fixes_them() {
    for fails in ["P1", "P2"] {
        let world = World::new();
        world.put("lib/r/a.md", "a");
        world.put("lib/d/keep.md", "k");
        for p in ["P1", "P2", "P3"] {
            world.put(
                &format!("lib/{p}.yaml"),
                &preset("instructions:\n- library/r/a.md\n"),
            );
        }
        world.scan();
        lock(&world.disk.fail_write).push(world.at(&format!("lib/{fails}.yaml")));

        let answer = world.mv(&["library/r"], "library/d", None);

        assert_eq!(done(&answer.items[0].outcome).to, "library/d/r");
        let stop = answer.stopped.as_ref().expect("the walk stopped");
        assert_eq!(
            stop.path.as_deref(),
            Some(format!("library/{fails}.yaml").as_str())
        );
        let fixed: &[&str] = if fails == "P1" {
            &[]
        } else {
            &["library/P1.yaml"]
        };
        assert_eq!(answer.written, fixed);
        assert_eq!(
            world.kind("library/r/a.md"),
            None,
            "the old path reads as not found"
        );
        let unfixed: Vec<String> = ["P1", "P2", "P3"]
            .iter()
            .filter(|p| !(fails == "P2" && **p == "P1"))
            .map(|p| format!("library/{p}.yaml"))
            .collect();
        assert_eq!(world.listing("library/r/a.md"), unfixed);
        let untried = &unfixed[unfixed.iter().position(|p| p.contains(fails)).unwrap() + 1..];
        assert_eq!(answer.unfixed.as_ref().unwrap().presets, untried);
        let mut names: Vec<String> = fs::read_dir(world.at("lib"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["P1.yaml", "P2.yaml", "P3.yaml", "d"],
            "nothing journaled"
        );

        lock(&world.disk.fail_write).clear();
        let relinked = world
            .svc
            .relink("library/r/a.md", "library/d/r/a.md", None)
            .unwrap();

        assert_eq!(relinked.written, unfixed);
        assert!(world.listing("library/r/a.md").is_empty());
        assert_eq!(world.listing("library/d/r/a.md").len(), 3);
    }
}

// ADR-0339 decision 1: when the rename onto an overwritten name fails, the displaced entry is renamed back and its
//   bundle pruned; when that fails too, the answer names the trash row the entry is in.
#[test]
fn an_overwrite_whose_rename_fails_takes_the_entry_back_or_names_its_trash_row() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib/t/a.md", "old");
    world.scan();
    let wanted = BundleId::parse("20261123T081500Z-a1b2c3").unwrap();
    lock(&world.disk.fail_renames).push((world.at("lib/a.md"), 1));
    WANTED_BUNDLE.with(|id| *id.borrow_mut() = Some(wanted.clone()));

    let answer = world.mv(&["library/a.md"], "library/t", Some(OnConflict::Overwrite));

    assert_eq!(failed_code(&answer.items[0].outcome), LIBRARY_WRITE_FAILED);
    assert_eq!(world.text("lib/t/a.md"), "old", "taken back");
    assert_eq!(world.text("lib/a.md"), "new");
    assert!(
        !world.there(&format!("lib/.trash/{}", wanted.as_str())),
        "its bundle pruned"
    );
    assert_eq!(world.kind("library/t/a.md"), Some(ItemKind::Instruction));

    *lock(&world.disk.fail_renames) = vec![
        (world.at("lib/a.md"), 1),
        (
            world.at(&format!("lib/.trash/{}/t/a.md", wanted.as_str())),
            0,
        ),
    ];
    WANTED_BUNDLE.with(|id| *id.borrow_mut() = Some(wanted.clone()));

    let answer = world.mv(&["library/a.md"], "library/t", Some(OnConflict::Overwrite));

    let Outcome::Failed(reason) = &answer.items[0].outcome else {
        panic!("{:?}", answer.items[0].outcome);
    };
    assert_eq!(reason.args["to"], "library/t/a.md");
    assert_eq!(
        reason.args["trashed"],
        json!({ "mount": "library", "bundle": wanted.as_str(), "path": "t/a.md" })
    );
    assert!(!world.there("lib/t/a.md"));
    assert_eq!(
        world.text(&format!("lib/.trash/{}/t/a.md", wanted.as_str())),
        "old"
    );
    assert_eq!(world.kind("library/t/a.md"), None);
}

// ADR-0339 M110 · ADR-0409 decision 2: a referenced skill's SKILL.md moved out of it — into its own subfolder too —
//   asks first with the plan; detach_refs without yes is no yes; plain yes keeps the references; yes + detach_refs +
//   the digest moves it and drops the preset lines naming the folder, no agent step.
#[test]
fn a_skill_md_leaving_its_referenced_skill_asks_first_and_detaches_only_with_the_digest() {
    let world = World::new();
    world.put(
        "lib/s/SKILL.md",
        "---\nname: s\ndescription: d\n---\nbody\n",
    );
    world.put("lib/s/sub/keep.md", "k");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();

    let (code, args) = refused(world.svc.move_items(
        &["library/s/SKILL.md"],
        "library/s/sub",
        None,
        false,
        false,
        None,
        None,
    ));
    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/s/SKILL.md"));
    let (code, _) = refused(world.svc.move_items(
        &["library/s/SKILL.md"],
        "library/s/sub",
        None,
        false,
        true,
        Some(&digest_of(&args)),
        None,
    ));
    assert_eq!(code, SKILL_UNCONFIRMED, "detach_refs without yes is no yes");
    for digest in [None, Some("not-the-plans-digest")] {
        let (code, _) = refused(world.svc.move_items(
            &["library/s/SKILL.md"],
            "library/s/sub",
            None,
            true,
            true,
            digest,
            None,
        ));
        assert_eq!(
            code, SKILL_UNCONFIRMED,
            "detach_refs needs the plan's digest: {digest:?}"
        );
    }
    assert!(world.there("lib/s/SKILL.md"));

    let answer = world
        .svc
        .move_items(
            &["library/s/SKILL.md"],
            "library/s/sub",
            None,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.detached, ["library/s/SKILL.md"]);
    assert_eq!(answer.detached_exact, ["library/s"]);
    assert!(!world.text("lib/P.yaml").contains("library/s"));
    assert!(lock(&world.port.renamed).is_empty(), "no agent step");
    assert_eq!(world.kind("library/s"), None);
    assert_eq!(world.kind("library/s/sub"), Some(ItemKind::Skill));

    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();
    let (code, _) =
        refused(
            world
                .svc
                .rename("library/s/SKILL.md", "notes.md", false, false, None, None),
        );
    assert_eq!(
        code, SKILL_UNCONFIRMED,
        "a rename away from SKILL.md asks too"
    );
    let before = world.text("lib/P.yaml");

    let answer = world
        .svc
        .rename("library/s/SKILL.md", "notes.md", true, false, None, None)
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(
        world.text("lib/P.yaml"),
        before,
        "plain yes keeps the reference"
    );
    assert_eq!(world.kind("library/s"), None);
    assert_eq!(
        world.kind("library/s/notes.md"),
        Some(ItemKind::Instruction)
    );
}

// ADR-0339 M108: detach_refs on a move with no lone SKILL.md leaving its skill is refused whole, nothing moved.
#[test]
fn detach_refs_on_a_move_without_a_skill_md_leaving_its_skill_is_invalid() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/d/keep.md", "k");
    world.scan();

    let answer = world
        .svc
        .move_items(&["library/a.md"], "library/d", None, true, true, None, None);

    match answer {
        Err(LibraryRefusal::Refused { class, reason }) => {
            assert_eq!(class, RefusalClass::InvalidArgument);
            assert_eq!(reason.code, DETACH_REFS_INVALID);
        }
        other => panic!("{other:?}"),
    }
    assert!(world.there("lib/a.md"));
}

// ADR-0409 decision 10: a rename onto a taken name is `name-exists`, nothing replaced; a case-only rename goes
//   through the no-replace rename and the catalog spells the new name.
#[test]
fn a_rename_onto_a_taken_name_conflicts_and_a_case_only_rename_goes_through() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/b.md", "b");
    world.scan();

    let answer = world.rename("library/a.md", "b.md");
    assert_eq!(conflict_code(&answer.items[0].outcome), NAME_EXISTS);
    assert_eq!(world.text("lib/b.md"), "b");

    let answer = world.rename("library/a.md", "A.md");

    assert_eq!(done(&answer.items[0].outcome).to, "library/A.md");
    let names: Vec<String> = fs::read_dir(world.at("lib"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(names.contains(&"A.md".to_owned()), "{names:?}");
    assert!(!names.contains(&"a.md".to_owned()), "{names:?}");
    let spelled = world.svc.with_read(|state| {
        state
            .catalog
            .get(&key(&lp("library/A.md")))
            .map(|item| item.path.as_str().to_owned())
    });
    assert_eq!(spelled.as_deref(), Some("library/A.md"));
    let (code, _) = refused(
        world
            .svc
            .rename("library/A.md", "x/y.md", false, false, None, None),
    );
    assert_eq!(code, ITEM_PATH_INVALID);
}

// ADR-0365 · ADR-0414 decision 5: the canonical into-itself probe follows links, so it runs only on what the
//   no-follow admission passed — a destination folder that is a link (here into the item) is refused
//   `path-through-link` by the hold, and no canonical path was asked through it.
#[test]
fn a_destination_folder_behind_a_link_is_refused_by_the_admission_never_probed_through() {
    let world = World::new();
    world.put("lib/d/sub/x.md", "x");
    world.link("lib/d/sub", "lib/j");
    world.scan();

    let answer = world.mv(&["library/d"], "library/j", None);

    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    let link = world.at("lib/j");
    assert!(
        !lock(&world.probes.canonical)
            .iter()
            .any(|asked| same_path(asked, &link)),
        "no canonical path asked through the link"
    );
    assert!(world.there("lib/d/sub/x.md"));
}

// ADR-0365: a moved skill's SKILL.md is re-read through no link — a folder that became a link between the rename
//   and the re-read is left to the next scan (the catalog keeps the re-keyed item); a skill below a moved folder
//   whose folder a junction replaced before the move is not read through it either, nor a moved SKILL.md whose new
//   folder a junction replaced.
#[test]
fn a_skill_re_read_never_follows_a_link_that_replaced_its_folder() {
    let world = World::new();
    world.put("lib/up/s/SKILL.md", "---\ndescription: d\n---\n");
    world.put(
        "keep/evil/SKILL.md",
        "---\nname: evil\ndescription: d\n---\n",
    );
    world.scan();
    let (moved, real, evil) = (
        world.at("lib/up/t"),
        world.at("keep/real"),
        world.at("keep/evil"),
    );
    lock(&world.links).push(moved.clone());
    let hook: Box<dyn FnOnce() + Send> = Box::new(move || {
        fs::rename(&moved, &real).unwrap();
        link_dir(&evil, &moved).unwrap();
    });
    *lock(&world.disk.after_rename) = Some((world.at("lib/up/s"), hook));

    done(&world.rename("library/up/s", "t").items[0].outcome);

    assert!(
        lock(&world.disk.after_rename).is_none(),
        "the link replaced the folder"
    );
    assert_eq!(
        world.skill("library/up/t"),
        ("s".to_owned(), "s".to_owned()),
        "nothing read through the link"
    );

    let world = World::new();
    world.put("lib/up/s/SKILL.md", "---\ndescription: d\n---\n");
    world.put(
        "keep/evil/SKILL.md",
        "---\nname: evil\ndescription: d\n---\n",
    );
    world.put("lib/d/keep.md", "k");
    world.scan();
    fs::rename(world.at("lib/up/s"), world.at("keep/real")).unwrap();
    world.link("keep/evil", "lib/up/s");
    lock(&world.links).push(world.at("lib/d/up/s"));

    done(&world.mv(&["library/up"], "library/d", None).items[0].outcome);

    assert_eq!(
        world.skill("library/d/up/s"),
        ("s".to_owned(), "s".to_owned())
    );

    // A moved SKILL.md whose new folder a junction replaced right after the rename: neither its own re-read nor the
    //   folder's re-classification reads through the link.
    let world = World::new();
    world.put("lib/SKILL.md", "---\ndescription: d\n---\n");
    world.put("lib/f/keep.md", "k");
    world.put(
        "keep/evil/SKILL.md",
        "---\nname: evil\ndescription: d\n---\n",
    );
    world.scan();
    let (folder, real, evil) = (
        world.at("lib/f"),
        world.at("keep/real"),
        world.at("keep/evil"),
    );
    lock(&world.links).push(folder.clone());
    let hook: Box<dyn FnOnce() + Send> = Box::new(move || {
        fs::rename(&folder, &real).unwrap();
        link_dir(&evil, &folder).unwrap();
    });
    *lock(&world.disk.after_rename) = Some((world.at("lib/SKILL.md"), hook));

    done(&world.mv(&["library/SKILL.md"], "library/f", None).items[0].outcome);

    assert!(
        lock(&world.disk.after_rename).is_none(),
        "the link replaced the folder"
    );
    assert_eq!(
        world.kind("library/f"),
        None,
        "no skill read through the link"
    );
}

// ADR-0409 M7 · ADR-0339: a merge's emptied source folder maps only itself, and only when its SKILL.md became the
//   destination's — a reference to an entry under it that did not move (gone from disk) stays, and what the
//   catalog still holds under it leaves instead of landing on the destination's keys.
#[test]
fn a_merged_skill_folder_maps_only_itself_and_its_stale_catalog_range_leaves() {
    let world = World::new();
    world.put("lib/src/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/src/s/w.md", "mine");
    world.put("lib/t/s/w.md", "theirs");
    world.put(
        "lib/P.yaml",
        &preset("skills:\n- library/src/s\ninstructions:\n- library/src/s/w.md\n"),
    );
    world.scan();
    fs::remove_file(world.at("lib/src/s/w.md")).unwrap();

    let answer = world.mv(&["library/src/s"], "library/t", Some(OnConflict::Overwrite));

    done(&answer.items[0].outcome);
    assert!(!world.there("lib/src/s"));
    assert_eq!(
        pairs(&answer),
        [
            ("library/src/s/SKILL.md", "library/t/s/SKILL.md"),
            ("library/src/s", "library/t/s"),
        ]
    );
    let exact: Vec<bool> = answer.mapping.iter().map(|row| row.2).collect();
    assert_eq!(
        exact,
        [false, true],
        "the emptied folder's row is marked exact"
    );
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line.ends_with(" library/t/s")), "{p}");
    assert!(
        p.contains("library/src/s/w.md") && !p.contains("library/t/s/w.md"),
        "a reference to an entry that did not move stays: {p}"
    );
    assert_eq!(
        world.kind("library/src/s/w.md"),
        None,
        "the stale item left"
    );
    let excerpt = world.svc.with_read(|state| {
        match state
            .catalog
            .get(&key(&lp("library/t/s/w.md")))
            .map(|item| &item.content)
        {
            Some(ItemContent::Instruction { excerpt }) => excerpt.clone(),
            other => panic!("{other:?}"),
        }
    });
    assert!(
        excerpt.contains("theirs"),
        "the destination's own item: {excerpt}"
    );
    assert_eq!(world.kind("library/t/s"), Some(ItemKind::Skill));
}

// ADR-0415 decision 2 · T-125: a referenced skill merged into a same-name skill under keep-both would take its
//   SKILL.md to `SKILL (2).md` and its emptied folder would go — it asks first (skill-unconfirmed, nothing moved);
//   plain yes moves it and keeps the reference, which never names the other skill (ADR-0339); yes + detach_refs +
//   the digest drops the line.
#[test]
fn a_skill_merged_into_a_skill_under_keep_both_asks_first_and_keeps_or_detaches_its_references() {
    let setup = || {
        let world = World::new();
        world.put(
            "lib/src/s/SKILL.md",
            "---\nname: one\ndescription: d\n---\n",
        );
        world.put("lib/t/s/SKILL.md", "---\nname: two\ndescription: d\n---\n");
        world.put("lib/P.yaml", &preset("skills:\n- library/src/s\n"));
        world.scan();
        world
    };
    let keep_both = Some(OnConflict::KeepBoth);
    let ask = |world: &World| {
        refused(world.svc.move_items(
            &["library/src/s"],
            "library/t",
            keep_both,
            false,
            false,
            None,
            None,
        ))
    };
    let world = setup();

    let (code, args) = ask(&world);

    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/src/s/SKILL.md") && !world.there("lib/t/s/SKILL (2).md"));
    let before = world.text("lib/P.yaml");

    let answer = world
        .svc
        .move_items(
            &["library/src/s"],
            "library/t",
            keep_both,
            true,
            false,
            None,
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert!(!world.there("lib/src/s"), "emptied and removed");
    assert_eq!(
        pairs(&answer),
        [("library/src/s/SKILL.md", "library/t/s/SKILL (2).md")]
    );
    assert_eq!(
        world.text("lib/P.yaml"),
        before,
        "skill one's reference does not name skill two"
    );
    assert_eq!(world.skill("library/t/s").0, "two");

    let world = setup();
    let (_, args) = ask(&world);

    let answer = world
        .svc
        .move_items(
            &["library/src/s"],
            "library/t",
            keep_both,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.detached, ["library/src/s/SKILL.md"]);
    assert_eq!(answer.detached_exact, ["library/src/s"]);
    assert!(!world.text("lib/P.yaml").contains("library/src/s"));
    assert_eq!(world.skill("library/t/s").0, "two");
}

// T-125 · ADR-0420 decision 14: a referenced hook merged into a same-name hook under keep-both asks the same
//   (hook-unconfirmed, nothing moved); confirmed, its hooks.json takes `hooks (2).json` and the destination stays the
//   other hook.
#[test]
fn a_hook_merged_into_a_hook_under_keep_both_asks_first() {
    let world = World::new();
    world.put("lib/a/H/hooks.json", HOOK);
    world.put("lib/t/H/hooks.json", HOOK);
    world.put("lib/P.yaml", &preset("hooks:\n- library/a/H\n"));
    world.scan();
    let keep_both = Some(OnConflict::KeepBoth);

    let (code, _) = refused(world.svc.move_items(
        &["library/a/H"],
        "library/t",
        keep_both,
        false,
        false,
        None,
        None,
    ));
    assert_eq!(code, HOOK_UNCONFIRMED);
    assert!(world.there("lib/a/H/hooks.json") && !world.there("lib/t/H/hooks (2).json"));
    let before = world.text("lib/P.yaml");

    let answer = world
        .svc
        .move_items(
            &["library/a/H"],
            "library/t",
            keep_both,
            true,
            false,
            None,
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert!(world.there("lib/t/H/hooks (2).json") && !world.there("lib/a/H"));
    assert_eq!(world.kind("library/t/H"), Some(ItemKind::Hook));
    assert_eq!(
        world.text("lib/P.yaml"),
        before,
        "plain yes keeps the reference"
    );
}

// T-125 · ADR-0415 decision 3: a keep-both collision an earlier item of the call made (no plan named it, no ask)
//   keeps the later skill's SKILL.md where it is (left skill-unconfirmed) — the skill and its references stay.
#[test]
fn a_keep_both_merge_keeps_a_skill_md_whose_collision_an_earlier_item_made() {
    let world = World::new();
    world.put("lib/a/S/SKILL.md", "---\nname: a\ndescription: d\n---\n");
    world.put("lib/b/S/SKILL.md", "---\nname: b\ndescription: d\n---\n");
    world.put("lib/t/keep.md", "k");
    world.put("lib/P.yaml", &preset("skills:\n- library/b/S\n"));
    world.scan();
    let before = world.text("lib/P.yaml");

    let answer = world.mv(
        &["library/a/S", "library/b/S"],
        "library/t",
        Some(OnConflict::KeepBoth),
    );

    assert_eq!(done(&answer.items[0].outcome).to, "library/t/S");
    let moved = done(&answer.items[1].outcome);
    let left: Vec<(&str, &str)> = moved
        .left
        .iter()
        .map(|(at, why)| (at.as_str(), why.code.as_str()))
        .collect();
    assert_eq!(left, [("library/b/S/SKILL.md", SKILL_UNCONFIRMED)]);
    assert!(world.there("lib/b/S/SKILL.md") && !world.there("lib/t/S/SKILL (2).md"));
    assert_eq!(world.kind("library/b/S"), Some(ItemKind::Skill));
    assert_eq!(world.text("lib/P.yaml"), before);
}

// ADR-0415 decision 2: a planned leave judged where the pairs put the folder — the hold plans the keep-both leave
//   of `a/review/x/s` (its SKILL.md would meet `to/review/x/s`'s), but the earlier item moves `to/review/x/s` away, so
//   the skill merges in whole by its own rename: an intact skill at `to/review/x/s`, whose reference is re-pointed,
//   never dropped, though detach was confirmed.
#[test]
fn a_planned_leave_whose_folder_an_earlier_item_let_move_whole_keeps_its_references() {
    let world = World::new();
    world.put(
        "lib/to/review/x/s/SKILL.md",
        "---\nname: there\ndescription: d\n---\n",
    );
    world.put(
        "lib/a/review/x/s/SKILL.md",
        "---\nname: mine\ndescription: d\n---\n",
    );
    world.put("lib/P.yaml", &preset("skills:\n- library/a/review/x/s\n"));
    world.scan();
    let items = ["library/to/review/x/s", "library/a/review"];
    let keep_both = Some(OnConflict::KeepBoth);
    let (code, args) =
        refused(
            world
                .svc
                .move_items(&items, "library/to", keep_both, false, false, None, None),
        );
    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));

    let answer = world
        .svc
        .move_items(
            &items,
            "library/to",
            keep_both,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    assert_eq!(done(&answer.items[0].outcome).to, "library/to/s");
    done(&answer.items[1].outcome);
    assert_eq!(world.skill("library/to/review/x/s").0, "mine");
    assert!(answer.detached.is_empty(), "{:?}", answer.detached);
    let p = world.text("lib/P.yaml");
    assert!(
        p.lines().any(|line| line == "- library/to/review/x/s"),
        "{p}"
    );
}

// ADR-0415 decision 3: a marker the judgement did not confirm is placed without keep-both numbering — a SKILL.md
//   another process puts at its destination between the merge's check and its rename keeps the skill's marker where
//   it is (left skill-unconfirmed); the skill and its references stay.
#[test]
fn a_keep_both_merge_never_numbers_an_unconfirmed_skill_md_whose_name_was_taken_after_the_check() {
    let world = World::new();
    world.put("lib/a/S/SKILL.md", "---\nname: a\ndescription: d\n---\n");
    world.put("lib/a/S/notes.md", "n");
    world.put("lib/t/S/other.md", "o");
    world.put("lib/P.yaml", &preset("skills:\n- library/a/S\n"));
    world.scan();
    let before = world.text("lib/P.yaml");
    let (disk, taken) = (Arc::clone(&world.disk), world.at("lib/t/S/SKILL.md"));
    let hook: Box<dyn FnOnce() + Send> = Box::new(move || {
        let arrive = taken.clone();
        let arriving: Box<dyn FnOnce() + Send> = Box::new(move || {
            fs::write(&arrive, "---\nname: other\ndescription: d\n---\n").unwrap();
        });
        *lock(&disk.after_stat) = Some((taken, arriving));
    });
    *lock(&world.disk.after_rename) = Some((world.at("lib/a/S/notes.md"), hook));

    let answer = world.mv(&["library/a/S"], "library/t", Some(OnConflict::KeepBoth));

    assert!(
        lock(&world.disk.after_stat).is_none(),
        "premise: the name was taken after the stat"
    );
    let moved = done(&answer.items[0].outcome);
    let left: Vec<(&str, &str)> = moved
        .left
        .iter()
        .map(|(at, why)| (at.as_str(), why.code.as_str()))
        .collect();
    assert_eq!(left, [("library/a/S/SKILL.md", SKILL_UNCONFIRMED)]);
    assert!(world.there("lib/a/S/SKILL.md") && !world.there("lib/t/S/SKILL (2).md"));
    assert_eq!(world.text("lib/t/S/notes.md"), "n");
    assert_eq!(world.text("lib/P.yaml"), before);
}

// ADR-0409: an item whose source an earlier item of the same call displaced or moved another entry onto is no
//   longer what the checks saw — it fails `not-found` and nothing of it moves.
#[test]
fn an_item_whose_source_an_earlier_item_replaced_fails_not_found() {
    let world = World::new();
    world.put("lib/p/d/e.md", "p");
    world.put("lib/t/d/e.md", "t");
    world.scan();

    let answer = world.mv(
        &["library/p/d", "library/t/d/e.md"],
        "library/t",
        Some(OnConflict::Overwrite),
    );

    assert_eq!(done(&answer.items[0].outcome).trashed.len(), 1);
    assert_eq!(failed_code(&answer.items[1].outcome), NOT_FOUND);
    assert_eq!(world.text("lib/t/d/e.md"), "p");
    assert!(!world.there("lib/t/e.md"));
    assert_eq!(pairs(&answer), [("library/p/d/e.md", "library/t/d/e.md")]);
}

// ADR-0409 decision 5: an overwriting move checks its destination mount's trash before any disk step — unusable,
//   the item fails `trash-unusable` and nothing of it moves, a merge's free entries and a free name included.
#[test]
fn an_overwriting_move_into_a_mount_whose_trash_cannot_be_used_moves_nothing() {
    let world = World::new();
    world.put("lib/src/d/x.md", "x1");
    world.put("lib/src/d/y.md", "y1");
    world.put("lib/t/d/x.md", "x0");
    world.put("lib/b.md", "b");
    world.put("lib/.trash", "not a folder");
    world.scan();

    let answer = world.mv(
        &["library/src/d", "library/b.md"],
        "library/t",
        Some(OnConflict::Overwrite),
    );

    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(failed_code(&answer.items[1].outcome), TRASH_UNUSABLE);
    assert_eq!(world.text("lib/src/d/y.md"), "y1");
    assert!(!world.there("lib/t/d/y.md"));
    assert!(world.there("lib/b.md") && !world.there("lib/t/b.md"));
    assert!(answer.mapping.is_empty());
}

// ADR-0409 decisions 7 and 8: two items overwriting one destination path keep both displaced entries — the second
//   goes into a second bundle of the mount — and each answer names its own row.
#[test]
fn two_items_overwriting_one_name_keep_both_displaced_entries_under_two_rows() {
    let world = World::new();
    world.put("lib/a/x.md", "A");
    world.put("lib/b/x.md", "B");
    world.put("lib/d/x.md", "old");
    world.scan();

    let answer = world.mv(
        &["library/a/x.md", "library/b/x.md"],
        "library/d",
        Some(OnConflict::Overwrite),
    );

    let first = done(&answer.items[0].outcome).trashed;
    let second = done(&answer.items[1].outcome).trashed;
    assert_ne!(first[0].bundle, second[0].bundle);
    assert_eq!(
        world.text(&format!("lib/.trash/{}/d/x.md", first[0].bundle)),
        "old"
    );
    assert_eq!(
        world.text(&format!("lib/.trash/{}/d/x.md", second[0].bundle)),
        "A"
    );
    assert_eq!(world.text("lib/d/x.md"), "B");
    let view = world.view();
    let bundles = view.mounts[0].view.as_ref().unwrap();
    assert_eq!(bundles.len(), 2);
    assert!(bundles
        .iter()
        .all(|bundle| bundle.source == RowSource::Record));
}

// ADR-0409 M7: a merged source folder whose removal fails stays, is named in `left` and maps nowhere.
#[test]
fn a_merged_folder_that_cannot_be_removed_is_named_in_left() {
    let world = World::new();
    world.put("lib/src/d/y.md", "y");
    world.put("lib/t/d/x.md", "x");
    world.scan();
    lock(&world.disk.fail_remove).push(world.at("lib/src/d"));

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Skip));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left.len(), 1, "{:?}", moved.left);
    assert_eq!(moved.left[0].0, "library/src/d");
    assert_eq!(moved.left[0].1.code, LIBRARY_WRITE_FAILED);
    assert!(world.there("lib/src/d"));
    assert_eq!(pairs(&answer), [("library/src/d/y.md", "library/t/d/y.md")]);
}

// T-126 · ADR-0409 M7: a merged source folder whose empty-only removal fails keeps what the catalog still holds in it
//   — only a removed folder's leftover range leaves the catalog.
#[test]
fn a_merged_folder_that_cannot_be_removed_keeps_its_leftover_catalog_range() {
    let world = World::new();
    world.put("lib/src/d/y.md", "y");
    world.put("lib/src/d/z.md", "z");
    world.put("lib/t/d/x.md", "x");
    world.scan();
    // Gone outside Engram after the scan: the merge does not list it, the catalog still holds it.
    fs::remove_file(world.at("lib/src/d/z.md")).unwrap();
    lock(&world.disk.fail_remove).push(world.at("lib/src/d"));

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Skip));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left.len(), 1, "{:?}", moved.left);
    assert_eq!(moved.left[0].0, "library/src/d");
    assert!(world.there("lib/src/d"));
    assert_eq!(
        world.kind("library/src/d/z.md"),
        Some(ItemKind::Instruction),
        "the leftover range stays until the next scan"
    );
    assert_eq!(world.kind("library/t/d/y.md"), Some(ItemKind::Instruction));
}

// ADR-0409 decision 4: the git working tree of each rewritten file is judged from its own folder — a repository
//   nested in a mount is its own tree.
#[test]
fn each_rewritten_files_git_tree_is_judged_from_its_folder() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/d/keep.md", "k");
    world.put("lib/Q.yaml", &preset("instructions:\n- library/a.md\n"));
    world.put("lib/sub/P.yaml", &preset("instructions:\n- library/a.md\n"));
    fs::create_dir_all(world.at("lib/sub/.git")).unwrap();
    world.scan();

    let answer = world.mv(&["library/a.md"], "library/d", None);

    assert_eq!(answer.written, ["library/Q.yaml", "library/sub/P.yaml"]);
    assert_eq!(answer.trees.len(), 2, "{:?}", answer.trees);
    let nested = GitTree::At(world.at("lib/sub"));
    assert_eq!(answer.trees[1], ("library".to_owned(), nested.clone()));
    assert_ne!(answer.trees[0].1, nested);
}

// ADR-0365: a move admits the item and the destination without following — an item or a destination folder behind
//   a link is refused `path-through-link` with nothing moved through it; inside a merge a link moves as a link
//   and a destination link is never merged into.
#[test]
fn a_move_goes_through_no_link_and_a_merge_moves_links_as_links() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("keep/ext/x.md", "x");
    world.put("keep/far/f.md", "f");
    world.put("lib/src/d/sub/z.md", "z");
    world.put("lib/t/d/keep.md", "k");
    world.link("keep/ext", "lib/j");
    world.link("keep/far", "lib/src/d/l");
    world.link("keep/far", "lib/t/d/sub");
    lock(&world.links).push(world.at("lib/t/d/l"));
    world.scan();

    let answer = world.mv(&["library/j/x.md"], "library/t", None);
    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    let answer = world.mv(&["library/a.md"], "library/j", None);
    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    assert!(world.there("lib/a.md") && !world.there("keep/ext/a.md"));
    assert!(world.there("keep/ext/x.md"));

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Overwrite));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left.len(), 1, "{:?}", moved.left);
    assert_eq!(moved.left[0].0, "library/src/d/sub");
    assert_eq!(moved.left[0].1.code, KIND_MISMATCH);
    assert!(moved.trashed.is_empty());
    assert!(
        fs::symlink_metadata(world.at("lib/t/d/l"))
            .unwrap()
            .file_type()
            .is_symlink(),
        "moved as a link"
    );
    assert_eq!(world.text("keep/far/f.md"), "f");
    assert!(
        !world.there("keep/far/z.md"),
        "nothing merged through the link"
    );
    assert_eq!(world.text("lib/src/d/sub/z.md"), "z");
}

// ADR-0409 decision 2 · ADR-0414 decision 4: a move's SKILL.md judgement runs again in its hold — a preset that
//   started listing the skill after the call's judgement answers the conflict with the fresh plan, nothing moved.
#[test]
fn a_skill_md_whose_skill_became_referenced_before_the_hold_is_asked_with_the_fresh_plan() {
    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/d/keep.md", "k");
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let svc = Arc::clone(&world.svc);
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let entries = AddEntries::Items(vec![NewItem {
                path: "library/s".to_owned(),
                backend: None,
            }]);
            svc.preset_add(&lp("library/S.yaml"), &entries, None, None)
                .unwrap();
        }));
    });

    let (code, fresh) = refused(world.svc.move_items(
        &["library/s/SKILL.md"],
        "library/d",
        None,
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/S.yaml"]));
    assert!(world.there("lib/s/SKILL.md"), "nothing moved");
    assert!(!world.there("lib/d/SKILL.md"));
}

// ADR-0420 decision 14 · ADR-0414 decision 4: a move's hooks.json judgement runs again in its hold — a preset that
//   started listing the hook after the call's judgement answers hook-unconfirmed with the fresh plan, nothing
//   moved.
#[test]
fn a_hooks_json_whose_hook_became_referenced_before_the_hold_is_asked_with_the_fresh_plan() {
    let world = World::new();
    world.put("lib/h/hooks.json", HOOK);
    world.put("lib/d/keep.md", "k");
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    let svc = Arc::clone(&world.svc);
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let entries = AddEntries::Items(vec![NewItem {
                path: "library/h".to_owned(),
                backend: None,
            }]);
            svc.preset_add(&lp("library/S.yaml"), &entries, None, None)
                .unwrap();
        }));
    });

    let (code, fresh) = refused(world.svc.move_items(
        &["library/h/hooks.json"],
        "library/d",
        None,
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/S.yaml"]));
    assert!(fresh["plan_digest"].is_string(), "{fresh}");
    assert!(world.there("lib/h/hooks.json"), "nothing moved");
    assert!(!world.there("lib/d/hooks.json"));
}

// ADR-0362 · ADR-0409 decision 4: the prefix mapper matches by the platform path key — a reference spelled in
//   another case follows a folder moved across mounts where keys fold case, and elsewhere names no moved path.
#[test]
fn a_reference_spelled_in_another_case_follows_a_move_across_mounts_by_the_path_key() {
    let world = World::new();
    world.put("lib/r/a.md", "a");
    world.put("lib2/Q.yaml", &preset("instructions:\n- Library/R/a.md\n"));
    world.scan();
    let folds = path_key(Path::new("Library/R")) == path_key(Path::new("library/r"));

    let answer = world.mv(&["library/r"], "team", None);

    let written: &[&str] = if folds { &["team/Q.yaml"] } else { &[] };
    assert_eq!(answer.written, written);
    assert_eq!(world.text("lib2/Q.yaml").contains("team/r/a.md"), folds);
}

// ADR-0339 M110 · ADR-0409 decision 2: a merge that takes a referenced skill's SKILL.md and leaves its folder behind
//   (an entry skipped) asks like a SKILL.md moved out — the conflict with the plan, nothing moved; plain yes moves
//   and keeps the reference; yes + detach_refs + the digest moves and drops the line.
#[test]
fn a_merge_leaving_a_referenced_skill_without_its_skill_md_asks_first() {
    let setup = || {
        let world = World::new();
        world.put(
            "lib/review/SKILL.md",
            "---\nname: review\ndescription: d\n---\n",
        );
        world.put("lib/review/notes.md", "mine");
        world.put("lib2/review/notes.md", "theirs");
        world.put("lib/P.yaml", &preset("skills:\n- library/review\n"));
        world.scan();
        world
    };
    let skip = Some(OnConflict::Skip);
    let world = setup();

    let (code, args) =
        refused(
            world
                .svc
                .move_items(&["library/review"], "team", skip, false, false, None, None),
        );

    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/review/SKILL.md") && !world.there("lib2/review/SKILL.md"));
    let before = world.text("lib/P.yaml");

    let answer = world
        .svc
        .move_items(&["library/review"], "team", skip, true, false, None, None)
        .unwrap();

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left[0].0, "library/review/notes.md");
    assert!(world.there("lib2/review/SKILL.md") && world.there("lib/review/notes.md"));
    assert_eq!(
        world.text("lib/P.yaml"),
        before,
        "plain yes keeps the reference"
    );
    assert_eq!(world.kind("library/review"), None);
    assert_eq!(world.kind("team/review"), Some(ItemKind::Skill));

    let world = setup();
    let (_, args) =
        refused(
            world
                .svc
                .move_items(&["library/review"], "team", skip, false, false, None, None),
        );

    let answer = world
        .svc
        .move_items(
            &["library/review"],
            "team",
            skip,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert_eq!(answer.detached, ["library/review/SKILL.md"]);
    assert_eq!(answer.detached_exact, ["library/review"]);
    assert_eq!(answer.written, ["library/P.yaml"]);
    assert!(!world.text("lib/P.yaml").contains("review"));
    assert!(lock(&world.port.renamed).is_empty(), "no agent step");

    // Judged again in the hold: the entry that was to stay behind went before it, so the merge empties the folder
    //   and its reference follows the SKILL.md instead of being dropped.
    let world = setup();
    let (_, args) =
        refused(
            world
                .svc
                .move_items(&["library/review"], "team", skip, false, false, None, None),
        );
    let theirs = world.at("lib2/review/notes.md");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || fs::remove_file(theirs).unwrap()));
    });

    let answer = world
        .svc
        .move_items(
            &["library/review"],
            "team",
            skip,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    assert!(answer.detached.is_empty(), "{:?}", answer.detached);
    assert!(!world.there("lib/review"));
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line.ends_with(" team/review")), "{p}");
}

// ADR-0339 M110: a merge moves a skill's SKILL.md last — when an earlier item of the call made an entry stay
//   behind that the judgement did not plan (no ask), the SKILL.md stays too (left skill-unconfirmed) and the
//   skill keeps its references.
#[test]
fn a_merge_keeps_a_skill_md_whose_folder_an_earlier_item_left_holding_an_entry() {
    let world = World::new();
    world.put("lib/a/S/x.md", "a");
    world.put("lib/b/S/SKILL.md", "---\nname: S\ndescription: d\n---\n");
    world.put("lib/b/S/x.md", "b");
    world.put("lib/t/keep.md", "k");
    world.put("lib/P.yaml", &preset("skills:\n- library/b/S\n"));
    world.scan();
    let before = world.text("lib/P.yaml");

    let answer = world.mv(
        &["library/a/S", "library/b/S"],
        "library/t",
        Some(OnConflict::Skip),
    );

    assert_eq!(done(&answer.items[0].outcome).to, "library/t/S");
    let left: Vec<(String, String)> = done(&answer.items[1].outcome)
        .left
        .into_iter()
        .map(|(path, why)| (path, why.code))
        .collect();
    assert_eq!(
        left,
        [
            ("library/b/S/x.md".to_owned(), NAME_EXISTS.to_owned()),
            (
                "library/b/S/SKILL.md".to_owned(),
                SKILL_UNCONFIRMED.to_owned()
            ),
        ]
    );
    assert!(world.there("lib/b/S/SKILL.md") && !world.there("lib/t/S/SKILL.md"));
    assert_eq!(world.kind("library/b/S"), Some(ItemKind::Skill));
    assert_eq!(world.text("lib/P.yaml"), before);
}

// ADR-0339 M110: an entry of a skill folder failing after the SKILL.md would have moved (it went first) leaves the
//   SKILL.md where it is — nothing planned it to leave.
#[test]
fn a_merge_whose_entry_fails_keeps_the_skill_md_that_would_have_moved() {
    let world = World::new();
    world.put("lib/b/S/SKILL.md", "---\nname: S\ndescription: d\n---\n");
    world.put("lib/b/S/x.md", "b");
    world.put("lib/t/S/other.md", "o");
    world.put("lib/P.yaml", &preset("skills:\n- library/b/S\n"));
    world.scan();
    let before = world.text("lib/P.yaml");
    lock(&world.disk.fail_renames).push((world.at("lib/b/S/x.md"), 0));

    let answer = world.mv(&["library/b/S"], "library/t", Some(OnConflict::Skip));

    let left: Vec<(String, String)> = done(&answer.items[0].outcome)
        .left
        .into_iter()
        .map(|(path, why)| (path, why.code))
        .collect();
    assert_eq!(
        left,
        [
            (
                "library/b/S/x.md".to_owned(),
                LIBRARY_WRITE_FAILED.to_owned()
            ),
            (
                "library/b/S/SKILL.md".to_owned(),
                SKILL_UNCONFIRMED.to_owned()
            ),
        ]
    );
    assert!(answer.mapping.is_empty());
    assert!(world.there("lib/b/S/SKILL.md"));
    assert_eq!(world.kind("library/b/S"), Some(ItemKind::Skill));
    assert_eq!(world.text("lib/P.yaml"), before);
}

// ADR-0339 M110 · ADR-0414 decision 1: a confirmed detach of a skill a merge was to leave behind drops nothing when
//   an earlier item of the call cleared the collision and the folder merged away whole — its references follow
//   the exact pair onto the destination skill.
#[test]
fn a_skill_folder_that_merged_away_whole_after_its_planned_leave_keeps_its_references() {
    let world = World::new();
    world.put("lib/b/S/SKILL.md", "---\nname: S\ndescription: d\n---\n");
    world.put("lib/b/S/x.md", "b");
    world.put("lib/t/S/x.md", "t");
    world.put("lib/P.yaml", &preset("skills:\n- library/b/S\n"));
    world.scan();
    let paths = ["library/t/S/x.md", "library/b/S"];
    let skip = Some(OnConflict::Skip);
    let (code, args) =
        refused(
            world
                .svc
                .move_items(&paths, "library/t", skip, false, false, None, None),
        );
    assert_eq!(code, SKILL_UNCONFIRMED);

    let answer = world
        .svc
        .move_items(
            &paths,
            "library/t",
            skip,
            true,
            true,
            Some(&digest_of(&args)),
            None,
        )
        .unwrap();

    done(&answer.items[0].outcome);
    done(&answer.items[1].outcome);
    assert!(!world.there("lib/b/S"));
    assert!(answer.detached.is_empty(), "{:?}", answer.detached);
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line.ends_with(" library/t/S")), "{p}");
    assert_eq!(world.kind("library/t/S"), Some(ItemKind::Skill));
}

// ADR-0409 decision 4: each pair maps what the pairs before it made of a reference — an entry merged into a folder
//   that a later item of the call moves on is followed to where it is now, by the preset files and the agents.
#[test]
fn references_and_agents_follow_every_pair_in_move_order() {
    let profile = agent(&["library/p/S/y/q.yaml"]);
    let id = profile.id;
    let world = World::with(vec![profile]);
    world.put("lib/p/S/y/f.md", "f");
    world.put("lib/p/S/y/q.yaml", &preset(""));
    world.put("lib/t/S/y/g.md", "g");
    world.put(
        "lib/P.yaml",
        &preset("instructions:\n- library/p/S/y/f.md\n"),
    );
    world.scan();

    let answer = world.mv(
        &["library/p/S", "library/t/S/y"],
        "library/t",
        Some(OnConflict::Skip),
    );

    done(&answer.items[0].outcome);
    assert_eq!(done(&answer.items[1].outcome).to, "library/t/y");
    assert_eq!(
        pairs(&answer),
        [
            ("library/p/S/y/f.md", "library/t/S/y/f.md"),
            ("library/p/S/y/q.yaml", "library/t/S/y/q.yaml"),
            ("library/t/S/y", "library/t/y"),
        ]
    );
    let p = world.text("lib/P.yaml");
    assert!(p.contains("library/t/y/f.md"), "{p}");
    assert_eq!(world.presets_of(id), ["library/t/y/q.yaml"]);
    assert_eq!(world.kind("library/t/y/q.yaml"), Some(ItemKind::Preset));
}

// ADR-0365: the git working tree of a skipped file is probed only through admitted folders — a folder that became
//   a link gives its file no tree, and nothing is asked behind it.
#[test]
fn a_skipped_file_behind_a_link_is_given_no_git_tree() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/d/keep.md", "k");
    world.put("lib/j/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.scan();
    fs::rename(world.at("lib/j"), world.at("keep/real")).unwrap();
    world.put(
        "keep/ext/P.yaml",
        &preset("instructions:\n- library/a.md\n"),
    );
    fs::create_dir_all(world.at("keep/ext/.git")).unwrap();
    world.link("keep/ext", "lib/j");

    let answer = world.mv(&["library/a.md"], "library/d", None);

    assert_eq!(answer.skipped.len(), 1, "{:?}", answer.skipped);
    assert_eq!(answer.skipped[0].path, "library/j/P.yaml");
    assert_eq!(answer.skipped[0].reason.code, PATH_THROUGH_LINK);
    assert!(answer.trees.is_empty(), "{:?}", answer.trees);
}

// ADR-0409 decision 5: an overwriting move judges its destination's trash again in the hold before its first
//   rename — a .trash broken after the call's check fails the item with nothing of it moved.
#[test]
fn an_overwrite_whose_trash_broke_before_the_hold_moves_nothing() {
    let world = World::new();
    world.put("lib/src/d/x.md", "x1");
    world.put("lib/src/d/y.md", "y1");
    world.put("lib/t/d/x.md", "x0");
    world.scan();
    let trash = world.at("lib/.trash");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || fs::write(trash, "not a folder").unwrap()));
    });

    let answer = world.mv(&["library/src/d"], "library/t", Some(OnConflict::Overwrite));

    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(world.text("lib/src/d/y.md"), "y1");
    assert!(!world.there("lib/t/d/y.md"));
    assert_eq!(world.text("lib/t/d/x.md"), "x0");
    assert!(answer.mapping.is_empty());
}

// ADR-0339 M110: the merge plan finds a skill left without its SKILL.md under keep-both (SKILL (2).md while an
//   entry stays), under overwrite (a file onto a folder stays) and in a nested folder — each asks first, nothing
//   moved; keep-both confirmed moves the SKILL.md to its keep-both name.
#[test]
fn the_merge_plan_finds_a_skill_left_under_keep_both_by_a_kind_mismatch_and_nested() {
    let ask = |world: &World, paths: &[&str], on_conflict: OnConflict| {
        let (code, args) = refused(world.svc.move_items(
            paths,
            "team",
            Some(on_conflict),
            false,
            false,
            None,
            None,
        ));
        assert_eq!(code, SKILL_UNCONFIRMED);
        assert_eq!(args["plan"]["presets"], json!(["library/P.yaml"]));
    };

    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/s/x.md", "mine");
    world.put("lib2/s/SKILL.md", "---\nname: other\ndescription: d\n---\n");
    world.put("lib2/s/x.md", "theirs");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();
    *lock(&world.disk.fail_stat) = Some(world.at("lib2/s/x.md"));
    ask(&world, &["library/s"], OnConflict::KeepBoth);
    assert!(!world.there("lib2/s/SKILL (2).md"));
    let answer = world
        .svc
        .move_items(
            &["library/s"],
            "team",
            Some(OnConflict::KeepBoth),
            true,
            false,
            None,
            None,
        )
        .unwrap();
    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left[0].0, "library/s/x.md");
    assert!(world.there("lib2/s/SKILL (2).md") && world.there("lib/s/x.md"));

    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/s/doc", "a file");
    world.put("lib2/s/doc/in.md", "in");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();
    ask(&world, &["library/s"], OnConflict::Overwrite);
    assert!(world.there("lib/s/SKILL.md") && !world.there("lib2/s/SKILL.md"));

    let world = World::new();
    world.put("lib/up/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/up/s/x.md", "mine");
    world.put("lib2/up/s/x.md", "theirs");
    world.put("lib/P.yaml", &preset("skills:\n- library/up/s\n"));
    world.scan();
    ask(&world, &["library/up"], OnConflict::Skip);
    assert!(world.there("lib/up/s/SKILL.md") && !world.there("lib2/up/s/SKILL.md"));
}

// ADR-0409 decision 2 · ADR-0414 decision 4: a collision that appears before the hold turns a merge into one that
//   leaves a referenced skill behind — the hold's plan asks with the fresh plan, nothing moved.
#[test]
fn a_merge_leave_appearing_before_the_hold_is_asked_with_the_fresh_plan() {
    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/s/x.md", "mine");
    world.put("lib2/s/other.md", "o");
    world.put("lib/P.yaml", &preset("skills:\n- library/s\n"));
    world.scan();
    let theirs = world.at("lib2/s/x.md");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || fs::write(theirs, "theirs").unwrap()));
    });

    let (code, fresh) = refused(world.svc.move_items(
        &["library/s"],
        "team",
        Some(OnConflict::Skip),
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/P.yaml"]));
    assert!(world.there("lib/s/SKILL.md") && world.there("lib/s/x.md"));
    assert!(!world.there("lib2/s/SKILL.md"));
}

// ADR-0339 M110: the merge plan reads the disk only for an item holding a skill — a plain folder merge lists its
//   source only in the merge itself and in the re-classification after it (the plan at the call and in the hold
//   would list it twice more).
#[test]
fn a_merge_without_a_skill_plans_nothing_from_disk() {
    let world = World::new();
    world.put("lib/src/d/x.md", "x");
    world.put("lib/t/d/y.md", "y");
    world.scan();

    done(
        &world
            .mv(&["library/src/d"], "library/t", Some(OnConflict::Skip))
            .items[0]
            .outcome,
    );

    let source = world.at("lib/src/d");
    let listed = lock(&world.disk.lists)
        .iter()
        .filter(|path| **path == source)
        .count();
    assert_eq!(listed, 2);
}

// ADR-0365 · ADR-0414 decision 5: the into-itself probe admits the item too — an item behind a link is refused
//   path-through-link by the hold and no canonical path is asked through the link.
#[test]
fn an_item_behind_a_link_is_refused_by_the_admission_never_probed_through() {
    let world = World::new();
    world.put("lib/j/d/x.md", "x");
    world.put("lib/t/keep.md", "k");
    world.scan();
    fs::rename(world.at("lib/j"), world.at("keep/real")).unwrap();
    world.put("keep/ext/d/x.md", "ext");
    world.link("keep/ext", "lib/j");

    let answer = world.mv(&["library/j/d"], "library/t", None);

    assert_eq!(failed_code(&answer.items[0].outcome), PATH_THROUGH_LINK);
    let link = world.at("lib/j");
    assert!(
        !lock(&world.probes.canonical)
            .iter()
            .any(|asked| asked.starts_with(&link)),
        "no canonical path asked through the link"
    );
    assert!(world.there("keep/ext/d/x.md") && !world.there("lib/t/d"));
}

// ADR-0339 M110: a SKILL.md that would stay anyway — taken under skip, a folder of its name there under overwrite —
//   answers its own reason, not skill-unconfirmed: no confirmation could move it.
#[test]
fn a_skill_md_that_stays_anyway_in_a_merge_answers_its_own_reason() {
    let codes = |answer: &MoveAnswer| -> Vec<(String, String)> {
        done(&answer.items[0].outcome)
            .left
            .into_iter()
            .map(|(path, why)| (path, why.code))
            .collect()
    };
    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/s/x.md", "mine");
    world.put("lib2/s/SKILL.md", "---\nname: other\ndescription: d\n---\n");
    world.put("lib2/s/x.md", "theirs");
    world.scan();

    let answer = world.mv(&["library/s"], "team", Some(OnConflict::Skip));

    assert_eq!(
        codes(&answer),
        [
            ("library/s/x.md".to_owned(), NAME_EXISTS.to_owned()),
            ("library/s/SKILL.md".to_owned(), NAME_EXISTS.to_owned()),
        ]
    );

    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/s/doc", "a file");
    world.put("lib2/s/SKILL.md/in.md", "in");
    world.put("lib2/s/doc/in.md", "in");
    world.scan();

    let answer = world.mv(&["library/s"], "team", Some(OnConflict::Overwrite));

    assert_eq!(
        codes(&answer),
        [
            ("library/s/doc".to_owned(), KIND_MISMATCH.to_owned()),
            ("library/s/SKILL.md".to_owned(), KIND_MISMATCH.to_owned()),
        ]
    );
    assert!(world.there("lib/s/SKILL.md"));
}

// ADR-0339 · ADR-0409 M7: a skill whose every entry merged into the destination keeps its references there even
//   when its empty folder cannot be removed — the folder is named in left, is no skill any more and maps exactly.
#[test]
fn a_merged_skill_whose_empty_folder_cannot_be_removed_still_maps_its_references() {
    let world = World::new();
    world.put("lib/src/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/src/s/w.md", "w");
    world.put("lib/t/s/other.md", "o");
    world.put("lib/P.yaml", &preset("skills:\n- library/src/s\n"));
    world.scan();
    lock(&world.disk.fail_remove).push(world.at("lib/src/s"));

    let answer = world.mv(&["library/src/s"], "library/t", Some(OnConflict::Skip));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.left.len(), 1, "{:?}", moved.left);
    assert_eq!(moved.left[0].0, "library/src/s");
    assert_eq!(moved.left[0].1.code, LIBRARY_WRITE_FAILED);
    assert!(world.there("lib/src/s"));
    assert_eq!(
        answer.mapping.last().unwrap(),
        &("library/src/s".to_owned(), "library/t/s".to_owned(), true)
    );
    let p = world.text("lib/P.yaml");
    assert!(p.lines().any(|line| line.ends_with(" library/t/s")), "{p}");
    assert_eq!(world.kind("library/src/s"), None);
    assert_eq!(world.kind("library/t/s"), Some(ItemKind::Skill));
}

// ── move across volumes ──

/// The reason of a failed outcome.
fn failure<T: std::fmt::Debug>(outcome: &Outcome<T>) -> Reason {
    match outcome {
        Outcome::Failed(why) => why.clone(),
        other => panic!("not failed: {other:?}"),
    }
}

/// The reason of a conflict.
fn conflict<T: std::fmt::Debug>(outcome: &Outcome<T>) -> Reason {
    match outcome {
        Outcome::Conflict(why) => why.clone(),
        other => panic!("no conflict: {other:?}"),
    }
}

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

// ADR-0409 decision 12 · ADR-0400 decision 25: an item whose destination is on another volume is copied whole — dot
//   entries and names no library takes included, modified times kept —, then its original goes into its own mount's
//   trash with a record, and the catalog and the references follow as for a move on one volume; no probe or staging
//   is left.
#[test]
fn a_move_across_volumes_copies_every_entry_then_trashes_the_original_and_follows_like_one_volume()
{
    let world = World::new();
    world.put("lib/d/a.md", "alpha");
    world.put("lib/d/.dot", "x");
    world.put("lib/d/e/notes.bin", "data");
    world.put("lib2/P.yaml", &preset("instructions:\n- library/d/a.md\n"));
    world.touch("lib/d/a.md", long_ago());
    world.scan();
    world.cross();

    let answer = world.mv(&["library/d"], "team", None);

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.to, "team/d");
    let original = moved.original.expect("the original's trash row");
    assert_eq!(
        (original.mount.as_str(), original.path.as_str()),
        ("library", "d")
    );
    assert_eq!(world.text("lib2/d/a.md"), "alpha");
    assert_eq!(world.text("lib2/d/.dot"), "x");
    assert_eq!(world.text("lib2/d/e/notes.bin"), "data");
    assert_eq!(world.modified("lib2/d/a.md"), long_ago());
    assert!(!world.there("lib/d"));
    assert_eq!(
        world.text(&format!("lib/.trash/{}/d/a.md", original.bundle)),
        "alpha"
    );
    match read_record(
        &FsStore,
        &world.at("lib"),
        &BundleId::parse(&original.bundle).unwrap(),
    ) {
        RecordRead::Roots(roots) => {
            assert_eq!(roots.len(), 1);
            assert_eq!(roots[0].root.path.as_str(), "d");
            assert_eq!(roots[0].root.staging, None);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        answer.mapping,
        [("library/d".to_owned(), "team/d".to_owned(), false)]
    );
    assert!(world.text("lib2/P.yaml").contains("- team/d/a.md"));
    assert_eq!(world.kind("library/d/a.md"), None);
    assert!(world.kind("team/d/a.md").is_some());
    assert!(world.temps("lib").is_empty() && world.temps("lib2").is_empty());
}

// ADR-0365: an item holding a link is refused across volumes, naming the link — nothing copied or moved.
#[test]
fn a_move_across_volumes_refuses_an_item_holding_links_and_copies_nothing() {
    let world = World::new();
    world.put("lib/d/a.md", "a");
    world.put("keep/k.md", "k");
    world.link("keep", "lib/d/linked");
    world.scan();
    world.cross();

    let answer = world.mv(&["library/d"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LINKS_INSIDE);
    assert_eq!(why.args["links"], json!(["library/d/linked"]));
    assert_eq!(world.text("lib/d/a.md"), "a");
    assert_eq!(world.text("keep/k.md"), "k");
    assert!(!world.there("lib2/d"));
    assert!(world.temps("lib2").is_empty(), "no staging");
}

// ADR-0409 decision 12: an item changed between its copy and its hold keeps both — the item as it is now and the
//   copy as it was made, named; nothing moves and the catalog stays.
#[test]
fn an_item_changed_during_its_copy_keeps_both_and_names_the_staging() {
    let world = World::new();
    world.put("lib/d/a.md", "a");
    world.put("lib/d/b.md", "b");
    world.scan();
    world.cross();
    let a = world.at("lib/d/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(a, "changed").unwrap()));

    let answer = world.mv(&["library/d"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(
        world.staged_text(&why.args, "a.md"),
        "a",
        "the copy as made"
    );
    assert_eq!(world.text("lib/d/a.md"), "changed");
    assert!(!world.there("lib2/d"));
    assert!(world.kind("library/d/a.md").is_some());
    assert!(answer.mapping.is_empty());
}

// ADR-0409 decision 12: a same-size edit of a racy file that keeps its tag (its modified time put back) is found by
//   its hash — the one check that can see it.
#[test]
fn a_same_size_edit_of_a_racy_file_keeping_its_tag_is_found_by_its_hash() {
    let world = World::new();
    world.put("lib/a.md", "aaaa");
    world.scan();
    world.cross();
    let a = world.at("lib/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        let then = fs::metadata(&a).unwrap().modified().unwrap();
        fs::write(&a, "bbbb").unwrap();
        fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(then))
            .unwrap();
    }));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(*lock(&world.disk.hashes), [world.at("lib/a.md")]);
    assert_eq!(world.staged_text(&why.args, ""), "aaaa");
    assert_eq!(world.text("lib/a.md"), "bbbb");
}

// ADR-0409 decision 12 · R2: in the hold only a file racy at copy time is read again — settled files are not.
#[test]
fn only_the_files_racy_at_copy_time_are_read_again_in_the_hold() {
    let world = World::new();
    world.put("lib/d/old.md", "o");
    world.put("lib/d/e/old2.md", "o2");
    world.put("lib/d/e/fresh.md", "f");
    world.touch("lib/d/old.md", long_ago());
    world.touch("lib/d/e/old2.md", long_ago());
    world.scan();
    world.cross();

    let answer = world.mv(&["library/d"], "team", None);

    done(&answer.items[0].outcome);
    assert_eq!(*lock(&world.disk.hashes), [world.at("lib/d/e/fresh.md")]);
}

// ADR-0409 decision 12: a hash that cannot be read in the hold fails the item with both kept.
#[test]
fn a_hash_that_fails_in_the_hold_fails_the_item_and_keeps_both() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    *lock(&world.disk.fail_hash) = Some(world.at("lib/a.md"));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LIBRARY_READ_FAILED);
    assert_eq!(world.staged_text(&why.args, ""), "a");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib2/a.md"));
}

// ADR-0409 M3: an original that cannot go into its trash in the hold leaves its copy in place too — walked into the
//   catalog, no reference re-pointed, both paths answered.
#[test]
fn an_original_that_cannot_be_trashed_in_the_hold_keeps_its_copy_walked_in_and_no_reference_follows(
) {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib2/P.yaml", &preset("instructions:\n- library/a.md\n"));
    world.scan();
    world.cross();
    let p = world.text("lib2/P.yaml");
    lock(&world.disk.fail_renames).push((world.at("lib/a.md"), 0));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LIBRARY_WRITE_FAILED);
    assert_eq!(why.args["copy"], "team/a.md");
    assert_eq!(world.text("lib2/a.md"), "a");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.kind("team/a.md").is_some(), "walked into the catalog");
    assert!(world.kind("library/a.md").is_some());
    assert!(answer.mapping.is_empty());
    assert_eq!(world.text("lib2/P.yaml"), p, "no reference re-pointed");
}

// ADR-0377 · ADR-0409 decision 12: a mount relocated during the copy keeps both — the copy stays where it was made.
#[test]
fn a_mount_relocated_during_the_copy_keeps_both() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let (svc, elsewhere) = (Arc::clone(&world.svc), world.at("lib3"));
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        svc.relocate_mount("team", &elsewhere, true).unwrap();
    }));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, TARGET_MOUNT_CHANGED);
    assert_eq!(world.staged_text(&why.args, ""), "a", "where it was made");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib3/a.md") && !world.there("lib2/a.md"));
}

// ADR-0409 M14 · decision 8: a copy that fails part-way goes into the destination mount's trash as a staging row
//   with its record, meant for the destination; the item stays.
#[test]
fn a_copy_that_fails_goes_into_the_destination_mounts_trash_as_a_staging_row() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    world.disk.fail_copy.store(true, Ordering::SeqCst);

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LIBRARY_WRITE_FAILED);
    assert_eq!(
        why.args["not_copied"], "library/a.md",
        "where the copy stopped"
    );
    let row = &why.args["staging_row"];
    assert_eq!(row["mount"], "team");
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert!(is_temp_name(path), "{path}");
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{path}")), "a");
    assert!(world.temps("lib2").is_empty());
    match read_record(
        &FsStore,
        &world.at("lib2"),
        &BundleId::parse(bundle).unwrap(),
    ) {
        RecordRead::Roots(roots) => {
            assert_eq!(roots[0].root.path.as_str(), path);
            let intended = roots[0].root.staging.as_ref().map(MountPath::as_str);
            assert_eq!(intended, Some("a.md"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib2/a.md"));
}

// ADR-0409 M14: a name that appears at the destination during the copy is the item's conflict, and its staging goes
//   into the destination mount's trash.
#[test]
fn a_name_taken_during_the_copy_is_a_conflict_and_the_staging_goes_into_the_trash() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let there = world.at("lib2/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(there, "other").unwrap()));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = conflict(&answer.items[0].outcome);
    assert_eq!(why.code, NAME_EXISTS);
    assert!(why.args["staging_row"].is_object(), "{}", why.args);
    assert_eq!(world.text("lib2/a.md"), "other");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.temps("lib2").is_empty());
}

// ADR-0339 decision 1 · ADR-0400 decision 25: an overwriting move across volumes puts the entry there into its
//   mount's trash and the original into its own.
#[test]
fn an_overwriting_move_across_volumes_trashes_the_entry_there_and_the_original() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.scan();
    world.cross();

    let answer = world.mv(&["library/a.md"], "team", Some(OnConflict::Overwrite));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.to, "team/a.md");
    let (displaced, original) = (&moved.trashed[0], moved.original.as_ref().unwrap());
    assert_eq!(
        (displaced.mount.as_str(), displaced.path.as_str()),
        ("team", "a.md")
    );
    assert_eq!(original.mount, "library");
    assert_eq!(world.text("lib2/a.md"), "new");
    assert_eq!(
        world.text(&format!("lib2/.trash/{}/a.md", displaced.bundle)),
        "old"
    );
    assert_eq!(
        world.text(&format!("lib/.trash/{}/a.md", original.bundle)),
        "new"
    );
    assert!(world.temps("lib2").is_empty());
}

// ADR-0339 decision 1: when the staging cannot take the overwritten name, the entry there comes back and the staging
//   goes into the trash; when that fails too, the answer names the trash row and the staging, both kept.
#[test]
fn an_overwriting_move_across_volumes_whose_rename_fails_puts_the_entry_back_or_names_both() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.scan();
    world.cross();
    // The staging's first rename (onto the taken name) passes; the next one, after the displacement, fails.
    *lock(&world.disk.fail_temp_rename) = Some((1, io::ErrorKind::Other));

    let answer = world.mv(&["library/a.md"], "team", Some(OnConflict::Overwrite));

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LIBRARY_WRITE_FAILED);
    assert!(why.args["staging_row"].is_object(), "{}", why.args);
    assert_eq!(world.text("lib2/a.md"), "old", "put back");
    assert_eq!(world.text("lib/a.md"), "new");
    assert!(world.temps("lib2").is_empty());

    let id = BundleId::parse("20261123T081500Z-a1b2c3").unwrap();
    WANTED_BUNDLE.with(|wanted| *wanted.borrow_mut() = Some(id.clone()));
    let row = world.at(&format!("lib2/.trash/{}/a.md", id.as_str()));
    lock(&world.disk.fail_renames).push((row, 0));
    *lock(&world.disk.fail_temp_rename) = Some((1, io::ErrorKind::Other));

    let answer = world.mv(&["library/a.md"], "team", Some(OnConflict::Overwrite));

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.args["trashed"]["bundle"], id.as_str());
    assert!(why.args["put_back"].is_string());
    assert_eq!(world.staged_text(&why.args, ""), "new", "the staging kept");
    assert_eq!(
        world.text(&format!("lib2/.trash/{}/a.md", id.as_str())),
        "old"
    );
    assert_eq!(world.text("lib/a.md"), "new");
}

// ADR-0409 decision 13: a move the probe found on one volume whose rename in the hold answers another volume — the
//   mounts changed under it — fails target-mount-changed, nothing moved.
#[test]
fn a_rename_in_the_hold_that_crosses_volumes_is_target_mount_changed() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let (disk, team) = (Arc::clone(&world.disk), world.at("lib2"));
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || *lock(&disk.volume) = Some(team)));
    });

    let answer = world.mv(&["library/a.md"], "team", None);

    assert_eq!(failed_code(&answer.items[0].outcome), TARGET_MOUNT_CHANGED);
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib2/a.md"));
}

// ADR-0409 decision 12: a same-name folder on another volume is not merged into — that item's conflict, nothing
//   copied; a taken name without on_conflict is answered before any copy too.
#[test]
fn a_move_across_volumes_onto_a_taken_name_answers_before_any_copy_and_never_merges() {
    let world = World::new();
    world.put("lib/d/a.md", "a");
    world.put("lib2/d/b.md", "b");
    world.put("lib/x.md", "x");
    world.put("lib2/x.md", "y");
    world.scan();
    world.cross();

    let answer = world.mv(&["library/d"], "team", Some(OnConflict::KeepBoth));
    assert_eq!(conflict(&answer.items[0].outcome).code, CROSSES_VOLUMES);
    let answer = world.mv(&["library/x.md"], "team", None);
    assert_eq!(conflict(&answer.items[0].outcome).code, NAME_EXISTS);

    assert_eq!(
        world.disk.copies.load(Ordering::SeqCst),
        0,
        "nothing copied"
    );
    assert!(!world.there("lib2/.trash"), "no staging made to trash");
    assert!(world.temps("lib2").is_empty());
    assert!(!world.there("lib2/d/a.md") && world.there("lib/d/a.md"));
    assert_eq!(world.text("lib2/x.md"), "y");
}

// ADR-0409 decision 13: one volume probe per (item's folder, destination folder) pair and none for a rename in its
//   own folder; on one volume nothing is left of it.
#[test]
fn the_volume_probe_runs_once_per_folder_pair_leaves_nothing_and_is_skipped_for_a_rename() {
    let world = World::new();
    world.put("lib/x/a.md", "a");
    world.put("lib/x/b.md", "b");
    world.put("lib/y/c.md", "c");
    fs::create_dir_all(world.at("lib/z")).unwrap();
    world.scan();
    let probes = |world: &World| {
        lock(&world.disk.made)
            .iter()
            .filter(|made| {
                made.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(is_temp_name)
            })
            .count()
    };

    let paths = ["library/x/a.md", "library/x/b.md", "library/y/c.md"];
    let answer = world.mv(&paths, "library/z", None);

    for item in &answer.items {
        done(&item.outcome);
    }
    assert_eq!(probes(&world), 2);
    for folder in ["lib/x", "lib/y", "lib/z"] {
        assert!(world.temps(folder).is_empty(), "{folder}");
    }
    done(&world.rename("library/z/a.md", "e.md").items[0].outcome);
    assert_eq!(probes(&world), 2, "none for a rename");
    assert_eq!(world.text("lib/z/e.md"), "a");
}

// ADR-0409 decision 13: a probe that fails other than by another volume fails its item with the code; the probe is
//   removed beside the item.
#[test]
fn a_volume_probe_that_fails_fails_its_item_and_leaves_nothing() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    *lock(&world.disk.fail_temp_rename) = Some((0, io::ErrorKind::Other));

    let answer = world.mv(&["library/a.md"], "team", None);

    assert_eq!(failed_code(&answer.items[0].outcome), LIBRARY_WRITE_FAILED);
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.temps("lib").is_empty() && world.temps("lib2").is_empty());
    assert_eq!(world.svc.gate.trash().waiting(), 0);
}

// ADR-0409 decision 5: across volumes the destination mount's trash (a failed copy goes there) and the item's own
//   (its original goes there) must be usable before any copy.
#[test]
fn an_unusable_trash_refuses_a_move_across_volumes_before_any_copy() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib2/.trash", "a file");
    world.scan();
    world.cross();

    let answer = world.mv(&["library/a.md"], "team", None);
    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert!(world.temps("lib2").is_empty());

    fs::remove_file(world.at("lib2/.trash")).unwrap();
    world.put("lib/.trash", "a file");
    let answer = world.mv(&["library/a.md"], "team", None);
    assert_eq!(failed_code(&answer.items[0].outcome), TRASH_UNUSABLE);
    assert!(world.temps("lib2").is_empty());
    assert!(!world.there("lib2/.trash"), "no staging made to trash");
    assert_eq!(
        world.disk.copies.load(Ordering::SeqCst),
        0,
        "nothing copied"
    );
    assert_eq!(world.text("lib/a.md"), "a");
}

// ADR-0409 decision 14: a move across volumes raises the waiting count after its probe and copy (the staging is
//   there before the count), just before its ticket, and lowers it after the hold; one refused before its ticket
//   leaves it at 0.
#[test]
fn a_move_across_volumes_raises_the_waiting_count_after_its_copy_just_before_its_ticket() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let trash = || world.svc.gate.trash();
    let (at_hook, reached) = mpsc::channel::<(usize, usize)>();
    let (go, proceed) = mpsc::channel::<()>();
    let (svc, team) = (Arc::clone(&world.svc), world.at("lib2"));
    let worker = on_thread(&world.svc, move |on| {
        BEFORE_HOLD.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                let staged = fs::read_dir(&team)
                    .unwrap()
                    .filter(|entry| {
                        is_temp_name(&entry.as_ref().unwrap().file_name().to_string_lossy())
                    })
                    .count();
                at_hook.send((svc.gate.trash().waiting(), staged)).unwrap();
                proceed.recv_timeout(Duration::from_secs(20)).unwrap();
            }));
        });
        on.move_items(&["library/a.md"], "team", None, false, false, None, None)
            .unwrap()
    });

    let (before, staged) = reached.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(before, 0, "not raised before the ticket");
    assert_eq!(staged, 1, "copied before the count");
    let guard = world.svc.gate.lib().write().unwrap();
    go.send(()).unwrap();
    trash().wait_until("the move waits at its write lock", |view| view.waiting == 1);
    assert!(!worker.is_finished());
    drop(guard);
    let answer = worker.join().unwrap();
    done(&answer.items[0].outcome);
    assert_eq!(trash().waiting(), 0, "lowered after the hold");

    world.put("lib/d/b.md", "b");
    world.put("keep/k.md", "k");
    world.link("keep", "lib/d/linked");
    let answer = world.mv(&["library/d"], "team", None);
    assert_eq!(failed_code(&answer.items[0].outcome), LINKS_INSIDE);
    assert_eq!(trash().waiting(), 0, "never raised");
}

// ADR-0409 decision 14: a hold that did not raise the waiting count and meets a trash step — a failed copy's staging
//   — never waits on the trash lock (an emptying holds it here): the staging stays where it is, named.
#[test]
fn an_unreserved_hold_leaves_a_failed_copys_staging_in_place_without_waiting() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    world.disk.fail_copy.store(true, Ordering::SeqCst);
    let emptying = world.svc.gate.trash().take_for_emptying();
    let (sent, answered) = mpsc::channel();
    let _worker = on_thread(&world.svc, move |on| {
        UNRESERVED.with(|unreserved| unreserved.set(true));
        let answer = on.move_items(&["library/a.md"], "team", None, false, false, None, None);
        sent.send(answer.unwrap()).unwrap();
    });

    let answer = answered
        .recv_timeout(Duration::from_secs(10))
        .expect("the move does not wait on the trash lock");
    drop(emptying);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.args["staging_kept"]["code"], TRASH_NOT_RESERVED);
    assert_eq!(world.staged_text(&why.args, ""), "a");
    assert_eq!(world.text("lib/a.md"), "a");
}

// ADR-0409 decision 12: an entry added to an item whose files are all settled is found by the listing compare
//   alone — both kept, nothing hashed.
#[test]
fn an_entry_added_to_a_settled_item_during_its_copy_is_found_by_the_listing() {
    let world = World::new();
    world.put("lib/d/a.md", "a");
    world.put("lib/d/b.md", "b");
    world.touch("lib/d/a.md", long_ago());
    world.touch("lib/d/b.md", long_ago());
    world.scan();
    world.cross();
    let new = world.at("lib/d/new.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(new, "n").unwrap()));

    let answer = world.mv(&["library/d"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(world.staged_text(&why.args, "a.md"), "a");
    assert!(lock(&world.disk.hashes).is_empty(), "no file re-read");
    assert!(world.there("lib/d/new.md") && !world.there("lib2/d"));
}

// ADR-0409 decision 12: a settled file rewritten to another size with its modified time put back is found by the
//   listing compare (its tag's size) — it is not racy, so no hash would see it.
#[test]
fn a_settled_file_rewritten_to_another_size_with_its_time_set_back_is_found_by_the_listing() {
    let world = World::new();
    world.put("lib/a.md", "aaaa");
    world.touch("lib/a.md", long_ago());
    world.scan();
    world.cross();
    let a = world.at("lib/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        fs::write(&a, "bb").unwrap();
        fs::File::options()
            .write(true)
            .open(&a)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(long_ago()))
            .unwrap();
    }));

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(world.staged_text(&why.args, ""), "aaaa");
    assert!(lock(&world.disk.hashes).is_empty(), "no file re-read");
    assert_eq!(world.text("lib/a.md"), "bb");
}

// ADR-0365 · ADR-0409 decision 12: a racy file's re-hash never reads through a folder of the item swapped for a link
//   after the hold's listing — even one whose target holds the same bytes: both kept.
#[test]
fn a_rehash_reads_nothing_through_a_folder_swapped_for_a_link_and_keeps_both() {
    let world = World::new();
    world.put("lib/d/sub/a.md", "a");
    world.put("keep/sub/a.md", "a");
    world.scan();
    world.cross();
    let (sub, target) = (world.at("lib/d/sub"), world.at("keep/sub"));
    lock(&world.links).push(sub.clone());
    *lock(&world.disk.before_hash) = Some((
        world.at("lib/d/sub/a.md"),
        Box::new(move || {
            fs::rename(&sub, sub.with_file_name("moved")).unwrap();
            link_dir(&target, &sub).unwrap();
        }),
    ));

    let answer = world.mv(&["library/d"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(world.staged_text(&why.args, "sub/a.md"), "a");
    assert!(!world.there("lib2/d"));
    assert_eq!(world.text("lib/d/moved/a.md"), "a");
}

// ADR-0409 decision 12: an item removed whole after its copy is a change, not an absence — its complete copy stays
//   where it was made, named, and nothing goes into a trash.
#[test]
fn an_item_removed_after_its_copy_keeps_the_copy_where_it_was_made() {
    let world = World::new();
    world.put("lib/d/a.md", "a");
    world.put("lib/d/e/b.md", "b");
    world.scan();
    world.cross();
    let d = world.at("lib/d");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::remove_dir_all(d).unwrap()));

    let answer = world.mv(&["library/d"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, SOURCE_CHANGED);
    assert_eq!(world.staged_text(&why.args, "a.md"), "a");
    assert_eq!(world.staged_text(&why.args, "e/b.md"), "b");
    assert!(why.args.get("staging_row").is_none(), "{}", why.args);
    assert!(!world.there("lib2/.trash") && !world.there("lib2/d"));
}

// ADR-0377 · ADR-0409 M14: a client's root generation gone stale during the copy is judged in the hold — the call
//   is refused naming its staging: in its mount's trash as a staging row while that mount is where the copy went,
//   else kept where it was made.
#[test]
fn a_root_generation_gone_stale_during_the_copy_refuses_naming_the_staging() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let (svc, other) = (Arc::clone(&world.svc), world.at("lib3"));
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        svc.add_mount("other", &other, true).unwrap();
    }));

    let (code, args) =
        refused(world.mv_at(&["library/a.md"], "team", world.svc.gate.numbers().root));

    assert_eq!(code, ROOT_GENERATION_STALE);
    let staging = &args["stagings"][0];
    assert_eq!(staging["path"], "library/a.md");
    let row = &staging["staging_row"];
    assert_eq!(row["mount"], "team", "{args}");
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{path}")), "a");
    assert!(world.temps("lib2").is_empty());
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib2/a.md"));

    let (svc, elsewhere) = (Arc::clone(&world.svc), world.at("lib4"));
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        svc.relocate_mount("team", &elsewhere, true).unwrap();
    }));
    let (code, args) =
        refused(world.mv_at(&["library/a.md"], "team", world.svc.gate.numbers().root));

    assert_eq!(code, ROOT_GENERATION_STALE);
    let staging = &args["stagings"][0];
    assert!(staging.get("staging_row").is_none(), "{args}");
    assert_eq!(
        world.staged_text(staging, ""),
        "a",
        "kept where it was made"
    );
    assert_eq!(world.text("lib/a.md"), "a");
}

// ADR-0409 decision 12 · M14: a refusal of the whole call in the hold keeps a complete staging whose item went away
//   during the copy — it may be all that is left of it — and names it by its disk path; nothing goes to a trash.
#[test]
fn a_whole_call_refusal_keeps_a_complete_staging_whose_item_is_gone() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let (svc, other, a) = (
        Arc::clone(&world.svc),
        world.at("lib3"),
        world.at("lib/a.md"),
    );
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        fs::remove_file(a).unwrap();
        svc.add_mount("other", &other, true).unwrap();
    }));

    let generation = world.svc.gate.numbers().root;
    let (code, args) = refused(world.mv_at(&["library/a.md"], "team", generation));

    assert_eq!(code, ROOT_GENERATION_STALE);
    let staging = &args["stagings"][0];
    assert!(staging.get("staging_row").is_none(), "{args}");
    assert_eq!(
        world.staged_text(staging, ""),
        "a",
        "kept where it was made"
    );
    assert!(!world.there("lib2/.trash"));
}

// ADR-0409 decision 2 · M14: a SKILL.md judgement that fails in the hold after the copy refuses the call with the
//   fresh plan, its staging in the destination mount's trash as a staging row and named.
#[test]
fn a_skill_md_judged_again_in_the_hold_after_its_copy_names_its_trashed_staging() {
    let world = World::new();
    world.put("lib/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    world.cross();
    let svc = Arc::clone(&world.svc);
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let entries = AddEntries::Items(vec![NewItem {
                path: "library/s".to_owned(),
                backend: None,
            }]);
            svc.preset_add(&lp("library/S.yaml"), &entries, None, None)
                .unwrap();
        }));
    });

    let (code, fresh) = refused(world.svc.move_items(
        &["library/s/SKILL.md"],
        "team",
        None,
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, SKILL_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/S.yaml"]));
    let row = &fresh["stagings"][0]["staging_row"];
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert!(world
        .text(&format!("lib2/.trash/{bundle}/{path}"))
        .contains("name: s"));
    assert!(world.temps("lib2").is_empty());
    assert!(world.there("lib/s/SKILL.md") && !world.there("lib2/SKILL.md"));
}

// ADR-0420 decision 14 · M14: a hooks.json judgement that fails in the hold after the copy refuses the call
//   hook-unconfirmed with the fresh plan, its staging in the destination mount's trash as a staging row and named.
#[test]
fn a_hooks_json_judged_again_in_the_hold_after_its_copy_names_its_trashed_staging() {
    let world = World::new();
    world.put("lib/h/hooks.json", HOOK);
    world.put("lib/S.yaml", &preset(""));
    world.scan();
    world.cross();
    let svc = Arc::clone(&world.svc);
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            let entries = AddEntries::Items(vec![NewItem {
                path: "library/h".to_owned(),
                backend: None,
            }]);
            svc.preset_add(&lp("library/S.yaml"), &entries, None, None)
                .unwrap();
        }));
    });

    let (code, fresh) = refused(world.svc.move_items(
        &["library/h/hooks.json"],
        "team",
        None,
        false,
        false,
        None,
        None,
    ));

    assert_eq!(code, HOOK_UNCONFIRMED);
    assert_eq!(fresh["plan"]["presets"], json!(["library/S.yaml"]));
    let row = &fresh["stagings"][0]["staging_row"];
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{path}")), HOOK);
    assert!(world.temps("lib2").is_empty());
    assert!(world.there("lib/h/hooks.json") && !world.there("lib2/hooks.json"));
}

// Names near the 255-unit limit: the probe and the staging are named from short bases, so a 250-unit name moves
//   across volumes like any other.
#[test]
fn an_item_whose_name_is_near_the_length_limit_moves_across_volumes() {
    let world = World::new();
    let name = format!("{}.md", "a".repeat(247));
    world.put(&format!("lib/{name}"), "long");
    world.scan();
    world.cross();

    let answer = world.mv(&[&format!("library/{name}")], "team", None);

    assert_eq!(done(&answer.items[0].outcome).to, format!("team/{name}"));
    assert_eq!(world.text(&format!("lib2/{name}")), "long");
    assert!(world.temps("lib").is_empty() && world.temps("lib2").is_empty());
}

// ADR-0409 decision 12: keep both across volumes places the copy under the next free name, then trashes the
//   original; the entry there stays.
#[test]
fn keep_both_across_volumes_places_the_copy_under_the_next_name() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.scan();
    world.cross();

    let answer = world.mv(&["library/a.md"], "team", Some(OnConflict::KeepBoth));

    let moved = done(&answer.items[0].outcome);
    assert_eq!(moved.to, "team/a (2).md");
    assert!(moved.original.is_some());
    assert_eq!(world.text("lib2/a (2).md"), "new");
    assert_eq!(world.text("lib2/a.md"), "old");
    assert!(!world.there("lib/a.md"));
    assert_eq!(
        answer.mapping,
        [("library/a.md".to_owned(), "team/a (2).md".to_owned(), false)]
    );
}

// ADR-0409 M14: a name that appears during the copy under skip skips the item and names its staging, which went into
//   the destination mount's trash.
#[test]
fn a_name_taken_during_the_copy_under_skip_skips_naming_the_trashed_staging() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let there = world.at("lib2/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(there, "other").unwrap()));

    let answer = world.mv(&["library/a.md"], "team", Some(OnConflict::Skip));

    let Outcome::Skipped(Skip::TakenDuringCopy { path, staging }) = &answer.items[0].outcome else {
        panic!("{:?}", answer.items[0].outcome);
    };
    assert_eq!(path, "team/a.md");
    let row = &staging["staging_row"];
    let (bundle, rest) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{rest}")), "a");
    assert_eq!(world.text("lib2/a.md"), "other");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.temps("lib2").is_empty());
}

// ADR-0409 decision 5: the item's own mount's trash broken between the copy and the hold fails the item before any
//   rename — its staging into the destination mount's trash, nothing placed.
#[test]
fn an_original_trash_broken_before_the_hold_fails_the_item_and_trashes_its_staging() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let trash = world.at("lib/.trash");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || fs::write(trash, "a file").unwrap()));
    });

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, TRASH_UNUSABLE);
    assert!(why.args["staging_row"].is_object(), "{}", why.args);
    assert!(!world.there("lib2/a.md"), "nothing placed");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.temps("lib2").is_empty());
}

// T-129 · ADR-0409 decision 5: the destination mount's trash broken between the copy and the hold fails a staged
//   item that is no overwrite before any rename — nothing placed, the original where it was, the staging kept where
//   it was made and named.
#[test]
fn a_destination_trash_broken_before_the_hold_fails_a_staged_item_that_is_no_overwrite() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.cross();
    let trash = world.at("lib2/.trash");
    BEFORE_HOLD.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || fs::write(trash, "a file").unwrap()));
    });

    let answer = world.mv(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, TRASH_UNUSABLE);
    assert_eq!(why.args["mount"], "team", "{}", why.args);
    assert!(why.args["staging_kept"].is_object(), "{}", why.args);
    assert!(
        why.args["staging"]
            .as_str()
            .is_some_and(|at| at.starts_with("team/")),
        "{}",
        why.args
    );
    let staging = why.args["staging_disk"]
        .as_str()
        .expect("the staging's disk path");
    assert!(
        Path::new(staging).starts_with(world.at("lib2")) && Path::new(staging).exists(),
        "kept where it was made: {staging}"
    );
    assert!(!world.there("lib2/a.md"), "nothing placed");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(!world.there("lib/.trash"), "the original was not trashed");
}

// ADR-0409: a staged item whose source an earlier item of the call displaced fails not-found, its staging into the
//   trash as a staging row; the earlier item stands.
#[test]
fn a_staged_item_whose_source_an_earlier_item_replaced_fails_not_found() {
    let world = World::new();
    world.put("lib/p/d/e.md", "p");
    world.put("lib/t/d/e.md", "t");
    world.scan();
    // Only the second item's probe (out of lib/t/d) answers another volume.
    *lock(&world.disk.cross_from) = Some(world.at("lib/t/d"));

    let answer = world.mv(
        &["library/p/d", "library/t/d/e.md"],
        "library/t",
        Some(OnConflict::Overwrite),
    );

    assert_eq!(done(&answer.items[0].outcome).trashed.len(), 1);
    let why = failure(&answer.items[1].outcome);
    assert_eq!(why.code, NOT_FOUND);
    assert!(why.args["staging_row"].is_object(), "{}", why.args);
    assert_eq!(
        world.disk.copies.load(Ordering::SeqCst),
        1,
        "the second item was copied"
    );
    assert_eq!(world.text("lib/t/d/e.md"), "p");
    assert!(!world.there("lib/t/e.md"));
    assert!(world.temps("lib/t").is_empty());
}

// ADR-0409 decisions 12 and 13 on two real volumes: the probe answers another volume, and the move copies, checks
//   and trashes the original. ENGRAM_SECOND_VOLUME names a folder on another volume than the temp folder.
#[test]
#[ignore = "needs a folder on a second volume in ENGRAM_SECOND_VOLUME"]
fn a_move_between_two_real_volumes_copies_and_trashes_the_original() {
    let elsewhere = std::env::var("ENGRAM_SECOND_VOLUME").expect("a folder on a second volume");
    let world = World::across(Path::new(&elsewhere));
    world.put("lib/d/a.md", "alpha");
    world.put("lib/d/e/b.md", "bee");
    world.scan();

    let answer = world.mv(&["library/d"], "team", None);

    let moved = done(&answer.items[0].outcome);
    assert!(moved.original.is_some());
    assert_eq!(world.text("lib2/d/e/b.md"), "bee");
    assert!(!world.there("lib/d"));
    assert!(world.kind("team/d/a.md").is_some());
    assert!(world.temps("lib").is_empty() && world.temps("lib2").is_empty());
}

// ── copy ──

// ADR-0409 decision 12 · M3: a copy — across mounts and inside one — stages every entry (dot entries and names no
//   library takes included, modified times kept), places it, and the catalog has it right after the call; the
//   original stays and no reference, agent or trash is touched.
#[test]
fn a_copy_stages_every_entry_places_it_and_walks_it_in_following_no_reference() {
    let world = World::new();
    world.put("lib/d/a.md", "alpha");
    world.put("lib/d/.dot", "x");
    world.put("lib/d/e/notes.bin", "data");
    let listing = preset("instructions:\n- library/d/a.md\n");
    world.put("lib2/P.yaml", &listing);
    world.touch("lib/d/a.md", long_ago());
    world.scan();
    let change = world.svc.gate.numbers().change;

    let answer = world.cp(&["library/d"], "team", None);

    let copied = done(&answer.items[0].outcome);
    assert!(
        world.svc.gate.numbers().change > change,
        "the hold raised the change number"
    );
    assert_eq!((copied.to.as_str(), copied.trashed), ("team/d", None));
    assert_eq!(world.text("lib2/d/a.md"), "alpha");
    assert_eq!(world.text("lib2/d/.dot"), "x");
    assert_eq!(world.text("lib2/d/e/notes.bin"), "data");
    assert_eq!(world.modified("lib2/d/a.md"), long_ago());
    assert_eq!(world.text("lib/d/a.md"), "alpha", "the original stays");
    assert!(
        world.kind("team/d/a.md").is_some(),
        "walked in before the answer"
    );
    assert!(world.kind("library/d/a.md").is_some());
    assert_eq!(world.text("lib2/P.yaml"), listing, "no reference follows");
    assert!(lock(&world.port.renamed).is_empty(), "no agent step");
    assert!(!world.there("lib2/.trash") && !world.there("lib/.trash"));
    assert!(world.temps("lib").is_empty() && world.temps("lib2").is_empty());

    let answer = world.cp(&["library/d/a.md"], "library", None);

    assert_eq!(done(&answer.items[0].outcome).to, "library/a.md");
    assert_eq!(world.text("lib/a.md"), "alpha");
    assert!(world.kind("library/a.md").is_some());
    assert!(world.temps("lib").is_empty() && world.temps("lib/d").is_empty());
}

// ADR-0409 decision 3 (UD3): a copy into its item's own folder is named ` - Copy`, then ` - Copy (2)` — before a
//   file's extension, after a folder's name — whatever `on_conflict` says; the item itself is never replaced.
#[test]
fn a_copy_into_its_own_folder_is_named_copy_then_copy_2_whatever_on_conflict_says() {
    let world = World::new();
    world.put("lib/r.md", "r");
    world.put("lib/d/x.md", "x");
    world.scan();

    let first = world.cp(&["library/r.md"], "library", None);
    let second = world.cp(&["library/r.md"], "library", Some(OnConflict::Overwrite));
    let folder = world.cp(&["library/d"], "library", Some(OnConflict::KeepBoth));

    assert_eq!(done(&first.items[0].outcome).to, "library/r - Copy.md");
    assert_eq!(done(&second.items[0].outcome).to, "library/r - Copy (2).md");
    assert_eq!(done(&folder.items[0].outcome).to, "library/d - Copy");
    assert_eq!(world.text("lib/r.md"), "r");
    assert_eq!(world.text("lib/r - Copy.md"), "r");
    assert_eq!(world.text("lib/r - Copy (2).md"), "r");
    assert_eq!(world.text("lib/d - Copy/x.md"), "x");
    assert!(world.kind("library/r - Copy (2).md").is_some());
    assert!(world.kind("library/d - Copy/x.md").is_some());
    assert!(!world.there("lib/.trash"), "nothing overwritten");
    assert!(world.temps("lib").is_empty());
}

// ADR-0409: a copy into its item itself or into a folder below it is refused `into-itself` before anything is
//   copied.
#[test]
fn a_copy_into_its_own_descendant_is_refused_into_itself_and_copies_nothing() {
    let world = World::new();
    world.put("lib/d/e/x.md", "x");
    world.scan();

    let into = world.cp(&["library/d"], "library/d", None);
    let below = world.cp(&["library/d"], "library/d/e", Some(OnConflict::KeepBoth));

    for answer in [&into, &below] {
        let why = failure(&answer.items[0].outcome);
        assert_eq!(why.code, INTO_ITSELF, "{why:?}");
    }
    assert_eq!(world.disk.copies.load(Ordering::SeqCst), 0);
    assert!(world.temps("lib/d").is_empty() && world.temps("lib/d/e").is_empty());
    assert!(!world.there("lib/d/d") && !world.there("lib/d/e/d"));
}

// T-130 · ADR-0409: the spelling check alone refuses a copy into its own descendant where the canonical probe does
//   not ask — a folder the catalog does not hold yet (made after the scan).
#[test]
fn a_copy_into_a_descendant_of_a_folder_the_catalog_lacks_is_refused_by_its_spelling() {
    let world = World::new();
    world.put("lib/keep.md", "k");
    world.scan();
    world.put("lib/d/e/x.md", "x");

    let answer = world.cp(&["library/d"], "library/d/e", None);

    assert_eq!(failed_code(&answer.items[0].outcome), INTO_ITSELF);
    assert_eq!(world.disk.copies.load(Ordering::SeqCst), 0);
    assert!(world.temps("lib/d/e").is_empty());
    assert!(!world.there("lib/d/e/d"));
}

// ADR-0409 decision 10: a copy never replaces a taken name unless told to overwrite — a taken name answers before
//   any copy (conflict, skip, a kind mismatch, a same-name folder never merged), keep-both takes the next name.
#[test]
fn a_copy_never_overwrites_and_answers_a_taken_name_before_copying() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.put("lib/d/x.md", "x");
    world.put("lib2/d/y.md", "y");
    world.put("lib/k.md", "k");
    world.put("lib2/k.md/inner.md", "folder");
    world.scan();

    let none = world.cp(&["library/a.md"], "team", None);
    let skip = world.cp(&["library/a.md"], "team", Some(OnConflict::Skip));
    let merge = world.cp(&["library/d"], "team", Some(OnConflict::Overwrite));
    let mixed = world.cp(&["library/k.md"], "team", Some(OnConflict::Overwrite));

    assert_eq!(conflict(&none.items[0].outcome).code, NAME_EXISTS);
    assert_eq!(
        skip.items[0].outcome,
        Outcome::Skipped(Skip::Taken("team/a.md".to_owned()))
    );
    assert_eq!(conflict(&merge.items[0].outcome).code, COPY_MERGE_REFUSED);
    assert_eq!(conflict(&mixed.items[0].outcome).code, KIND_MISMATCH);
    assert_eq!(
        world.disk.copies.load(Ordering::SeqCst),
        0,
        "nothing copied"
    );
    assert_eq!(world.text("lib2/a.md"), "old");
    assert!(!world.there("lib2/d/x.md"), "never merged");

    let kept = world.cp(&["library/a.md"], "team", Some(OnConflict::KeepBoth));

    assert_eq!(done(&kept.items[0].outcome).to, "team/a (2).md");
    assert_eq!(world.text("lib2/a (2).md"), "new");
    assert_eq!(world.text("lib2/a.md"), "old");
    assert!(world.temps("lib2").is_empty() && !world.there("lib2/.trash"));
}

// ADR-0339 decision 1: an overwriting copy puts the entry there into its mount's trash, then takes its name; the
//   original stays.
#[test]
fn an_overwriting_copy_puts_the_entry_there_into_its_trash_and_takes_its_name() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.scan();

    let answer = world.cp(&["library/a.md"], "team", Some(OnConflict::Overwrite));

    let copied = done(&answer.items[0].outcome);
    assert_eq!(copied.to, "team/a.md");
    let row = copied.trashed.expect("the displaced entry's row");
    assert_eq!((row.mount.as_str(), row.path.as_str()), ("team", "a.md"));
    assert_eq!(
        world.text(&format!("lib2/.trash/{}/a.md", row.bundle)),
        "old"
    );
    assert_eq!(world.text("lib2/a.md"), "new");
    assert_eq!(world.text("lib/a.md"), "new");
    assert!(world.kind("team/a.md").is_some());
    assert!(world.temps("lib2").is_empty());
}

// ADR-0409 decision 10 · M14: a name that appears at the destination during the copy is never replaced — the item's
//   conflict, its staging into the destination mount's trash; under skip it is skipped naming the staging.
#[test]
fn a_name_taken_during_a_copy_is_never_replaced_and_the_staging_goes_into_the_trash() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let there = world.at("lib2/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(there, "other").unwrap()));

    let answer = world.cp(&["library/a.md"], "team", None);

    let why = conflict(&answer.items[0].outcome);
    assert_eq!(why.code, NAME_EXISTS);
    assert_eq!(why.args["path"], "team/a.md");
    assert!(why.args["staging_row"].is_object(), "{}", why.args);
    assert_eq!(world.text("lib2/a.md"), "other");

    world.put("lib/b.md", "b");
    let there = world.at("lib2/b.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || fs::write(there, "other").unwrap()));
    let answer = world.cp(&["library/b.md"], "team", Some(OnConflict::Skip));

    match &answer.items[0].outcome {
        Outcome::Skipped(Skip::TakenDuringCopy { path, staging }) => {
            assert_eq!(path, "team/b.md");
            assert!(staging["staging_row"].is_object(), "{staging}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(world.text("lib2/b.md"), "other");
    assert_eq!(world.text("lib/a.md"), "a");
    assert!(world.temps("lib2").is_empty());
}

// ADR-0409 decision 12: a copy compares nothing with its source — an edit after the copy leaves the copy as made,
//   and nothing is hashed again in the hold.
#[test]
fn a_copy_places_what_it_copied_without_comparing_the_source_again() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let source = world.at("lib/a.md");
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        fs::write(source, "changed later").unwrap()
    }));

    let answer = world.cp(&["library/a.md"], "team", None);

    assert_eq!(done(&answer.items[0].outcome).to, "team/a.md");
    assert_eq!(world.text("lib2/a.md"), "a");
    assert_eq!(world.text("lib/a.md"), "changed later");
    assert!(lock(&world.disk.hashes).is_empty(), "no source compare");
}

// ADR-0520 decision 1: a copy from or into the built-in mount is an ordinary copy — each item keeps its own name, a
//   folder is copied as a folder; `built-in` itself is a mount's top and another path there is not found as a source,
//   and a copy into it lands there.
#[test]
fn a_copy_from_or_into_the_builtin_mount_is_an_ordinary_copy() {
    let builtin = crate::defaults::fixtures::full();
    let world = World::with_builtin(builtin.path());
    world.scan();

    let answer = world.cp(
        &["built-in/presets/default.yaml", "built-in/settings"],
        "library",
        None,
    );

    let to: Vec<String> = answer
        .items
        .iter()
        .map(|item| done(&item.outcome).to)
        .collect();
    assert_eq!(to, ["library/default.yaml", "library/settings"]);
    assert_eq!(
        world.text("lib/default.yaml"),
        crate::defaults::fixtures::DEFAULT_PRESET
    );
    assert_eq!(
        world.text("lib/settings/default.yaml"),
        crate::defaults::fixtures::DEFAULT_SETTINGS
    );
    assert_eq!(world.kind("library/default.yaml"), Some(ItemKind::Preset));
    assert_eq!(
        world.kind("library/settings/default.yaml"),
        Some(ItemKind::Settings)
    );
    assert!(world.temps("lib").is_empty() && world.temps("lib/settings").is_empty());

    let answer = world.cp(&["built-in", "built-in/nope"], "team", None);
    let codes: Vec<String> = answer
        .items
        .iter()
        .map(|item| failed_code(&item.outcome))
        .collect();
    assert_eq!(codes, [VIRTUAL_ROOT_READ_ONLY, NOT_FOUND]);
    let answer = world.cp(&["library/default.yaml"], "built-in", None);
    assert_eq!(done(&answer.items[0].outcome).to, "built-in/default.yaml");
    assert_eq!(world.kind("built-in/default.yaml"), Some(ItemKind::Preset));
    assert_eq!(
        fs::read_to_string(builtin.path().join("default.yaml")).unwrap(),
        crate::defaults::fixtures::DEFAULT_PRESET
    );
}

// ADR-0520 decisions 1 and 3: inside the built-in mount a rename, a move and a delete work as in a user mount — a
//   delete goes into the built-in's own `.trash`, the trash view lists it, and a restore brings it back.
#[test]
fn rename_move_delete_and_restore_inside_the_builtin_mount_work_as_in_a_user_mount() {
    let builtin = crate::defaults::fixtures::full();
    fs::write(builtin.path().join("instructions").join("extra.md"), "x").unwrap();
    let world = World::with_builtin(builtin.path());
    world.scan();

    let renamed = world.rename("built-in/instructions/extra.md", "mine.md");
    assert_eq!(
        done(&renamed.items[0].outcome).to,
        "built-in/instructions/mine.md"
    );
    let moved = world.mv(&["built-in/instructions/mine.md"], "built-in/presets", None);
    assert_eq!(done(&moved.items[0].outcome).to, "built-in/presets/mine.md");
    assert_eq!(
        world.kind("built-in/presets/mine.md"),
        Some(ItemKind::Instruction)
    );

    let answer = world.delete(&["built-in/presets/mine.md"]);
    let row = done(&answer.items[0].outcome);
    assert_eq!(
        (row.mount.as_str(), row.path.as_str()),
        ("built-in", "presets/mine.md")
    );
    assert!(builtin
        .path()
        .join(".trash")
        .join(&row.bundle)
        .join("presets")
        .join("mine.md")
        .is_file());
    assert_eq!(world.kind("built-in/presets/mine.md"), None);
    let view = world.view();
    let listed = view
        .mounts
        .iter()
        .find(|mount| mount.mount.as_str() == "built-in")
        .expect("the built-in's trash is listed");
    assert!(
        matches!(&listed.view, Ok(bundles) if bundles.len() == 1),
        "{:?}",
        listed.view
    );

    let restored = world.svc.restore(&[row.clone()], false, None).unwrap();
    assert_eq!(
        restored.items[0].outcome,
        Outcome::Done("built-in/presets/mine.md".to_owned())
    );
    assert_eq!(
        world.kind("built-in/presets/mine.md"),
        Some(ItemKind::Instruction)
    );
}

/// The digest the built-in copy's record keeps for `path` (a shipped path); `None` = no entry, `Some(None)` = the
/// user's file.
fn recorded(world: &World, path: &str) -> Option<Option<String>> {
    let record = world.at("state").join(crate::defaults::DIGEST_RECORD_FILE);
    let doc: Value = serde_json::from_str(&fs::read_to_string(record).unwrap()).unwrap();
    doc["files"]
        .get(path)
        .map(|digest| digest.as_str().map(str::to_owned))
}

/// Sets the record entry of `path` (a shipped path) to `digest` (`null` = the user's file).
fn seed_record(world: &World, path: &str, digest: Value) {
    let record = world.at("state").join(crate::defaults::DIGEST_RECORD_FILE);
    let mut doc: Value = serde_json::from_str(&fs::read_to_string(&record).unwrap()).unwrap();
    doc["files"][path] = digest;
    fs::write(record, serde_json::to_vec_pretty(&doc).unwrap()).unwrap();
}

/// The built-in row's `deleted_defaults` in `library.status`.
fn missing_defaults(world: &World) -> Option<usize> {
    world
        .svc
        .status()
        .mounts
        .iter()
        .find(|row| row.builtin)
        .unwrap()
        .deleted_defaults
}

/// The `default_state` of the row `path` in its folder's `library.list` answer.
fn listed_state(world: &World, path: &str) -> Option<crate::defaults::DefaultState> {
    let path = lp(path);
    let answer = world.svc.list(path.parent().as_ref()).unwrap();
    answer
        .rows
        .into_iter()
        .find(|row| row.path == path.as_str())
        .unwrap_or_else(|| panic!("{} is listed", path.as_str()))
        .default_state
}

// ADR-0515 decision 4 · ADR-0520 decision 3: `restoreDefault` puts the edited file into the built-in's `.trash`
//   first, then copies the shipped original in and records it as Engram's; a second call finds the original and does
//   nothing. The rows say edited, then same — from the catalog: a change on disk no scan has seen does not show.
#[test]
fn restore_default_trashes_the_edited_file_then_copies_the_original_and_records_it() {
    use crate::defaults::{fixtures, DefaultState};
    let shipped = fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.put(
        "copy/presets/default.yaml",
        "kind: preset\nversion: 1\ndescription: mine\n",
    );
    world.put("lib/x.md", "x");
    world.scan();
    assert_eq!(
        listed_state(&world, "built-in/presets/default.yaml"),
        Some(DefaultState::Edited)
    );
    assert_eq!(
        listed_state(&world, "built-in/settings/default.yaml"),
        Some(DefaultState::Same)
    );
    assert_eq!(
        listed_state(&world, "library/x.md"),
        None,
        "no shipped original"
    );

    // The start recorded the shipped digest already; an entry saying "the user's" proves the restore records it.
    seed_record(&world, "presets/default.yaml", Value::Null);
    assert_eq!(recorded(&world, "presets/default.yaml"), Some(None));
    let answer = world
        .svc
        .restore_default("built-in/presets/default.yaml", None)
        .unwrap();
    assert!(answer.restored);
    let row = answer.trashed.expect("the edit went to the trash");
    assert_eq!(
        (row.mount.as_str(), row.path.as_str()),
        ("built-in", "presets/default.yaml")
    );
    assert_eq!(
        world.text(&format!("copy/.trash/{}/presets/default.yaml", row.bundle)),
        "kind: preset\nversion: 1\ndescription: mine\n"
    );
    assert_eq!(
        world.text("copy/presets/default.yaml"),
        fixtures::DEFAULT_PRESET
    );
    assert_eq!(
        recorded(&world, "presets/default.yaml"),
        Some(Some(crate::launch::sha256_hex(
            fixtures::DEFAULT_PRESET.as_bytes()
        )))
    );
    assert_eq!(
        listed_state(&world, "built-in/presets/default.yaml"),
        Some(DefaultState::Same)
    );

    let again = world
        .svc
        .restore_default("built-in/presets/default.yaml", None)
        .unwrap();
    assert!(!again.restored && again.trashed.is_none());

    // The catalog decides the row: an edit on disk no scan has seen yet is not shown.
    world.put("copy/presets/default.yaml", "changed behind the catalog");
    assert_eq!(
        listed_state(&world, "built-in/presets/default.yaml"),
        Some(DefaultState::Same)
    );
}

// ADR-0515 decision 4: only a shipped file's path can be restored — another path in the built-in, a user mount's
//   path, are `no-shipped-original`, nothing written.
#[test]
fn restore_default_of_a_path_with_no_shipped_original_is_refused() {
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.put("copy/presets/mine.yaml", "kind: preset\nversion: 1\n");
    world.scan();
    for path in ["built-in/presets/mine.yaml", "library/presets/default.yaml"] {
        let (code, args) = refused(world.svc.restore_default(path, None));
        assert_eq!(code, crate::defaults::NO_SHIPPED_ORIGINAL, "{path}");
        assert_eq!(args["path"], json!(path));
    }
    assert!(!world.there("copy/.trash"), "nothing trashed");
}

// ADR-0515 decision 4 · ADR-0520 decision 5: a shipped file the user deleted stays deleted (its tombstone) until
//   `restoreDeletedDefaults` copies it back and records it; an edited file there is left as it is.
#[test]
fn restore_deleted_defaults_copies_back_tombstoned_files_and_leaves_edits() {
    use crate::defaults::{fixtures, DefaultState};
    let shipped = fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.put("copy/instructions/priming.md", "my priming\n");
    world.scan();
    world
        .svc
        .delete(&["built-in/settings/default.yaml"], true, false, None, None)
        .unwrap();
    assert!(!world.there("copy/settings/default.yaml"));
    let builtin = |status: &crate::LibraryStatus| {
        status
            .mounts
            .iter()
            .find(|row| row.builtin)
            .unwrap()
            .deleted_defaults
    };
    assert_eq!(builtin(&world.svc.status()), Some(1));
    // As above: the restore, not the start, must leave the shipped digest in the record.
    seed_record(&world, "settings/default.yaml", Value::Null);

    let answer = world.svc.restore_deleted_defaults(None).unwrap();
    assert_eq!(answer.restored, ["built-in/settings/default.yaml"]);
    assert!(answer.skipped.is_empty(), "{:?}", answer.skipped);
    assert_eq!(
        world.text("copy/settings/default.yaml"),
        fixtures::DEFAULT_SETTINGS
    );
    assert_eq!(world.text("copy/instructions/priming.md"), "my priming\n");
    assert_eq!(
        recorded(&world, "settings/default.yaml"),
        Some(Some(crate::launch::sha256_hex(
            fixtures::DEFAULT_SETTINGS.as_bytes()
        )))
    );
    assert_eq!(builtin(&world.svc.status()), Some(0));
    assert_eq!(
        listed_state(&world, "built-in/settings/default.yaml"),
        Some(DefaultState::Same)
    );
    assert_eq!(
        listed_state(&world, "built-in/instructions/priming.md"),
        Some(DefaultState::Edited)
    );
}

// A restore that makes a deleted parent folder again registers it in the catalog — walked from the topmost folder it
//   made, as a trash restore does — so the tree and the folder list show it; both restores.
#[test]
fn a_restore_into_a_deleted_folder_lists_the_folder_again() {
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.scan();
    world
        .svc
        .delete(
            &["built-in/presets", "built-in/settings"],
            true,
            false,
            None,
            None,
        )
        .unwrap();
    let listed = |path: &str| {
        world
            .svc
            .folders()
            .unwrap()
            .folders
            .iter()
            .any(|node| node.path == path)
    };
    assert!(!listed("built-in/presets") && !listed("built-in/settings"));

    let answer = world
        .svc
        .restore_default("built-in/presets/default.yaml", None)
        .unwrap();
    assert!(answer.restored && answer.trashed.is_none());
    assert!(listed("built-in/presets"), "restoreDefault");

    let answer = world.svc.restore_deleted_defaults(None).unwrap();
    assert_eq!(answer.restored, ["built-in/settings/default.yaml"]);
    assert!(listed("built-in/settings"), "restoreDeletedDefaults");
}

// A folder at a shipped path is no deleted file: `restoreDefault` refuses it before trashing anything, the missing
//   count leaves it out, and `restoreDeletedDefaults` names it in `skipped` as a conflict.
#[test]
fn a_folder_at_a_shipped_path_is_refused_not_trashed_and_reported_as_a_conflict() {
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    fs::remove_file(world.at("copy/presets/default.yaml")).unwrap();
    world.put("copy/presets/default.yaml/inside.md", "mine");
    world.scan();

    let (code, args) = refused(
        world
            .svc
            .restore_default("built-in/presets/default.yaml", None),
    );
    assert_eq!(code, NAME_EXISTS);
    assert_eq!(args["path"], json!("built-in/presets/default.yaml"));
    assert!(!world.there("copy/.trash"), "nothing trashed");
    assert_eq!(world.text("copy/presets/default.yaml/inside.md"), "mine");

    assert_eq!(missing_defaults(&world), Some(0));
    let answer = world.svc.restore_deleted_defaults(None).unwrap();
    assert!(answer.restored.is_empty());
    let skipped: Vec<(&str, &str)> = answer
        .skipped
        .iter()
        .map(|(path, reason)| (path.as_str(), reason.code.as_str()))
        .collect();
    assert_eq!(skipped, [("built-in/presets/default.yaml", NAME_EXISTS)]);
}

// `deleted_defaults` and `restoreDeletedDefaults` mean the same by "missing": a shipped path holding a file that is no
//   asset (a YAML with no `kind`) is there — not counted, and left as it is — so the menu does not stay on.
#[test]
fn a_shipped_path_holding_a_file_that_is_no_asset_is_not_counted_as_missing() {
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.put("copy/settings/default.yaml", "just: text\n");
    world.scan();
    assert_eq!(
        world.kind("built-in/settings/default.yaml"),
        None,
        "no item"
    );

    assert_eq!(missing_defaults(&world), Some(0));
    let answer = world.svc.restore_deleted_defaults(None).unwrap();
    assert!(
        answer.restored.is_empty() && answer.skipped.is_empty(),
        "{answer:?}"
    );
    assert_eq!(world.text("copy/settings/default.yaml"), "just: text\n");
}

// The start could not read the shipped folder: the shipped files are not known — no count, not 0, and no row state —
//   and `restoreDefault` reads the folder again instead of calling a shipped file one Engram does not ship (while it
//   still cannot be read: `library-unavailable`).
#[test]
fn shipped_files_the_start_could_not_read_are_unknown_not_absent() {
    use crate::defaults::{fixtures, DefaultState};
    let later = tempfile::tempdir().unwrap();
    let shipped = later.path().join("defaults");
    let world = World::with_shipped(&shipped);
    world.put(
        "copy/presets/default.yaml",
        "kind: preset\nversion: 1\ndescription: mine\n",
    );
    world.put("copy/instructions/priming.md", fixtures::PRIMING);
    world.put("copy/settings/default.yaml", "kind: settings\nversion: 1\n");
    world.scan();
    assert_eq!(missing_defaults(&world), None);
    assert_eq!(listed_state(&world, "built-in/presets/default.yaml"), None);
    let (code, _) = refused(
        world
            .svc
            .restore_default("built-in/presets/default.yaml", None),
    );
    assert_eq!(code, LIBRARY_UNAVAILABLE);

    for (rel, text) in fixtures::FILES {
        let path = MountPath::parse(rel).unwrap().to_path(&shipped);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let answer = world
        .svc
        .restore_default("built-in/presets/default.yaml", None)
        .unwrap();
    assert!(answer.restored && answer.trashed.is_some());
    assert_eq!(
        world.text("copy/presets/default.yaml"),
        fixtures::DEFAULT_PRESET
    );
    assert_eq!(
        missing_defaults(&world),
        Some(0),
        "known once a restore read them"
    );
    assert_eq!(
        listed_state(&world, "built-in/settings/default.yaml"),
        Some(DefaultState::Edited)
    );
}

// A shipped file one restore cannot read keeps its identity: named in `skipped` and still counted as missing — not
//   dropped from what Engram ships.
#[test]
fn a_shipped_file_a_restore_cannot_read_is_skipped_and_keeps_its_identity() {
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.scan();
    world
        .svc
        .delete(&["built-in/settings/default.yaml"], true, false, None, None)
        .unwrap();
    assert_eq!(missing_defaults(&world), Some(1));
    // Past the read cap: the restore's read of it fails.
    fs::write(
        shipped.path().join("settings").join("default.yaml"),
        vec![b'#'; crate::LIBRARY_READ_CAP as usize + 1],
    )
    .unwrap();

    let answer = world.svc.restore_deleted_defaults(None).unwrap();
    assert!(answer.restored.is_empty());
    let skipped: Vec<(&str, &str)> = answer
        .skipped
        .iter()
        .map(|(path, reason)| (path.as_str(), reason.code.as_str()))
        .collect();
    assert_eq!(
        skipped,
        [("built-in/settings/default.yaml", LIBRARY_READ_FAILED)]
    );
    assert_eq!(missing_defaults(&world), Some(1), "still shipped");
}

// A restore refused for a stale root generation changes nothing: the shipped digests it read are not published.
#[test]
fn a_restore_refused_for_a_stale_generation_publishes_no_shipped_digests() {
    use crate::defaults::DefaultState;
    let shipped = crate::defaults::fixtures::full();
    let world = World::with_shipped(shipped.path());
    world.scan();
    assert_eq!(
        listed_state(&world, "built-in/presets/default.yaml"),
        Some(DefaultState::Same)
    );
    // A new release in place: its default preset differs from the copy's.
    fs::write(
        shipped.path().join("presets").join("default.yaml"),
        "kind: preset\nversion: 1\ndescription: next\n",
    )
    .unwrap();
    let stale = world.svc.status().root_generation + 1;
    let (code, _) = refused(world.svc.restore_deleted_defaults(Some(stale)));
    assert_eq!(code, ROOT_GENERATION_STALE);
    let (code, _) = refused(
        world
            .svc
            .restore_default("built-in/presets/default.yaml", Some(stale)),
    );
    assert_eq!(code, ROOT_GENERATION_STALE);
    assert_eq!(
        listed_state(&world, "built-in/presets/default.yaml"),
        Some(DefaultState::Same)
    );
}

// ADR-0520 decision 6: the well-known lines come from what an operation actually takes away — a folder that no longer
//   holds the priming or the default settings takes no role, so its move or delete asks nothing.
#[test]
fn a_folder_that_no_longer_holds_a_well_known_path_takes_no_role() {
    let builtin = crate::defaults::fixtures::full();
    let world = World::with_builtin(builtin.path());
    world.scan();
    for file in [
        "built-in/instructions/priming.md",
        "built-in/settings/default.yaml",
    ] {
        world
            .svc
            .move_items(&[file], "library", None, true, false, None, None)
            .unwrap();
    }

    let moved = world
        .svc
        .move_items(
            &["built-in/instructions"],
            "library",
            None,
            false,
            false,
            None,
            None,
        )
        .unwrap();
    assert!(
        matches!(moved.items[0].outcome, Outcome::Done(_)),
        "{moved:?}"
    );
    let deleted = world
        .svc
        .delete(&["built-in/settings"], false, false, None, None)
        .unwrap();
    done(&deleted.items[0].outcome);
}

// ADR-0409 decision 14: every copy — on one volume and across volumes — raises the trash waiting count after its copy,
//   just before its ticket, and lowers it after the hold; a copy refused before its ticket never raises it.
#[test]
fn every_copy_raises_the_waiting_count_after_its_copy_just_before_its_ticket() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/x/keep.md", "k");
    world.scan();
    world.cross();
    let trash = || world.svc.gate.trash();
    for (to, folder) in [("library/x", "lib/x"), ("team", "lib2")] {
        let (at_hook, reached) = mpsc::channel::<(usize, usize)>();
        let (go, proceed) = mpsc::channel::<()>();
        let (svc, into) = (Arc::clone(&world.svc), world.at(folder));
        let worker = on_thread(&world.svc, move |on| {
            BEFORE_HOLD.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move || {
                    let staged = fs::read_dir(&into)
                        .unwrap()
                        .filter(|entry| {
                            is_temp_name(&entry.as_ref().unwrap().file_name().to_string_lossy())
                        })
                        .count();
                    at_hook.send((svc.gate.trash().waiting(), staged)).unwrap();
                    proceed.recv_timeout(Duration::from_secs(20)).unwrap();
                }));
            });
            on.copy_items(&["library/a.md"], to, None, None).unwrap()
        });

        let (before, staged) = reached.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(before, 0, "{to}: not raised before the ticket");
        assert_eq!(staged, 1, "{to}: copied before the count");
        let guard = world.svc.gate.lib().write().unwrap();
        go.send(()).unwrap();
        trash().wait_until("the copy waits at its write lock", |view| view.waiting == 1);
        assert!(!worker.is_finished());
        drop(guard);
        let answer = worker.join().unwrap();
        done(&answer.items[0].outcome);
        assert_eq!(trash().waiting(), 0, "{to}: lowered after the hold");
    }

    world.put("lib/d/b.md", "b");
    world.put("keep/k.md", "k");
    world.link("keep", "lib/d/linked");
    let answer = world.cp(&["library/d", "library/a.md"], "library/x", None);
    assert_eq!(failed_code(&answer.items[0].outcome), LINKS_INSIDE);
    assert_eq!(conflict(&answer.items[1].outcome).code, NAME_EXISTS);
    assert_eq!(trash().waiting(), 0, "never raised");
}

// ADR-0409 M14 · ADR-0400 decision 25: a copy that fails part-way goes into the destination mount's trash as a
//   staging row meant for its name, naming where it stopped; nothing is placed.
#[test]
fn a_failed_copy_goes_into_the_destination_mounts_trash_as_a_staging_row_meant_for_its_name() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    world.disk.fail_copy.store(true, Ordering::SeqCst);

    let answer = world.cp(&["library/a.md"], "team", None);

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, LIBRARY_WRITE_FAILED);
    assert_eq!(why.args["not_copied"], "library/a.md");
    let row = &why.args["staging_row"];
    assert_eq!(row["mount"], "team");
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{path}")), "a");
    match read_record(
        &FsStore,
        &world.at("lib2"),
        &BundleId::parse(bundle).unwrap(),
    ) {
        RecordRead::Roots(roots) => {
            let intended = roots[0].root.staging.as_ref().map(MountPath::as_str);
            assert_eq!(intended, Some("a.md"));
        }
        other => panic!("{other:?}"),
    }
    assert!(!world.there("lib2/a.md"));
    assert!(world.temps("lib2").is_empty());
    assert_eq!(world.text("lib/a.md"), "a");
}

// ADR-0365 · ADR-0409 decision 5: a copy is refused per item by the entrance rules, an item holding links (named) and
//   a destination trash that cannot be used — before anything is copied; a parent and its child given together copy
//   the parent only.
#[test]
fn a_copy_refuses_per_item_by_the_entrance_links_and_an_unusable_trash_copying_nothing() {
    let world = World::new();
    world.put("lib/d/x.md", "x");
    world.put("lib/l/a.md", "a");
    world.put("keep/k.md", "k");
    world.link("keep", "lib/l/linked");
    world.put("lib2/.trash", "not a folder");
    world.scan();

    let answer = world.cp(
        &[
            "library",
            "library/.trash/x.md",
            "library/none.md",
            "library/l",
        ],
        "library/d",
        None,
    );

    let codes: Vec<String> = answer
        .items
        .iter()
        .map(|item| failed_code(&item.outcome))
        .collect();
    assert_eq!(
        codes,
        [
            VIRTUAL_ROOT_READ_ONLY,
            ITEM_PATH_INVALID,
            NOT_FOUND,
            LINKS_INSIDE
        ]
    );
    assert_eq!(
        failure(&answer.items[3].outcome).args["links"],
        json!(["library/l/linked"])
    );
    let copies = world.disk.copies.load(Ordering::SeqCst);
    let unusable = world.cp(&["library/d/x.md"], "team", None);
    assert_eq!(failed_code(&unusable.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(
        world.disk.copies.load(Ordering::SeqCst),
        copies,
        "nothing copied"
    );
    assert!(world.temps("lib/d").is_empty() && world.temps("lib2").is_empty());

    let nested = world.cp(&["library/d", "library/d/x.md"], "library/l", None);
    assert_eq!(done(&nested.items[0].outcome).to, "library/l/d");
    assert_eq!(
        nested.items[1].outcome,
        Outcome::Skipped(Skip::Inside("library/d".to_owned()))
    );
}

// ADR-0377 · ADR-0409 M14: a stale root generation refuses a copy before anything is copied; one gone stale during
//   the copy refuses in the hold, naming the staging it put into the destination mount's trash.
#[test]
fn a_stale_root_generation_refuses_a_copy_before_copying_or_in_its_hold_naming_the_staging() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.scan();
    let now = world.svc.gate.numbers().root;

    let (code, _) = refused(
        world
            .svc
            .copy_items(&["library/a.md"], "team", None, Some(now + 1)),
    );
    assert_eq!(code, ROOT_GENERATION_STALE);
    assert_eq!(world.disk.copies.load(Ordering::SeqCst), 0);

    let (svc, other) = (Arc::clone(&world.svc), world.at("lib3"));
    *lock(&world.disk.after_copy) = Some(Box::new(move || {
        svc.add_mount("other", &other, true).unwrap();
    }));
    let (code, args) = refused(
        world
            .svc
            .copy_items(&["library/a.md"], "team", None, Some(now)),
    );

    assert_eq!(code, ROOT_GENERATION_STALE);
    let row = &args["stagings"][0]["staging_row"];
    assert_eq!(row["mount"], "team", "{args}");
    let (bundle, path) = (
        row["bundle"].as_str().unwrap(),
        row["path"].as_str().unwrap(),
    );
    assert_eq!(world.text(&format!("lib2/.trash/{bundle}/{path}")), "a");
    assert!(!world.there("lib2/a.md"));
    assert!(world.temps("lib2").is_empty());
}

// ADR-0335 decision 7: a destination folder that is missing, a file or a link is answered before anything is copied,
//   naming the folder — never as the item.
#[test]
fn a_copy_into_a_missing_file_or_linked_folder_is_refused_naming_it_before_copying() {
    let world = World::new();
    world.put("lib/a.md", "a");
    world.put("lib/f.md", "f");
    world.put("keep/k.md", "k");
    world.link("keep", "lib/j");
    world.scan();

    let missing = world.cp(&["library/a.md"], "library/none", None);
    let file = world.cp(&["library/a.md"], "library/f.md", None);
    let linked = world.cp(&["library/a.md"], "library/j", None);

    let why = failure(&missing.items[0].outcome);
    assert_eq!(
        (why.code.as_str(), &why.args["path"]),
        (NOT_FOUND, &json!("library/none"))
    );
    let why = failure(&file.items[0].outcome);
    assert_eq!(
        (why.code.as_str(), &why.args["path"]),
        (NOT_FOUND, &json!("library/f.md"))
    );
    assert_eq!(failed_code(&linked.items[0].outcome), PATH_THROUGH_LINK);
    assert_eq!(world.disk.copies.load(Ordering::SeqCst), 0);
    assert!(!world.there("keep/a.md"));
    assert!(world.temps("lib").is_empty());
}

// ADR-0409 decision 3: a copy into its own folder spelled another way — an alias of the folder that is the same
//   disk entry (a short name, where the volume makes one) — still takes a copy name, never overwriting the item.
#[test]
fn a_copy_into_an_alias_of_its_own_folder_takes_a_copy_name() {
    let world = World::settled();
    world.put("lib/longfoldername/x.md", "x");
    world.scan();
    let alias = world.at("lib/LONGFO~1");
    let same = matches!(
        (FsStore.identity(&alias), FsStore.identity(&world.at("lib/longfoldername"))),
        (Ok(a), Ok(b)) if a == b
    );
    if !same {
        eprintln!("no short-name alias on this volume; the alias case is not exercised");
        return;
    }

    let answer = world.cp(
        &["library/longfoldername/x.md"],
        "library/LONGFO~1",
        Some(OnConflict::Overwrite),
    );

    assert!(done(&answer.items[0].outcome).to.ends_with("/x - Copy.md"));
    let none = world.cp(&["library/longfoldername/x.md"], "library/LONGFO~1", None);
    assert!(
        done(&none.items[0].outcome)
            .to
            .ends_with("/x - Copy (2).md"),
        "never name-exists"
    );
    world.probes.no_identity.store(true, Ordering::SeqCst);
    let unidentified = world.cp(
        &["library/longfoldername/x.md"],
        "library/LONGFO~1",
        Some(OnConflict::Overwrite),
    );
    assert!(done(&unidentified.items[0].outcome)
        .to
        .ends_with("/x - Copy (3).md"));
    assert_eq!(world.text("lib/longfoldername/x.md"), "x");
    assert_eq!(world.text("lib/longfoldername/x - Copy.md"), "x");
    assert!(!world.there("lib/.trash"), "the item was not overwritten");
}

// ADR-0409: the canonical into-itself probe runs for a copy too — a destination folder that is the item's own
//   descendant under another spelling (an alias neither spelling shows) is refused with nothing copied.
#[test]
fn a_copy_into_an_alias_of_its_own_descendant_is_refused_by_the_canonical_probe() {
    let world = World::new();
    world.put("lib/d/e/x.md", "x");
    world.put("lib/f/y.md", "y");
    world.scan();
    *lock(&world.probes.canonical_as) = Some((world.at("lib/f"), world.at("lib/d/e")));

    let answer = world.cp(&["library/d"], "library/f", None);

    assert_eq!(failed_code(&answer.items[0].outcome), INTO_ITSELF);
    assert_eq!(world.disk.copies.load(Ordering::SeqCst), 0);
    assert!(!world.there("lib/f/d"));
}

// ADR-0409 decision 3: whether a copy goes into its item's own folder under another spelling is judged by identity,
//   where the volume gives none by canonical path, and when neither answers it counts as its own folder — the copy
//   takes a copy name and nothing is overwritten; a folder the canonical path tells apart is overwritten as asked.
#[test]
fn without_a_file_identity_the_own_folder_is_judged_by_canonical_path_or_kept_safe() {
    let world = World::settled();
    world.put("lib/d/x.md", "item");
    world.put("lib/f/x.md", "there");
    world.scan();
    world.probes.no_identity.store(true, Ordering::SeqCst);

    // `lib/f` an alias of `lib/d` that neither spelling shows: its own folder.
    *lock(&world.probes.canonical_as) = Some((world.at("lib/f"), world.at("lib/d")));
    let alias = world.cp(
        &["library/d/x.md"],
        "library/f",
        Some(OnConflict::Overwrite),
    );
    assert_eq!(done(&alias.items[0].outcome).to, "library/f/x - Copy.md");
    assert_eq!(world.text("lib/f/x.md"), "there");

    // Nothing answers: kept safe as its own folder.
    *lock(&world.probes.canonical_as) = None;
    world.probes.fail_canonical.store(true, Ordering::SeqCst);
    let unknown = world.cp(
        &["library/d/x.md"],
        "library/f",
        Some(OnConflict::Overwrite),
    );
    assert_eq!(
        done(&unknown.items[0].outcome).to,
        "library/f/x - Copy (2).md"
    );
    assert_eq!(world.text("lib/f/x.md"), "there");
    assert!(!world.there("lib/.trash"));

    // The canonical path tells the folders apart: the overwrite goes as asked.
    world.probes.fail_canonical.store(false, Ordering::SeqCst);
    let other = world.cp(
        &["library/d/x.md"],
        "library/f",
        Some(OnConflict::Overwrite),
    );
    let copied = done(&other.items[0].outcome);
    assert_eq!(copied.to, "library/f/x.md");
    assert!(copied.trashed.is_some());
    assert_eq!(world.text("lib/f/x.md"), "item");
    assert_eq!(world.text("lib/d/x.md"), "item");
}

// ADR-0377: the generation a copy's hold compares is taken before its judgements — a mount relocated right after
//   them (where a spelling might alias the item's own folder) stops the item in the hold: nothing is overwritten
//   or placed, the staging kept and named.
#[test]
fn a_mount_changed_after_a_copys_judgements_stops_it_in_the_hold() {
    let world = World::new();
    world.put("lib/a.md", "new");
    world.put("lib2/a.md", "old");
    world.scan();
    let (svc, elsewhere) = (Arc::clone(&world.svc), world.at("lib4"));
    let worker = on_thread(&world.svc, move |on| {
        AFTER_JUDGEMENT.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                svc.relocate_mount("team", &elsewhere, true).unwrap();
            }));
        });
        on.copy_items(&["library/a.md"], "team", Some(OnConflict::Overwrite), None)
            .unwrap()
    });

    let answer = worker.join().unwrap();

    let why = failure(&answer.items[0].outcome);
    assert_eq!(why.code, TARGET_MOUNT_CHANGED, "{why:?}");
    assert!(why.args["staging_disk"].is_string(), "{}", why.args);
    assert_eq!(world.text("lib/a.md"), "new");
    assert_eq!(world.text("lib2/a.md"), "old");
    assert!(!world.there("lib4/a.md"), "nothing placed after the change");
    assert!(!world.there("lib2/.trash") && !world.there("lib4/.trash"));
}

// ── emptying and permanent delete on a real disk (ADR-0365 · ADR-0408 · ADR-0409 decisions 5, 6, 9 and 11) ──

const BUNDLE: &str = "20261123T081500Z-a1b2c3";
const SECOND: &str = "20261123T081600Z-d4e5f6";
const THIRD: &str = "20261123T081700Z-0a0b0c";

impl World {
    /// The record of the bundle `.trash/<bundle>` in the mount folder `mount` (`lib` · `lib2`) naming `roots`.
    fn record(&self, mount: &str, bundle: &str, roots: &[&str]) {
        let roots: Vec<Value> = roots.iter().map(|path| json!({ "path": path })).collect();
        self.put(
            &format!("{mount}/.trash/{bundle}/{RECORD_NAME}"),
            &json!({ "roots": roots }).to_string(),
        );
    }

    fn read_only(&self, rel: &str, on: bool) {
        let path = self.at(rel);
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(on);
        fs::set_permissions(&path, permissions).unwrap();
    }

    /// Every entry below `keep` without following — its path, whether it is a folder, its read-only attribute
    /// and a file's text — by path.
    fn keep(&self) -> Vec<(String, bool, bool, String)> {
        let mut entries = Vec::new();
        let mut folders = vec![self.at("keep")];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let rel = path
                    .strip_prefix(self.at("keep"))
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let text = match meta.is_file() {
                    true => fs::read_to_string(&path).unwrap(),
                    false => String::new(),
                };
                if meta.is_dir() {
                    folders.push(path.clone());
                }
                entries.push((rel, meta.is_dir(), meta.permissions().readonly(), text));
            }
        }
        entries.sort();
        entries
    }

    fn empty_all(&self, mount: &str, bundle: &str, rows: &[&str]) -> EmptyAnswer {
        let listed = ListedBundle {
            mount: mount.to_owned(),
            bundle: bundle.to_owned(),
            rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        };
        self.svc.empty_trash(&[listed], &[]).unwrap()
    }

    fn delete_for_good(&self, mount: &str, bundle: &str, path: &str) -> EmptyAnswer {
        self.svc
            .empty_trash(&[], &[address(mount, bundle, path)])
            .unwrap()
    }

    fn restore_row(&self, mount: &str, bundle: &str, path: &str) -> Outcome<String> {
        let answer = self
            .svc
            .restore(&[address(mount, bundle, path)], false, None)
            .unwrap();
        answer.items[0].outcome.clone()
    }

    /// The rows the view lists for `bundle` of the mount `mount`, each with its state.
    fn listed(&self, mount: &str, bundle: &str) -> Option<Vec<(String, RootState)>> {
        let view = self.view();
        let mount = view
            .mounts
            .iter()
            .find(|row| row.mount.as_str() == mount)
            .unwrap();
        let bundles = mount.view.as_ref().ok()?;
        bundles
            .iter()
            .find(|row| row.id.as_str() == bundle)
            .map(|bundle| {
                bundle
                    .rows
                    .iter()
                    .map(|row| (row.path.as_str().to_owned(), row.state.clone()))
                    .collect()
            })
    }
}

fn address(mount: &str, bundle: &str, path: &str) -> TrashAddress {
    TrashAddress {
        mount: mount.to_owned(),
        bundle: bundle.to_owned(),
        path: path.to_owned(),
    }
}

/// What came of the answer's one row: `gone`, `not-found` or the code it remains with.
fn said(answer: &EmptyAnswer) -> String {
    assert_eq!(answer.rows.len(), 1, "{answer:?}");
    match &answer.rows[0].outcome {
        Emptied::Gone => "gone".to_owned(),
        Emptied::Remaining(why) => why.code.clone(),
        Emptied::NotFound(why) => why.code.clone(),
    }
}

// Link safety (1): a row that is a link is removed (empty-all, permanent delete) or moved (restore) as a link —
//   `keep`, which it points at, keeps every entry.
#[test]
fn a_row_that_is_a_link_is_removed_or_restored_as_a_link_and_nothing_behind_it_goes() {
    let world = World::new();
    world.put("keep/x.md", "keep");
    world.put("keep/link/x.md", "keep");
    for bundle in [BUNDLE, SECOND, THIRD] {
        fs::create_dir_all(world.at(&format!("lib/.trash/{bundle}"))).unwrap();
        world.link("keep", &format!("lib/.trash/{bundle}/link"));
        world.record("lib", bundle, &["link"]);
    }
    let before = world.keep();

    assert_eq!(
        world.listed("library", BUNDLE),
        Some(vec![(
            "link".to_owned(),
            RootState::Present(EntryKind::Link)
        )])
    );
    assert_eq!(said(&world.empty_all("library", BUNDLE, &["link"])), "gone");
    assert_eq!(
        said(&world.delete_for_good("library", SECOND, "link")),
        "gone"
    );
    assert_eq!(
        world.restore_row("library", THIRD, "link"),
        Outcome::Done("library/link".to_owned())
    );
    lock(&world.links).push(world.at("lib/link"));

    assert!(
        !world.there(&format!("lib/.trash/{BUNDLE}")),
        "the bundle went with its only row"
    );
    assert!(!world.there(&format!("lib/.trash/{SECOND}")));
    assert_eq!(
        FsStore.stat(&world.at("lib/link")).unwrap(),
        EntryKind::Link,
        "restored as a link"
    );
    assert_eq!(world.keep(), before, "nothing behind the link changed");
}

// Link safety (2) · ADR-0409 decision 11: a folder row with a link two folders down and read-only entries is
//   removed whole — the first attempt refused (the seam), `make_removable` runs with the link inside the row — and
//   `keep`, behind the link, keeps every entry and its read-only attribute; permanent delete does the same.
#[test]
fn a_folder_row_with_a_link_inside_and_read_only_entries_goes_and_nothing_behind_the_link_changes()
{
    let world = World::new();
    world.put("keep/x.md", "keep");
    world.put("keep/e/b.md", "keep");
    world.read_only("keep/x.md", true);
    for bundle in [BUNDLE, SECOND] {
        world.put(&format!("lib/.trash/{bundle}/d/a.md"), "a");
        world.put(&format!("lib/.trash/{bundle}/d/e/b.md"), "b");
        world.put(&format!("lib/.trash/{bundle}/d/ro.md"), "read-only");
        world.read_only(&format!("lib/.trash/{bundle}/d/ro.md"), true);
        world.link("keep", &format!("lib/.trash/{bundle}/d/e/l"));
        world.record("lib", bundle, &["d"]);
    }
    let before = world.keep();

    DENY_FIRST_REMOVAL.with(|deny| deny.set(true));
    REMOVABLE_ANSWERS.with(|answers| answers.borrow_mut().clear());
    let emptied = world.empty_all("library", BUNDLE, &["d"]);
    DENY_FIRST_REMOVAL.with(|deny| deny.set(false));
    let answers = REMOVABLE_ANSWERS.with(|answers| answers.take());
    let permanent = world.delete_for_good("library", SECOND, "d");
    let after = world.keep();
    world.read_only("keep/x.md", false);

    assert_eq!(said(&emptied), "gone");
    assert_eq!(
        answers,
        [(world.at(&format!("lib/.trash/{BUNDLE}/d")), Ok(Vec::new()))],
        "the refused first attempt ran make_removable on the row, which left nothing"
    );
    assert_eq!(said(&permanent), "gone");
    assert!(!world.there(&format!("lib/.trash/{BUNDLE}")));
    assert!(!world.there(&format!("lib/.trash/{SECOND}")));
    assert_eq!(
        after, before,
        "every entry of keep and its read-only attribute unchanged"
    );
    assert!(before
        .iter()
        .any(|(rel, _, read_only, _)| rel == "x.md" && *read_only));
}

// Link safety (3) · ADR-0409 decision 6: a bundle folder that is a link to `keep` is foreign — absent from the
//   view, `not-found` by address for empty-all, permanent delete and restore — and nothing behind it goes.
#[test]
fn a_bundle_folder_that_is_a_link_is_foreign_and_nothing_behind_it_goes() {
    let world = World::new();
    world.put(
        &format!("keep/{RECORD_NAME}"),
        r#"{"roots":[{"path":"x.md"}]}"#,
    );
    world.put("keep/x.md", "keep");
    fs::create_dir_all(world.at("lib/.trash")).unwrap();
    world.link("keep", &format!("lib/.trash/{BUNDLE}"));
    let before = world.keep();

    assert_eq!(world.listed("library", BUNDLE), None, "not in the view");
    let emptied = world.empty_all("library", BUNDLE, &["x.md"]);
    assert_eq!(said(&emptied), NOT_FOUND);
    assert_eq!(emptied.bundles[0].outcome, BundleOutcome::NotFound);
    assert_eq!(
        said(&world.delete_for_good("library", BUNDLE, "x.md")),
        NOT_FOUND
    );
    assert_eq!(
        failed_code(&world.restore_row("library", BUNDLE, "x.md")),
        NOT_FOUND
    );
    assert_eq!(
        FsStore
            .stat(&world.at(&format!("lib/.trash/{BUNDLE}")))
            .unwrap(),
        EntryKind::Link
    );
    assert_eq!(world.keep(), before);
}

// Link safety (4) · ADR-0409 decision 5: a `.trash` that is a link to `keep` makes that mount's trash unusable — a
//   delete refuses, the view names the mount, nothing is restored, emptied or permanently deleted.
#[test]
fn a_trash_folder_that_is_a_link_is_unusable_and_nothing_behind_it_goes() {
    let world = World::new();
    world.put(
        &format!("keep/{BUNDLE}/{RECORD_NAME}"),
        r#"{"roots":[{"path":"x.md"}]}"#,
    );
    world.put(&format!("keep/{BUNDLE}/x.md"), "keep");
    world.put("lib2/item.md", "item");
    world.link("keep", "lib2/.trash");
    world.scan();
    let before = world.keep();

    let deleted = world.delete(&["team/item.md"]);
    assert_eq!(failed_code(&deleted.items[0].outcome), TRASH_UNUSABLE);
    assert_eq!(world.text("lib2/item.md"), "item");
    let view = world.view();
    let team = view
        .mounts
        .iter()
        .find(|row| row.mount.as_str() == "team")
        .unwrap();
    assert_eq!(team.view.as_ref().unwrap_err().code, TRASH_UNUSABLE);
    let emptied = world.empty_all("team", BUNDLE, &["x.md"]);
    assert_eq!(said(&emptied), TRASH_UNUSABLE);
    assert_eq!(emptied.bundles[0].outcome, BundleOutcome::Remaining);
    assert_eq!(
        said(&world.delete_for_good("team", BUNDLE, "x.md")),
        TRASH_UNUSABLE
    );
    assert_eq!(
        failed_code(&world.restore_row("team", BUNDLE, "x.md")),
        TRASH_UNUSABLE
    );
    assert_eq!(world.keep(), before);
}

// Link safety (5) · ADR-0409 decision 9: a link between the bundle and a row (`bundle/a` → `keep`, `keep/b/x.md`
//   behind the row `a/b/x.md`) leaves the row untouched, `path-through-link`, for empty-all, permanent delete and
//   restore; the view says so and `keep` keeps every entry. The link itself is an `other` row: removed, it goes as
//   a link, and the bundle with it.
#[test]
fn a_link_between_the_bundle_and_a_row_leaves_the_row_and_everything_behind_it() {
    let world = World::new();
    world.put("keep/b/x.md", "keep");
    fs::create_dir_all(world.at(&format!("lib/.trash/{BUNDLE}"))).unwrap();
    world.link("keep", &format!("lib/.trash/{BUNDLE}/a"));
    world.record("lib", BUNDLE, &["a/b/x.md"]);
    let before = world.keep();

    assert_eq!(
        world.listed("library", BUNDLE),
        Some(vec![
            ("a".to_owned(), RootState::Present(EntryKind::Link)),
            ("a/b/x.md".to_owned(), RootState::ThroughLink),
        ])
    );
    let emptied = world.empty_all("library", BUNDLE, &["a/b/x.md"]);
    assert_eq!(said(&emptied), PATH_THROUGH_LINK);
    assert_eq!(emptied.bundles[0].outcome, BundleOutcome::Remaining);
    assert_eq!(
        said(&world.delete_for_good("library", BUNDLE, "a/b/x.md")),
        PATH_THROUGH_LINK
    );
    assert_eq!(
        failed_code(&world.restore_row("library", BUNDLE, "a/b/x.md")),
        PATH_THROUGH_LINK
    );
    assert!(
        world.there(&format!("lib/.trash/{BUNDLE}/{RECORD_NAME}")),
        "the record stays"
    );
    assert_eq!(world.keep(), before);

    assert_eq!(said(&world.delete_for_good("library", BUNDLE, "a")), "gone");
    assert!(
        !world.there(&format!("lib/.trash/{BUNDLE}")),
        "no root left: the bundle went"
    );
    assert_eq!(world.keep(), before);
}

// ADR-0322 decision 7 · ADR-0409 decision 15: the mount folders are read once — a mount relocated while one of its
//   bundles is being emptied is emptied on at the folder read first; the bundle of that name in its new folder stays.
#[test]
fn a_mount_relocated_while_emptying_is_emptied_on_at_the_folder_read_first() {
    let world = World::new();
    world.put(&format!("lib2/.trash/{BUNDLE}/x.md"), "x");
    world.record("lib2", BUNDLE, &["x.md"]);
    world.put(&format!("lib2/.trash/{SECOND}/y.md"), "y");
    world.record("lib2", SECOND, &["y.md"]);
    world.put(&format!("lib3/.trash/{SECOND}/y.md"), "elsewhere");
    world.record("lib3", SECOND, &["y.md"]);
    let (entered, release) = (mpsc::channel(), mpsc::channel());
    *lock(&world.disk.remove_door) = Some((
        world.at(&format!("lib2/.trash/{BUNDLE}/x.md")),
        entered.0,
        release.1,
    ));
    let worker = on_thread(&world.svc, |on| {
        let listed = |bundle: &str, row: &str| ListedBundle {
            mount: "team".to_owned(),
            bundle: bundle.to_owned(),
            rows: vec![row.to_owned()],
        };
        on.empty_trash(&[listed(BUNDLE, "x.md"), listed(SECOND, "y.md")], &[])
            .unwrap()
    });
    entered
        .1
        .recv_timeout(Duration::from_secs(20))
        .expect("the removal is held");

    world
        .svc
        .relocate_mount("team", &world.at("lib3"), false)
        .unwrap();
    release.0.send(()).unwrap();
    let answer = worker.join().unwrap();

    let rows: Vec<bool> = answer
        .rows
        .iter()
        .map(|row| row.outcome == Emptied::Gone)
        .collect();
    assert_eq!(rows, [true, true], "{answer:?}");
    assert!(
        !world.there(&format!("lib2/.trash/{SECOND}")),
        "emptied at the folder read first"
    );
    assert_eq!(
        world.text(&format!("lib3/.trash/{SECOND}/y.md")),
        "elsewhere"
    );
}

// Link safety · ADR-0409 decision 9 (round 1): each row's names are checked again right before its removal — a
//   folder between the bundle and a row swapped for a link to `keep` while an earlier row was being removed leaves
//   the row `path-through-link`, and nothing behind the link goes.
#[test]
fn a_folder_swapped_for_a_link_before_a_rows_turn_leaves_the_row_and_everything_behind_it() {
    let world = World::new();
    world.put("keep/b/x.md", "keep");
    world.put(&format!("lib/.trash/{BUNDLE}/z.md"), "z");
    world.put(&format!("lib/.trash/{BUNDLE}/a/b/x.md"), "x");
    world.record("lib", BUNDLE, &["z.md", "a/b/x.md"]);
    let before = world.keep();
    let (entered, release) = (mpsc::channel(), mpsc::channel());
    *lock(&world.disk.remove_door) = Some((
        world.at(&format!("lib/.trash/{BUNDLE}/z.md")),
        entered.0,
        release.1,
    ));
    let worker = on_thread(&world.svc, |on| {
        let listed = ListedBundle {
            mount: "library".to_owned(),
            bundle: BUNDLE.to_owned(),
            rows: vec!["z.md".to_owned(), "a/b/x.md".to_owned()],
        };
        on.empty_trash(&[listed], &[]).unwrap()
    });
    entered
        .1
        .recv_timeout(Duration::from_secs(20))
        .expect("z.md's removal is held");
    fs::rename(
        world.at(&format!("lib/.trash/{BUNDLE}/a")),
        world.at("lib/a-moved"),
    )
    .unwrap();
    world.link("keep", &format!("lib/.trash/{BUNDLE}/a"));
    release.0.send(()).unwrap();
    let answer = worker.join().unwrap();

    let said: Vec<String> = answer
        .rows
        .iter()
        .map(|row| match &row.outcome {
            Emptied::Gone => "gone".to_owned(),
            Emptied::Remaining(why) | Emptied::NotFound(why) => why.code.clone(),
        })
        .collect();
    assert_eq!(said, ["gone", PATH_THROUGH_LINK]);
    assert_eq!(world.keep(), before);
    assert_eq!(world.text("lib/a-moved/b/x.md"), "x");
}

// Link safety (5) · round 1: named together with the link above it, a row behind the link is judged again after the
//   link went — gone, the bundle with it — and `keep` keeps every entry.
#[test]
fn a_row_behind_a_link_named_with_the_link_goes_with_it() {
    let world = World::new();
    world.put("keep/b/x.md", "keep");
    fs::create_dir_all(world.at(&format!("lib/.trash/{BUNDLE}"))).unwrap();
    world.link("keep", &format!("lib/.trash/{BUNDLE}/a"));
    world.record("lib", BUNDLE, &["a/b/x.md"]);
    let before = world.keep();

    let answer = world.empty_all("library", BUNDLE, &["a/b/x.md", "a"]);

    let gone: Vec<bool> = answer
        .rows
        .iter()
        .map(|row| row.outcome == Emptied::Gone)
        .collect();
    assert_eq!(gone, [true, true], "{answer:?}");
    assert_eq!(answer.bundles[0].outcome, BundleOutcome::Gone);
    assert_eq!(world.keep(), before);
}

// ADR-0409 decision 8 (round 1): a deleted folder whose record failed leaves its empty sub-folder as a row of its
//   own — listed, emptied, and the bundle goes.
#[test]
fn an_empty_folder_of_a_recordless_bundle_is_a_row_and_the_bundle_can_be_emptied() {
    let world = World::new();
    world.put("lib/d/y.md", "y");
    fs::create_dir_all(world.at("lib/d/e")).unwrap();
    world.scan();
    world.disk.fail_record.store(true, Ordering::SeqCst);
    let deleted = world.delete(&["library/d"]);
    world.disk.fail_record.store(false, Ordering::SeqCst);
    let bundle = done(&deleted.items[0].outcome).bundle;

    assert_eq!(
        world.listed("library", &bundle),
        Some(vec![
            ("d/e".to_owned(), RootState::Present(EntryKind::Folder)),
            ("d/y.md".to_owned(), RootState::Present(EntryKind::File)),
        ])
    );
    let answer = world.empty_all("library", &bundle, &["d/e", "d/y.md"]);

    let gone: Vec<bool> = answer
        .rows
        .iter()
        .map(|row| row.outcome == Emptied::Gone)
        .collect();
    assert_eq!(gone, [true, true], "{answer:?}");
    assert_eq!(answer.bundles[0].outcome, BundleOutcome::Gone);
}

// T-132 · ADR-0409 decision 8: an empty folder of a bundle without a record is a row of its own that restores — an
//   empty folder back at its path, its missing parent made, the bundle's other row left.
#[test]
fn an_empty_folder_row_of_a_recordless_bundle_restores_as_an_empty_folder() {
    let world = World::new();
    world.put("lib/d/y.md", "y");
    fs::create_dir_all(world.at("lib/d/e")).unwrap();
    world.scan();
    world.disk.fail_record.store(true, Ordering::SeqCst);
    let deleted = world.delete(&["library/d"]);
    world.disk.fail_record.store(false, Ordering::SeqCst);
    let bundle = done(&deleted.items[0].outcome).bundle;
    let row = TrashAddress {
        mount: "library".to_owned(),
        bundle: bundle.clone(),
        path: "d/e".to_owned(),
    };

    let answer = world.svc.restore(&[row], false, None).unwrap();

    assert_eq!(done(&answer.items[0].outcome), "library/d/e");
    assert!(
        fs::read_dir(world.at("lib/d/e")).unwrap().next().is_none(),
        "an empty folder"
    );
    assert!(!world.there("lib/d/y.md"));
    assert_eq!(
        world.text(&format!("lib/.trash/{bundle}/d/y.md")),
        "y",
        "the other row stays"
    );
    let folders: Vec<String> = world.svc.with_read(|state| {
        state
            .catalog
            .folders()
            .map(|folder| folder.as_str().to_owned())
            .collect()
    });
    assert!(
        folders.iter().any(|folder| folder == "library/d/e"),
        "{folders:?}"
    );
}

// T-131 · ADR-0409 decision 11: a read-only empty-folder row of a bundle without a record is removed — a refused
//   removal makes the folder removable and tries once more, empty-only (the seam's refusal: make_removable runs on
//   the row); the other row stays.
#[test]
fn a_read_only_empty_folder_row_is_removed() {
    for denied in [false, true] {
        let world = World::new();
        fs::create_dir_all(world.at(&format!("lib/.trash/{BUNDLE}/d/e"))).unwrap();
        world.put(&format!("lib/.trash/{BUNDLE}/d/y.md"), "y");
        world.read_only(&format!("lib/.trash/{BUNDLE}/d/e"), true);
        assert_eq!(
            world.listed("library", BUNDLE),
            Some(vec![
                ("d/e".to_owned(), RootState::Present(EntryKind::Folder)),
                ("d/y.md".to_owned(), RootState::Present(EntryKind::File)),
            ])
        );

        DENY_FIRST_REMOVAL.with(|deny| deny.set(denied));
        REMOVABLE_ANSWERS.with(|answers| answers.borrow_mut().clear());
        let answer = world.empty_all("library", BUNDLE, &["d/e"]);
        DENY_FIRST_REMOVAL.with(|deny| deny.set(false));
        let answers = REMOVABLE_ANSWERS.with(|answers| answers.take());

        assert_eq!(said(&answer), "gone", "denied by the seam: {denied}");
        assert!(!world.there(&format!("lib/.trash/{BUNDLE}/d/e")));
        assert!(world.there(&format!("lib/.trash/{BUNDLE}/d/y.md")));
        if denied {
            assert_eq!(
                answers,
                [(
                    world.at(&format!("lib/.trash/{BUNDLE}/d/e")),
                    Ok(Vec::new())
                )]
            );
        }
    }
}

// T-131 · ADR-0409 decision 11: a read-only folder inside a folder row (on Unix mode 0555, which a copy keeps) has its
//   entries removed with the row — a refused removal (the seam's refusal, so the path runs on every OS) makes the
//   row's folders removable, the folder inside writable before the retry, and tries once more.
#[test]
fn a_read_only_folder_inside_a_row_has_its_entries_removed() {
    let world = World::new();
    world.put(&format!("lib/.trash/{BUNDLE}/d/a.md"), "a");
    world.put(&format!("lib/.trash/{BUNDLE}/d/e/b.md"), "b");
    world.read_only(&format!("lib/.trash/{BUNDLE}/d/e"), true);
    world.record("lib", BUNDLE, &["d"]);
    let inside = world.at(&format!("lib/.trash/{BUNDLE}/d/e"));
    let seen = std::rc::Rc::new(std::cell::Cell::new(None));
    let saw = std::rc::Rc::clone(&seen);
    AFTER_REMOVABLE.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            saw.set(Some(
                fs::metadata(&inside).unwrap().permissions().readonly(),
            ));
        }));
    });

    DENY_FIRST_REMOVAL.with(|deny| deny.set(true));
    let answer = world.empty_all("library", BUNDLE, &["d"]);
    DENY_FIRST_REMOVAL.with(|deny| deny.set(false));

    assert_eq!(said(&answer), "gone");
    assert_eq!(seen.get(), Some(false), "writable before the retry");
    assert!(!world.there(&format!("lib/.trash/{BUNDLE}")));
}

// T-131: on Unix the row under the writable `d/e` goes without opening `d` (mode 0555), but pruning `e` needs
//   `d`'s write bit — in a bundle without a record the folder above is opened first, so the bundle goes in this one
//   empty. On Windows the read-only `d` never keeps its entries.
#[test]
fn a_writable_folder_under_a_read_only_one_without_a_record_is_pruned_in_one_pass() {
    let world = World::new();
    world.put(&format!("lib/.trash/{BUNDLE}/d/e/f.md"), "f");
    world.read_only(&format!("lib/.trash/{BUNDLE}/d"), true);

    let answer = world.empty_all("library", BUNDLE, &["d/e/f.md"]);

    assert_eq!(said(&answer), "gone");
    assert_eq!(answer.bundles[0].outcome, BundleOutcome::Gone);
    assert!(!world.there(&format!("lib/.trash/{BUNDLE}")));
}

// T-131 · ADR-0409 decision 8: a bundle without a record whose deleted folder was read-only has its rows removed
//   and its shell pruned — on Unix (mode 0555, which a copy keeps) the rows go only once that folder lets them, on
//   Windows the emptied read-only folder is pruned empty-only through the removal that clears it.
#[test]
fn a_read_only_folder_above_rows_without_a_record_lets_them_go_and_is_pruned() {
    let world = World::new();
    fs::create_dir_all(world.at(&format!("lib/.trash/{BUNDLE}/d/e"))).unwrap();
    world.put(&format!("lib/.trash/{BUNDLE}/d/y.md"), "y");
    world.read_only(&format!("lib/.trash/{BUNDLE}/d"), true);

    let answer = world.empty_all("library", BUNDLE, &["d/e", "d/y.md"]);

    let gone: Vec<bool> = answer
        .rows
        .iter()
        .map(|row| row.outcome == Emptied::Gone)
        .collect();
    assert_eq!(gone, [true, true], "{answer:?}");
    assert_eq!(answer.bundles[0].outcome, BundleOutcome::Gone);
    assert!(!world.there(&format!("lib/.trash/{BUNDLE}")));
}

// ADR-0365 · ADR-0409 decision 15 (round 2): a mount folder that is a link is judged by what it points at — its target
//   gone while emptying (a pulled volume) leaves the row being removed and the later bundle `library-unavailable`,
//   never gone or not-found.
#[test]
fn a_linked_mount_whose_target_goes_while_emptying_is_unavailable() {
    let world = World::new();
    world.put(&format!("target/.trash/{BUNDLE}/x.md"), "x");
    world.record("target", BUNDLE, &["x.md"]);
    world.put(&format!("target/.trash/{SECOND}/y.md"), "y");
    world.record("target", SECOND, &["y.md"]);
    world.link("target", "linked");
    world
        .svc
        .relocate_mount("team", &world.at("linked"), false)
        .unwrap();
    let folder = world
        .svc
        .with_read(|state| state.mounts.get("team").unwrap().folder.clone());
    assert_eq!(
        FsStore.stat(&folder).unwrap(),
        EntryKind::Link,
        "the mount folder is the link"
    );
    let (entered, release) = (mpsc::channel(), mpsc::channel());
    *lock(&world.disk.remove_door) = Some((
        folder.join(".trash").join(BUNDLE).join("x.md"),
        entered.0,
        release.1,
    ));
    let worker = on_thread(&world.svc, |on| {
        let listed = |bundle: &str, row: &str| ListedBundle {
            mount: "team".to_owned(),
            bundle: bundle.to_owned(),
            rows: vec![row.to_owned()],
        };
        on.empty_trash(&[listed(BUNDLE, "x.md"), listed(SECOND, "y.md")], &[])
            .unwrap()
    });
    entered
        .1
        .recv_timeout(Duration::from_secs(20))
        .expect("the removal is held");
    fs::rename(world.at("target"), world.at("target-gone")).unwrap();
    release.0.send(()).unwrap();
    let answer = worker.join().unwrap();

    let said: Vec<String> = answer
        .rows
        .iter()
        .map(|row| match &row.outcome {
            Emptied::Gone => "gone".to_owned(),
            Emptied::Remaining(why) | Emptied::NotFound(why) => why.code.clone(),
        })
        .collect();
    assert_eq!(said, [LIBRARY_UNAVAILABLE, LIBRARY_UNAVAILABLE]);
    assert_eq!(
        world.text(&format!("target-gone/.trash/{BUNDLE}/x.md")),
        "x"
    );
}
