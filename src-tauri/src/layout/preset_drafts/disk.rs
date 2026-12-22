//! The draft files — one file per dirty draft in `<data>/shell/state/drafts/`, named by a digest of its key, written atomically
//! (base `file`). The store decides what to write and when (`super::PresetDrafts::checkpoint`); this part only names, encodes,
//! reads and touches files, through [`DraftDisk`] so the store's tests can fail a write.
// ADR-0338 decisions 2 · 10 (hot exit)

use std::io;
use std::path::PathBuf;

use engram_dashboard_base::file::{self, Parsed, Spec};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::file_hooks::OS_HOOKS;

/// Far above a real draft (a few KB) — a bigger file is not ours.
pub(crate) const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;

const SPEC: Spec = Spec {
    version_key: "version",
    current: 1,
    cap: MAX_FILE_BYTES,
    shape: file::any_shape,
};

/// What the draft files live on — ADR-0012 seam (production = [`DirDisk`], tests = a fake that can fail).
pub(crate) trait DraftDisk: Send + Sync {
    /// Writes `name` whole, atomically.
    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()>;
    /// Removes `name`; a file already gone is `Ok`.
    fn remove(&self, name: &str) -> io::Result<()>;
    /// Every draft file's name and text (`Err` = that file could not be read); `Err` = the folder could not be read. A folder
    /// that is not there holds nothing.
    fn read_all(&self) -> io::Result<Vec<(String, io::Result<String>)>>;
}

/// One persisted draft — the entry fields a restart continues from (`saving`, views and undo are not kept).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct DraftFile {
    pub version: u64,
    pub daemon_id: String,
    pub path: String,
    pub rev: u64,
    pub current: Map<String, Value>,
    pub baseline: Map<String, Value>,
    pub base_rev: Option<String>,
    pub baseline_unknown: bool,
}

/// The file name of a key — a digest, so any path spelling makes a valid name.
pub(crate) fn file_name(daemon_id: &str, path: &str) -> String {
    format!(
        "{}.json",
        crate::state::codec::fnv1a_hex(format!("{daemon_id}\n{path}").as_bytes())
    )
}

pub(crate) fn encode(draft: &DraftFile) -> Vec<u8> {
    // A map of JSON values with string keys always serializes.
    serde_json::to_vec(draft).expect("a draft file serializes")
}

pub(crate) fn decode(text: &str) -> Result<DraftFile, String> {
    match file::parse(text, &SPEC) {
        Parsed::Usable { doc, .. } => {
            serde_json::from_value(Value::Object(doc)).map_err(|e| e.to_string())
        }
        Parsed::Unusable(why) => Err(why),
        Parsed::Newer { found } => Err(format!("written by a newer version ({found})")),
    }
}

/// The production [`DraftDisk`] — one folder.
pub(crate) struct DirDisk {
    dir: PathBuf,
}

impl DirDisk {
    pub(crate) fn new(dir: PathBuf) -> Self {
        DirDisk { dir }
    }
}

impl DraftDisk for DirDisk {
    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        file::check_cap(bytes.len(), &SPEC)?;
        file::write_atomic(&self.dir.join(name), bytes, OS_HOOKS)
    }

    fn remove(&self, name: &str) -> io::Result<()> {
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn read_all(&self) -> io::Result<Vec<(String, io::Result<String>)>> {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if !name.ends_with(".json") || file::is_temp_name(&name) {
                continue;
            }
            let text = file::read_file_capped(&entry.path(), MAX_FILE_BYTES, OS_HOOKS);
            files.push((name, text));
        }
        Ok(files)
    }
}
