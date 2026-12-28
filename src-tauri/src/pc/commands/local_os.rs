//! The webview's local OS requests: the native folder picker ([`os_pick_folder`]) and opening or revealing a library
//! file ([`os_open_path`] · [`os_reveal`]). They are screen-only invokes, not bus commands. The shell calls the
//! dialog and opener plugins' Rust API, so the webview's own opener permission stays the two usage links
//! (`capabilities/usage-links.json`).
//!
//! ## Trust boundary of open and reveal
//!
//! The webview is trusted code but shows untrusted file content (rendered bodies, a skill's Files list), so an open that
//! took any path would be a widened opener in effect. Three parts keep it inside the mount:
//!
//! - the webview names a file only as a daemon read reported it ([`LibraryFile`]), never by an absolute path;
//! - the daemon resolves it again (`library.read` · `library.skillMember`) under its store's link policy and answers the
//!   mount root, the path inside the mount and the canonical target ([`OpenTarget`]);
//! - right before the OS call the shell re-runs the same check on that answer ([`recheck`] — base `file::resolve_within`,
//!   the function the daemon's store resolves with) and hands the OS only a target equal to the daemon's.
//!
//! Only a type of [`OPEN_TYPES`] is opened; any other file is revealed in its folder and the answer says so. The race
//! left between the re-check and the OS call is accepted: changing what the path leads to needs write access to the
//! mount folder, which already controls the files the user would open.
// ADR-0492
// ADR-0494

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use engram_dashboard_base::file::{resolve_within, Containment, EntryShape};
use engram_dashboard_platform::fs::{plain_path, same_path};
use engram_dashboard_protocol::AgentEvent;
use serde_json::{json, Value};
use tauri::{AppHandle, State, Window};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use ts_rs::TS;

use crate::daemon_client::protocol_state::{self, CommandFailure};
use crate::daemon_client::DaemonClient;

/// The file types an open hands to the OS's default app, by extension, compared case-insensitively. Every other type is
/// revealed in its folder instead, so a script or an executable in a skill folder never runs from a double-click.
// ADR-0492 decision 9 (hold 22 default)
pub const OPEN_TYPES: [&str; 14] = [
    "txt", "md", "markdown", "yaml", "yml", "json", "toml", "png", "jpg", "jpeg", "gif", "webp",
    "bmp", "pdf",
];

/// A library file as a daemon read reported it — what the webview passes instead of a path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, TS)]
#[ts(export)]
pub struct LibraryFile {
    /// Its library path — the mount's name, then the path inside the mount: the item `library.read` was asked for, or
    /// the `path` of a `library.skillMembers` row.
    pub path: String,
    /// The skill folder whose listing gave `path` — the shell then resolves it with `library.skillMember`; `null` =
    /// `library.read`.
    pub skill_folder: Option<String>,
}

/// What an open did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[serde(tag = "outcome", rename_all = "snake_case")]
#[ts(export)]
pub enum OpenOutcome {
    /// Handed to the OS's default app.
    Opened,
    /// Shown selected in its folder instead of opened — the screen tells the person why.
    Revealed { why: RevealWhy },
}

/// Why an open revealed the file instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RevealWhy {
    /// Its type is not one of the types opened ([`OPEN_TYPES`]).
    TypeNotOpened,
    /// Its path has no spelling the OS's apps take (on Windows: only the `\\?\` form, past the short-path limit).
    NoShortPath,
}

/// A refused local OS request: a code and its arguments, the reader rebuilding the words. A daemon refusal keeps the
/// daemon's code and arguments (`not-found`, `path-through-link` …).
#[derive(Debug, Clone, PartialEq, serde::Serialize, TS)]
#[ts(export)]
pub struct LocalOsRefusal {
    pub code: String,
    #[ts(type = "Record<string, unknown>")]
    pub args: Value,
}

impl LocalOsRefusal {
    fn new(code: &str, args: Value) -> Self {
        Self {
            code: code.to_owned(),
            args,
        }
    }
}

/// The daemon could not be asked or gave no answer. `args` = `{why}`.
pub const DAEMON_UNREACHABLE: &str = "daemon-unreachable";
/// The daemon refused without a code of its own (an envelope error, a timeout). `args` = `{message}`, and from a bus error
/// its `code` too.
pub const DAEMON_REFUSED: &str = "daemon-refused";
/// The daemon's answer does not read as an open resolution. `args` = `{why}`.
pub const ANSWER_UNREADABLE: &str = "daemon-answer-unreadable";
/// The daemon answered no open target (a path of the file is not valid Unicode). `args` = `{path}`.
pub const OPEN_UNAVAILABLE: &str = "open-unavailable";
/// The shell's re-check found another file than the daemon's canonical target. `args` = `{path}`.
pub const TARGET_CHANGED: &str = "target-changed";
/// The re-check met a link below the mount folder. `args` = `{path}` (the daemon's word too).
pub const PATH_THROUGH_LINK: &str = "path-through-link";
/// The re-check's canonical path lies outside the canonical mount folder. `args` = `{path, mount}` (the daemon's word too).
pub const OUTSIDE_MOUNT: &str = "outside-mount";
/// The re-check found the file named on disk by other names than the daemon's. `args` = `{path}` (the daemon's word too).
pub const PATH_ALIAS: &str = "path-alias";
/// The re-check found no regular file there. `args` = `{path}` (the daemon's word too).
pub const WRONG_KIND: &str = "wrong-kind";
/// The re-check found nothing there. `args` = `{path}` (the daemon's word too).
pub const NOT_FOUND: &str = "not-found";
/// The re-check could not read the disk. `args` = `{path, why}`.
pub const RECHECK_FAILED: &str = "recheck-failed";
/// The re-check did not end within [`RECHECK_LIMIT`]; no OS call is made. `args` = `{path, limit_ms}`.
pub const IO_TIMEOUT: &str = "io-timeout";
/// The OS refused to open or reveal the file. `args` = `{path, why}`.
pub const OS_REFUSED: &str = "os-refused";
/// The folder picker failed, or answered a folder whose path is not valid Unicode. `args` = `{why}`.
pub const PICK_FAILED: &str = "pick-failed";

/// Where the daemon says an OS open or reveal of a file may go — the `open` of `library.read` and `library.skillMember`
/// (`OpenTargetRow`, `crates/engram-dashboard-agent/src/commands.rs`). The shell does not depend on that crate, so a field
/// renamed there compiles and every answer refuses here as `daemon-answer-unreadable`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub(crate) struct OpenTarget {
    pub mount: String,
    /// The mount's folder as registered — the re-check walks from it.
    pub mount_root: String,
    /// The file's path inside the mount, `/`-separated.
    pub rel: String,
    /// The file's canonical path in `std::fs::canonicalize`'s form: the equality key of the re-check (ADR-0494 decision 4).
    pub target: String,
}

/// How long the shell waits for its re-check — the mount root's canonicalize is the slow part when the mount sits on a
/// share that stops answering. Once the OS call has begun the invoke waits for its outcome, however long. The same length
/// as the daemon's folder wait (asset-library `folder::IO_LIMIT`).
// ADR-0494 decision 3: the caller bounds the canonical root it hands `resolve_within`.
pub const RECHECK_LIMIT: Duration = Duration::from_secs(5);

/// The OS side of open and reveal — the opener plugin and platform's path rule in production, a recording fake in tests.
pub(crate) trait Desktop {
    /// The spelling of a checked canonical path an app takes, `None` when only the verbatim (`\\?\`) form names it.
    fn spelling(&self, path: &Path) -> Option<PathBuf>;
    fn open(&self, path: &Path) -> Result<(), String>;
    fn reveal(&self, path: &Path) -> Result<(), String>;
}

struct Opener(AppHandle);

impl Desktop for Opener {
    // ADR-0494 decision 4: the OS gets the plain spelling (a verbatim drive or UNC prefix stripped when that keeps the meaning).
    fn spelling(&self, path: &Path) -> Option<PathBuf> {
        plain_path(path)
    }

    fn open(&self, path: &Path) -> Result<(), String> {
        let path = path.to_str().ok_or("the path is not valid Unicode")?;
        self.0
            .opener()
            .open_path(path, None::<&str>)
            .map_err(|e| e.to_string())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        self.0
            .opener()
            .reveal_item_in_dir(path)
            .map_err(|e| e.to_string())
    }
}

/// The daemon read that resolves `file` with its open target.
fn resolve_command(
    file: &LibraryFile,
) -> Result<engram_dashboard_protocol::AgentCommand, serde_json::Error> {
    match &file.skill_folder {
        None => protocol_state::daemon_command(
            "library.read",
            json!({ "path": file.path, "text": true }),
        ),
        Some(folder) => protocol_state::daemon_command(
            "library.skillMember",
            json!({ "folder": folder, "path": file.path }),
        ),
    }
}

/// The daemon's answer to [`resolve_command`] as an open target, or the refusal: the daemon's own code and arguments
/// when its refusal carries them.
pub(crate) fn open_target_of(
    file: &LibraryFile,
    answer: Result<AgentEvent, CommandFailure>,
) -> Result<OpenTarget, LocalOsRefusal> {
    let unreadable = |why: String| LocalOsRefusal::new(ANSWER_UNREADABLE, json!({ "why": why }));
    let raw = match answer {
        Ok(AgentEvent::CommandReply { reply }) => reply,
        Ok(_) => {
            return Err(unreadable(
                "an event that is not a command reply".to_owned(),
            ))
        }
        Err(CommandFailure::Local(why)) => {
            return Err(LocalOsRefusal::new(
                DAEMON_UNREACHABLE,
                json!({ "why": why }),
            ))
        }
        Err(CommandFailure::Daemon { message, .. }) => {
            return Err(LocalOsRefusal::new(
                DAEMON_REFUSED,
                json!({ "message": message }),
            ))
        }
    };
    let reply = protocol_state::reply_from_wire(&raw).map_err(|e| unreadable(e.to_string()))?;
    let value = match reply.outcome {
        Ok(value) => value,
        Err(error) => {
            // A coded library refusal carries `{code, args, line?}` in its arguments (agent `library_commands::coded_error`).
            let coded = error.args().and_then(|args| {
                let code = args.get("code")?.as_str()?;
                Some(LocalOsRefusal::new(
                    code,
                    args.get("args").cloned().unwrap_or(json!({})),
                ))
            });
            return Err(coded.unwrap_or_else(|| {
                LocalOsRefusal::new(
                    DAEMON_REFUSED,
                    json!({ "code": error.code().as_str(), "message": error.message() }),
                )
            }));
        }
    };
    #[derive(serde::Deserialize)]
    struct Answer {
        open: Option<OpenTarget>,
    }
    let answer: Answer = serde_json::from_value(value).map_err(|e| unreadable(e.to_string()))?;
    answer
        .open
        .ok_or_else(|| LocalOsRefusal::new(OPEN_UNAVAILABLE, json!({ "path": file.path })))
}

/// The shell's own check of the daemon's answer, run right before the OS call: the path inside the mount is walked again
/// from the answered mount root with no link below it, its canonical path must lie under the canonical mount root, and
/// it must equal the daemon's canonical target — a mount root that is itself a link may lead elsewhere since the
/// daemon looked. `path` is the library path named in a refusal.
// ADR-0492 decision 3: the daemon's read and this re-check share one function (base `file::resolve_within`) — keep both on it.
// ADR-0494 decision 4: equality is judged in `std::fs::canonicalize`'s form, the form the daemon answers.
pub(crate) fn recheck(path: &str, target: &OpenTarget) -> Result<PathBuf, LocalOsRefusal> {
    let refused = |code: &str| LocalOsRefusal::new(code, json!({ "path": path }));
    let io_refused = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => refused(NOT_FOUND),
        _ => LocalOsRefusal::new(
            RECHECK_FAILED,
            json!({ "path": path, "why": e.to_string() }),
        ),
    };
    let root = Path::new(&target.mount_root);
    let canonical_root = std::fs::canonicalize(root).map_err(io_refused)?;
    let names: Vec<&str> = target.rel.split('/').collect();
    match resolve_within(root, &canonical_root, &names, same_path).map_err(io_refused)? {
        Containment::Inside {
            target: found,
            shape: EntryShape::File,
        } if found == Path::new(&target.target) => Ok(found),
        Containment::Inside {
            shape: EntryShape::File,
            ..
        } => Err(refused(TARGET_CHANGED)),
        Containment::Inside { .. } => Err(refused(WRONG_KIND)),
        Containment::Link => Err(refused(PATH_THROUGH_LINK)),
        Containment::Alias(_) => Err(refused(PATH_ALIAS)),
        Containment::Outside(_) => Err(LocalOsRefusal::new(
            OUTSIDE_MOUNT,
            json!({ "path": path, "mount": target.mount }),
        )),
    }
}

/// Whether a file of this name is opened rather than revealed ([`OPEN_TYPES`]).
pub(crate) fn opens(name: &Path) -> bool {
    name.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| OPEN_TYPES.iter().any(|open| open.eq_ignore_ascii_case(ext)))
}

/// The daemon's answer for `file` checked again on disk ([`open_target_of`] then [`recheck`]): the canonical path the OS
/// call may take.
pub(crate) fn checked(
    file: &LibraryFile,
    answer: Result<AgentEvent, CommandFailure>,
) -> Result<PathBuf, LocalOsRefusal> {
    recheck(&file.path, &open_target_of(file, answer)?)
}

fn os_refused(path: &str, why: String) -> LocalOsRefusal {
    LocalOsRefusal::new(OS_REFUSED, json!({ "path": path, "why": why }))
}

/// Opens the checked file `found` (`path` = its library path, named in a refusal) — or reveals it when its type is
/// not in [`OPEN_TYPES`] or its path has no short spelling, and says why.
// ADR-0492 decision 9 (hold 22 default): every other type is revealed, never opened.
pub(crate) fn open(
    path: &str,
    found: &Path,
    desktop: &dyn Desktop,
) -> Result<OpenOutcome, LocalOsRefusal> {
    let why = match desktop.spelling(found) {
        Some(plain) if opens(&plain) => {
            desktop.open(&plain).map_err(|why| os_refused(path, why))?;
            return Ok(OpenOutcome::Opened);
        }
        Some(_) => RevealWhy::TypeNotOpened,
        None => RevealWhy::NoShortPath,
    };
    reveal(path, found, desktop)?;
    Ok(OpenOutcome::Revealed { why })
}

/// Reveals the checked file `found` selected in its folder.
pub(crate) fn reveal(
    path: &str,
    found: &Path,
    desktop: &dyn Desktop,
) -> Result<(), LocalOsRefusal> {
    // Unverified: whether Explorer selects a file named only in the verbatim form; if not, the reveal fails as `os-refused`.
    let spelling = desktop.spelling(found);
    desktop
        .reveal(spelling.as_deref().unwrap_or(found))
        .map_err(|why| os_refused(path, why))
}

fn timed_out(path: &str) -> LocalOsRefusal {
    LocalOsRefusal::new(
        IO_TIMEOUT,
        json!({ "path": path, "limit_ms": RECHECK_LIMIT.as_millis() as u64 }),
    )
}

/// Where a bounded job stands: still in its re-check, past it into the OS call, or given up on by the invoke. The job and
/// the invoke's limit each move it only from [`JobState::CHECKING`], by compare-and-swap, so exactly one of them decides:
/// either the OS call happens and the invoke answers its outcome, or the invoke answers `io-timeout` and no OS call happens.
pub(crate) struct JobState(AtomicU8);

impl JobState {
    const CHECKING: u8 = 0;
    const ACTING: u8 = 1;
    const ABANDONED: u8 = 2;

    fn new() -> Self {
        JobState(AtomicU8::new(Self::CHECKING))
    }

    fn shift(&self, to: u8) -> bool {
        self.0
            .compare_exchange(Self::CHECKING, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// The job, its re-check passed: `false` = the invoke gave up first, so no OS call.
    fn begin_acting(&self) -> bool {
        self.shift(Self::ACTING)
    }

    /// The invoke's limit: `false` = the job is already in its OS call, whose outcome is then awaited.
    fn abandon(&self) -> bool {
        self.shift(Self::ABANDONED)
    }

    fn abandoned(&self) -> bool {
        self.0.load(Ordering::SeqCst) == Self::ABANDONED
    }
}

/// The re-check `check` then the OS call `act` on its answer, both in one blocking job so nothing waits in a queue between
/// them. A job the invoke gave up on ([`JobState`]) skips what is left: the re-check when it had not started, the OS call
/// when the re-check was still running.
pub(crate) fn check_then_act<T>(
    path: &str,
    check: impl FnOnce() -> Result<PathBuf, LocalOsRefusal>,
    act: impl FnOnce(&Path) -> Result<T, LocalOsRefusal>,
    state: &JobState,
) -> Result<T, LocalOsRefusal> {
    if state.abandoned() {
        return Err(timed_out(path));
    }
    let found = check()?;
    if !state.begin_acting() {
        return Err(timed_out(path));
    }
    act(&found)
}

/// Runs `job` on a blocking thread and answers its outcome, or `io-timeout` when its re-check outlasts [`RECHECK_LIMIT`]
/// — the job then makes no OS call. The blocking thread of an abandoned job is released only when its disk call returns.
async fn bounded<T: Send + 'static>(
    path: &str,
    job: impl FnOnce(&JobState) -> Result<T, LocalOsRefusal> + Send + 'static,
) -> Result<T, LocalOsRefusal> {
    bounded_until(path, tokio::time::sleep(RECHECK_LIMIT), job).await
}

/// [`bounded`] with the limit given as the future `deadline`.
async fn bounded_until<T: Send + 'static>(
    path: &str,
    deadline: impl std::future::Future<Output = ()>,
    job: impl FnOnce(&JobState) -> Result<T, LocalOsRefusal> + Send + 'static,
) -> Result<T, LocalOsRefusal> {
    let state = Arc::new(JobState::new());
    let job_state = Arc::clone(&state);
    let mut handle = tauri::async_runtime::spawn_blocking(move || job(&job_state));
    let joined = tokio::select! {
        joined = &mut handle => joined,
        () = deadline => match state.abandon() {
            true => return Err(timed_out(path)),
            // The job is in its OS call: its outcome is the answer, however long the call takes.
            false => handle.await,
        },
    };
    joined.map_err(|e| os_refused(path, e.to_string()))?
}

/// Resolves `file` through the daemon, then re-checks it and runs `step` in one bounded blocking job ([`bounded`] ·
/// [`check_then_act`]); a refusal is logged under `command`.
async fn library_file_request<T: Send + 'static>(
    command: &'static str,
    app: AppHandle,
    client: &DaemonClient,
    file: LibraryFile,
    step: fn(&str, &Path, &dyn Desktop) -> Result<T, LocalOsRefusal>,
) -> Result<T, LocalOsRefusal> {
    let path = file.path.clone();
    let outcome = match resolve_command(&file) {
        Err(e) => Err(LocalOsRefusal::new(
            DAEMON_UNREACHABLE,
            json!({ "why": e.to_string() }),
        )),
        Ok(request) => {
            let answer = client.send_command_with_origin(request).await;
            bounded(&path, move |state| {
                check_then_act(
                    &file.path,
                    || checked(&file, answer),
                    |found| step(&file.path, found, &Opener(app)),
                    state,
                )
            })
            .await
        }
    };
    if let Err(refusal) = &outcome {
        tracing::warn!(
            path = ?path,
            code = %refusal.code,
            args = %refusal.args,
            "{command} refused"
        );
    }
    outcome
}

/// Opens a library file in the OS's default app — or reveals it in its folder when its type is not opened, and the
/// answer says so.
#[tauri::command]
pub async fn os_open_path(
    app: AppHandle,
    client: State<'_, Arc<DaemonClient>>,
    file: LibraryFile,
) -> Result<OpenOutcome, LocalOsRefusal> {
    library_file_request("os_open_path", app, &client, file, open).await
}

/// Reveals a library file selected in its folder.
#[tauri::command]
pub async fn os_reveal(
    app: AppHandle,
    client: State<'_, Arc<DaemonClient>>,
    file: LibraryFile,
) -> Result<(), LocalOsRefusal> {
    library_file_request("os_reveal", app, &client, file, reveal).await
}

/// The native folder picker, owned by the calling window. `None` = the person cancelled.
#[tauri::command]
pub async fn os_pick_folder(
    window: Window,
    title: String,
) -> Result<Option<String>, LocalOsRefusal> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_title(title)
        .set_parent(&window)
        .pick_folder(move |picked| {
            // The receiver is gone only when the invoke was dropped — nobody waits for the answer.
            let _ = tx.send(picked);
        });
    let failed = |why: String| LocalOsRefusal::new(PICK_FAILED, json!({ "why": why }));
    let Some(picked) = rx.await.map_err(|e| failed(e.to_string()))? else {
        return Ok(None);
    };
    let path = picked.into_path().map_err(|e| failed(e.to_string()))?;
    match path.into_os_string().into_string() {
        Ok(path) => Ok(Some(path)),
        Err(path) => Err(failed(format!(
            "the folder's path is not valid Unicode: {}",
            Path::new(&path).display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use engram_dashboard_command::{CommandError, CommandReply, ErrorCode, RequestId};
    use engram_dashboard_platform::fs::{link_dir, unlink_dir};

    use super::*;

    /// Records the OS calls; `fail` = every call answers that error; `verbatim_only` = no path has a plain spelling.
    #[derive(Default)]
    struct FakeDesktop {
        calls: Mutex<Vec<(&'static str, PathBuf)>>,
        fail: Option<String>,
        verbatim_only: bool,
    }

    impl FakeDesktop {
        fn call(&self, what: &'static str, path: &Path) -> Result<(), String> {
            self.calls.lock().unwrap().push((what, path.to_path_buf()));
            self.fail.clone().map_or(Ok(()), Err)
        }

        fn calls(&self) -> Vec<(&'static str, PathBuf)> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Desktop for FakeDesktop {
        fn spelling(&self, path: &Path) -> Option<PathBuf> {
            match self.verbatim_only {
                true => None,
                false => plain_path(path),
            }
        }

        fn open(&self, path: &Path) -> Result<(), String> {
            self.call("open", path)
        }

        fn reveal(&self, path: &Path) -> Result<(), String> {
            self.call("reveal", path)
        }
    }

    fn text(path: &Path) -> String {
        path.to_str().expect("a test path is Unicode").to_owned()
    }

    fn canonical(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap()
    }

    /// The daemon's answer for `rel` under `root`, its target taken from the disk now.
    fn target_of(root: &Path, rel: &str) -> OpenTarget {
        OpenTarget {
            mount: "m".to_owned(),
            mount_root: text(root),
            rel: rel.to_owned(),
            target: text(&canonical(&root.join(rel))),
        }
    }

    fn item(path: &str) -> LibraryFile {
        LibraryFile {
            path: path.to_owned(),
            skill_folder: None,
        }
    }

    fn refusal(code: &str, args: Value) -> LocalOsRefusal {
        LocalOsRefusal::new(code, args)
    }

    fn answered(outcome: Result<Value, CommandError>) -> Result<AgentEvent, CommandFailure> {
        let reply = CommandReply {
            request_id: RequestId::new(),
            outcome,
        };
        Ok(AgentEvent::CommandReply {
            reply: protocol_state::reply_to_wire(&reply).unwrap(),
        })
    }

    fn open_answer(target: &OpenTarget) -> Result<AgentEvent, CommandFailure> {
        answered(Ok(json!({
            "path": "m/a.md",
            "text": { "size": 1 },
            "open": {
                "mount": target.mount,
                "mount_root": target.mount_root,
                "rel": target.rel,
                "target": target.target,
            },
        })))
    }

    fn coded(code: ErrorCode, reason: &str, args: Value) -> CommandError {
        let mut map = serde_json::Map::new();
        map.insert("code".into(), reason.into());
        map.insert("args".into(), args);
        CommandError::of(code, format!("library.read: {reason}")).with_args(map)
    }

    // ── recheck (base `file::resolve_within` + the equality key) ──

    #[test]
    fn recheck_answers_the_daemons_target_for_a_plain_file_inside_the_mount() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a")).unwrap();
        std::fs::write(dir.path().join("a").join("f.md"), "f").unwrap();
        let target = target_of(dir.path(), "a/f.md");
        assert_eq!(
            recheck("m/a/f.md", &target).unwrap(),
            canonical(&dir.path().join("a").join("f.md"))
        );
    }

    #[test]
    fn recheck_refuses_a_link_below_the_mount_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (root, outside) = (dir.path().join("root"), dir.path().join("outside"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("f.md"), "f").unwrap();
        let link = root.join("linked");
        link_dir(&outside, &link).unwrap();
        let target = OpenTarget {
            target: text(&canonical(&outside.join("f.md"))),
            ..target_of(&root, "linked")
        };
        let target = OpenTarget {
            rel: "linked/f.md".to_owned(),
            ..target
        };
        let refused = recheck("m/linked/f.md", &target);
        unlink_dir(&link).unwrap();
        assert_eq!(
            refused.unwrap_err(),
            refusal(PATH_THROUGH_LINK, json!({ "path": "m/linked/f.md" }))
        );
    }

    #[test]
    fn recheck_takes_a_mount_folder_that_is_itself_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("f.md"), "f").unwrap();
        let mount = dir.path().join("mount");
        link_dir(&real, &mount).unwrap();
        let target = target_of(&mount, "f.md");
        let checked = recheck("m/f.md", &target);
        unlink_dir(&mount).unwrap();
        assert_eq!(checked.unwrap(), canonical(&real.join("f.md")));
    }

    /// The daemon resolved through the mount link while it led to one folder; it leads to another by the re-check.
    #[test]
    fn recheck_refuses_when_the_mount_link_leads_elsewhere_than_the_daemon_saw() {
        let dir = tempfile::tempdir().unwrap();
        let (first, second) = (dir.path().join("first"), dir.path().join("second"));
        for folder in [&first, &second] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("f.md"), "f").unwrap();
        }
        let mount = dir.path().join("mount");
        link_dir(&first, &mount).unwrap();
        let target = target_of(&mount, "f.md");
        unlink_dir(&mount).unwrap();
        link_dir(&second, &mount).unwrap();
        let refused = recheck("m/f.md", &target);
        unlink_dir(&mount).unwrap();
        assert_eq!(
            refused.unwrap_err(),
            refusal(TARGET_CHANGED, json!({ "path": "m/f.md" }))
        );
    }

    #[test]
    fn recheck_refuses_a_target_that_is_not_the_file_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.md"), "f").unwrap();
        std::fs::write(dir.path().join("g.md"), "g").unwrap();
        let target = OpenTarget {
            target: text(&canonical(&dir.path().join("g.md"))),
            ..target_of(dir.path(), "f.md")
        };
        assert_eq!(
            recheck("m/f.md", &target).unwrap_err(),
            refusal(TARGET_CHANGED, json!({ "path": "m/f.md" }))
        );
    }

    #[test]
    fn recheck_refuses_a_parent_name_that_climbs_out_of_the_mount() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(dir.path().join("outside.md"), "o").unwrap();
        let target = OpenTarget {
            mount: "m".to_owned(),
            mount_root: text(&root),
            rel: "../outside.md".to_owned(),
            target: text(&canonical(&dir.path().join("outside.md"))),
        };
        assert_eq!(
            recheck("m/x", &target).unwrap_err(),
            refusal(OUTSIDE_MOUNT, json!({ "path": "m/x", "mount": "m" }))
        );
    }

    #[test]
    fn recheck_refuses_a_folder_and_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a")).unwrap();
        let folder = target_of(dir.path(), "a");
        assert_eq!(
            recheck("m/a", &folder).unwrap_err(),
            refusal(WRONG_KIND, json!({ "path": "m/a" }))
        );
        let missing = OpenTarget {
            rel: "a/none.md".to_owned(),
            ..folder
        };
        assert_eq!(
            recheck("m/a/none.md", &missing).unwrap_err(),
            refusal(NOT_FOUND, json!({ "path": "m/a/none.md" }))
        );
    }

    // ── the open allowlist ──

    #[test]
    fn opens_takes_exactly_the_listed_types_in_any_letter_case() {
        for ext in OPEN_TYPES {
            for name in [format!("a.{ext}"), format!("a.{}", ext.to_uppercase())] {
                assert!(opens(Path::new(&name)), "{name}");
            }
        }
        assert!(opens(Path::new("SKILL.Md")));
        for name in [
            "run.exe",
            "run.ps1",
            "run.bat",
            "run.cmd",
            "run.sh",
            "run.js",
            "run.vbs",
            "link.lnk",
            "page.url",
            "page.html",
            "image.svg",
            "a.md.exe",
            "a.tar.gz",
            "Makefile",
            "a.",
            ".md",
        ] {
            assert!(!opens(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn open_hands_a_listed_type_to_the_os_and_reveals_any_other_saying_why() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["f.MD", "run.exe"] {
            std::fs::write(dir.path().join(name), "x").unwrap();
        }
        let found = canonical(&dir.path().join("f.MD"));
        let desktop = FakeDesktop::default();
        assert_eq!(
            open("m/f.MD", &found, &desktop).unwrap(),
            OpenOutcome::Opened
        );
        assert_eq!(desktop.calls(), vec![("open", plain_path(&found).unwrap())]);

        let found = canonical(&dir.path().join("run.exe"));
        let desktop = FakeDesktop::default();
        assert_eq!(
            open("m/run.exe", &found, &desktop).unwrap(),
            OpenOutcome::Revealed {
                why: RevealWhy::TypeNotOpened
            }
        );
        assert_eq!(
            desktop.calls(),
            vec![("reveal", plain_path(&found).unwrap())]
        );
    }

    /// A path only the verbatim form can name (past the short-path limit) is never opened: it is revealed as it is.
    #[test]
    fn open_reveals_a_path_with_no_short_spelling() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.md"), "x").unwrap();
        let found = canonical(&dir.path().join("f.md"));
        let desktop = FakeDesktop {
            verbatim_only: true,
            ..FakeDesktop::default()
        };
        assert_eq!(
            open("m/f.md", &found, &desktop).unwrap(),
            OpenOutcome::Revealed {
                why: RevealWhy::NoShortPath
            }
        );
        assert_eq!(desktop.calls(), vec![("reveal", found)]);
    }

    /// A re-check that outlasts the limit (a share that stopped answering) settles the invoke with `io-timeout` and never
    /// reaches the OS call — even when it finishes afterwards. The limit fires once the re-check is under way.
    #[tokio::test]
    async fn a_recheck_past_the_limit_never_reaches_the_os_call() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.md"), "x").unwrap();
        let found = canonical(&dir.path().join("f.md"));
        let desktop = Arc::new(FakeDesktop::default());
        let (entered, checking) = tokio::sync::oneshot::channel::<()>();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let (finished, done) = std::sync::mpsc::channel::<()>();
        let job_desktop = Arc::clone(&desktop);
        let deadline = async move { checking.await.unwrap() };
        let refused = bounded_until("m/f.md", deadline, move |state| {
            // Dropped when the job ends — the signal the test waits on.
            let _finished = finished;
            check_then_act(
                "m/f.md",
                || {
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                    Ok(found)
                },
                |found| open("m/f.md", found, &*job_desktop),
                state,
            )
        })
        .await;
        assert_eq!(refused.unwrap_err(), timed_out("m/f.md"));
        release.send(()).unwrap();
        assert!(done.recv().is_err(), "the job ended");
        assert_eq!(desktop.calls(), Vec::new());
    }

    /// The production limit: a job still running at [`RECHECK_LIMIT`] (virtual time) settles the invoke with `io-timeout`.
    #[tokio::test(start_paused = true)]
    async fn bounded_gives_up_at_the_recheck_limit() {
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let refused = bounded("m/f.md", move |_| {
            gate.recv().unwrap();
            Ok(())
        })
        .await;
        assert_eq!(
            refused.unwrap_err(),
            refusal(
                IO_TIMEOUT,
                json!({ "path": "m/f.md", "limit_ms": RECHECK_LIMIT.as_millis() as u64 })
            )
        );
        release.send(()).unwrap();
    }

    /// The limit reached while the OS call runs (a cold Explorer): the invoke waits on and answers the call's outcome.
    /// The limit fires only once the job is inside its OS call, which then waits until the limit has been seen.
    #[tokio::test]
    async fn a_limit_reached_during_the_os_call_answers_the_calls_outcome() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.md"), "x").unwrap();
        let found = canonical(&dir.path().join("f.md"));
        let desktop = Arc::new(FakeDesktop::default());
        let (entered, in_call) = tokio::sync::oneshot::channel::<()>();
        let (seen, limit_seen) = tokio::sync::oneshot::channel::<()>();
        let (release, gate) = std::sync::mpsc::channel::<()>();
        let job_desktop = Arc::clone(&desktop);
        let deadline = async move {
            in_call.await.unwrap();
            seen.send(()).unwrap();
        };
        let driver = async move {
            limit_seen.await.unwrap();
            release.send(()).unwrap();
        };
        let (outcome, ()) = tokio::join!(
            bounded_until("m/f.md", deadline, move |state| {
                check_then_act(
                    "m/f.md",
                    || Ok(found),
                    |found| {
                        entered.send(()).unwrap();
                        gate.recv().unwrap();
                        open("m/f.md", found, &*job_desktop)
                    },
                    state,
                )
            }),
            driver
        );
        assert_eq!(outcome.unwrap(), OpenOutcome::Opened);
        assert_eq!(desktop.calls().len(), 1);
    }

    /// A job that starts after the invoke gave up (a busy blocking pool) skips the re-check's disk calls too.
    #[tokio::test]
    async fn a_job_abandoned_before_it_starts_does_not_run_the_recheck() {
        let checks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (start, started) = std::sync::mpsc::channel::<()>();
        let (finished, done) = std::sync::mpsc::channel::<()>();
        let job_checks = Arc::clone(&checks);
        let refused = bounded_until("m/f.md", std::future::ready(()), move |state| {
            let _finished = finished;
            started.recv().unwrap();
            check_then_act(
                "m/f.md",
                || {
                    job_checks.fetch_add(1, Ordering::SeqCst);
                    Ok(PathBuf::from("x"))
                },
                |_| Ok(()),
                state,
            )
        })
        .await;
        assert_eq!(refused.unwrap_err(), timed_out("m/f.md"));
        start.send(()).unwrap();
        assert!(done.recv().is_err(), "the job ended");
        assert_eq!(checks.load(Ordering::SeqCst), 0);
    }

    /// Real time: the limit is only a hang guard here — paused time would jump past it while the job runs on another runtime.
    #[tokio::test]
    async fn a_job_within_the_limit_answers_its_outcome() {
        let answered = bounded("m/f.md", |_| Ok(PathBuf::from("x"))).await;
        assert_eq!(answered.unwrap(), PathBuf::from("x"));
    }

    #[test]
    fn an_os_failure_refuses_with_its_reason() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.md"), "x").unwrap();
        let found = canonical(&dir.path().join("f.md"));
        let desktop = FakeDesktop {
            fail: Some("no app".to_owned()),
            ..FakeDesktop::default()
        };
        let os_refused = refusal(OS_REFUSED, json!({ "path": "m/f.md", "why": "no app" }));
        assert_eq!(open("m/f.md", &found, &desktop).unwrap_err(), os_refused);
        assert_eq!(reveal("m/f.md", &found, &desktop).unwrap_err(), os_refused);
    }

    // ── the daemon read and its answer ──

    #[test]
    fn the_resolution_asks_library_read_with_text_or_library_skill_member() {
        let envelope = |file: &LibraryFile| match resolve_command(file).unwrap() {
            engram_dashboard_protocol::AgentCommand::Command { envelope } => {
                protocol_state::envelope_from_wire(&envelope).unwrap()
            }
            other => panic!("not a bus command: {other:?}"),
        };
        let read = envelope(&item("m/skill"));
        assert_eq!(
            (read.name.as_str(), read.args),
            ("library.read", json!({ "path": "m/skill", "text": true }))
        );
        let member = envelope(&LibraryFile {
            path: "m/skill/run.sh".to_owned(),
            skill_folder: Some("m/skill".to_owned()),
        });
        assert_eq!(
            (member.name.as_str(), member.args),
            (
                "library.skillMember",
                json!({ "folder": "m/skill", "path": "m/skill/run.sh" })
            )
        );
    }

    #[test]
    fn a_daemon_answer_maps_to_its_open_target_or_a_coded_refusal() {
        let target = OpenTarget {
            mount: "m".to_owned(),
            mount_root: "D:/lib".to_owned(),
            rel: "a.md".to_owned(),
            target: r"\\?\D:\lib\a.md".to_owned(),
        };
        let file = item("m/a.md");
        assert_eq!(open_target_of(&file, open_answer(&target)).unwrap(), target);

        let cases = [
            (
                answered(Err(coded(
                    ErrorCode::InvalidArgument,
                    "path-through-link",
                    json!({ "path": "m/a.md" }),
                ))),
                refusal(PATH_THROUGH_LINK, json!({ "path": "m/a.md" })),
            ),
            (
                answered(Err(coded(
                    ErrorCode::Conflict,
                    "outside-mount",
                    json!({ "path": "m/a.md", "mount": "m" }),
                ))),
                refusal(OUTSIDE_MOUNT, json!({ "path": "m/a.md", "mount": "m" })),
            ),
            (
                answered(Err(CommandError::of(ErrorCode::Timeout, "no answer"))),
                refusal(
                    DAEMON_REFUSED,
                    json!({ "code": "TIMEOUT", "message": "no answer" }),
                ),
            ),
            (
                Err(CommandFailure::Local("not connected".to_owned())),
                refusal(DAEMON_UNREACHABLE, json!({ "why": "not connected" })),
            ),
            (
                Err(CommandFailure::Daemon {
                    message: "bad envelope".to_owned(),
                    launch_blocked: None,
                    created_agent_id: None,
                }),
                refusal(DAEMON_REFUSED, json!({ "message": "bad envelope" })),
            ),
            (
                answered(Ok(json!({ "path": "m/a.md", "open": null }))),
                refusal(OPEN_UNAVAILABLE, json!({ "path": "m/a.md" })),
            ),
        ];
        for (answer, expected) in cases {
            assert_eq!(open_target_of(&file, answer).unwrap_err(), expected);
        }
        for answer in [
            answered(Ok(json!({ "open": 5 }))),
            Ok(AgentEvent::Ack {
                request_id: engram_dashboard_protocol::RequestId::new(),
            }),
        ] {
            assert_eq!(
                open_target_of(&file, answer).unwrap_err().code,
                ANSWER_UNREADABLE
            );
        }
    }

    /// From a fake daemon answer to the OS call: a refusal anywhere before the OS leaves the desktop untouched.
    #[test]
    fn checked_reaches_the_os_only_with_the_daemons_target_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "a").unwrap();
        std::fs::write(dir.path().join("b.md"), "b").unwrap();
        let file = item("m/a.md");
        let desktop = FakeDesktop::default();
        let found = checked(&file, open_answer(&target_of(dir.path(), "a.md"))).unwrap();
        assert_eq!(
            open(&file.path, &found, &desktop).unwrap(),
            OpenOutcome::Opened
        );
        assert_eq!(desktop.calls().len(), 1);

        let elsewhere = OpenTarget {
            target: text(&canonical(&dir.path().join("b.md"))),
            ..target_of(dir.path(), "a.md")
        };
        assert_eq!(
            checked(&file, open_answer(&elsewhere)).unwrap_err(),
            refusal(TARGET_CHANGED, json!({ "path": "m/a.md" }))
        );
        assert_eq!(
            checked(
                &file,
                answered(Err(coded(
                    ErrorCode::NotFound,
                    "not-found",
                    json!({ "path": "m/a.md" })
                )))
            )
            .unwrap_err(),
            refusal(NOT_FOUND, json!({ "path": "m/a.md" }))
        );
    }
}
