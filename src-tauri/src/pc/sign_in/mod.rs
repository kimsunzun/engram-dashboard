//! Start at sign-in (ADR-0455): one `Run` value per install, named by an id kept in the data folder (`install.json`). The tray
//! check and invoke `set_autostart` / `get_autostart` read and write it through [`SignIn`] (behind [`autostart`]'s
//! `AutostartEntry`). The policy is here and in [`reconcile`]; registry, mutex and drive calls are `platform`'s. Where
//! `platform` has no startup registry (it answers `Unsupported` — other systems) the app keeps `tauri-plugin-autostart`'s entry;
//! on Windows the plugin is never called.
//!
//! - [`start`] runs reconcile steps 1–2 inline in setup, before the tray and any window, so no tray click, render or invoke can
//!   race them; [`spawn_cleanup`] runs step 3 once on a worker after the tray is built.
//! - Only this module names or deletes sign-in values (ADR-0455 invariant).

pub(crate) mod autostart;
#[cfg(test)]
mod fake;
mod reconcile;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use engram_dashboard_base::file;
use engram_dashboard_platform::fs::{self as platform_fs, RootKind};
use engram_dashboard_platform::startup::{self, StartupValue, ValueData, APPROVED_KEY, RUN_KEY};
use engram_dashboard_platform::user_mutex;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_plugin_autostart::ManagerExt;

use crate::file_hooks::OS_HOOKS;
use crate::pc::ui_text::{self, SignInFailure};
use crate::ui_text::Lang;
use reconcile::{Identity, Op, Ports, Snapshot, StepError};

const INSTALL_FILE: &str = "install.json";
/// Far above the real size (≈100 bytes) — a bigger file is not ours.
const MAX_INSTALL_BYTES: u64 = 4096;
/// One name for every install, dev and release.
const MUTEX_NAME: &str = "engram-dashboard-sign-in";
// ADR-0455: the tray toggle (main thread) and invoke writers wait at most this long, then fail through the existing failure path;
//   the start's steps 1–2 share one such wait for all their holds.
const LOCK_WAIT: Duration = Duration::from_secs(2);

/// The start-at-sign-in entry this run reads and writes — decided by [`start`], managed in setup.
pub(crate) enum SignIn {
    /// This install's own `Run` value.
    Registry { name: String, data: String },
    /// The plugin's entry — `platform` answered `Unsupported`.
    Plugin(AppHandle),
    /// No usable install id this run — reads and writes fail with the reason.
    Unavailable(String),
}

impl SignIn {
    pub(crate) fn is_enabled(&self) -> Result<bool, String> {
        match self {
            Self::Registry { name, .. } => {
                let run = SystemPorts.read_run(name).map_err(|e| e.to_string())?;
                let approved = SystemPorts.read_approved(name).map_err(|e| e.to_string())?;
                Ok(reconcile::enabled(run.as_ref(), approved.as_ref()))
            }
            Self::Plugin(app) => app.autolaunch().is_enabled().map_err(|e| e.to_string()),
            Self::Unavailable(reason) => Err(reason.clone()),
        }
    }

    /// `Err` = a sentence in `lang` for the person (failure box) or the LLM (invoke); the detail goes to the log.
    pub(crate) fn set(&self, enable: bool, lang: Lang) -> Result<(), String> {
        match self {
            Self::Registry { name, data } => {
                let ops = if enable {
                    reconcile::enable_ops(name, data)
                } else {
                    reconcile::disable_ops(name)
                };
                reconcile::apply(&SystemPorts, LOCK_WAIT, &ops).map_err(|e| {
                    tracing::warn!(
                        module = "sign_in",
                        enable,
                        "sign-in entry write failed: {e}"
                    );
                    failure_text(&e, lang)
                })
            }
            Self::Plugin(app) => {
                let manager = app.autolaunch();
                if enable {
                    manager.enable()
                } else {
                    manager.disable()
                }
                .map_err(|e| e.to_string())
            }
            Self::Unavailable(reason) => Err(reason.clone()),
        }
    }
}

/// The failure box's cause for a write that did not happen — no detail.
fn failure_text(error: &StepError, lang: Lang) -> String {
    let failure = match error {
        StepError::Busy(_) => SignInFailure::Busy,
        StepError::Failed(_) => SignInFailure::NotSaved,
    };
    ui_text::sign_in_failed(lang, failure).to_owned()
}

/// Reconcile steps 1–2 (identity, old fixed names) against the registry and `<config_dir>/install.json`, and the entry this
///   run uses. Never fails the start: a failure is logged, and an id that cannot be set up makes the entry unavailable for
///   this run. Call once, in setup, before the tray and any window.
pub(crate) fn start(app: &AppHandle, config_dir: &Path) -> SignIn {
    let install = config_dir.join(INSTALL_FILE);
    let decided = decide(
        &SystemPorts,
        startup::list_values,
        std::env::current_exe,
        || read_identity(&install),
        &new_id(),
        |identity| write_identity(&install, identity),
    );
    match decided {
        Decision::Plugin => SignIn::Plugin(app.clone()),
        Decision::Registry { name, data } => SignIn::Registry { name, data },
        Decision::Unavailable(reason) => {
            tracing::warn!(module = "sign_in", "sign-in entry unavailable: {reason}");
            SignIn::Unavailable(reason)
        }
    }
}

/// What [`start`] decided — [`SignIn`] without the app handle, so the decision is tested with fakes.
#[derive(Debug, PartialEq, Eq)]
enum Decision {
    Plugin,
    Registry { name: String, data: String },
    Unavailable(String),
}

/// [`start`] over its inputs: `list` = a key's values, `current_exe` = this exe, `stored` = `install.json` read, `store` = its
///   write.
fn decide(
    ports: &dyn Ports,
    list: impl Fn(&str) -> io::Result<Vec<StartupValue>>,
    current_exe: impl FnOnce() -> io::Result<PathBuf>,
    stored: impl FnOnce() -> io::Result<Option<Identity>>,
    new_id: &str,
    store: impl FnOnce(&Identity) -> io::Result<()>,
) -> Decision {
    let values = match (list(RUN_KEY), list(APPROVED_KEY)) {
        (Ok(run), Ok(approved)) => Some(Snapshot { run, approved }),
        (Err(e), _) | (_, Err(e)) if e.kind() == io::ErrorKind::Unsupported => {
            return Decision::Plugin;
        }
        (Err(e), _) | (_, Err(e)) => {
            tracing::warn!(
                module = "sign_in",
                "sign-in values unreadable; start reconcile skipped: {e}"
            );
            None
        }
    };
    let current = match current_exe().map(PathBuf::into_os_string) {
        Ok(exe) => match exe.into_string() {
            Ok(exe) => exe,
            Err(_) => return Decision::Unavailable("the exe path is not Unicode".to_owned()),
        },
        Err(e) => return Decision::Unavailable(format!("current_exe failed: {e}")),
    };
    let stored = match stored() {
        Ok(stored) => stored,
        Err(e) => return Decision::Unavailable(format!("{INSTALL_FILE} unreadable: {e}")),
    };
    let plan = reconcile::plan_start(
        stored.as_ref(),
        &current,
        new_id,
        values.as_ref().unwrap_or(&Snapshot::default()),
        ports,
    );
    let plan = if values.is_some() {
        plan
    } else {
        plan.without_registry()
    };
    tracing::debug!(module = "sign_in", found = ?plan.found, "start reconcile");
    match reconcile::run_start(plan, ports, LOCK_WAIT, store) {
        Ok(identity) => Decision::Registry {
            name: reconcile::value_name(&identity.id),
            data: reconcile::value_data(&current),
        },
        Err(reason) => Decision::Unavailable(reason),
    }
}

/// Reconcile step 3 — other installs' dead entries — once on a worker. Call after the tray is built. Only with our own entry
///   known: "not ours" cannot be told otherwise.
pub(crate) fn spawn_cleanup(app: &AppHandle) {
    let own = match app.try_state::<SignIn>().as_deref() {
        Some(SignIn::Registry { name, .. }) => name.clone(),
        _ => return,
    };
    tauri::async_runtime::spawn_blocking(move || match startup::list_values(RUN_KEY) {
        Ok(run) => reconcile::run_cleanup(&run, &own, &SystemPorts, LOCK_WAIT),
        Err(e) => tracing::warn!(
            module = "sign_in",
            "sign-in values unreadable; cleanup skipped: {e}"
        ),
    });
}

/// 12 lowercase hex digits (48 random bits).
fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_owned()
}

#[derive(Serialize, Deserialize)]
struct InstallFile {
    id: String,
    exe: String,
}

/// `None` = no file, or a file that is not ours (no identity: a value of this exe is adopted, else a new id is taken, and the
///   file is overwritten). Any other read failure is an `Err` — the file may still hold a good id.
fn read_identity(path: &Path) -> io::Result<Option<Identity>> {
    let text = match file::read_file_capped(path, MAX_INSTALL_BYTES, OS_HOOKS) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            tracing::warn!(module = "sign_in", "{INSTALL_FILE} unusable: {e}");
            return Ok(None);
        }
        Err(e) => return Err(e),
    };
    match serde_json::from_str::<InstallFile>(&text) {
        Ok(found) if reconcile::is_id(&found.id) => Ok(Some(Identity {
            id: found.id,
            exe: found.exe,
        })),
        _ => {
            tracing::warn!(module = "sign_in", "{INSTALL_FILE} unusable");
            Ok(None)
        }
    }
}

fn write_identity(path: &Path, identity: &Identity) -> io::Result<()> {
    let text = serde_json::to_string_pretty(&InstallFile {
        id: identity.id.clone(),
        exe: identity.exe.clone(),
    })
    .map_err(io::Error::other)?;
    file::write_atomic(path, text.as_bytes(), OS_HOOKS)
}

/// The production ports — `platform`'s registry, drive and mutex calls.
struct SystemPorts;

impl Ports for SystemPorts {
    fn root(&self, path: &Path) -> RootKind {
        platform_fs::root_kind(path)
    }

    fn exists(&self, path: &Path) -> io::Result<bool> {
        match std::fs::metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        match (platform_fs::file_identity(a), platform_fs::file_identity(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => platform_fs::same_path(a, b),
        }
    }

    fn read_run(&self, name: &str) -> io::Result<Option<ValueData>> {
        startup::read_value(RUN_KEY, name)
    }

    fn read_approved(&self, name: &str) -> io::Result<Option<ValueData>> {
        startup::read_value(APPROVED_KEY, name)
    }

    fn write(&self, op: &Op) -> io::Result<()> {
        match op {
            Op::SetRun { name, data } => startup::write_text(RUN_KEY, name, data),
            Op::SetApproved { name, bytes } => {
                startup::write_raw_if_key_exists(APPROVED_KEY, name, bytes).map(drop)
            }
            Op::DeleteRun { name } => startup::delete_value(RUN_KEY, name),
            Op::DeleteApproved { name } => startup::delete_value(APPROVED_KEY, name),
        }
    }

    // ADR-0455: any failure to take the mutex — held past the wait, or refused (another user's object of the name) — is "not
    //   taken": the write fails and nothing is changed.
    fn locked(
        &self,
        wait: Duration,
        f: &mut dyn FnMut() -> Result<(), StepError>,
    ) -> Result<(), StepError> {
        let _held =
            user_mutex::lock(MUTEX_NAME, wait).map_err(|e| StepError::Busy(e.to_string()))?;
        f()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::fake::Fake;
    use super::*;

    const EXE: &str = r"C:\Apps\Engram\engram-dashboard.exe";
    const ID: &str = "0123456789ab";
    const NEW_ID: &str = "fedcba987654";

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("engram-u1-sign-in-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_identity_file_round_trips_and_a_foreign_file_reads_as_absent() {
        let dir = scratch();
        let path = dir.join(INSTALL_FILE);
        assert_eq!(read_identity(&path).unwrap(), None, "no file");
        let identity = Identity {
            id: "0123456789ab".into(),
            exe: r"C:\Apps\é\engram-dashboard.exe".into(),
        };
        write_identity(&path, &identity).unwrap();
        assert_eq!(read_identity(&path).unwrap(), Some(identity));
        for foreign in [
            "not json",
            r#"{"id":"0123456789AB","exe":"x"}"#,
            r#"{"id":"0123","exe":"x"}"#,
            "{}",
        ] {
            std::fs::write(&path, foreign).unwrap();
            assert_eq!(read_identity(&path).unwrap(), None, "{foreign}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_write_failure_shows_its_sentence_without_the_detail() {
        for lang in Lang::ALL {
            let busy = failure_text(&StepError::Busy("held 2000 ms".into()), lang);
            let failed = failure_text(&StepError::Failed("DeleteRun: os error 5".into()), lang);
            assert_eq!(busy, ui_text::sign_in_failed(lang, SignInFailure::Busy));
            assert_eq!(
                failed,
                ui_text::sign_in_failed(lang, SignInFailure::NotSaved)
            );
            assert!(!failed.contains("DeleteRun") && !busy.contains("2000"));
        }
    }

    #[test]
    fn a_new_id_is_twelve_lowercase_hex_digits() {
        let id = new_id();
        assert!(reconcile::is_id(&id), "{id}");
        assert_ne!(id, new_id());
    }

    // The production same-file port: by identity when both can be read, by path key when either cannot.
    #[test]
    fn the_same_file_port_falls_back_to_the_path_key() {
        let dir = scratch();
        let real = dir.join("a.exe");
        std::fs::write(&real, b"x").unwrap();
        let link = dir.join(".").join("a.exe");
        assert!(
            SystemPorts.same_file(&real, &link),
            "one file by identity, two spellings"
        );
        let other = dir.join("b.exe");
        std::fs::write(&other, b"x").unwrap();
        assert!(!SystemPorts.same_file(&real, &other));

        let missing = dir.join("gone").join("a.exe");
        assert!(
            SystemPorts.same_file(&missing, &missing.clone()),
            "no identity: by path key"
        );
        assert!(!SystemPorts.same_file(&missing, &dir.join("gone").join("b.exe")));
        let spelled = PathBuf::from(missing.to_string_lossy().to_uppercase());
        assert_eq!(
            SystemPorts.same_file(&missing, &spelled),
            platform_fs::same_path(&missing, &spelled)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn values(run: &[(&str, &str)]) -> impl Fn(&str) -> io::Result<Vec<StartupValue>> {
        let run: Vec<StartupValue> = run
            .iter()
            .map(|(name, data)| StartupValue {
                name: (*name).to_owned(),
                data: ValueData::Text((*data).to_owned()),
            })
            .collect();
        move |key| {
            Ok(if key == RUN_KEY {
                run.clone()
            } else {
                Vec::new()
            })
        }
    }

    fn exe() -> io::Result<PathBuf> {
        Ok(PathBuf::from(EXE))
    }

    #[test]
    fn an_os_without_the_startup_registry_keeps_the_plugin() {
        let fake = Fake::with_files(&[EXE]);
        let read = Cell::new(false);
        let decided = decide(
            &fake,
            |_| Err(io::ErrorKind::Unsupported.into()),
            exe,
            || {
                read.set(true);
                Ok(None)
            },
            NEW_ID,
            |_| panic!("nothing stored"),
        );
        assert_eq!(decided, Decision::Plugin);
        assert!(!read.get(), "install.json is not read");
    }

    #[test]
    fn unreadable_values_skip_every_registry_step() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(
            &reconcile::value_name(ID),
            &format!("\"C:\\Old\\x.exe\" --hidden"),
        );
        let stored = Some(Identity {
            id: ID.into(),
            exe: r"C:\Old\x.exe".into(),
        });
        let decided = decide(
            &fake,
            |_| Err(io::ErrorKind::PermissionDenied.into()),
            exe,
            || Ok(stored),
            NEW_ID,
            |_| panic!("a kept id is not stored again"),
        );
        assert_eq!(
            decided,
            Decision::Registry {
                name: reconcile::value_name(ID),
                data: reconcile::value_data(EXE),
            }
        );
        assert!(fake.log.borrow().is_empty());
    }

    #[test]
    fn an_unreadable_identity_file_or_exe_path_leaves_the_entry_unavailable() {
        let fake = Fake::with_files(&[EXE]);
        let decided = decide(
            &fake,
            values(&[]),
            exe,
            || Err(io::ErrorKind::PermissionDenied.into()),
            NEW_ID,
            |_| panic!("nothing stored"),
        );
        assert!(matches!(decided, Decision::Unavailable(_)), "{decided:?}");
        let decided = decide(
            &fake,
            values(&[]),
            || Err(io::ErrorKind::NotFound.into()),
            || Ok(None),
            NEW_ID,
            |_| panic!("nothing stored"),
        );
        assert!(matches!(decided, Decision::Unavailable(_)), "{decided:?}");
    }

    #[test]
    fn a_first_start_stores_a_new_id_and_an_unstorable_one_is_unavailable() {
        let fake = Fake::with_files(&[EXE]);
        let stored = RefCell::new(None);
        let decided = decide(
            &fake,
            values(&[]),
            exe,
            || Ok(None),
            NEW_ID,
            |identity| {
                *stored.borrow_mut() = Some(identity.clone());
                Ok(())
            },
        );
        assert_eq!(
            decided,
            Decision::Registry {
                name: reconcile::value_name(NEW_ID),
                data: reconcile::value_data(EXE),
            }
        );
        assert_eq!(
            stored.borrow().as_ref().map(|i| i.id.as_str()),
            Some(NEW_ID)
        );

        let decided = decide(
            &fake,
            values(&[]),
            exe,
            || Ok(None),
            NEW_ID,
            |_| Err(io::ErrorKind::PermissionDenied.into()),
        );
        assert!(matches!(decided, Decision::Unavailable(_)), "{decided:?}");
    }
}
