//! Handlers of the `library.*` commands on the mounts, the folders and the list, an item's detail, the reference graph,
//! a new folder or file and a relink. The agents named in an answer = `answers.rs`, a refusal's code = `refusals.rs`.
//! What an answer is made of (no second body, nothing read back) = head of `library_commands.rs`.
// ADR-0384

use std::collections::{HashMap, HashSet};

use engram_dashboard_base::path::unquote;
use engram_dashboard_command::CommandError;
use serde_json::Value;

use super::answers::agent_refs;
use super::port::{agent_node_id, GraphFocus, LibraryCommandHost, ReferenceGraphPortView};
use super::refusals::refusal_error;
use crate::commands::{
    reject_blanks, resolve_in, AgentCommandHost, AgentRosterRow, Blank, GraphNodeKind,
    LibraryAddMountArgs, LibraryAddMountOk, LibraryFoldersOk, LibraryListArgs, LibraryListOk,
    LibraryNewFileArgs, LibraryNewFileOk, LibraryNewFolderArgs, LibraryNewFolderOk,
    LibraryReadArgs, LibraryReadOk, LibraryReferenceGraphArgs, LibraryReferenceGraphOk,
    LibraryRefreshArgs, LibraryRefreshOk, LibraryRelinkArgs, LibraryRelinkOk,
    LibraryRelocateMountArgs, LibraryRelocateMountOk, LibraryRemoveMountArgs, LibraryRemoveMountOk,
    LibraryRenameMountArgs, LibraryRenameMountOk, LibrarySkillMemberArgs, LibrarySkillMemberOk,
    LibrarySkillMembersArgs, LibrarySkillMembersOk, LibraryStatusOk,
};
use crate::types::AgentId;

pub(super) fn verb_status(
    library: &dyn LibraryCommandHost,
) -> Result<LibraryStatusOk, CommandError> {
    library
        .status()
        .map_err(|refusal| refusal_error("library.status", refusal))
}

pub(super) fn verb_add_mount(
    library: &dyn LibraryCommandHost,
    args: LibraryAddMountArgs,
) -> Result<LibraryAddMountOk, CommandError> {
    reject_blanks(&[
        ("name", Some(args.name.as_str()), Blank::NeedsValue),
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
    ])?;
    // One layer of quotes off the path and nothing else: the host's folder reader takes `\`, and `\` → `/` would turn a
    //   verbatim folder (`\\?\D:\lib`, as `library.status` can answer it) into a UNC server named `?`.
    library
        .add_mount(
            &args.name,
            unquote(&args.path),
            args.create.unwrap_or(false),
        )
        .map_err(|refusal| refusal_error("library.addMount", refusal))
}

pub(super) fn verb_remove_mount(
    library: &dyn LibraryCommandHost,
    args: LibraryRemoveMountArgs,
) -> Result<LibraryRemoveMountOk, CommandError> {
    reject_blanks(&[("mount", Some(args.mount.as_str()), Blank::NeedsValue)])?;
    library
        .remove_mount(&args.mount)
        .map_err(|refusal| refusal_error("library.removeMount", refusal))
}

pub(super) fn verb_relocate_mount(
    library: &dyn LibraryCommandHost,
    args: LibraryRelocateMountArgs,
) -> Result<LibraryRelocateMountOk, CommandError> {
    reject_blanks(&[
        ("mount", Some(args.mount.as_str()), Blank::NeedsValue),
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
    ])?;
    // The path's quotes: as `verb_add_mount`.
    library
        .relocate_mount(
            &args.mount,
            unquote(&args.path),
            args.create.unwrap_or(false),
        )
        .map(LibraryRelocateMountOk::from)
        .map_err(|refusal| refusal_error("library.relocateMount", refusal))
}

pub(super) fn verb_rename_mount(
    library: &dyn LibraryCommandHost,
    args: LibraryRenameMountArgs,
) -> Result<LibraryRenameMountOk, CommandError> {
    reject_blanks(&[
        ("mount", Some(args.mount.as_str()), Blank::NeedsValue),
        ("to", Some(args.to.as_str()), Blank::NeedsValue),
    ])?;
    library
        .rename_mount(
            &args.mount,
            &args.to,
            args.yes.unwrap_or(false),
            args.root_generation,
            args.plan_digest.as_deref(),
        )
        .map_err(|refusal| refusal_error("library.renameMount", refusal))
}

pub(super) fn verb_folders(
    library: &dyn LibraryCommandHost,
) -> Result<LibraryFoldersOk, CommandError> {
    library
        .folders()
        .map_err(|refusal| refusal_error("library.folders", refusal))
}

pub(super) fn verb_refresh(
    library: &dyn LibraryCommandHost,
    args: LibraryRefreshArgs,
) -> Result<LibraryRefreshOk, CommandError> {
    let folder = args.folder.as_deref();
    reject_blanks(&[("folder", folder, Blank::OrOmit)])?;
    library
        .refresh(folder)
        .map_err(|refusal| refusal_error("library.refresh", refusal))
}

pub(super) fn verb_list(
    library: &dyn LibraryCommandHost,
    args: LibraryListArgs,
) -> Result<LibraryListOk, CommandError> {
    let (folder, query) = (args.folder.as_deref(), args.query.as_deref());
    reject_blanks(&[
        ("folder", folder, Blank::OrOmit),
        ("query", query, Blank::OrOmit),
    ])?;
    library
        .list(folder, query, args.kinds.as_deref().unwrap_or_default())
        .map_err(|refusal| refusal_error("library.list", refusal))
}

pub(super) fn verb_read(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: LibraryReadArgs,
) -> Result<LibraryReadOk, CommandError> {
    reject_blanks(&[("path", Some(args.path.as_str()), Blank::NeedsValue)])?;
    let view = library
        .read(&args.path, args.text.unwrap_or(false))
        .map_err(|refusal| refusal_error("library.read", refusal))?;
    // One roster read names both lists, so one agent never shows under two names in one answer.
    let roster = host.roster();
    Ok(LibraryReadOk {
        row: view.row,
        absolute: view.absolute,
        presets_direct: view.presets_direct,
        presets_indirect: view.presets_indirect,
        agents_direct: agent_refs(&roster, view.agents_direct),
        agents_indirect: agent_refs(&roster, view.agents_indirect),
        new_agent_preset: view.new_agent_preset,
        excerpt: view.excerpt,
        settings_fields: view.settings_fields,
        text: view.text,
        open: view.open,
    })
}

// ADR-0492 decision 6
pub(super) fn verb_skill_members(
    library: &dyn LibraryCommandHost,
    args: LibrarySkillMembersArgs,
) -> Result<LibrarySkillMembersOk, CommandError> {
    // No blank check on `cursor`: a cursor the listing answered may be a name of white space only (a no-break space),
    //   which the body's own cursor parser takes.
    reject_blanks(&[("folder", Some(args.folder.as_str()), Blank::NeedsValue)])?;
    library
        .skill_members(&args.folder, args.cursor.as_deref())
        .map_err(|refusal| refusal_error("library.skillMembers", refusal))
}

// ADR-0492 decisions 2 and 6
pub(super) fn verb_skill_member(
    library: &dyn LibraryCommandHost,
    args: LibrarySkillMemberArgs,
) -> Result<LibrarySkillMemberOk, CommandError> {
    reject_blanks(&[
        ("folder", Some(args.folder.as_str()), Blank::NeedsValue),
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
    ])?;
    library
        .skill_member(&args.folder, &args.path)
        .map_err(|refusal| refusal_error("library.skillMember", refusal))
}

/// `library.referenceGraph`: one roster read resolves `target` (the `agent.spawn` resolver's rule — the daemon owns
/// `library.*` and answers it before any relay, so no `#[agent_ref]`), hands the port its ids and names the agent
/// nodes; the reply leaves out every field at its default.
// ADR-0386
// ADR-0427
pub(super) fn verb_reference_graph(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: LibraryReferenceGraphArgs,
) -> Result<Value, CommandError> {
    let (target, item) = (args.target.as_deref(), args.item.as_deref());
    reject_blanks(&[
        ("target", target, Blank::OrOmit),
        ("item", item, Blank::OrOmit),
    ])?;
    let roster = host.roster();
    let focus = match (target, item) {
        (Some(_), Some(_)) => return Err(CommandError::invalid_argument(
            "library.referenceGraph: give `target` or `item`, not both — make one call for each",
        )),
        (Some(target), None) => Some(GraphFocus::Agent(resolve_in(&roster, target)?.id)),
        (None, Some(item)) => Some(GraphFocus::Item(item)),
        (None, None) => None,
    };
    let ids: Vec<AgentId> = roster.iter().map(|row| row.id).collect();
    let view = library
        .reference_graph(focus, &ids)
        .map_err(|refusal| refusal_error("library.referenceGraph", refusal))?;
    without_defaults(named_graph(&roster, view))
}

/// The port's graph with each agent node named from `roster` — the read whose ids the port was handed; an agent node
/// it does not hold has no name to give and is left out with its edges, as [`agent_refs`] drops an id.
// ADR-0386
// ADR-0427
fn named_graph(roster: &[AgentRosterRow], view: ReferenceGraphPortView) -> LibraryReferenceGraphOk {
    let names: HashMap<String, &str> = roster
        .iter()
        .map(|row| (agent_node_id(row.id), row.canonical_name.as_str()))
        .collect();
    let mut gone = HashSet::new();
    let nodes = view
        .nodes
        .into_iter()
        .filter_map(|mut node| {
            if node.kind != GraphNodeKind::Agent {
                return Some(node);
            }
            match names.get(&node.id) {
                Some(name) => {
                    node.name = (*name).to_owned();
                    Some(node)
                }
                None => {
                    gone.insert(node.id);
                    None
                }
            }
        })
        .collect();
    let edges = view
        .edges
        .into_iter()
        .filter(|edge| !gone.contains(&edge.from))
        .collect();
    LibraryReferenceGraphOk {
        nodes,
        edges,
        unavailable: (!view.unavailable.is_empty()).then_some(view.unavailable),
        focus: view.focus,
    }
}

/// The reply with every field at its default left out: `null` keys of the reply, of each node and edge and of each
/// `problem` (whose `args` is carried as built). `builtin`, `used` and `unavailable` are declared optional, so
/// `false` and empty are `null` here too — a large graph stays small for the LLM reading it (ADR-0427).
fn without_defaults(answer: LibraryReferenceGraphOk) -> Result<Value, CommandError> {
    fn drop_nulls(object: &mut Value) {
        if let Value::Object(map) = object {
            map.retain(|_, value| !value.is_null());
        }
    }
    let mut reply = serde_json::to_value(answer).map_err(|e| {
        CommandError::internal(format!(
            "library.referenceGraph: the reply did not serialize: {e}"
        ))
    })?;
    drop_nulls(&mut reply);
    for list in ["nodes", "edges"] {
        if let Some(Value::Array(rows)) = reply.get_mut(list) {
            for row in rows {
                drop_nulls(row);
                if let Some(problem) = row.get_mut("problem") {
                    drop_nulls(problem);
                }
            }
        }
    }
    Ok(reply)
}

pub(super) fn verb_new_folder(
    library: &dyn LibraryCommandHost,
    args: LibraryNewFolderArgs,
) -> Result<LibraryNewFolderOk, CommandError> {
    let parent = args.parent.as_deref();
    reject_blanks(&[
        ("parent", parent, Blank::OrOmit),
        ("name", Some(args.name.as_str()), Blank::NeedsValue),
    ])?;
    library
        .new_folder(parent, &args.name, args.root_generation)
        .map(|path| LibraryNewFolderOk { path })
        .map_err(|refusal| refusal_error("library.newFolder", refusal))
}

pub(super) fn verb_new_file(
    library: &dyn LibraryCommandHost,
    args: LibraryNewFileArgs,
) -> Result<LibraryNewFileOk, CommandError> {
    let folder = args.folder.as_deref();
    reject_blanks(&[
        ("folder", folder, Blank::OrOmit),
        ("name", Some(args.name.as_str()), Blank::NeedsValue),
    ])?;
    library
        .new_file(folder, &args.name, args.kind, args.root_generation)
        .map(|path| LibraryNewFileOk { path })
        .map_err(|refusal| refusal_error("library.newFile", refusal))
}

pub(super) fn verb_relink(
    library: &dyn LibraryCommandHost,
    args: LibraryRelinkArgs,
) -> Result<LibraryRelinkOk, CommandError> {
    reject_blanks(&[
        ("from", Some(args.from.as_str()), Blank::NeedsValue),
        ("to", Some(args.to.as_str()), Blank::NeedsValue),
    ])?;
    library
        .relink(&args.from, &args.to, args.root_generation)
        .map_err(|refusal| refusal_error("library.relink", refusal))
}
