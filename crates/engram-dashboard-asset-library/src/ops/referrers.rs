//! Who refers to what an operation takes away: its targets and the markers among them, the well-known lines, and the plan a
//! refusal shows. When a plan is confirmed = `delete.rs`, what a move or rename takes away and its codes = `moves.rs`.
//!
//! - **Delete**: the plan names who refers to what goes — the preset files listing a deleted path
//!   (a folder: anything inside it; a lone marker — a file the catalog holds as a skill's `SKILL.md` or a hook's
//!   `hooks.json`, never a folder of that name: its folder or itself — ADR-0339 · ADR-0420 decision 14) that are not
//!   deleted themselves, and the agents attaching a deleted path (never for a lone marker); for a well-known path at or
//!   below a deleted path (ADR-0520 decision 6) also the agents whose Default slot is on and an unset "Preset attached
//!   to new agents" (the default preset — ADR-0490 decision 3) and the role of the priming or the default settings,
//!   listed but never rewritten or detached; its digest pins those and the items.
// ADR-0339
// ADR-0409
// ADR-0420 decision 14
// ADR-0520 decision 6

use std::collections::HashMap;
use std::path::Path;

use engram_dashboard_agent::profile::{AgentProfile, NewAgentPreset, DEFAULT_PRESET_PATH};
use engram_dashboard_agent::profile_edit::Attachments;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{same_path, PathKey};
use serde_json::{json, Value};

use super::{Request, HOOK_UNCONFIRMED, SKILL_UNCONFIRMED, WELL_KNOWN_UNCONFIRMED};
use crate::catalog::{
    folder_marker, key, preset_refs, within, Catalog, Item, ItemContent, ItemKind,
};
use crate::path::{AssetRef, LibPath, WellKnown};
use crate::rename::lines_digest;
use crate::LibraryService;

/// What a delete — or a move or rename taking a lone `SKILL.md` or `hooks.json` out of its folder, a merge leaving a
/// skill or hook folder without its marker, or a well-known path leaving its place — would take references from, as its
/// `CONFLICT` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeletePlan {
    /// The preset files listing a deleted path, by path.
    pub presets: Vec<String>,
    /// The agents attaching a deleted preset, `(id, name)` in id order.
    pub agents: Vec<(AgentId, String)>,
    /// "Preset attached to new agents" when it names a deleted preset — a detach resets it to its default
    /// (`DEFAULT_PRESET_PATH`).
    // ADR-0490 decision 6
    pub new_agent_preset: Option<String>,
    /// The agents whose Default slot is on when the default preset goes, `(id, name)` in id order — never rewritten:
    /// the slot keeps naming the well-known path.
    // ADR-0520 decision 6
    pub default_slot: Vec<(AgentId, String)>,
    /// "Preset attached to new agents" is not set when the default preset goes — it keeps meaning that path.
    // ADR-0490 decision 3
    pub new_agent_preset_unset: bool,
    /// The other well-known paths that go, whose role stops until they are restored, in [`WellKnown::ALL`] order.
    pub roles: Vec<Role>,
    /// What `yes` + `detach_refs` must carry.
    pub plan_digest: String,
    /// The call accepts `detach_refs` — it takes something references can be removed from (a delete's items, a lone
    /// marker leaving its folder); a move or rename that only takes a well-known path away does not (ADR-0339 M108).
    pub detach_accepted: bool,
}

impl DeletePlan {
    /// The refusal's `args` — its `forms` are the arguments to add to the same call, spelled as the commands declare
    /// them, so a caller can send them back as they are.
    // ADR-0419
    pub fn to_json(&self) -> Value {
        let mut plan = json!({
            "presets": self.presets,
            "agents": self.agents.iter().map(|(id, name)| json!({
                "id": id.to_string(),
                "name": name,
            })).collect::<Vec<_>>(),
        });
        // ADR-0490 decision 6: the "Preset attached to new agents" referrer line — only when it names a deleted preset.
        if let Some(path) = &self.new_agent_preset {
            plan["new_agent_preset"] =
                json!({ "path": path, "detach_resets_to": DEFAULT_PRESET_PATH });
        }
        // ADR-0520 decision 6: the referrers of a well-known path that goes — listed, never rewritten or detached.
        if !self.default_slot.is_empty() {
            plan["default_slot"] = json!(self
                .default_slot
                .iter()
                .map(|(id, name)| json!({ "id": id.to_string(), "name": name }))
                .collect::<Vec<_>>());
        }
        if self.new_agent_preset_unset {
            plan["new_agent_preset_unset"] = json!(true);
        }
        if !self.roles.is_empty() {
            plan["roles"] = json!(self
                .roles
                .iter()
                .map(|role| json!({ "role": role.word(), "path": role.known().spelling() }))
                .collect::<Vec<_>>());
        }
        let mut forms = json!({ "keep": { "yes": true } });
        if self.detach_accepted {
            forms["detach"] =
                json!({ "yes": true, "detach_refs": true, "plan_digest": self.plan_digest });
        }
        json!({
            "plan": plan,
            "plan_digest": self.plan_digest,
            "forms": forms,
        })
    }
}

/// The marker file that makes a folder an item — what a lone marker takes away with it: a skill's `SKILL.md`
/// (ADR-0339) or a hook's `hooks.json` (ADR-0420 decision 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Marker {
    Skill,
    Hook,
}

impl Marker {
    /// The marker a file named `name` is by the folder-level rule (`catalog::folder_marker` — a `SKILL.md` name a
    /// skill's, a `hooks.json` name a hook's), wherever it lies.
    pub(super) fn of_file(name: &str) -> Option<Marker> {
        match folder_marker([name])?.0 {
            ItemKind::Skill => Some(Marker::Skill),
            ItemKind::Hook => Some(Marker::Hook),
            _ => None,
        }
    }

    /// The kind of the folder item this marker makes.
    pub(super) fn folder_kind(self) -> ItemKind {
        match self {
            Marker::Skill => ItemKind::Skill,
            Marker::Hook => ItemKind::Hook,
        }
    }

    /// The code a move or rename that takes this marker from a referenced folder is refused with, and a merge's `left`
    /// reason for one kept in place.
    pub(super) fn unconfirmed(self) -> &'static str {
        match self {
            Marker::Skill => SKILL_UNCONFIRMED,
            Marker::Hook => HOOK_UNCONFIRMED,
        }
    }
}

/// A path a delete takes away.
#[derive(Clone, Debug)]
pub(super) struct Target {
    /// Where it was given.
    pub(super) at: usize,
    pub(super) path: LibPath,
    /// A lone marker (a file the catalog holds as a skill's `SKILL.md` or a hook's `hooks.json`): which, and its
    /// folder — references to the folder (or the file) go with it, agents never.
    // ADR-0339
    // ADR-0420 decision 14
    pub(super) marker_folder: Option<(Marker, LibPath)>,
}

impl Target {
    /// Whether a reference to `path` is one to what this target takes away.
    pub(super) fn takes(&self, path: &LibPath) -> bool {
        match &self.marker_folder {
            Some((_, folder)) => key(path) == key(folder) || key(path) == key(&self.path),
            None => within(path, Some(&self.path)),
        }
    }

    /// Whether `path` itself goes with this target (into the trash).
    fn removes(&self, path: &LibPath) -> bool {
        within(path, Some(&self.path))
    }

    /// Whether an agent's attachment at `path` goes with this target.
    pub(super) fn detaches_agent(&self, path: &LibPath) -> bool {
        self.marker_folder.is_none() && within(path, Some(&self.path))
    }
}

/// Who refers to what a delete takes away, read from the catalog and the registry.
pub(super) struct Referrers {
    /// The preset files listing a path taken away that are not taken away themselves, by path.
    pub(super) presets: Vec<LibPath>,
    /// The agents attaching a preset taken away, in id order.
    pub(super) agents: Vec<AgentId>,
    /// "Preset attached to new agents" as observed, when it names a preset taken away (as an agent's attachment would).
    // ADR-0490 decision 6
    pub(super) new_agent_preset: Option<String>,
    /// What the paths that go take from the well-known paths — listed, never rewritten.
    // ADR-0520 decision 6
    well_known: WellKnownLines,
    /// The path key of each path taken away — the digest pins the items too.
    items: Vec<PathKey>,
    /// Every preset file's reference to a lone marker's folder is to a hook's — a move's refusal is then
    /// [`HOOK_UNCONFIRMED`] (not in the digest).
    // ADR-0420 decision 14
    hooks_only: bool,
}

impl Referrers {
    /// `away` = the paths the operation takes from where they are (a delete's items, a move's or rename's items
    /// leaving their path) — the well-known paths at or below one are judged ([`WellKnownLines::of`]).
    pub(super) fn of(
        catalog: &Catalog,
        attachments: &[(AgentId, Attachments)],
        setting: &NewAgentPreset,
        targets: &[Target],
        away: &[LibPath],
    ) -> Self {
        let staying = catalog
            .items()
            .filter(|item| !targets.iter().any(|target| target.removes(&item.path)));
        Self::among(staying, catalog, attachments, setting, targets, away)
    }

    /// Each of `targets`' own share of these referrers of all of them, in their order: together they name what `self`
    /// names. A preset that goes with another target is in `self` no referrer, so it is none here.
    // ADR-0581 decision 3
    pub(super) fn per_target(
        &self,
        catalog: &Catalog,
        attachments: &[(AgentId, Attachments)],
        setting: &NewAgentPreset,
        targets: &[Target],
    ) -> Vec<Self> {
        targets
            .iter()
            .map(|target| {
                Self::among(
                    self.presets
                        .iter()
                        .filter_map(|path| catalog.get(&key(path))),
                    catalog,
                    attachments,
                    setting,
                    std::slice::from_ref(target),
                    std::slice::from_ref(&target.path),
                )
            })
            .collect()
    }

    /// [`Referrers::of`] with the preset files looked for among `staying` — items the operation leaves in place.
    fn among<'a>(
        staying: impl Iterator<Item = &'a Item>,
        catalog: &Catalog,
        attachments: &[(AgentId, Attachments)],
        setting: &NewAgentPreset,
        targets: &[Target],
        away: &[LibPath],
    ) -> Self {
        let (mut skill_referenced, mut hook_referenced) = (false, false);
        let mut presets: Vec<LibPath> = staying
            .filter(|item| match &item.content {
                ItemContent::Preset { doc, .. } => {
                    let mut referred = false;
                    for path in preset_refs(doc) {
                        for target in targets.iter().filter(|target| target.takes(path)) {
                            referred = true;
                            match target.marker_folder.as_ref().map(|(marker, _)| *marker) {
                                Some(Marker::Skill) => skill_referenced = true,
                                Some(Marker::Hook) => hook_referenced = true,
                                None => {}
                            }
                        }
                    }
                    referred
                }
                _ => false,
            })
            .map(|item| item.path.clone())
            .collect();
        presets.sort();
        let mut agents: Vec<AgentId> = attachments
            .iter()
            .filter(|(_, attached)| !detached_paths(attached, targets).is_empty())
            .map(|(id, _)| *id)
            .collect();
        agents.sort_unstable();
        let items = targets.iter().map(|target| key(&target.path)).collect();
        let new_agent_preset = match setting {
            NewAgentPreset::Path(path) => match AssetRef::parse(path) {
                Ok(AssetRef::Library(at))
                    if targets.iter().any(|target| target.detaches_agent(&at)) =>
                {
                    Some(path.clone())
                }
                _ => None,
            },
            NewAgentPreset::Unset | NewAgentPreset::None => None,
        };
        Referrers {
            presets,
            agents,
            new_agent_preset,
            well_known: WellKnownLines::of(catalog, attachments, setting, away),
            items,
            hooks_only: hook_referenced && !skill_referenced,
        }
    }

    pub(super) fn referenced(&self) -> bool {
        !self.presets.is_empty()
            || !self.agents.is_empty()
            || self.new_agent_preset.is_some()
            || !self.well_known.is_empty()
    }

    /// The plan that names these referrers — the agents by their name in `profiles`; one no longer there is left out.
    pub(super) fn plan(&self, profiles: &[AgentProfile], detach_accepted: bool) -> DeletePlan {
        let named = |ids: &[AgentId]| {
            let mut named: Vec<(AgentId, String)> = profiles
                .iter()
                .filter(|profile| ids.contains(&profile.id))
                .map(|profile| (profile.id, profile.canonical_name_when_live()))
                .collect();
            named.sort_by_key(|(id, _)| *id);
            named
        };
        DeletePlan {
            presets: self
                .presets
                .iter()
                .map(|path| path.as_str().to_owned())
                .collect(),
            agents: named(&self.agents),
            new_agent_preset: self.new_agent_preset.clone(),
            default_slot: named(&self.well_known.default_slot),
            new_agent_preset_unset: self.well_known.new_agent_preset_unset,
            roles: self.well_known.roles.clone(),
            plan_digest: self.digest(),
            detach_accepted,
        }
    }

    /// The code a move or rename taking referenced things away is refused with: [`HOOK_UNCONFIRMED`] when only hook
    /// folders are referenced, [`WELL_KNOWN_UNCONFIRMED`] when no lone marker is but a well-known path goes, else
    /// [`SKILL_UNCONFIRMED`].
    // ADR-0420 decision 14
    // ADR-0520 decision 6
    pub(super) fn marker_code(&self) -> &'static str {
        let marker_referenced = !self.presets.is_empty() || !self.agents.is_empty();
        match (self.hooks_only, marker_referenced) {
            (true, _) => Marker::Hook.unconfirmed(),
            (false, false) if !self.well_known.is_empty() => WELL_KNOWN_UNCONFIRMED,
            (false, _) => Marker::Skill.unconfirmed(),
        }
    }

    /// The `plan_digest` (ADR-0409 decision 2): the referencing preset files and agents, the observed "Preset attached
    /// to new agents" (ADR-0490 decision 6 — a changed value changes the digest), the well-known lines (ADR-0520
    /// decision 6), and the items taken away — a digest answered for some items does not confirm a call with more.
    fn digest(&self) -> String {
        lines_digest(
            self.presets
                .iter()
                .map(|path| format!("preset\t{}", path.as_str()))
                .chain(self.agents.iter().map(|id| format!("agent\t{id}")))
                .chain(
                    self.new_agent_preset
                        .iter()
                        .map(|path| format!("new-agent-preset\t{path}")),
                )
                .chain(self.well_known.lines())
                .chain(self.items.iter().map(|item| format!("item\t{item:?}")))
                .collect(),
        )
    }

    /// Whether the delete may go on: nothing referenced, plain `yes`, or `yes` + `detach_refs` carrying this digest
    /// (`detach` without `yes` is no `yes` — ADR-0339 M108).
    pub(super) fn confirmed(&self, yes: bool, detach: bool, plan_digest: Option<&str>) -> bool {
        !self.referenced()
            || (yes && (!detach || plan_digest.is_some_and(|seen| seen == self.digest())))
    }
}

/// The attached spellings of `attached` that go with `targets` (each once by `same_path`).
pub(super) fn detached_paths(attached: &Attachments, targets: &[Target]) -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for preset in &attached.presets {
        let Ok(AssetRef::Library(path)) = AssetRef::parse(&preset.path) else {
            continue;
        };
        if targets.iter().any(|target| target.detaches_agent(&path))
            && !paths
                .iter()
                .any(|seen| same_path(Path::new(seen), Path::new(&preset.path)))
        {
            paths.push(preset.path.clone());
        }
    }
    paths
}

/// Whether a well-known path lies at or below one of `away` — whether to plan at all; the plan keeps only those the
/// catalog holds ([`WellKnownLines::of`]).
pub(super) fn takes_well_known(away: &[LibPath]) -> bool {
    WellKnown::ALL
        .into_iter()
        .any(|known| away.iter().any(|gone| within(&known.path(), Some(gone))))
}

/// A well-known path whose role a plan's role line names — the default preset's referrers have lines of their own.
// ADR-0520 decision 6
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The priming ([`WellKnown::Priming`]) — it will not load until restored.
    Priming,
    /// The default settings ([`WellKnown::DefaultSettings`]) — they will not apply until restored.
    DefaultSettings,
}

impl Role {
    /// Its well-known path.
    pub fn known(self) -> WellKnown {
        match self {
            Role::Priming => WellKnown::Priming,
            Role::DefaultSettings => WellKnown::DefaultSettings,
        }
    }

    /// The word a plan's role line names it by.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Role::Priming => "priming",
            Role::DefaultSettings => "default-settings",
        }
    }
}

/// What the paths an operation takes away take from the well-known paths (ADR-0520 decision 6): referrers listed in
/// the plan and pinned by its digest, but never rewritten or detached — each keeps naming the well-known path, which
/// reads as missing until it is restored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct WellKnownLines {
    /// The default preset goes: the agents whose Default slot is on, in id order.
    default_slot: Vec<AgentId>,
    /// The default preset goes while "Preset attached to new agents" is not set (ADR-0490 decision 3).
    new_agent_preset_unset: bool,
    /// The priming or the default settings go, in [`WellKnown::ALL`] order.
    roles: Vec<Role>,
}

impl WellKnownLines {
    /// The lines for the well-known paths at or below one of `away` that the catalog holds an item at — what the
    /// operation actually takes away: a folder that no longer holds the priming takes no priming role (a role keys on
    /// the catalog item at its path, ADR-0520 decision 6).
    fn of(
        catalog: &Catalog,
        attachments: &[(AgentId, Attachments)],
        setting: &NewAgentPreset,
        away: &[LibPath],
    ) -> Self {
        let mut lines = WellKnownLines::default();
        for known in WellKnown::ALL {
            let path = known.path();
            if !away.iter().any(|gone| within(&path, Some(gone)))
                || catalog.get(&key(&path)).is_none()
            {
                continue;
            }
            match known {
                WellKnown::DefaultPreset => {
                    let mut agents: Vec<AgentId> = attachments
                        .iter()
                        .filter(|(_, attached)| attached.default_preset)
                        .map(|(id, _)| *id)
                        .collect();
                    agents.sort_unstable();
                    lines.default_slot = agents;
                    lines.new_agent_preset_unset = *setting == NewAgentPreset::Unset;
                }
                WellKnown::Priming => lines.roles.push(Role::Priming),
                WellKnown::DefaultSettings => lines.roles.push(Role::DefaultSettings),
            }
        }
        lines
    }

    fn is_empty(&self) -> bool {
        self.default_slot.is_empty() && !self.new_agent_preset_unset && self.roles.is_empty()
    }

    /// The digest's lines.
    fn lines(&self) -> impl Iterator<Item = String> + '_ {
        self.default_slot
            .iter()
            .map(|id| format!("default-slot\t{id}"))
            .chain(
                self.new_agent_preset_unset
                    .then(|| "new-agent-preset-unset".to_owned()),
            )
            .chain(
                self.roles
                    .iter()
                    .map(|role| format!("role\t{}", role.known().spelling())),
            )
    }
}

/// Sets each target's lone-marker folder from `catalog` (ADR-0339: a file the scan took as a skill's `SKILL.md`, never
/// a folder of that name; ADR-0420 decision 14: a hook's `hooks.json` the same) — at the call for its plan and again
/// in the hold for its judgement.
pub(super) fn classify(catalog: &Catalog, targets: &mut [Target]) {
    for target in targets {
        target.marker_folder = lone_marker_file(catalog, &target.path);
    }
}

/// Which marker `path` is and its folder, when the catalog holds `path` as a skill's `SKILL.md` or a hook's
/// `hooks.json` — a file the scan's classifier took as one (a folder of that name is no item; a `SKILL.md` at a mount's
/// top is an instruction, a `hooks.json` there or in a skill folder no item).
// ADR-0420 decision 14
fn lone_marker_file(catalog: &Catalog, path: &LibPath) -> Option<(Marker, LibPath)> {
    let marker = match catalog.get(&key(path))?.kind {
        ItemKind::SkillFile => Marker::Skill,
        ItemKind::HookFile => Marker::Hook,
        _ => return None,
    };
    Some((marker, path.parent()?))
}

/// Sets each request's leaving marker folder from `catalog` ([`leaves_marker`]) — at the call for its plan and again
/// in the hold for its judgement.
pub(super) fn classify_moves(catalog: &Catalog, requests: &mut [Request]) {
    for request in requests {
        request.marker_folder = leaves_marker(catalog, &request.path, &request.dest);
    }
}

/// Each skill and hook folder of `catalog` by key, with its path and its marker's name (`SKILL.md`, `hooks.json`) as
/// on disk.
// ADR-0420 decision 14
pub(super) fn marker_files(catalog: &Catalog) -> HashMap<PathKey, (LibPath, String)> {
    catalog
        .items()
        .filter_map(|item| match &item.content {
            ItemContent::Skill { file_name, .. } | ItemContent::Hook { file_name, .. } => {
                Some((key(&item.path), (item.path.clone(), file_name.clone())))
            }
            _ => None,
        })
        .collect()
}

/// Which marker `path` is and its folder when the catalog holds it as a lone `SKILL.md` or `hooks.json`
/// ([`lone_marker_file`]) and `dest` takes it away from directly under that folder — another folder (a subfolder of
/// its own too — ADR-0339 M110) or a name the classifier does not take for the same marker.
fn leaves_marker(catalog: &Catalog, path: &LibPath, dest: &LibPath) -> Option<(Marker, LibPath)> {
    let (marker, folder) = lone_marker_file(catalog, path)?;
    let stays = dest
        .parent()
        .is_some_and(|parent| key(&parent) == key(&folder))
        && Marker::of_file(dest.file_name()) == Some(marker);
    (!stays).then_some((marker, folder))
}

impl LibraryService {
    /// The referrers of `targets` and of the well-known paths `away` takes (as [`Referrers::of`]) and the plan a
    /// refusal shows, from one read lock.
    pub(super) fn delete_plan(
        &self,
        targets: &[Target],
        away: &[LibPath],
    ) -> (Referrers, DeletePlan) {
        let referrers = self.gate.with_read(|state| {
            Referrers::of(
                &state.catalog,
                &self.values.registry.attachments(),
                &self.values.registry.new_agent_preset(),
                targets,
                away,
            )
        });
        let plan = referrers.plan(&self.values.registry.list(), !targets.is_empty());
        (referrers, plan)
    }
}
