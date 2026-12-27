//! Handlers of the `preset.*` commands (`preset.harnessTags` is answered in `table.rs`) and the refusal of an entry that
//! carries its tag under the old key. A refusal's code = `refusals.rs`, why a folder loses one layer of quotes and nothing
//! else = `library_verbs.rs` `verb_add_mount`, what the port counts on (no harness with folders) = `port.rs`.
//! What an answer is made of (no second body, nothing read back) = head of `library_commands.rs`.
// ADR-0384

use engram_dashboard_base::path::unquote;
use engram_dashboard_command::CommandError;
use serde_json::Value;

use super::port::{
    LibraryCommandHost, PortClass, PresetCandidates, PresetDraftInput, PresetEntries, PresetSection,
};
use super::refusals::{coded_error, refusal_error};
use crate::commands::{
    reject_blanks, Blank, PresetAddArgs, PresetAddOk, PresetCheckArgs, PresetCheckCandidates,
    PresetCheckOk, PresetGetArgs, PresetGetOk, PresetPreviewFolderArgs, PresetPreviewFolderOk,
    PresetRemoveArgs, PresetRemoveOk, PresetReorderArgs, PresetReorderOk, PresetSaveArgs,
    PresetSaveOk, PresetSetHarnessArgs, PresetSetHarnessOk,
};
use crate::launch::{escape_controls, Reason};

pub(super) fn verb_preset_get(
    library: &dyn LibraryCommandHost,
    args: PresetGetArgs,
) -> Result<PresetGetOk, CommandError> {
    reject_blanks(&[("path", Some(args.path.as_str()), Blank::NeedsValue)])?;
    library
        .preset_get(&args.path)
        .map(PresetGetOk::from)
        .map_err(|refusal| refusal_error("preset.get", refusal))
}

pub(super) fn verb_preset_check(
    library: &dyn LibraryCommandHost,
    args: PresetCheckArgs,
) -> Result<PresetCheckOk, CommandError> {
    reject_blanks(&[("path", Some(args.path.as_str()), Blank::NeedsValue)])?;
    let candidates = args.candidates.map(check_candidates).transpose()?;
    let draft = PresetDraftInput {
        presets: args.presets,
        instructions: args.instructions,
        skills: args.skills,
        hooks: args.hooks,
        settings: args.settings,
        folders: args.folders.map(unquoted),
    };
    library
        .preset_check(&args.path, &draft, candidates.as_ref())
        .map_err(|refusal| refusal_error("preset.check", refusal))
}

/// The most `preset.check` `candidates.paths` a call may name — the shell's cap on a library selection (`MAX_PATHS`,
/// src-tauri/src/layout/library_view.rs), which is what ⇐ sends; each path costs a full resolution under the library read lock.
// ADR-0524 d5
const MAX_CANDIDATE_PATHS: usize = 512;

/// `preset.check`'s `candidates`: exactly one of `section` (`presets` · `skills`) and `paths` (at most
/// [`MAX_CANDIDATE_PATHS`]).
// ADR-0524 d5
fn check_candidates(given: PresetCheckCandidates) -> Result<PresetCandidates, CommandError> {
    match (given.section, given.paths) {
        (Some(word), None) => match PresetSection::parse(&word) {
            Some(section @ (PresetSection::Presets | PresetSection::Skills)) => {
                Ok(PresetCandidates::Section(section))
            }
            _ => Err(CommandError::invalid_argument(format!(
                "preset.check: candidates.section {:?} is not presets or skills",
                escape_controls(&word)
            ))),
        },
        (None, Some(paths)) if paths.len() > MAX_CANDIDATE_PATHS => {
            Err(CommandError::invalid_argument(format!(
                "preset.check: candidates.paths holds {} paths, more than {MAX_CANDIDATE_PATHS}",
                paths.len()
            )))
        }
        (None, Some(paths)) => Ok(PresetCandidates::Paths(paths)),
        _ => Err(CommandError::invalid_argument(
            "preset.check: candidates takes one of section and paths",
        )),
    }
}

pub(super) fn verb_preset_add(
    library: &dyn LibraryCommandHost,
    args: PresetAddArgs,
) -> Result<PresetAddOk, CommandError> {
    let (harness, after) = (args.harness.as_deref(), args.after.as_deref());
    reject_blanks(&[
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
        ("harness", harness, Blank::OrOmit),
        ("after", after, Blank::OrOmit),
    ])?;
    let entries = items_or_folders("preset.add", args.items, args.folders)?;
    if matches!(entries, PresetEntries::Folders(_)) && harness.is_some() {
        return Err(CommandError::invalid_argument(
            "preset.add: `harness` goes with `items` only — a folder entry has no harness; omit it",
        ));
    }
    // ADR-0386: the anchor of a folder add is a folder spelling too — quoted, it would match no listed folder and the
    //   folders would land at the end with no word said.
    let after = match entries {
        PresetEntries::Folders(_) => after.map(unquote),
        PresetEntries::Items(_) => after,
    };
    library
        .preset_add(&args.path, &entries, harness, after, args.root_generation)
        .map_err(|refusal| refusal_error("preset.add", refusal))
}

pub(super) fn verb_preset_remove(
    library: &dyn LibraryCommandHost,
    args: PresetRemoveArgs,
) -> Result<PresetRemoveOk, CommandError> {
    reject_blanks(&[("path", Some(args.path.as_str()), Blank::NeedsValue)])?;
    let entries = items_or_folders("preset.remove", args.items, args.folders)?;
    library
        .preset_remove(&args.path, &entries, args.root_generation)
        .map(PresetRemoveOk::from)
        .map_err(|refusal| refusal_error("preset.remove", refusal))
}

pub(super) fn verb_preset_reorder(
    library: &dyn LibraryCommandHost,
    args: PresetReorderArgs,
) -> Result<PresetReorderOk, CommandError> {
    reject_blanks(&[
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
        ("base_rev", Some(args.base_rev.as_str()), Blank::NeedsValue),
    ])?;
    // ADR-0400 decision 22: a plain string in the declaration, so the word is checked here.
    let Some(section) = PresetSection::parse(&args.section) else {
        let words: Vec<&str> = PresetSection::ALL.iter().map(|s| s.word()).collect();
        return Err(CommandError::invalid_argument(format!(
            "preset.reorder: section {:?} is not one of {}",
            escape_controls(&args.section),
            words.join(", ")
        )));
    };
    let order = match section {
        PresetSection::Folders => unquoted(args.order),
        _ => args.order,
    };
    library
        .preset_reorder(
            &args.path,
            section,
            &order,
            &args.base_rev,
            args.root_generation,
        )
        .map(PresetReorderOk::from)
        .map_err(|refusal| refusal_error("preset.reorder", refusal))
}

pub(super) fn verb_preset_set_harness(
    library: &dyn LibraryCommandHost,
    args: PresetSetHarnessArgs,
) -> Result<PresetSetHarnessOk, CommandError> {
    let harness = args.harness.as_deref();
    reject_blanks(&[
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
        ("harness", harness, Blank::OrOmit),
    ])?;
    library
        .preset_set_harness(&args.path, &args.items, harness, args.root_generation)
        .map_err(|refusal| refusal_error("preset.setHarness", refusal))
}

pub(super) fn verb_preset_save(
    library: &dyn LibraryCommandHost,
    args: PresetSaveArgs,
) -> Result<PresetSaveOk, CommandError> {
    let base_rev = args.base_rev.as_deref();
    reject_blanks(&[
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
        ("base_rev", base_rev, Blank::OrOmit),
    ])?;
    let draft = PresetDraftInput {
        presets: args.presets,
        instructions: args.instructions,
        skills: args.skills,
        hooks: args.hooks,
        settings: args.settings,
        folders: args.folders.map(unquoted),
    };
    library
        .preset_save(&args.path, &draft, base_rev, args.root_generation)
        .map(PresetSaveOk::from)
        .map_err(|refusal| refusal_error("preset.save", refusal))
}

pub(super) fn verb_preview_folder(
    library: &dyn LibraryCommandHost,
    args: PresetPreviewFolderArgs,
) -> Result<PresetPreviewFolderOk, CommandError> {
    let harness = args.harness.as_deref();
    reject_blanks(&[
        ("folder", Some(args.folder.as_str()), Blank::NeedsValue),
        ("harness", harness, Blank::OrOmit),
    ])?;
    library
        .preview_folder(unquote(&args.folder), harness, args.mode.map(Into::into))
        .map_err(|refusal| refusal_error("preset.previewFolder", refusal))
}

/// Folder spellings with one layer of quotes off and nothing else, as `library.addMount` takes its path — an absolute
/// folder pasted from a shell often comes quoted, and a quoted spelling would match no listed folder (a remove would
/// answer success with the folder still listed). Library item spellings are never unquoted.
fn unquoted(folders: Vec<String>) -> Vec<String> {
    folders
        .into_iter()
        .map(|folder| unquote(&folder).to_owned())
        .collect()
}

/// Exactly one of `items` and `folders` — both or neither is an argument error the handler raises itself (no args,
/// like [`reject_blanks`]).
fn items_or_folders(
    command: &str,
    items: Option<Vec<String>>,
    folders: Option<Vec<String>>,
) -> Result<PresetEntries, CommandError> {
    match (items, folders) {
        (Some(items), None) => Ok(PresetEntries::Items(items)),
        (None, Some(folders)) => Ok(PresetEntries::Folders(unquoted(folders))),
        (Some(_), Some(_)) => Err(CommandError::invalid_argument(format!(
            "{command}: give `items` or `folders`, not both — make one call for each"
        ))),
        (None, None) => Err(CommandError::invalid_argument(format!(
            "{command}: give `items` (library paths) or `folders` (absolute folders)"
        ))),
    }
}

/// A preset entry that carries the tag under its old key `backend` (ADR-0448) — `args {list, index, key, fix}`: the
/// preset file's line problem, and the refusal of a `preset.save` / `preset.check` entry ([`EntryArgs`]).
pub const TAG_KEY_RENAMED: &str = "tag-key-renamed";

/// The `fix` of a [`TAG_KEY_RENAMED`] — rename the key in a list that takes a tag, else remove it.
pub fn tag_key_fix(takes_tags: bool) -> &'static str {
    match takes_tags {
        true => "rename the key to harness",
        false => "remove the key — this list takes no tag",
    }
}

/// The entry lists of `preset.save` / `preset.check` and whether each takes a tag. Twin of the asset library's
/// `ListName::takes_tags` (that crate depends on this one) — a test there checks the two agree.
pub const ENTRY_LISTS: [(&str, bool); 5] = [
    ("presets", false),
    ("instructions", true),
    ("skills", true),
    ("hooks", true),
    ("settings", false),
];

/// A `preset.save` / `preset.check` call's arguments plus the first entry that carries the tag under its old key
/// `backend`, read from the raw arguments. The bus ignores fields it does not declare, so without this such an entry
/// would be saved untagged and load into every harness (ADR-0448).
pub(super) struct EntryArgs<A> {
    args: A,
    old_tag_key: Option<Reason>,
}

impl<'de, A: serde::de::DeserializeOwned> serde::Deserialize<'de> for EntryArgs<A> {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let raw = Value::deserialize(de)?;
        let old_tag_key = ENTRY_LISTS.iter().find_map(|&(list, takes_tags)| {
            let index = raw
                .get(list)?
                .as_array()?
                .iter()
                .position(|entry| entry.get("backend").is_some())?;
            Some(Reason {
                code: TAG_KEY_RENAMED.to_owned(),
                args: serde_json::json!({
                    "list": list, "index": index, "key": "backend", "fix": tag_key_fix(takes_tags),
                }),
                line: None,
            })
        });
        let args = serde_json::from_value(raw).map_err(serde::de::Error::custom)?;
        Ok(Self { args, old_tag_key })
    }
}

/// The refusal of an [`EntryArgs`] entry carrying the old tag key — nothing is judged or saved.
pub(super) fn refuse_old_tag_key<A>(
    command: &str,
    entry_args: EntryArgs<A>,
) -> Result<A, CommandError> {
    match entry_args.old_tag_key {
        Some(reason) => Err(coded_error(
            command,
            PortClass::InvalidArgument,
            &reason,
            false,
        )),
        None => Ok(entry_args.args),
    }
}
