//! The mount commands and the first start: each publishes its change, then writes `library.json` (ADR-0381). The rename is in
//! `rename.rs`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{normalize_folder, path_key, same_path};
use serde_json::json;

use crate::catalog::{preset_refs, ItemContent};
use crate::config::{ConfigHealth, MountPlace, MountSetting};
use crate::folder::LaunchIo;
use crate::format::read::ITEM_PATH_INVALID;
use crate::gate::{MountChange, Tags};
use crate::load_judgement::OverlapWith;
use crate::mounts::{is_builtin, overlap, DiskProbe, Mount, MountName, MountNameError};
use crate::path::{AssetRef, LibPath};
use crate::{
    defaults, LibraryRefusal, LibraryService, MountState, RefusalClass, LIBRARY_CONFIG_READ_ONLY,
    LIBRARY_CONFIG_WRITE_FAILED, LIBRARY_ROOT_UNUSABLE, MOUNT_NAME_INVALID, MOUNT_NAME_TAKEN,
    MOUNT_NOT_FOUND, MOUNT_OVERLAPS, MOUNT_RESERVED,
};

/// The answer of [`LibraryService::status`].
// ADR-0400 decision 7
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryStatus {
    pub daemon_id: String,
    /// Every mount: the registered ones in list order, then the built-in `built-in`.
    pub mounts: Vec<MountRow>,
    pub config: ConfigHealth,
    /// The default place.
    pub suggested_new: PathBuf,
    /// The value an edit may carry ([`LibraryService::change_at`]); every mount change raises it.
    pub root_generation: u64,
}

/// One mount of [`LibraryStatus`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountRow {
    pub name: String,
    /// The folder it maps to — the built-in's: its editable copy.
    pub folder: PathBuf,
    /// Its folder is the default place — stored as `"default"`.
    pub default: bool,
    /// The built-in mount `built-in`.
    pub builtin: bool,
    /// Its folder's stat now (a mount held as overlapping another: unreadable, naming it).
    pub state: MountState,
    /// The built-in only, when its state is `Ok`: how many shipped files are missing from the copy on disk — the ones
    /// `restore_deleted_defaults` copies back (`defaults::deleted_defaults`); `None` = a user mount, a built-in that
    /// cannot be read, shipped files not known, or a count that did not answer within the status read's budget.
    // ADR-0520 decision 3
    pub deleted_defaults: Option<usize>,
}

/// What a mount command answers besides the status: what points at the mount's name from outside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointing {
    /// References listed in the preset files of the other mounts.
    pub presets: usize,
    /// Agents with an attachment in the mount.
    pub agents: usize,
}

/// The answer of [`LibraryService::add_mount`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountAnswer {
    pub status: LibraryStatus,
    /// What already pointed at the name — it now resolves into the new folder.
    pub pointing: Pointing,
}

/// The answer of [`LibraryService::remove_mount`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoveAnswer {
    pub status: LibraryStatus,
    /// What now points at a mount that is not registered — it reads absent.
    pub now_absent: Pointing,
    pub outcome: Removal,
}

/// What a `removeMount` did.
// ADR-0400 decision 14
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Removal {
    Removed,
    /// The mount was not registered: a repeat of a removal whose save failed — only `library.json` was written.
    SavedOnly,
}

/// The answer of [`LibraryService::first_start`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstStart {
    /// `library.json` was not missing at load, or the step already published this run — nothing done. A `Failed`
    /// step stays due, so a second call in the same run would retry.
    NotDue,
    /// The default place was created, stat'ed and published without a walk as the mount `default_library`, and then
    /// `library.json` written with it at `"default"`; the boot scan walks it ([`LibraryService::start_boot_scan`]).
    // ADR-0382
    Published,
    /// The default mount was published but `library.json` was not written (`why`): live this run, `config: unsaved`;
    /// the next start follows the file that is left (with none left, the first start runs again).
    // ADR-0381
    Unsaved(String),
    /// The default place could not be created, its stat did not answer `Ok`, or a mount was already published
    /// (only a test publishes one before the first start): nothing published or written, the mounts as they were (none
    /// unless already published); the next start tries again.
    Failed(String),
}

impl LibraryService {
    /// The stat a folder must pass before it is published as a mount (the first start, add, relocate): one stat on `io`,
    /// outside the gate. `Err(why)` = it did not answer `Ok`.
    fn stat_new_mount(&self, io: &LaunchIo, folder: &Path) -> Result<(), String> {
        self.stat_words(io, folder)
            .map_err(|why| format!("the folder cannot be used as a library mount: {why}"))
    }

    /// Every mount now — the registered ones in list order, then the built-in `built-in` — with `library.json`'s state
    /// and the root generation. Their folders are stat'ed in one batch on one read budget outside every
    /// lock (a mount held as overlapping answers that); they and the root generation are read in one read lock.
    // ADR-0400 decision 7
    pub fn status(&self) -> LibraryStatus {
        let (mounts, root_generation) = self.gate.with_read(|state| {
            let mounts: Vec<Mount> = state.mounts.iter().cloned().collect();
            (mounts, self.gate.numbers().root)
        });
        let io = self.io.begin_read();
        let statuses = self.stat_mount_list(&io, &mounts);
        // ADR-0520 decision 3: counted on the copy's disk, by the meaning the restore copies by — once the built-in was
        //   walked and last seen usable, outside every lock on the status read's budget.
        let builtin = self.gate.with_read(|state| {
            state
                .mounts
                .iter()
                .find(|mount| mount.is_builtin())
                .filter(|mount| state.seen(&mount.name).usable())
                .map(|mount| mount.folder.clone())
        });
        let shipped = lock(&self.shipped).clone();
        let deleted_defaults = match (builtin, shipped) {
            (Some(folder), Some(shipped)) => {
                let store = Arc::clone(&self.store);
                let count: Box<dyn FnOnce() -> usize + Send> =
                    Box::new(move || defaults::deleted_defaults(&*store, &folder, &shipped));
                self.io.run_all(&io, vec![count]).pop().and_then(Result::ok)
            }
            _ => None,
        };
        let rows: Vec<MountRow> = mounts
            .into_iter()
            .zip(statuses)
            .map(|(mount, status)| {
                let state = MountState::of(&status);
                MountRow {
                    name: mount.name.as_str().to_owned(),
                    default: !mount.is_builtin() && self.is_default_place(&mount.folder),
                    builtin: mount.is_builtin(),
                    deleted_defaults: deleted_defaults
                        .filter(|_| mount.is_builtin() && state == MountState::Ok),
                    folder: mount.folder,
                    state,
                }
            })
            .collect();
        let (_, config) = self.config.view();
        LibraryStatus {
            daemon_id: self.values.daemon_id.clone(),
            mounts: rows,
            config,
            suggested_new: self.values.default_root.clone(),
            root_generation,
        }
    }

    /// Registers the folder `path` as the mount `name` (ADR-0400 decision 9), creating it first when `create`, and
    /// records it; answers the status after the change and what already points at `name`. In order: the name checked,
    /// the path normalized (it must be absolute), the mount-change mutex taken, a read-only `library.json` refused, the
    /// name looked up — the same name already at the same folder is a repeat (ADR-0400 decision 14): nothing changes
    /// but the save —, then on one read budget the overlap judgement against every mount ([`crate::mounts::overlap`]), the
    /// folder created and its stat ([`LibraryService::judge_new_folder`] has the order), then the mount walked and
    /// published under a `Root` ticket ([`crate::gate::Gate::change_mount`]), every hold recomputed
    /// ([`LibraryService::recompute_holds`]), and — only after that — `library.json` written with every mount.
    ///
    /// Refusals: a name the rules refuse `InvalidArgument` · [`MOUNT_NAME_INVALID`]; a relative path `InvalidArgument`
    /// · `item-path-invalid`; a read-only `library.json` `Unavailable` · [`LIBRARY_CONFIG_READ_ONLY`] before anything
    /// is created; a name registered at another folder `Conflict` · [`MOUNT_NAME_TAKEN`]; a folder overlapping a mount
    /// `Conflict` · [`MOUNT_OVERLAPS`] — nothing created; a folder whose overlap cannot be judged (an ask gave no
    /// answer), that cannot be created, does not stat as a folder or whose walk fails `Unavailable` ·
    /// [`LIBRARY_ROOT_UNUSABLE`] — nothing published or written, folders `create` made before the stat or the walk
    /// refused stay; a save refused or failed
    /// after the publish `Unavailable` · [`LIBRARY_CONFIG_WRITE_FAILED`] — the mount stays live, `status` says
    /// `unsaved`, and repeating the call saves again; the load-time overlap judgement still running when the command's
    /// read budget is spent `Unavailable` · [`crate::LIBRARY_UNAVAILABLE`] before anything
    /// ([`LibraryService::take_mount_change`]).
    // ADR-0381
    // ADR-0400 decisions 9, 10, 14 and 15
    pub fn add_mount(
        &self,
        name: &str,
        path: &Path,
        create: bool,
    ) -> Result<MountAnswer, LibraryRefusal> {
        let name = MountName::parse(name).map_err(|why| mount_name_invalid(name, &why))?;
        let folder = absolute_folder(path)?;
        // ADR-0360: the load-time judgement and the folder's own checks share one read budget.
        let read = self.io.begin_read();
        let _serial = self.take_mount_change(&read)?;
        self.refuse_read_only_config()?;
        let live = self
            .gate
            .with_read(|state| state.mounts.get(name.as_str()).cloned());
        match live {
            Some(live) if same_folder(&live.folder, &folder) => {
                self.save_after(&name, &live.folder, "added")?;
            }
            Some(live) => return Err(mount_name_taken(&live.name)),
            None => {
                self.judge_new_folder(&read, &folder, None, create)?;
                let mount = Mount {
                    name: name.clone(),
                    folder: folder.clone(),
                };
                self.gate
                    .change_mount(MountChange::Add(mount), |mount| {
                        self.build_scan(mount, None, &Tags::new())
                    })
                    .map_err(|why| root_unusable(&folder, why))?;
                tracing::info!(
                    mount = name.as_str(),
                    path = %escape_controls(&folder.to_string_lossy()),
                    "library mount added"
                );
                let released = self.recompute_holds(&read);
                let saved = self.save_after(&name, &folder, "added");
                self.walk_released(&released);
                saved?;
            }
        }
        Ok(MountAnswer {
            pointing: self.pointing_at(&name),
            status: self.status(),
        })
    }

    /// Drops the registration of the mount `mount` (ADR-0400 decision 11): its range leaves the catalog and no file is
    /// touched, ever; references to it read absent from then on. Answers the status after the change, what now points
    /// at the name, and whether it was removed now or only saved — a name not registered while `library.json` is
    /// `unsaved` and its last saved list still names it repeats a removal whose save failed (ADR-0400 decision 14). The
    /// mount-change mutex is held across the change and the save that follows it. Every hold is recomputed after the
    /// change ([`LibraryService::recompute_holds`]) and the mounts it released are walked after the save.
    ///
    /// Refusals: the built-in `built-in` `Conflict` · [`MOUNT_RESERVED`]; another name the rules refuse `InvalidArgument`
    /// · [`MOUNT_NAME_INVALID`]; a read-only `library.json` `Unavailable` · [`LIBRARY_CONFIG_READ_ONLY`]; a name not
    /// registered (outside that repeat) `NotFound` · [`MOUNT_NOT_FOUND`]; a save refused or failed after the change
    /// `Unavailable` · [`LIBRARY_CONFIG_WRITE_FAILED`]; the load-time judgement unfinished as for
    /// [`LibraryService::add_mount`].
    // ADR-0381
    // ADR-0400 decisions 11, 14 and 15
    pub fn remove_mount(&self, mount: &str) -> Result<RemoveAnswer, LibraryRefusal> {
        let name = self.named_mount(mount)?;
        let read = self.io.begin_read();
        let _serial = self.take_mount_change(&read)?;
        self.refuse_read_only_config()?;
        let live = self
            .gate
            .with_read(|state| state.mounts.get(name.as_str()).cloned());
        let outcome = match live {
            Some(live) => {
                self.gate
                    .change_mount(MountChange::Remove(live.name.clone()), |_| {
                        unreachable!("a removal walks nothing")
                    })
                    .map_err(|_| mount_not_found(&name))?;
                self.release_overlap(&live.name);
                tracing::info!(
                    mount = live.name.as_str(),
                    path = %escape_controls(&live.folder.to_string_lossy()),
                    "library mount removed"
                );
                let released = self.recompute_holds(&read);
                let saved = self.save_mounts_or_refuse(&format!(
                    "the library mount {} is removed but not saved",
                    live.name.as_str()
                ));
                self.walk_released(&released);
                saved?;
                Removal::Removed
            }
            None if self.config.unsaved_removal(&name) => {
                self.save_mounts_or_refuse(&format!(
                    "the library mount {} is removed but not saved",
                    name.as_str()
                ))?;
                tracing::info!(
                    mount = name.as_str(),
                    "library mount removal saved on a repeat"
                );
                Removal::SavedOnly
            }
            None => return Err(mount_not_found(&name)),
        };
        Ok(RemoveAnswer {
            now_absent: self.pointing_at(&name),
            outcome,
            status: self.status(),
        })
    }

    /// Re-points the mount `mount` at the folder `path` under the same name (ADR-0400 decision 13), creating it first
    /// when `create`; references do not change. The order and the refusals are [`LibraryService::add_mount`]'s, except
    /// that the mount must be registered (`NotFound` · [`MOUNT_NOT_FOUND`]), the built-in `built-in` refuses `Conflict` ·
    /// [`MOUNT_RESERVED`], the overlap is judged against every other mount, and the mount
    /// already at that folder is a repeat (nothing changes but the save) unless it is held as overlapping another one
    /// at load — then it is judged and walked again. The relocated mount is walked and replaces its range; a mount held as
    /// recomputed after ([`LibraryService::recompute_holds`]), the mounts released walked after the save.
    // ADR-0381
    // ADR-0400 decisions 10, 13, 14 and 15
    pub fn relocate_mount(
        &self,
        mount: &str,
        path: &Path,
        create: bool,
    ) -> Result<LibraryStatus, LibraryRefusal> {
        let name = self.named_mount(mount)?;
        let folder = absolute_folder(path)?;
        // ADR-0360: the load-time judgement and the folder's own checks share one read budget.
        let read = self.io.begin_read();
        let _serial = self.take_mount_change(&read)?;
        self.refuse_read_only_config()?;
        let Some(live) = self
            .gate
            .with_read(|state| state.mounts.get(name.as_str()).cloned())
        else {
            return Err(mount_not_found(&name));
        };
        let in_place = same_folder(&live.folder, &folder);
        if in_place && self.held_overlap(&live).is_none() {
            self.save_after(&live.name, &folder, "relocated")?;
            return Ok(self.status());
        }
        self.judge_new_folder(&read, &folder, Some(&live.name), create)?;
        // ADR-0400 decision 10: a held mount judged free at the folder it is registered at is no longer held — ended
        //   before the walk, so a reader's stat during the walk is not told the stale hold and cannot record it over
        //   the walk's state; should the walk fail, the mount stays registered there, judged free.
        if in_place {
            self.release_overlap(&live.name);
        }
        let change = MountChange::Relocate {
            name: live.name.clone(),
            folder: folder.clone(),
        };
        self.gate
            .change_mount(change, |mount| self.build_scan(mount, None, &Tags::new()))
            .map_err(|why| root_unusable(&folder, why))?;
        self.release_overlap(&live.name);
        tracing::info!(
            mount = live.name.as_str(),
            path = %escape_controls(&folder.to_string_lossy()),
            "library mount relocated"
        );
        let released = self.recompute_holds(&read);
        let saved = self.save_after(&live.name, &folder, "relocated");
        self.walk_released(&released);
        saved?;
        Ok(self.status())
    }

    /// The mount name a remove, relocate or rename names: the built-in `built-in` refuses `Conflict` · [`MOUNT_RESERVED`]
    /// (ADR-0520 decision 4), another name the rules refuse `InvalidArgument` · [`MOUNT_NAME_INVALID`].
    pub(super) fn named_mount(&self, text: &str) -> Result<MountName, LibraryRefusal> {
        if is_builtin(text) {
            return Err(LibraryRefusal::new(
                RefusalClass::Conflict,
                MOUNT_RESERVED,
                json!({ "mount": escape_controls(text) }),
            ));
        }
        MountName::parse(text).map_err(|why| mount_name_invalid(text, &why))
    }

    /// `Unavailable` · [`LIBRARY_CONFIG_READ_ONLY`] while `library.json` is read-only for the run — every mount command
    /// refuses so before anything (ADR-0400 decision 15).
    pub(super) fn refuse_read_only_config(&self) -> Result<(), LibraryRefusal> {
        match self.config.read_only() {
            Some(why) => Err(LibraryRefusal::new(
                RefusalClass::Unavailable,
                LIBRARY_CONFIG_READ_ONLY,
                json!({ "why": why }),
            )),
            None => Ok(()),
        }
    }

    /// The checks a folder passes before it is published as a mount, on the command's read budget `read` (the load-time
    /// judgement charged it first; the stat and every ask of the overlap judgement share the rest), and its `create`:
    /// [`LibraryService::overlaps_now`] (every mount but `except` — the mount a relocate moves — and the shipped
    /// originals), then the folder created when
    /// `create`, then its stat. Without `create` the stat comes first (a missing folder answers its stat's words). With
    /// it the judgement comes first, on the folder as it will be (its nearest ancestor with a canonical path), and the
    /// folder is created only once it passed, so a refused judgement leaves nothing on disk. `Conflict` · [`MOUNT_OVERLAPS`]
    /// when it overlaps (the shipped originals named as the built-in, whose originals they are); `Unavailable` · [`LIBRARY_ROOT_UNUSABLE`] when the judgement cannot be made (fail closed —
    /// never taken as free), it cannot be created, or it does not stat as a folder. Holds no library lock.
    // ADR-0400 decision 10
    fn judge_new_folder(
        &self,
        read: &LaunchIo,
        folder: &Path,
        except: Option<&MountName>,
        create: bool,
    ) -> Result<(), LibraryRefusal> {
        if !create {
            self.stat_new_mount(read, folder)
                .map_err(|why| root_unusable(folder, why))?;
        }
        match self.overlaps_now(read, folder, except, create) {
            Ok(None) => {}
            Ok(Some(with)) => return Err(mount_overlaps(folder, &with.mount())),
            Err(why) => return Err(root_unusable(folder, why)),
        }
        if create {
            std::fs::create_dir_all(folder).map_err(|e| root_unusable(folder, e.to_string()))?;
            self.stat_new_mount(read, folder)
                .map_err(|why| root_unusable(folder, why))?;
        }
        Ok(())
    }

    /// What `folder` overlaps, by [`crate::mounts::overlap`] on `read` (`create` = it may not exist yet): the shipped originals
    /// first, then every mount but `except`. `Err(why)` = it could not be judged (fail closed).
    // ADR-0400 decision 10
    // ADR-0515: the shipped originals stay outside the library — judged as a mount's folder is.
    fn overlaps_now(
        &self,
        read: &LaunchIo,
        folder: &Path,
        except: Option<&MountName>,
        create: bool,
    ) -> Result<Option<OverlapWith>, String> {
        let probe = DiskProbe { io: &self.io, read };
        if let Some(shipped) = &self.values.shipped_dir {
            let shipped = [Mount::builtin(shipped.clone())];
            if overlap(folder, create, &shipped, &probe)?.is_some() {
                return Ok(Some(OverlapWith::Shipped));
            }
        }
        let others: Vec<Mount> = self.gate.with_read(|state| {
            state
                .mounts
                .iter()
                .filter(|mount| except.is_none_or(|except| mount.name.key() != except.key()))
                .cloned()
                .collect()
        });
        Ok(overlap(folder, create, &others, &probe)?.map(OverlapWith::Mount))
    }

    /// Saves every mount after a mount change of `name` to `folder` (`did` says which), or refuses `Unavailable` ·
    /// [`LIBRARY_CONFIG_WRITE_FAILED`] — the change stays live and a repeat saves again.
    fn save_after(&self, name: &MountName, folder: &Path, did: &str) -> Result<(), LibraryRefusal> {
        self.save_mounts_or_refuse(&format!(
            "the library mount {} {did} at {} is live but not saved",
            name.as_str(),
            folder.display()
        ))
    }

    /// [`LibraryService::save_mounts`], its failure as `Unavailable` · [`LIBRARY_CONFIG_WRITE_FAILED`] whose `why`
    /// starts with `live` and says the next start follows the file left.
    // ADR-0381
    pub(super) fn save_mounts_or_refuse(&self, live: &str) -> Result<(), LibraryRefusal> {
        self.save_mounts().map_err(|why| {
            LibraryRefusal::new(
                RefusalClass::Unavailable,
                LIBRARY_CONFIG_WRITE_FAILED,
                json!({
                    "why": format!(
                        "{live}; the next start follows library.json as it is; repeat the call to save: {why}"
                    )
                }),
            )
        })
    }

    /// What points at the mount `name` from outside it: the references in the preset files of the other mounts (each
    /// listed entry counts) and the agents with an attachment in it. A removed mount's references now read absent; an
    /// added one's now resolve into its folder (ADR-0400 decisions 9 and 11). The registry is read under the library
    /// read lock.
    pub(super) fn pointing_at(&self, name: &MountName) -> Pointing {
        let inside = |path: &LibPath| {
            let first = path.as_str().split('/').next().unwrap_or_default();
            path_key(Path::new(first)) == name.key()
        };
        self.gate.with_read(|state| {
            let presets = state
                .catalog
                .items()
                .filter(|item| !inside(&item.path))
                .filter_map(|item| match &item.content {
                    ItemContent::Preset { doc, .. } => Some(preset_refs(doc).filter(|r| inside(r)).count()),
                    _ => None,
                })
                .sum();
            let agents = self
                .values
                .registry
                .list()
                .iter()
                .filter(|profile| {
                    profile.presets.iter().any(|attached| {
                        matches!(AssetRef::parse(&attached.path), Ok(AssetRef::Library(path)) if inside(&path))
                    })
                })
                .count();
            Pointing { presets, agents }
        })
    }

    /// The first-start step: when `library.json` was missing at load, creates the default place, stats it as a new
    /// mount is stat'ed, publishes it as the mount `default_library` without a walk and only then writes it with
    /// `"default"`; the boot scan walks it ([`LibraryService::start_boot_scan`]). A failed create or stat writes
    /// nothing and leaves no mount, and the next start tries again; a failed write leaves the default mount live this
    /// run (`unsaved`, logged), and the next start follows the file that is left. A walk that fails later leaves the
    /// file written. A configured mount folder that vanished is never re-created (only a missing `library.json` makes
    /// the step due). The daemon calls it once, before the commands are served.
    // ADR-0312
    // ADR-0366
    // ADR-0375
    // ADR-0381
    // ADR-0382
    // ADR-0400
    pub fn first_start(&self) -> FirstStart {
        // ADR-0382 decision 1: not `take_mount_change` — the load-time judgement must not run before the daemon
        //   answers. The first start publishes beside the built-in alone (no `library.json`, so no saved mount); the
        //   daemon lays out the default place apart from the built-in copy and the shipped originals, and a default
        //   place overlapping either would be held by the load-time judgement like any saved mount.
        let _serial = self.lock_mount_change();
        if !self.config.first_start_due() {
            return FirstStart::NotDue;
        }
        let root = self.values.default_root.clone();
        let failed = |why: String| {
            tracing::warn!(root = %root.display(), "library first start failed; nothing published: {why}");
            FirstStart::Failed(why)
        };
        if let Err(e) = std::fs::create_dir_all(&root) {
            return failed(format!("create failed: {e}"));
        }
        if let Err(why) = self.stat_new_mount(&self.io.begin_read(), &root) {
            return failed(why);
        }
        // ADR-0382: not a walked mount change — the default place may already hold files (a first start run again
        //   after a failed save), and the first scan must walk them.
        let mount = Mount {
            name: MountName::first(),
            folder: root.clone(),
        };
        if let Err(why) = self.gate.publish_mount_unwalked(mount) {
            return failed(why);
        }
        match self.save_mounts() {
            Ok(()) => {
                tracing::info!(
                    root = %root.display(),
                    "library first start: mount `default_library` published at the default place"
                );
                FirstStart::Published
            }
            Err(why) => {
                tracing::warn!(
                    root = %root.display(),
                    "library first start: default mount live but not saved: {why}"
                );
                FirstStart::Unsaved(why)
            }
        }
    }

    /// The default place spelled as a mount's folder is compared with it.
    pub(super) fn default_place(&self) -> PathBuf {
        normalize_folder(&self.values.default_root)
            .unwrap_or_else(|_| self.values.default_root.clone())
    }

    /// Whether `folder` is the default place — the same normalized spelling, compared by path key (a junction or
    /// short-name spelling of it is not): such a mount is saved as `"default"`.
    // ADR-0375
    fn is_default_place(&self, folder: &Path) -> bool {
        let folder = normalize_folder(folder).unwrap_or_else(|_| folder.to_path_buf());
        same_path(&folder, &self.default_place())
    }

    /// Saves the published mounts to `library.json`: a mount at the default place ([`LibraryService::is_default_place`])
    /// as `"default"`, every other one as its folder. Call holding the mount-change mutex, after the publish.
    // ADR-0375
    // ADR-0400
    fn save_mounts(&self) -> Result<(), String> {
        let settings: Vec<MountSetting> = self.gate.with_read(|state| {
            state
                .mounts
                .registered()
                .map(|mount| MountSetting {
                    name: mount.name.clone(),
                    place: match self.is_default_place(&mount.folder) {
                        true => MountPlace::Default,
                        false => MountPlace::Explicit(
                            normalize_folder(&mount.folder)
                                .unwrap_or_else(|_| mount.folder.clone()),
                        ),
                    },
                })
                .collect()
        });
        self.config.save(&settings)
    }
}

fn root_unusable(root: &Path, why: String) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Unavailable,
        LIBRARY_ROOT_UNUSABLE,
        json!({ "path": root.display().to_string(), "why": why }),
    )
}

/// `path` normalized as a mount's folder; a path that is not absolute refuses `InvalidArgument` ·
/// `item-path-invalid` `{path, why}`.
fn absolute_folder(path: &Path) -> Result<PathBuf, LibraryRefusal> {
    normalize_folder(path).map_err(|why| {
        LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            ITEM_PATH_INVALID,
            json!({
                "path": escape_controls(&path.display().to_string()),
                "why": why.to_string(),
            }),
        )
    })
}

/// Whether two mount folders are one: their normalized spellings compared by path key.
pub(super) fn same_folder(a: &Path, b: &Path) -> bool {
    let normalized = |path: &Path| normalize_folder(path).unwrap_or_else(|_| path.to_path_buf());
    same_path(&normalized(a), &normalized(b))
}

/// `InvalidArgument` · [`MOUNT_NAME_INVALID`] `{name, why}`.
pub(super) fn mount_name_invalid(text: &str, why: &MountNameError) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::InvalidArgument,
        MOUNT_NAME_INVALID,
        json!({ "name": escape_controls(text), "why": why.to_string() }),
    )
}

/// `Conflict` · [`MOUNT_NAME_TAKEN`] `{name}`.
pub(super) fn mount_name_taken(name: &MountName) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Conflict,
        MOUNT_NAME_TAKEN,
        json!({ "name": name.as_str() }),
    )
}

/// `NotFound` · [`MOUNT_NOT_FOUND`] `{mount}`.
pub(super) fn mount_not_found(name: &MountName) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::NotFound,
        MOUNT_NOT_FOUND,
        json!({ "mount": name.as_str() }),
    )
}

/// `Conflict` · [`MOUNT_OVERLAPS`] `{path, with: "mount", mount}`.
fn mount_overlaps(folder: &Path, mount: &MountName) -> LibraryRefusal {
    let path = escape_controls(&folder.display().to_string());
    let args = json!({ "path": path, "with": "mount", "mount": mount.as_str() });
    LibraryRefusal::new(RefusalClass::Conflict, MOUNT_OVERLAPS, args)
}
