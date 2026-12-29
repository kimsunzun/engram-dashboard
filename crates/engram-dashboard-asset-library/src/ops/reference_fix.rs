//! The reference fix: the walk over the preset files that a delete and a move share, with its stop rules, then the agents.
//!
//! - **Stop rules** (ADR-0335, relink's): a per-file refusal skips the file; a read or write failure stops before the
//!   agents (the answer carries it); a file in a mount that cannot be read is skipped `library-unavailable`, a mount
//!   never walked this run is one skipped row at its top. The answer names what a stop left ([`Unfixed`]): unlike a relink,
//!   the same call cannot be run again, its item is gone. Nothing is journaled: an interrupted detach leaves kept
//!   references, an interrupted move lines that read as not found until one relink of the old path fixes them (for a
//!   merge's exact folder pair a relink re-points by prefix, so entries left under the old folder follow too — rare).
//! - **Delete**: With `detach_refs`, kept to the confirmed plan (the hold's
//!   judgement): its preset files that still list a path that went drop those lines (a preset inside an item that did
//!   not go, or trashed with the operation, is not rewritten), then the change number is raised, then its agents that
//!   still attach a deleted preset path are written without it (`ProfileEditPort::set_attachments`, one by one under the
//!   write lock; an agent inserted after the judgement keeps its attachment — an `agent.new` judged before the raise and
//!   inserted after it judges again, ADR-0400 decision 18).
//! - **Move and rename**: Then the references, without a plan confirmation (ADR-0409 decision 4): every preset file of every readable
//!   mount that names a moved path is rewritten whole with the old → new mapping, its pairs applied in move order (a
//!   touched list keeps the first place of each path — ADR-0339; a merge's emptied source folder maps only itself, and
//!   only when its marker became the destination's), with `detach_refs` the confirmed plan's files also drop the lines
//!   naming the gone skill or hook (no agent step); then the change number is raised and the agents are re-pointed once
//!   through `ProfileEditPort::rewrite_preset_paths` over the current roster. The answer carries the mapping (each row
//!   marked whole-range or exact, to apply in order), the files written and skipped and the git working trees their
//!   folders lie in (a folder behind a link: none).
//! - **What the answers say was removed** ([`removed_references`]) must drop from an unsaved draft exactly the lines the
//!   walk drops from a file ([`Target::takes`]): the page rewrites the drafts by it.
// ADR-0335
// ADR-0339
// ADR-0358
// ADR-0365
// ADR-0400 decisions 6 and 18
// ADR-0409
// ADR-0414

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::profile::NewAgentPreset;
use engram_dashboard_agent::profile_edit::{
    Attachments, PresetPathRename, ProfileEditError, ProfileEditPort,
};
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{same_path, PathKey};

use super::delete::Deleted;
use super::moves::Relocated;
use super::referrers::{detached_paths, Referrers, Target};
use super::{reason_of, Request, Side, Unfixed};
use crate::agent_edit::port_refused;
use crate::catalog::{key, preset_refs, within, Catalog, ItemContent};
use crate::edit::{as_read, list_mut, ITEM_LISTS};
use crate::mounts::admits_inside;
use crate::path::{AssetRef, LibPath};
use crate::refs::rewrite_sources;
use crate::relink::{RelinkSkip, RelinkStop};
use crate::rename::GitTree;
use crate::resolve::ref_key;
use crate::store::EntryKind;
use crate::{
    mount_unavailable, refuse_unusable_now, Hold, LibraryRefusal, LibraryService, MountsNow,
    RefusalClass, PATH_THROUGH_LINK,
};

/// One old → new pair of a move's disk step — library paths only (a dot or temp name is no item).
#[derive(Clone, Debug)]
pub(super) struct Pair {
    pub(super) old: LibPath,
    pub(super) new: LibPath,
    pub(super) kind: EntryKind,
    /// A merge's emptied source folder whose marker (`SKILL.md` or `hooks.json`) became the destination's: only the folder itself maps — what
    /// was below it moved by its own pairs or did not move.
    pub(super) exact: bool,
}

impl Pair {
    /// `path` as this pair re-points it — `old` itself or, unless `exact`, anything below it, by the path-key prefix
    /// mapper (`LibPath::replace_prefix`); `None` = not this pair's.
    fn map(&self, path: &LibPath) -> Option<LibPath> {
        match self.exact {
            true => (key(path) == key(&self.old)).then(|| self.new.clone()),
            false => path.replace_prefix(&self.old, &self.new),
        }
    }
}

/// What a move's disk step did, for the catalog and the references.
#[derive(Default)]
pub(super) struct Moves {
    /// In move order.
    pub(super) pairs: Vec<Pair>,
    /// The destination entries an overwrite put in the trash — their catalog range goes.
    pub(super) displaced: Vec<LibPath>,
    /// The folders whose direct children changed: both sides of a merge, and the parent a copy or a kept cross-volume
    /// copy landed in.
    pub(super) folders: Vec<LibPath>,
    /// The source folders a merge emptied and removed — what the catalog still holds there goes.
    pub(super) emptied: Vec<LibPath>,
}

impl Moves {
    /// Records `from` → `to` (of `kind`) as a pair when both are library paths.
    pub(super) fn moved(&mut self, from: &Side, to: &Side, kind: EntryKind, exact: bool) {
        let (old, new) = (from.lib(), to.lib());
        if admits_inside(&old) && admits_inside(&new) {
            self.pairs.push(Pair {
                old,
                new,
                kind,
                exact,
            });
        }
    }

    /// Whether `path` is or lies inside an entry this step displaced or moved whole into place — no longer what the
    /// checks before the step saw there.
    pub(super) fn changed(&self, path: &LibPath) -> bool {
        self.displaced
            .iter()
            .chain(
                self.pairs
                    .iter()
                    .filter(|pair| !pair.exact)
                    .map(|pair| &pair.new),
            )
            .any(|at| within(path, Some(at)))
    }
}

/// Whether an agent attaches a path at or below one of `requests`.
pub(super) fn agents_within(attachments: &[(AgentId, Attachments)], requests: &[Request]) -> bool {
    attachments.iter().any(|(_, attached)| {
        attached.presets.iter().any(|preset| {
            matches!(
                AssetRef::parse(&preset.path),
                Ok(AssetRef::Library(path))
                    if requests.iter().any(|request| within(&path, Some(&request.path)))
            )
        })
    })
}

/// `path` as a move's `pairs` re-point it, in move order — each pair maps what the pairs before it made of the path
/// ([`Pair::map`]), as the catalog's re-keys run one after another; `None` = not moved (or moved to the same
/// spelling).
pub(super) fn mapped(pairs: &[Pair], path: &LibPath) -> Option<LibPath> {
    let new = pairs
        .iter()
        .fold(path.clone(), |at, pair| pair.map(&at).unwrap_or(at));
    (new.as_str() != path.as_str()).then_some(new)
}

/// The lists of `doc` without the entries a `drop` target takes away, then with every library entry `pairs` maps
/// re-pointed (its origin and tag kept); in a list that changed only the first place of each target stays
/// (ADR-0339). Folder entries untouched.
fn moved_lists(
    doc: &crate::format::PresetDoc,
    pairs: &[Pair],
    drop: &[Target],
) -> crate::format::PresetLists {
    let mut lists = as_read(doc);
    for list in ITEM_LISTS {
        let entries = list_mut(&mut lists, list);
        let before = entries.len();
        entries.retain(|entry| {
            let AssetRef::Library(path) = &entry.target;
            !drop.iter().any(|target| target.takes(path))
        });
        let mut changed = entries.len() != before;
        for entry in entries.iter_mut() {
            let AssetRef::Library(path) = &entry.target;
            let new = mapped(pairs, path);
            if let Some(new) = new {
                entry.target = AssetRef::Library(new);
                changed = true;
            }
        }
        if changed {
            let mut seen = HashSet::new();
            entries.retain(|entry| seen.insert(ref_key(&entry.target)));
        }
    }
    lists
}

/// One rename line per attached spelling a move re-points (each once, by platform `same_path`) — the port matches
/// whole paths, so a moved folder is expanded per attachment.
fn agent_moves(attachments: &[(AgentId, Attachments)], pairs: &[Pair]) -> Vec<PresetPathRename> {
    let mut renames: Vec<PresetPathRename> = Vec::new();
    for (_, attached) in attachments {
        for preset in &attached.presets {
            let Ok(AssetRef::Library(path)) = AssetRef::parse(&preset.path) else {
                continue;
            };
            let Some(new) = mapped(pairs, &path) else {
                continue;
            };
            if renames
                .iter()
                .any(|rename| same_path(Path::new(&rename.from), Path::new(&preset.path)))
            {
                continue;
            }
            renames.push(PresetPathRename {
                from: preset.path.clone(),
                to: new.as_str().to_owned(),
            });
        }
    }
    renames
}

/// The agents, and whether the setting for new agents, that [`agent_moves`] re-points a path of.
fn moved_agents(attachments: &[(AgentId, Attachments)], pairs: &[Pair]) -> Unfixed {
    let mut agents: Vec<AgentId> = attachments
        .iter()
        .filter(|one| !agent_moves(std::slice::from_ref(*one), pairs).is_empty())
        .map(|(id, _)| *id)
        .collect();
    agents.sort_unstable();
    // The setting is the list under the nil id (`rewrite_sources`).
    let named = agents.len();
    agents.retain(|id| !id.is_nil());
    Unfixed {
        presets: Vec::new(),
        new_agent_preset: agents.len() != named,
        agents,
    }
}

/// The references [`Target::takes`] matches, as an answer names them: the paths that count with all under them, and the
/// ones that count alone — a lone marker's folder, whose other files stay and keep their references.
fn removed_references(targets: &[Target]) -> (Vec<String>, Vec<String>) {
    let with_all_under = targets
        .iter()
        .map(|target| target.path.as_str().to_owned())
        .collect();
    let alone = targets
        .iter()
        .filter_map(|target| target.marker_folder.as_ref())
        .map(|(_, folder)| folder.as_str().to_owned())
        .collect();
    (with_all_under, alone)
}

/// The lists of `doc` without the library entries a target takes away (folder entries untouched).
fn dropped(doc: &crate::format::PresetDoc, targets: &[Target]) -> crate::format::PresetLists {
    let mut lists = as_read(doc);
    for list in ITEM_LISTS {
        list_mut(&mut lists, list).retain(|entry| {
            let AssetRef::Library(path) = &entry.target;
            !targets.iter().any(|target| target.takes(path))
        });
    }
    lists
}

/// "Preset attached to new agents" as the confirmed plan saw it, when the preset it names went.
// ADR-0490 decision 6: a target of the plan whose delete failed keeps it.
fn detaching_setting<'a>(gone: &[Target], judged: &'a Referrers) -> Option<&'a str> {
    judged
        .new_agent_preset
        .as_deref()
        .filter(|observed| match AssetRef::parse(observed) {
            Ok(AssetRef::Library(at)) => gone.iter().any(|target| target.detaches_agent(&at)),
            _ => false,
        })
}

impl LibraryService {
    /// The reference fix of a delete with `detach_refs` (module header) over the targets that went, kept to what the
    /// hold's judgement (`judged`, the confirmed plan) named: of its preset files those that still list a path that went,
    /// of its agents those that still attach a deleted preset path.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn detach_refs(
        &self,
        gone: &[Target],
        judged: &Referrers,
        port: Option<std::sync::Arc<dyn ProfileEditPort>>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
        deleted: &mut Deleted,
    ) {
        (deleted.detached, deleted.detached_exact) = removed_references(gone);
        // ADR-0409 decision 2: a preset inside a target that did not go was no referrer in the confirmed plan — it is not
        //   rewritten now. The ranges that went left the catalog already.
        let still = Referrers::of(catalog, &[], &NewAgentPreset::Unset, gone, &[]).presets;
        let files: Vec<LibPath> = judged
            .presets
            .iter()
            .filter(|path| still.contains(path))
            .cloned()
            .collect();
        let lists = |_: &LibPath, doc: &crate::format::PresetDoc| dropped(doc, gone);
        let walked = self.walk_refs(
            &files,
            lists,
            catalog,
            mounts,
            hold,
            touched,
            &mut deleted.written,
            &mut deleted.skipped,
        );
        if let Err((stop, presets)) = walked {
            deleted.stopped = Some(stop);
            deleted.unfixed = Unfixed {
                presets,
                agents: self
                    .detaching_agents(gone, judged)
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect(),
                new_agent_preset: detaching_setting(gone, judged).is_some(),
            }
            .any();
            return;
        }
        // ADR-0400 decision 18: raised before the agents pass, so an `agent.new` judged before it and inserted after it
        //   judges again. It cannot move earlier: a late merge takes a moved number for "the disk change is done".
        hold.raise();
        let next = self.detaching_agents(gone, judged);
        let resets = detaching_setting(gone, judged);
        if next.is_empty() && resets.is_none() {
            return;
        }
        let ids: Vec<AgentId> = next.iter().map(|(id, _)| *id).collect();
        // The agents from the `at`th on, and the setting: agents come first.
        let left_from = |at: usize| {
            Unfixed {
                presets: Vec::new(),
                agents: ids[at..].to_vec(),
                new_agent_preset: resets.is_some(),
            }
            .any()
        };
        // Taken before the hold whenever the call's plan named agents or the setting (the confirmed plan names the same).
        let port = match port.map_or_else(|| self.profile_edit(), Ok) {
            Ok(port) => port,
            Err(refusal) => {
                deleted.stopped = Some(RelinkStop {
                    path: None,
                    refusal,
                });
                deleted.unfixed = left_from(0);
                return;
            }
        };
        for (at, (id, attachments)) in next.into_iter().enumerate() {
            match port.set_attachments(id, attachments) {
                Ok(()) => deleted.agents.push(id),
                // Removed since the registry read: nothing is left to detach.
                Err(ProfileEditError::NotFound(_)) => {
                    tracing::debug!(agent = %id, "library delete: agent gone before its presets were removed");
                }
                Err(e) => {
                    deleted.stopped = Some(RelinkStop {
                        path: None,
                        refusal: port_refused(e),
                    });
                    deleted.unfixed = left_from(at);
                    break;
                }
            }
        }
        tracing::info!(
            agents = deleted.agents.len(),
            "agent presets removed by a delete"
        );
        // ADR-0490 decision 6: reset only while it still names the deleted preset — the port compares.
        if let (Some(observed), None) = (resets, &deleted.stopped) {
            match port.reset_new_agent_preset(observed) {
                Ok(reset) => {
                    tracing::info!(reset, "new-agent preset detached by a delete");
                    if reset {
                        deleted.new_agent_preset = Some(NewAgentPreset::Unset);
                    }
                }
                Err(e) => {
                    deleted.stopped = Some(RelinkStop {
                        path: None,
                        refusal: port_refused(e),
                    });
                    deleted.unfixed = left_from(ids.len());
                }
            }
        }
    }

    /// The agents a delete takes attachments from, in id order, each with what it keeps.
    // ADR-0409 decision 2: only the agents the confirmed plan named — one inserted since the judgement (an `agent.new`
    //   before the raise) keeps its attachment, which reads as not found. Each is written whole: every writer of an
    //   existing agent's attachments queues under this write lock.
    fn detaching_agents(&self, gone: &[Target], judged: &Referrers) -> Vec<(AgentId, Attachments)> {
        let mut next: Vec<(AgentId, Attachments)> = Vec::new();
        for (id, attached) in self.values.registry.attachments() {
            if !judged.agents.contains(&id) {
                continue;
            }
            let paths = detached_paths(&attached, gone);
            if paths.is_empty() {
                continue;
            }
            let presets = attached
                .presets
                .into_iter()
                .filter(|preset| {
                    !paths
                        .iter()
                        .any(|path| same_path(Path::new(path), Path::new(&preset.path)))
                })
                .collect();
            next.push((
                id,
                Attachments {
                    default_preset: attached.default_preset,
                    presets,
                },
            ));
        }
        next.sort_by_key(|(id, _)| *id);
        next
    }

    /// The reference walk over `files` (module header «Stop rules» — ADR-0335): first one skipped row per mount never
    /// walked this run that cannot be read, then each file rewritten whole with what `lists` makes of its document —
    /// one in a mount that cannot be read (the recorded state — ADR-0400 decision 6) or one refused is skipped, its disk
    /// untouched; a read or write failure stops the walk (`Err`, with the files after it, which are not touched).
    #[allow(clippy::too_many_arguments)]
    fn walk_refs(
        &self,
        files: &[LibPath],
        lists: impl Fn(&LibPath, &crate::format::PresetDoc) -> crate::format::PresetLists,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
        written: &mut Vec<String>,
        skipped: &mut Vec<RelinkSkip>,
    ) -> Result<(), (RelinkStop, Vec<String>)> {
        let mut unknown: Vec<RelinkSkip> = mounts
            .iter()
            .filter_map(|mount| {
                let seen = mounts.seen(&mount.name);
                (!seen.usable() && !seen.walked).then(|| RelinkSkip {
                    path: mount.name.as_str().to_owned(),
                    reason: mount_unavailable(&mount.name, &seen.shown()),
                })
            })
            .collect();
        unknown.sort_by(|a, b| a.path.cmp(&b.path));
        skipped.extend(unknown);
        let seq = || hold.seq();
        for (at, file) in files.iter().enumerate() {
            if let Err(refusal) = refuse_unusable_now(mounts, file) {
                skipped.push(RelinkSkip {
                    path: file.as_str().to_owned(),
                    reason: reason_of(refusal),
                });
                continue;
            }
            let rewritten = self.rewrite_in(
                file,
                None,
                catalog,
                mounts,
                &seq,
                |edit| Ok((lists(file, edit.doc), ())),
                touched,
            );
            match rewritten {
                Ok(done) => {
                    if done.written {
                        written.push(file.as_str().to_owned());
                    }
                }
                Err(LibraryRefusal::Refused { class, reason })
                    if class != RefusalClass::Unavailable =>
                {
                    skipped.push(RelinkSkip {
                        path: file.as_str().to_owned(),
                        reason,
                    });
                }
                Err(refusal) => {
                    tracing::warn!(path = file.as_str(), refusal = ?refusal, "library reference fix stopped");
                    let stop = RelinkStop {
                        path: Some(file.as_str().to_owned()),
                        refusal,
                    };
                    let left = &files[at + 1..];
                    return Err((stop, left.iter().map(|f| f.as_str().to_owned()).collect()));
                }
            }
        }
        Ok(())
    }

    /// The reference fix of a move over its `pairs` (module header — ADR-0409 decision 4, no plan confirmation): every
    /// preset file the catalog lists that names a moved path is rewritten whole with the mapping (ADR-0358; a touched
    /// list keeps the first place of each path — ADR-0339) and, with `detach`, the files of the confirmed plan
    /// (`judged`) that still list what a gone lone marker or a merge leave took away drop those lines too (ADR-0414
    /// decision 1);
    /// then the change number is raised and the agents are re-pointed once over the current roster
    /// (`ProfileEditPort::rewrite_preset_paths`). Relink's stop rules.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn follow_refs(
        &self,
        pairs: &[Pair],
        gone: &[Target],
        detach: bool,
        judged: &Referrers,
        port: Option<std::sync::Arc<dyn ProfileEditPort>>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
        out: &mut Relocated,
    ) {
        let drop: &[Target] = if detach { gone } else { &[] };
        let mut dropping: Vec<LibPath> = Vec::new();
        if !drop.is_empty() {
            (out.detached, out.detached_exact) = removed_references(drop);
            // The confirmed plan's files by the path they have now; the catalog still lists their old references.
            let still = Referrers::of(catalog, &[], &NewAgentPreset::Unset, drop, &[]).presets;
            dropping = judged
                .presets
                .iter()
                .map(|path| mapped(pairs, path).unwrap_or_else(|| path.clone()))
                .filter(|path| still.iter().any(|now| key(now) == key(path)))
                .collect();
        }
        let mut files: Vec<LibPath> = catalog
            .items()
            .filter(|item| match &item.content {
                ItemContent::Preset { doc, .. } => {
                    preset_refs(doc).any(|path| mapped(pairs, path).is_some())
                }
                _ => false,
            })
            .map(|item| item.path.clone())
            .collect();
        for file in &dropping {
            if !files.iter().any(|listed| key(listed) == key(file)) {
                files.push(file.clone());
            }
        }
        files.sort();
        let lists = |file: &LibPath, doc: &crate::format::PresetDoc| {
            let lines: &[Target] = match dropping.iter().any(|path| key(path) == key(file)) {
                true => drop,
                false => &[],
            };
            moved_lists(doc, pairs, lines)
        };
        let walked = self.walk_refs(
            &files,
            lists,
            catalog,
            mounts,
            hold,
            touched,
            &mut out.written,
            &mut out.skipped,
        );
        if let Err((stop, presets)) = walked {
            out.stopped = Some(stop);
            out.unfixed = Unfixed {
                presets,
                ..moved_agents(&rewrite_sources(&self.values.registry), pairs)
            }
            .any();
            return;
        }
        // ADR-0400 decision 18 · ADR-0414 decision 2: raised after the disk step and the preset files, before the
        //   agents pass — an `agent.new` judged before it and inserted after it judges again; one inserted before it
        //   is in the roster the port rewrites.
        hold.raise();
        let sources = rewrite_sources(&self.values.registry);
        let renames = agent_moves(&sources, pairs);
        if renames.is_empty() {
            return;
        }
        // The port rewrites all of them or none.
        let left = || moved_agents(&sources, pairs).any();
        let port = match port.map_or_else(|| self.profile_edit(), Ok) {
            Ok(port) => port,
            Err(refusal) => {
                out.stopped = Some(RelinkStop {
                    path: None,
                    refusal,
                });
                out.unfixed = left();
                return;
            }
        };
        match port.rewrite_preset_paths(&renames) {
            Ok(changed) => {
                tracing::info!(
                    agents = changed.agents.len(),
                    "agent presets re-pointed by a move"
                );
                out.agents = changed.agents;
                out.new_agent_preset = changed.new_agent_preset;
            }
            Err(e) => {
                out.stopped = Some(RelinkStop {
                    path: None,
                    refusal: port_refused(e),
                });
                out.unfixed = left();
            }
        }
    }

    /// The git working tree each of `files` lies in, judged from its folder ([`LibraryService::git_tops`] — one bounded
    /// batch, outside every lock; a row naming a mount from that mount's folder), each `(mount, tree)` once in list
    /// order — a mount may hold several trees. The probe follows links, so a folder inside a mount passes the link
    /// admission first (ADR-0365): behind a link the file has no tree; an admission that gave no answer `Unknown`.
    pub(super) fn working_trees(&self, files: &[&str]) -> Vec<(String, GitTree)> {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        // Per file: its mount and the folder to probe; `None` = the admission gave no answer.
        let mut places: Vec<(String, Option<PathBuf>)> = Vec::new();
        for file in files {
            let Ok(path) = LibPath::parse(file) else {
                continue;
            };
            let Some((mount, rest)) = mounts.locate(&path) else {
                continue;
            };
            let folder = match rest.and_then(|_| path.parent()) {
                // ADR-0365: a mount's top — its folder may be a link.
                None => Some(mount.folder.clone()),
                Some(folder) if folder.parent().is_none() => Some(mount.folder.clone()),
                Some(folder) => match self.admit(&mounts, &folder) {
                    Ok(disk) => Some(disk),
                    Err(LibraryRefusal::Refused { reason, .. })
                        if reason.code == PATH_THROUGH_LINK =>
                    {
                        continue
                    }
                    Err(_) => None,
                },
            };
            places.push((mount.name.as_str().to_owned(), folder));
        }
        if places.is_empty() {
            return Vec::new();
        }
        let folders: Vec<PathBuf> = places
            .iter()
            .filter_map(|(_, folder)| folder.clone())
            .collect();
        let mut trees = self.git_tops(&self.io.begin_read(), &folders).into_iter();
        let mut answer: Vec<(String, GitTree)> = Vec::new();
        for (mount, folder) in places {
            let tree = match folder {
                Some(_) => trees.next().expect("one tree per folder asked"),
                None => GitTree::Unknown,
            };
            let row = (mount, tree);
            if !answer.contains(&row) {
                answer.push(row);
            }
        }
        answer
    }
}
