//! The candidates `check` judges beside its draft: taken under the read lock of the draft's resolution, resolved after it is
//! released (`check.rs` `preset_check`).
// ADR-0441
// ADR-0524

use std::collections::{BTreeSet, HashSet};

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::launch::{BlockReason, Reason};
use engram_dashboard_platform::fs::PathKey;

use super::draft::Draft;
use super::list_of;
use crate::backends::Backends;
use crate::catalog::{key, ItemContent, ItemKind};
use crate::format::{ListName, PresetDoc};
use crate::gate::State;
use crate::path::{AssetRef, LibPath, PresetItem};
use crate::resolve::{
    ask, resolve_asked, CatalogLookup, ItemView, Looked, Lookup, MountStates, Resolution, Snapshot,
    Target, PRESET_CYCLE,
};

/// What [`LibraryService::preset_check`] also judges beside the draft — the "+" and ⇐ dimming (ADR-0524 d5).
///
/// [`LibraryService::preset_check`]: crate::LibraryService::preset_check
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckCandidates {
    /// Every catalog item that goes into this list; the answer holds only the blocked ones. Only `Presets` and `Skills`
    /// can be blocked — another list answers none.
    Section(ListName),
    /// Each path as given; the answer holds one verdict per path, in order.
    Paths(Vec<String>),
}

/// One candidate's verdict.
#[derive(Clone, Debug, PartialEq)]
pub struct CandidateVerdict {
    /// As given (a section's item: its catalog path).
    pub path: String,
    /// Its catalog kind; `None` = no item there (missing, unreadable, or not a library path).
    pub kind: Option<ItemKind>,
    /// Why adding it to its kind's list is blocked — [`PRESET_CYCLE`] or `skill-name-conflict`, with that row's
    /// `args`; `None` = not blocked (always for a kind other than preset or skill).
    pub blocked: Option<Reason>,
}

/// What [`plan_candidates`] takes under the read lock: the edited preset with its draft lists, and the lock's catalog,
/// mount states and lookup (the draft over the catalog) that resolve the draft.
pub(super) struct Judged<'a> {
    pub(super) preset: &'a LibPath,
    pub(super) doc: &'a PresetDoc,
    pub(super) state: &'a State,
    pub(super) lookup: &'a dyn Lookup,
    pub(super) states: &'a MountStates,
}

/// A row a candidate can bring that blocks it: a `preset-cycle` row (the preset reached again and its chain) or a
/// conflict (its code and args, and every member).
#[derive(Debug, PartialEq, Eq, Hash)]
enum Blocking {
    Cycle {
        item: String,
        via: Vec<String>,
    },
    Conflict {
        code: String,
        args: String,
        items: BTreeSet<String>,
    },
}

/// The blocking rows of `resolution`, the cycles first, each with its reason.
fn blocking(resolution: &Resolution) -> Vec<(Blocking, &Reason)> {
    let cycles = resolution
        .problems
        .iter()
        .filter_map(|problem| match problem {
            BlockReason::Broken { item, via, reason } if reason.code == PRESET_CYCLE => Some((
                Blocking::Cycle {
                    item: item.clone(),
                    via: via.clone(),
                },
                reason,
            )),
            _ => None,
        });
    let conflicts = resolution
        .problems
        .iter()
        .filter_map(|problem| match problem {
            BlockReason::Conflict { reason, items } => Some((
                Blocking::Conflict {
                    code: reason.code.clone(),
                    args: reason.args.to_string(),
                    items: items.iter().map(|(spelling, _)| spelling.clone()).collect(),
                },
                reason,
            )),
            _ => None,
        });
    cycles.chain(conflicts).collect()
}

impl Judged<'_> {
    /// The draft's preset alone, as `preset.check` resolves it: no backend, no Default slot.
    fn target(&self) -> Target {
        Target {
            backend: None,
            mode: None,
            default_preset: false,
            presets: vec![AssetRef::Library(self.preset.clone())],
            unparsed: Vec::new(),
            mounts: self.states.clone(),
        }
    }

    /// The path `path` as a candidate: its kind as the draft's lookup holds it, judged in its kind's list.
    fn candidate(&self, path: &str) -> Candidate {
        let found = AssetRef::parse(path)
            .ok()
            .and_then(|target| match self.lookup.item(&target) {
                Looked::Present(view) => Some((target, view.kind.clone())),
                Looked::Missing | Looked::Unreadable(_) => None,
            });
        let entry = found
            .as_ref()
            .and_then(|(target, kind)| list_of(kind).map(|list| (list, target.clone())));
        Candidate {
            path: path.to_owned(),
            kind: found.map(|(_, kind)| kind),
            entry,
        }
    }

    /// What a resolution of the draft with `doc` as its lists reads.
    fn snapshot_with(&self, doc: PresetDoc) -> Snapshot {
        let draft = preset_draft(key(self.preset), doc);
        let catalog = CatalogLookup {
            catalog: &self.state.catalog,
            mounts: &self.state.mounts,
        };
        Snapshot::take([&self.target()], &draft.over(&catalog))
    }
}

/// Appends `target` to `doc`'s `list` as a common entry — `false` = `list` holds no preset or skill: nothing is appended
/// and the candidate is never blocked.
fn append_candidate(doc: &mut PresetDoc, list: ListName, target: AssetRef) -> bool {
    let listed = match list {
        ListName::Presets => &mut doc.presets,
        ListName::Skills => &mut doc.skills,
        // ADR-0524 d5: only a preset closes a cycle and only a preset or a skill brings a skill.
        _ => return false,
    };
    listed.push(PresetItem {
        target,
        backend: None,
        line: 0,
        origin: None,
    });
    true
}

/// The edited preset as a draft with `doc` as its lists — no bytes stand behind it, so its `rev` is never answered.
fn preset_draft(at: PathKey, doc: PresetDoc) -> Draft {
    Draft {
        at,
        kind: ItemKind::Preset,
        content: ItemContent::Preset {
            doc,
            rev: String::new(),
        },
    }
}

/// One candidate as the read lock leaves it: what its verdict names, and the entry its resolution appends to the draft
/// (`None` = it is never blocked).
struct Candidate {
    path: String,
    kind: Option<ItemKind>,
    entry: Option<(ListName, AssetRef)>,
}

/// The candidates of one check, taken under the read lock ([`plan_candidates`]) and judged after it is released
/// ([`CandidatePlan::judge`]).
pub(super) struct CandidatePlan {
    target: Target,
    /// What the draft alone reads — its blocking rows block no candidate.
    base: Snapshot,
    /// What every candidate's resolution reads — taken once, through the draft with all of them appended.
    shared: Snapshot,
    /// The draft's own lists and key, each candidate's entry appended at its judgment.
    doc: PresetDoc,
    at: PathKey,
    candidates: Vec<Candidate>,
    /// A section answers only the blocked candidates; paths answer one verdict each, in order.
    only_blocked: bool,
}

/// One candidate's draft over the snapshot the candidates share: the draft's key answers the candidate's lists (with the
/// file the snapshot took for it), every other item the snapshot. The draft with all candidates appended reaches every item
/// the draft with one of them reaches, so this answers what that draft's own snapshot would.
struct CandidateLookup<'a> {
    draft: &'a Draft,
    shared: &'a Snapshot,
}

impl Lookup for CandidateLookup<'_> {
    fn item(&self, r: &AssetRef) -> Looked<'_> {
        match (r, self.shared.item(r)) {
            (AssetRef::Library(path), Looked::Present(view)) if key(path) == self.draft.at => {
                Looked::Present(ItemView {
                    kind: &self.draft.kind,
                    content: &self.draft.content,
                    file: view.file,
                })
            }
            (_, looked) => looked,
        }
    }
}

/// What the candidates' verdicts read (ADR-0524 d5). Each candidate is judged alone: blocked when the draft's resolution with
/// it appended to its kind's list shows a `preset-cycle` row or a conflict the draft alone does not — after the resolver's own
/// dedup (a path listed again keeps its first place and widens its backends). Cycles follow the saved files (only the
/// edited preset is the draft). Stricter than `preset.add`'s admission (`mismatch` in `edit.rs`), which judges no conflict.
/// Known limits (ADR-0524 d6 — rare; the add goes in and the problem list shows ⛔):
/// - a candidate that only changes which backend a same-name skill loads on, inside a group that already conflicts, is not blocked.
/// - a candidate on a mount gone since the last scan is judged from the catalog until the next scan.
// ADR-0524: a faster judgment must be pinned equal to this one on a fixture catalog by a test.
// ADR-0441: only lookups here — the resolutions, with their registry questions and harness calls, run in `judge`.
pub(super) fn plan_candidates(asked: &CheckCandidates, judged: &Judged<'_>) -> CandidatePlan {
    let mut candidates: Vec<Candidate> = match asked {
        CheckCandidates::Section(list) => judged
            .state
            .catalog
            .items()
            .filter(|item| list_of(&item.kind) == Some(*list))
            .map(|item| Candidate {
                path: item.path.as_str().to_owned(),
                kind: Some(item.kind.clone()),
                entry: Some((*list, AssetRef::Library(item.path.clone()))),
            })
            .collect(),
        CheckCandidates::Paths(paths) => paths.iter().map(|path| judged.candidate(path)).collect(),
    };
    let mut all = judged.doc.clone();
    for candidate in &mut candidates {
        let appended = candidate
            .entry
            .as_ref()
            .is_some_and(|(list, target)| append_candidate(&mut all, *list, target.clone()));
        if !appended {
            candidate.entry = None;
        }
    }
    let target = judged.target();
    CandidatePlan {
        base: Snapshot::take([&target], judged.lookup),
        shared: judged.snapshot_with(all),
        doc: judged.doc.clone(),
        at: key(judged.preset),
        target,
        candidates,
        only_blocked: matches!(asked, CheckCandidates::Section(_)),
    }
}

impl CandidatePlan {
    /// The verdicts, resolved with no lock held. Every resolution has the one target, so the registry is asked once for
    /// all of them; a candidate is blocked by the first blocking row of its resolution the draft alone does not show.
    // ADR-0441
    pub(super) fn judge(self, backends: &dyn Backends) -> Vec<CandidateVerdict> {
        let ctx = CallCtx::capped();
        let asked = ask(
            self.target.backend.as_deref(),
            self.target.mode,
            backends,
            &ctx,
        );
        let resolve =
            |lookup: &dyn Lookup| resolve_asked(&self.target, &asked, lookup, backends, &ctx);
        let base = resolve(&self.base);
        let known: HashSet<Blocking> = blocking(&base).into_iter().map(|(row, _)| row).collect();
        let only_blocked = self.only_blocked;
        self.candidates
            .into_iter()
            .filter_map(|candidate| {
                let blocked = candidate.entry.and_then(|(list, target)| {
                    let mut doc = self.doc.clone();
                    append_candidate(&mut doc, list, target);
                    let draft = preset_draft(self.at.clone(), doc);
                    let resolution = resolve(&CandidateLookup {
                        draft: &draft,
                        shared: &self.shared,
                    });
                    blocking(&resolution)
                        .into_iter()
                        .find(|(row, _)| !known.contains(row))
                        .map(|(_, reason)| reason.clone())
                });
                (!only_blocked || blocked.is_some()).then(|| CandidateVerdict {
                    path: candidate.path,
                    kind: candidate.kind,
                    blocked,
                })
            })
            .collect()
    }
}
