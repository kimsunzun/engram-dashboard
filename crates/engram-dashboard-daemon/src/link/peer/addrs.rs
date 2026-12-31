//! The last direct addresses each listed PC was reached at, and when it was last linked — `peer-addrs.<account>.<machine>.json`
//!   in the daemon state folder, beside the trusted list. Dialing tries these addresses beside the relay map (ADR-0464 decision 3), and
//!   the time is a PC row's "last connected". A listed phone has an entry too, with the time only (ADR-0552): it always dials.
//!
//! ★Not trust data★: the file is not signed and nothing here decides who a PC is — a planted address can only fail a dial, because QUIC
//!   checks the other PC's key (ADR-0464 decision 4). Its own file rules are base `file`'s (version key, cap, a newer version or a failed
//!   read = left alone, corrupt = set aside on the first write, the overwrite decision made again right before every write); an entry that
//!   does not read is dropped, never the whole file. Bounded: at most [`MAX_ADDRS`] addresses per PC, newest first, and only listed PCs
//!   and phones (the runtime drops a removed one's entry). Rewritten only when what it holds changes.

// ADR-0464, ADR-0291, ADR-0552

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::Path;

use engram_dashboard_base::file::{self, Claim, Loaded, Parsed, SaveError, Spec};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::id::PeerId;
use crate::file_hooks::OS_HOOKS;

/// Addresses kept per PC.
pub(crate) const MAX_ADDRS: usize = 4;

const FILE_VERSION: u64 = 1;
const VERSION_KEY: &str = "version";
const PCS_KEY: &str = "pcs";

// ADR-0291 R1–R7
const SPEC: Spec = Spec {
    version_key: VERSION_KEY,
    current: FILE_VERSION,
    cap: 1 << 20,
    shape,
};

/// What is kept for one PC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Entry {
    /// Newest first.
    #[serde(default)]
    addrs: Vec<SocketAddr>,
    /// Milliseconds since the Unix epoch.
    // ADR-0600 decision 3
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_connected_ms: Option<i64>,
}

/// The file's content in memory, and whether this run may write over the file found.
#[derive(Debug)]
pub(crate) struct AddrBook {
    pcs: BTreeMap<PeerId, Entry>,
    /// The file as found at load: written over only per base `file`'s table.
    claim: Claim,
    /// It holds something the file does not have yet.
    due: bool,
}

impl Default for AddrBook {
    fn default() -> Self {
        Self {
            pcs: BTreeMap::new(),
            claim: Claim::NotYet,
            due: false,
        }
    }
}

impl AddrBook {
    /// Reads the file at `path`. A missing, corrupt, newer or unreadable file reads as empty (the write rules keep the last two as they are);
    ///   the reason is returned for the caller's log.
    pub(crate) fn load(path: &Path) -> (Self, Option<String>) {
        match file::load(path, &SPEC, OS_HOOKS) {
            Loaded::Missing => (Self::default(), None),
            Loaded::Failed(e) => (Self::default(), Some(format!("could not be read: {e}"))),
            Loaded::Parsed(Parsed::Newer { found }) => (
                Self::default(),
                Some(format!("was written by a newer Engram (version {found})")),
            ),
            Loaded::Parsed(Parsed::Unusable(why)) => {
                (Self::default(), Some(format!("is damaged: {why}")))
            }
            Loaded::Parsed(Parsed::Usable { doc, .. }) => (
                Self {
                    pcs: entries(&doc),
                    claim: Claim::Adopted,
                    due: false,
                },
                None,
            ),
        }
    }

    /// `id`'s last direct addresses, newest first.
    pub(crate) fn addrs(&self, id: &PeerId) -> &[SocketAddr] {
        self.pcs.get(id).map_or(&[], |entry| &entry.addrs)
    }

    pub(crate) fn last_connected_ms(&self, id: &PeerId) -> Option<i64> {
        self.pcs.get(id).and_then(|entry| entry.last_connected_ms)
    }

    /// `addrs` reached `id` now: they go first, the older ones after, at most [`MAX_ADDRS`]. Returns whether anything changed.
    pub(crate) fn note_addrs(&mut self, id: PeerId, addrs: &[SocketAddr]) -> bool {
        if addrs.is_empty() {
            return false;
        }
        let entry = self.pcs.entry(id).or_default();
        let mut next: Vec<SocketAddr> = Vec::new();
        for addr in addrs.iter().chain(entry.addrs.iter()) {
            if !next.contains(addr) && next.len() < MAX_ADDRS {
                next.push(*addr);
            }
        }
        let changed = next != entry.addrs;
        entry.addrs = next;
        self.due |= changed;
        changed
    }

    /// `id` was linked at `at_ms`: a link came up then, or its last one ended.
    pub(crate) fn note_linked(&mut self, id: PeerId, at_ms: i64) {
        self.pcs.entry(id).or_default().last_connected_ms = Some(at_ms);
        self.due = true;
    }

    /// Keeps only the PCs and phones `listed` says yes to. Returns whether any went.
    pub(crate) fn retain(&mut self, listed: impl Fn(&PeerId) -> bool) -> bool {
        let before = self.pcs.len();
        self.pcs.retain(|id, _| listed(id));
        let went = self.pcs.len() != before;
        self.due |= went;
        went
    }

    /// Whether the file is due, once: the caller writes it, and says so when that failed ([`AddrBook::not_written`]).
    pub(crate) fn take_due(&mut self) -> bool {
        std::mem::take(&mut self.due)
    }

    /// What [`AddrBook::take_due`] handed out did not reach the file: it stays due for the next write, whatever that one is for.
    pub(crate) fn not_written(&mut self) {
        self.due = true;
    }

    /// The whole file text.
    pub(crate) fn text(&self) -> Result<String, String> {
        let mut pcs = Map::new();
        for (id, entry) in &self.pcs {
            let value = serde_json::to_value(entry).map_err(|e| e.to_string())?;
            pcs.insert(id.to_text(), value);
        }
        let mut doc = Map::new();
        doc.insert(VERSION_KEY.to_string(), Value::from(FILE_VERSION));
        doc.insert(PCS_KEY.to_string(), Value::Object(pcs));
        serde_json::to_string_pretty(&Value::Object(doc)).map_err(|e| e.to_string())
    }

    /// The claim a write made under, once it succeeded.
    pub(crate) fn claim(&self) -> Claim {
        self.claim
    }

    pub(crate) fn wrote(&mut self) {
        self.claim = Claim::Adopted;
    }
}

/// Saves `text` at `path` (base `file::save`); the error says why the file was left as it is.
// ADR-0291 R6 · R8 · R16
pub(crate) fn write(path: &Path, text: &str, claim: Claim) -> Result<(), String> {
    file::save(path, &SPEC, claim, text.as_bytes(), OS_HOOKS, |_| {}).map_err(|e| match e {
        SaveError::TooLarge(e) | SaveError::Write(e) => e.to_string(),
        SaveError::CopyAside(e) => format!("could not set the old file aside: {e}"),
        SaveError::Refused { why, .. } => format!("left as it is ({why:?})"),
    })
}

// ADR-0291 R7: the top level must be an object of PCs; a single entry that does not read is dropped at load, not the file.
fn shape(_version: u64, doc: &Map<String, Value>) -> Result<(), String> {
    match doc.get(PCS_KEY) {
        None | Some(Value::Object(_)) => Ok(()),
        Some(_) => Err("`pcs` is not an object".to_string()),
    }
}

fn entries(doc: &Map<String, Value>) -> BTreeMap<PeerId, Entry> {
    let Some(Value::Object(pcs)) = doc.get(PCS_KEY) else {
        return BTreeMap::new();
    };
    pcs.iter()
        .filter_map(|(id, value)| {
            let id = PeerId::parse(id)
                .ok()
                .filter(|parsed| parsed.to_text() == *id)?;
            let mut entry: Entry = serde_json::from_value(value.clone()).ok()?;
            entry.addrs.truncate(MAX_ADDRS);
            Some((id, entry))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> PeerId {
        PeerId::from_bytes([n; 32])
    }

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([192, 168, 0, 7], port))
    }

    struct Dir(std::path::PathBuf);

    impl Dir {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("engram-peer-addrs-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self) -> std::path::PathBuf {
            self.0.join("peer-addrs.a.m.json")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_addresses_go_first_and_at_most_max_addrs_are_kept() {
        let mut book = AddrBook::default();
        assert!(book.note_addrs(id(1), &[addr(1), addr(2)]));
        assert!(!book.note_addrs(id(1), &[addr(1)]), "nothing new");
        assert!(book.note_addrs(id(1), &[addr(3)]));
        assert_eq!(book.addrs(&id(1)), [addr(3), addr(1), addr(2)]);
        assert!(book.note_addrs(id(1), &[addr(4), addr(5)]));
        assert_eq!(book.addrs(&id(1)), [addr(4), addr(5), addr(3), addr(1)]);
        assert!(
            !book.note_addrs(id(1), &[]),
            "an empty answer changes nothing"
        );
        assert_eq!(book.addrs(&id(2)), [] as [SocketAddr; 0]);
    }

    #[test]
    fn the_book_round_trips_through_its_file() {
        let dir = Dir::new();
        let mut book = AddrBook::default();
        book.note_addrs(id(1), &[addr(1)]);
        book.note_linked(id(1), 1_700_000_000_000);
        book.note_linked(id(2), 5);
        write(&dir.file(), &book.text().unwrap(), book.claim()).unwrap();
        let (again, why) = AddrBook::load(&dir.file());
        assert_eq!(why, None);
        assert_eq!(again.addrs(&id(1)), [addr(1)]);
        assert_eq!(again.last_connected_ms(&id(1)), Some(1_700_000_000_000));
        assert_eq!(again.last_connected_ms(&id(2)), Some(5));
        assert_eq!(again.last_connected_ms(&id(3)), None);
    }

    #[test]
    fn removed_pcs_leave() {
        let mut book = AddrBook::default();
        book.note_linked(id(1), 1);
        book.note_linked(id(2), 2);
        assert!(book.retain(|pc| *pc == id(2)));
        assert!(!book.retain(|pc| *pc == id(2)));
        assert_eq!(book.last_connected_ms(&id(1)), None);
        assert_eq!(book.last_connected_ms(&id(2)), Some(2));
    }

    #[test]
    fn an_entry_that_does_not_read_is_dropped_not_the_file() {
        let dir = Dir::new();
        let good = id(1).to_text();
        let text = format!(
            r#"{{"version":1,"pcs":{{"{good}":{{"addrs":["192.168.0.7:1","192.168.0.7:2","192.168.0.7:3","192.168.0.7:4","192.168.0.7:5"]}},"nope":{{}},"{}":{{"addrs":"x"}}}}}}"#,
            id(2).to_text()
        );
        std::fs::write(dir.file(), text).unwrap();
        let (book, why) = AddrBook::load(&dir.file());
        assert_eq!(why, None);
        assert_eq!(book.addrs(&id(1)).len(), MAX_ADDRS, "capped at load");
        assert_eq!(book.addrs(&id(2)), [] as [SocketAddr; 0]);
    }

    #[test]
    fn a_damaged_file_reads_as_empty_and_is_set_aside_by_the_first_write() {
        let dir = Dir::new();
        std::fs::write(dir.file(), "not json").unwrap();
        let (mut book, why) = AddrBook::load(&dir.file());
        assert!(why.is_some());
        book.note_linked(id(1), 1);
        write(&dir.file(), &book.text().unwrap(), book.claim()).unwrap();
        assert!(dir.0.join("peer-addrs.a.m.json.corrupt").exists());
        assert_eq!(
            AddrBook::load(&dir.file()).0.last_connected_ms(&id(1)),
            Some(1)
        );
    }

    #[test]
    fn a_newer_file_is_left_alone() {
        let dir = Dir::new();
        std::fs::write(dir.file(), r#"{"version":99,"pcs":{}}"#).unwrap();
        let (book, why) = AddrBook::load(&dir.file());
        assert!(why.is_some());
        assert!(write(&dir.file(), &book.text().unwrap(), book.claim()).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.file()).unwrap(),
            r#"{"version":99,"pcs":{}}"#
        );
    }
}
