//! What the phone keeps for its link, in the app's private folder: its key ([`KEY_FILE`]), and in [`LINK_FILE`] the PC it uses and its connection methods.
//! - ★Nothing falls back in silence★: a damaged file is set aside beside its name, one that could not be read is left as it is, and either is told ([`Store::problem`]).
//! - "Was connected once" is kept as the phone's ID it was connected under ([`KeptPc::connected_as`]), so a new key takes the mark back without a second write.
//! - A change is written first and taken over after: what a failed write was to change stays as it was, also in memory.
// ADR-0291 · ADR-0552 · ADR-0554

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use engram_dashboard_base::file::{self, Claim, Loaded, Parsed, Spec, WritePolicy};
use engram_dashboard_base::sync;
use engram_dashboard_base::text::hex_lower;
use engram_dashboard_protocol::peer_id::{decode_hex32, PeerId};
use engram_dashboard_transport::iroh;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::file_hooks::OS_HOOKS;

const KEY_FILE: &str = "phone-key";
/// 64 hex digits, with room for a line end.
const KEY_FILE_CAP: u64 = 128;
const LINK_FILE: &str = "phone-link.json";
const VERSION_KEY: &str = "version";
const VERSION: u64 = 1;

// ADR-0291
const SPEC: Spec = Spec {
    version_key: VERSION_KEY,
    current: VERSION,
    cap: 64 << 10,
    shape: |_, doc| kept_of(doc).map(drop),
};

/// The PC this phone uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct KeptPc {
    pub(super) id: PeerId,
    /// The person's name for it.
    pub(super) name: String,
    /// Tried beside what the connection methods find.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) address: Option<SocketAddr>,
    /// The phone's own ID at its last connection to this PC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    connected_as: Option<PeerId>,
}

impl KeptPc {
    pub(super) fn new(id: PeerId, name: String, address: Option<SocketAddr>) -> Self {
        Self {
            id,
            name,
            address,
            connected_as: None,
        }
    }
}

/// How the phone finds its PC. All off at first, as on a PC.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Methods {
    /// Same network.
    #[serde(default)]
    pub(super) lan: bool,
    #[serde(default)]
    pub(super) relay_on: bool,
    /// The relay server's URL; `None` = the default ones. Kept while `relay_on` is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) relay: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pc: Option<KeptPc>,
    #[serde(default)]
    methods: Methods,
}

fn kept_of(doc: &Map<String, Value>) -> Result<Kept, String> {
    serde_json::from_value(Value::Object(doc.clone())).map_err(|e| e.to_string())
}

/// The phone's secret key. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key([u8; 32]);

impl Key {
    pub(super) fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    fn id(&self) -> PeerId {
        PeerId::from_bytes(iroh::public_key(&self.0))
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

struct Inner {
    key: Result<Key, String>,
    kept: Kept,
    claim: Claim,
    /// Why what is kept may not be all there was.
    problem: Option<String>,
    /// Goes up with each other PC (or none) that is set — see [`Store::entry`].
    entry: u64,
}

pub(super) struct Store {
    dir: PathBuf,
    inner: Mutex<Inner>,
}

impl Store {
    /// Reads the files in `dir`; makes the key when there is none, or none that can be used.
    pub(super) fn open(dir: &Path) -> Arc<Self> {
        let (kept, claim, problem) = load_kept(&dir.join(LINK_FILE));
        let key = load_key(&dir.join(KEY_FILE));
        if let Some(why) = &problem {
            tracing::warn!(module = "phone_link", "{LINK_FILE} {why}");
        }
        if let Err(why) = &key {
            tracing::error!(module = "phone_link", "no phone key: {why}");
        }
        Arc::new(Self {
            dir: dir.to_path_buf(),
            inner: Mutex::new(Inner {
                key,
                kept,
                claim,
                problem,
                entry: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        sync::lock(&self.inner)
    }

    /// `Err` = why there is none; the phone then connects to nothing.
    pub(super) fn key(&self) -> Result<Key, String> {
        self.lock().key.clone()
    }

    /// This phone's ID, which the PC's person adds.
    pub(super) fn id(&self) -> Option<PeerId> {
        self.lock().key.as_ref().ok().map(Key::id)
    }

    pub(super) fn problem(&self) -> Option<String> {
        self.lock().problem.clone()
    }

    pub(super) fn pc(&self) -> Option<KeptPc> {
        self.lock().kept.pc.clone()
    }

    pub(super) fn methods(&self) -> Methods {
        self.lock().kept.methods.clone()
    }

    /// The number of the stored PC in this run. What is reported about a connection carries it, so a late report is not taken for the next PC's.
    #[cfg(test)]
    pub(super) fn entry(&self) -> u64 {
        self.lock().entry
    }

    /// The PC and its number, read together.
    pub(super) fn pc_entry(&self) -> Option<(KeptPc, u64)> {
        let inner = self.lock();
        inner.kept.pc.clone().map(|pc| (pc, inner.entry))
    }

    /// The phone was connected to the stored PC with the key it has now.
    pub(super) fn connected_before(&self) -> bool {
        self.connected_as(|as_id, own| as_id == own)
    }

    /// The phone was connected to the stored PC with a key it no longer has, so the PC has to add it again.
    pub(super) fn id_changed(&self) -> bool {
        self.connected_as(|as_id, own| as_id != own)
    }

    fn connected_as(&self, is: impl FnOnce(PeerId, PeerId) -> bool) -> bool {
        let inner = self.lock();
        let was = inner.kept.pc.as_ref().and_then(|pc| pc.connected_as);
        match (was, &inner.key) {
            (Some(was), Ok(key)) => is(was, key.id()),
            _ => false,
        }
    }

    /// Uses `pc` from now on. With no connection method on, a PC that was not the stored one turns Same network on.
    pub(super) fn set_pc(&self, pc: KeptPc) -> Result<(), String> {
        self.change(|kept| {
            // The mark belongs to the PC, not to how it is called or reached.
            let same = kept.pc.as_ref().filter(|old| old.id == pc.id);
            let connected_as = same.and_then(|old| old.connected_as);
            if same.is_none() && !kept.methods.lan && !kept.methods.relay_on {
                kept.methods.lan = true;
            }
            kept.pc = Some(KeptPc { connected_as, ..pc });
        })
    }

    pub(super) fn remove_pc(&self) -> Result<(), String> {
        self.change(|kept| kept.pc = None)
    }

    pub(super) fn set_methods(&self, methods: Methods) -> Result<(), String> {
        self.change(|kept| kept.methods = methods)
    }

    /// The PC with number `entry` let the phone in. Nobody waits for this one, so a failed write is logged and the mark holds for this run.
    pub(super) fn mark_connected(&self, entry: u64) {
        let mut inner = self.lock();
        let Ok(own) = inner.key.as_ref().map(Key::id) else {
            return;
        };
        if inner.entry != entry
            || !inner
                .kept
                .pc
                .as_ref()
                .is_some_and(|pc| pc.connected_as != Some(own))
        {
            return;
        }
        let mut next = inner.kept.clone();
        if let Some(pc) = &mut next.pc {
            pc.connected_as = Some(own);
        }
        match self.write(&next, inner.claim) {
            Ok(()) => inner.claim = Claim::Adopted,
            Err(e) => tracing::warn!(
                module = "phone_link",
                "the connected mark was not saved: {e}"
            ),
        }
        inner.kept = next;
    }

    /// The person asks a PC again that took this phone off its list.
    pub(super) fn forget_connected(&self) -> Result<(), String> {
        self.change(|kept| {
            if let Some(pc) = &mut kept.pc {
                pc.connected_as = None;
            }
        })
    }

    /// Gives this phone another key, so another ID. Every PC has to add it again.
    pub(super) fn new_key(&self) -> Result<(), String> {
        let mut inner = self.lock();
        inner.key = Ok(make_key(&self.dir.join(KEY_FILE))?);
        Ok(())
    }

    fn change(&self, edit: impl FnOnce(&mut Kept)) -> Result<(), String> {
        let mut inner = self.lock();
        let mut next = inner.kept.clone();
        edit(&mut next);
        if next == inner.kept {
            return Ok(());
        }
        self.write(&next, inner.claim)?;
        let id = |kept: &Kept| kept.pc.as_ref().map(|pc| (pc.id, pc.address));
        if id(&next) != id(&inner.kept) {
            inner.entry += 1;
        }
        inner.kept = next;
        inner.claim = Claim::Adopted;
        inner.problem = None;
        Ok(())
    }

    // ADR-0291 R6 · R8
    fn write(&self, kept: &Kept, claim: Claim) -> Result<(), String> {
        let path = self.dir.join(LINK_FILE);
        let mut doc = match serde_json::to_value(kept).map_err(|e| e.to_string())? {
            Value::Object(doc) => doc,
            other => return Err(format!("not an object: {other}")),
        };
        doc.insert(VERSION_KEY.to_owned(), Value::from(VERSION));
        let text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
        file::check_cap(text.len(), &SPEC).map_err(|e| e.to_string())?;
        match file::load(&path, &SPEC, OS_HOOKS).write_policy(claim) {
            WritePolicy::Write => {}
            WritePolicy::CopyAsideFirst => {
                file::copy_aside(&path, OS_HOOKS)
                    .map_err(|e| format!("could not set the old file aside: {e}"))?;
            }
            WritePolicy::Refuse(why) => return Err(format!("{LINK_FILE} left as it is ({why:?})")),
        }
        file::write_atomic(&path, text.as_bytes(), OS_HOOKS).map_err(|e| e.to_string())
    }
}

fn load_kept(path: &Path) -> (Kept, Claim, Option<String>) {
    let (claim, problem) = match file::load(path, &SPEC, OS_HOOKS) {
        Loaded::Missing => (Claim::NotYet, None),
        Loaded::Parsed(Parsed::Usable { doc, .. }) => match kept_of(&doc) {
            Ok(kept) => return (kept, Claim::Adopted, None),
            Err(why) => (Claim::NotYet, Some(format!("is damaged: {why}"))),
        },
        Loaded::Parsed(Parsed::Unusable(why)) => {
            (Claim::NotYet, Some(format!("is damaged: {why}")))
        }
        Loaded::Parsed(Parsed::Newer { found }) => (
            Claim::NotYet,
            Some(format!("was written by a newer app (version {found})")),
        ),
        Loaded::Failed(e) => (Claim::NotYet, Some(format!("could not be read: {e}"))),
    };
    (Kept::default(), claim, problem)
}

/// The key at `path`. A file that holds none is set aside and a new key made; one that could not be read is left alone, because it may be fine.
fn load_key(path: &Path) -> Result<Key, String> {
    match file::read_file_capped(path, KEY_FILE_CAP, OS_HOOKS) {
        Ok(text) => {
            if let Some(key) = decode_hex32(text.trim()) {
                return Ok(Key(key));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return make_key(path),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
        Err(e) => return Err(format!("{KEY_FILE} could not be read: {e}")),
    }
    tracing::error!(
        module = "phone_link",
        "{KEY_FILE} holds no key; set aside, making a new one"
    );
    if let Err(e) = file::copy_aside(path, OS_HOOKS) {
        tracing::warn!(module = "phone_link", "{KEY_FILE} not set aside: {e}");
    }
    make_key(path)
}

fn make_key(path: &Path) -> Result<Key, String> {
    let key = iroh::generate_secret_key();
    file::write_atomic(path, hex_lower(&key).as_bytes(), OS_HOOKS)
        .map_err(|e| format!("{KEY_FILE} could not be written: {e}"))?;
    Ok(Key(key))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in super::super) fn store() -> (tempfile::TempDir, Arc<Store>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path());
        (dir, store)
    }

    pub(in super::super) fn pc(n: u8) -> KeptPc {
        KeptPc::new(
            PeerId::from_bytes(iroh::public_key(&[n; 32])),
            format!("pc {n}"),
            None,
        )
    }

    fn aside(dir: &Path, name: &str) -> bool {
        std::fs::read_dir(dir).unwrap().any(|entry| {
            let found = entry.unwrap().file_name();
            let found = found.to_string_lossy();
            found.starts_with(name) && found.contains("corrupt")
        })
    }

    #[test]
    fn everything_kept_is_there_after_a_restart() {
        let (dir, store) = store();
        let wanted = KeptPc {
            address: Some("192.168.0.7:47120".parse().unwrap()),
            ..pc(1)
        };
        store.set_pc(wanted).unwrap();
        store.mark_connected(store.entry());
        store
            .set_methods(Methods {
                lan: false,
                relay_on: true,
                relay: Some("https://relay.example".into()),
            })
            .unwrap();

        let again = Store::open(dir.path());
        assert_eq!(again.key(), store.key());
        assert!(again.id().is_some());
        assert_eq!(again.pc(), store.pc());
        assert_eq!(again.methods(), store.methods());
        assert!(again.connected_before());
        assert_eq!(again.problem(), None);
    }

    #[test]
    fn a_first_pc_turns_same_network_on_and_no_other_method_is_touched() {
        let (_dir, store) = store();
        assert_eq!(store.methods(), Methods::default());
        store.set_pc(pc(1)).unwrap();
        assert!(store.methods().lan);

        let relay_only = Methods {
            lan: false,
            relay_on: true,
            relay: None,
        };
        store.set_methods(relay_only.clone()).unwrap();
        store.set_pc(pc(2)).unwrap();
        assert_eq!(store.methods(), relay_only);

        // Switched off by the person, and the PC only renamed.
        store.set_methods(Methods::default()).unwrap();
        store
            .set_pc(KeptPc {
                name: "desk".into(),
                ..pc(2)
            })
            .unwrap();
        assert_eq!(store.methods(), Methods::default());
    }

    #[test]
    fn the_connected_mark_follows_the_pc_and_the_key() {
        let (_dir, store) = store();
        store.set_pc(pc(1)).unwrap();
        assert!(!store.connected_before());
        store.mark_connected(store.entry());
        assert!(store.connected_before());

        // Another name or address: the same PC.
        store
            .set_pc(KeptPc {
                name: "desk".into(),
                address: Some("10.0.0.2:1".parse().unwrap()),
                ..pc(1)
            })
            .unwrap();
        assert!(store.connected_before());

        store.new_key().unwrap();
        assert!(!store.connected_before());
        assert!(store.id_changed(), "the PC has to add it again");
        store.mark_connected(store.entry());
        assert!(store.connected_before() && !store.id_changed());

        store.set_pc(pc(2)).unwrap();
        assert!(!store.connected_before() && !store.id_changed());
    }

    #[test]
    fn a_late_connected_report_does_not_mark_the_next_pc() {
        let (_dir, store) = store();
        store.set_pc(pc(1)).unwrap();
        let first = store.entry();
        store.set_pc(pc(2)).unwrap();
        store.mark_connected(first);
        assert!(!store.connected_before());
    }

    #[test]
    fn a_damaged_key_is_set_aside_and_a_new_one_made() {
        let (dir, store) = store();
        store.set_pc(pc(1)).unwrap();
        store.mark_connected(store.entry());
        for junk in [b"not a key".to_vec(), vec![0xff; 32], vec![b'a'; 4096]] {
            std::fs::write(dir.path().join(KEY_FILE), &junk).unwrap();
            let again = Store::open(dir.path());
            assert!(again.id().is_some_and(|id| Some(id) != store.id()));
            assert!(!again.connected_before() && again.id_changed());
            assert!(aside(dir.path(), KEY_FILE));
            assert_eq!(
                Store::open(dir.path()).key(),
                again.key(),
                "the new one stays"
            );
        }
    }

    #[test]
    fn a_key_that_could_not_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in its place fails to read, and is no key of another shape.
        std::fs::create_dir(dir.path().join(KEY_FILE)).unwrap();
        let store = Store::open(dir.path());
        assert!(store.key().is_err() && store.id().is_none());
        assert!(dir.path().join(KEY_FILE).is_dir());
        assert!(!aside(dir.path(), KEY_FILE));
    }

    #[test]
    fn a_damaged_link_file_is_told_and_set_aside_only_when_it_is_written_over() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(LINK_FILE), "{ \"pc\": 7 }").unwrap();
        let store = Store::open(dir.path());
        assert!(store.problem().is_some_and(|why| why.contains("damaged")));
        assert_eq!(store.pc(), None);
        assert!(!aside(dir.path(), LINK_FILE));

        store.set_pc(pc(1)).unwrap();
        assert!(aside(dir.path(), LINK_FILE));
        assert_eq!(store.problem(), None);
        assert_eq!(Store::open(dir.path()).pc(), store.pc());
    }

    #[test]
    fn a_link_file_of_a_newer_app_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let newer = "{ \"version\": 2 }";
        std::fs::write(dir.path().join(LINK_FILE), newer).unwrap();
        let store = Store::open(dir.path());
        assert!(store.problem().is_some());
        assert!(store.set_pc(pc(1)).is_err());
        assert_eq!(store.pc(), None, "a refused change changes nothing");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(LINK_FILE)).unwrap(),
            newer
        );
    }

    #[test]
    fn the_key_is_not_printed() {
        let (_dir, store) = store();
        let key = store.key().unwrap();
        let shown = format!("{key:?} {:?}", store.key());
        assert!(!shown.contains(&hex_lower(key.expose())), "{shown}");
    }
}
