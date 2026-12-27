//! The `preset.get` view, and the answer view of an edit. The change an edit's view is built in = `write.rs`.
//!
//! - **Views read no preset file.** `preset.get` stats the mounts it names, then answers from the catalog (`rev`
//!   included) under one read lock; an edit's answer view is built inside its own change, from the preset as committed.
//!   Their folder stats and link probes run after the lock.
// ADR-0324
// ADR-0365
// ADR-0378
// ADR-0400

use std::collections::HashMap;

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::launch::{BlockReason, Notice, Reason};
use engram_dashboard_platform::fs::PathKey;
use serde_json::{json, Value};

use super::{attach_statuses, doc_list, invalid, list_of, not_found, own_folders, PresetFolder};
use crate::catalog::{Catalog, ItemContent};
use crate::format::read::WRONG_KIND;
use crate::format::{ListName, PresetDoc};
use crate::gate::{State, NOT_FOUND};
use crate::mounts::Mounts;
use crate::path::{AssetRef, LibPath, PresetItem};
use crate::refs::referrers_of;
use crate::resolve::{
    ref_key, CatalogLookup, Looked, Lookup, MountStates, Prepared, Problem, Resolution, RootState,
    Target, PRESET_CYCLE,
};
use crate::{
    link_verdict, read_states, LibraryRefusal, LibraryService, MountsNow, RefusalClass, Want,
    LIBRARY_UNAVAILABLE,
};

/// The `preset.get` view.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetView {
    /// The preset as asked.
    pub path: String,
    /// The `rev` of the catalog item (ADR-0378).
    pub rev: String,
    pub description: Option<String>,
    /// Every modeled entry of each list, in file order — a duplicate included.
    pub presets: Vec<PresetRow>,
    pub instructions: Vec<PresetRow>,
    pub skills: Vec<PresetRow>,
    pub hooks: Vec<PresetRow>,
    pub settings: Vec<PresetRow>,
    /// The preset's own folder entries, normalized and deduplicated (first place kept).
    pub folders: Vec<PresetFolder>,
    /// The conflict rows of resolving the preset on its own.
    pub conflicts: Vec<Problem>,
    /// Every other problem row, inner presets' included (each with its `via`).
    pub problems: Vec<Problem>,
    /// The notices of resolving the preset on its own — a well-known path it reaches that cannot serve its role, as
    /// `builtin-unavailable` (ADR-0361).
    pub notices: Vec<Notice>,
    /// The agents that attach it (the default preset: also the agents whose Default slot is on).
    pub agents: usize,
}

/// One list entry of a [`PresetView`].
#[derive(Clone, Debug, PartialEq)]
pub struct PresetRow {
    pub path: String,
    pub backend: Option<String>,
    /// Its line in the file.
    pub line: u32,
    /// The entry's own state: `not-found` (an absent or unregistered mount's item included), [`LIBRARY_UNAVAILABLE`]
    /// `{mount, message}` (its mount cannot be read — not looked up), [`PATH_THROUGH_LINK`], the item's broken reason,
    /// a settings asset's first refusal or a hook's `hook-shape-invalid`, `wrong-kind`,
    /// `preset-cycle` (it lists itself); `None` = it reads. What an inner preset reaches is in the view's problem rows.
    ///
    /// [`PATH_THROUGH_LINK`]: crate::PATH_THROUGH_LINK
    pub state: Option<Reason>,
    /// A settings entry's top-level field names in file order (`kind` · `version` · `description` aside) — a backend's
    /// word names its settings, and a name no backend knows is listed too; `None` = not a settings entry, or its file
    /// was not read (missing, unreadable, its mount not usable, not a settings file).
    // ADR-0503 d5
    pub fields: Option<Vec<String>>,
}

/// What a view takes from the catalog under a library lock — the read lock of `preset.get`, or the write lock of the
/// edit whose answer it is.
struct ViewBase {
    view: PresetView,
    /// The keys of the own folder rows, by row (`None` = a relative entry).
    folder_keys: Vec<Option<PathKey>>,
    /// The mounts the rows' link probes run in.
    mounts: Mounts,
    /// The mount states the rows were judged under — a row in a mount that cannot be used is not probed.
    states: MountStates,
}

/// An edit's answer view as built inside its change: the catalog part and the pure resolution of the preset as
/// committed. The folder stats and link probes are still to run, outside every lock ([`LibraryService::settle`]).
pub(super) struct PendingView {
    base: ViewBase,
    /// The preset's resolution as taken inside the change — resolved outside it (ADR-0441).
    resolution: Prepared,
}

impl LibraryService {
    /// The `preset.get` view of `preset` from the catalog (no disk read of the preset): its rows with their states, its
    /// folder entries with their stats, the conflict and problem rows of resolving it on its own, its `rev` and how
    /// many agents attach it. It passes the first-scan entrance.
    ///
    /// Refusals: no first scan applied `Unavailable` · `library-unavailable`; a preset whose mount
    /// cannot be read `Unavailable` · `library-unavailable` `{mount, message}` (ADR-0400 decision 6); a path the catalog
    /// does not hold `NotFound` · `not-found`; a file that does not read `InvalidArgument` with its reason; an item
    /// that is not a preset `InvalidArgument` · `wrong-kind`.
    pub fn preset_get(&self, preset: &AssetRef) -> Result<PresetView, LibraryRefusal> {
        let AssetRef::Library(path) = preset;
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: an item of a mount that cannot be read is not answered from a stale catalog.
        self.refuse_unusable_mount(path)?;
        let want = Want {
            backend: None,
            mode: None,
            default_preset: false,
            presets: vec![preset.clone()],
            unparsed: Vec::new(),
        };
        let (mut resolved, base) =
            self.resolve_over(&[&want], true, None, |state, lookup, states| {
                self.view_base(state, lookup, states, preset)
            });
        Ok(self.complete_view(base?, resolved.remove(0)))
    }

    /// The view's catalog part for the item `lookup` finds at `preset`, its rows judged under `states`.
    fn view_base(
        &self,
        state: &State,
        lookup: &dyn Lookup,
        states: &MountStates,
        preset: &AssetRef,
    ) -> Result<ViewBase, LibraryRefusal> {
        let spelling = preset.spelling();
        let Looked::Present(item) = lookup.item(preset) else {
            return Err(not_found(&spelling));
        };
        match item.content {
            ItemContent::Preset { doc, rev } => Ok(self.view_parts(
                &state.catalog,
                &state.mounts,
                lookup,
                states,
                preset,
                doc,
                rev,
            )),
            ItemContent::Broken { reason } => Err(invalid(reason.clone())),
            _ => Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                WRONG_KIND,
                json!({ "path": spelling }),
            )),
        }
    }

    /// The view's catalog part for preset `preset` read as `doc` with `rev`, its rows judged under `states` — the mount
    /// states its resolution uses.
    #[allow(clippy::too_many_arguments)]
    fn view_parts(
        &self,
        catalog: &Catalog,
        mounts: &Mounts,
        lookup: &dyn Lookup,
        states: &MountStates,
        preset: &AssetRef,
        doc: &PresetDoc,
        rev: &str,
    ) -> ViewBase {
        let rows = |list: ListName| -> Vec<PresetRow> {
            doc_list(doc, list)
                .iter()
                .map(|item| PresetRow {
                    path: item.target.spelling(),
                    backend: item.backend.clone(),
                    line: item.line,
                    state: row_state(lookup, states, list, item, preset),
                    fields: match list {
                        ListName::Settings => settings_fields(lookup, states, item),
                        _ => None,
                    },
                })
                .collect()
        };
        let (folders, folder_keys) = own_folders(doc);
        let AssetRef::Library(path) = preset;
        let agents = referrers_of(catalog, &self.values.registry, path)
            .agents
            .len();
        ViewBase {
            view: PresetView {
                path: preset.spelling(),
                rev: rev.to_owned(),
                description: doc.description.clone(),
                presets: rows(ListName::Presets),
                instructions: rows(ListName::Instructions),
                skills: rows(ListName::Skills),
                hooks: rows(ListName::Hooks),
                settings: rows(ListName::Settings),
                folders,
                conflicts: Vec::new(),
                problems: Vec::new(),
                notices: Vec::new(),
                agents,
            },
            folder_keys,
            mounts: mounts.clone(),
            states: states.clone(),
        }
    }

    /// An edit's answer view, built inside its change from `catalog` as the edit left it (the preset as committed:
    /// `doc` with `rev`) — each mount judged by its recorded state (the edit's own mount is usable: the change refused it
    /// otherwise). Its resolution is only taken here and resolved in [`LibraryService::settle`], outside the change, so
    /// no harness call holds the write lock (ADR-0441).
    // ADR-0400 decision 19
    pub(super) fn pending_view(
        &self,
        catalog: &Catalog,
        mounts: &MountsNow,
        preset: &LibPath,
        doc: &PresetDoc,
        rev: &str,
    ) -> PendingView {
        let lookup = CatalogLookup { catalog, mounts };
        let at = AssetRef::Library(preset.clone());
        let states = read_states(mounts, |name| mounts.seen(name), &HashMap::new(), &Ok(()));
        let base = self.view_parts(catalog, mounts, &lookup, &states, &at, doc, rev);
        let target = Target {
            backend: None,
            mode: None,
            default_preset: false,
            presets: vec![at],
            unparsed: Vec::new(),
            mounts: states,
        };
        PendingView {
            base,
            resolution: Prepared::take(target, &lookup),
        }
    }

    /// Finishes an edit's answer view outside every lock: the folder stats of its resolution on one read budget and
    /// the link probes of its `not-found` rows.
    pub(super) fn settle(&self, pending: PendingView) -> PresetView {
        let PendingView { base, resolution } = pending;
        let mut resolution = resolution.resolve(&*self.values.backends, &CallCtx::capped());
        self.keep_rechecked(&resolution);
        self.settle_resolution(&mut resolution, &base.mounts);
        self.complete_view(base, resolution)
    }

    /// The view from its catalog part and its resolution (folders stat'ed, links marked): each own folder takes its
    /// status, each `not-found` row its link probe, the problems split into conflicts and the rest, and the notices
    /// kept.
    fn complete_view(&self, base: ViewBase, resolution: Resolution) -> PresetView {
        let ViewBase {
            mut view,
            folder_keys,
            mounts,
            states,
        } = base;
        attach_statuses(&mut view.folders, &folder_keys, &resolution);
        for row in rows_mut(&mut view) {
            self.mark_row_link(&mounts, &states, row);
        }
        // ADR-0441: a settings entry whose stored verdict was kept while its harness loaded reads the real answer this
        //   response's own resolution got for it — the view never contradicts the resolution beside it.
        for row in view.settings.iter_mut() {
            if row
                .state
                .as_ref()
                .is_some_and(crate::catalog::is_loading_reason)
            {
                let kept = AssetRef::parse(&row.path).ok().and_then(|at| {
                    resolution
                        .rechecked
                        .iter()
                        .find(|kept| ref_key(&kept.at) == ref_key(&at))
                });
                if let Some(kept) = kept {
                    row.state = kept
                        .verdict
                        .problems
                        .first()
                        .map(|(_, refusal)| refusal.clone());
                }
            }
        }
        (view.conflicts, view.problems) = resolution
            .problems
            .into_iter()
            .partition(|problem| matches!(problem, BlockReason::Conflict { .. }));
        // ADR-0361: a well-known path the preset reaches that cannot serve its role is told.
        view.notices = resolution.notices;
        view
    }

    /// A `not-found` library row's link probe, judged by [`link_verdict`] — the rule of `LibraryService::mark_links`, so
    /// a line's state and the answer's problems agree. A row in a mount `states` does not hold usable (absent, not
    /// registered, or one that cannot be read) is not probed: its folder is not touched. A store call — run it outside
    /// every lock.
    // ADR-0387
    // ADR-0400 decision 19
    fn mark_row_link(&self, mounts: &Mounts, states: &MountStates, row: &mut PresetRow) {
        if row
            .state
            .as_ref()
            .is_none_or(|state| state.code != NOT_FOUND)
        {
            return;
        }
        let Ok(AssetRef::Library(path)) = AssetRef::parse(&row.path) else {
            return;
        };
        if states.of(&path).1 != RootState::Ok {
            return;
        }
        let Some(probe) = self.first_link(mounts, &path) else {
            return;
        };
        if let Some(verdict) = link_verdict(probe, &row.path, Some(row.line)) {
            row.state = Some(verdict);
        }
    }
}

fn rows_mut(view: &mut PresetView) -> impl Iterator<Item = &mut PresetRow> {
    view.presets
        .iter_mut()
        .chain(view.instructions.iter_mut())
        .chain(view.skills.iter_mut())
        .chain(view.hooks.iter_mut())
        .chain(view.settings.iter_mut())
}

/// The state of one entry of `own`'s `list` (see [`PresetRow::state`]), under the mount states `states`: an item in a
/// mount that exists but cannot be used is not looked up — its catalog part cannot be trusted — and answers
/// [`LIBRARY_UNAVAILABLE`] `{mount, message}`; one in an absent or unregistered mount reads as `not-found`.
// ADR-0400 decision 19
fn row_state(
    lookup: &dyn Lookup,
    states: &MountStates,
    list: ListName,
    item: &PresetItem,
    own: &AssetRef,
) -> Option<Reason> {
    let path = item.target.spelling();
    let reason = |code: &str, args: Value| {
        Some(Reason {
            code: code.to_owned(),
            args,
            line: Some(item.line),
        })
    };
    if list == ListName::Presets {
        if ref_key(&item.target) == ref_key(own) {
            return reason(PRESET_CYCLE, json!({ "path": path }));
        }
    }
    let AssetRef::Library(at) = &item.target;
    match states.of(at) {
        (mount, RootState::Unreadable(why)) => {
            return reason(
                LIBRARY_UNAVAILABLE,
                json!({ "mount": mount, "message": why }),
            );
        }
        (_, RootState::Absent(_)) => return reason(NOT_FOUND, json!({ "path": path })),
        (_, RootState::Ok) => {}
    }
    match lookup.item(&item.target) {
        Looked::Missing => reason(NOT_FOUND, json!({ "path": path })),
        Looked::Unreadable(why) => Some(why),
        Looked::Present(view) => match view.content {
            ItemContent::Broken { reason: why } => Some(why.clone()),
            _ if list_of(view.kind) != Some(list) => {
                reason(WRONG_KIND, json!({ "path": path, "list": list.key() }))
            }
            ItemContent::Settings { verdict, .. } => {
                verdict.problems.first().map(|(_, refusal)| refusal.clone())
            }
            // ADR-0420
            ItemContent::Hook { definition, .. } => definition.as_ref().err().cloned(),
            _ => None,
        },
    }
}

/// The raw-field names of the settings file `item` names, as [`PresetRow::fields`] gives them.
// ADR-0503 d5
fn settings_fields(
    lookup: &dyn Lookup,
    states: &MountStates,
    item: &PresetItem,
) -> Option<Vec<String>> {
    // ADR-0400 decision 6: an item of a mount that cannot be read is not answered from a stale catalog.
    let AssetRef::Library(at) = &item.target;
    if !matches!(states.of(at), (_, RootState::Ok)) {
        return None;
    }
    match lookup.item(&item.target) {
        Looked::Present(view) => match view.content {
            ItemContent::Settings { doc, .. } => {
                Some(doc.raw.iter().map(|field| field.name.clone()).collect())
            }
            _ => None,
        },
        Looked::Missing | Looked::Unreadable(_) => None,
    }
}
