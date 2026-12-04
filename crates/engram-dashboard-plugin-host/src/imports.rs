//! The host imports a plugin calls (`engram:agent-harness/host`) — all bounded, none spawns a process (ADR-0438
//! decision 2). The file imports run on one helper thread per plugin with a 1 s timeout, open local files only (no UNC or
//! device path on Windows, nothing under `/proc`, `/sys` or `/dev` on Unix) and refuse what the opened handle resolves to
//! under the Engram data folder, except the plugin's own folder (ADR-0439 decision 5). The log import hands
//! messages to a bounded per-plugin queue drained by its own thread — never a synchronous file write on the guest's path.
//! Every string an import passes either way is screened by the secret rule ([`BearerSlot::admits`]): a value read for the
//! guest, or a message it logs, that holds a live bearer token is withheld — and so is every one while no bearer source is
//! set (fail-closed, `secret`).
// ADR-0438
// ADR-0439

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
#[cfg(feature = "test-support")]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent_harness_api::{DirEntry, EntryKind, LogLevel, OsKind};
use engram_dashboard_platform::fs::{self as pfs, EntryKind as FsEntryKind};
use engram_dashboard_platform::os::{host_os, HostOs};

use crate::secret::BearerSlot;

/// The largest file `read-file` answers.
pub const MAX_READ_BYTES: u64 = 1024 * 1024;
/// The most entries `list-dir` answers.
pub const MAX_LIST_ENTRIES: usize = 4096;
/// How long a file import waits for its helper.
pub const FILE_IMPORT_TIMEOUT: Duration = Duration::from_secs(1);
/// The longest log message; a longer one is cut at a character boundary.
pub const MAX_LOG_BYTES: usize = 4 * 1024;
/// Log messages one guest call may hand over; the rest are dropped and counted.
pub const MAX_LOGS_PER_CALL: u32 = 100;
/// The per-plugin log queue; a full queue drops the message.
pub const LOG_QUEUE: usize = 1000;

/// The import state one plugin keeps across its stores (a trap replaces the store, not this).
pub(crate) struct PluginImports {
    log: SyncSender<(LogLevel, String)>,
    files: FileHelper,
    /// Final path of the Engram data folder; `None` = it could not be opened, and every file import is refused.
    data_folder: Option<PathBuf>,
    /// Final path of this plugin's folder.
    own_folder: Option<PathBuf>,
    /// The registry's live-bearer source, which every import screens its strings with (secret rule).
    bearers: Arc<BearerSlot>,
    /// Test seam: every file import takes this much longer on the helper thread, like a slow disk
    ///   ([`PluginImports::delay_file_imports`]).
    #[cfg(feature = "test-support")]
    file_delay: OnceLock<Duration>,
}

/// What one guest call used — reset at the start of every call.
#[derive(Debug, Default)]
pub(crate) struct CallUse {
    pub logs: u32,
    pub dropped_logs: u32,
    /// Strings the secret rule withheld from the guest (import values, log messages) — logged once per call, never the values.
    pub withheld: u32,
    /// Time spent inside `read-file` and `list-dir` (the cap-trap exception).
    pub file_time: Duration,
}

impl PluginImports {
    pub(crate) fn new(
        plugin: &str,
        folder: &Path,
        data_folder: Option<PathBuf>,
        bearers: Arc<BearerSlot>,
    ) -> Arc<Self> {
        let (log, queue) = mpsc::sync_channel(LOG_QUEUE);
        spawn_log_drain(plugin.to_owned(), queue);
        Arc::new(Self {
            log,
            files: FileHelper::new(plugin),
            data_folder,
            own_folder: pfs::open_final(folder).ok().map(|(_, path)| path),
            bearers,
            #[cfg(feature = "test-support")]
            file_delay: OnceLock::new(),
        })
    }

    /// [`env_var`], withholding a value the secret rule withholds (ADR-0438 decision 4).
    pub(crate) fn env_var(&self, used: &mut CallUse, name: &str) -> Option<String> {
        env_var(name).filter(|value| self.admits(used, "env-var", value).is_ok())
    }

    /// [`env_vars`], leaving out a pair the secret rule withholds (ADR-0438 decision 4).
    pub(crate) fn env_vars(&self, used: &mut CallUse, prefix: &str) -> Vec<(String, String)> {
        env_vars(prefix)
            .into_iter()
            .filter(|(name, value)| {
                self.admits(used, "env-vars", name).is_ok()
                    && self.admits(used, "env-vars", value).is_ok()
            })
            .collect()
    }

    /// [`home_dir`], withheld as the secret rule says (ADR-0438 decision 4).
    pub(crate) fn home_dir(&self, used: &mut CallUse) -> Option<String> {
        home_dir().filter(|home| self.admits(used, "home-dir", home).is_ok())
    }

    /// [`BearerSlot::admits`], counting a withheld string in `used` (the runtime logs the count once per call).
    fn admits(&self, used: &mut CallUse, import: &str, text: &str) -> Result<(), String> {
        self.bearers.admits(text).map_err(|why| {
            used.withheld += 1;
            format!("{import}: {why}")
        })
    }

    /// Test seam: makes every later file import of this plugin wait `delay` on its helper thread before it runs — counted
    /// as file-import time, and inside the [`FILE_IMPORT_TIMEOUT`]. The first call wins.
    #[cfg(feature = "test-support")]
    pub(crate) fn delay_file_imports(&self, delay: Duration) {
        let _ = self.file_delay.set(delay);
    }

    /// Queues one guest message; one the secret rule withholds is dropped and counted like a full queue's.
    pub(crate) fn log(&self, used: &mut CallUse, level: LogLevel, mut msg: String) {
        if used.logs >= MAX_LOGS_PER_CALL || self.admits(used, "log", &msg).is_err() {
            used.dropped_logs += 1;
            return;
        }
        used.logs += 1;
        if msg.len() > MAX_LOG_BYTES {
            let mut cut = MAX_LOG_BYTES;
            while !msg.is_char_boundary(cut) {
                cut -= 1;
            }
            msg.truncate(cut);
        }
        match self.log.try_send((level, msg)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => {
                used.dropped_logs += 1
            }
        }
    }

    pub(crate) fn read_file(&self, used: &mut CallUse, path: String) -> Result<String, String> {
        let check = self.checker();
        let outcome = self.timed(used, move || {
            let (mut file, _) = check.open(&path)?;
            if file.metadata().map_err(|e| e.to_string())?.is_dir() {
                return Err(format!("{path} is a folder"));
            }
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(
                &mut std::io::Read::take(&mut file, MAX_READ_BYTES + 1),
                &mut bytes,
            )
            .map_err(|e| e.to_string())?;
            if bytes.len() as u64 > MAX_READ_BYTES {
                return Err(format!("{path} is larger than {MAX_READ_BYTES} bytes"));
            }
            String::from_utf8(bytes).map_err(|_| format!("{path} is not UTF-8 text"))
        });
        let (Ok(text) | Err(text)) = &outcome;
        self.admits(used, "read-file", text)?;
        // A token with NUL bytes between its characters (UTF-16 text read as UTF-8) is screened too.
        if text.contains('\0') {
            self.admits(used, "read-file", &text.replace('\0', ""))?;
        }
        outcome
    }

    pub(crate) fn list_dir(
        &self,
        used: &mut CallUse,
        path: String,
    ) -> Result<Vec<DirEntry>, String> {
        let check = self.checker();
        let outcome = self.timed(used, move || {
            let (dir, _) = check.open(&path)?;
            let entries = pfs::list_dir(&dir, MAX_LIST_ENTRIES).map_err(|e| e.to_string())?;
            Ok(entries
                .into_iter()
                .map(|(name, kind)| DirEntry {
                    // A name that is not Unicode reaches the guest with U+FFFD in place of the bad units.
                    name: name.to_string_lossy().into_owned(),
                    kind: match kind {
                        FsEntryKind::File => EntryKind::File,
                        FsEntryKind::Dir => EntryKind::Dir,
                        FsEntryKind::Link => EntryKind::Link,
                        FsEntryKind::Other => EntryKind::Other,
                    },
                })
                .collect::<Vec<_>>())
        });
        match &outcome {
            Ok(entries) => entries
                .iter()
                .try_for_each(|entry| self.admits(used, "list-dir", &entry.name))?,
            Err(why) => self.admits(used, "list-dir", why)?,
        }
        outcome
    }

    fn checker(&self) -> PathCheck {
        PathCheck {
            data_folder: self.data_folder.clone(),
            own_folder: self.own_folder.clone(),
        }
    }

    fn timed<R: Send + 'static>(
        &self,
        used: &mut CallUse,
        job: impl FnOnce() -> Result<R, String> + Send + 'static,
    ) -> Result<R, String> {
        #[cfg(feature = "test-support")]
        let job = {
            let delay = self.file_delay.get().copied().unwrap_or_default();
            move || {
                std::thread::sleep(delay);
                job()
            }
        };
        let started = Instant::now();
        let outcome = self.files.run(job);
        used.file_time += started.elapsed();
        outcome
    }
}

/// The daemon's environment variable `name`; `ENGRAM_*` names (any case) read as unset — a daemon started inside an agent
/// session holds that session's control token there (secret rule, ADR-0438 decision 4). A value that is not Unicode reads
/// as unset.
pub(crate) fn env_var(name: &str) -> Option<String> {
    if is_engram_name(name) {
        return None;
    }
    std::env::var(name).ok()
}

/// The daemon's variables whose names start with `prefix` (as spelled), `ENGRAM_*` and non-Unicode ones left out.
pub(crate) fn env_vars(prefix: &str) -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, _)| name.starts_with(prefix) && !is_engram_name(name))
        .collect()
}

/// The env-name prefix the host reserves (the secret rule), compared ASCII case-insensitively ([`is_engram_name`]).
pub(crate) const ENGRAM_PREFIX: &str = "ENGRAM_";

pub(crate) fn is_engram_name(name: &str) -> bool {
    name.get(..ENGRAM_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(ENGRAM_PREFIX))
}

pub(crate) fn home_dir() -> Option<String> {
    engram_dashboard_platform::env::home_dir()
        .and_then(|home| home.into_os_string().into_string().ok())
}

pub(crate) fn os_kind() -> OsKind {
    match host_os() {
        HostOs::Windows => OsKind::Windows,
        HostOs::Macos => OsKind::Macos,
        HostOs::Linux => OsKind::Linux,
    }
}

/// The data-folder rule for one file import, moved onto the helper thread.
struct PathCheck {
    data_folder: Option<PathBuf>,
    own_folder: Option<PathBuf>,
}

impl PathCheck {
    /// Opens `path` — a local file only ([`pfs::open_final_local`]) — and checks the path the opened handle resolves to;
    /// the caller reads through the same handle.
    fn open(&self, path: &str) -> Result<(std::fs::File, PathBuf), String> {
        if !Path::new(path).is_absolute() {
            return Err(format!("{path} is not an absolute path"));
        }
        let Some(data_folder) = &self.data_folder else {
            return Err(
                "file imports are off: the Engram data folder could not be resolved".to_owned(),
            );
        };
        let (file, final_path) =
            pfs::open_final_local(Path::new(path)).map_err(|e| e.to_string())?;
        let own = self
            .own_folder
            .as_deref()
            .is_some_and(|own| pfs::is_within(&final_path, own));
        if pfs::is_within(&final_path, data_folder) && !own {
            return Err(format!(
                "{path} is inside the Engram data folder, which plugins cannot read"
            ));
        }
        Ok((file, final_path))
    }
}

type FileJob = Box<dyn FnOnce() + Send>;

/// One helper thread per plugin. File imports are only called from the plugin's own thread, one at a time, so a helper
/// still busy when the next import starts is stuck on a job that already timed out — the import then fails at once
/// instead of queueing behind it, so stuck jobs never pile up.
struct FileHelper {
    jobs: Mutex<Sender<FileJob>>,
    busy: Arc<AtomicBool>,
}

impl FileHelper {
    fn new(plugin: &str) -> Self {
        let (jobs, queue) = mpsc::channel::<FileJob>();
        let spawned = std::thread::Builder::new()
            .name(format!("plugin-files-{plugin}"))
            .spawn(move || {
                for job in queue {
                    job();
                }
            });
        if let Err(e) = spawned {
            // The sender then has no receiver: every file import fails with the error below.
            tracing::warn!(plugin, "plugin file helper thread not started: {e}");
        }
        Self {
            jobs: Mutex::new(jobs),
            busy: Arc::new(AtomicBool::new(false)),
        }
    }

    fn run<R: Send + 'static>(
        &self,
        job: impl FnOnce() -> Result<R, String> + Send + 'static,
    ) -> Result<R, String> {
        if self.busy.load(Ordering::SeqCst) {
            return Err("an earlier file read of this plugin is still stuck".to_owned());
        }
        let (reply, answer) = mpsc::channel();
        self.busy.store(true, Ordering::SeqCst);
        let busy = self.busy.clone();
        let sent = engram_dashboard_base::sync::lock(&self.jobs).send(Box::new(move || {
            let outcome = job();
            // Cleared before the reply: the next import may start the moment the reply lands.
            busy.store(false, Ordering::SeqCst);
            let _ = reply.send(outcome);
        }));
        if sent.is_err() {
            self.busy.store(false, Ordering::SeqCst);
            return Err("the plugin file helper is not running".to_owned());
        }
        match answer.recv_timeout(FILE_IMPORT_TIMEOUT) {
            Ok(outcome) => outcome,
            Err(RecvTimeoutError::Timeout) => Err(format!(
                "the file import timed out after {} ms",
                FILE_IMPORT_TIMEOUT.as_millis()
            )),
            Err(RecvTimeoutError::Disconnected) => Err("the plugin file helper stopped".to_owned()),
        }
    }
}

/// Drains one plugin's log queue into the daemon log. Ends when the plugin's imports are dropped.
fn spawn_log_drain(plugin: String, queue: Receiver<(LogLevel, String)>) {
    let name = format!("plugin-log-{plugin}");
    let spawned = std::thread::Builder::new().name(name).spawn(move || {
        for (level, msg) in queue {
            let msg = escape_controls(&msg);
            match level {
                LogLevel::Error => tracing::error!(plugin = %plugin, "{msg}"),
                LogLevel::Warn => tracing::warn!(plugin = %plugin, "{msg}"),
                LogLevel::Info => tracing::info!(plugin = %plugin, "{msg}"),
                LogLevel::Debug => tracing::debug!(plugin = %plugin, "{msg}"),
                LogLevel::Trace => tracing::trace!(plugin = %plugin, "{msg}"),
            }
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("plugin log thread not started: {e}");
    }
}

/// Plugin text is external input: control characters (a line break forging a log line included) are written as
/// `\u{…}` escapes.
pub(crate) fn escape_controls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() {
            out.push_str(&format!("\\u{{{:x}}}", c as u32));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("engram-imports-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn final_of(path: &Path) -> PathBuf {
        pfs::open_final(path).unwrap().1
    }

    #[test]
    fn the_log_import_bounds_size_per_call_count_and_never_blocks() {
        let imports = PluginImports::new(
            "t-log",
            &std::env::temp_dir(),
            None,
            BearerSlot::none_live(),
        );
        let mut used = CallUse::default();
        imports.log(&mut used, LogLevel::Debug, "é".repeat(MAX_LOG_BYTES));
        for _ in 0..(MAX_LOGS_PER_CALL + 5) {
            imports.log(&mut used, LogLevel::Trace, "x".to_owned());
        }
        assert_eq!(used.logs, MAX_LOGS_PER_CALL);
        assert_eq!(used.dropped_logs, 6);
    }

    #[test]
    fn env_imports_hide_engram_names_in_any_case() {
        assert!(is_engram_name("ENGRAM_TOKEN"));
        assert!(is_engram_name("engram_token"));
        assert!(!is_engram_name("ENGRAMX"));
        assert!(!is_engram_name("PATH"));
        // SAFETY: the variable names are unique to this test.
        unsafe {
            std::env::set_var("ENGRAM_S522_PROBE", "secret");
            std::env::set_var("S522_PROBE_VISIBLE", "v");
        }
        assert_eq!(env_var("ENGRAM_S522_PROBE"), None);
        assert_eq!(env_var("S522_PROBE_VISIBLE").as_deref(), Some("v"));
        assert!(env_vars("ENGRAM_S522").is_empty());
        assert_eq!(
            env_vars("S522_PROBE"),
            vec![("S522_PROBE_VISIBLE".to_owned(), "v".to_owned())]
        );
    }

    #[test]
    fn file_imports_refuse_the_data_folder_but_not_the_own_plugin_folder() {
        let data = temp_dir("data");
        let own = data.join("plugins").join("mine");
        let other = data.join("daemon");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(own.join("a.txt"), "own").unwrap();
        std::fs::write(other.join("token.json"), "secret").unwrap();
        let outside = temp_dir("outside");
        std::fs::write(outside.join("b.txt"), "outside").unwrap();
        let imports = PluginImports::new(
            "t-files",
            &own,
            Some(final_of(&data)),
            BearerSlot::none_live(),
        );
        let mut used = CallUse::default();
        let text = |p: &Path| p.to_string_lossy().into_owned();
        assert_eq!(
            imports
                .read_file(&mut used, text(&own.join("a.txt")))
                .as_deref(),
            Ok("own")
        );
        assert_eq!(
            imports
                .read_file(&mut used, text(&outside.join("b.txt")))
                .as_deref(),
            Ok("outside")
        );
        let refused = imports
            .read_file(&mut used, text(&other.join("token.json")))
            .unwrap_err();
        assert!(refused.contains("data folder"), "{refused}");
        assert!(imports.list_dir(&mut used, text(&data)).is_err());
        assert!(imports.list_dir(&mut used, text(&own)).is_ok());
        // A link outside the data folder pointing into it is refused by where the handle lands.
        let link = outside.join("into-data");
        pfs::link_dir(&other, &link).unwrap();
        let through_link = imports
            .read_file(&mut used, text(&link.join("token.json")))
            .unwrap_err();
        assert!(through_link.contains("data folder"), "{through_link}");
        assert!(imports
            .read_file(&mut used, "relative.txt".to_owned())
            .is_err());
        assert!(used.file_time > Duration::ZERO);
        pfs::unlink_dir(&link).unwrap();
        std::fs::remove_dir_all(&data).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    /// The import goes through the platform's local-file rule (each refused form is tested there).
    #[test]
    fn file_imports_refuse_a_path_that_is_no_local_file() {
        let data = temp_dir("not-local-data");
        let imports = PluginImports::new(
            "t-not-local",
            &std::env::temp_dir(),
            Some(final_of(&data)),
            BearerSlot::none_live(),
        );
        let mut used = CallUse::default();
        let paths: &[&str] = match host_os() {
            HostOs::Windows => &[r"\\engram-s522.invalid\share\a.txt", r"\\.\NUL"],
            HostOs::Macos | HostOs::Linux => &["/proc/self/environ", "/dev/zero"],
        };
        for path in paths {
            let refused = imports
                .read_file(&mut used, (*path).to_owned())
                .unwrap_err();
            assert!(
                refused.contains("not a local file path"),
                "{path}: {refused}"
            );
            let refused = imports.list_dir(&mut used, (*path).to_owned()).unwrap_err();
            assert!(
                refused.contains("not a local file path"),
                "{path}: {refused}"
            );
        }
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn read_file_refuses_a_file_over_the_bound_and_text_that_is_not_utf8() {
        let dir = temp_dir("bound");
        std::fs::write(dir.join("big.txt"), vec![b'a'; MAX_READ_BYTES as usize + 1]).unwrap();
        std::fs::write(dir.join("bin.dat"), [0xff, 0xfe]).unwrap();
        let data = temp_dir("bound-data");
        let imports = PluginImports::new(
            "t-bound",
            &dir,
            Some(final_of(&data)),
            BearerSlot::none_live(),
        );
        let mut used = CallUse::default();
        let p = |name: &str| dir.join(name).to_string_lossy().into_owned();
        assert!(imports
            .read_file(&mut used, p("big.txt"))
            .unwrap_err()
            .contains("larger"));
        assert!(imports
            .read_file(&mut used, p("bin.dat"))
            .unwrap_err()
            .contains("UTF-8"));
        assert!(imports
            .read_file(&mut used, dir.to_string_lossy().into_owned())
            .unwrap_err()
            .contains("folder"));
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn a_stuck_helper_fails_later_file_imports_at_once_until_it_returns() {
        let helper = FileHelper::new("t-stuck");
        let (release, gate) = mpsc::channel::<()>();
        let started = Instant::now();
        let first = helper.run(move || {
            let _ = gate.recv();
            Ok(())
        });
        assert!(first.unwrap_err().contains("timed out"));
        assert!(started.elapsed() >= FILE_IMPORT_TIMEOUT);
        let refused_at = Instant::now();
        let second = helper.run(|| Ok(()));
        assert!(second.unwrap_err().contains("stuck"));
        assert!(
            refused_at.elapsed() < Duration::from_millis(100),
            "the refusal waited"
        );
        drop(release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while helper.busy.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline, "the helper never came back");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(helper.run(|| Ok(7)), Ok(7));
    }

    /// A reply means the helper is free: an import sent the moment the last one answered is never refused as stuck.
    /// The race is in thread timing, so many helpers run many imports on more threads than cores.
    #[test]
    fn back_to_back_file_imports_never_find_the_helper_busy() {
        let threads: Vec<_> = (0..16)
            .map(|t| {
                std::thread::spawn(move || {
                    let helper = FileHelper::new(&format!("t-back-{t}"));
                    for n in 0..2000u32 {
                        assert_eq!(helper.run(move || Ok(n)), Ok(n), "import {n} of thread {t}");
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    }

    struct Live(&'static str);

    impl crate::secret::LiveBearers for Live {
        fn appears_in(&self, text: &str) -> bool {
            text.contains(self.0)
        }
    }

    #[test]
    fn every_import_withholds_a_live_token_and_everything_while_no_source_is_set() {
        let dir = temp_dir("secret");
        let data = temp_dir("secret-data");
        let token = "tok-imports-live";
        std::fs::write(dir.join("leak.txt"), format!("x {token} y")).unwrap();
        std::fs::write(dir.join("plain.txt"), "plain").unwrap();
        std::fs::write(dir.join("split.txt"), "x tok-imp\0orts-live y").unwrap();
        let var = format!("S523B_IMPORT_{}", std::process::id());
        // SAFETY: the variable name is unique to this test.
        unsafe { std::env::set_var(&var, format!("v{token}")) };
        let p = |name: &str| dir.join(name).to_string_lossy().into_owned();

        let unset = Arc::new(BearerSlot::default());
        let imports = PluginImports::new("t-unset", &dir, Some(final_of(&data)), unset.clone());
        let mut used = CallUse::default();
        assert!(imports
            .read_file(&mut used, p("plain.txt"))
            .unwrap_err()
            .contains("no live-bearer"));
        assert!(imports
            .list_dir(&mut used, dir.to_string_lossy().into_owned())
            .is_err());
        assert_eq!(imports.env_var(&mut used, "PATH"), None);
        assert_eq!(imports.home_dir(&mut used), None);
        imports.log(&mut used, LogLevel::Info, "hello".to_owned());
        assert_eq!((used.logs, used.dropped_logs), (0, 1));
        assert_eq!(used.withheld, 5, "each withheld string is counted");

        assert!(unset.set(Arc::new(Live(token))));
        let mut used = CallUse::default();
        assert_eq!(
            imports.read_file(&mut used, p("plain.txt")).as_deref(),
            Ok("plain")
        );
        let withheld = imports.read_file(&mut used, p("leak.txt")).unwrap_err();
        assert!(
            withheld.contains("live bearer") && !withheld.contains(token),
            "{withheld}"
        );
        assert!(
            imports.read_file(&mut used, p("split.txt")).is_err(),
            "a token split by NUL bytes is caught too"
        );
        assert_eq!(imports.env_var(&mut used, &var), None);
        assert!(imports.env_vars(&mut used, "S523B_IMPORT_").is_empty());
        assert_eq!(
            imports.home_dir(&mut used),
            home_dir(),
            "a home without a token passes"
        );
        assert!(imports
            .list_dir(&mut used, dir.to_string_lossy().into_owned())
            .is_ok());
        std::fs::write(dir.join(format!("{token}.txt")), "").unwrap();
        assert!(
            imports
                .list_dir(&mut used, dir.to_string_lossy().into_owned())
                .is_err(),
            "a listed name holds the token"
        );
        imports.log(&mut used, LogLevel::Info, format!("leak {token}"));
        imports.log(&mut used, LogLevel::Info, "fine".to_owned());
        assert_eq!((used.logs, used.dropped_logs), (1, 1));
        // SAFETY: as above.
        unsafe { std::env::remove_var(&var) };
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn escape_controls_writes_line_breaks_as_escapes() {
        assert_eq!(escape_controls("a\nb\tc"), "a\\u{a}b\\u{9}c");
    }
}
