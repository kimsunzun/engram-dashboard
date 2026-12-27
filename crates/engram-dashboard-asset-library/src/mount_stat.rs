use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_platform::fs::{path_key, same_path, PathKey};
use serde_json::json;

use crate::catalog::Catalog;
use crate::folder::{FolderStatus, LaunchIo, Need, NOT_CHECKED, SPAWN_FAILED};
use crate::item_views::UnavailableMount;
use crate::mounts::{virtual_path, Mount, MountName, Mounts};
use crate::path::{AssetRef, LibPath};
use crate::refs::closure_by;
use crate::resolve::{MountStates, RootState, TagRule};
use crate::{
    LibraryRefusal, LibraryService, MountSeen, MountState, MountsNow, RefusalClass, State,
    LIBRARY_UNAVAILABLE, STAT_UNANSWERED,
};

impl LibraryService {
    /// The folder of each mount of `reached` stat'ed as a required ask on `io` and judged with that mount's first-scan
    /// answer ([`LibraryService::stat_named`]), by [`mount_key`] — what [`read_states`] judges them by.
    // ADR-0387
    pub(crate) fn stat_reached(&self, io: &LaunchIo, reached: &[Mount]) -> ReadStats {
        if reached.is_empty() {
            return ReadStats::new();
        }
        let statuses = self.stat_named(io, reached);
        reached.iter().map(mount_key).zip(statuses).collect()
    }

    /// [`LibraryService::stat_mount_list`] of `mounts`, each status then judged with that mount's first-scan answer.
    /// A mount that stats `Ok` but whose items cannot be read (never walked this run, or not `Ok` when last seen) is
    /// walked again first — the next reader whose range touches it (ADR-0400 decision 17). One still not readable after
    /// that answers its last known state, the rule `list` and `read` use: missing (it vanished during the walk) is
    /// absent; otherwise unreadable, as [`RootState::of`] judges a root whose first scan failed (ADR-0387 per mount). A
    /// mount that does not stat `Ok` is not walked again — its stat is the answer. A mount no longer registered at its
    /// folder keeps its stat. Each mount is judged as itself, so two mounts on one folder keep their own answers.
    pub(crate) fn stat_named(&self, io: &LaunchIo, mounts: &[Mount]) -> Vec<FolderStatus> {
        let statuses = self.stat_mount_list(io, mounts);
        let registered = |state: &State, mount: &Mount| {
            state
                .mounts
                .get(mount.name.as_str())
                .is_some_and(|live| same_path(&live.folder, &mount.folder))
        };
        let stale: Vec<MountName> = self.gate.with_read(|state| {
            mounts
                .iter()
                .zip(&statuses)
                .filter(|(_, status)| **status == FolderStatus::Ok)
                .filter(|(mount, _)| registered(state, mount))
                .filter(|(mount, _)| !state.seen(&mount.name).usable())
                .map(|(mount, _)| mount.name.clone())
                .collect()
        });
        if !stale.is_empty() {
            self.rewalk_unusable(&stale);
        }
        self.gate.with_read(|state| {
            mounts
                .iter()
                .zip(statuses)
                .map(|(mount, status)| {
                    let seen = registered(state, mount).then(|| state.seen(&mount.name));
                    match (status, seen) {
                        // One rule with `list` and `read`: readable only when walked and `Ok` when last seen.
                        (FolderStatus::Ok, Some(seen)) if !seen.usable() => match seen.shown() {
                            // Gone during the walk again: absent, skipped — not a block (ADR-0387).
                            MountState::Missing { .. } => FolderStatus::Missing,
                            MountState::Unreadable { why } => FolderStatus::Unreadable(why),
                            MountState::Ok => FolderStatus::Ok,
                        },
                        (status, _) => status,
                    }
                })
                .collect()
        })
    }

    /// Each folder of `folders` stat'ed as a required ask on `io`, all in one batch (with the share probe of
    /// [`crate::folder::BoundedIo::stat_all`]) — one wait for all, so a mount that does not answer cannot spend the budget of the
    /// others; answered in the order of `folders`. [`STAT_UNANSWERED`] if the bounded IO broke its every-key contract.
    // ADR-0360
    pub(crate) fn stat_mounts(&self, io: &LaunchIo, folders: &[PathBuf]) -> Vec<FolderStatus> {
        let asks: Vec<(PathBuf, Need)> = folders
            .iter()
            .map(|folder| (folder.clone(), Need::Required))
            .collect();
        let statuses = self.io.stat_all(io, &asks);
        folders
            .iter()
            .map(|folder| {
                statuses.get(&path_key(folder)).cloned().unwrap_or_else(|| {
                    tracing::error!(
                        path = %escape_controls(&folder.to_string_lossy()),
                        "the bounded stat gave no answer for the path it was asked"
                    );
                    FolderStatus::Unreadable(STAT_UNANSWERED.to_owned())
                })
            })
            .collect()
    }

    /// [`LibraryService::stat_mounts`] of the folders of `mounts` after the load-time overlap judgement
    /// ([`LibraryService::judge_at_load`]), a mount held as overlapping another answering `Unreadable` with that `why`
    /// where its folder stats `Ok` — the one stat every read entrance, launch and `status` takes of a mount (a scan's
    /// is [`LibraryService::scan_stats`]), so a held mount is never walked or read (ADR-0400 decision 10). A new caller
    /// that stats a mount's folder goes through one of the two — except a rename's in-hold stat of a mount whose file
    /// read as not found (`rename.rs` `mount_gone`), which runs after the judgement on a mount known not held.
    pub(crate) fn stat_mount_list(&self, io: &LaunchIo, mounts: &[Mount]) -> Vec<FolderStatus> {
        self.stat_held(io, mounts, |status| status)
    }

    /// The load-time judgement, then the folders of `mounts` stat'ed on `io`, each status passed through `adjust`, and
    /// then a held mount's `Ok` turned into `Unreadable` with its hold's `why` — after `adjust`, so nothing `adjust`
    /// reads as `Ok` walks a held mount.
    // ADR-0400 decision 10
    fn stat_held(
        &self,
        io: &LaunchIo,
        mounts: &[Mount],
        adjust: impl Fn(FolderStatus) -> FolderStatus,
    ) -> Vec<FolderStatus> {
        if !self.judge_at_load(io) {
            // Its budget is spent waiting for the judgement: no ask, and no mount taken as `Ok`.
            return mounts
                .iter()
                .map(|_| FolderStatus::Unreadable(NOT_CHECKED.to_owned()))
                .collect();
        }
        let folders: Vec<PathBuf> = mounts.iter().map(|mount| mount.folder.clone()).collect();
        self.stat_mounts(io, &folders)
            .into_iter()
            .map(adjust)
            .zip(mounts)
            .map(|(status, mount)| match (status, self.held_overlap(mount)) {
                (FolderStatus::Ok, Some(why)) => FolderStatus::Unreadable(why),
                (status, _) => status,
            })
            .collect()
    }

    /// The root (or any folder — `LaunchKitSource::stat_folder`) stat'ed as a required ask on `io` (with the share probe
    /// of [`crate::folder::BoundedIo::stat_all`]); [`STAT_UNANSWERED`] if the bounded IO broke its every-key contract.
    fn stat_root(&self, io: &LaunchIo, root: &Path) -> FolderStatus {
        // ADR-0293: `stat_all` answers every key it is asked, but a broken answer is a refusal here, never an abort.
        self.io
            .stat_all(io, &[(root.to_path_buf(), Need::Required)])
            .remove(&path_key(root))
            .unwrap_or_else(|| {
                tracing::error!(
                    path = %escape_controls(&root.to_string_lossy()),
                    "the bounded stat gave no answer for the path it was asked"
                );
                FolderStatus::Unreadable(STAT_UNANSWERED.to_owned())
            })
    }

    /// [`LibraryService::stat_root`] as the string answer of a folder stat: `Err(why)` = anything but `Ok` — `missing`,
    /// `not a folder`, or the unreadable reason ([`FolderStatus::why`]).
    pub(crate) fn stat_words(&self, io: &LaunchIo, folder: &Path) -> Result<(), String> {
        match self.stat_root(io, folder) {
            FolderStatus::Ok => Ok(()),
            other => Err(other.why()),
        }
    }

    /// The stat a scan takes before its ticket: the load-time judgement ([`LibraryService::judge_at_load`]) on a read
    /// budget of its own, then the folders of `mounts` in one bounded batch, with the share probe
    /// ([`LibraryService::stat_mounts`]), on a fresh read budget the judgement charged nothing to — so every answer is
    /// the mount's own, a timeout included, and is its state; a held mount answers its hold even when its stat worker
    /// could not be started ([`LibraryService::stat_held`]). When the judgement is still running once its budget is
    /// spent, no mount is stated (`None` for each): the scan records nothing, walks nothing and does not raise the first
    /// scan on them, and its caller goes round to a fresh scan. That never spins: each such answer is a wait of one
    /// whole budget, and the rounds end once the judgement does (a done judgement stays done and states every mount;
    /// its IO is bounded by one budget, its wait for the library read lock is not). Cost: the first scan that
    /// runs or waits for the judgement spends up to one budget on it before its own stat, once per run.
    // ADR-0400 decisions 10 and 17
    // ADR-0402 decisions 4 and 5
    pub(super) fn scan_stats(&self, mounts: &[Mount]) -> Vec<Option<FolderStatus>> {
        if !self.judge_at_load(&self.io.begin_read()) {
            return mounts.iter().map(|_| None).collect();
        }
        self.stat_held(&self.io.begin_read(), mounts, |status| match status {
            // ADR-0382 decision 4: no thread could be started for the stat — no word on the mount; the walk on the
            //   caller's thread decides, as the first reader's scan did before stats were taken.
            FolderStatus::Unreadable(why) if why == SPAWN_FAILED => FolderStatus::Ok,
            status => status,
        })
        .into_iter()
        .map(Some)
        .collect()
    }

    /// Walks each mount of `names` again whose items cannot be read — never walked this run, or not `Ok` when last
    /// seen (ADR-0400 decision 17: the next reader whose range touches it). Each is stat'ed fresh first, before any
    /// ticket; one that does not stat `Ok` takes that state without a ticket (nothing queues behind a slow walk), and
    /// only one that does is walked, by a refresh of its top. A mount still not usable after it stays so; the caller
    /// answers from [`State::seen`].
    pub(crate) fn rewalk_unusable(&self, names: &[MountName]) {
        let stale: Vec<Mount> = self.gate.with_read(|state| {
            names
                .iter()
                .filter_map(|name| state.mounts.get(name.as_str()))
                .filter(|mount| !state.seen(&mount.name).usable())
                .cloned()
                .collect()
        });
        if stale.is_empty() {
            return;
        }
        for mount in self.gate.observe(stale, &|mounts| self.scan_stats(mounts)) {
            let top = virtual_path(&mount.name, None);
            let report = self.refresh(Some(&top));
            if !report.errors.is_empty() {
                tracing::debug!(
                    mount = top.as_str(),
                    "library mount walked again for a reader; still not usable"
                );
            }
        }
    }

    /// The mount `path` lies in when that mount cannot be read after [`LibraryService::rewalk_unusable`]: its name and
    /// last known state. `None` = usable, or `path` is in no registered mount (the caller answers not found).
    pub(super) fn unusable_mount(&self, path: &LibPath) -> Option<(MountName, MountState)> {
        let name = self.gate.with_read(|state| {
            state
                .mounts
                .locate(path)
                .map(|(mount, _)| mount.name.clone())
        })?;
        self.rewalk_unusable(std::slice::from_ref(&name));
        let seen = self.gate.with_read(|state| state.seen(&name));
        (!seen.usable()).then(|| (name, seen.shown()))
    }

    /// Refuses `Unavailable` · [`LIBRARY_UNAVAILABLE`] `{mount, message}` when `path` lies in a mount that cannot be read
    /// after [`LibraryService::unusable_mount`] walked it again — before any ticket, lock or disk IO of the caller's,
    /// so a read or write into a mount that is not there neither answers from a stale catalog nor touches its disk under
    /// the write lock. A path in no registered mount passes (the caller answers not found).
    // ADR-0400 decision 6
    pub(crate) fn refuse_unusable_mount(&self, path: &LibPath) -> Result<(), LibraryRefusal> {
        match self.unusable_mount(path) {
            Some((name, state)) => Err(LibraryRefusal::Refused {
                class: RefusalClass::Unavailable,
                reason: mount_unavailable(&name, &state),
            }),
            None => Ok(()),
        }
    }
}

/// Each registered mount's top with what the scans know of it, by name.
pub(super) fn mount_rows(state: &State) -> impl Iterator<Item = (LibPath, MountSeen)> + '_ {
    let mut tops: Vec<(LibPath, MountSeen)> = state
        .mounts
        .iter()
        .map(|mount| (virtual_path(&mount.name, None), state.seen(&mount.name)))
        .collect();
    tops.sort_by(|a, b| a.0.cmp(&b.0));
    tops.into_iter()
}

/// The registered mounts whose items cannot be read, by name, with the state a reader is told.
// ADR-0400 decision 6
pub(crate) fn unavailable_mounts(state: &State) -> Vec<UnavailableMount> {
    let mut unavailable: Vec<UnavailableMount> = state
        .mounts
        .iter()
        .map(|mount| (mount, state.seen(&mount.name)))
        .filter(|(_, seen)| !seen.usable())
        .map(|(mount, seen)| UnavailableMount {
            mount: mount.name.as_str().to_owned(),
            state: seen.shown(),
        })
        .collect();
    unavailable.sort_by(|a, b| a.mount.cmp(&b.mount));
    unavailable
}

/// The registered mounts a computation over the presets `attached` reaches in `catalog`: the mount of each attached
/// library preset and of every library reference it reaches there by its want's tag rule ([`closure_by`] ·
/// [`TagRule::refs`]), each once, in first-reach order — the mounts a read computation stats (ADR-0400 decision 19).
/// A reference only another backend's tag lists is not followed: the resolution never looks it up.
pub(crate) fn reached_mounts(
    catalog: &Catalog,
    mounts: &Mounts,
    attached: &[(TagRule, &AssetRef)],
) -> Vec<Mount> {
    let mut seen = std::collections::HashSet::new();
    let mut reached = Vec::new();
    for (rule, preset) in attached {
        let AssetRef::Library(path) = preset;
        let refs = closure_by(catalog, path, |doc| rule.refs(doc));
        let paths = std::iter::once(path).chain(refs.iter().map(|r| {
            let AssetRef::Library(path) = r;
            path
        }));
        for path in paths {
            if let Some((mount, _)) = mounts.locate(path) {
                if seen.insert(mount.name.key()) {
                    reached.push(mount.clone());
                }
            }
        }
    }
    reached
}

/// What a read computation keeps a mount's stat by ([`mount_key`]).
pub(crate) type ReadStats = std::collections::HashMap<(PathKey, PathKey), FolderStatus>;

/// The key of `mount`'s stat in [`ReadStats`]: its name key and its folder's path key — two mounts on one folder keep
/// their own answers (one may be held as overlapping the other), and a mount moved after its stat is not judged by it.
// ADR-0400 decision 10
pub(crate) fn mount_key(mount: &Mount) -> (PathKey, PathKey) {
    (mount.name.key(), path_key(&mount.folder))
}

/// The mount states of a read computation over `mounts`: a mount `stats` holds ([`mount_key`]) judged by
/// [`RootState::of`] with the first-scan answer `joined`; every other registered mount by its last known state
/// (`seen`) — usable when walked and `Ok`, else absent when last seen missing and unreadable otherwise, the rule
/// `list` and `read` use (ADR-0400 decision 17).
// ADR-0387
// ADR-0400 decision 19
pub(crate) fn read_states(
    mounts: &Mounts,
    seen: impl Fn(&MountName) -> MountSeen,
    stats: &ReadStats,
    joined: &Result<(), String>,
) -> MountStates {
    let mut states = MountStates::new(mounts, false);
    for mount in mounts.iter() {
        let state = match stats.get(&mount_key(mount)) {
            Some(stat) => RootState::of(joined, Some(stat)),
            None => {
                let seen = seen(&mount.name);
                match (seen.usable(), seen.shown()) {
                    (false, MountState::Missing { why }) => RootState::Absent(why),
                    (false, MountState::Unreadable { why }) => RootState::Unreadable(why),
                    _ => RootState::of(joined, None),
                }
            }
        };
        states.set(&mount.name, state);
    }
    states
}

/// [`LibraryService::refuse_unusable_mount`] inside a change, under its write lock and before its disk IO: `path`'s
/// mount judged by its recorded state only — no IO, no walk again. The entrance passed it before the ticket, but a scan
/// queued ahead of the change may have found the mount gone since. A path in no registered mount passes.
// ADR-0400 decision 6
pub(crate) fn refuse_unusable_now(
    mounts: &MountsNow,
    path: &LibPath,
) -> Result<(), LibraryRefusal> {
    let Some((mount, _)) = mounts.locate(path) else {
        return Ok(());
    };
    let seen = mounts.seen(&mount.name);
    match seen.usable() {
        true => Ok(()),
        false => Err(LibraryRefusal::Refused {
            class: RefusalClass::Unavailable,
            reason: mount_unavailable(&mount.name, &seen.shown()),
        }),
    }
}

/// The reason of a read whose range lies in mount `name` that cannot be read — [`LIBRARY_UNAVAILABLE`] with `{mount,
/// message}`.
// ADR-0400 decision 6
pub(crate) fn mount_unavailable(name: &MountName, state: &MountState) -> Reason {
    Reason {
        code: LIBRARY_UNAVAILABLE.to_owned(),
        args: json!({
            "mount": name.as_str(),
            "message": format!("the library mount {} cannot be read: {}", name.as_str(), state.why()),
        }),
        line: None,
    }
}
