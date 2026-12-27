use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};
use std::thread;
use std::time::{Duration, SystemTime};

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::launch::BlockReason;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, AttachedPreset, ProfileRegistry, ProfileStore,
    StoreError, StoredProfiles,
};
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{link_dir, same_path, unlink_dir};
use serde_json::Value;
use tempfile::TempDir;

use super::*;
use crate::backends::fake::Registry;
use crate::backends::{Backends, SettingsAnswer};
use crate::config::{LibraryConfig, MountPlace};
use crate::folder::{
    BoundedIo, FolderListing, FolderOps, LaunchWaits, SettledSpawn, Spawn, StdFolderOps,
    ThreadSpawn, IO_LIMIT, LIST_CAP,
};
use crate::format::read::FOLDER_PATH_RELATIVE;
use crate::format::YAML_SYNTAX;
use crate::launch::sha256_hex;
use crate::mounts::MountPath;
use crate::path::WellKnown;
use crate::resolve::{FOLDER_NOT_FOUND, FOLDER_PATH_CLI_UNSAFE, FOLDER_UNREADABLE};
use crate::store::{ContentTag, FsStore, LibraryStore, ScanListing, TrashBundle};
use crate::{LibraryValues, LIBRARY_READ_CAP, LIBRARY_UNAVAILABLE, PATH_THROUGH_LINK};

// ── the world: a real library folder, a logging store, folder ops that watch the library lock ──────────────

/// [`FsStore`] with a log of reads and writes, one injectable read or write failure, an injectable link-probe
/// error, one walk a test can park (it says it arrived, then waits for the go), and one hook run right after the
/// next read of a path.
#[derive(Default)]
struct Disk {
    reads: Mutex<Vec<PathBuf>>,
    writes: Mutex<Vec<PathBuf>>,
    fail_read: Mutex<Option<PathBuf>>,
    fail_write: Mutex<Option<PathBuf>>,
    fail_link: Mutex<Option<io::ErrorKind>>,
    hold: Mutex<Option<Hold>>,
    after_read: Mutex<Option<ReadHook>>,
}

/// The path whose next read runs the hook, after the bytes were read.
type ReadHook = (PathBuf, Box<dyn FnOnce() + Send>);

/// The root whose next walk parks, where it says it arrived, and where it waits for the go.
type Hold = (PathBuf, mpsc::Sender<()>, mpsc::Receiver<()>);

impl LibraryStore for Disk {
    fn scan(
        &self,
        root: &Path,
        under: Option<&MountPath>,
        seq: &dyn Fn() -> u64,
    ) -> io::Result<ScanListing> {
        let parked = {
            let mut hold = lock(&self.hold);
            match hold.as_ref() {
                Some((at, _, _)) if at == root => hold.take(),
                _ => None,
            }
        };
        if let Some((_, arrived, go)) = parked {
            arrived.send(()).unwrap();
            go.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        FsStore.scan(root, under, seq)
    }
    fn first_link(&self, root: &Path, rel: &MountPath) -> io::Result<Option<MountPath>> {
        if let Some(kind) = *lock(&self.fail_link) {
            return Err(io::Error::from(kind));
        }
        FsStore.first_link(root, rel)
    }
    fn read(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
        lock(&self.reads).push(path.to_path_buf());
        if lock(&self.fail_read).as_deref() == Some(path) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let read = FsStore.read(path, cap);
        let hook = {
            let mut hook = lock(&self.after_read);
            match hook.as_ref() {
                Some((at, _)) if at == path => hook.take(),
                _ => None,
            }
        };
        if let Some((_, run)) = hook {
            run();
        }
        read
    }
    fn tag(&self, path: &Path) -> io::Result<ContentTag> {
        FsStore.tag(path)
    }
    fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        lock(&self.writes).push(path.to_path_buf());
        if lock(&self.fail_write).as_deref() == Some(path) {
            return Err(io::Error::other("injected write failure"));
        }
        FsStore.write_atomic(path, bytes)
    }
    fn create_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        FsStore.create_new(path, bytes)
    }
    fn create_dir(&self, path: &Path) -> io::Result<()> {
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
        FsStore.exists(path)
    }
    fn stat(&self, path: &Path) -> io::Result<crate::store::EntryKind> {
        FsStore.stat(path)
    }
    fn list(&self, path: &Path) -> io::Result<Vec<(std::ffi::OsString, crate::store::EntryKind)>> {
        FsStore.list(path)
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

/// [`StdFolderOps`] whose stat logs each path with whether the library write lock was held, answers a fixed status
/// for the paths a test sets, and runs a test's hook once at the stat of one path.
#[derive(Default)]
struct Ops {
    svc: OnceLock<Weak<LibraryService>>,
    stats: Mutex<Vec<(PathBuf, bool)>>,
    under_lock: AtomicBool,
    fixed: Mutex<HashMap<PathBuf, FolderStatus>>,
    on_stat: Mutex<Option<StatHook>>,
}

/// The path whose stat runs the hook (`None` = the next stat of any path) and the hook.
type StatHook = (Option<PathBuf>, Box<dyn FnOnce() + Send>);

impl Ops {
    fn stats_of(&self, path: &Path) -> usize {
        lock(&self.stats)
            .iter()
            .filter(|(at, _)| at == path)
            .count()
    }
}

impl FolderOps for Ops {
    fn stat(&self, p: &Path) -> FolderStatus {
        let mut held = false;
        if let Some(svc) = self.svc.get().and_then(Weak::upgrade) {
            if svc.gate.lib().try_write().is_err() {
                held = true;
                self.under_lock.store(true, Ordering::SeqCst);
            }
        }
        lock(&self.stats).push((p.to_path_buf(), held));
        let hook = {
            let mut hook = lock(&self.on_stat);
            match hook.as_ref() {
                Some((at, _)) if at.as_deref().is_none_or(|at| at == p) => hook.take(),
                _ => None,
            }
        };
        if let Some((_, run)) = hook {
            run();
        }
        match lock(&self.fixed).get(p) {
            Some(status) => status.clone(),
            None => StdFolderOps.stat(p),
        }
    }
    fn list(&self, p: &Path, cap: usize) -> Result<FolderListing, FolderStatus> {
        StdFolderOps.list(p, cap)
    }
    fn canonical(&self, p: &Path) -> io::Result<PathBuf> {
        StdFolderOps.canonical(p)
    }
    fn identity(&self, p: &Path) -> io::Result<engram_dashboard_platform::fs::FileIdentity> {
        StdFolderOps.identity(p)
    }
    fn read(&self, p: &Path, cap: u64) -> io::Result<String> {
        StdFolderOps.read(p, cap)
    }
}

struct Fixed(Vec<AgentProfile>);

impl ProfileStore for Fixed {
    fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
        Ok(())
    }
    fn load(&self) -> StoredProfiles {
        self.0.clone().into()
    }
}

fn agent(presets: &[&str], default_preset: bool) -> AgentProfile {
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
    profile.default_preset = default_preset;
    profile.presets = presets
        .iter()
        .map(|path| AttachedPreset {
            path: (*path).to_owned(),
        })
        .collect();
    profile
}

/// A temp folder (canonical spelling) holding the library root `lib\` and, beside it, the folders a test makes.
struct World {
    _temp: TempDir,
    base: PathBuf,
    disk: Arc<Disk>,
    ops: Arc<Ops>,
    profiles: Vec<AgentProfile>,
    root: bool,
    builtin: bool,
    /// The services' bounded IO workers are settled ([`SettledSpawn`]); else threads.
    settled: bool,
    backends: Arc<dyn Backends>,
    svc: Arc<LibraryService>,
}

impl World {
    fn new() -> World {
        World::with(Vec::new(), true)
    }

    /// [`World::new`] whose bounded IO workers are settled — for a test that counts folder ops or acts at a stat
    /// that follows another stat of the same folder.
    fn settled() -> World {
        World::make(Vec::new(), true, None, true)
    }

    fn with(profiles: Vec<AgentProfile>, root: bool) -> World {
        World::make(profiles, root, None, false)
    }

    /// A world whose built-in mount holds the default preset (`built-in/presets/default.yaml`) as `default_preset` (the
    /// other well-known paths missing).
    fn with_default(default_preset: &str) -> World {
        World::make(Vec::new(), true, Some(default_preset), false)
    }

    /// [`World::new`] over the harness registry `backends`.
    fn with_backends(backends: Arc<dyn Backends>) -> World {
        World::make_with(Vec::new(), true, None, false, backends)
    }

    fn make(
        profiles: Vec<AgentProfile>,
        root: bool,
        default_preset: Option<&str>,
        settled: bool,
    ) -> World {
        let backends = Arc::new(Registry::builtin_like());
        World::make_with(profiles, root, default_preset, settled, backends)
    }

    fn make_with(
        profiles: Vec<AgentProfile>,
        root: bool,
        default_preset: Option<&str>,
        settled: bool,
        backends: Arc<dyn Backends>,
    ) -> World {
        let temp = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(temp.path()).unwrap();
        fs::create_dir_all(base.join("lib")).unwrap();
        fs::create_dir_all(base.join("state")).unwrap();
        if let Some(text) = default_preset {
            let file = base.join("builtin").join("presets").join("default.yaml");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let disk = Arc::new(Disk::default());
        let ops = Arc::new(Ops::default());
        let builtin = default_preset.is_some();
        let svc = build(
            &base, &disk, &ops, &profiles, root, builtin, settled, &backends,
        );
        World {
            _temp: temp,
            base,
            disk,
            ops,
            profiles,
            root,
            builtin,
            settled,
            backends,
            svc,
        }
    }

    /// A second service over the same folder — a daemon restart.
    fn rebuild(&self) -> Arc<LibraryService> {
        build(
            &self.base,
            &self.disk,
            &self.ops,
            &self.profiles,
            self.root,
            self.builtin,
            self.settled,
            &self.backends,
        )
    }

    fn lib(&self, rel: &str) -> PathBuf {
        MountPath::parse(rel)
            .unwrap()
            .to_path(&self.base.join("lib"))
    }

    fn put(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.lib(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn bytes(&self, rel: &str) -> Vec<u8> {
        fs::read(self.lib(rel)).unwrap()
    }

    fn text(&self, rel: &str) -> String {
        String::from_utf8(self.bytes(rel)).unwrap()
    }

    /// A folder outside the library, created; its normalized spelling.
    fn folder(&self, name: &str) -> String {
        let path = self.base.join(name);
        fs::create_dir_all(&path).unwrap();
        normalize_folder(&path)
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn writes(&self) -> usize {
        lock(&self.disk.writes).len()
    }

    fn view(&self, rel: &str) -> PresetView {
        self.svc.preset_get(&AssetRef::Library(lp(rel))).unwrap()
    }

    fn catalog_rev(&self, rel: &str) -> Option<String> {
        self.svc.with_read(|state| {
            match state.catalog.get(&key(&lp(rel))).map(|item| &item.content) {
                Some(ItemContent::Preset { rev, .. }) => Some(rev.clone()),
                _ => None,
            }
        })
    }

    fn read_seq(&self, rel: &str) -> u64 {
        self.svc
            .with_read(|state| state.catalog.get(&key(&lp(rel))).unwrap().read_seq)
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

fn build(
    base: &Path,
    disk: &Arc<Disk>,
    ops: &Arc<Ops>,
    profiles: &[AgentProfile],
    root: bool,
    builtin: bool,
    settled: bool,
    backends: &Arc<dyn Backends>,
) -> Arc<LibraryService> {
    let state = base.join("state");
    let config = match root {
        true => LibraryConfig::usable(&state, MountPlace::Explicit(base.join("lib"))),
        false => LibraryConfig::missing(&state),
    };
    let values = LibraryValues {
        registry: Arc::new(ProfileRegistry::new(Arc::new(Fixed(profiles.to_vec())))),
        backends: Arc::clone(backends),
        config,
        default_root: base.join("default-library"),
        daemon_id: "test-daemon".to_owned(),
        root_generation_base: 7,
        builtin_dir: builtin.then(|| base.join("builtin")),
        shipped_dir: None,
        shipped_digests: Default::default(),
        launch_root: base.join("launch"),
        home: None,
        env: Arc::new(|_| None),
    };
    let io = BoundedIo::new(
        IO_LIMIT,
        LaunchWaits::LAUNCH,
        LIST_CAP,
        Arc::clone(ops) as Arc<dyn FolderOps>,
        match settled {
            true => Arc::new(SettledSpawn) as Arc<dyn Spawn>,
            false => Arc::new(ThreadSpawn),
        },
    );
    let svc = Arc::new(LibraryService::new(
        values,
        Arc::clone(disk) as Arc<dyn LibraryStore>,
        io,
    ));
    // The first service of a world is the one the stat probe watches.
    let _ = ops.svc.set(Arc::downgrade(&svc));
    svc
}

fn lp(text: &str) -> LibPath {
    LibPath::parse(text).unwrap()
}

fn preset(body: &str) -> String {
    format!("kind: preset\nversion: 1\n{body}")
}

fn item(path: &str) -> NewItem {
    NewItem {
        path: path.to_owned(),
        backend: None,
    }
}

fn tagged(path: &str, backend: &str) -> NewItem {
    NewItem {
        path: path.to_owned(),
        backend: Some(backend.to_owned()),
    }
}

/// A draft sending the four item lists empty and leaving hooks and folders as they are; a test fills in what it sends.
fn sent_lists() -> PresetDraft {
    PresetDraft {
        presets: Some(Vec::new()),
        instructions: Some(Vec::new()),
        skills: Some(Vec::new()),
        settings: Some(Vec::new()),
        ..PresetDraft::default()
    }
}

fn items(paths: &[&str]) -> AddEntries {
    AddEntries::Items(paths.iter().map(|path| item(path)).collect())
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|text| (*text).to_owned()).collect()
}

fn paths(rows: &[PresetRow]) -> Vec<&str> {
    rows.iter().map(|row| row.path.as_str()).collect()
}

fn folder_paths(view: &PresetView) -> Vec<&str> {
    view.folders
        .iter()
        .map(|folder| folder.path.as_str())
        .collect()
}

fn skips(edit: &PartialEdit) -> Vec<(&str, &str)> {
    edit.skipped
        .iter()
        .map(|skip| (skip.item.as_str(), skip.reason.code.as_str()))
        .collect()
}

fn refused<T: std::fmt::Debug>(answer: Result<T, LibraryRefusal>) -> (RefusalClass, Reason) {
    match answer {
        Err(LibraryRefusal::Refused { class, reason }) => (class, reason),
        other => panic!("expected a refusal: {other:?}"),
    }
}

fn code(refusal: &(RefusalClass, Reason)) -> (RefusalClass, &str) {
    (refusal.0, refusal.1.code.as_str())
}

/// The library most tests start from: three instructions, a skill, a settings asset and preset `P.yaml`.
fn library(w: &World, p_body: &str) {
    w.put("rules/a.md", "a");
    w.put("rules/b.md", "b");
    w.put("rules/c.md", "c");
    w.put("skills/s/SKILL.md", "---\nname: s\ndescription: d\n---\n");
    w.put("S.yaml", "kind: settings\nversion: 1\n");
    w.put("P.yaml", &preset(p_body));
}

// ── rev and the view ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn rev_is_the_sha256_of_the_exact_bytes_and_equal_across_a_service_rebuild() {
    let w = World::new();
    let text = format!(
        "\u{feff}{}",
        preset("instructions:\n- library/rules/a.md\n")
    );
    w.put("rules/a.md", "a");
    w.put("P.yaml", &text);
    let view = w.view("library/P.yaml");
    assert_eq!(view.rev, sha256_hex(text.as_bytes()));
    let rebuilt = w
        .rebuild()
        .preset_get(&AssetRef::Library(lp("library/P.yaml")))
        .unwrap();
    assert_eq!(rebuilt.rev, view.rev);
}

#[test]
fn the_view_shows_each_row_with_its_state_and_counts_the_agents() {
    let w = World::make(
        vec![agent(&["library/P.yaml"], false), agent(&[], true)],
        true,
        Some(&preset("")),
        false,
    );
    library(
        &w,
        "description: team\npresets:\n- library/P.yaml\ninstructions:\n- library/rules/a.md\n- library/gone.md\n- library/S.yaml\n\
         skills:\n- library/skills/s\n",
    );
    let view = w.view("library/P.yaml");
    assert_eq!(view.description.as_deref(), Some("team"));
    let state = |row: &PresetRow| row.state.as_ref().map(|state| state.code.clone());
    assert_eq!(
        view.instructions.iter().map(state).collect::<Vec<_>>(),
        [
            None,
            Some(NOT_FOUND.to_owned()),
            Some(WRONG_KIND.to_owned())
        ]
    );
    assert_eq!(state(&view.presets[0]).as_deref(), Some(PRESET_CYCLE));
    assert_eq!(state(&view.skills[0]), None);
    assert!(view.problems.iter().any(
        |problem| matches!(problem, BlockReason::Missing { item, .. } if item == "library/gone.md")
    ));
    assert_eq!(view.agents, 1);
    let default = w
        .svc
        .preset_get(&AssetRef::Library(WellKnown::DefaultPreset.path()))
        .unwrap();
    assert_eq!(default.agents, 1, "the agent whose default slot is on");
}

#[test]
fn the_view_lists_folders_normalized_and_deduplicated_with_their_stat() {
    let w = World::new();
    let f1 = w.folder("f1");
    let sep = std::path::MAIN_SEPARATOR;
    let gone = w.base.join("gone").to_string_lossy().into_owned();
    w.put(
        "P.yaml",
        &preset(&format!(
            "folders:\n- '{f1}'\n- '{f1}{sep}'\n- '{f1}{sep}..{sep}f1'\n- rel/x\n- '{gone}'\n"
        )),
    );
    let view = w.view("library/P.yaml");
    let shown: Vec<(&str, Option<&FolderStatus>)> = view
        .folders
        .iter()
        .map(|folder| (folder.path.as_str(), folder.status.as_ref()))
        .collect();
    assert_eq!(
        shown,
        [
            (f1.as_str(), Some(&FolderStatus::Ok)),
            ("rel/x", None),
            (gone.as_str(), Some(&FolderStatus::Missing)),
        ]
    );
}

// ADR-0400 decision 4: with no mount registered a library path names no mount — absent, not unavailable.
#[test]
fn the_builtin_default_answers_with_no_root_while_library_presets_and_edits_do_not() {
    let w = World::make(Vec::new(), false, Some(&preset("")), false);
    w.put("P.yaml", &preset(""));
    let default = w
        .svc
        .preset_get(&AssetRef::Library(WellKnown::DefaultPreset.path()))
        .unwrap();
    assert_eq!(default.path, "built-in/presets/default.yaml");
    let got = refused(w.svc.preset_get(&AssetRef::Library(lp("library/P.yaml"))));
    assert_eq!(code(&got), (RefusalClass::NotFound, NOT_FOUND));
    let added = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(code(&added), (RefusalClass::NotFound, NOT_FOUND));
    let builtin_only = PresetDraft {
        instructions: Some(vec![item("built-in/instructions/priming.md")]),
        ..sent_lists()
    };
    assert!(w
        .svc
        .preset_check(&lp("library/P.yaml"), &builtin_only, None)
        .is_ok());
    let library_draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &library_draft, None)
        .unwrap();
    // With no mount the check answers; its library item stands behind the block-④ row of an unset library.
    assert!(
        matches!(
            checked.problems.as_slice(),
            [BlockReason::LibraryUnavailable { reason }] if reason.code == LIBRARY_UNAVAILABLE
        ),
        "{:?}",
        checked.problems
    );
}

// ── add · remove ────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn add_is_idempotent_and_a_second_add_of_the_same_item_is_skipped() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let added = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &items(&["library/rules/b.md"]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(added.applied, ["library/rules/b.md"]);
    assert_eq!(
        paths(&added.view.instructions),
        ["library/rules/a.md", "library/rules/b.md"]
    );
    let (bytes, writes) = (w.bytes("P.yaml"), w.writes());
    let again = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &items(&["library/rules/b.md"]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(skips(&again), [("library/rules/b.md", ALREADY_PRESENT)]);
    assert_eq!(w.bytes("P.yaml"), bytes);
    assert_eq!(w.writes(), writes);
    assert_eq!(again.view.rev, added.view.rev);
}

#[test]
fn add_skips_each_item_that_cannot_be_listed_with_its_reason_and_applies_the_rest() {
    let w = World::new();
    library(&w, "");
    w.put("Q.yaml", &preset("presets:\n- library/P.yaml\n"));
    let entries = AddEntries::Items(vec![
        item("library/a//b"),
        item("library/gone.md"),
        tagged("library/rules/a.md", "nobody"),
        tagged("library/S.yaml", "claude"),
        item("built-in/presets/default.yaml"),
        item("library/Q.yaml"),
        item("library/P.yaml"),
        item("library/skills/s/SKILL.md"),
        tagged("library/rules/b.md", "Codex"),
        item("library/skills/s"),
        item("library/S.yaml"),
        item("library/rules/b.md"),
    ]);
    let added = w
        .svc
        .preset_add(&lp("library/P.yaml"), &entries, None, None)
        .unwrap();
    assert_eq!(
        skips(&added),
        [
            ("library/a//b", ITEM_PATH_INVALID),
            ("library/gone.md", NOT_FOUND),
            ("library/rules/a.md", HARNESS_TAG_UNKNOWN),
            ("library/S.yaml", HARNESS_TAG_NOT_ALLOWED),
            ("built-in/presets/default.yaml", NOT_FOUND),
            ("library/Q.yaml", PRESET_CYCLE),
            ("library/P.yaml", PRESET_CYCLE),
            ("library/skills/s/SKILL.md", WRONG_KIND),
            ("library/rules/b.md", ALREADY_PRESENT),
        ]
    );
    assert_eq!(
        added.applied,
        ["library/rules/b.md", "library/skills/s", "library/S.yaml"]
    );
    let view = added.view;
    assert_eq!(paths(&view.instructions), ["library/rules/b.md"]);
    assert_eq!(view.instructions[0].backend.as_deref(), Some("codex"));
    assert_eq!(paths(&view.skills), ["library/skills/s"]);
    assert_eq!(paths(&view.settings), ["library/S.yaml"]);
}

#[test]
fn add_places_items_after_the_anchor_in_call_order_and_appends_without_one() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/c.md\n",
    );
    w.put("rules/d.md", "d");
    w.put("rules/e.md", "e");
    let p = lp("library/P.yaml");
    let view = w
        .svc
        .preset_add(
            &p,
            &items(&["library/rules/b.md", "library/rules/d.md"]),
            Some("library/rules/a.md"),
            None,
        )
        .unwrap()
        .view;
    assert_eq!(
        paths(&view.instructions),
        [
            "library/rules/a.md",
            "library/rules/b.md",
            "library/rules/d.md",
            "library/rules/c.md"
        ]
    );
    let view = w
        .svc
        .preset_add(
            &p,
            &items(&["library/rules/e.md"]),
            Some("library/rules/zz.md"),
            None,
        )
        .unwrap()
        .view;
    assert_eq!(
        paths(&view.instructions).last(),
        Some(&"library/rules/e.md")
    );
}

#[test]
fn remove_drops_every_entry_of_an_item_and_is_idempotent() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/b.md\n- path: library/rules/a.md\n  harness: codex\n",
    );
    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let view = w
        .svc
        .preset_remove(&lp("library/P.yaml"), &remove, None)
        .unwrap();
    assert_eq!(paths(&view.instructions), ["library/rules/b.md"]);
    let writes = w.writes();
    let again = w
        .svc
        .preset_remove(&lp("library/P.yaml"), &remove, None)
        .unwrap();
    assert_eq!(
        w.writes(),
        writes,
        "removing what is not there writes nothing"
    );
    assert_eq!(again.rev, view.rev);
}

// T-123: a preset file changed outside Engram between the edit's read and its write is not overwritten — the edit
//   refuses `rev-mismatch` with the current rev, writes nothing, and the catalog takes the current bytes.
#[test]
fn a_file_changed_between_the_read_and_the_write_is_refused_rev_mismatch_and_kept() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/b.md\n",
    );
    w.view("library/P.yaml");
    let outside =
        preset("instructions:\n- library/rules/a.md\n- library/rules/c.md\n# edited outside\n");
    let (file, text) = (w.lib("P.yaml"), outside.clone());
    *lock(&w.disk.after_read) = Some((
        w.lib("P.yaml"),
        Box::new(move || fs::write(file, text).unwrap()),
    ));

    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let stale = refused(w.svc.preset_remove(&lp("library/P.yaml"), &remove, None));

    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    let current = sha256_hex(outside.as_bytes());
    assert_eq!(stale.1.args["rev"], current);
    assert_eq!(w.writes(), 0, "nothing written");
    assert_eq!(w.text("P.yaml"), outside, "the outside edit survives");
    assert_eq!(w.catalog_rev("library/P.yaml"), Some(current));
}

// T-123: a tag that moved between the edit's read and its write over the same bytes (a touch, a sync tool rewriting
//   them) is no outside edit — the edit writes.
#[test]
fn a_tag_moved_over_the_same_bytes_between_the_read_and_the_write_still_writes() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/b.md\n",
    );
    w.view("library/P.yaml");
    let file = w.lib("P.yaml");
    *lock(&w.disk.after_read) = Some((
        w.lib("P.yaml"),
        Box::new(move || {
            let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
            fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(past)
                .unwrap();
        }),
    ));

    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let view = w
        .svc
        .preset_remove(&lp("library/P.yaml"), &remove, None)
        .unwrap();

    assert_eq!(paths(&view.instructions), ["library/rules/b.md"]);
    assert_eq!(w.writes(), 1);
    assert!(!w.text("P.yaml").contains("rules/a.md"));
}

// T-123: a file that grew past the read cap between the edit's read and its write cannot be read again — the edit
//   refuses `rev-mismatch` with `rev` null (the per-file answer a walk skips, not `library-read-failed`, which stops
//   it), writes nothing and applies nothing.
#[test]
fn a_file_that_grew_past_the_read_cap_before_the_write_is_refused_rev_mismatch() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let before = w.view("library/P.yaml").rev;
    let file = w.lib("P.yaml");
    *lock(&w.disk.after_read) = Some((
        w.lib("P.yaml"),
        Box::new(move || {
            let mut text = preset("instructions:\n- library/rules/a.md\n");
            text.push_str(&"#".repeat(LIBRARY_READ_CAP as usize));
            fs::write(file, text).unwrap();
        }),
    ));

    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let stale = refused(w.svc.preset_remove(&lp("library/P.yaml"), &remove, None));

    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    assert_eq!(stale.1.args["rev"], Value::Null);
    assert_eq!(w.writes(), 0, "nothing written");
    assert!(fs::metadata(w.lib("P.yaml")).unwrap().len() > LIBRARY_READ_CAP);
    assert_eq!(
        w.catalog_rev("library/P.yaml"),
        Some(before),
        "nothing applied"
    );
}

// T-123 · ADR-0365: a preset whose folder became a link between the edit's read and its write is not followed — the
//   re-check's admission refuses it `rev-mismatch` with `rev` null; nothing behind the link is read, applied or
//   written.
#[test]
fn a_preset_whose_folder_became_a_link_before_the_write_is_refused_and_not_followed() {
    let w = World::new();
    library(&w, "");
    w.put(
        "team/T.yaml",
        &preset("instructions:\n- library/rules/a.md\n"),
    );
    let before = w.view("library/team/T.yaml").rev;
    let outside = w.base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let theirs = preset("instructions:\n- library/rules/b.md\n");
    fs::write(outside.join("T.yaml"), &theirs).unwrap();
    let (team, target) = (w.lib("team"), outside.clone());
    *lock(&w.disk.after_read) = Some((
        w.lib("team/T.yaml"),
        Box::new(move || {
            fs::remove_dir_all(&team).unwrap();
            link_dir(&target, &team).unwrap();
        }),
    ));

    let file = w.lib("team/T.yaml");
    let reads = || {
        lock(&w.disk.reads)
            .iter()
            .filter(|read| **read == file)
            .count()
    };
    let earlier = reads();

    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let stale = refused(
        w.svc
            .preset_remove(&lp("library/team/T.yaml"), &remove, None),
    );

    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    assert_eq!(stale.1.args["rev"], Value::Null);
    assert_eq!(
        reads() - earlier,
        1,
        "the edit's read only — not read again through the link"
    );
    assert_eq!(w.writes(), 0, "nothing written");
    assert_eq!(fs::read_to_string(outside.join("T.yaml")).unwrap(), theirs);
    assert_eq!(
        w.catalog_rev("library/team/T.yaml"),
        Some(before),
        "nothing from behind the link applied"
    );
}

// ── reorder ─────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn reorder_refuses_a_stale_rev_and_an_order_that_is_not_a_permutation() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/b.md\n",
    );
    let p = lp("library/P.yaml");
    let rev = w.view("library/P.yaml").rev;
    let swapped = strings(&["library/rules/b.md", "library/rules/a.md"]);
    let stale = refused(
        w.svc
            .preset_reorder(&p, ListName::Instructions, &swapped, "stale", None),
    );
    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    assert_eq!(stale.1.args["rev"], rev);
    let other = strings(&["library/rules/b.md", "library/rules/c.md"]);
    let mismatch = refused(
        w.svc
            .preset_reorder(&p, ListName::Instructions, &other, &rev, None),
    );
    assert_eq!(
        code(&mismatch),
        (RefusalClass::InvalidArgument, REORDER_ORDER_MISMATCH)
    );
    assert_eq!(
        mismatch.1.args["expected"],
        json!(["library/rules/a.md", "library/rules/b.md"])
    );
    assert_eq!(w.writes(), 0);
    let view = w
        .svc
        .preset_reorder(&p, ListName::Instructions, &swapped, &rev, None)
        .unwrap();
    assert_eq!(
        paths(&view.instructions),
        ["library/rules/b.md", "library/rules/a.md"]
    );
}

#[test]
fn reorder_of_folders_writes_the_normalized_deduplicated_list() {
    let w = World::new();
    let (f1, f2) = (w.folder("f1"), w.folder("f2"));
    let sep = std::path::MAIN_SEPARATOR;
    w.put(
        "P.yaml",
        &preset(&format!("folders:\n- '{f1}{sep}'\n- '{f2}'\n- '{f1}'\n")),
    );
    let rev = w.view("library/P.yaml").rev;
    let order = vec![f2.clone(), format!("{f1}{sep}")];
    let view = w
        .svc
        .preset_reorder(&lp("library/P.yaml"), ListName::Folders, &order, &rev, None)
        .unwrap();
    assert_eq!(folder_paths(&view), [f2.as_str(), f1.as_str()]);
    let text = w.text("P.yaml");
    assert_eq!(text.matches(f1.as_str()).count(), 1, "{text}");
    assert!(!text.contains(&format!("{f1}{sep}")), "{text}");
}

// ── setHarness ──────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn set_backend_applies_per_item_skips_what_it_cannot_tag_and_keeps_an_entrys_other_keys() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- path: library/rules/a.md\n  note: keep me\nskills:\n- library/skills/s\nsettings:\n- library/S.yaml\n",
    );
    let p = lp("library/P.yaml");
    let named = strings(&[
        "library/rules/a.md",
        "library/skills/s",
        "library/S.yaml",
        "library/gone.md",
    ]);
    let set = w
        .svc
        .preset_set_backend(&p, &named, Some("codex"), None)
        .unwrap();
    assert_eq!(set.applied, ["library/rules/a.md", "library/skills/s"]);
    assert_eq!(
        skips(&set),
        [
            ("library/S.yaml", HARNESS_TAG_NOT_ALLOWED),
            ("library/gone.md", NOT_FOUND)
        ]
    );
    assert_eq!(set.view.instructions[0].backend.as_deref(), Some("codex"));
    assert_eq!(set.view.skills[0].backend.as_deref(), Some("codex"));
    let text = w.text("P.yaml");
    assert!(text.contains("note: keep me"), "{text}");
    let writes = w.writes();
    let unknown = refused(w.svc.preset_set_backend(
        &p,
        &strings(&["library/rules/a.md"]),
        Some("nobody"),
        None,
    ));
    assert_eq!(
        code(&unknown),
        (RefusalClass::InvalidArgument, HARNESS_TAG_UNKNOWN)
    );
    assert_eq!(w.writes(), writes);
}

// ADR-0420: an `add` puts a hook folder into `hooks`, the list of its kind, and `setHarness` tags it there.
#[test]
fn add_puts_a_hook_into_hooks_and_set_backend_tags_it() {
    let w = World::new();
    library(&w, "");
    w.put("hooks/h/hooks.json", r#"{"hooks": {}}"#);
    let p = lp("library/P.yaml");
    let item = NewItem {
        path: "library/hooks/h".to_owned(),
        backend: None,
    };
    let added = w
        .svc
        .preset_add(&p, &AddEntries::Items(vec![item]), None, None)
        .unwrap();
    assert_eq!(added.applied, ["library/hooks/h"]);
    assert_eq!(paths(&added.view.hooks), ["library/hooks/h"]);
    let set = w
        .svc
        .preset_set_backend(&p, &strings(&["library/hooks/h"]), Some("claude"), None)
        .unwrap();
    assert_eq!(set.applied, ["library/hooks/h"]);
    assert_eq!(set.view.hooks[0].backend.as_deref(), Some("claude"));
    let text = w.text("P.yaml");
    assert!(
        text.contains("hooks:\n- path: library/hooks/h\n  harness: claude\n"),
        "{text}"
    );
}

// ── save ────────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn save_refuses_every_mismatch_whole_and_leaves_the_file_untouched() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    w.put("Q.yaml", &preset("presets:\n- library/P.yaml\n"));
    w.put("P2.yaml", &preset(""));
    let f1 = w.folder("f1");
    let sep = std::path::MAIN_SEPARATOR;
    let draft = PresetDraft {
        presets: Some(vec![
            item("built-in/presets/default.yaml"),
            item("library/Q.yaml"),
            tagged("library/P2.yaml", "claude"),
        ]),
        instructions: Some(vec![
            item("library/a//b"),
            item("library/rules/a.md"),
            tagged("library/rules/a.md", "codex"),
            tagged("library/rules/b.md", "nobody"),
        ]),
        skills: Some(vec![item("library/rules/a.md")]),
        hooks: Some(vec![item("library/rules/a.md")]),
        settings: Some(Vec::new()),
        folders: Some(vec!["rel/x".to_owned(), f1.clone(), format!("{f1}{sep}")]),
    };
    let before = w.bytes("P.yaml");
    let save = refused(w.svc.preset_save(&lp("library/P.yaml"), &draft, None, None));
    assert_eq!(
        code(&save),
        (RefusalClass::InvalidArgument, PRESET_SAVE_REFUSED)
    );
    let listed: Vec<(&str, &str)> = save.1.args["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["list"].as_str().unwrap(),
                entry["code"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("presets", PRESET_CYCLE),
            ("presets", HARNESS_TAG_NOT_ALLOWED),
            ("instructions", ITEM_PATH_INVALID),
            ("instructions", ITEM_DUPLICATE),
            ("instructions", HARNESS_TAG_UNKNOWN),
            ("skills", WRONG_KIND),
            ("hooks", WRONG_KIND),
            ("folders", FOLDER_PATH_RELATIVE),
            ("folders", ITEM_DUPLICATE),
        ]
    );
    assert_eq!(w.bytes("P.yaml"), before);
    assert_eq!(w.writes(), 0);
}

#[test]
fn save_keeps_missing_items_and_folders_as_legal_content_and_leaves_other_keys() {
    let w = World::new();
    library(
        &w,
        "description: team rules\nx-owner: me\ninstructions:\n- library/rules/a.md\n",
    );
    let gone = w.base.join("gone").to_string_lossy().into_owned();
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md"), item("library/gone.md")]),
        folders: Some(vec![gone]),
        ..sent_lists()
    };
    let view = w
        .svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert_eq!(
        paths(&view.instructions),
        ["library/rules/a.md", "library/gone.md"]
    );
    assert_eq!(view.instructions[1].state.as_ref().unwrap().code, NOT_FOUND);
    assert_eq!(view.folders[0].status, Some(FolderStatus::Missing));
    let text = w.text("P.yaml");
    assert!(
        text.contains("description: team rules") && text.contains("x-owner: me"),
        "{text}"
    );
}

#[test]
fn save_of_a_respelled_item_keeps_its_entry_and_other_keys() {
    // A respelling keeps the item only when it has the same catalog key — where names fold case.
    if !same_path(Path::new("Rules/A.md"), Path::new("rules/a.md")) {
        return;
    }
    let w = World::new();
    library(
        &w,
        "instructions:\n- path: library/rules/a.md\n  note: keep me\n",
    );
    let draft = PresetDraft {
        instructions: Some(vec![item("library/Rules/A.md")]),
        ..sent_lists()
    };
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    let text = w.text("P.yaml");
    assert!(
        text.contains("path: library/Rules/A.md") && text.contains("note: keep me"),
        "{text}"
    );
}

#[test]
fn save_with_a_base_rev_other_than_the_file_refuses_rev_mismatch() {
    let w = World::new();
    library(&w, "");
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let stale = refused(
        w.svc
            .preset_save(&lp("library/P.yaml"), &draft, Some("old"), None),
    );
    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    assert_eq!(w.writes(), 0);
    let rev = w.view("library/P.yaml").rev;
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, Some(&rev), None)
        .unwrap();
    assert_eq!(w.writes(), 1);
}

// ── the pipeline ────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_target_gone_from_disk_answers_not_found_and_is_not_recreated() {
    let w = World::new();
    library(&w, "");
    w.put("team/T.yaml", &preset(""));
    w.view("library/P.yaml");
    fs::remove_file(w.lib("P.yaml")).unwrap();
    let gone = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(code(&gone), (RefusalClass::NotFound, NOT_FOUND));
    assert!(!w.lib("P.yaml").exists());
    fs::remove_dir_all(w.lib("team")).unwrap();
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let parent_gone = refused(
        w.svc
            .preset_save(&lp("library/team/T.yaml"), &draft, None, None),
    );
    assert_eq!(code(&parent_gone), (RefusalClass::NotFound, NOT_FOUND));
    assert!(!w.lib("team").exists(), "the parent is not re-created");
    assert_eq!(w.writes(), 0);
}

#[test]
fn writer_and_reader_refusals_leave_the_file_untouched() {
    let w = World::new();
    library(&w, "big: 1e20\n");
    w.put("B.yaml", "kind: preset\nversion: [\n");
    let before = w.bytes("P.yaml");
    let writer = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(
        code(&writer),
        (RefusalClass::InvalidArgument, "preset-write-number-range")
    );
    assert_eq!(w.bytes("P.yaml"), before);
    let reader = refused(w.svc.preset_add(
        &lp("library/B.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(code(&reader), (RefusalClass::InvalidArgument, YAML_SYNTAX));
    assert_eq!(w.writes(), 0);
    let view = refused(w.svc.preset_get(&AssetRef::Library(lp("library/B.yaml"))));
    assert_eq!(code(&view), (RefusalClass::InvalidArgument, YAML_SYNTAX));
}

#[test]
fn bytes_read_that_differ_from_the_catalog_are_applied_also_on_a_refusal() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let old = w.view("library/P.yaml").rev;
    let outside = preset("instructions:\n- library/rules/a.md\n- library/rules/b.md\n");
    w.put("P.yaml", &outside);
    let p = lp("library/P.yaml");
    let order = strings(&["library/rules/b.md", "library/rules/a.md"]);
    let stale = refused(
        w.svc
            .preset_reorder(&p, ListName::Instructions, &order, &old, None),
    );
    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    let new = sha256_hex(outside.as_bytes());
    assert_eq!(stale.1.args["rev"], new);
    assert_eq!(
        w.catalog_rev("library/P.yaml"),
        Some(new.clone()),
        "the catalog holds the bytes read"
    );
    assert_eq!(
        paths(&w.view("library/P.yaml").instructions),
        ["library/rules/a.md", "library/rules/b.md"]
    );
    w.svc
        .preset_reorder(&p, ListName::Instructions, &order, &new, None)
        .unwrap();
}

#[test]
fn a_read_error_answers_library_read_failed_and_leaves_the_catalog() {
    let w = World::new();
    library(&w, "");
    let rev = w.view("library/P.yaml").rev;
    *lock(&w.disk.fail_read) = Some(w.lib("P.yaml"));
    let failed = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(
        code(&failed),
        (RefusalClass::Unavailable, LIBRARY_READ_FAILED)
    );
    assert_eq!(w.catalog_rev("library/P.yaml"), Some(rev));
    assert_eq!(w.writes(), 0);
}

#[test]
fn a_write_failure_answers_library_write_failed_and_applies_only_bytes_that_differ() {
    let w = World::new();
    library(&w, "");
    let rev = w.view("library/P.yaml").rev;
    let seq = w.read_seq("library/P.yaml");
    *lock(&w.disk.fail_write) = Some(w.lib("P.yaml"));
    let add = || {
        w.svc.preset_add(
            &lp("library/P.yaml"),
            &items(&["library/rules/a.md"]),
            None,
            None,
        )
    };
    assert_eq!(
        code(&refused(add())),
        (RefusalClass::Unavailable, LIBRARY_WRITE_FAILED)
    );
    assert_eq!(w.catalog_rev("library/P.yaml"), Some(rev));
    assert_eq!(
        w.read_seq("library/P.yaml"),
        seq,
        "bytes equal to the catalog item are not applied"
    );
    let outside = preset("description: changed\n");
    w.put("P.yaml", &outside);
    assert_eq!(refused(add()).1.code, LIBRARY_WRITE_FAILED);
    assert_eq!(
        w.catalog_rev("library/P.yaml"),
        Some(sha256_hex(outside.as_bytes()))
    );
    assert_eq!(w.text("P.yaml"), outside);
}

#[test]
fn an_edit_that_changes_nothing_writes_nothing_and_keeps_rev() {
    let w = World::new();
    let f1 = w.folder("f1");
    library(
        &w,
        &format!(
            "instructions:\n- path: library/rules/a.md\n  harness: codex\n- library/rules/b.md\nfolders:\n- '{f1}'\n"
        ),
    );
    let view = w.view("library/P.yaml");
    let p = lp("library/P.yaml");
    let svc = &w.svc;
    svc.preset_remove(
        &p,
        &RemoveEntries::Items(strings(&["library/rules/zz.md"])),
        None,
    )
    .unwrap();
    svc.preset_add(
        &p,
        &items(&["library/rules/b.md", "library/gone.md"]),
        None,
        None,
    )
    .unwrap();
    svc.preset_add(&p, &AddEntries::Folders(vec![f1.clone()]), None, None)
        .unwrap();
    svc.preset_set_backend(&p, &strings(&["library/rules/a.md"]), Some("codex"), None)
        .unwrap();
    let order = strings(&["library/rules/a.md", "library/rules/b.md"]);
    svc.preset_reorder(&p, ListName::Instructions, &order, &view.rev, None)
        .unwrap();
    let draft = PresetDraft {
        instructions: Some(vec![
            tagged("library/rules/a.md", "codex"),
            item("library/rules/b.md"),
        ]),
        folders: Some(vec![f1]),
        ..sent_lists()
    };
    let after = svc.preset_save(&p, &draft, Some(&view.rev), None).unwrap();
    assert_eq!(w.writes(), 0);
    assert_eq!(after.rev, view.rev);
}

/// A line whose link probe fails is not `not-found` but `library-read-failed`, and a path under a file stays
/// `not-found` — the rule of the answer's problems, so the two agree (ADR-0387).
#[test]
fn a_failed_link_probe_marks_the_line_as_the_problems_mark_the_row() {
    let w = World::new();
    library(&w, "instructions:\n- library/gone.md\n");
    let state_and_problem = |view: &PresetView| {
        let state = view.instructions[0].state.clone().expect("a state");
        let [problem] = view.problems.as_slice() else {
            panic!("{:?}", view.problems)
        };
        let row = match problem {
            BlockReason::Missing { reason, .. } | BlockReason::Broken { reason, .. } => {
                reason.clone()
            }
            other => panic!("{other:?}"),
        };
        (state, row)
    };
    *lock(&w.disk.fail_link) = Some(io::ErrorKind::PermissionDenied);
    let (state, row) = state_and_problem(&w.view("library/P.yaml"));
    assert_eq!(state.code, LIBRARY_READ_FAILED);
    assert_eq!(state.args["path"], "library/gone.md");
    assert_eq!(row.code, LIBRARY_READ_FAILED);

    *lock(&w.disk.fail_link) = Some(io::ErrorKind::NotADirectory);
    let (state, row) = state_and_problem(&w.view("library/P.yaml"));
    assert_eq!(
        (state.code.as_str(), row.code.as_str()),
        (NOT_FOUND, NOT_FOUND)
    );
}

#[test]
fn an_edit_through_a_link_or_on_a_dot_or_temp_name_is_refused_before_any_read() {
    let w = World::new();
    library(&w, "instructions:\n- library/team/x.md\n");
    let outside = w.base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    let theirs = preset("");
    fs::write(outside.join("T.yaml"), &theirs).unwrap();
    fs::write(outside.join("x.md"), "x").unwrap();
    link_dir(&outside, &w.lib("team")).unwrap();
    let view = w.view("library/P.yaml");
    assert_eq!(
        view.instructions[0].state.as_ref().unwrap().code,
        PATH_THROUGH_LINK
    );
    let through = refused(w.svc.preset_add(
        &lp("library/team/T.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(
        code(&through),
        (RefusalClass::InvalidArgument, PATH_THROUGH_LINK)
    );
    let team = w.lib("team");
    assert!(
        !lock(&w.disk.reads)
            .iter()
            .any(|read| read.starts_with(&team)),
        "nothing below the link was read"
    );
    assert_eq!(fs::read_to_string(outside.join("T.yaml")).unwrap(), theirs);
    w.put(".hidden/H.yaml", &preset(""));
    for name in ["library/.hidden/H.yaml", "library/P.yaml.tmp12.3"] {
        let hidden =
            refused(
                w.svc
                    .preset_add(&lp(name), &items(&["library/rules/a.md"]), None, None),
            );
        assert_eq!(
            code(&hidden),
            (RefusalClass::InvalidArgument, ITEM_PATH_INVALID),
            "{name}"
        );
    }
    let dot = w.lib(".hidden");
    assert!(!lock(&w.disk.reads)
        .iter()
        .any(|read| read.starts_with(&dot)));
    assert_eq!(w.writes(), 0);
}

// ── folders ─────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_folder_add_is_all_or_nothing_and_names_each_bad_path() {
    let w = World::new();
    library(&w, "");
    let good = w.folder("good");
    let cmd_unsafe = w.folder("a&b");
    let locked = w.folder("locked");
    lock(&w.ops.fixed).insert(
        PathBuf::from(&locked),
        FolderStatus::Unreadable("denied".to_owned()),
    );
    let file = w.base.join("file.txt");
    fs::write(&file, "x").unwrap();
    let file = file.to_string_lossy().into_owned();
    let missing = w.base.join("missing").to_string_lossy().into_owned();
    let given = vec![
        good,
        "rel/x".to_owned(),
        missing.clone(),
        file.clone(),
        cmd_unsafe.clone(),
        locked.clone(),
    ];
    let all = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &AddEntries::Folders(given),
        None,
        None,
    ));
    assert_eq!(
        code(&all),
        (RefusalClass::InvalidArgument, PRESET_FOLDERS_REFUSED)
    );
    assert_eq!(
        all.1.args["folders"],
        json!([
            { "path": "rel/x", "code": FOLDER_PATH_RELATIVE },
            { "path": missing, "code": FOLDER_NOT_FOUND, "why": "missing" },
            { "path": file, "code": FOLDER_NOT_FOUND, "why": "not a folder" },
            { "path": cmd_unsafe, "code": FOLDER_PATH_CLI_UNSAFE },
            { "path": locked, "code": FOLDER_UNREADABLE, "why": "denied" },
        ])
    );
    assert_eq!(w.writes(), 0);
}

#[test]
fn a_folder_add_matches_by_normalized_key_skips_what_is_listed_and_stores_normalized() {
    let w = World::new();
    let (f1, f2, f3) = (w.folder("f1"), w.folder("f2"), w.folder("f3"));
    let sep = std::path::MAIN_SEPARATOR;
    w.put(
        "P.yaml",
        &preset(&format!("folders:\n- '{f1}{sep}'\n- '{f3}'\n")),
    );
    let dotted = format!("{f2}{sep}..{sep}f2");
    let given = vec![f1.clone(), format!("{f2}{sep}"), dotted.clone()];
    let anchor = format!("{f1}{sep}.");
    let added = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &AddEntries::Folders(given),
            Some(&anchor),
            None,
        )
        .unwrap();
    assert_eq!(added.applied, [f2.clone()]);
    assert_eq!(
        skips(&added),
        [
            (f1.as_str(), ALREADY_PRESENT),
            (dotted.as_str(), ALREADY_PRESENT)
        ]
    );
    assert_eq!(
        folder_paths(&added.view),
        [f1.as_str(), f2.as_str(), f3.as_str()]
    );
    let text = w.text("P.yaml");
    assert!(
        !text.contains(&format!("{f2}{sep}")),
        "a new folder is stored normalized: {text}"
    );
    assert!(
        text.contains(&format!("{f1}{sep}")),
        "an untouched entry keeps its spelling: {text}"
    );
}

#[test]
fn a_folder_remove_drops_every_spelling_of_the_folder() {
    let w = World::new();
    let (f1, f2) = (w.folder("f1"), w.folder("f2"));
    let sep = std::path::MAIN_SEPARATOR;
    w.put(
        "P.yaml",
        &preset(&format!("folders:\n- '{f1}{sep}'\n- '{f2}'\n- '{f1}'\n")),
    );
    let remove = RemoveEntries::Folders(vec![format!("{f1}{sep}.")]);
    let view = w
        .svc
        .preset_remove(&lp("library/P.yaml"), &remove, None)
        .unwrap();
    assert_eq!(folder_paths(&view), [f2.as_str()]);
    assert!(!w.text("P.yaml").contains(f1.as_str()));
}

#[test]
fn folder_stats_of_an_add_run_outside_the_library_lock() {
    let w = World::settled();
    library(&w, "");
    let f1 = w.folder("f1");
    w.view("library/P.yaml");
    w.svc
        .preset_add(
            &lp("library/P.yaml"),
            &AddEntries::Folders(vec![f1.clone()]),
            None,
            None,
        )
        .unwrap();
    assert!(
        w.ops.stats_of(Path::new(&f1)) >= 2,
        "the add's own stat of the folder, then the answer's"
    );
    assert!(
        !w.ops.under_lock.load(Ordering::SeqCst),
        "a stat ran under the library lock"
    );
}

#[test]
fn the_folder_preview_verdict_is_the_add_verdict_and_it_lists_what_loads() {
    let w = World::new();
    library(&w, "");
    let good = w.folder("good");
    fs::write(Path::new(&good).join("AGENTS.md"), "rules").unwrap();
    let cmd_unsafe = w.folder("a&b");
    let missing = w.base.join("missing").to_string_lossy().into_owned();
    let locked = w.folder("locked");
    lock(&w.ops.fixed).insert(
        PathBuf::from(&locked),
        FolderStatus::Unreadable("denied".to_owned()),
    );
    for given in ["rel/x".to_owned(), missing, cmd_unsafe, locked.clone()] {
        let preview = w.svc.preview_folder(&given, None, None).unwrap();
        let add = refused(w.svc.preset_add(
            &lp("library/P.yaml"),
            &AddEntries::Folders(vec![given.clone()]),
            None,
            None,
        ));
        let refusal = preview.refused.expect("the preview refuses it too");
        let mut entry = json!({ "path": refusal.path, "code": refusal.code });
        if let Some(why) = refusal.why {
            entry["why"] = json!(why);
        }
        assert_eq!(add.1.args["folders"], json!([entry]), "{given}");
    }
    let unreadable = w.svc.preview_folder(&locked, None, None).unwrap();
    let refusal = unreadable.refused.expect("refused");
    assert_eq!(
        (refusal.code, refusal.why.as_deref()),
        (FOLDER_UNREADABLE, Some("denied")),
        "ADR-0387"
    );
    let preview = w.svc.preview_folder(&good, None, None).unwrap();
    assert_eq!(preview.refused, None);
    assert_eq!(preview.path.as_deref(), Some(Path::new(&good)));
    let codex_json = preview
        .loads
        .iter()
        .find(|load| load.backend == "codex" && load.mode == AgentOutputFormat::StreamJson)
        .expect("codex json is previewed");
    assert!(!codex_json.predicted);
    assert!(codex_json
        .set
        .loads
        .iter()
        .any(|load| load.path == Path::new("AGENTS.md")));
    let claude: Vec<&PreviewLoad> = preview
        .loads
        .iter()
        .filter(|load| load.backend == "claude")
        .collect();
    assert!(!claude.is_empty() && claude.iter().all(|load| load.predicted));
    let unknown = refused(w.svc.preview_folder(&good, Some("nobody"), None));
    assert_eq!(
        code(&unknown),
        (RefusalClass::InvalidArgument, HARNESS_TAG_UNKNOWN)
    );
}

// ── check ───────────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn check_judges_and_resolves_the_draft_and_writes_nothing() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let view = w.view("library/P.yaml");
    let draft = PresetDraft {
        instructions: Some(vec![item("library/gone.md")]),
        skills: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    let mismatch = checked
        .problems
        .iter()
        .find_map(|problem| match problem {
            BlockReason::Broken { item, via, reason } if item == "library/rules/a.md" => {
                Some((via.clone(), reason.clone()))
            }
            _ => None,
        })
        .expect("the mismatch is a problem row");
    assert_eq!(mismatch.0, ["library/P.yaml"]);
    assert_eq!(mismatch.1.code, WRONG_KIND);
    assert_eq!(
        mismatch.1.args,
        json!({ "path": "library/rules/a.md", "list": "skills" })
    );
    let missing = checked
        .problems
        .iter()
        .find_map(|problem| match problem {
            BlockReason::Missing { item, reason, .. } if item == "library/gone.md" => Some(reason),
            _ => None,
        })
        .expect("the draft's missing item is a problem row");
    assert_eq!(missing.line, None, "a draft item has no file line");
    assert!(checked.save_refuses);
    assert_eq!(w.writes(), 0);
    let after = w.view("library/P.yaml");
    assert_eq!(after.rev, view.rev);
    assert_eq!(paths(&after.instructions), ["library/rules/a.md"]);
}

/// Each candidate's path and blocking code, in answer order.
fn verdicts(answer: &CheckAnswer) -> Vec<(&str, Option<&str>)> {
    answer
        .candidates
        .iter()
        .map(|verdict| {
            let code = verdict.blocked.as_ref().map(|reason| reason.code.as_str());
            (verdict.path.as_str(), code)
        })
        .collect()
}

fn asked(paths: &[&str]) -> CheckCandidates {
    CheckCandidates::Paths(strings(paths))
}

/// The built-in-like registry, logging for each registry question whether a library lock was held then.
struct LockProbe {
    registry: Registry,
    svc: OnceLock<Weak<LibraryService>>,
    held: Mutex<Vec<bool>>,
}

impl LockProbe {
    fn new() -> Self {
        Self {
            registry: Registry::builtin_like(),
            svc: OnceLock::new(),
            held: Mutex::new(Vec::new()),
        }
    }

    /// A read lock lets `try_read` through but not `try_write`, so this sees either lock.
    fn note(&self) {
        let svc = self.svc.get().and_then(Weak::upgrade);
        let held = svc.is_some_and(|svc| svc.gate.lib().try_write().is_err());
        lock(&self.held).push(held);
    }
}

impl Backends for LockProbe {
    fn knows(&self, word: &str) -> bool {
        self.registry.knows(word)
    }

    fn for_word(&self, word: &str, ctx: &CallCtx) -> SettingsAnswer {
        self.note();
        self.registry.for_word(word, ctx)
    }

    fn all(&self, ctx: &CallCtx) -> Vec<(String, SettingsAnswer)> {
        self.note();
        self.registry.all(ctx)
    }
}

fn skill_named(w: &World, folder: &str, name: &str) {
    w.put(
        &format!("{folder}/SKILL.md"),
        &format!("---\nname: {name}\ndescription: d\n---\n"),
    );
}

// ADR-0524 d5: cycles follow the saved files — a candidate that reaches the edited preset two levels down closes one,
//   as the preset itself does; one that does not is free.
#[test]
fn a_candidate_reaching_the_preset_through_two_saved_levels_closes_a_cycle() {
    let w = World::new();
    library(&w, "");
    w.put("Q.yaml", &preset("presets:\n- library/R.yaml\n"));
    w.put("R.yaml", &preset("presets:\n- library/P.yaml\n"));
    w.put("T.yaml", &preset("instructions:\n- library/rules/a.md\n"));
    let candidates = asked(&["library/Q.yaml", "library/T.yaml", "library/P.yaml"]);
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &sent_lists(), Some(&candidates))
        .unwrap();
    assert_eq!(
        verdicts(&checked),
        [
            ("library/Q.yaml", Some(PRESET_CYCLE)),
            ("library/T.yaml", None),
            ("library/P.yaml", Some(PRESET_CYCLE)),
        ]
    );
    let sections = CheckCandidates::Section(ListName::Presets);
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &sent_lists(), Some(&sections))
        .unwrap();
    let mut blocked = verdicts(&checked);
    blocked.sort_unstable();
    assert_eq!(
        blocked,
        [
            ("library/P.yaml", Some(PRESET_CYCLE)),
            ("library/Q.yaml", Some(PRESET_CYCLE)),
            ("library/R.yaml", Some(PRESET_CYCLE)),
        ],
        "a section answers only the blocked"
    );
}

// ADR-0524 d5: a skill of a listed skill's name at another path conflicts; the listed path itself is one skill.
#[test]
fn a_candidate_skill_of_a_listed_name_conflicts_and_the_listed_path_does_not() {
    let w = World::new();
    library(&w, "");
    skill_named(&w, "other/s", "s");
    skill_named(&w, "skills/t", "t");
    let draft = PresetDraft {
        skills: Some(vec![item("library/skills/s")]),
        ..sent_lists()
    };
    let candidates = asked(&["library/other/s", "library/skills/s", "library/skills/t"]);
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, Some(&candidates))
        .unwrap();
    assert_eq!(
        verdicts(&checked),
        [
            ("library/other/s", Some(crate::resolve::SKILL_NAME_CONFLICT)),
            ("library/skills/s", None),
            ("library/skills/t", None),
        ]
    );
    assert_eq!(
        checked.candidates[0].blocked.as_ref().unwrap().args,
        json!({ "name": "s" })
    );
}

// ADR-0524 d5: a conflict the draft already shows blocks no candidate — not one that joins it at its listed path, nor
//   one of another name.
#[test]
fn a_conflict_of_the_draft_alone_blocks_no_candidate() {
    let w = World::new();
    library(&w, "");
    skill_named(&w, "other/s", "s");
    skill_named(&w, "skills/t", "t");
    let draft = PresetDraft {
        skills: Some(vec![item("library/skills/s"), item("library/other/s")]),
        ..sent_lists()
    };
    let candidates = asked(&["library/other/s", "library/skills/t"]);
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, Some(&candidates))
        .unwrap();
    assert_eq!(checked.conflicts.len(), 1);
    assert_eq!(
        verdicts(&checked),
        [("library/other/s", None), ("library/skills/t", None)]
    );
}

// ADR-0441: the candidates are judged after the read lock is released — no registry question waits under it.
#[test]
fn a_check_asks_the_registry_for_its_candidates_outside_the_library_lock() {
    let probe = Arc::new(LockProbe::new());
    let w = World::with_backends(Arc::clone(&probe) as Arc<dyn Backends>);
    let _ = probe.svc.set(Arc::downgrade(&w.svc));
    library(&w, "");
    skill_named(&w, "other/s", "s");
    w.put("Q.yaml", &preset(""));
    let draft = PresetDraft {
        skills: Some(vec![item("library/skills/s")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(
            &lp("library/P.yaml"),
            &draft,
            Some(&asked(&["library/other/s", "library/Q.yaml"])),
        )
        .unwrap();
    assert_eq!(
        verdicts(&checked),
        [
            ("library/other/s", Some(crate::resolve::SKILL_NAME_CONFLICT)),
            ("library/Q.yaml", None),
        ]
    );
    let held = lock(&probe.held).clone();
    assert!(!held.is_empty(), "the check asked the registry");
    assert!(
        held.iter().all(|held| !held),
        "a registry question under the library lock: {held:?}"
    );
}

// ADR-0524 d5: a preset that brings two skills of one name is blocked though the draft lists neither.
#[test]
fn a_candidate_preset_holding_two_colliding_skills_is_blocked() {
    let w = World::new();
    library(&w, "");
    skill_named(&w, "other/s", "s");
    w.put(
        "Two.yaml",
        &preset("skills:\n- library/skills/s\n- library/other/s\n"),
    );
    let checked = w
        .svc
        .preset_check(
            &lp("library/P.yaml"),
            &sent_lists(),
            Some(&asked(&["library/Two.yaml"])),
        )
        .unwrap();
    assert_eq!(
        verdicts(&checked),
        [(
            "library/Two.yaml",
            Some(crate::resolve::SKILL_NAME_CONFLICT)
        )]
    );
}

// ADR-0524 d5: claude-tagged A and codex-tagged B of one name never load together, so the draft has no conflict; a
//   preset listing A common widens it to codex, which then loads both.
#[test]
fn a_candidate_widening_a_tagged_skill_to_every_backend_conflicts() {
    let w = World::new();
    library(&w, "");
    skill_named(&w, "other/s", "s");
    w.put("Wide.yaml", &preset("skills:\n- library/skills/s\n"));
    let draft = PresetDraft {
        skills: Some(vec![
            tagged("library/skills/s", "claude"),
            tagged("library/other/s", "codex"),
        ]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(
            &lp("library/P.yaml"),
            &draft,
            Some(&asked(&["library/Wide.yaml"])),
        )
        .unwrap();
    assert!(checked.conflicts.is_empty(), "{:?}", checked.conflicts);
    assert_eq!(
        verdicts(&checked),
        [(
            "library/Wide.yaml",
            Some(crate::resolve::SKILL_NAME_CONFLICT)
        )]
    );
}

// ADR-0524 d5: `paths` answers each path's catalog kind — none for a missing one — and asking changes nothing else.
#[test]
fn candidate_paths_answer_each_kind_and_leave_the_rest_of_the_answer_unchanged() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let candidates = asked(&[
        "library/rules/a.md",
        "library/skills/s",
        "library/gone.md",
        "library/S.yaml",
    ]);
    let plain = w
        .svc
        .preset_check(&lp("library/P.yaml"), &sent_lists(), None)
        .unwrap();
    let with = w
        .svc
        .preset_check(&lp("library/P.yaml"), &sent_lists(), Some(&candidates))
        .unwrap();
    let kinds: Vec<(&str, Option<&ItemKind>, bool)> = with
        .candidates
        .iter()
        .map(|verdict| {
            let blocked = verdict.blocked.is_some();
            (verdict.path.as_str(), verdict.kind.as_ref(), blocked)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("library/rules/a.md", Some(&ItemKind::Instruction), false),
            ("library/skills/s", Some(&ItemKind::Skill), false),
            ("library/gone.md", None, false),
            ("library/S.yaml", Some(&ItemKind::Settings), false),
        ]
    );
    assert!(plain.candidates.is_empty());
    assert_eq!(
        CheckAnswer {
            candidates: Vec::new(),
            ..with
        },
        plain
    );
}

// ── fix round 1 ─────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn an_edit_answers_the_committed_state_even_when_the_catalog_moves_after_its_change() {
    let w = World::settled();
    let f = w.folder("f");
    library(
        &w,
        &format!("instructions:\n- library/rules/a.md\nfolders:\n- '{f}'\n"),
    );
    w.view("library/P.yaml");
    // At the first stat after the edit's change — the answer's folder stat, or the root stat of a view read again
    //   from the catalog — the written file is kept aside, removed, and a refresh drops the item.
    let written = Arc::new(Mutex::new(None));
    let (file, svc, kept) = (
        w.lib("P.yaml"),
        Arc::downgrade(&w.svc),
        Arc::clone(&written),
    );
    *lock(&w.ops.on_stat) = Some((
        None,
        Box::new(move || {
            *lock(&kept) = Some(fs::read(&file).unwrap());
            fs::remove_file(&file).unwrap();
            svc.upgrade().unwrap().refresh(None);
        }),
    ));
    let added = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &items(&["library/rules/b.md"]),
            None,
            None,
        )
        .unwrap();
    let written = lock(&written)
        .clone()
        .expect("the hook ran after the change");
    assert_eq!(
        w.catalog_rev("library/P.yaml"),
        None,
        "the catalog moved on"
    );
    assert_eq!(
        paths(&added.view.instructions),
        ["library/rules/a.md", "library/rules/b.md"]
    );
    assert_eq!(added.view.rev, sha256_hex(&written), "the committed bytes");
    assert_eq!(folder_paths(&added.view), [f.as_str()]);
}

// ADR-0523 decision 2: in a list the save supplies, an unmodeled entry stays at its original index and the draft's
//   entries fill the other places; an omitted list stays as it is.
#[test]
fn save_keeps_each_unmodeled_entry_of_a_supplied_list_at_its_index() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- 42\n- library/rules/b.md\nfolders:\n- {a: b}\n",
    );
    let draft = PresetDraft {
        instructions: Some(vec![
            item("library/rules/c.md"),
            item("library/rules/b.md"),
            item("library/rules/a.md"),
        ]),
        ..sent_lists()
    };
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    let text = w.text("P.yaml");
    assert!(
        text.contains("instructions:\n- library/rules/c.md\n- 42\n- library/rules/b.md\n- library/rules/a.md\n"),
        "{text}"
    );
    assert!(
        text.contains("folders:\n- a: b\n"),
        "an omitted list stays as it is: {text}"
    );
}

// ADR-0523 decision 2: an unmodeled entry whose index is past the new end goes to the end, in original order.
#[test]
fn save_moves_unmodeled_entries_past_the_new_end_to_the_end_in_original_order() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- library/rules/b.md\n- 42\n- library/rules/c.md\n- 43\n",
    );
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/c.md")]),
        ..sent_lists()
    };
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert!(
        w.text("P.yaml")
            .contains("instructions:\n- library/rules/c.md\n- 42\n- 43\n"),
        "{}",
        w.text("P.yaml")
    );
}

// ADR-0523 decision 1: a save that omits every list, or sends a list holding only unmodeled entries empty, writes
//   nothing — the entries stay.
#[test]
fn a_save_that_changes_no_modeled_entry_writes_nothing_and_keeps_unmodeled_entries() {
    let w = World::new();
    library(&w, "instructions:\n- 42\n");
    let before = w.bytes("P.yaml");
    let writes = w.writes();
    for draft in [PresetDraft::default(), sent_lists()] {
        w.svc
            .preset_save(&lp("library/P.yaml"), &draft, None, None)
            .unwrap();
    }
    assert_eq!(w.writes(), writes);
    assert_eq!(w.bytes("P.yaml"), before);
}

// ADR-0523 consequences: add, remove and reorder keep an unmodeled entry too — after the nearest original entry before
//   it that is still listed (at the head when none is).
#[test]
fn add_remove_and_reorder_keep_an_unmodeled_entry_on_its_anchor() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- library/rules/a.md\n- 42\n- library/rules/b.md\n",
    );
    let p = lp("library/P.yaml");
    w.svc
        .preset_add(
            &p,
            &items(&["library/rules/c.md"]),
            Some("library/rules/a.md"),
            None,
        )
        .unwrap();
    assert!(
        w.text("P.yaml").contains("instructions:\n- library/rules/a.md\n- 42\n- library/rules/c.md\n- library/rules/b.md\n"),
        "{}",
        w.text("P.yaml")
    );
    let view = w
        .svc
        .preset_remove(
            &p,
            &RemoveEntries::Items(strings(&["library/rules/c.md"])),
            None,
        )
        .unwrap();
    assert!(
        w.text("P.yaml")
            .contains("instructions:\n- library/rules/a.md\n- 42\n- library/rules/b.md\n"),
        "{}",
        w.text("P.yaml")
    );
    let order = strings(&["library/rules/b.md", "library/rules/a.md"]);
    w.svc
        .preset_reorder(&p, ListName::Instructions, &order, &view.rev, None)
        .unwrap();
    assert!(
        w.text("P.yaml")
            .contains("instructions:\n- library/rules/b.md\n- library/rules/a.md\n- 42\n"),
        "{}",
        w.text("P.yaml")
    );
}

// ADR-0523 decision 1: a list the save omits keeps its entries, its unmodeled ones and the other keys of its maps
//   included, while a supplied list changes beside it. Formatting follows the whole-file rewrite (ADR-0358); this fixture
//   is already in the writer's format, so its bytes stay the same.
#[test]
fn an_omitted_list_keeps_its_entries_through_a_save_of_another_list() {
    let w = World::new();
    let skills = "skills:\n- library/skills/s\n- 42\n- path: library/skills/s2\n  note: keep\n";
    library(
        &w,
        &format!("instructions:\n- library/rules/a.md\n{skills}"),
    );
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/b.md")]),
        ..PresetDraft::default()
    };
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert_eq!(
        w.text("P.yaml"),
        preset(&format!("instructions:\n- library/rules/b.md\n{skills}"))
    );
}

#[test]
fn check_keeps_the_line_problems_of_the_folders_a_save_keeps() {
    let w = World::new();
    library(&w, "folders:\n- rel/x\n");
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    let relative = checked
        .problems
        .iter()
        .find_map(|problem| match problem {
            BlockReason::Broken { reason, .. } if reason.code == FOLDER_PATH_RELATIVE => {
                Some(reason)
            }
            _ => None,
        })
        .expect("the kept relative folder keeps its line problem");
    assert_eq!(relative.line, Some(4), "the entry's line in the file");
    assert_eq!(checked.folders.len(), 1);
    assert_eq!(checked.folders[0].path, "rel/x");
    assert!(
        !checked.save_refuses,
        "a kept entry's problem is not a reason to refuse the save"
    );
}

#[test]
fn a_preset_listed_under_another_list_does_not_close_a_cycle() {
    let w = World::new();
    library(&w, "");
    w.put("Q.yaml", &preset("instructions:\n- library/P.yaml\n"));
    let added = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &items(&["library/Q.yaml"]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(added.applied, ["library/Q.yaml"]);
    assert!(added.view.problems.iter().any(|problem| matches!(
        problem,
        BlockReason::Broken { item, reason, .. } if item == "library/P.yaml" && reason.code == WRONG_KIND
    )));
}

#[test]
fn the_builtin_default_waits_for_the_first_scan_when_it_lists_a_library_item() {
    let w = World::with_default("kind: preset\nversion: 1\ninstructions:\n- library/rules/a.md\n");
    w.put("rules/a.md", "a");
    let view = w
        .svc
        .preset_get(&AssetRef::Library(WellKnown::DefaultPreset.path()))
        .unwrap();
    assert_eq!(paths(&view.instructions), ["library/rules/a.md"]);
    assert_eq!(view.instructions[0].state, None, "the first scan found it");
}

#[test]
fn a_folder_add_skips_a_listed_folder_even_when_it_now_fails_its_check() {
    let w = World::new();
    let (f1, cmd_unsafe) = (w.folder("f1"), w.folder("a&b"));
    library(&w, &format!("folders:\n- '{f1}'\n- '{cmd_unsafe}'\n"));
    fs::remove_dir(&f1).unwrap();
    let added = w
        .svc
        .preset_add(
            &lp("library/P.yaml"),
            &AddEntries::Folders(vec![f1.clone(), cmd_unsafe.clone()]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        skips(&added),
        [
            (f1.as_str(), ALREADY_PRESENT),
            (cmd_unsafe.as_str(), ALREADY_PRESENT)
        ]
    );
    assert_eq!(w.writes(), 0);
    let missing = w.base.join("missing").to_string_lossy().into_owned();
    let refused_add = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &AddEntries::Folders(vec![f1, missing.clone()]),
        None,
        None,
    ));
    assert_eq!(
        refused_add.1.args["folders"],
        json!([{ "path": missing, "code": FOLDER_NOT_FOUND, "why": "missing" }])
    );
}

#[test]
fn a_builtin_only_check_that_keeps_the_folders_waits_for_the_first_scan() {
    let w = World::new();
    let f1 = w.folder("f1");
    w.put("P.yaml", &preset(&format!("folders:\n- '{f1}'\n")));
    let draft = PresetDraft {
        instructions: Some(vec![item("built-in/instructions/priming.md")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    let shown: Vec<&str> = checked
        .folders
        .iter()
        .map(|folder| folder.path.as_str())
        .collect();
    assert_eq!(shown, [f1.as_str()]);
    assert_eq!(checked.folders[0].status, Some(FolderStatus::Ok));
}

// ADR-0420: a built-in-only check that gives its folders but keeps the file's hooks judges the hooks it keeps —
//   read after the first scan.
#[test]
fn a_builtin_only_check_that_gives_its_folders_judges_the_hooks_it_keeps() {
    let w = World::new();
    w.put("h/hooks.json", r#"{"hooks": []}"#);
    w.put("P.yaml", &preset("hooks:\n- library/h\n"));
    let draft = PresetDraft {
        instructions: Some(vec![item("built-in/instructions/priming.md")]),
        folders: Some(Vec::new()),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    let broken: Vec<(&str, &str)> = checked
        .problems
        .iter()
        .filter_map(|problem| match problem {
            BlockReason::Broken { item, reason, .. } => Some((item.as_str(), reason.code.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        broken,
        [("library/h", crate::format::hooks::HOOK_SHAPE_INVALID)],
        "{:?}",
        checked.problems
    );
}

// ADR-0420 · ADR-0523: a hook entry the reader could not model (an unknown harness tag) stays through a save that
//   omits the hooks, and a check that omits them shows its line problem; a save that gives hooks keeps it too.
#[test]
fn an_unmodeled_hook_entry_stays_through_a_save_that_omits_or_gives_the_hooks_and_shows_in_its_check(
) {
    let w = World::new();
    library(
        &w,
        "hooks:\n- library/h\n- path: library/h\n  harness: fakebe\n",
    );
    w.put("h/hooks.json", r#"{"hooks": {}}"#);
    let omitted = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let unknown_tags = |draft: &PresetDraft| -> Vec<Value> {
        let checked = w
            .svc
            .preset_check(&lp("library/P.yaml"), draft, None)
            .unwrap();
        checked
            .problems
            .iter()
            .filter_map(|problem| match problem {
                BlockReason::Missing { reason, .. }
                | BlockReason::Broken { reason, .. }
                | BlockReason::Conflict { reason, .. }
                | BlockReason::LibraryUnavailable { reason } => Some(reason),
            })
            .filter(|reason| reason.code == HARNESS_TAG_UNKNOWN)
            .map(|reason| reason.args.clone())
            .collect()
    };
    let unknown_tag = unknown_tags(&omitted);
    assert_eq!(unknown_tag.len(), 1, "{unknown_tag:?}");
    assert_eq!(unknown_tag[0]["list"], "hooks");
    assert_eq!(unknown_tag[0]["index"], 1);

    w.svc
        .preset_save(&lp("library/P.yaml"), &omitted, None, None)
        .unwrap();
    let text = w.text("P.yaml");
    assert!(text.contains("harness: fakebe"), "{text}");
    assert!(text.contains("library/rules/a.md"), "{text}");

    let given = PresetDraft {
        hooks: Some(Vec::new()),
        ..omitted
    };
    // ADR-0523: a check that sends the hooks shows the unmodeled entry's line problem too — the save keeps that entry.
    let unknown_tag = unknown_tags(&given);
    assert_eq!(unknown_tag.len(), 1, "{unknown_tag:?}");
    assert_eq!(unknown_tag[0]["list"], "hooks");
    assert_eq!(unknown_tag[0]["index"], 1);
    w.svc
        .preset_save(&lp("library/P.yaml"), &given, None, None)
        .unwrap();
    let text = w.text("P.yaml");
    assert!(
        text.contains("hooks:\n- path: library/h\n  harness: fakebe\n"),
        "{text}"
    );
    assert!(!text.contains("- library/h\n"), "{text}");
}

#[test]
fn a_link_probe_that_finds_no_folder_lets_the_read_answer_not_found() {
    let w = World::new();
    library(&w, "");
    w.view("library/P.yaml");
    fs::remove_file(w.lib("P.yaml")).unwrap();
    *lock(&w.disk.fail_link) = Some(io::ErrorKind::NotADirectory);
    let gone = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(code(&gone), (RefusalClass::NotFound, NOT_FOUND));
    *lock(&w.disk.fail_link) = Some(io::ErrorKind::PermissionDenied);
    let failed = refused(w.svc.preset_add(
        &lp("library/P.yaml"),
        &items(&["library/rules/a.md"]),
        None,
        None,
    ));
    assert_eq!(
        code(&failed),
        (RefusalClass::Unavailable, LIBRARY_READ_FAILED)
    );
}

#[test]
fn save_without_folders_keeps_the_files_folders() {
    let w = World::new();
    let f1 = w.folder("f1");
    library(&w, &format!("folders:\n- '{f1}'\n"));
    let draft = PresetDraft {
        instructions: Some(vec![item("library/rules/a.md")]),
        ..sent_lists()
    };
    let view = w
        .svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert_eq!(folder_paths(&view), [f1.as_str()]);
    assert!(w.text("P.yaml").contains(f1.as_str()));
}

#[test]
fn an_edit_of_a_file_that_is_not_yaml_answers_wrong_kind() {
    let w = World::new();
    library(&w, "");
    let wrong = refused(w.svc.preset_add(
        &lp("library/rules/a.md"),
        &items(&["library/rules/b.md"]),
        None,
        None,
    ));
    assert_eq!(code(&wrong), (RefusalClass::InvalidArgument, WRONG_KIND));
    assert_eq!(w.writes(), 0);
}

#[test]
fn remove_with_a_spelling_that_is_not_a_reference_refuses_the_whole_call() {
    let w = World::new();
    library(&w, "instructions:\n- library/rules/a.md\n");
    let remove = RemoveEntries::Items(strings(&["library/rules/a.md", "library/a//b"]));
    let invalid = refused(w.svc.preset_remove(&lp("library/P.yaml"), &remove, None));
    assert_eq!(
        code(&invalid),
        (RefusalClass::InvalidArgument, ITEM_PATH_INVALID)
    );
    assert_eq!(w.writes(), 0);
    assert_eq!(
        paths(&w.view("library/P.yaml").instructions),
        ["library/rules/a.md"]
    );
}

#[test]
fn set_backend_with_no_backend_clears_the_tag() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- path: library/rules/a.md\n  harness: codex\n",
    );
    let set = w
        .svc
        .preset_set_backend(
            &lp("library/P.yaml"),
            &strings(&["library/rules/a.md"]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(set.applied, ["library/rules/a.md"]);
    assert_eq!(set.view.instructions[0].backend, None);
    assert!(!w.text("P.yaml").contains("codex"));
}

/// An explicit `setHarness` writes the tag state and drops a leftover `backend` key (ADR-0448): to "every harness" on
/// an entry that has only the old key, and to the tag an entry already has beside it. Each is applied and written,
/// and the line problem clears.
#[test]
fn set_harness_drops_a_leftover_backend_key_even_when_the_tag_does_not_change() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- {path: library/rules/a.md, backend: codex}\n- {path: library/rules/b.md, harness: claude, backend: codex}\n",
    );
    let set = w
        .svc
        .preset_set_backend(
            &lp("library/P.yaml"),
            &strings(&["library/rules/a.md"]),
            None,
            None,
        )
        .unwrap();
    assert_eq!(set.applied, ["library/rules/a.md"]);
    let set = w
        .svc
        .preset_set_backend(
            &lp("library/P.yaml"),
            &strings(&["library/rules/b.md"]),
            Some("claude"),
            None,
        )
        .unwrap();
    assert_eq!(set.applied, ["library/rules/b.md"]);
    assert_eq!(w.writes(), 2);
    let text = w.text("P.yaml");
    assert!(!text.contains("backend"), "{text}");
    assert!(text.contains("- library/rules/a.md\n"), "{text}");
    assert!(text.contains("harness: claude"), "{text}");
}

/// The `instructions` index of each `tag-key-renamed` line problem among `problems`.
fn old_tag_key_rows(problems: &[BlockReason]) -> Vec<u64> {
    problems
        .iter()
        .filter_map(|problem| match problem {
            BlockReason::Broken { reason, .. } if reason.code == TAG_KEY_RENAMED => {
                reason.args["index"].as_u64()
            }
            _ => None,
        })
        .collect()
}

/// A save writes the tag of a kept entry the draft tags, so that entry's leftover `backend` key goes; a kept entry
/// the draft leaves untagged keeps the key and its line problem — dropping it would make the entry common (ADR-0448).
#[test]
fn a_save_drops_the_leftover_backend_key_only_of_a_kept_entry_the_draft_tags() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- {path: library/rules/a.md, backend: codex, note: kept}\n- {path: library/rules/b.md, backend: codex}\n",
    );
    let draft = PresetDraft {
        instructions: Some(vec![
            tagged("library/rules/a.md", "codex"),
            item("library/rules/b.md"),
        ]),
        ..PresetDraft::default()
    };
    let saved = w
        .svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    let text = w.text("P.yaml");
    assert!(
        text.contains("- path: library/rules/b.md\n  backend: codex\n"),
        "{text}"
    );
    assert_eq!(text.matches("backend").count(), 1, "{text}");
    assert!(
        text.contains("harness: codex") && text.contains("note: kept"),
        "{text}"
    );
    assert_eq!(old_tag_key_rows(&saved.problems), [1]);
}

/// The check shows the line problems the save would leave: a leftover `backend` key on a kept entry the draft
/// tags is cleared by the save, so only the untagged entry's stays (ADR-0448).
#[test]
fn check_drops_the_old_tag_key_problem_only_of_a_kept_entry_the_draft_tags() {
    let w = World::new();
    library(
        &w,
        "instructions:\n- {path: library/rules/a.md, backend: codex}\n- {path: library/rules/b.md, backend: codex}\n",
    );
    let draft = PresetDraft {
        instructions: Some(vec![
            tagged("library/rules/a.md", "codex"),
            item("library/rules/b.md"),
        ]),
        ..PresetDraft::default()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    assert_eq!(old_tag_key_rows(&checked.problems), [1]);
    let saved = w
        .svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert_eq!(
        old_tag_key_rows(&saved.problems),
        [1],
        "the save leaves what the check showed"
    );
}

#[test]
fn the_view_of_an_item_that_is_not_a_preset_answers_wrong_kind() {
    let w = World::new();
    library(&w, "");
    let wrong = refused(
        w.svc
            .preset_get(&AssetRef::Library(lp("library/rules/a.md"))),
    );
    assert_eq!(code(&wrong), (RefusalClass::InvalidArgument, WRONG_KIND));
}

#[test]
fn an_edit_queued_behind_a_root_change_with_the_old_generation_is_stale_and_writes_nothing() {
    let w = World::new();
    library(&w, "");
    w.view("library/P.yaml");
    let generation = w.svc.status().root_generation;
    let other = w.base.join("lib2");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("P.yaml"), preset("")).unwrap();
    fs::write(other.join("a.md"), "a").unwrap();
    let (arrived, at_walk) = mpsc::channel();
    let (go, wait_go) = mpsc::channel();
    *lock(&w.disk.hold) = Some((other.clone(), arrived, wait_go));
    let mover = {
        let (svc, other) = (Arc::clone(&w.svc), other.clone());
        thread::spawn(move || svc.relocate_mount("library", &other, false).map(drop))
    };
    at_walk.recv_timeout(Duration::from_secs(10)).unwrap();
    let editor = {
        let svc = Arc::clone(&w.svc);
        thread::spawn(move || {
            svc.preset_add(
                &lp("library/P.yaml"),
                &items(&["library/a.md"]),
                None,
                Some(generation),
            )
            .map(drop)
        })
    };
    w.svc
        .gate
        .wait_for("the edit queued behind the mount change", |line, _| {
            line.iter()
                .any(|(kind, entered)| *kind == "change" && !entered)
        });
    go.send(()).unwrap();
    mover.join().unwrap().unwrap();
    let stale = refused(editor.join().unwrap());
    assert_eq!(
        code(&stale),
        (RefusalClass::Conflict, crate::ROOT_GENERATION_STALE)
    );
    assert_eq!(w.writes(), 0);
    assert_eq!(w.text("P.yaml"), preset(""));
    assert_eq!(
        fs::read_to_string(other.join("P.yaml")).unwrap(),
        preset("")
    );
}

#[test]
fn bytes_read_on_a_refusal_update_who_reaches_what() {
    let w = World::new();
    library(&w, "");
    w.put("Q.yaml", &preset(""));
    w.view("library/P.yaml");
    w.put("P.yaml", &preset("presets:\n- library/Q.yaml\n"));
    let order: Vec<String> = Vec::new();
    let stale = refused(w.svc.preset_reorder(
        &lp("library/P.yaml"),
        ListName::Presets,
        &order,
        "old",
        None,
    ));
    assert_eq!(code(&stale), (RefusalClass::Conflict, REV_MISMATCH));
    let reaching: Vec<String> = w.svc.with_read(|state| {
        state
            .catalog
            .presets_reaching(&key(&lp("library/Q.yaml")))
            .iter()
            .map(|item| item.path.as_str().to_owned())
            .collect()
    });
    assert_eq!(reaching, ["library/P.yaml"]);
}

#[test]
fn check_shows_the_problem_of_a_tag_the_save_keeps_from_the_file() {
    let w = World::new();
    library(&w, "settings:\n- path: library/S.yaml\n  harness: codex\n");
    let draft = PresetDraft {
        settings: Some(vec![item("library/S.yaml")]),
        ..sent_lists()
    };
    let checked = w
        .svc
        .preset_check(&lp("library/P.yaml"), &draft, None)
        .unwrap();
    assert!(checked.problems.iter().any(|problem| matches!(
        problem,
        BlockReason::Broken { reason, .. } if reason.code == HARNESS_TAG_NOT_ALLOWED
    )));
    assert!(!checked.save_refuses);
    w.svc
        .preset_save(&lp("library/P.yaml"), &draft, None, None)
        .unwrap();
    assert!(
        w.text("P.yaml").contains("harness: codex"),
        "the save keeps the entry as written (ADR-0358)"
    );
}

#[test]
fn an_edit_of_a_file_the_catalog_does_not_hold_as_a_preset_answers_wrong_kind() {
    let w = World::new();
    library(&w, "");
    w.put("F.yaml", "{kind: preset, version: 1}\n");
    let remove = RemoveEntries::Items(strings(&["library/rules/a.md"]));
    let wrong = refused(w.svc.preset_remove(&lp("library/F.yaml"), &remove, None));
    assert_eq!(code(&wrong), (RefusalClass::InvalidArgument, WRONG_KIND));
    let gone = refused(w.svc.preset_get(&AssetRef::Library(lp("library/F.yaml"))));
    assert_eq!(code(&gone), (RefusalClass::NotFound, NOT_FOUND));
    assert_eq!(w.writes(), 0);
}
