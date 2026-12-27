use std::path::PathBuf;
use std::sync::MutexGuard;

use engram_dashboard_base::sync::{lock, wait_timeout};
use engram_dashboard_platform::fs::same_path;

use crate::folder::LaunchIo;
use crate::mounts::{overlapping, DiskProbe, Mount, MountName, Overlapped, BUILTIN_MOUNT};
use crate::{LibraryRefusal, LibraryService};

/// A mount held as overlapping another place ([`LibraryService::hold_overlapping`]).
pub(super) struct Held {
    mount: Mount,
    with: OverlapWith,
}

/// What a mount's folder overlaps.
#[derive(Clone, Debug)]
pub(super) enum OverlapWith {
    /// The folder of this mount — the built-in's included.
    Mount(MountName),
    /// The shipped originals ([`crate::LibraryValues::shipped_dir`]).
    Shipped,
}

impl OverlapWith {
    /// The mount a refusal names — the built-in for the shipped originals it is copied from.
    pub(super) fn mount(&self) -> MountName {
        match self {
            OverlapWith::Mount(name) => name.clone(),
            OverlapWith::Shipped => MountName::builtin(),
        }
    }

    /// The `why` a held mount reads as unreadable by.
    fn why(&self) -> String {
        match self {
            OverlapWith::Mount(name) => {
                format!("overlaps the library mount {}; relocate or remove it", name.as_str())
            }
            OverlapWith::Shipped => format!(
                "overlaps the shipped originals of the library mount {BUILTIN_MOUNT}; relocate or remove it"
            ),
        }
    }
}

/// How far the load-time overlap judgement of one run is ([`LibraryService::judge_at_load`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Judgement {
    NotStarted,
    Running,
    Done,
}

/// The run of the load-time judgement by one caller: [`JudgementRun::finish`] marks it done; dropped unfinished (a
/// panic), it is marked not started again so the next caller runs it. Either way its waiters are woken.
struct JudgementRun<'s> {
    service: &'s LibraryService,
    done: bool,
}

impl JudgementRun<'_> {
    fn finish(mut self) {
        self.done = true;
    }
}

impl Drop for JudgementRun<'_> {
    fn drop(&mut self) {
        *lock(&self.service.load_judgement) = match self.done {
            true => Judgement::Done,
            false => Judgement::NotStarted,
        };
        self.service.load_judged.notify_all();
    }
}

impl LibraryService {
    /// The load-time overlap check, once per run (ADR-0400 decision 10): the registered mounts judged against each
    /// other ([`crate::mounts::overlapping`], holding no library lock); each one overlapping an earlier one is held — kept
    /// registered, never walked, `unreadable` with a `why` naming the other ([`LibraryService::held_overlap`]) — until
    /// it is relocated or removed. Every stat of a mount ([`LibraryService::stat_held`]) and every mount command
    /// ([`LibraryService::take_mount_change`]) calls it first, so whoever comes first — the boot scan's job, a reader's
    /// scan, a read entrance, a launch, `status`, a mount command — runs it, and the others wait for that one: no mount
    /// is walked or read before it was judged, and no mount command changes the list between the judgement and its
    /// holds. Only the daemon's requests and the boot job reach it, never the boot path itself (ADR-0382 decision 1).
    ///
    /// It costs no caller more than its own budget (ADR-0360): the one that runs it spends at most what is left of
    /// `io`'s required budget (and at most one limit) on it, one that finds it running waits at most that much, and
    /// either is charged the time ([`LaunchIo::charge_required`]), so its own asks get only the rest. `false` = it is
    /// still running when `io`'s budget is spent — the caller must not take any mount as `Ok`. Call it holding no
    /// library lock and no ticket; under the mount-change mutex only once it is done (it then returns at once).
    // ADR-0360
    // ADR-0382 decision 1
    // ADR-0400 decision 10
    pub(super) fn judge_at_load(&self, io: &LaunchIo) -> bool {
        let began = std::time::Instant::now();
        let mut state = lock(&self.load_judgement);
        if *state == Judgement::Done {
            return true;
        }
        #[cfg(test)]
        let mut counted = false;
        let judged = loop {
            let left = io.required_left().saturating_sub(began.elapsed());
            match *state {
                Judgement::Done => break true,
                Judgement::NotStarted => {
                    *state = Judgement::Running;
                    drop(state);
                    let run = JudgementRun {
                        service: self,
                        done: false,
                    };
                    self.hold_overlapping(&self.io.begin_read_within(left));
                    run.finish();
                    state = lock(&self.load_judgement);
                }
                Judgement::Running if left.is_zero() => break false,
                Judgement::Running => {
                    #[cfg(test)]
                    if !std::mem::replace(&mut counted, true) {
                        self.load_judge_blocked
                            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    state = wait_timeout(&self.load_judged, state, left).0;
                }
            }
        };
        drop(state);
        io.charge_required(began.elapsed());
        judged
    }

    /// The body of [`LibraryService::judge_at_load`], its asks on `read`: every mount [`LibraryService::judge_holds`]
    /// finds is held. No mount is walked before it: nothing to record in the gate.
    fn hold_overlapping(&self, read: &LaunchIo) {
        let found = self.judge_holds(read);
        let mut overlapping = lock(&self.overlapping);
        for (mount, with) in found {
            tracing::warn!(
                mount = mount.name.as_str(),
                "library mount held; not walked: {}",
                with.why()
            );
            overlapping.push(Held { mount, with });
        }
    }

    /// The registered mounts that overlap a fixed place or an earlier mount, each with what it overlaps — the load-time
    /// judgement ([`crate::mounts::overlapping`], on `read`; nothing fails closed). Holds no library lock but a brief read.
    // ADR-0400 decision 10
    // ADR-0520 decision 4: the built-in and the shipped originals are fixed places, judged first and never held — a
    //   saved mount overlapping either is the one held, whatever its place in the list.
    fn judge_holds(&self, read: &LaunchIo) -> Vec<(Mount, OverlapWith)> {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        let mut fixed: Vec<(PathBuf, OverlapWith)> = mounts
            .iter()
            .filter(|mount| mount.is_builtin())
            .map(|mount| (mount.folder.clone(), OverlapWith::Mount(mount.name.clone())))
            .collect();
        if let Some(shipped) = &self.values.shipped_dir {
            fixed.push((shipped.clone(), OverlapWith::Shipped));
        }
        let registered: Vec<Mount> = mounts.registered().cloned().collect();
        if registered.is_empty() || fixed.len() + registered.len() < 2 {
            return Vec::new();
        }
        let places: Vec<PathBuf> = fixed.iter().map(|(folder, _)| folder.clone()).collect();
        overlapping(&places, &registered, &DiskProbe { io: &self.io, read })
            .into_iter()
            .filter_map(|(name, other)| {
                let mount = mounts.get(name.as_str())?.clone();
                let with = match other {
                    Overlapped::Fixed(at) => fixed[at].1.clone(),
                    Overlapped::Mount(other) => OverlapWith::Mount(other),
                };
                Some((mount, with))
            })
            .collect()
    }

    /// Why `mount` is held as overlapping another place at load, if it is (the same name at the same folder).
    pub(super) fn held_overlap(&self, mount: &Mount) -> Option<String> {
        lock(&self.overlapping)
            .iter()
            .find(|held| {
                held.mount.name.key() == mount.name.key()
                    && same_path(&held.mount.folder, &mount.folder)
            })
            .map(|held| held.with.why())
    }

    /// Ends the hold of the mount `name` — it was removed or relocated, or judged free again. (An add never needs it: a
    /// hold is set only on a registered mount, before any mount command, and a removal ends it.)
    pub(super) fn release_overlap(&self, name: &MountName) {
        lock(&self.overlapping).retain(|held| held.mount.name.key() != name.key());
    }

    /// Recomputes every hold after a mount change (add, remove, relocate, rename), on `read`, with the load-time
    /// judgement in mount order ([`LibraryService::judge_holds`] — fixed places first): a held mount found overlapping
    /// nothing now is released; one still found keeps its hold, naming what it overlaps now (a renamed blocker by its
    /// new name). A mount not held stays so — every mount command refuses a new overlap. Answers the released mounts,
    /// for the caller to walk once its change is saved ([`LibraryService::walk_released`]). Called under the
    /// mount-change mutex, after the change.
    // ADR-0400 decision 10
    pub(crate) fn recompute_holds(&self, read: &LaunchIo) -> Vec<MountName> {
        if lock(&self.overlapping).is_empty() {
            return Vec::new();
        }
        let found = self.judge_holds(read);
        let mut held = lock(&self.overlapping);
        let mut released = Vec::new();
        for old in std::mem::take(&mut *held) {
            match found
                .iter()
                .find(|(mount, _)| mount.name.key() == old.mount.name.key())
            {
                Some((mount, with)) => held.push(Held {
                    mount: mount.clone(),
                    with: with.clone(),
                }),
                None => {
                    tracing::info!(
                        mount = old.mount.name.as_str(),
                        "library mount no longer overlaps; released"
                    );
                    released.push(old.mount.name);
                }
            }
        }
        released
    }

    /// Walks the mounts `released` from their holds ([`LibraryService::recompute_holds`]) — after the mount command's
    /// save, so a slow folder does not keep the change unsaved: each is stat'ed fresh and walked only when it stats `Ok`
    /// ([`LibraryService::rewalk_unusable`]); one not walked now is walked by its next reader (ADR-0400 decision 17).
    pub(crate) fn walk_released(&self, released: &[MountName]) {
        if !released.is_empty() {
            self.rewalk_unusable(released);
        }
    }

    /// The mount-change mutex of a mount command, taken after the load-time judgement
    /// ([`LibraryService::judge_at_load`] on `io`, the command's read budget). `Unavailable` · [`crate::LIBRARY_UNAVAILABLE`]
    /// when the judgement is still running once that budget is spent — nothing done; a repeat waits again.
    pub(super) fn take_mount_change(
        &self,
        io: &LaunchIo,
    ) -> Result<MutexGuard<'_, ()>, LibraryRefusal> {
        if !self.judge_at_load(io) {
            return Err(LibraryRefusal::unavailable(
                "the load-time overlap check of the library mounts has not finished; repeat the call".to_owned(),
            ));
        }
        Ok(self.lock_mount_change())
    }

    pub(super) fn lock_mount_change(&self) -> MutexGuard<'_, ()> {
        #[cfg(test)]
        if matches!(
            self.mount_change.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        ) {
            self.mount_change_blocked
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        lock(&self.mount_change)
    }
}
