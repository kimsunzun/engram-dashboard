//! Delete. Who refers to what goes = `referrers.rs`, the trash step = `trashing.rs`, the detach of references =
//! `reference_fix.rs`.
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
// ADR-0339
// ADR-0365
// ADR-0400 decision 6
// ADR-0405
// ADR-0409
// ADR-0420 decision 14

use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::profile::{NewAgentPreset, StoreError, StoreStatus};
use engram_dashboard_agent::profile_edit::ProfileEditPort;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use super::referrers::{classify, DeletePlan, Referrers, Target};
use super::trashing::Trashing;
use super::{
    before_hold, deletable, nested, not_found_reason, reason, reason_of, DeleteAnswer, DeleteItem,
    Outcome, Skip, TrashAddress, DELETE_UNCONFIRMED,
};
use crate::catalog::{key, Catalog};
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{virtual_path, Mount, MountName, MountPath};
use crate::path::LibPath;
use crate::relink::{RelinkSkip, RelinkStop};
use crate::{refuse_unusable_now, Hold, LibraryRefusal, LibraryService, MountsNow, RefusalClass};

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

/// What a delete's hold did.
pub(super) struct Deleted {
    items: Vec<(usize, Outcome<TrashAddress>)>,
    pub(super) detached: Vec<String>,
    pub(super) written: Vec<String>,
    pub(super) skipped: Vec<RelinkSkip>,
    pub(super) agents: Vec<AgentId>,
    pub(super) stopped: Option<RelinkStop>,
    pub(super) new_agent_preset: Option<NewAgentPreset>,
    /// The mount folders whose trash a step made or put a bundle in — their exclude line is checked after the hold.
    bundled: Vec<PathBuf>,
}

/// `path` spelled as the catalog spells it: its deepest leading part the catalog holds as an item or a folder takes the
/// catalog's spelling, the names below it stay as given (as given throughout when the catalog holds no part of it).
pub(super) fn catalog_spelling(catalog: &Catalog, path: &LibPath) -> LibPath {
    let names: Vec<&str> = path.as_str().split('/').collect();
    for n in (2..=names.len()).rev() {
        let part =
            LibPath::parse(&names[..n].join("/")).expect("a leading part of a library path is one");
        let at = key(&part);
        let held = catalog
            .get(&at)
            .map(|item| &item.path)
            .or_else(|| catalog.folders().find(|folder| key(folder) == at));
        if let Some(held) = held {
            let rest = &names[n..];
            let spelled = match rest.is_empty() {
                true => held.as_str().to_owned(),
                false => format!("{}/{}", held.as_str(), rest.join("/")),
            };
            return LibPath::parse(&spelled).expect("a re-spelled library path is one");
        }
    }
    path.clone()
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
        let mut outcomes: Vec<Option<Outcome<TrashAddress>>> = vec![None; paths.len()];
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
        targets.retain(|target| match self.refuse_unusable_mount(&target.path) {
            Ok(()) => true,
            Err(refusal) => {
                outcomes[target.at] = Some(Outcome::Failed(reason_of(refusal)));
                false
            }
        });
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
            written: Vec::new(),
            skipped: Vec::new(),
            agents: Vec::new(),
            stopped: None,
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
            answer.written = deleted.written;
            answer.skipped = deleted.skipped;
            answer.agents = deleted.agents;
            answer.stopped = deleted.stopped;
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
            match self.check_target(target, catalog, mounts) {
                Ok(item) => checked.push(item),
                Err(reason) => items.push((target.at, Outcome::Failed(reason))),
            }
        }
        let mut deleted = Deleted {
            items: Vec::new(),
            detached: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            agents: Vec::new(),
            stopped: None,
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

    /// The path a delete acts on and its disk path: `spelled` (the catalog's spelling of `given`) when it passes the link
    /// admission too and the store's identities say both name one disk entry, else `given` (admitted by the caller as
    /// `given_disk`). Two entries can share one catalog key (a case-sensitive folder on Windows, a volume whose case table
    /// differs on rare characters), and a delete must act on the entry it was given. No identity (an error) keeps `given`.
    /// Identities follow links, so two links to one target spelled apart read as one entry (not handled).
    pub(super) fn same_entry_spelling(
        &self,
        mounts: &MountsNow,
        given: &LibPath,
        given_disk: PathBuf,
        spelled: LibPath,
    ) -> (LibPath, PathBuf) {
        if spelled.as_str() == given.as_str() {
            return (spelled, given_disk);
        }
        // ADR-0365: the link-following identity probe runs only on spellings the no-follow admission passed.
        let Ok(spelled_disk) = self.admit(mounts, &spelled) else {
            return (given.clone(), given_disk);
        };
        let same = matches!(
            (self.store.identity(&given_disk), self.store.identity(&spelled_disk)),
            (Ok(a), Ok(b)) if a == b
        );
        match same {
            true => (spelled, spelled_disk),
            false => (given.clone(), given_disk),
        }
    }

    /// The hold's checks of one target before any disk step (header of `ops.rs`): its mount from the recorded state, the
    /// link admission (of the given spelling first) and a no-follow stat. Its path in the mount is spelled as the catalog
    /// spells it ([`catalog_spelling`]) when that is the same disk entry ([`LibraryService::same_entry_spelling`]) — the
    /// name its trash row and record root keep, and a restore brings back.
    fn check_target(
        &self,
        target: &Target,
        catalog: &Catalog,
        mounts: &MountsNow,
    ) -> Result<Checked, Reason> {
        refuse_unusable_now(mounts, &target.path).map_err(reason_of)?;
        let given_disk = self.admit(mounts, &target.path).map_err(reason_of)?;
        let (spelled, disk) = self.same_entry_spelling(
            mounts,
            &target.path,
            given_disk,
            catalog_spelling(catalog, &target.path),
        );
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
