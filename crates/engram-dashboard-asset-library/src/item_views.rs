use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::same_path;
use serde_json::json;

use crate::catalog::{key, preset_refs, within, Catalog, Item, ItemContent, ItemKind};
use crate::detail::{FileTarget, FileText, OpenTarget, Parse};
use crate::mount_stat::{mount_rows, mount_unavailable, unavailable_mounts};
use crate::mounts::Mounts;
use crate::path::LibPath;
use crate::refs::{reference_count, referrers_of};
use crate::scanning::Observed;
use crate::{
    defaults, LibraryRefusal, LibraryService, MountState, RefusalClass, State, LIBRARY_UNAVAILABLE,
    NOT_FOUND, PATH_THROUGH_LINK,
};

/// The answer of [`LibraryService::folders`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldersAnswer {
    /// Every mount's top (the built-in `built-in` included), then every folder of the mounts that can be read, by path;
    /// a skill folder and a hook folder are marked.
    pub folders: Vec<FolderNode>,
    /// The mounts that cannot be read — their folders were left out.
    // ADR-0400 decision 6
    pub unavailable: Vec<UnavailableMount>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderNode {
    pub path: String,
    pub name: String,
    pub skill: bool,
    /// A hook folder (ADR-0420).
    pub hook: bool,
    /// A mount's top: its last known state (no fresh stat); `None` = a folder inside a mount.
    // ADR-0400 decision 4
    pub mount_state: Option<MountState>,
}

/// A mount a whole-tree answer names because its items cannot be read, with the state it was last seen in (its items
/// left out).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnavailableMount {
    /// The mount's name — [`crate::mounts::BUILTIN_MOUNT`] for the built-in.
    pub mount: String,
    pub state: MountState,
}

/// The answer of [`LibraryService::read`].
#[derive(Clone, Debug, PartialEq)]
pub struct ReadAnswer {
    /// Kind, name, state, description and reference count as `list` shows it.
    pub row: ListRow,
    /// The item on disk in its mount's folder.
    pub absolute: PathBuf,
    /// Presets that list it.
    pub presets_direct: Vec<String>,
    /// Presets that reach it only through nested presets.
    pub presets_indirect: Vec<String>,
    /// Agents that attach it (a preset only).
    pub agents_direct: Vec<AgentId>,
    /// Agents that attach a preset reaching it, and do not attach it.
    pub agents_indirect: Vec<AgentId>,
    /// "Preset attached to new agents" names it (a library preset only; it counts in `row`'s references).
    // ADR-0490 decision 6
    pub new_agent_preset: bool,
    /// An instruction's excerpt (`excerpt::EXCERPT_CHARS`).
    pub excerpt: Option<String>,
    /// A settings asset's raw-field names, in file order.
    pub settings_fields: Vec<String>,
    /// Asked for: the text of the item's file (a skill's or hook's: its `SKILL.md` or `hooks.json`).
    // ADR-0492 decision 5
    pub text: Option<FileText>,
    /// Asked for with `text`: where an OS open or reveal of that file may go.
    // ADR-0492 decision 2
    pub open: Option<OpenTarget>,
}

/// The answer of [`LibraryService::list`].
#[derive(Clone, Debug, PartialEq)]
pub struct ListAnswer {
    pub folder: Option<LibPath>,
    /// The items directly in the folder, by path — a skill folder is an item (kind = skill); with a query, every
    /// matching item below it.
    pub rows: Vec<ListRow>,
    /// The plain folders directly in the folder (not skill folders), by path; none with a query.
    pub folders: Vec<FolderRow>,
    /// With a query and no folder: the mounts that cannot be read — their items were left out.
    // ADR-0400 decision 6
    pub unavailable: Vec<UnavailableMount>,
}

/// What [`LibraryService::list_with`] keeps. The default keeps everything.
// ADR-0386
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListFilter {
    /// A case-insensitive substring of a row's name or description, searched in every item below the folder.
    pub query: Option<String>,
    /// The kinds kept, compared with [`ItemKind::listed`]; empty = every kind.
    pub kinds: Vec<ItemKind>,
}

impl ListFilter {
    fn keeps(&self, row: &ListRow, query: Option<&str>) -> bool {
        let kind_kept = self.kinds.is_empty()
            || row
                .kind
                .listed()
                .is_some_and(|kind| self.kinds.contains(&kind));
        let query_kept = query.is_none_or(|query| {
            row.name.to_lowercase().contains(query)
                || row.description.to_lowercase().contains(query)
        });
        kind_kept && query_kept
    }
}

/// One plain subfolder line of a [`ListAnswer`].
#[derive(Clone, Debug, PartialEq)]
pub struct FolderRow {
    pub path: String,
    /// Its last name.
    pub name: String,
    /// A mount's top (a row of the virtual root): its last known state (no fresh stat); `None` = a folder inside a
    /// mount.
    // ADR-0400 decision 4
    pub mount_state: Option<MountState>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListRow {
    pub path: String,
    pub kind: ItemKind,
    /// A skill's name; every other item's file name.
    pub name: String,
    /// A broken file's reason, a settings asset's first refusal (in any backend's field), or [`PATH_THROUGH_LINK`];
    /// `None` = it reads.
    pub state: Option<Reason>,
    /// Presets that reach it, agents that attach it and "Preset attached to new agents" naming it
    /// (`refs::reference_count`) — the default preset's also the agents whose Default slot is on.
    pub references: usize,
    /// An instruction's excerpt, a skill's description, a preset's or settings asset's `description`; else empty.
    pub description: String,
    /// A built-in item beside its shipped original (`defaults::default_state`); `None` = no shipped original.
    // ADR-0515
    pub default_state: Option<defaults::DefaultState>,
}

impl LibraryService {
    /// The items and plain subfolders directly in `folder` (`None` = the virtual root, whose subfolders are the mounts'
    /// tops), after the first-scan entrance, under
    /// one read lock — no scan once the first scan is raised. `Err` = the first scan could not be applied
    /// ([`LIBRARY_UNAVAILABLE`] — ADR-0324 decision 6: that failure is the answer). A `folder` the catalog does not
    /// know is checked on disk alone and merged (the safety net — a late merge, ADR-0324 decision 5); one at or below
    /// a link answers a single [`PATH_THROUGH_LINK`] row; one with a dot or temp name answers no rows. A folder the
    /// catalog does not know answers its items only — its subfolder lines appear after a refresh.
    pub fn list(&self, folder: Option<&LibPath>) -> Result<ListAnswer, Reason> {
        self.list_with(folder, &ListFilter::default())
    }

    /// [`LibraryService::list`] through `filter`: with a query, the matching items below `folder` and no folder
    /// lines; rows outside `filter.kinds` dropped. A folder at or below a link still answers its one
    /// [`PATH_THROUGH_LINK`] row, unfiltered — it describes the folder asked for, not an item.
    // ADR-0386
    pub fn list_with(
        &self,
        folder: Option<&LibPath>,
        filter: &ListFilter,
    ) -> Result<ListAnswer, Reason> {
        self.first_scan_join().map_err(|why| Reason {
            code: LIBRARY_UNAVAILABLE.to_owned(),
            args: json!({ "message": why }),
            line: None,
        })?;
        // ADR-0400 decision 6: a folder inside one mount that cannot be read refuses, naming it.
        if let Some((name, state)) = folder.and_then(|folder| self.unusable_mount(folder)) {
            return Err(mount_unavailable(&name, &state));
        }
        // ADR-0324 decision 5: the numbers are noted in the read lock that reads the mounts the disk read uses, so a
        //   mount change published after it moves the root generation and discards the merge.
        let known = self.gate.with_read(|state| match folder {
            Some(path) if !is_known(&state.catalog, path) => {
                Err((path, state.mounts.clone(), self.gate.numbers()))
            }
            _ => Ok(self.answer(state, folder, filter)),
        });
        let (path, mounts, noted) = match known {
            Ok(answer) => return Ok(answer),
            Err(unknown) => unknown,
        };
        match self.observe(&mounts, path) {
            Observed::ThroughLink => {
                return Ok(ListAnswer {
                    folder: folder.cloned(),
                    rows: vec![through_link_row(path)],
                    folders: Vec::new(),
                    unavailable: Vec::new(),
                })
            }
            Observed::Items(items) => {
                self.gate.late_merge(noted, |catalog, may_insert| {
                    catalog.apply_items(items, may_insert)
                });
            }
            Observed::Refused => {}
        }
        Ok(self
            .gate
            .with_read(|state| self.answer(state, folder, filter)))
    }

    /// The whole folder tree, by path: each mount's top with its last known state (no fresh stat), the built-in mount
    /// `built-in` included, and every folder the catalog holds plus every skill and hook folder of the mounts that can be
    /// read; a skill folder and a hook folder are marked.
    /// The mounts that cannot be read are named in `unavailable` and their folders left out — the answer is partial,
    /// never a refusal for them (ADR-0400 decision 6). After the first-scan entrance (its failure `Unavailable` ·
    /// [`LIBRARY_UNAVAILABLE`]), under one read lock; with no mount the tree is empty.
    pub fn folders(&self) -> Result<FoldersAnswer, LibraryRefusal> {
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        Ok(self.gate.with_read(|state| {
            let catalog = &state.catalog;
            let readable = |path: &LibPath| {
                state
                    .mounts
                    .locate(path)
                    .is_some_and(|(mount, _)| state.seen(&mount.name).usable())
            };
            let mut seen = std::collections::HashSet::new();
            let mut folders: Vec<FolderNode> = mount_rows(state)
                .map(|(top, mount)| {
                    seen.insert(key(&top));
                    FolderNode {
                        path: top.as_str().to_owned(),
                        name: top.file_name().to_owned(),
                        skill: false,
                        hook: false,
                        mount_state: Some(mount.shown()),
                    }
                })
                .collect();
            // ADR-0420: a hook folder is a folder item too.
            let folder_items = catalog
                .items()
                .filter(|item| matches!(item.kind, ItemKind::Skill | ItemKind::Hook))
                .map(|item| &item.path);
            let kind_of = |folder: &LibPath| catalog.get(&key(folder)).map(|item| &item.kind);
            folders.extend(
                catalog
                    .folders()
                    .chain(folder_items)
                    .filter(|folder| readable(folder))
                    .filter(|folder| seen.insert(key(folder)))
                    .map(|folder| FolderNode {
                        path: folder.as_str().to_owned(),
                        name: folder.file_name().to_owned(),
                        skill: kind_of(folder) == Some(&ItemKind::Skill),
                        hook: kind_of(folder) == Some(&ItemKind::Hook),
                        mount_state: None,
                    }),
            );
            folders.sort_by(|a, b| a.path.cmp(&b.path));
            FoldersAnswer {
                folders,
                unavailable: unavailable_mounts(state),
            }
        }))
    }

    /// One item's detail from the catalog: its `list` row, its absolute path in its mount's folder, who refers to it
    /// directly and indirectly, an instruction's excerpt and a settings asset's raw-field names — no disk read unless
    /// `text` asks for the file's text and open resolution (`detail.rs`), read after the library lock is released. After
    /// the first-scan entrance (its failure `Unavailable` · [`LIBRARY_UNAVAILABLE`]); a path the catalog does not hold,
    /// or whose mount is not registered, `NotFound` · `not-found`; the text read's own refusals (`detail.rs`).
    pub fn read(&self, path: &LibPath, text: bool) -> Result<ReadAnswer, LibraryRefusal> {
        let not_found = || {
            LibraryRefusal::new(
                RefusalClass::NotFound,
                NOT_FOUND,
                json!({ "path": path.as_str() }),
            )
        };
        // ADR-0400 decision 4: a mount's top is not an item, whatever its mount's state.
        if path.parent().is_none() {
            return Err(not_found());
        }
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: an item of a mount that cannot be read refuses, naming it.
        self.refuse_unusable_mount(path)?;
        let (mut answer, target) = self.gate.with_read(|state| {
            let catalog = &state.catalog;
            let item = catalog.get(&key(path)).ok_or_else(not_found)?;
            let absolute = state.mounts.disk_path(&item.path).ok_or_else(not_found)?;
            let registry = &self.values.registry;
            let referrers = referrers_of(catalog, registry, &item.path);
            let references = referrers.count();
            let (reaching, agents_direct) = (referrers.presets, referrers.agents);
            let lists_it = |preset: &LibPath| match catalog.get(&key(preset)).map(|p| &p.content) {
                Some(ItemContent::Preset { doc, .. }) => {
                    preset_refs(doc).any(|target| key(target) == key(&item.path))
                }
                _ => false,
            };
            let (direct, indirect): (Vec<&LibPath>, Vec<&LibPath>) =
                reaching.iter().partition(|preset| lists_it(preset));
            let mut agents_indirect: Vec<AgentId> = registry
                .attachments()
                .into_iter()
                .filter(|(id, attached)| {
                    !agents_direct.contains(id)
                        && attached.presets.iter().any(|preset| {
                            reaching.iter().any(|reached| {
                                same_path(Path::new(&preset.path), Path::new(reached.as_str()))
                            })
                        })
                })
                .map(|(id, _)| id)
                .collect();
            agents_indirect.sort_unstable();
            let names = |paths: Vec<&LibPath>| -> Vec<String> {
                paths.into_iter().map(|p| p.as_str().to_owned()).collect()
            };
            let (excerpt, settings_fields) = match &item.content {
                ItemContent::Instruction { excerpt } => (Some(excerpt.clone()), Vec::new()),
                ItemContent::Settings { doc, .. } => (
                    None,
                    doc.raw.iter().map(|field| field.name.clone()).collect(),
                ),
                _ => (None, Vec::new()),
            };
            // ADR-0492 decision 7: only where the file is is taken under the lock; it is read after the release.
            let target = match text {
                true => Some(file_target(item, &state.mounts).ok_or_else(not_found)?),
                false => None,
            };
            let mut row = row(item, references);
            row.default_state =
                defaults::default_state(lock(&self.shipped).as_ref(), catalog, item);
            let answer = ReadAnswer {
                row,
                absolute,
                presets_direct: names(direct),
                presets_indirect: names(indirect),
                agents_direct,
                agents_indirect,
                new_agent_preset: referrers.new_agent_preset,
                excerpt,
                settings_fields,
                text: None,
                open: None,
            };
            Ok::<_, LibraryRefusal>((answer, target))
        })?;
        if let Some(target) = target {
            let (text, open) = self.read_target(&target)?;
            answer.text = Some(text);
            answer.open = Some(open);
        }
        Ok(answer)
    }

    /// The list answer from the catalog. A query without a folder answers from the mounts that can be read and names
    /// the others in `unavailable`; the virtual root's folder rows are the registered mounts with their last known
    /// state (ADR-0400 decisions 4 and 6).
    fn answer(&self, state: &State, folder: Option<&LibPath>, filter: &ListFilter) -> ListAnswer {
        let query = filter.query.as_deref().map(str::to_lowercase);
        let readable = |path: &LibPath| {
            state
                .mounts
                .locate(path)
                .is_some_and(|(mount, _)| state.seen(&mount.name).usable())
        };
        let items = match &query {
            None => state.catalog.children(folder),
            Some(_) => {
                // Strictly below: the folder asked for is not a result of its own search.
                let mut below: Vec<&Item> = state
                    .catalog
                    .items()
                    .filter(|item| within(&item.path, folder))
                    .filter(|item| folder.is_none_or(|folder| key(&item.path) != key(folder)))
                    .filter(|item| readable(&item.path))
                    .collect();
                below.sort_by(|a, b| a.path.cmp(&b.path));
                below
            }
        };
        // The references are counted only for the rows kept — each count reads the registry.
        let shipped = lock(&self.shipped);
        let rows: Vec<ListRow> = items
            .into_iter()
            .map(|item| (item, row(item, 0)))
            .filter(|(_, row)| filter.keeps(row, query.as_deref()))
            .map(|(item, mut row)| {
                row.references = reference_count(&state.catalog, &self.values.registry, &item.path);
                row.default_state = defaults::default_state(shipped.as_ref(), &state.catalog, item);
                row
            })
            .collect();
        let folders = match (&query, folder) {
            (Some(_), _) => Vec::new(),
            (None, None) => {
                let mut tops: Vec<FolderRow> = mount_rows(state)
                    .map(|(top, seen)| FolderRow {
                        path: top.as_str().to_owned(),
                        name: top.file_name().to_owned(),
                        mount_state: Some(seen.shown()),
                    })
                    .collect();
                tops.sort_by(|a, b| a.path.cmp(&b.path));
                tops
            }
            (None, Some(folder)) => {
                let want = key(folder);
                let mut subfolders: Vec<&LibPath> = state
                    .catalog
                    .folders()
                    .filter(|sub| sub.parent().as_ref().map(key) == Some(want.clone()))
                    .filter(|sub| state.catalog.get(&key(sub)).is_none())
                    .collect();
                subfolders.sort();
                subfolders
                    .into_iter()
                    .map(|sub| FolderRow {
                        path: sub.as_str().to_owned(),
                        name: sub.file_name().to_owned(),
                        mount_state: None,
                    })
                    .collect()
            }
        };
        let unavailable = match (&query, folder) {
            (Some(_), None) => unavailable_mounts(state),
            _ => Vec::new(),
        };
        ListAnswer {
            folder: folder.cloned(),
            rows,
            folders,
            unavailable,
        }
    }
}

pub(super) fn is_known(catalog: &Catalog, path: &LibPath) -> bool {
    let want = key(path);
    catalog.get(&want).is_some() || catalog.folders().any(|folder| key(folder) == want)
}

pub(super) fn row(item: &Item, references: usize) -> ListRow {
    let file_name = || item.path.file_name().to_owned();
    let (name, description) = match &item.content {
        ItemContent::Instruction { excerpt } => (file_name(), excerpt.clone()),
        ItemContent::Skill {
            name, description, ..
        } => (name.clone(), description.clone()),
        ItemContent::SkillFile => (file_name(), String::new()),
        // ADR-0420: a hook is named by its folder.
        ItemContent::Hook { description, .. } => (file_name(), description.clone()),
        ItemContent::HookFile => (file_name(), String::new()),
        ItemContent::Preset { doc, .. } => {
            (file_name(), doc.description.clone().unwrap_or_default())
        }
        ItemContent::Settings { doc, .. } => {
            (file_name(), doc.description.clone().unwrap_or_default())
        }
        ItemContent::Broken { .. } => (file_name(), String::new()),
    };
    ListRow {
        path: item.path.as_str().to_owned(),
        kind: item.kind.clone(),
        name,
        state: state_of(&item.content),
        references,
        description,
        default_state: None,
    }
}

/// Why an item made of `content` does not read — the state its row shows: a broken file's reason, a hook's shape
/// refusal, a settings asset's first refusal; `None` = it reads. A detail read judges a file's fresh bytes by it too
/// (`detail.rs`).
pub(crate) fn state_of(content: &ItemContent) -> Option<Reason> {
    match content {
        // ADR-0420: a hook's row shows the shape check's refusal.
        ItemContent::Hook { definition, .. } => definition.as_ref().err().cloned(),
        // TRD S25 step-7 §3-6: a refusal in any backend's field shows on the asset's own row.
        ItemContent::Settings { verdict, .. } => {
            verdict.problems.first().map(|(_, refusal)| refusal.clone())
        }
        ItemContent::Broken { reason } => Some(reason.clone()),
        ItemContent::Instruction { .. }
        | ItemContent::Skill { .. }
        | ItemContent::SkillFile
        | ItemContent::HookFile
        | ItemContent::Preset { .. } => None,
    }
}

/// The file a detail read of `item` reads in its mount — a skill's or hook's folder row: its `SKILL.md` or
/// `hooks.json`. `None` = its mount is not registered.
// ADR-0492 decision 5
fn file_target(item: &Item, mounts: &Mounts) -> Option<FileTarget> {
    let path = match &item.content {
        ItemContent::Skill { file_name, .. } | ItemContent::Hook { file_name, .. } => {
            LibPath::parse(&format!("{}/{file_name}", item.path.as_str()))
                .expect("a folder item's marker file name is a library name")
        }
        _ => item.path.clone(),
    };
    let (mount, rel) = mounts.locate(&path)?;
    Some(FileTarget {
        mount: mount.name.as_str().to_owned(),
        root: mount.folder.clone(),
        rel: rel?,
        parse: Parse::of(&item.kind, &item.path),
        path,
    })
}

fn through_link_row(path: &LibPath) -> ListRow {
    ListRow {
        path: path.as_str().to_owned(),
        kind: ItemKind::Broken { claimed: None },
        name: path.file_name().to_owned(),
        state: Some(Reason {
            code: PATH_THROUGH_LINK.to_owned(),
            args: json!({ "path": path.as_str() }),
            line: None,
        }),
        references: 0,
        description: String::new(),
        default_state: None,
    }
}
