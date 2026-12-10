//! The reference graph — `library.referenceGraph`: agents → presets → nested presets → items, every library item a
//! node, the broken references included ([`LibraryService::reference_graph`]).
//!
//! ## Rules (invariants)
//!
//! - **From memory, one read lock.** After the first-scan entrance it reads the catalog, the built-ins and the profile
//!   registry under one catalog read lock (library lock, then registry — the writers' order); a mount's state is
//!   [`State::seen`] only. It never goes through a read entrance's stat and walk again (`stat_named` →
//!   `rewalk_unusable`), so a mount that is down costs the caller no wait and no IO.
//! - **One node per path**, by catalog key. A skill or hook is one node at its folder: its marker file and the
//!   instructions inside it are folded into that node (its `rev` covers them) unless something refers to one directly —
//!   then that file is a node of its own, the marker file of kind [`NodeKind::Unknown`] with a `wrong-kind` edge.
//! - **The launch check's codes, with no agent context.** An edge carries `not-found` · `wrong-kind` · `preset-cycle` ·
//!   `builtin-in-library-preset` (a folder entry that does not normalize: `folder-path-relative`; an attached path that
//!   does not parse: `item-path-invalid`; the reader's line problem of a preset entry — on the entry's edge when the
//!   launch check and the cycle walk put none there, or, for an entry the reader could not model, on an edge to a node
//!   of its own); a node carries its file's own error (the `library.list` row's state) or — in a mount that cannot
//!   be read — the mount's state, and a reference into such a mount is never judged. A backend tag labels an edge and
//!   is never skipped; a folder entry is not looked at on disk.
//! - **A preset in a mount that cannot be read is not judged** (its text is the last one read): its modelled entries
//!   stay edges with no problem, its line problems are no edges, and no cycle walk starts at, enters or leaves it.
//! - **A cycle stops at the repeated preset**: walking the presets depth first — the agents' (in id order, the Default
//!   slot first) and then every other preset by path — the edge back to a preset still being walked carries
//!   `preset-cycle`.
// ADR-0400 decision 19
// ADR-0427

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::SystemTime;

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_agent::library_commands::agent_node_id;
use engram_dashboard_agent::profile_edit::Attachments;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use crate::agent_edit::agent_not_found;
use crate::catalog::{key, Item, ItemContent, ItemKind};
use crate::edit::{list_of, read_path};
use crate::format::read::{FOLDER_PATH_RELATIVE, ITEM_PATH_INVALID, WRONG_KIND};
use crate::format::{ListName, PresetDoc, Unmodeled};
use crate::gate::MountState;
use crate::launch::sha256_hex;
use crate::mounts::BUILTIN_MOUNT;
use crate::path::{AssetRef, BuiltinId, FolderRef, LibPath};
use crate::resolve::{BUILTIN_IN_LIBRARY_PRESET, NOT_REGISTERED, PRESET_CYCLE};
use crate::store::ContentTag;
use crate::{
    mount_unavailable, row, LibraryRefusal, LibraryService, RefusalClass, State, UnavailableMount,
    LIBRARY_UNAVAILABLE, NOT_FOUND,
};

/// The code of an `item` bare name more than one node has (`args` = `{name, candidates}`).
pub const ITEM_AMBIGUOUS: &str = "item-ambiguous";

/// How many candidate paths an [`ITEM_AMBIGUOUS`] refusal names.
const CANDIDATES: usize = 5;

/// The graph [`LibraryService::reference_graph`] answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    /// Agents first (by id), then every other node by id.
    pub nodes: Vec<Node>,
    /// In the order they were found: the agents' attachments, then each preset's lists in path order.
    pub edges: Vec<Edge>,
    /// The mounts that cannot be read, the built-in included (`library.list`'s whole-tree rule), and each first name of
    /// no registered mount a reference was met in (`missing` · `not registered`).
    pub unavailable: Vec<UnavailableMount>,
    /// The id of the node the graph was narrowed to (`target` / `item` resolved); `None` for the whole graph.
    pub focus: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// A library path as first met (a skill or hook: its folder; a built-in: `built-in/…`); [`agent_node_id`] for an
    /// agent; a folder entry's normalized path, or `<preset>#folder:<index>:<raw>` for one that does not normalize;
    /// `<agent node>#preset:<index>:<raw>` for an attached path that does not parse; `<preset>#<list>:<index>:<raw>`
    /// (`list` singular: `preset` · `instruction` · `skill` · `hook` · `settings` · `folder`) for a preset entry the
    /// reader could not model, `raw` its path when the reader kept one.
    pub id: String,
    pub kind: NodeKind,
    /// The last name of a library path (a built-in's too: `built-in/settings/default` → `default`); a folder entry's
    /// last name, or its text when it does not normalize; a malformed spelling's text; empty for an agent.
    pub name: String,
    /// The agent of an agent node.
    pub agent: Option<AgentId>,
    /// The mount a library path lies in (the path's first name when no mount is registered by it).
    pub mount: Option<String>,
    pub builtin: bool,
    /// The catalog's change tag of the item's file — of every file folded into a skill or hook folder node.
    pub rev: Option<String>,
    pub problem: Option<Reason>,
    /// An edge reaches it.
    pub used: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeKind {
    Agent,
    Preset,
    Instruction,
    Skill,
    Hook,
    Settings,
    Folder,
    /// A reference to no item.
    Missing,
    /// A file that claims no kind, a marker file named on its own, or an item of a mount that cannot be read and is
    /// not in the catalog.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub from: String,
    pub to: String,
    pub via: Via,
    pub backend: Option<String>,
    pub problem: Option<Reason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Via {
    /// An agent's attached preset.
    Attach,
    /// An agent's Default slot — only while it is on.
    Default,
    /// A preset's `presets` entry.
    Nest,
    /// A preset's instruction, skill, hook or settings entry.
    Item,
    /// A preset's folder entry.
    Folder,
}

impl Via {
    /// Its word on the wire.
    pub fn word(self) -> &'static str {
        match self {
            Via::Attach => "attach",
            Via::Default => "default",
            Via::Nest => "nest",
            Via::Item => "item",
            Via::Folder => "folder",
        }
    }
}

/// The one node a graph is narrowed to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus<'a> {
    Agent(AgentId),
    /// A library path, or a bare file or folder name.
    Item(&'a str),
}

impl LibraryService {
    /// The reference graph (module header) of the agents in `agents` — an agent the registry holds and `agents` does
    /// not is left out with its edges — narrowed by `focus` to the chain through one node: everything that reaches it
    /// and everything it reaches. Refusals: no first scan applied `Unavailable` · [`LIBRARY_UNAVAILABLE`]; a focus
    /// agent not drawn, or an `item` no node is, `NotFound` · `not-found`; a bare `item` name more than one node
    /// has `Conflict` · [`ITEM_AMBIGUOUS`]; an `item` with a `/` that is not a library path `InvalidArgument` ·
    /// `item-path-invalid`.
    pub fn reference_graph(
        &self,
        focus: Option<Focus<'_>>,
        agents: &[AgentId],
    ) -> Result<Graph, LibraryRefusal> {
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        let (graph, folded) = self
            .gate
            .with_read(|state| Builder::new(self, state).build(agents));
        match focus {
            None => Ok(graph),
            Some(focus) => {
                let at = focus_node(&graph, &folded, focus)?;
                Ok(chain(graph, at))
            }
        }
    }
}

/// What a node is keyed by: a library path by its catalog key, a folder entry by its platform key, the rest by id.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum NodeKey {
    Lib(PathKey),
    Folder(PathKey),
    Other(String),
}

struct Builder<'s> {
    service: &'s LibraryService,
    state: &'s State,
    /// The skill or hook folder each folded item lies in, by the item's key.
    folded: HashMap<PathKey, PathKey>,
    /// The change tags each library node's `rev` covers, by its key: its own file, and a folder's folded files.
    tags: HashMap<PathKey, Vec<(String, ContentTag)>>,
    nodes: Vec<Node>,
    at: HashMap<NodeKey, usize>,
    edges: Vec<Edge>,
    /// Per edge: its target's spelling and its preset line — what a `preset-cycle` mark names.
    met: Vec<(String, Option<u32>)>,
    seen_edges: HashMap<(String, String, Via, Option<String>, Option<String>), usize>,
    /// The line problems of entries the reader modelled, by their edge — set once the cycle walk is done.
    entry_problems: Vec<(usize, Reason)>,
    /// The preset nodes of a mount that cannot be read — their edges are not judged and no cycle walk passes them.
    unjudged: HashSet<usize>,
    /// The first names of no registered mount a reference was met in, by their platform key (first spelling kept).
    unregistered: HashMap<PathKey, String>,
}

impl<'s> Builder<'s> {
    fn new(service: &'s LibraryService, state: &'s State) -> Self {
        Builder {
            service,
            state,
            folded: HashMap::new(),
            tags: HashMap::new(),
            nodes: Vec::new(),
            at: HashMap::new(),
            edges: Vec::new(),
            met: Vec::new(),
            seen_edges: HashMap::new(),
            entry_problems: Vec::new(),
            unjudged: HashSet::new(),
            unregistered: HashMap::new(),
        }
    }

    /// The graph, and the skill or hook folder each folded item lies in (by key) — what an `item` focus maps a folded
    /// file's path to.
    fn build(mut self, agents: &[AgentId]) -> (Graph, HashMap<PathKey, PathKey>) {
        let (service, state) = (self.service, self.state);
        let mut items: Vec<&Item> = state.catalog.items().collect();
        items.sort_by(|a, b| a.path.cmp(&b.path));
        self.fold(&items);
        for item in &items {
            if !self.folded.contains_key(&key(&item.path)) {
                self.item_node(item);
            }
        }
        let mut attached: Vec<(AgentId, Attachments)> = service
            .values
            .registry
            .attachments()
            .into_iter()
            .filter(|(id, _)| agents.contains(id))
            .collect();
        attached.sort_by_key(|(id, _)| *id);
        for (id, attachments) in &attached {
            self.agent(*id, attachments);
        }
        for item in &items {
            if let ItemContent::Preset { doc, .. } = &item.content {
                let index = self.at[&NodeKey::Lib(key(&item.path))];
                let from = self.nodes[index].id.clone();
                // ADR-0400 decision 19: a preset of a mount that cannot be read is its last known text — not judged.
                let judge = self.mount_of(&item.path).1.is_none();
                if !judge {
                    self.unjudged.insert(index);
                }
                self.preset_edges(&from, doc, true, judge);
            }
        }
        // A built-in preset is a node only once something reaches it; it lists built-ins only.
        for id in BuiltinId::ALL {
            let reached = self.at.get(&NodeKey::Lib(key(&id.path()))).copied();
            if let (Some(index), ItemContent::Preset { doc, .. }) =
                (reached, service.builtins.view(id).content)
            {
                let from = self.nodes[index].id.clone();
                self.preset_edges(&from, doc, false, true);
            }
        }
        self.mark_cycles(&attached);
        // After the walk: a presets entry with a line problem still expands in resolution, so the walk passes it.
        for (edge, problem) in std::mem::take(&mut self.entry_problems) {
            self.edges[edge].problem.get_or_insert(problem);
        }
        let folded = std::mem::take(&mut self.folded);
        (self.finish(), folded)
    }

    /// Records the skill or hook folder each marker file and instruction inside one lies in (the nearest).
    fn fold(&mut self, items: &[&Item]) {
        let folders: HashSet<PathKey> = items
            .iter()
            .filter(|item| matches!(item.kind, ItemKind::Skill | ItemKind::Hook))
            .map(|item| key(&item.path))
            .collect();
        for item in items {
            let own = key(&item.path);
            self.tags
                .entry(own.clone())
                .or_default()
                .push((item.path.as_str().to_owned(), item.tag));
            if !matches!(
                item.kind,
                ItemKind::SkillFile | ItemKind::HookFile | ItemKind::Instruction
            ) {
                continue;
            }
            let mut up = item.path.parent();
            while let Some(folder) = up {
                let folder_key = key(&folder);
                if folders.contains(&folder_key) {
                    self.tags
                        .entry(folder_key.clone())
                        .or_default()
                        .push((item.path.as_str().to_owned(), item.tag));
                    self.folded.insert(own, folder_key);
                    break;
                }
                up = folder.parent();
            }
        }
    }

    /// The mount `path` lies in and, when it cannot be read, its state as a reason — a path in no registered mount
    /// reads as absent (`not registered`), as a read entrance judges it, and is recorded for `unavailable`.
    fn mount_of(&mut self, path: &LibPath) -> (String, Option<Reason>) {
        match self.state.mounts.locate(path) {
            Some((mount, _)) => {
                let seen = self.state.seen(&mount.name);
                let unusable =
                    (!seen.usable()).then(|| mount_unavailable(&mount.name, &seen.shown()));
                (mount.name.as_str().to_owned(), unusable)
            }
            None => {
                let first = path
                    .as_str()
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned();
                self.unregistered
                    .entry(path_key(Path::new(&first)))
                    .or_insert_with(|| first.clone());
                let message = format!("the library mount {first} cannot be read: {NOT_REGISTERED}");
                let reason = Reason {
                    code: LIBRARY_UNAVAILABLE.to_owned(),
                    args: json!({ "mount": first, "message": message }),
                    line: None,
                };
                (first, Some(reason))
            }
        }
    }

    fn push(&mut self, at: NodeKey, node: Node) -> usize {
        let index = self.nodes.len();
        self.nodes.push(node);
        self.at.insert(at, index);
        index
    }

    /// The node of catalog item `item` — made at its first ask: its kind as listed (a broken file's claimed kind, a
    /// marker file `Unknown`), its mount, and its mount's state or else its file's own error.
    fn item_node(&mut self, item: &Item) -> usize {
        let at = NodeKey::Lib(key(&item.path));
        if let Some(&index) = self.at.get(&at) {
            return index;
        }
        let kind = match item.kind.listed() {
            Some(ItemKind::Instruction) => NodeKind::Instruction,
            Some(ItemKind::Skill) => NodeKind::Skill,
            Some(ItemKind::Hook) => NodeKind::Hook,
            Some(ItemKind::Preset) => NodeKind::Preset,
            Some(ItemKind::Settings) => NodeKind::Settings,
            _ => NodeKind::Unknown,
        };
        let (mount, unusable) = self.mount_of(&item.path);
        let problem = unusable.or_else(|| row(item, 0).state);
        self.push(
            at,
            Node {
                id: item.path.as_str().to_owned(),
                kind,
                name: item.path.file_name().to_owned(),
                agent: None,
                mount: Some(mount),
                builtin: false,
                rev: None,
                problem,
                used: false,
            },
        )
    }

    fn builtin_node(&mut self, id: BuiltinId) -> usize {
        let path = id.path();
        let at = NodeKey::Lib(key(&path));
        if let Some(&index) = self.at.get(&at) {
            return index;
        }
        let kind = match self.service.builtins.view(id).kind {
            ItemKind::Preset => NodeKind::Preset,
            ItemKind::Instruction => NodeKind::Instruction,
            ItemKind::Settings => NodeKind::Settings,
            _ => NodeKind::Unknown,
        };
        let problem = self.service.builtin_row(id).state;
        self.push(
            at,
            Node {
                id: path.as_str().to_owned(),
                kind,
                name: path.file_name().to_owned(),
                agent: None,
                mount: Some(BUILTIN_MOUNT.to_owned()),
                builtin: true,
                rev: None,
                problem,
                used: false,
            },
        )
    }

    /// The node `at` (listed in `list`, at preset line `line`) points at and what the launch check says of the
    /// reference: `not-found` for a library path no item is in a mount that can be read, `wrong-kind` for an item
    /// of another kind; nothing for a broken item (its node carries the error) or one in a mount that cannot be read.
    fn target(
        &mut self,
        at: &AssetRef,
        list: ListName,
        line: Option<u32>,
    ) -> (usize, Option<Reason>) {
        let state = self.state;
        let spelling = at.spelling();
        let wrong_kind = || Reason {
            code: WRONG_KIND.to_owned(),
            args: json!({ "path": spelling, "list": list.key() }),
            line,
        };
        let path = match at {
            AssetRef::BuiltIn(id) => {
                let index = self.builtin_node(*id);
                let fits = list_of(self.service.builtins.view(*id).kind) == Some(list);
                return (index, (!fits).then(wrong_kind));
            }
            AssetRef::Library(path) => path,
        };
        let item = state.catalog.get(&key(path));
        let (mount, unusable) = self.mount_of(path);
        if let Some(mount_state) = unusable {
            let index = match item {
                Some(item) => self.item_node(item),
                None => self
                    .at
                    .get(&NodeKey::Lib(key(path)))
                    .copied()
                    .unwrap_or_else(|| {
                        self.push(
                            NodeKey::Lib(key(path)),
                            Node {
                                id: path.as_str().to_owned(),
                                kind: NodeKind::Unknown,
                                name: path.file_name().to_owned(),
                                agent: None,
                                mount: Some(mount),
                                builtin: false,
                                rev: None,
                                problem: Some(mount_state),
                                used: false,
                            },
                        )
                    }),
            };
            return (index, None);
        }
        match item {
            Some(item) => {
                let index = self.item_node(item);
                let problem = match &item.kind {
                    ItemKind::Broken { .. } => None,
                    kind => (list_of(kind) != Some(list)).then(wrong_kind),
                };
                (index, problem)
            }
            None => {
                let index = self
                    .at
                    .get(&NodeKey::Lib(key(path)))
                    .copied()
                    .unwrap_or_else(|| {
                        self.push(
                            NodeKey::Lib(key(path)),
                            Node {
                                id: path.as_str().to_owned(),
                                kind: NodeKind::Missing,
                                name: path.file_name().to_owned(),
                                agent: None,
                                mount: Some(mount),
                                builtin: false,
                                rev: None,
                                problem: None,
                                used: false,
                            },
                        )
                    });
                let not_found = Reason {
                    code: NOT_FOUND.to_owned(),
                    args: json!({ "path": spelling }),
                    line,
                };
                (index, Some(not_found))
            }
        }
    }

    /// Records the edge `from` → node `to` once (an entry listed twice the same way is one edge) and answers its
    /// index.
    fn edge(
        &mut self,
        from: &str,
        to: usize,
        via: Via,
        backend: Option<String>,
        problem: Option<Reason>,
        met: (String, Option<u32>),
    ) -> usize {
        let to = self.nodes[to].id.clone();
        let code = problem.as_ref().map(|reason| reason.code.clone());
        let seen = (from.to_owned(), to.clone(), via, backend.clone(), code);
        if let Some(&index) = self.seen_edges.get(&seen) {
            return index;
        }
        let index = self.edges.len();
        self.seen_edges.insert(seen, index);
        self.edges.push(Edge {
            from: from.to_owned(),
            to,
            via,
            backend,
            problem,
        });
        self.met.push(met);
        index
    }

    /// Agent `id`'s node and edges: the Default slot when it is on, then each attached preset in order.
    fn agent(&mut self, id: AgentId, attachments: &Attachments) {
        let from = agent_node_id(id);
        self.push(
            NodeKey::Other(from.clone()),
            Node {
                id: from.clone(),
                kind: NodeKind::Agent,
                name: String::new(),
                agent: Some(id),
                mount: None,
                builtin: false,
                rev: None,
                problem: None,
                used: false,
            },
        );
        if attachments.default_preset {
            let default = AssetRef::BuiltIn(BuiltinId::DefaultPreset);
            let (to, problem) = self.target(&default, ListName::Presets, None);
            self.edge(
                &from,
                to,
                Via::Default,
                None,
                problem,
                (default.spelling(), None),
            );
        }
        for (index, attached) in attachments.presets.iter().enumerate() {
            match AssetRef::parse(&attached.path) {
                Ok(preset) => {
                    let (to, problem) = self.target(&preset, ListName::Presets, None);
                    self.edge(
                        &from,
                        to,
                        Via::Attach,
                        None,
                        problem,
                        (preset.spelling(), None),
                    );
                }
                Err(why) => {
                    let id = format!("{from}#preset:{index}:{}", attached.path);
                    let to = self.malformed(id, attached.path.clone(), NodeKind::Missing);
                    let problem = Reason {
                        code: ITEM_PATH_INVALID.to_owned(),
                        args: json!({ "path": escape_controls(&attached.path), "why": why.to_string() }),
                        line: None,
                    };
                    self.edge(
                        &from,
                        to,
                        Via::Attach,
                        None,
                        Some(problem),
                        (attached.path.clone(), None),
                    );
                }
            }
        }
    }

    /// A node for a spelling that names no library path (keyed by `id`, which holds the spelling).
    fn malformed(&mut self, id: String, name: String, kind: NodeKind) -> usize {
        let at = NodeKey::Other(id.clone());
        if let Some(&index) = self.at.get(&at) {
            return index;
        }
        self.push(
            at,
            Node {
                id,
                kind,
                name,
                agent: None,
                mount: None,
                builtin: false,
                rev: None,
                problem: None,
                used: false,
            },
        )
    }

    /// The edges of preset `from`'s lists — `library` = a library preset (a built-in in its `presets` is
    /// [`BUILTIN_IN_LIBRARY_PRESET`], as resolution refuses it). Each line problem of the reader is the problem of its
    /// entry's edge when that edge has none of its own (a launch-check code on the target or `preset-cycle` comes
    /// first), or — an entry the reader could not model — an edge to a node of its own. `judge` = false (a preset of
    /// a mount that cannot be read): its modelled entries are edges with no problem, its line problems nothing.
    fn preset_edges(&mut self, from: &str, doc: &PresetDoc, library: bool, judge: bool) {
        let judged = |problem: Option<Reason>| problem.filter(|_| judge);
        let mut entry_edges: HashMap<(ListName, u32), usize> = HashMap::new();
        for entry in &doc.presets {
            let line = Some(entry.line);
            let met = (entry.target.spelling(), line);
            let edge = match &entry.target {
                AssetRef::BuiltIn(id) if library => {
                    let to = self.builtin_node(*id);
                    let problem = Reason {
                        code: BUILTIN_IN_LIBRARY_PRESET.to_owned(),
                        args: json!({ "path": entry.target.spelling() }),
                        line,
                    };
                    self.edge(
                        from,
                        to,
                        Via::Nest,
                        entry.backend.clone(),
                        judged(Some(problem)),
                        met,
                    )
                }
                target => {
                    let (to, problem) = self.target(target, ListName::Presets, line);
                    let problem = judged(problem);
                    self.edge(from, to, Via::Nest, entry.backend.clone(), problem, met)
                }
            };
            if let Some(origin) = entry.origin {
                entry_edges.insert((ListName::Presets, origin.index), edge);
            }
        }
        let lists = [
            (ListName::Instructions, &doc.instructions),
            (ListName::Skills, &doc.skills),
            (ListName::Hooks, &doc.hooks),
            (ListName::Settings, &doc.settings),
        ];
        for (list, entries) in lists {
            for entry in entries {
                let line = Some(entry.line);
                let (to, problem) = self.target(&entry.target, list, line);
                let met = (entry.target.spelling(), line);
                let problem = judged(problem);
                let edge = self.edge(from, to, Via::Item, entry.backend.clone(), problem, met);
                if let Some(origin) = entry.origin {
                    entry_edges.insert((list, origin.index), edge);
                }
            }
        }
        for (index, folder) in doc.folders.iter().enumerate() {
            let edge = self.folder(from, index, folder, judge);
            if let Some(origin) = folder.origin {
                entry_edges.insert((ListName::Folders, origin.index), edge);
            }
        }
        if !judge {
            return;
        }
        for problem in &doc.line_problems {
            // The reader names every line problem's list and index.
            let args = &problem.args;
            let list = ListName::ALL
                .into_iter()
                .find(|list| args["list"].as_str() == Some(list.key()));
            let index = args["index"]
                .as_u64()
                .and_then(|index| u32::try_from(index).ok());
            let (Some(list), Some(index)) = (list, index) else {
                continue;
            };
            let unmodeled = doc
                .unmodeled
                .iter()
                .find(|entry| entry.list == list && entry.index == index);
            if let Some(unmodeled) = unmodeled {
                self.unmodeled(from, unmodeled, problem);
            } else if let Some(&edge) = entry_edges.get(&(list, index)) {
                self.entry_problems.push((edge, problem.clone()));
            }
        }
    }

    /// The node and edge of line problem `problem` of preset `from`, whose entry `unmodeled` the reader could not
    /// model: keyed `<preset>#<list>:<index>:<raw>` like the other spellings that name no item, the raw text being the
    /// entry's path when the reader kept one. The edge carries the reader's reason.
    fn unmodeled(&mut self, from: &str, unmodeled: &Unmodeled, problem: &Reason) {
        let (word, kind, via) = match unmodeled.list {
            ListName::Presets => ("preset", NodeKind::Missing, Via::Nest),
            ListName::Instructions => ("instruction", NodeKind::Missing, Via::Item),
            ListName::Skills => ("skill", NodeKind::Missing, Via::Item),
            ListName::Hooks => ("hook", NodeKind::Missing, Via::Item),
            ListName::Settings => ("settings", NodeKind::Missing, Via::Item),
            ListName::Folders => ("folder", NodeKind::Folder, Via::Folder),
        };
        let raw = problem.args["path"].as_str().unwrap_or_default().to_owned();
        let id = format!("{from}#{word}:{}:{raw}", unmodeled.index);
        let to = self.malformed(id, raw.clone(), kind);
        self.edge(
            from,
            to,
            via,
            None,
            Some(problem.clone()),
            (raw, problem.line),
        );
    }

    /// A folder entry's node and edge — not expanded and not looked at on disk; one that does not normalize is keyed
    /// by its preset, its index and its text, its edge carrying [`FOLDER_PATH_RELATIVE`] when `judge`. Answers the edge's index.
    fn folder(&mut self, from: &str, index: usize, folder: &FolderRef, judge: bool) -> usize {
        let line = Some(folder.line);
        let met = (folder.raw.clone(), line);
        match &folder.normalized {
            Ok(path) => {
                let at = NodeKey::Folder(path_key(path));
                let to = match self.at.get(&at) {
                    Some(&to) => to,
                    None => {
                        let id = path.to_string_lossy().into_owned();
                        let name = path
                            .file_name()
                            .map_or_else(|| id.clone(), |name| name.to_string_lossy().into_owned());
                        self.push(
                            at,
                            Node {
                                id,
                                kind: NodeKind::Folder,
                                name,
                                agent: None,
                                mount: None,
                                builtin: false,
                                rev: None,
                                problem: None,
                                used: false,
                            },
                        )
                    }
                };
                self.edge(from, to, Via::Folder, None, None, met)
            }
            Err(_) => {
                let at = folder.origin.map_or(index, |origin| origin.index as usize);
                let id = format!("{from}#folder:{at}:{}", folder.raw);
                let to = self.malformed(id, folder.raw.clone(), NodeKind::Folder);
                let problem = Reason {
                    code: FOLDER_PATH_RELATIVE.to_owned(),
                    args: json!({ "path": folder.raw }),
                    line,
                };
                let problem = judge.then_some(problem);
                self.edge(from, to, Via::Folder, None, problem, met)
            }
        }
    }

    /// Marks the edge closing each cycle of nested presets `preset-cycle` (module header) — the walk starts at the
    /// agents' presets in order, then every preset node by id, and never starts at, enters or leaves an unjudged one.
    fn mark_cycles(&mut self, attached: &[(AgentId, Attachments)]) {
        let index: HashMap<&str, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.as_str(), i))
            .collect();
        let mut nested: Vec<Vec<(usize, usize)>> = vec![Vec::new(); self.nodes.len()];
        let mut roots: Vec<usize> = Vec::new();
        let agents: HashSet<String> = attached.iter().map(|(id, _)| agent_node_id(*id)).collect();
        for (e, edge) in self.edges.iter().enumerate() {
            let (from, to) = (index[edge.from.as_str()], index[edge.to.as_str()]);
            let unjudged = self.unjudged.contains(&from) || self.unjudged.contains(&to);
            match edge.via {
                _ if unjudged => {}
                Via::Nest if edge.problem.is_none() => nested[from].push((e, to)),
                Via::Default | Via::Attach if agents.contains(&edge.from) => roots.push(to),
                _ => {}
            }
        }
        let mut presets: Vec<usize> = (0..self.nodes.len())
            .filter(|&i| self.nodes[i].kind == NodeKind::Preset && !self.unjudged.contains(&i))
            .collect();
        presets.sort_by(|&a, &b| self.nodes[a].id.cmp(&self.nodes[b].id));
        roots.extend(presets);
        // 0 = not reached · 1 = being walked · 2 = done.
        let mut color = vec![0u8; self.nodes.len()];
        let mut closing = Vec::new();
        for root in roots {
            if color[root] != 0 {
                continue;
            }
            color[root] = 1;
            let mut stack: Vec<(usize, usize)> = vec![(root, 0)];
            while let Some((node, next)) = stack.last_mut() {
                let Some(&(e, to)) = nested[*node].get(*next) else {
                    color[*node] = 2;
                    stack.pop();
                    continue;
                };
                *next += 1;
                match color[to] {
                    0 => {
                        color[to] = 1;
                        stack.push((to, 0));
                    }
                    1 => closing.push(e),
                    _ => {}
                }
            }
        }
        for e in closing {
            let (spelling, line) = self.met[e].clone();
            self.edges[e].problem = Some(Reason {
                code: PRESET_CYCLE.to_owned(),
                args: json!({ "path": spelling }),
                line,
            });
        }
    }

    fn finish(mut self) -> Graph {
        let index: HashMap<String, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.clone(), i))
            .collect();
        for edge in &self.edges {
            self.nodes[index[&edge.to]].used = true;
        }
        for (at, &index) in &self.at {
            if let NodeKey::Lib(key) = at {
                if let Some(tags) = self.tags.get(key) {
                    self.nodes[index].rev = Some(rev_of(tags));
                }
            }
        }
        self.nodes.sort_by(|a, b| {
            (a.kind != NodeKind::Agent, &a.id).cmp(&(b.kind != NodeKind::Agent, &b.id))
        });
        let mut unavailable = self.service.whole_tree_unavailable(self.state);
        unavailable.extend(
            self.unregistered
                .into_values()
                .map(|mount| UnavailableMount {
                    mount,
                    state: MountState::Missing {
                        why: NOT_REGISTERED.to_owned(),
                    },
                }),
        );
        unavailable.sort_by(|a, b| a.mount.cmp(&b.mount));
        Graph {
            nodes: self.nodes,
            edges: self.edges,
            unavailable,
            focus: None,
        }
    }
}

/// A short digest of the change tags `tags` (path, time, size — in path order), so a content-only edit changes it.
fn rev_of(tags: &[(String, ContentTag)]) -> String {
    let mut lines: Vec<String> = tags
        .iter()
        .map(|(path, tag)| {
            let time = tag
                .modified
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos());
            format!("{path}\0{time}\0{}\n", tag.size)
        })
        .collect();
    lines.sort();
    let mut digest = sha256_hex(lines.concat().as_bytes());
    digest.truncate(16);
    digest
}

/// The node `focus` names: the agent's, or the library-path node `item` is — by its key (a file folded into a skill
/// or hook folder, by `folded`: that folder's), or for a bare name the one node whose last name it is.
fn focus_node(
    graph: &Graph,
    folded: &HashMap<PathKey, PathKey>,
    focus: Focus<'_>,
) -> Result<usize, LibraryRefusal> {
    let item = match focus {
        Focus::Agent(id) => {
            let want = agent_node_id(id);
            return graph
                .nodes
                .iter()
                .position(|node| node.id == want)
                .ok_or_else(|| agent_not_found(id));
        }
        Focus::Item(item) => item,
    };
    let not_found = || {
        LibraryRefusal::new(
            RefusalClass::NotFound,
            NOT_FOUND,
            json!({ "path": escape_controls(item) }),
        )
    };
    // Only a library path's node has a mount: an agent, a folder entry and a spelling that names no item have none.
    let paths: Vec<(usize, LibPath)> = graph
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| node.mount.is_some())
        .filter_map(|(i, node)| Some((i, LibPath::parse(&node.id).ok()?)))
        .collect();
    if item.contains('/') {
        let want = key(&read_path(item)?);
        let find = |want: &PathKey| paths.iter().find(|(_, path)| key(path) == *want);
        return find(&want)
            .or_else(|| folded.get(&want).and_then(find))
            .map(|(i, _)| *i)
            .ok_or_else(not_found);
    }
    let want = path_key(Path::new(item));
    let named: Vec<&(usize, LibPath)> = paths
        .iter()
        .filter(|(_, path)| path_key(Path::new(path.file_name())) == want)
        .collect();
    match named.as_slice() {
        [] => Err(not_found()),
        [(i, _)] => Ok(*i),
        many => {
            let mut candidates: Vec<&str> = many.iter().map(|(_, path)| path.as_str()).collect();
            candidates.sort_unstable();
            candidates.truncate(CANDIDATES);
            Err(LibraryRefusal::new(
                RefusalClass::Conflict,
                ITEM_AMBIGUOUS,
                json!({ "name": escape_controls(item), "candidates": candidates }),
            ))
        }
    }
}

/// `graph` narrowed to the chain through node `at`: the nodes that reach it and that it reaches, and the edges on a
/// path through it — an edge from a node reaching it to one it reaches, past it, is not. `used` stays the whole
/// graph's; `focus` is that node's id.
fn chain(graph: Graph, at: usize) -> Graph {
    let index: HashMap<&str, usize> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| (node.id.as_str(), i))
        .collect();
    let ends: Vec<(usize, usize)> = graph
        .edges
        .iter()
        .map(|edge| (index[edge.from.as_str()], index[edge.to.as_str()]))
        .collect();
    let walk = |forward: bool| -> HashSet<usize> {
        let mut reached = HashSet::from([at]);
        let mut queue = VecDeque::from([at]);
        while let Some(node) = queue.pop_front() {
            for &(from, to) in &ends {
                let (here, next) = if forward { (from, to) } else { (to, from) };
                if here == node && reached.insert(next) {
                    queue.push_back(next);
                }
            }
        }
        reached
    };
    let (up, down) = (walk(false), walk(true));
    let keep_edge: Vec<bool> = ends
        .iter()
        .map(|&(from, to)| {
            (up.contains(&from) && up.contains(&to)) || (down.contains(&from) && down.contains(&to))
        })
        .collect();
    let Graph {
        nodes,
        edges,
        unavailable,
        focus: _,
    } = graph;
    let focus = Some(nodes[at].id.clone());
    Graph {
        nodes: nodes
            .into_iter()
            .enumerate()
            .filter(|(i, _)| up.contains(i) || down.contains(i))
            .map(|(_, node)| node)
            .collect(),
        edges: edges
            .into_iter()
            .zip(keep_edge)
            .filter(|(_, keep)| *keep)
            .map(|(edge, _)| edge)
            .collect(),
        unavailable,
        focus,
    }
}
