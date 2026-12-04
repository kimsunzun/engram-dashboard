//! The settings view of a plugin harness ([`SettingsView`]): each method answers from the guest's `settings-*` export when
//! the guest overrides it, else the host default of a manifest-only harness — only the built-in priming, no skills or
//! hooks, nothing read from a folder, no skill roots, no command-line budget (ADR-0367's third-harness path).
//!
//! **Folder listings**: a `settings-*` call makes no file import — the host reads the folder before the call
//! ([`folder_listing`]) and passes it as an argument. The whole serialized `folder-listing` record (entries, paths, texts,
//! error strings) is capped at [`FOLDER_LISTING_CAP_BYTES`] per call, so copying it into guest memory stays a bounded
//! part of the call; what the cap leaves out is named in the answer ([`FOLDER_LISTING_PARTIAL`]).
//!
//! **Not passed**: the profile env of [`NativePlaces`] is a lookup, not a list, so `native-places.profile-env` goes empty
//! and the guest reads a name it needs with the `env-var` import (the daemon's env).
// ADR-0367
// ADR-0438
// ADR-0441

use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use engram_dashboard_agent::backend::settings_check::{
    CommandLine, FolderEntry, FolderLoadSet, FolderUnsure, FrontMatterParser, InstructionLoad,
    ModeLoads, NativePlaces, NativeSkillRoots, NoticeCodes, SkillFormat, UnsureWhy,
};
use engram_dashboard_agent::backend::{CallCtx, HarnessCallError, SettingsView};
use engram_dashboard_agent::launch::{Notice, Reason};
use engram_dashboard_agent::profile::AgentOutputFormat;
use engram_dashboard_agent_harness_api as api;
use serde_json::Value;

use crate::agent_impl::{answered, malformed};
use crate::convert::{self, launch_mode};
use crate::harness::{GuestAnswer, PluginHarness};
use crate::secret::GuestBound;

/// The cap of one serialized folder listing handed to a guest call.
pub const FOLDER_LISTING_CAP_BYTES: usize = 8 * 1024 * 1024;

/// The text the cap puts in place of a file text it could not pass, and the `unsure` reason of an entry it left out.
pub const FOLDER_LISTING_PARTIAL: &str =
    "not passed: the folder listing is over the 8 MiB cap of one guest call";

/// What one listed record costs beyond its strings (lengths, tags) — an upper bound of the canonical ABI's share.
const RECORD_OVERHEAD: usize = 16;

/// The host default of [`SettingsView::loads`].
const DEFAULT_LOADS: ModeLoads = ModeLoads {
    instructions: InstructionLoad::BuiltinPrimingOnly,
    skills: false,
    hooks: false,
};

pub struct PluginSettingsView {
    harness: PluginHarness,
}

impl PluginSettingsView {
    pub(crate) fn new(harness: PluginHarness) -> Self {
        Self { harness }
    }

    /// The guest's answer of `export` after the secret check of `inputs`; `Ok(None)` = not overridden (the default applies).
    fn guest<T>(
        &self,
        export: &str,
        inputs: &[&dyn GuestBound],
        ctx: &CallCtx,
        call: impl FnOnce(&PluginHarness, Instant) -> GuestAnswer<T>,
    ) -> Result<Option<T>, HarnessCallError> {
        if !self.harness.overrides(export) {
            return Ok(None);
        }
        self.harness.bearers().check(export, inputs)?;
        answered(export, call(&self.harness, ctx.deadline())).map(Some)
    }

    fn load_set(
        &self,
        export: &str,
        entries: &[FolderEntry],
        read: &dyn Fn(&Path) -> std::io::Result<String>,
        ctx: &CallCtx,
        call: impl FnOnce(
            &PluginHarness,
            api::FolderListing,
            Instant,
        ) -> GuestAnswer<api::FolderLoadSet>,
    ) -> Result<FolderLoadSet, HarnessCallError> {
        if !self.harness.overrides(export) {
            return Ok(FolderLoadSet::default());
        }
        let Listing { listing, left_out } = folder_listing(entries, read);
        self.harness.bearers().check(export, &[&listing])?;
        let set = answered(export, call(&self.harness, listing, ctx.deadline()))?;
        let mut set = convert::folder_load_set(set).map_err(|why| malformed(export, why))?;
        set.unsure
            .extend(left_out.into_iter().map(|path| FolderUnsure {
                path,
                kind: None,
                why: UnsureWhy::Unreadable(FOLDER_LISTING_PARTIAL.to_owned()),
            }));
        Ok(set)
    }
}

/// A listing ready for a guest call, and the entries the cap left out.
pub(crate) struct Listing {
    pub(crate) listing: api::FolderListing,
    pub(crate) left_out: Vec<PathBuf>,
}

/// The folder as the guest gets it, within [`FOLDER_LISTING_CAP_BYTES`] for the whole record. Entries come first, each
///   file entry with room kept for its text record, so every passed file has a text: its text when it fits, else
///   [`FOLDER_LISTING_PARTIAL`] (a file is not read once no text can fit). An entry that does not fit is left out, and so
///   is one whose path is not Unicode. Paths go to the guest with `/` between their names.
pub(crate) fn folder_listing(
    entries: &[FolderEntry],
    read: &dyn Fn(&Path) -> std::io::Result<String>,
) -> Listing {
    let partial_text = |path: &str| RECORD_OVERHEAD + path.len() + FOLDER_LISTING_PARTIAL.len();
    let mut used = 0;
    let mut passed = Vec::new();
    let mut files = Vec::new();
    let mut left_out = Vec::new();
    for entry in entries {
        let (path, file) = match entry {
            FolderEntry::File(path) => (path, true),
            FolderEntry::UnenteredLink(path) => (path, false),
        };
        let Some(text_path) = slash_path(path) else {
            left_out.push(path.clone());
            continue;
        };
        let need =
            RECORD_OVERHEAD + text_path.len() + if file { partial_text(&text_path) } else { 0 };
        if used + need > FOLDER_LISTING_CAP_BYTES {
            left_out.push(path.clone());
            continue;
        }
        used += need;
        if file {
            passed.push(api::FolderEntry::File(text_path.clone()));
            files.push((path, text_path));
        } else {
            passed.push(api::FolderEntry::UnenteredLink(text_path));
        }
    }
    let mut texts = Vec::with_capacity(files.len());
    for (path, text_path) in files {
        let room = FOLDER_LISTING_CAP_BYTES - used + partial_text(&text_path);
        let fixed = RECORD_OVERHEAD + text_path.len();
        let text = if room > fixed {
            let read = read(path).map_err(|e| e.to_string());
            let cost = fixed + read.as_ref().map_or_else(String::len, String::len);
            if cost <= room {
                used = used + cost - partial_text(&text_path);
                read
            } else {
                Err(FOLDER_LISTING_PARTIAL.to_owned())
            }
        } else {
            Err(FOLDER_LISTING_PARTIAL.to_owned())
        };
        texts.push(api::FileText {
            path: text_path,
            text,
        });
    }
    Listing {
        listing: api::FolderListing {
            entries: passed,
            texts,
        },
        left_out,
    }
}

/// `path`'s names joined by `/`; `None` = a name that is not Unicode or a component that is not a plain name.
fn slash_path(path: &Path) -> Option<String> {
    let names = path
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(names.join("/"))
}

/// A path as guest text; a path that is not UTF-8 is refused, never converted lossily (it would name another file).
fn guest_path(export: &str, path: &Path) -> Result<String, HarnessCallError> {
    convert::utf8(path).map_err(|why| HarnessCallError::Refused(format!("{export}: {why}")))
}

fn reason(export: &str, reason: api::Reason) -> Result<Reason, HarnessCallError> {
    convert::reason_from_api(reason).map_err(|why| malformed(export, why))
}

impl SettingsView for PluginSettingsView {
    fn backend(&self) -> &str {
        self.harness.id()
    }

    fn loads(&self, mode: AgentOutputFormat, ctx: &CallCtx) -> Result<ModeLoads, HarnessCallError> {
        let answer = self.guest("settings-loads", &[], ctx, |h, deadline| {
            h.settings_loads(launch_mode(mode), deadline)
        })?;
        Ok(answer.map_or(DEFAULT_LOADS, convert::mode_loads))
    }

    fn accepts_skill_name(
        &self,
        name: &str,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<bool, HarnessCallError> {
        let answer = self.guest(
            "settings-accepts-skill-name",
            &[&name],
            ctx,
            |h, deadline| {
                h.settings_accepts_skill_name(name.to_owned(), launch_mode(mode), deadline)
            },
        )?;
        Ok(answer.unwrap_or(true))
    }

    fn folder_entry_blocks(&self, folder: &Path, ctx: &CallCtx) -> Result<bool, HarnessCallError> {
        let folder = guest_path("settings-folder-entry-blocks", folder)?;
        let answer = self.guest(
            "settings-folder-entry-blocks",
            &[&folder],
            ctx,
            |h, deadline| h.settings_folder_entry_blocks(folder.clone(), deadline),
        )?;
        Ok(answer.unwrap_or(false))
    }

    fn working_folder_blocks(
        &self,
        cwd: &Path,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<Option<Reason>, HarnessCallError> {
        let export = "settings-working-folder-blocks";
        let cwd = guest_path(export, cwd)?;
        let answer = self.guest(export, &[&cwd], ctx, |h, deadline| {
            h.settings_working_folder_blocks(cwd.clone(), launch_mode(mode), deadline)
        })?;
        answer.flatten().map(|r| reason(export, r)).transpose()
    }

    fn notice_codes(
        &self,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<NoticeCodes, HarnessCallError> {
        let export = "settings-notice-codes";
        let answer = self.guest(export, &[], ctx, |h, deadline| {
            h.settings_notice_codes(launch_mode(mode), deadline)
        })?;
        answer
            .map(|codes| convert::notice_codes(codes).map_err(|why| malformed(export, why)))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn folder_listing_at_launch(
        &self,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<bool, HarnessCallError> {
        let answer = self.guest(
            "settings-folder-listing-at-launch",
            &[],
            ctx,
            |h, deadline| h.settings_folder_listing_at_launch(launch_mode(mode), deadline),
        )?;
        Ok(answer.unwrap_or(false))
    }

    fn folder_load_set(
        &self,
        entries: &[FolderEntry],
        read: &dyn Fn(&Path) -> std::io::Result<String>,
        _parser: &dyn FrontMatterParser,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<FolderLoadSet, HarnessCallError> {
        self.load_set(
            "settings-folder-load-set",
            entries,
            read,
            ctx,
            |h, listing, deadline| h.settings_folder_load_set(listing, launch_mode(mode), deadline),
        )
    }

    fn skill_format(
        &self,
        file_name: &str,
        folder_name: &str,
        text: &str,
        _parser: &dyn FrontMatterParser,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<SkillFormat, HarnessCallError> {
        let export = "settings-skill-format";
        let answer = self.guest(
            export,
            &[&file_name, &folder_name, &text],
            ctx,
            |h, deadline| {
                h.settings_skill_format(
                    file_name.to_owned(),
                    folder_name.to_owned(),
                    text.to_owned(),
                    launch_mode(mode),
                    deadline,
                )
            },
        )?;
        answer
            .map(|format| convert::skill_format(format).map_err(|why| malformed(export, why)))
            .transpose()
            .map(|format| format.unwrap_or(SkillFormat::NotChecked))
    }

    fn command_line_args(
        &self,
        raw: &Value,
        ctx: &CallCtx,
    ) -> Result<Result<Vec<String>, Reason>, HarnessCallError> {
        let export = "settings-command-line-args";
        let raw_json = raw.to_string();
        let answer = self.guest(export, &[&raw_json], ctx, |h, deadline| {
            h.settings_command_line_args(raw_json.clone(), deadline)
        })?;
        match answer {
            None => Ok(Ok(Vec::new())),
            Some(Ok(args)) => Ok(Ok(args)),
            Some(Err(refusal)) => Ok(Err(reason(export, refusal)?)),
        }
    }

    fn command_line_fits(
        &self,
        line: &CommandLine<'_>,
        ctx: &CallCtx,
    ) -> Result<Result<Vec<Notice>, Reason>, HarnessCallError> {
        let export = "settings-command-line-fits";
        let line = convert::command_line(line)
            .map_err(|why| HarnessCallError::Refused(format!("{export}: {why}")))?;
        let answer = self.guest(export, &[&line], ctx, |h, deadline| {
            h.settings_command_line_fits(line.clone(), deadline)
        })?;
        match answer {
            None => Ok(Ok(Vec::new())),
            Some(Ok(notices)) => Ok(Ok(notices
                .into_iter()
                .map(|notice| reason(export, notice))
                .collect::<Result<_, _>>()?)),
            Some(Err(refusal)) => Ok(Err(reason(export, refusal)?)),
        }
    }

    fn instructions_append(
        &self,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<bool, HarnessCallError> {
        let answer = self.guest("settings-instructions-append", &[], ctx, |h, deadline| {
            h.settings_instructions_append(launch_mode(mode), deadline)
        })?;
        Ok(answer.unwrap_or(false))
    }

    fn native_skill_roots(
        &self,
        places: &NativePlaces<'_>,
        mode: AgentOutputFormat,
        ctx: &CallCtx,
    ) -> Result<NativeSkillRoots, HarnessCallError> {
        let places = api::NativePlaces {
            home: guest_path("settings-native-skill-roots", places.home)?,
            cwd: guest_path("settings-native-skill-roots", places.cwd)?,
            profile_env: Vec::new(),
        };
        let answer = self.guest(
            "settings-native-skill-roots",
            &[&places],
            ctx,
            |h, deadline| {
                h.settings_native_skill_roots(places.clone(), launch_mode(mode), deadline)
            },
        )?;
        Ok(answer.map(convert::native_skill_roots).unwrap_or_default())
    }

    fn root_skills(
        &self,
        entries: &[FolderEntry],
        read: &dyn Fn(&Path) -> std::io::Result<String>,
        _parser: &dyn FrontMatterParser,
        ctx: &CallCtx,
    ) -> Result<FolderLoadSet, HarnessCallError> {
        self.load_set(
            "settings-root-skills",
            entries,
            read,
            ctx,
            |h, listing, deadline| h.settings_root_skills(listing, deadline),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn file(path: &str) -> FolderEntry {
        FolderEntry::File(PathBuf::from(path))
    }

    fn record_bytes(listing: &api::FolderListing) -> usize {
        let entries: usize = listing
            .entries
            .iter()
            .map(|entry| match entry {
                api::FolderEntry::File(p) | api::FolderEntry::UnenteredLink(p) => {
                    RECORD_OVERHEAD + p.len()
                }
            })
            .sum();
        let texts: usize = listing
            .texts
            .iter()
            .map(|t| {
                RECORD_OVERHEAD
                    + t.path.len()
                    + t.text.as_ref().map_or_else(String::len, String::len)
            })
            .sum();
        entries + texts
    }

    #[test]
    fn a_small_folder_passes_whole_with_slash_paths_and_read_errors_as_text() {
        let entries = [
            file("a.md"),
            FolderEntry::File(Path::new("rules").join("b.md")),
            FolderEntry::UnenteredLink(PathBuf::from("linked")),
            file("broken.md"),
        ];
        let read = |path: &Path| {
            if path.ends_with("broken.md") {
                Err(std::io::Error::other("denied"))
            } else {
                Ok(format!("text of {}", path.display()))
            }
        };
        let Listing { listing, left_out } = folder_listing(&entries, &read);
        assert!(left_out.is_empty());
        assert_eq!(
            listing.entries,
            [
                api::FolderEntry::File("a.md".into()),
                api::FolderEntry::File("rules/b.md".into()),
                api::FolderEntry::UnenteredLink("linked".into()),
                api::FolderEntry::File("broken.md".into()),
            ]
        );
        assert_eq!(listing.texts.len(), 3, "a link is not read");
        assert_eq!(listing.texts[2].text, Err("denied".to_owned()));
        assert!(listing.texts[1]
            .text
            .as_ref()
            .unwrap()
            .starts_with("text of rules"));
    }

    #[test]
    fn the_whole_record_stays_within_the_cap_and_names_what_it_left_out() {
        let big = "x".repeat(3 * 1024 * 1024);
        let entries: Vec<FolderEntry> = (0..6).map(|i| file(&format!("f{i}.md"))).collect();
        let reads = Cell::new(0);
        let read = |_: &Path| {
            reads.set(reads.get() + 1);
            Ok(big.clone())
        };
        let Listing { listing, left_out } = folder_listing(&entries, &read);
        assert!(left_out.is_empty(), "every entry fits");
        assert_eq!(
            listing.texts.len(),
            6,
            "every passed file has a text record"
        );
        let passed = listing.texts.iter().filter(|t| t.text.is_ok()).count();
        assert_eq!(passed, 2, "two 3 MiB texts fit in 8 MiB, a third does not");
        assert!(listing.texts[2..]
            .iter()
            .all(|t| t.text == Err(FOLDER_LISTING_PARTIAL.to_owned())));
        assert!(record_bytes(&listing) <= FOLDER_LISTING_CAP_BYTES);
        assert_eq!(
            reads.get(),
            6,
            "a file is read while a text could still fit"
        );
    }

    #[test]
    fn entries_past_the_cap_are_left_out_and_not_read() {
        let long = "d/".repeat(2_000);
        let entries: Vec<FolderEntry> =
            (0..4_000).map(|i| file(&format!("{long}{i}.md"))).collect();
        let reads = Cell::new(0);
        let read = |_: &Path| {
            reads.set(reads.get() + 1);
            Ok(String::new())
        };
        let Listing { listing, left_out } = folder_listing(&entries, &read);
        assert!(!left_out.is_empty());
        assert_eq!(listing.entries.len() + left_out.len(), entries.len());
        assert!(record_bytes(&listing) <= FOLDER_LISTING_CAP_BYTES);
        assert_eq!(reads.get(), listing.texts.len());
    }
}
