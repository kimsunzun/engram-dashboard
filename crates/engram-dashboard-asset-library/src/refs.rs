//! The reusable reference walk: what a preset reaches ([`closure`]), who refers to an item ([`referrers_of`]) and how
//! many ([`reference_count`] — the `library.list` row; `library.read` derives its lists from the same result).
//!
//! - Only library references are walked — the built-in mount's paths included; a preset's folder entry is not an asset
//!   reference at all (ADR-0341) and is not walked.
//! - The preset side comes from the catalog (`used_by` — direct and through nested presets); the agent side is read
//!   from the profile registry each time (agent references are never stored — M5): an agent refers to an item when one
//!   of its attached preset paths names it by platform `same_path`, and to the default preset
//!   ([`WellKnown::DefaultPreset`]) when its Default slot is on. "Preset attached to new agents" naming the item is one
//!   more reference (ADR-0490 decision 6).
// ADR-0341
// ADR-0520 decision 2
// TRD S25 step-7 §3-5

use std::collections::HashSet;
use std::path::Path;

use engram_dashboard_agent::profile::{AttachedPreset, NewAgentPreset, ProfileRegistry};
use engram_dashboard_agent::profile_edit::Attachments;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::same_path;

use crate::catalog::{key, preset_refs, Catalog, ItemContent};
use crate::format::PresetDoc;
use crate::path::{AssetRef, LibPath, WellKnown};

/// Every library reference `preset` reaches, each once (by catalog key) as the first referencing preset spells it:
/// its lists in order (presets, instructions, skills, hooks, settings), each nested preset the catalog holds followed at once
/// by what it reaches (depth first). `preset` itself is not in it; a reference to a missing item is, but is not walked
/// into. Empty when `preset` is not a preset in the catalog.
// An explicit stack, not recursion: a long chain of nested presets would overflow the thread's stack, which aborts the
//   process.
pub fn closure(catalog: &Catalog, preset: &LibPath) -> Vec<AssetRef> {
    closure_by(catalog, preset, |doc| preset_refs(doc).collect())
}

/// [`closure`] following, in each preset, only the references `refs` picks from its document (in its order) — a
/// resolution's tag rule (`resolve::TagRule::refs`).
pub(crate) fn closure_by(
    catalog: &Catalog,
    preset: &LibPath,
    refs: impl Fn(&PresetDoc) -> Vec<&LibPath>,
) -> Vec<AssetRef> {
    let mut reached = Vec::new();
    let mut seen = HashSet::from([key(preset)]);
    // Per preset being walked, its references not yet visited.
    let mut stack = vec![direct_refs(catalog, preset, &refs).into_iter()];
    while let Some(next) = stack.last_mut() {
        let Some(target) = next.next() else {
            stack.pop();
            continue;
        };
        if seen.insert(key(&target)) {
            reached.push(AssetRef::Library(target.clone()));
            stack.push(direct_refs(catalog, &target, &refs).into_iter());
        }
    }
    reached
}

/// The library references `refs` picks from `preset`; empty when it is not a preset in the catalog.
fn direct_refs(
    catalog: &Catalog,
    preset: &LibPath,
    refs: &impl Fn(&PresetDoc) -> Vec<&LibPath>,
) -> Vec<LibPath> {
    match catalog.get(&key(preset)).map(|item| &item.content) {
        Some(ItemContent::Preset { doc, .. }) => refs(doc).into_iter().cloned().collect(),
        _ => Vec::new(),
    }
}

/// Who refers to an item ([`referrers_of`]) — one result both the `library.list` count and the `library.read` lists
/// derive from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemReferrers {
    /// The presets that reach the item (directly or through nested presets, the item itself excluded), by path.
    pub presets: Vec<LibPath>,
    /// The agents with a preset attached at the item's path (`same_path`) — for the default preset also those whose
    /// Default slot is on —, in id order.
    pub agents: Vec<AgentId>,
    /// "Preset attached to new agents" is a path equal to the item's by platform `same_path`.
    // ADR-0490 decision 6
    pub new_agent_preset: bool,
}

impl ItemReferrers {
    /// The number of references: each preset, each agent, and the setting.
    pub fn count(&self) -> usize {
        self.presets.len() + self.agents.len() + usize::from(self.new_agent_preset)
    }
}

/// Who refers to `item`: the presets reaching it, the agents attaching it and "Preset attached to new agents".
pub fn referrers_of(
    catalog: &Catalog,
    registry: &ProfileRegistry,
    item: &LibPath,
) -> ItemReferrers {
    let names = |path: &str| same_path(Path::new(path), Path::new(item.as_str()));
    let presets = catalog
        .presets_reaching(&key(item))
        .into_iter()
        .map(|preset| preset.path.clone())
        .collect();
    let default_slot = WellKnown::of(item) == Some(WellKnown::DefaultPreset);
    let mut agents: Vec<AgentId> = registry
        .attachments()
        .into_iter()
        .filter(|(_, attached)| {
            (default_slot && attached.default_preset)
                || attached.presets.iter().any(|preset| names(&preset.path))
        })
        .map(|(id, _)| id)
        .collect();
    agents.sort_unstable();
    let new_agent_preset =
        matches!(registry.new_agent_preset(), NewAgentPreset::Path(path) if names(&path));
    ItemReferrers {
        presets,
        agents,
        new_agent_preset,
    }
}

/// The number of references to `item` ([`ItemReferrers::count`]).
pub fn reference_count(catalog: &Catalog, registry: &ProfileRegistry, item: &LibPath) -> usize {
    referrers_of(catalog, registry, item).count()
}

/// What a path rewrite (move, rename, mount rename, relink) reads on the roster side: every agent's attachments, and
/// "Preset attached to new agents" as one more list under the nil id — the profile-edit port's
/// `rewrite_preset_paths` rewrites the setting with the agents. Only for building the rewrite and deciding whether
/// the port is needed — never to name agents.
// ADR-0490 decision 6
pub(crate) fn rewrite_sources(registry: &ProfileRegistry) -> Vec<(AgentId, Attachments)> {
    let mut sources = registry.attachments();
    if let NewAgentPreset::Path(path) = registry.new_agent_preset() {
        sources.push((
            AgentId::nil(),
            Attachments {
                default_preset: false,
                presets: vec![AttachedPreset { path }],
            },
        ));
    }
    sources
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use engram_dashboard_agent::profile::{
        AgentCommand, AgentProfile, AttachedPreset, ProfileStore, StoreError, StoredProfiles,
    };

    use super::*;
    use crate::catalog::harness::{lp, Lib};

    /// A registry loaded with fixed profiles; saves succeed and are dropped.
    struct Fixed(Vec<AgentProfile>);

    impl ProfileStore for Fixed {
        fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            self.0.clone().into()
        }
    }

    fn agent(presets: &[&str]) -> AgentProfile {
        let command = AgentCommand::Shell {
            program: "sh".to_owned(),
            args: Vec::new(),
        };
        let mut profile = AgentProfile::new(
            "a".to_owned(),
            command,
            PathBuf::from("/work"),
            Vec::new(),
            false,
        );
        profile.presets = presets
            .iter()
            .map(|path| AttachedPreset {
                path: (*path).to_owned(),
            })
            .collect();
        profile
    }

    fn registry(profiles: Vec<AgentProfile>) -> ProfileRegistry {
        ProfileRegistry::new(Arc::new(Fixed(profiles)))
    }

    fn spellings(refs: &[AssetRef]) -> Vec<String> {
        refs.iter().map(AssetRef::spelling).collect()
    }

    #[test]
    fn closure_walks_nested_presets_depth_first_once_each_without_folders() {
        let mut lib = Lib::new();
        lib.store.file(
            "top.yaml",
            "kind: preset\nversion: 1\npresets:\n  - library/mid.yaml\ninstructions:\n  - built-in/instructions/priming.md\n  - library/rules/a.md\n\
             skills:\n  - library/skills/s\nsettings:\n  - library/s.yaml\nfolders:\n  - /abs/folder\n",
        );
        lib.store.file(
            "mid.yaml",
            "kind: preset\nversion: 1\npresets:\n  - library/top.yaml\ninstructions:\n  - library/rules/b.md\n  - library/rules/a.md\n  - library/rules/missing.md\n",
        );
        lib.store.file("rules/a.md", "a");
        lib.store.file("rules/b.md", "b");
        lib.scan(None);
        assert_eq!(
            spellings(&closure(&lib.catalog, &lp("library/top.yaml"))),
            [
                "library/mid.yaml",
                "library/rules/b.md",
                "library/rules/a.md",
                "library/rules/missing.md",
                "built-in/instructions/priming.md",
                "library/skills/s",
                "library/s.yaml"
            ],
            "a built-in path is walked like any library path (ADR-0520 decision 2)"
        );
        assert_eq!(
            spellings(&closure(&lib.catalog, &lp("library/mid.yaml"))),
            [
                "library/top.yaml",
                "built-in/instructions/priming.md",
                "library/rules/a.md",
                "library/skills/s",
                "library/s.yaml",
                "library/rules/b.md",
                "library/rules/missing.md"
            ]
        );
        assert!(
            closure(&lib.catalog, &lp("library/rules/a.md")).is_empty(),
            "not a preset"
        );
    }

    /// ADR-0490 decision 6: "Preset attached to new agents" naming an item counts as one reference to it, and a path
    /// rewrite reads it as one more attachment list.
    #[test]
    fn the_new_agent_preset_counts_as_a_reference_and_is_a_rewrite_source() {
        let mut lib = Lib::new();
        lib.store.file("S.yaml", "kind: preset\nversion: 1\n");
        lib.scan(None);
        let reg = registry(vec![agent(&["library/S.yaml"])]);
        assert_eq!(
            reference_count(&lib.catalog, &reg, &lp("library/S.yaml")),
            1
        );
        assert_eq!(rewrite_sources(&reg).len(), 1);

        reg.try_set_new_agent_preset(NewAgentPreset::Path("library/S.yaml".into()))
            .unwrap();

        assert_eq!(
            reference_count(&lib.catalog, &reg, &lp("library/S.yaml")),
            2
        );
        let s = referrers_of(&lib.catalog, &reg, &lp("library/S.yaml"));
        assert!(s.new_agent_preset);
        assert_eq!(s.count(), 2, "the count is the listed referrers'");
        let sources = rewrite_sources(&reg);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[1].1.presets[0].path, "library/S.yaml");
    }

    #[test]
    fn closure_walks_a_long_preset_chain_without_recursion() {
        use crate::catalog::{Item, ItemKind};
        use crate::format::PresetDoc;
        use crate::path::PresetItem;
        use crate::store::ContentTag;

        // p0 -> p1 -> … -> p(N-1) -> x.md, applied straight into the catalog (a scan of that many files is slow).
        const N: usize = 20_000;
        let tag = ContentTag {
            modified: std::time::SystemTime::UNIX_EPOCH,
            size: 0,
            identity: None,
        };
        let preset = |i: usize| {
            let next = if i + 1 < N {
                format!("p{}.yaml", i + 1)
            } else {
                "x.md".to_owned()
            };
            let item = PresetItem {
                target: AssetRef::Library(lp(&next)),
                backend: None,
                line: 1,
                origin: None,
            };
            let (presets, instructions) = if i + 1 < N {
                (vec![item], vec![])
            } else {
                (vec![], vec![item])
            };
            Item {
                path: lp(&format!("p{i}.yaml")),
                kind: ItemKind::Preset,
                tag,
                read_seq: 1,
                digest: String::new(),
                content: ItemContent::Preset {
                    doc: PresetDoc {
                        version: 1,
                        description: None,
                        presets,
                        instructions,
                        skills: vec![],
                        hooks: vec![],
                        settings: vec![],
                        folders: vec![],
                        unmodeled: vec![],
                        line_problems: vec![],
                    },
                    rev: String::new(),
                },
            }
        };
        let mut catalog = Catalog::default();
        catalog.apply_items((0..N).map(preset).collect(), true);
        let reached = closure(&catalog, &lp("p0.yaml"));
        assert_eq!(reached.len(), N);
        assert_eq!(reached[0].spelling(), "p1.yaml");
        assert_eq!(reached[N - 1].spelling(), "x.md");
    }

    #[test]
    fn referrers_are_presets_direct_and_nested_plus_agents_attached_by_same_path() {
        let mut lib = Lib::new();
        lib.store.file("rules/a.md", "a");
        lib.store.file(
            "top.yaml",
            "kind: preset\nversion: 1\npresets:\n  - library/mid.yaml\n",
        );
        lib.store.file(
            "mid.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\n",
        );
        lib.scan(None);
        let exact = agent(&["library/mid.yaml"]);
        let other_case = agent(&["library/MID.yaml"]);
        let elsewhere = agent(&["library/top.yaml", "built-in/presets/default.yaml"]);
        let registry = registry(vec![exact.clone(), other_case.clone(), elsewhere.clone()]);

        let mut want_agents = vec![exact.id];
        if same_path(Path::new("MID.yaml"), Path::new("mid.yaml")) {
            want_agents.push(other_case.id);
        }
        want_agents.sort_unstable();
        let mid = referrers_of(&lib.catalog, &registry, &lp("library/mid.yaml"));
        assert_eq!(mid.presets, [lp("library/top.yaml")]);
        assert_eq!(mid.agents, want_agents);
        assert!(!mid.new_agent_preset);
        assert_eq!(
            reference_count(&lib.catalog, &registry, &lp("library/mid.yaml")),
            1 + want_agents.len()
        );

        let a = referrers_of(&lib.catalog, &registry, &lp("library/rules/a.md"));
        assert_eq!(
            a.presets,
            [lp("library/mid.yaml"), lp("library/top.yaml")],
            "direct and through a nested preset"
        );
        assert!(
            a.agents.is_empty(),
            "agents attach presets, not the files they list"
        );
        assert_eq!(
            reference_count(&lib.catalog, &registry, &lp("library/top.yaml")),
            1
        );
    }

    #[test]
    fn inserting_a_previously_missing_child_counts_its_referrers() {
        let mut lib = Lib::new();
        lib.store.file("x.md", "x");
        lib.store.file(
            "parent.yaml",
            "kind: preset\nversion: 1\npresets:\n  - library/child.yaml\n",
        );
        lib.scan(None);
        let registry = registry(Vec::new());
        assert_eq!(
            reference_count(&lib.catalog, &registry, &lp("library/x.md")),
            0
        );

        lib.store.file(
            "child.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/x.md\n",
        );
        lib.scan(None);
        // The parent reaches x.md only through the child it listed while the child was missing — so the parent was
        //   found again when the child was inserted.
        let x = referrers_of(&lib.catalog, &registry, &lp("library/x.md"));
        assert_eq!(
            x.presets,
            [lp("library/child.yaml"), lp("library/parent.yaml")]
        );
    }
}
