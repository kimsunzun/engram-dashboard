//! Delete. Who refers to what goes = `referrers.rs`, the trash step = `trashing.rs`, the detach of references =
//! `reference_fix.rs`. The entrance rules, the hold's checks per item and the wait before the ticket = `ops.rs`.
//!
//! - **Delete** (ADR-0409 decisions 5–8): Referenced and no `yes` → one
//!   [`DELETE_UNCONFIRMED`] for the call with the references and the two forms; `yes` keeps them (they read as not
//!   found until restored); `yes` + `detach_refs` must carry the plan's digest; `detach_refs` without `yes` is no `yes`
//!   (ADR-0339 M108 — every delete item is of a detachable shape, so a delete never refuses `detach_refs`). The same
//!   judgement runs again inside the hold before any disk step: a plan that changed answers the conflict again with the
//!   fresh plan, nothing written (ADR-0405 decision 1 · ADR-0409 decision 2).
//! - Then the catalog range leaves and the parent folder is re-classified from disk ([`LibraryService::reclassify`] — a folder
//!   that lost its `SKILL.md` is no skill at once).
//! - After the hold, the `.git/info/exclude` line is checked for
//!   every mount whose `.trash` was made usable (even when its bundle then failed).
//! - **The preview** ([`LibraryService::plan_delete`]) changes nothing and takes no ticket. It has no rule of its own:
//!   the entrance ([`LibraryService::enter`]), the referrers (`referrers.rs`), the recorded mount state and the disk
//!   check ([`LibraryService::check_on_disk`]) are the delete's — a new check of a delete goes into one of them, or the
//!   preview promises what the delete then refuses. What only the trash step meets it cannot foresee.
// ADR-0339
// ADR-0365
// ADR-0400 decision 6
// ADR-0405
// ADR-0409
// ADR-0420 decision 14
// ADR-0581 decision 3

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::profile::{NewAgentPreset, StoreError, StoreStatus};
use engram_dashboard_agent::profile_edit::ProfileEditPort;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use super::referrers::{classify, DeletePlan, Referrers, Target};
use super::trashing::Trashing;
use super::{
    before_hold, catalog_spelling, deletable, nested, not_found_reason, reason, reason_of,
    DeleteAnswer, DeleteItem, DeletePreview, Outcome, PlannedDelete, Skip, TrashAddress, Unfixed,
    DELETE_UNCONFIRMED,
};
use crate::catalog::Catalog;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{virtual_path, Mount, MountName, MountPath, Mounts};
use crate::path::LibPath;
use crate::relink::{RelinkSkip, RelinkStop};
use crate::{
    refuse_unusable_now, stale_root_generation, Hold, LibraryRefusal, LibraryService, MountsNow,
    RefusalClass,
};

/// The paths a delete takes away — its targets' own paths.
fn items_of(targets: &[Target]) -> Vec<LibPath> {
    targets.iter().map(|target| target.path.clone()).collect()
}

/// A target that passed the hold's checks: its mount, its path there and its disk path.
struct Checked {
    target: Target,
    mount: Mount,
    rest: MountPath,
    disk: PathBuf,
}

/// What the entrance of a delete made of its paths ([`LibraryService::enter`]): the answer of each path that goes no
/// further, by where it was given, and the targets that go on (their `marker_folder` not set yet).
struct Entered<T> {
    outcomes: Vec<Option<Outcome<T>>>,
    targets: Vec<Target>,
}

/// What a delete's hold did.
pub(super) struct Deleted {
    items: Vec<(usize, Outcome<TrashAddress>)>,
    pub(super) detached: Vec<String>,
    pub(super) detached_exact: Vec<String>,
    pub(super) written: Vec<String>,
    pub(super) skipped: Vec<RelinkSkip>,
    pub(super) agents: Vec<AgentId>,
    pub(super) stopped: Option<RelinkStop>,
    pub(super) unfixed: Option<Unfixed>,
    pub(super) new_agent_preset: Option<NewAgentPreset>,
    /// The mount folders whose trash a step made or put a bundle in — their exclude line is checked after the hold.
    bundled: Vec<PathBuf>,
}

/// `Conflict` · [`DELETE_UNCONFIRMED`] with `plan`.
fn unconfirmed(plan: &DeletePlan) -> LibraryRefusal {
    LibraryRefusal::new(RefusalClass::Conflict, DELETE_UNCONFIRMED, plan.to_json())
}

impl LibraryService {
    /// Deletes `paths` into each one's own mount's `.trash` (module header). `yes` confirms a delete of referenced items
    /// (references kept); with `detach_refs` and the `plan_digest` of the plan it answered, their references are removed
    /// too. Answers per item, and what the reference fix wrote, skipped and why it stopped.
    ///
    /// Refusals of the whole call, nothing applied: no first scan applied `Unavailable` · `library-unavailable`; items
    /// referenced without `yes`, or `yes` + `detach_refs` without this plan's `plan_digest`, or a plan that changed before
    /// the hold `Conflict` · [`DELETE_UNCONFIRMED`]; with `detach_refs`, agents to change while the agent store is
    /// read-only — the store's refusal — or while the port cell is empty `Internal` · `profile-edit-unavailable`; a
    /// stale `root_generation` `Conflict` · `root-generation-stale`. Everything else answers per item.
    // ADR-0339
    // ADR-0409
    pub fn delete(
        &self,
        paths: &[&str],
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<DeleteAnswer, LibraryRefusal> {
        let Entered {
            mut outcomes,
            mut targets,
        } = self.enter(paths)?;
        self.gate
            .with_read(|state| classify(&state.catalog, &mut targets));
        let mut deleted = None;
        if !targets.is_empty() {
            if yes && detach_refs {
                // Relink's rule: the files of a mount that cannot be read are skipped by its recorded state.
                let names: Vec<MountName> = self.gate.with_read(|state| {
                    state
                        .mounts
                        .iter()
                        .map(|mount| mount.name.clone())
                        .collect()
                });
                self.rewalk_unusable(&names);
            }
            let plan = self.delete_plan(&targets, &items_of(&targets));
            if !plan.0.confirmed(yes, detach_refs, plan_digest) {
                return Err(unconfirmed(&plan.1));
            }
            let detach = yes && detach_refs && plan.0.referenced();
            let port = match detach
                && (!plan.0.agents.is_empty() || plan.0.new_agent_preset.is_some())
            {
                true => {
                    // ADR-0291 · ADR-0379: a read-only agent store refuses before anything is moved.
                    if let StoreStatus::ReadOnly(refusal) = self.values.registry.store_status() {
                        return Err(LibraryRefusal::Store(StoreError::Refused(refusal)));
                    }
                    Some(self.profile_edit()?)
                }
                false => None,
            };
            before_hold();
            let done = self.change_held_at(root_generation, true, |catalog, mounts, hold| {
                let mut touched = Vec::new();
                let answer = self.delete_in(
                    &targets,
                    (yes, detach_refs, plan_digest),
                    detach,
                    port,
                    catalog,
                    mounts,
                    hold,
                    &mut touched,
                );
                (answer, touched)
            })?;
            match done {
                Err(LibraryRefusal::Refused { reason, .. })
                    if reason.code == DELETE_UNCONFIRMED =>
                {
                    // The fresh plan classifies as the hold did.
                    self.gate
                        .with_read(|state| classify(&state.catalog, &mut targets));
                    return Err(unconfirmed(
                        &self.delete_plan(&targets, &items_of(&targets)).1,
                    ));
                }
                done => deleted = Some(done?),
            }
        }
        let mut answer = DeleteAnswer {
            items: Vec::new(),
            detached: Vec::new(),
            detached_exact: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            agents: Vec::new(),
            stopped: None,
            unfixed: None,
            new_agent_preset: None,
        };
        if let Some(deleted) = deleted {
            for folder in deleted.bundled {
                self.exclude_trash(folder);
            }
            for (at, outcome) in deleted.items {
                outcomes[at] = Some(outcome);
            }
            answer.detached = deleted.detached;
            answer.detached_exact = deleted.detached_exact;
            answer.written = deleted.written;
            answer.skipped = deleted.skipped;
            answer.agents = deleted.agents;
            answer.stopped = deleted.stopped;
            answer.unfixed = deleted.unfixed;
            answer.new_agent_preset = deleted.new_agent_preset;
        }
        answer.items = paths
            .iter()
            .zip(outcomes)
            .map(|(path, outcome)| DeleteItem {
                path: (*path).to_owned(),
                outcome: outcome.expect("every item answered"),
            })
            .collect();
        let done = answer
            .items
            .iter()
            .filter(|item| matches!(item.outcome, Outcome::Done(_)))
            .count();
        tracing::info!(
            items = answer.items.len(),
            done,
            written = answer.written.len(),
            stopped = answer.stopped.is_some(),
            "library delete"
        );
        Ok(answer)
    }

    /// What [`LibraryService::delete`] of the same `paths` would do as things stand, with nothing changed: each path's row
    /// as the delete would answer it, who refers to it, and the plan of the whole call, whose digest the delete accepts
    /// for these paths. The plan names the referrers of every path that passed the entrance, of one that is not there
    /// too — as the delete, which asks before it looks at the disk.
    ///
    /// Refusals of the whole call: no first scan applied `Unavailable` · `library-unavailable`; a stale
    /// `root_generation` `Conflict` · `root-generation-stale` — compared, as by the delete, only when a path passed the
    /// entrance. An agent store that is read-only is not told: only a detach needs it.
    // ADR-0581 decision 3
    pub fn plan_delete(
        &self,
        paths: &[&str],
        root_generation: Option<u64>,
    ) -> Result<DeletePreview, LibraryRefusal> {
        let Entered {
            mut outcomes,
            mut targets,
        } = self.enter(paths)?;
        // The judgement runs on the catalog as it stood, outside the lock: it grows with targets times items, and a
        //   write must not wait for it.
        let (catalog, mounts, usable) = self.gate.with_read(|state| {
            // ADR-0377: compared in the lock that reads what is judged.
            let current = self.gate.numbers().root;
            if !targets.is_empty() && root_generation.is_some_and(|given| given != current) {
                return Err(stale_root_generation(root_generation, current));
            }
            let now = state.mounts_now();
            let usable: Vec<Result<(), Reason>> = targets
                .iter()
                .map(|target| refuse_unusable_now(&now, &target.path).map_err(reason_of))
                .collect();
            Ok((Arc::clone(&state.catalog), state.mounts.clone(), usable))
        })?;
        classify(&catalog, &mut targets);
        let attachments = self.values.registry.attachments();
        let setting = self.values.registry.new_agent_preset();
        let referrers = Referrers::of(
            &catalog,
            &attachments,
            &setting,
            &targets,
            &items_of(&targets),
        );
        let profiles = self.values.registry.list();
        let mut plans: Vec<Option<DeletePlan>> = vec![None; paths.len()];
        let own = referrers.per_target(&catalog, &attachments, &setting, &targets);
        for (target, own) in targets.iter().zip(own) {
            plans[target.at] = own.referenced().then(|| own.plan(&profiles, true));
        }
        let spelled: Vec<LibPath> = targets
            .iter()
            .map(|target| catalog_spelling(&catalog, &target.path))
            .collect();
        // Held through the disk checks, it would make a write copy the whole catalog.
        drop(catalog);
        for ((target, usable), spelled) in targets.iter().zip(usable).zip(spelled) {
            let checked = usable.and_then(|()| self.check_on_disk(target, spelled, &mounts));
            outcomes[target.at] = Some(match checked {
                Ok(_) => Outcome::Done(()),
                Err(reason) => Outcome::Failed(reason),
            });
        }
        Ok(DeletePreview {
            items: paths
                .iter()
                .zip(outcomes)
                .zip(plans)
                .map(|((path, outcome), plan)| PlannedDelete {
                    path: (*path).to_owned(),
                    outcome: outcome.expect("every item answered"),
                    plan,
                })
                .collect(),
            plan: referrers.plan(&profiles, !targets.is_empty()),
        })
    }

    /// The entrance of a delete, before any referrer is looked at: the paths no delete may take, the ones inside another
    /// given one, and the ones in a mount that cannot be read are answered; `Err` = no first scan applied.
    fn enter<T: Clone>(&self, paths: &[&str]) -> Result<Entered<T>, LibraryRefusal> {
        let mut outcomes: Vec<Option<Outcome<T>>> = vec![None; paths.len()];
        let mut targets: Vec<Target> = Vec::new();
        for (at, given) in paths.iter().enumerate() {
            match deletable(given) {
                Ok(path) => targets.push(Target {
                    at,
                    path,
                    marker_folder: None,
                }),
                Err(reason) => outcomes[at] = Some(Outcome::Failed(reason)),
            }
        }
        let inside = {
            let given: Vec<(usize, &LibPath)> = targets
                .iter()
                .map(|target| (target.at, &target.path))
                .collect();
            nested(&given)
        };
        for (at, folder) in inside {
            outcomes[at] = Some(Outcome::Skipped(Skip::Inside(folder)));
        }
        targets.retain(|target| outcomes[target.at].is_none());
        if !targets.is_empty() {
            self.first_scan_join()
                .map_err(LibraryRefusal::unavailable)?;
        }
        // ADR-0400 decision 6: nothing is moved in a mount that cannot be read — its disk is not touched under the lock.
        //   Each mount is looked at once, however many paths lie in it: a share that does not answer costs its whole wait
        //   per look, and the preview's caller waits only the ordinary deadline.
        let mut reached: Vec<MountName> = Vec::new();
        self.gate.with_read(|state| {
            for target in &targets {
                if let Some((mount, _)) = state.mounts.locate(&target.path) {
                    if !reached.iter().any(|name| name.key() == mount.name.key()) {
                        reached.push(mount.name.clone());
                    }
                }
            }
        });
        self.rewalk_unusable(&reached);
        self.gate.with_read(|state| {
            let now = state.mounts_now();
            targets.retain(|target| match refuse_unusable_now(&now, &target.path) {
                Ok(()) => true,
                Err(refusal) => {
                    outcomes[target.at] = Some(Outcome::Failed(reason_of(refusal)));
                    false
                }
            });
        });
        Ok(Entered { outcomes, targets })
    }

    /// The body of a delete's hold (module header). `asked` = `(yes, detach_refs, plan_digest)` as the call gave them;
    /// `detach` = the call removes references; `port` = the port checked before the hold when agents were to change.
    #[allow(clippy::too_many_arguments)]
    fn delete_in(
        &self,
        targets: &[Target],
        asked: (bool, bool, Option<&str>),
        detach: bool,
        port: Option<std::sync::Arc<dyn ProfileEditPort>>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) -> Result<Deleted, LibraryRefusal> {
        // ADR-0409 decision 2 · ADR-0405 decision 1: judged again before any disk step; what it names is the confirmed
        //   plan the reference fix keeps to.
        let (yes, detach_refs, plan_digest) = asked;
        // ADR-0339 · ADR-0420 decision 14: the lone-marker kind is read again from the hold's catalog — a restore or scan
        //   since the call's plan may have made the file a skill's or a hook's.
        let mut targets = targets.to_vec();
        classify(catalog, &mut targets);
        let targets = &targets[..];
        let away = items_of(targets);
        let judged = Referrers::of(
            catalog,
            &self.values.registry.attachments(),
            &self.values.registry.new_agent_preset(),
            targets,
            &away,
        );
        if !judged.confirmed(yes, detach_refs, plan_digest) {
            return Err(LibraryRefusal::new(
                RefusalClass::Conflict,
                DELETE_UNCONFIRMED,
                json!({}),
            ));
        }
        let mut items: Vec<(usize, Outcome<TrashAddress>)> = Vec::new();
        let mut checked: Vec<Checked> = Vec::new();
        for target in targets {
            let checked_target = refuse_unusable_now(mounts, &target.path)
                .map_err(reason_of)
                .and_then(|()| {
                    let spelled = catalog_spelling(catalog, &target.path);
                    self.check_on_disk(target, spelled, mounts)
                });
            match checked_target {
                Ok(item) => checked.push(item),
                Err(reason) => items.push((target.at, Outcome::Failed(reason))),
            }
        }
        let mut deleted = Deleted {
            items: Vec::new(),
            detached: Vec::new(),
            detached_exact: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            agents: Vec::new(),
            stopped: None,
            unfixed: None,
            new_agent_preset: None,
            bundled: Vec::new(),
        };
        // ADR-0409 decision 14: the trash lock is taken at the first item and released before the catalog and the
        //   references.
        let mut trashing = Trashing::new(hold);
        let mut gone: Vec<Checked> = Vec::new();
        for item in checked {
            let store = &*self.store;
            match trashing.put(
                store,
                &item.mount,
                &item.rest,
                &item.disk,
                &item.target.path,
            ) {
                Ok((address, _)) => {
                    items.push((item.target.at, Outcome::Done(address)));
                    gone.push(item);
                }
                Err(why) => items.push((item.target.at, Outcome::Failed(why))),
            }
        }
        deleted.bundled = trashing.finish(&*self.store);
        // The catalog follows the disk: the ranges leave, then their folders are judged again from disk.
        let at = hold.seq();
        for item in &gone {
            touched.extend(catalog.remove_range(&item.target.path, at));
        }
        let mut parents: Vec<(Mount, MountPath)> = Vec::new();
        for item in &gone {
            let Some(parent) = item.rest.parent() else {
                continue;
            };
            let seen = parents.iter().any(|(mount, folder)| {
                mount.name.key() == item.mount.name.key()
                    && path_key(Path::new(folder.as_str())) == path_key(Path::new(parent.as_str()))
            });
            if !seen {
                parents.push((item.mount.clone(), parent));
            }
        }
        for (mount, folder) in &parents {
            match self.reclassify(catalog, mount, folder, &|| hold.seq()) {
                Ok(removed) => touched.extend(removed),
                Err(e) => tracing::warn!(
                    folder = virtual_path(&mount.name, Some(folder)).as_str(),
                    "library delete: folder not re-classified; the next scan does it: {e}"
                ),
            }
        }
        deleted.items = items;
        if detach && !gone.is_empty() {
            let gone: Vec<Target> = gone.into_iter().map(|item| item.target).collect();
            self.detach_refs(
                &gone,
                &judged,
                port,
                catalog,
                mounts,
                hold,
                touched,
                &mut deleted,
            );
        }
        Ok(deleted)
    }

    /// The disk checks of one target before any disk step (header of `ops.rs`), its mount already judged from the recorded
    /// state: the link admission (of the given spelling first) and a no-follow stat. Reads only. Its path in the mount is
    /// spelled as the catalog spells it (`spelled`, from [`catalog_spelling`]) when that is the same disk entry
    /// ([`LibraryService::same_entry_spelling`]) — the name its trash row and record root keep, and a restore brings back.
    fn check_on_disk(
        &self,
        target: &Target,
        spelled: LibPath,
        mounts: &Mounts,
    ) -> Result<Checked, Reason> {
        let given_disk = self.admit(mounts, &target.path).map_err(reason_of)?;
        let (spelled, disk) = self.same_entry_spelling(mounts, &target.path, given_disk, spelled);
        let Some((mount, Some(rest))) = mounts.locate(&spelled) else {
            return Err(not_found_reason(target.path.as_str()));
        };
        match self.store.stat(&disk) {
            Ok(_) => Ok(Checked {
                target: target.clone(),
                mount: mount.clone(),
                rest,
                disk,
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                Err(not_found_reason(target.path.as_str()))
            }
            Err(e) => Err(reason(
                LIBRARY_READ_FAILED,
                json!({ "path": target.path.as_str(), "why": e.to_string() }),
            )),
        }
    }
}
