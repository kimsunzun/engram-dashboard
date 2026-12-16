//! What the plugins ask of the runtime store (ADR-0469): the adapters their manifests' `chat.adapter` keys name, as each
//! plugin's `runtime.lock.toml` pins them (the agent's `runtime::demand` types), and the install folders the store's GC
//! keeps.
//!
//! - Demands come from trusted plugins only: the store installs nothing for a plugin whose code may not run (ADR-0453).
//! - The keep set comes from every admitted plugin — not trusted, disabled or trap-disabled included — so switching a
//!   plugin off never deletes its install.
//! - A plugin whose manifest names no `chat.adapter` reads no lock.
//! - A bundled plugin's demands (the built-in plugin's in a release) are bundled-only: the store takes them from the
//!   release's bundle and never downloads them (ADR-0516).
//! - An adapter whose `package.json` + `package-lock.json` were read is kept under its lockfile's hash. It is demanded as
//!   `Locked` only when the pair passes the agent's `validate_npm_pair` against the plugin lock's registry; a refused
//!   pair is demanded as `Failed` and reported as [`LockProblem::NpmRefused`], which does not block GC (its folder is
//!   known and kept).
//! - A read the OS failed (open, metadata, read — a missing npm file, a lock that is a link to nothing, or a plugin folder
//!   gone since the scan, included) makes the read incomplete and is logged here; a plugin lock that is plainly absent,
//!   refused (over its limit, not a regular file, outside the plugin folder), not valid, or without a named adapter, and
//!   an npm file refused the same way, is a [`LockIssue`]. GC deletes nothing on either (`HarnessRegistry::gc_blocker`);
//!   [`LockProblem::NpmRefused`] is the one issue that does not block it.
// ADR-0453
// ADR-0469

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::lock::{
    validate_npm_pair, AdapterLock, PluginLock, Registry, MAX_NPM_FILE_BYTES,
};
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;

use crate::manifest::{self, FileError, Manifest};
use crate::runtime::one_line;

/// A plugin's runtime lock, next to its `plugin.toml`.
pub const PLUGIN_LOCK_FILE: &str = "runtime.lock.toml";

/// The npm manifest and lockfile in an adapter's `dir`; the install folder is named after the lockfile's SHA-256.
const NPM_MANIFEST_FILE: &str = "package.json";
const NPM_LOCK_FILE: &str = "package-lock.json";

/// The largest plugin lock read. The built-in plugin's measures about 1 KB.
const MAX_PLUGIN_LOCK_BYTES: u64 = 64 * 1024;

/// A runtime lock or npm file problem of an admitted plugin. Every kind but [`LockProblem::NpmRefused`] blocks GC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockIssue {
    pub plugin: String,
    pub problem: LockProblem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockProblem {
    /// The manifest names an adapter but the plugin has no `runtime.lock.toml`.
    Missing,
    /// The lock is refused or not valid, or lacks an adapter the manifest names, or an adapter's npm file was refused at
    /// the read (over its limit, not a regular file, outside the plugin folder); the text is shown.
    Invalid(String),
    /// An adapter's npm pair was read but `validate_npm_pair` refused it; the text is shown. Its folder is still in the
    /// keep set, so this one does not block GC.
    NpmRefused(String),
}

/// The admitted plugins' runtime needs, read once.
#[derive(Debug, Default)]
pub(crate) struct RuntimeScan {
    pub demands: Vec<RuntimeDemand>,
    pub keep: BTreeMap<RuntimeKey, LockHash>,
    pub issues: Vec<LockIssue>,
    /// No lock or npm file read failed in the OS.
    pub complete: bool,
}

/// Reads the locks of `plugins` — every admitted plugin as (manifest, folder, trusted, bundled), in scan order.
pub(crate) fn read_runtime<'a>(
    plugins: impl IntoIterator<Item = (&'a Manifest, &'a Path, bool, bool)>,
) -> RuntimeScan {
    let mut scan = RuntimeScan {
        complete: true,
        ..RuntimeScan::default()
    };
    for (manifest, folder, trusted, bundled) in plugins {
        scan.add_plugin(manifest, folder, trusted, bundled);
    }
    scan
}

enum LockRead {
    Read(PluginLock),
    Missing,
    Failed(String),
}

impl RuntimeScan {
    fn add_plugin(&mut self, manifest: &Manifest, folder: &Path, trusted: bool, bundled: bool) {
        let adapters: BTreeSet<&str> = manifest
            .agent_harnesses
            .iter()
            .filter_map(|h| h.chat.as_ref()?.adapter.as_deref())
            .collect();
        if adapters.is_empty() {
            return;
        }
        let plugin = manifest.id.as_str();
        let lock = self.read_lock(plugin, folder);
        for adapter in adapters {
            let key = match RuntimeKey::new(plugin, adapter) {
                Ok(key) => key,
                // The manifest check applies the same rule (`manifest::check_id`).
                Err(e) => {
                    self.issue(plugin, LockProblem::Invalid(e.to_string()));
                    continue;
                }
            };
            let lock = match &lock {
                LockRead::Missing => DemandLock::Missing,
                LockRead::Failed(why) => DemandLock::Failed(why.clone()),
                LockRead::Read(lock) => match lock.adapters.get(adapter) {
                    None => {
                        let why = format!("{PLUGIN_LOCK_FILE} names no adapter {adapter:?}");
                        self.issue(plugin, LockProblem::Invalid(why.clone()));
                        DemandLock::Failed(why)
                    }
                    Some(entry) => match self.npm_pair(plugin, folder, &key, &lock.registry, entry)
                    {
                        Ok(lock_hash) => DemandLock::Locked {
                            registry: lock.registry.clone(),
                            adapter: entry.clone(),
                            lock_hash,
                        },
                        Err(why) => DemandLock::Failed(why),
                    },
                },
            };
            if trusted {
                self.demands.push(RuntimeDemand {
                    key,
                    plugin_dir: folder.to_owned(),
                    lock,
                    source: if bundled {
                        DemandSource::BundledOnly
                    } else {
                        DemandSource::MayDownload
                    },
                });
            }
        }
    }

    fn read_lock(&mut self, plugin: &str, folder: &Path) -> LockRead {
        let bytes =
            match manifest::read_plugin_file(folder, PLUGIN_LOCK_FILE, MAX_PLUGIN_LOCK_BYTES) {
                Ok(bytes) => bytes,
                // Only a plainly absent file in a folder still there: a link to nothing, a probe that failed, or a folder
                //   gone since the scan is a stale or broken view.
                Err(e)
                    if e.file_missing()
                        && matches!(
                            manifest::probe_absent(&folder.join(PLUGIN_LOCK_FILE)),
                            Ok(true)
                        )
                        && std::fs::metadata(folder).is_ok() =>
                {
                    self.issue(plugin, LockProblem::Missing);
                    return LockRead::Missing;
                }
                Err(e) => {
                    return LockRead::Failed(self.unread(plugin, folder, PLUGIN_LOCK_FILE, e))
                }
            };
        let parsed = String::from_utf8(bytes)
            .map_err(|_| format!("{PLUGIN_LOCK_FILE} is not UTF-8"))
            .and_then(|text| {
                PluginLock::parse(&text).map_err(|e| format!("{PLUGIN_LOCK_FILE}: {e}"))
            });
        match parsed {
            Ok(lock) => LockRead::Read(lock),
            Err(why) => {
                self.issue(plugin, LockProblem::Invalid(why.clone()));
                LockRead::Failed(why)
            }
        }
    }

    /// Reads and validates an adapter's npm pair; `Ok` = the lockfile's hash. A pair read but refused is kept under its
    /// hash. An `Err` was recorded (incomplete or an issue) and is the demand's text.
    fn npm_pair(
        &mut self,
        plugin: &str,
        folder: &Path,
        key: &RuntimeKey,
        registry: &Registry,
        adapter: &AdapterLock,
    ) -> Result<LockHash, String> {
        let mut read = |name: &str| {
            let relative = format!("{}/{name}", adapter.dir);
            manifest::read_plugin_file(folder, &relative, MAX_NPM_FILE_BYTES)
                .map_err(|e| self.unread(plugin, folder, &relative, e))
        };
        let package_json = read(NPM_MANIFEST_FILE)?;
        let package_lock = read(NPM_LOCK_FILE)?;
        let lock_hash = LockHash::of(&package_lock);
        self.keep.insert(key.clone(), lock_hash);
        match validate_npm_pair(&package_json, &package_lock, registry) {
            Ok(_) => Ok(lock_hash),
            Err(refusal) => {
                let why = format!("{}: {refusal}", adapter.dir);
                self.issue(plugin, LockProblem::NpmRefused(why.clone()));
                Err(why)
            }
        }
    }

    /// A failed read: incomplete when the OS failed it, else a lock issue. Returns the error's text.
    fn unread(&mut self, plugin: &str, folder: &Path, file: &str, error: FileError) -> String {
        let why = error.to_string();
        match error.io_kind() {
            Some(kind) => {
                tracing::warn!(
                    plugin,
                    folder = %one_line(&folder.display().to_string()),
                    file = %one_line(file),
                    "plugin runtime lock unread: {kind}"
                );
                self.complete = false;
            }
            None => self.issue(plugin, LockProblem::Invalid(why.clone())),
        }
        why
    }

    fn issue(&mut self, plugin: &str, problem: LockProblem) {
        self.issues.push(LockIssue {
            plugin: plugin.to_owned(),
            problem,
        });
    }
}
