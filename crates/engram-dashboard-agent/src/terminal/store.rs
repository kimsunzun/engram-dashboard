//! The file of the terminals: what a daemon that starts needs to open the same shells in the same folders again. The rules of writing and of
//!   a file that cannot be read are the roster's (`persistence`, ADR-0291).
// ADR-0603

use std::path::PathBuf;

use engram_dashboard_base::file;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{ShellKind, TerminalId};
use crate::persistence::{list_shape, read_list, FileKind, FileStore, ListRead};
use crate::profile::{StoreError, StoreStatus};

/// ★Change the same-named line in `.gitignore` with it★.
pub const TERMINALS_FILE: &str = "terminals.json";

const TERMINALS: FileKind = FileKind {
    name: TERMINALS_FILE,
    list_key: "terminals",
    unknown_entry: |_| None,
    spec: file::Spec {
        version_key: "schema_version",
        current: 1,
        // `MAX_TERMINALS` entries of the longest path stay far below it.
        cap: 16 * 1024 * 1024,
        shape: terminals_shape,
    },
};

fn terminals_shape(version: u64, doc: &Map<String, Value>) -> Result<(), String> {
    list_shape::<StoredTerminal>(&TERMINALS, version, doc)
}

/// One entry of the file. Its state is not stored: after a restart every entry waits to be started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredTerminal {
    pub id: TerminalId,
    pub shell: ShellKind,
    pub cwd: String,
    /// The app shows it in a slot; an entry it does not show is not taken up again after a restart.
    pub app_shows: bool,
}

/// Where the entries are kept — a fake in tests. ★The caller serializes the saves★.
pub trait TerminalStore: Send + Sync + 'static {
    /// The whole list replaces the stored one. An `Err` is logged already; it changes nothing on disk.
    fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError>;
    /// Empty when there is no file or it cannot be used; one that cannot be used is kept aside before the next save.
    fn load(&self) -> Vec<StoredTerminal>;
    fn status(&self) -> StoreStatus;
}

pub struct FileTerminalStore {
    inner: FileStore,
}

#[derive(Serialize)]
struct TerminalsFile<'a> {
    schema_version: u64,
    terminals: &'a [StoredTerminal],
}

impl FileTerminalStore {
    /// `dir` = the daemon's `state` folder, beside the roster.
    pub fn new(dir: PathBuf) -> Self {
        Self {
            inner: FileStore::new(dir, TERMINALS),
        }
    }
}

impl TerminalStore for FileTerminalStore {
    fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError> {
        self.inner.save(
            terminals.len(),
            &TerminalsFile {
                schema_version: TERMINALS.spec.current,
                terminals,
            },
        )
    }

    fn load(&self) -> Vec<StoredTerminal> {
        self.inner.load(read_terminals).unwrap_or_default()
    }

    fn status(&self) -> StoreStatus {
        self.inner.status()
    }
}

fn read_terminals(doc: &Map<String, Value>) -> Result<(Vec<StoredTerminal>, Vec<Value>), String> {
    let ListRead { items, kept } = read_list(doc, &TERMINALS)?;
    Ok((items, kept))
}
