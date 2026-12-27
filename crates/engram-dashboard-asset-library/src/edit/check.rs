//! The draft check `check`: what a `save` of a draft would write, judged and resolved without a write. The draft made into
//! lists = `draft.rs`, the verdicts on candidates = `candidates.rs`, the `save` itself = `changes.rs`.
// ADR-0338
// ADR-0358
// ADR-0400

use std::collections::HashSet;

use engram_dashboard_agent::launch::{BlockReason, Reason};
use engram_dashboard_agent::library_commands::TAG_KEY_RENAMED;
use serde_json::json;

use super::candidates::{plan_candidates, CandidateVerdict, CheckCandidates, Judged};
use super::draft::{Draft, PresetDraft};
use super::{attach_statuses, lists_ref, own_folders, PresetFolder, ITEM_LISTS};
use crate::catalog::{key, ItemContent, ItemKind};
use crate::format::{ListName, PresetDoc};
use crate::path::{AssetRef, FolderRef, LibPath};
use crate::resolve::{CatalogLookup, Problem};
use crate::{LibraryRefusal, LibraryService, Want};

/// The answer of [`LibraryService::preset_check`] — the `preset.get` view's folder, conflict and problem shape for
/// what a `save` of the draft would write; the draft's mismatches are problem rows.
#[derive(Clone, Debug, PartialEq)]
pub struct CheckAnswer {
    /// A `save` of the draft would refuse for its mismatches — at least one problem row is a draft mismatch (a save can
    /// still refuse for reasons outside the draft: `baseRev`, the writer, a file gone).
    pub save_refuses: bool,
    pub folders: Vec<PresetFolder>,
    pub conflicts: Vec<Problem>,
    pub problems: Vec<Problem>,
    /// One verdict per candidate asked ([`CheckCandidates`]); empty when none were asked.
    pub candidates: Vec<CandidateVerdict>,
}

impl LibraryService {
    /// Judges `draft` for `preset` as `save` would and resolves what `save` would write in the preset's place (the
    /// catalog overlaid with it, refused items left out, the line problems of the file entries it keeps) — no write; file,
    /// catalog and `rev` unchanged. Answers the folder list with its stats, the conflict rows, and the problem rows: the
    /// resolution's, then one `Broken` row per mismatch (`args` = `{path, list}`). A draft item has no file line, so its
    /// rows carry none. A draft listing an item passes the first-scan entrance (its failure `Unavailable` ·
    /// `library-unavailable`); one listing none answers whatever the library is, after waiting out a pending first
    /// scan when it keeps any list of the file (a list the draft omits). The file's lists a draft keeps count as listed: one
    /// naming a library item makes the resolution judge the mounts it reaches (a mount that cannot be read is its
    /// `library-unavailable` row — ADR-0420). A preset whose mount cannot be read refuses `Unavailable` ·
    /// `library-unavailable` `{mount, message}` (walked again first), as `preset.get` does — its current lists would come
    /// from a stale catalog (ADR-0400 decision 6). `candidates` = also a verdict per candidate ([`plan_candidates`]),
    /// read in the same lock as the draft's resolution; asking for them reads the library.
    pub fn preset_check(
        &self,
        preset: &LibPath,
        draft: &PresetDraft,
        candidates: Option<&CheckCandidates>,
    ) -> Result<CheckAnswer, LibraryRefusal> {
        let drafted = ITEM_LISTS
            .into_iter()
            .filter_map(|list| draft.items(list))
            .flatten()
            .any(|item| AssetRef::parse(&item.path).is_ok());
        if drafted || candidates.is_some() {
            self.first_scan_join()
                .map_err(LibraryRefusal::unavailable)?;
        } else if !ListName::ALL.into_iter().all(|list| draft.carries(list)) {
            // A list the draft omits is read from the catalog: wait out a pending first scan. Its failure is
            //   not this draft's answer — a draft listing no item answers without the library (the kept lists are then
            //   empty). Redundant today: `refuse_unusable_mount` below walks a mount not yet seen again, which joins
            //   the first scan — a change there must keep a real wait here.
            if let Err(why) = self.first_scan_join() {
                tracing::debug!("preset check: first scan not applied; kept lists unknown: {why}");
            }
        }
        // ADR-0400 decision 6
        self.refuse_unusable_mount(preset)?;
        let (overlay, base_doc, refused, mut folders, folder_keys, kept_lib) =
            self.gate.with_read(|state| {
                let lookup = CatalogLookup {
                    catalog: &state.catalog,
                    mounts: &state.mounts,
                };
                let current = match state.catalog.get(&key(preset)).map(|item| &item.content) {
                    Some(ItemContent::Preset { doc, .. }) => Some(doc),
                    _ => None,
                };
                let (lists, refused) = self.draft_lists(draft, current, preset, &lookup);
                // ADR-0420 · ADR-0523: the file's entries in a list the draft omits are listed library items too.
                let kept_lib = ITEM_LISTS
                    .into_iter()
                    .any(|list| !draft.carries(list) && !lists_ref(&lists, list).is_empty());
                // ADR-0358: the save writes a kept entry from its original node, so what the reader found wrong in that node
                //   stays (a tag in `presets` / `settings` is kept as written) — the check shows the same line problems: those
                //   of each kept entry, every entry of a list the draft omits among them, and of every entry the reader could
                //   not model, which a save never drops (ADR-0523). The one the save clears is a leftover old tag key on an entry
                //   the draft tags (ADR-0448).
                let kept: HashSet<(&str, u64)> = ITEM_LISTS
                    .into_iter()
                    .flat_map(|list| {
                        lists_ref(&lists, list).iter().filter_map(move |item| {
                            item.origin.map(|origin| (list.key(), origin.index))
                        })
                    })
                    .chain(lists.folders.iter().filter_map(|folder| {
                        folder
                            .origin
                            .map(|origin| (ListName::Folders.key(), origin.index))
                    }))
                    .chain(
                        current
                            .into_iter()
                            .flat_map(|doc| &doc.unmodeled)
                            .map(|entry| (entry.list.key(), entry.index)),
                    )
                    .map(|(list, index)| (list, u64::from(index)))
                    .collect();
                let old_key_dropped: HashSet<(&str, u64)> = lists
                    .drop_old_tag_key
                    .iter()
                    .map(|&(list, index)| (list.key(), u64::from(index)))
                    .collect();
                let line_problems: Vec<Reason> = current
                    .map(|doc| {
                        doc.line_problems
                            .iter()
                            .filter(|problem| {
                                let list = problem.args["list"].as_str().unwrap_or_default();
                                let index = problem.args["index"].as_u64();
                                let cleared = problem.code == TAG_KEY_RENAMED
                                    && index.is_some_and(|index| {
                                        old_key_dropped.contains(&(list, index))
                                    });
                                !cleared && index.is_some_and(|index| kept.contains(&(list, index)))
                            })
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default();
                let folders = match (&draft.folders, current) {
                    (None, Some(doc)) => doc.folders.clone(),
                    (None, None) => Vec::new(),
                    (Some(_), _) => lists
                        .folders
                        .iter()
                        .map(|folder| FolderRef::new(folder.path.clone(), 0, folder.origin))
                        .collect(),
                };
                let doc = PresetDoc {
                    version: current.map_or(1, |doc| doc.version),
                    description: current.and_then(|doc| doc.description.clone()),
                    presets: lists.presets,
                    instructions: lists.instructions,
                    skills: lists.skills,
                    hooks: lists.hooks,
                    settings: lists.settings,
                    folders,
                    unmodeled: Vec::new(),
                    line_problems,
                };
                let (folders, folder_keys) = own_folders(&doc);
                let base_doc = candidates.is_some().then(|| doc.clone());
                // No bytes stand behind a draft: its `rev` is never answered.
                let content = ItemContent::Preset {
                    doc,
                    rev: String::new(),
                };
                let overlay = Draft {
                    at: key(preset),
                    kind: ItemKind::Preset,
                    content,
                };
                (overlay, base_doc, refused, folders, folder_keys, kept_lib)
            });
        let library = drafted || kept_lib || candidates.is_some();
        let want = Want {
            backend: None,
            mode: None,
            default_preset: false,
            presets: vec![AssetRef::Library(preset.clone())],
            unparsed: Vec::new(),
        };
        // ADR-0441: the read lock only takes what the candidates' resolutions read; they resolve after it is released.
        let (mut resolved, planned) = self.resolve_over(
            &[&want],
            library,
            Some(&overlay),
            |state, lookup, states| match (candidates, &base_doc) {
                (Some(asked), Some(doc)) => Some(plan_candidates(
                    asked,
                    &Judged {
                        preset,
                        doc,
                        state,
                        lookup,
                        states,
                    },
                )),
                _ => None,
            },
        );
        let verdicts = planned.map_or_else(Vec::new, |plan| plan.judge(&*self.values.backends));
        let resolution = resolved.remove(0);
        attach_statuses(&mut folders, &folder_keys, &resolution);
        let mut problems = resolution.problems;
        let via = vec![preset.as_str().to_owned()];
        problems.extend(refused.iter().map(|mismatch| BlockReason::Broken {
            item: mismatch.path.clone(),
            via: via.clone(),
            reason: Reason {
                code: mismatch.code.to_owned(),
                args: json!({ "path": mismatch.path, "list": mismatch.list.key() }),
                line: None,
            },
        }));
        // A draft item's line is 0 (it has none); a file line is 1-based.
        for problem in &mut problems {
            let reason = match problem {
                BlockReason::Missing { reason, .. }
                | BlockReason::Broken { reason, .. }
                | BlockReason::Conflict { reason, .. }
                | BlockReason::LibraryUnavailable { reason } => reason,
            };
            if reason.line == Some(0) {
                reason.line = None;
            }
        }
        let (conflicts, problems) = problems
            .into_iter()
            .partition(|problem| matches!(problem, BlockReason::Conflict { .. }));
        Ok(CheckAnswer {
            save_refuses: !refused.is_empty(),
            folders,
            conflicts,
            problems,
            candidates: verdicts,
        })
    }
}
