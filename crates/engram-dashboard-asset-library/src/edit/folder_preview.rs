//! A folder path judged: the verdict a folder `add` gives it — stat'ed before the change, outside every lock (`write.rs`),
//! and taken into it by `add_folders` (`changes.rs`) —, and the folder preview (`previewFolder`) over the same verdict.
//!
//! - `previewFolder` reads no catalog and takes no library lock.
// ADR-0324
// ADR-0341

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::settings_check::FolderLoadSet;
use engram_dashboard_agent::backend::{CallCtx, HarnessCallError, SettingsView};
use engram_dashboard_agent::launch::{escape_controls, AGENT_HARNESS_UNAVAILABLE};
use engram_dashboard_agent::profile::AgentOutputFormat;
use engram_dashboard_platform::fs::{normalize_folder, path_key};
use engram_dashboard_platform::shell::path_is_cli_safe;
use serde_json::json;

use super::FOLDER_LISTING_UNANSWERED;
use crate::backends::SettingsAnswer;
use crate::folder::{FolderStatus, LaunchIo, Need};
use crate::format::read::{FOLDER_PATH_RELATIVE, HARNESS_TAG_UNKNOWN};
use crate::format::YamlFrontMatter;
use crate::launch::FolderReads;
use crate::resolve::{FOLDER_NOT_FOUND, FOLDER_PATH_CLI_UNSAFE, FOLDER_UNREADABLE};
use crate::{LibraryRefusal, LibraryService, RefusalClass, STAT_UNANSWERED};

/// Why a folder `add` would refuse one path. The codes match the launch's folder checks, but not its rows or `args`:
/// at launch `folder-path-relative` is a line problem and `folder-path-cli-unsafe` is row ②.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRefusal {
    /// As given.
    pub path: String,
    /// `folder-path-relative` · [`FOLDER_PATH_CLI_UNSAFE`] · [`FOLDER_NOT_FOUND`] · [`FOLDER_UNREADABLE`].
    pub code: &'static str,
    /// For `folder-not-found`: missing · not a folder. For `folder-unreadable`: the OS error · a timeout · a share
    /// not reachable.
    pub why: Option<String>,
}

/// The answer of [`LibraryService::preview_folder`].
#[derive(Clone, Debug, PartialEq)]
pub struct FolderPreview {
    /// The normalized path; `None` = not absolute.
    pub path: Option<PathBuf>,
    /// The `add` verdict; `None` = an `add` accepts the path.
    pub refused: Option<FolderRefusal>,
    /// Per backend and mode asked, what it loads from the folder — empty unless the folder stat'ed `Ok` and listed.
    pub loads: Vec<PreviewLoad>,
    /// The listing stopped at its cap.
    pub truncated: bool,
    /// Entries below the folder the listing could not read.
    pub skipped: Vec<String>,
    /// Why a folder that stat'ed `Ok` could not be listed.
    pub unlisted: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreviewLoad {
    pub backend: String,
    pub mode: AgentOutputFormat,
    /// The backend reads the folder itself at launch: the set is the port's prediction.
    pub predicted: bool,
    pub set: FolderLoadSet,
    /// A file read that got no answer (a timeout or the budget spent) — the set may lack what that file decides.
    pub unread: Option<String>,
}

impl LibraryService {
    /// The folder preview: `folder` normalized, the verdict a folder `add` would give it (the same checks and codes),
    /// and — when it stat'ed `Ok` — per backend (`backend`, or every registered one) and mode (`mode`, or both), what
    /// the backend loads from it ([`SettingsView::folder_load_set`] over one bounded listing and bounded reads). Read
    /// only, on one read budget, no library lock and no catalog. A harness id the registry does not know refuses
    /// `InvalidArgument` · `harness-tag-unknown`; a listing with no answer for the folder `Internal` ·
    /// [`FOLDER_LISTING_UNANSWERED`].
    // ADR-0341
    pub fn preview_folder(
        &self,
        folder: &str,
        backend: Option<&str>,
        mode: Option<AgentOutputFormat>,
    ) -> Result<FolderPreview, LibraryRefusal> {
        let backends = &*self.values.backends;
        // ADR-0441: one call context for this preview; a harness that cannot answer refuses with its reason — never an
        //   unknown-word problem.
        let ctx = CallCtx::capped();
        let answers = match backend {
            None => backends.all(&ctx),
            Some(word) => vec![(word.to_owned(), backends.for_word(word, &ctx))],
        };
        let mut checks: Vec<Arc<dyn SettingsView>> = Vec::new();
        for (word, answer) in answers {
            match answer {
                SettingsAnswer::Ready(view) => checks.push(view),
                SettingsAnswer::Unknown => {
                    return Err(LibraryRefusal::new(
                        RefusalClass::InvalidArgument,
                        HARNESS_TAG_UNKNOWN,
                        json!({ "harness": escape_controls(&word) }),
                    ))
                }
                SettingsAnswer::Unavailable(why) => return Err(harness_unavailable(&word, &why)),
            }
        }
        let modes = match mode {
            Some(mode) => vec![mode],
            None => vec![AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson],
        };
        let io = self.io.begin_read();
        let verdict = self
            .folder_verdicts(&io, std::slice::from_ref(&folder.to_owned()))
            .remove(0);
        let mut preview = FolderPreview {
            path: verdict.normalized.clone(),
            refused: verdict.judged.err(),
            loads: Vec::new(),
            truncated: false,
            skipped: Vec::new(),
            unlisted: None,
        };
        let (Some(path), Some(FolderStatus::Ok)) = (verdict.normalized, verdict.status) else {
            return Ok(preview);
        };
        let Some(listing) = self
            .io
            .list_all(&io, &[(path.clone(), Need::Required)])
            .remove(&path_key(&path))
        else {
            return Err(LibraryRefusal::new(
                RefusalClass::Internal,
                FOLDER_LISTING_UNANSWERED,
                json!({ "path": path.to_string_lossy() }),
            ));
        };
        let listing = match listing {
            Ok(listing) => listing,
            Err(status) => {
                preview.unlisted = Some(status.why());
                return Ok(preview);
            }
        };
        for check in checks {
            for &mode in &modes {
                let reads = FolderReads::new(self, &io, &path, Need::Required);
                // ADR-0441: a harness that cannot answer refuses the preview with its reason — never a guessed set.
                let unavailable =
                    |why: HarnessCallError| harness_unavailable(check.backend(), why.reason());
                let set = check
                    .folder_load_set(
                        &listing.entries,
                        &|rel| reads.read(rel),
                        &YamlFrontMatter,
                        mode,
                        &ctx,
                    )
                    .map_err(unavailable)?;
                let at_launch = check
                    .folder_listing_at_launch(mode, &ctx)
                    .map_err(unavailable)?;
                let unread = reads.unanswered_in(&set);
                preview.loads.push(PreviewLoad {
                    backend: check.backend().to_owned(),
                    mode,
                    predicted: !at_launch,
                    set,
                    unread,
                });
            }
        }
        preview.truncated = listing.truncated;
        preview.skipped = listing.skipped;
        Ok(preview)
    }

    /// Per raw folder path: its normalized form, its bounded stat and the verdict a folder `add` gives it (relative,
    /// then cmd-unsafe, then the stat). Every normalized path is stat'ed, in one batch on `io`.
    pub(super) fn folder_verdicts(&self, io: &LaunchIo, folders: &[String]) -> Vec<FolderVerdict> {
        let normalized: Vec<Option<PathBuf>> = folders
            .iter()
            .map(|raw| normalize_folder(Path::new(raw)).ok())
            .collect();
        let asks: Vec<(PathBuf, Need)> = normalized
            .iter()
            .flatten()
            .map(|path| (path.clone(), Need::Required))
            .collect();
        let statuses = self.io.stat_all(io, &asks);
        folders
            .iter()
            .zip(normalized)
            .map(|(raw, normalized)| {
                let refusal = |code, why| {
                    Err(FolderRefusal {
                        path: escape_controls(raw),
                        code,
                        why,
                    })
                };
                let Some(path) = normalized else {
                    return FolderVerdict {
                        normalized: None,
                        status: None,
                        judged: refusal(FOLDER_PATH_RELATIVE, None),
                    };
                };
                // ADR-0293: `stat_all` answers every path it is asked, but a broken answer is an unreadable folder
                //   here (the folder is refused), never an abort.
                let status = statuses.get(&path_key(&path)).cloned().unwrap_or_else(|| {
                    tracing::error!(
                        path = %escape_controls(&path.to_string_lossy()),
                        "the bounded stat gave no answer for the path it was asked"
                    );
                    FolderStatus::Unreadable(STAT_UNANSWERED.to_owned())
                });
                let judged = if !path_is_cli_safe(&path) {
                    refusal(FOLDER_PATH_CLI_UNSAFE, None)
                } else {
                    // ADR-0387: absent and unreadable folders refuse with their own codes, as at launch.
                    match &status {
                        FolderStatus::Ok => Ok(path.clone()),
                        FolderStatus::Missing | FolderStatus::NotADirectory => {
                            refusal(FOLDER_NOT_FOUND, Some(status.why()))
                        }
                        FolderStatus::Unreadable(why) => {
                            refusal(FOLDER_UNREADABLE, Some(why.clone()))
                        }
                    }
                };
                FolderVerdict {
                    normalized: Some(path),
                    status: Some(status),
                    judged,
                }
            })
            .collect()
    }
}

pub(super) struct FolderVerdict {
    pub(super) normalized: Option<PathBuf>,
    pub(super) status: Option<FolderStatus>,
    /// The `add` verdict: the path to store, or why not.
    pub(super) judged: Result<PathBuf, FolderRefusal>,
}

/// A preset edit or preview whose harness could not answer its settings questions — the notice with the reason, never an
/// unknown-word problem.
// ADR-0441
fn harness_unavailable(word: &str, why: &str) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Unavailable,
        AGENT_HARNESS_UNAVAILABLE,
        json!({ "harness": escape_controls(word), "why": escape_controls(why) }),
    )
}
