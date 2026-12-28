//! What the phone keeps for its link, in the app's private folder: its key ([`KEY_FILE`]), and in [`LINK_FILE`] the PC it uses and its connection methods.
//! - ★Nothing falls back in silence★: a damaged file is set aside beside its name — and stays as it is when that fails — one that could not be read is left as it is, and each is told
//!   ([`View::problem`]); so is a mark that could not be saved, and every new ID the person did not ask for. One case reads as a first start and is not told: the key is gone and [`LINK_FILE`] too.
//! - "Was connected once" is kept as the phone's ID it was connected under ([`KeptPc::connected_as`]), so a new key takes the mark back without a second write.
//! - ★A change is written first and taken over after★ ([`Store::change`]): what a failed write was to change stays as it was, also in memory. The caller says where the taking over runs.
//! - ★Two locks★: `writing` is held through a file write and orders the writers; `inner` is a leaf, never held over a file, so the connection driver may read ([`Store::connected_before`],
//!   [`Store::pc_entry`]) and mark ([`Store::connected`]) without waiting for a disk. `writing` first, then `inner`.
//! - ★What is reported about a connection carries the number of the admission it asked for★ ([`Store::pc_entry`]): another PC, another key and "ask again" each make a new one, so a late
//!   report changes nothing.
// ADR-0291 · ADR-0552 · ADR-0554

use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use engram_dashboard_base::file::{self, Claim, Loaded, Parsed, Spec, WritePolicy};
use engram_dashboard_base::sync;
use engram_dashboard_base::text::hex_lower;
use engram_dashboard_platform::process::pid_alive;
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
    /// The phone's own ID when this PC was added here or last connected to: the one the PC's person was given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    known_as: Option<PeerId>,
}

impl KeptPc {
    pub(super) fn new(id: PeerId, name: String, address: Option<SocketAddr>) -> Self {
        Self {
            id,
            name,
            address,
            connected_as: None,
            known_as: None,
        }
    }

    /// What a connection depends on; the name is the person's only.
    fn target(&self) -> (PeerId, Option<SocketAddr>) {
        (self.id, self.address)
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

    #[cfg(test)]
    pub(super) fn of(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

/// One change of what is kept.
#[derive(Debug, Clone)]
pub(super) enum Edit {
    /// Use this PC from now on. A PC that was not the stored one turns Same network on, whatever methods are on.
    // ADR-0548 decision 5
    Pc(KeptPc),
    NoPc,
    Methods(Methods),
    /// The person asks a PC again that took this phone off its list.
    AskAgain,
}

impl Edit {
    fn apply(&self, kept: &mut Kept, own: Option<PeerId>) {
        match self {
            Edit::Pc(pc) => {
                // The mark belongs to the PC, not to how it is called or reached.
                let same = kept.pc.as_ref().filter(|old| old.id == pc.id);
                let (connected_as, known_as) = match same {
                    Some(old) => (old.connected_as, old.known_as),
                    None => (None, own),
                };
                if same.is_none() {
                    kept.methods.lan = true;
                }
                kept.pc = Some(KeptPc {
                    connected_as,
                    known_as,
                    ..pc.clone()
                });
            }
            Edit::NoPc => kept.pc = None,
            Edit::Methods(methods) => kept.methods = methods.clone(),
            Edit::AskAgain => {
                if let Some(pc) = &mut kept.pc {
                    pc.connected_as = None;
                }
            }
        }
    }
}

/// What a change means for the connection there is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    Stays,
    /// The same PC is asked anew: with another ID, or after it took this phone off.
    AskAnew,
    AnotherPc,
}

/// A change that is on disk. [`Self::take_over`] makes it what the store answers; until then everything reads as before.
pub(super) struct Written {
    pub(super) link: Link,
    /// Does not block.
    pub(super) take_over: Box<dyn FnOnce() + Send>,
}

/// Everything the page and the endpoint read, as it was at one moment.
#[derive(Debug, Clone)]
pub(super) struct View {
    /// `Err` = why there is none; the phone then connects to nothing.
    pub(super) key: Result<Key, String>,
    /// This phone's ID, which the PC's person adds.
    pub(super) id: Option<PeerId>,
    pub(super) pc: Option<KeptPc>,
    pub(super) methods: Methods,
    /// The phone was connected to the stored PC with the key it has now.
    pub(super) connected_before: bool,
    /// The stored PC was given another ID than the phone has now, so it has to add it again.
    pub(super) id_changed: bool,
    /// Why the key, the settings or the mark are not what they should be.
    pub(super) problem: Option<String>,
}

#[derive(Default)]
struct Problems {
    /// The phone has a new key nobody asked for.
    new_id: Option<String>,
    /// [`LINK_FILE`] was not all there was.
    link: Option<String>,
    /// The connected mark is not on disk.
    mark: Option<String>,
}

struct Inner {
    key: Result<Key, String>,
    kept: Kept,
    claim: Claim,
    problems: Problems,
    /// The connected mark was set and is not on disk yet.
    mark_unsaved: bool,
    /// See [`Store::pc_entry`].
    admission: u64,
}

impl Inner {
    /// [`LINK_FILE`] holds `kept` now.
    fn is_on_disk(&mut self, kept: &Kept) {
        self.claim = Claim::Adopted;
        self.problems.link = None;
        self.mark_unsaved = self.kept != *kept;
        if !self.mark_unsaved {
            self.problems.mark = None;
        }
    }

    fn own(&self) -> Option<PeerId> {
        self.key.as_ref().ok().map(Key::id)
    }

    fn connected_before(&self) -> bool {
        let was = self.kept.pc.as_ref().and_then(|pc| pc.connected_as);
        was.is_some() && was == self.own()
    }
}

pub(super) struct Store {
    dir: PathBuf,
    writing: Mutex<()>,
    inner: Mutex<Inner>,
}

impl Store {
    /// Reads the files in `dir`; makes the key when there is none, or none that can be used. Call it once in a run: it removes what a killed write left.
    pub(super) fn open(dir: &Path) -> Arc<Self> {
        sweep(dir);
        let link_file = dir.join(LINK_FILE);
        // The key is made before anything is kept, so a link file without a key means the key was lost.
        let used_before = link_file.exists();
        let (kept, claim, link) = load_kept(&link_file);
        let (key, new_id) = load_key(&dir.join(KEY_FILE), used_before);
        if let Some(why) = &link {
            tracing::warn!(module = "phone_link", "{LINK_FILE} {why}");
        }
        if let Some(why) = &new_id {
            tracing::error!(module = "phone_link", "{why}");
        }
        if let Err(why) = &key {
            tracing::error!(module = "phone_link", "no phone key: {why}");
        }
        Arc::new(Self {
            dir: dir.to_path_buf(),
            writing: Mutex::default(),
            inner: Mutex::new(Inner {
                key,
                kept,
                claim,
                problems: Problems {
                    new_id,
                    link,
                    mark: None,
                },
                mark_unsaved: false,
                admission: 0,
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        sync::lock(&self.inner)
    }

    pub(super) fn view(&self) -> View {
        let inner = self.lock();
        let id = inner.own();
        let known_as = inner.kept.pc.as_ref().and_then(|pc| pc.known_as);
        let Problems { new_id, link, mark } = &inner.problems;
        let problems: Vec<&str> = [
            inner.key.as_ref().err(),
            new_id.as_ref(),
            link.as_ref(),
            mark.as_ref(),
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
        View {
            key: inner.key.clone(),
            id,
            pc: inner.kept.pc.clone(),
            methods: inner.kept.methods.clone(),
            connected_before: inner.connected_before(),
            id_changed: id.is_some() && known_as.is_some() && known_as != id,
            problem: (!problems.is_empty()).then(|| problems.join("; ")),
        }
    }

    /// The stored PC, and the number in this run of what the phone asks it for: a link as this ID, since the person last asked.
    pub(super) fn pc_entry(&self) -> Option<(KeptPc, u64)> {
        let inner = self.lock();
        inner.kept.pc.clone().map(|pc| (pc, inner.admission))
    }

    /// The phone was connected to the stored PC with the key it has now.
    pub(super) fn connected_before(&self) -> bool {
        self.lock().connected_before()
    }

    /// The PC let the phone in on what it asked for under `admission`. `true` = the mark is not on disk yet: [`Self::save_mark`] has to follow, off the driver.
    pub(super) fn connected(&self, admission: u64) -> bool {
        let mut inner = self.lock();
        let Some(own) = inner.own() else {
            return false;
        };
        if inner.admission != admission {
            return false;
        }
        let Some(pc) = &mut inner.kept.pc else {
            return false;
        };
        if pc.connected_as != Some(own) {
            pc.connected_as = Some(own);
            pc.known_as = Some(own);
            inner.mark_unsaved = true;
            // The PC knows the new ID now.
            inner.problems.new_id = None;
        }
        inner.mark_unsaved
    }

    #[cfg(test)]
    pub(super) fn hold_writing(&self) -> MutexGuard<'_, ()> {
        sync::lock(&self.writing)
    }

    /// Writes the mark [`Self::connected`] set. Nobody waits for it, so a failure is told as the store's problem; the mark holds for this run, and the next connection tries again.
    pub(super) fn save_mark(&self) {
        let _writing = sync::lock(&self.writing);
        let (kept, claim) = {
            let inner = self.lock();
            if !inner.mark_unsaved {
                return;
            }
            (inner.kept.clone(), inner.claim)
        };
        match self.write(&kept, claim) {
            Ok(()) => self.lock().is_on_disk(&kept),
            Err(e) => {
                tracing::warn!(
                    module = "phone_link",
                    "the connected mark was not saved: {e}"
                );
                self.lock().problems.mark = Some(format!(
                    "that the PC let this phone in could not be saved, so after a restart the phone would not know it was removed: {e}"
                ));
            }
        }
    }

    /// Writes `edit`, then hands it to `then`, which runs [`Written::take_over`] — here or on another thread, but before it returns, because the next writer waits for `then` only.
    /// `Err` = nothing changed, and `then` was not called.
    pub(super) fn change(
        self: &Arc<Self>,
        edit: Edit,
        then: impl FnOnce(Written),
    ) -> Result<(), String> {
        let _writing = sync::lock(&self.writing);
        let (next, claim, link, write) = {
            let inner = self.lock();
            let mut next = inner.kept.clone();
            edit.apply(&mut next, inner.own());
            let target = |kept: &Kept| kept.pc.as_ref().map(KeptPc::target);
            let link = if target(&next) != target(&inner.kept) || matches!(edit, Edit::NoPc) {
                Link::AnotherPc
            } else if matches!(edit, Edit::AskAgain) {
                Link::AskAnew
            } else {
                Link::Stays
            };
            let write = next != inner.kept || inner.mark_unsaved;
            (next, inner.claim, link, write)
        };
        if write {
            self.write(&next, claim)?;
        }
        let store = self.clone();
        then(Written {
            link,
            take_over: Box::new(move || {
                let mut inner = store.lock();
                let own = inner.own();
                // On what is kept now, not on what was written: a mark may have come in between, and its own save follows.
                edit.apply(&mut inner.kept, own);
                if write {
                    inner.is_on_disk(&next);
                }
                if link != Link::Stays {
                    inner.admission += 1;
                }
            }),
        });
        Ok(())
    }

    /// Gives this phone another key, so another ID; every PC has to add it again. `then` and `Err` as in [`Self::change`]. A key file that holds no key is set aside first.
    pub(super) fn new_key(self: &Arc<Self>, then: impl FnOnce(Written)) -> Result<(), String> {
        let _writing = sync::lock(&self.writing);
        let path = self.dir.join(KEY_FILE);
        if self.lock().key.is_err() && path.exists() {
            file::copy_aside(&path, OS_HOOKS)
                .map_err(|e| format!("could not set the old {KEY_FILE} aside: {e}"))?;
        }
        let key = make_key(&path)?;
        let store = self.clone();
        then(Written {
            link: Link::AskAnew,
            take_over: Box::new(move || {
                let mut inner = store.lock();
                inner.key = Ok(key);
                inner.problems.new_id = None;
                inner.admission += 1;
            }),
        });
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

fn sweep(dir: &Path) {
    let failed = match file::sweep_temps(dir, &[KEY_FILE, LINK_FILE], pid_alive) {
        Ok(swept) => swept.into_iter().find_map(|(_, removed)| removed.err()),
        Err(e) => Some(e),
    };
    if let Some(e) = failed {
        tracing::warn!(
            module = "phone_link",
            "leftover temp files not removed: {e}"
        );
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

/// The key at `path`, and what the person has to hear when it is a new one in place of another (`used_before` = there was one). A file that holds none is set aside and a new key made; when it
/// cannot be set aside it stays, and there is no key. One that could not be read is left alone, because it may be fine.
// ADR-0291
fn load_key(path: &Path, used_before: bool) -> (Result<Key, String>, Option<String>) {
    match file::read_file_capped(path, KEY_FILE_CAP, OS_HOOKS) {
        Ok(text) => {
            if let Some(key) = decode_hex32(text.trim()) {
                return (Ok(Key(key)), None);
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = make_key(path);
            let lost = used_before && key.is_ok();
            return (
                key,
                lost.then(|| format!("{KEY_FILE} was gone; this phone has a new ID")),
            );
        }
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {}
        Err(e) => return (Err(format!("{KEY_FILE} could not be read: {e}")), None),
    }
    if let Err(e) = file::copy_aside(path, OS_HOOKS) {
        let why = format!(
            "{KEY_FILE} is damaged and could not be set aside, so it was left as it is: {e}"
        );
        return (Err(why), None);
    }
    let key = make_key(path);
    let told = key
        .is_ok()
        .then(|| format!("{KEY_FILE} was damaged and is set aside; this phone has a new ID"));
    (key, told)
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

    impl Store {
        /// Writes `edit` and takes it over, on this thread.
        pub(in super::super) fn set(self: &Arc<Self>, edit: Edit) {
            self.change(edit, |written| (written.take_over)()).unwrap();
        }

        fn anew(self: &Arc<Self>) {
            self.new_key(|written| (written.take_over)()).unwrap();
        }

        /// Of the stored PC.
        pub(in super::super) fn admission(&self) -> u64 {
            self.pc_entry().expect("a PC").1
        }

        fn mark(&self) {
            assert!(self.connected(self.admission()), "a new mark");
            self.save_mark();
        }
    }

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

    fn aside(dir: &Path, name: &str) -> Option<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                let found = path.file_name().unwrap().to_string_lossy();
                found.starts_with(name) && found.contains("corrupt")
            })
    }

    /// A folder where the copy would go, so setting `name` aside fails.
    fn block_aside(dir: &Path, name: &str) {
        std::fs::create_dir(dir.join(format!("{name}.corrupt"))).unwrap();
    }

    #[test]
    fn everything_kept_is_there_after_a_restart() {
        let (dir, store) = store();
        let wanted = KeptPc {
            address: Some("192.168.0.7:47120".parse().unwrap()),
            ..pc(1)
        };
        store.set(Edit::Pc(wanted));
        store.mark();
        store.set(Edit::Methods(Methods {
            lan: false,
            relay_on: true,
            relay: Some("https://relay.example".into()),
        }));

        let (now, again) = (store.view(), Store::open(dir.path()).view());
        assert_eq!(again.key, now.key);
        assert!(again.id.is_some());
        assert_eq!(again.pc, now.pc);
        assert_eq!(again.methods, now.methods);
        assert!(again.connected_before && !again.id_changed);
        assert_eq!(again.problem, None);
    }

    #[test]
    fn another_pc_turns_same_network_on_whatever_is_on_and_a_renamed_one_does_not() {
        let (_dir, store) = store();
        assert_eq!(store.view().methods, Methods::default());
        store.set(Edit::Pc(pc(1)));
        assert!(store.view().methods.lan);

        let relay_only = Methods {
            lan: false,
            relay_on: true,
            relay: None,
        };
        store.set(Edit::Methods(relay_only.clone()));
        store.set(Edit::Pc(pc(2)));
        assert_eq!(
            store.view().methods,
            Methods {
                lan: true,
                ..relay_only
            }
        );

        // Switched off by the person, and the PC only renamed.
        store.set(Edit::Methods(Methods::default()));
        store.set(Edit::Pc(KeptPc {
            name: "desk".into(),
            ..pc(2)
        }));
        assert_eq!(store.view().methods, Methods::default());
    }

    #[test]
    fn the_connected_mark_follows_the_pc_and_the_key() {
        let (_dir, store) = store();
        store.set(Edit::Pc(pc(1)));
        assert!(!store.connected_before());
        store.mark();
        assert!(store.connected_before());

        // Another name or address: the same PC.
        store.set(Edit::Pc(KeptPc {
            name: "desk".into(),
            address: Some("10.0.0.2:1".parse().unwrap()),
            ..pc(1)
        }));
        assert!(store.connected_before());

        store.anew();
        assert!(!store.connected_before());
        assert!(store.view().id_changed, "the PC has to add it again");
        store.mark();
        assert!(store.connected_before() && !store.view().id_changed);

        store.set(Edit::AskAgain);
        assert!(!store.connected_before() && !store.view().id_changed);
        store.set(Edit::Pc(pc(2)));
        assert!(!store.connected_before() && !store.view().id_changed);
    }

    #[test]
    fn a_late_connected_report_marks_nothing_once_the_phone_asks_for_something_else() {
        let changes: [(&str, fn(&Arc<Store>)); 4] = [
            ("another PC", |store| store.set(Edit::Pc(pc(2)))),
            ("another address", |store| {
                store.set(Edit::Pc(KeptPc {
                    address: Some("10.0.0.2:1".parse().unwrap()),
                    ..pc(1)
                }))
            }),
            ("a new key", |store| store.anew()),
            ("asked again", |store| store.set(Edit::AskAgain)),
        ];
        for (what, change) in changes {
            let (dir, store) = store();
            store.set(Edit::Pc(pc(1)));
            let first = store.admission();
            change(&store);
            assert!(!store.connected(first), "{what}");
            assert!(!store.connected_before(), "{what}");
            store.save_mark();
            assert!(!Store::open(dir.path()).connected_before(), "{what}");
            assert!(store.connected(store.admission()), "{what}: its own report");
        }
    }

    // The driver marks at any moment, also while a change is on its way to the disk.
    #[test]
    fn a_mark_that_comes_while_a_change_is_written_is_kept_and_saved() {
        let (dir, store) = store();
        store.set(Edit::Pc(pc(1)));
        let relay = Methods {
            relay_on: true,
            ..Methods::default()
        };
        store
            .change(Edit::Methods(relay.clone()), |written| {
                assert!(store.connected(store.admission()));
                (written.take_over)();
            })
            .unwrap();
        assert!(store.connected_before());
        assert_eq!(store.view().methods, relay);
        assert!(!Store::open(dir.path()).connected_before());
        store.save_mark();
        assert!(Store::open(dir.path()).connected_before());
    }

    #[test]
    fn a_change_reads_as_before_until_it_is_taken_over_and_a_failed_one_is_never_handed_on() {
        let (dir, store) = store();
        store.set(Edit::Pc(pc(1)));
        let before = store.pc_entry();
        store
            .change(Edit::Pc(pc(2)), |written| {
                assert_eq!(written.link, Link::AnotherPc);
                assert_eq!(store.pc_entry(), before);
                (written.take_over)();
            })
            .unwrap();
        assert_eq!(store.view().pc.map(|pc| pc.id), Some(pc(2).id));

        let before = store.pc_entry();
        std::fs::remove_file(dir.path().join(LINK_FILE)).unwrap();
        std::fs::create_dir(dir.path().join(LINK_FILE)).unwrap();
        let unreachable = |_: Written| panic!("nothing was written");
        for edit in [
            Edit::Pc(pc(3)),
            Edit::NoPc,
            Edit::Methods(Methods::default()),
        ] {
            assert!(store.change(edit, unreachable).is_err());
        }
        assert_eq!(store.pc_entry(), before);
    }

    #[test]
    fn what_a_change_means_for_the_link_is_said_with_it() {
        let (_dir, store) = store();
        let link = |edit| {
            let mut link = None;
            store
                .change(edit, |written| {
                    link = Some(written.link);
                    (written.take_over)();
                })
                .unwrap();
            link.unwrap()
        };
        assert_eq!(link(Edit::Pc(pc(1))), Link::AnotherPc);
        let renamed = KeptPc {
            name: "desk".into(),
            ..pc(1)
        };
        assert_eq!(link(Edit::Pc(renamed)), Link::Stays);
        assert_eq!(link(Edit::Methods(Methods::default())), Link::Stays);
        assert_eq!(link(Edit::AskAgain), Link::AskAnew);
        assert_eq!(link(Edit::NoPc), Link::AnotherPc);
    }

    #[test]
    fn a_mark_that_could_not_be_saved_is_told_and_tried_again_at_the_next_connection() {
        let (dir, store) = store();
        store.set(Edit::Pc(pc(1)));
        let file = dir.path().join(LINK_FILE);
        let kept = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        store.mark();
        assert!(store.connected_before(), "it holds for this run");
        let problem = store.view().problem.expect("told");
        assert!(problem.contains("could not be saved"), "{problem}");

        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, kept).unwrap();
        assert!(store.connected(store.admission()), "still to be saved");
        store.save_mark();
        assert_eq!(store.view().problem, None);
        assert!(!store.connected(store.admission()), "saved");
        assert!(Store::open(dir.path()).connected_before());
    }

    #[test]
    fn a_damaged_key_is_set_aside_and_the_new_id_is_told_whether_a_pc_knew_the_old_one_or_not() {
        for connected in [true, false] {
            let (dir, store) = store();
            store.set(Edit::Pc(pc(1)));
            if connected {
                store.mark();
            }
            for junk in [b"not a key".to_vec(), vec![0xff; 32], vec![b'a'; 4096]] {
                std::fs::write(dir.path().join(KEY_FILE), &junk).unwrap();
                let again = Store::open(dir.path());
                let view = again.view();
                assert!(view.id.is_some() && view.id != store.view().id);
                assert!(!view.connected_before && view.id_changed);
                assert!(view.problem.is_some_and(|why| why.contains("new ID")));
                let copy = aside(dir.path(), KEY_FILE).expect("set aside");
                assert_eq!(std::fs::read(copy).unwrap(), junk);

                let next = Store::open(dir.path()).view();
                assert_eq!(next.key, view.key, "the new one stays");
                assert!(next.id_changed, "and is told until the PC knows it");
            }
        }
    }

    #[test]
    fn a_lost_key_is_told_with_no_pc_added_as_well_and_a_first_start_says_nothing() {
        let (dir, store) = store();
        assert_eq!(store.view().problem, None);
        store.set(Edit::Methods(Methods {
            relay_on: true,
            ..Methods::default()
        }));
        std::fs::remove_file(dir.path().join(KEY_FILE)).unwrap();
        let again = Store::open(dir.path());
        assert!(again
            .view()
            .problem
            .is_some_and(|why| why.contains("new ID")));
        again.anew();
        assert_eq!(again.view().problem, None, "this one the person asked for");
    }

    #[test]
    fn a_damaged_key_that_cannot_be_set_aside_stays_as_it_is_and_there_is_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(KEY_FILE);
        std::fs::write(&path, "half a key").unwrap();
        block_aside(dir.path(), KEY_FILE);
        let store = Store::open(dir.path());
        let view = store.view();
        assert!(view.id.is_none() && view.problem.is_some_and(|why| why.contains("set aside")));
        assert_eq!(std::fs::read(&path).unwrap(), b"half a key");

        // Nor does the person's own "new ID" write over it.
        let refused = store.new_key(|_| panic!("nothing was written"));
        assert!(refused.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"half a key");
    }

    #[test]
    fn what_a_killed_write_left_is_gone_after_the_next_start() {
        let (dir, _) = store();
        let me = std::process::id();
        let left = [
            format!("{KEY_FILE}.tmp{me}.1"),
            format!("{KEY_FILE}.corrupt.tmp{me}.2"),
            format!("{LINK_FILE}.tmp{me}.3"),
        ];
        let stays = [
            format!("state.json.tmp{me}.4"),
            format!("{KEY_FILE}.corrupt"),
        ];
        for name in left.iter().chain(&stays) {
            std::fs::write(dir.path().join(name), "half").unwrap();
        }
        let key = std::fs::read(dir.path().join(KEY_FILE)).unwrap();
        Store::open(dir.path());
        for name in left {
            assert!(!dir.path().join(&name).exists(), "{name}");
        }
        for name in stays {
            assert!(dir.path().join(&name).exists(), "{name}");
        }
        assert_eq!(std::fs::read(dir.path().join(KEY_FILE)).unwrap(), key);
    }

    #[test]
    fn a_key_that_could_not_be_read_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        // A folder in its place fails to read, and is no key of another shape.
        std::fs::create_dir(dir.path().join(KEY_FILE)).unwrap();
        let view = Store::open(dir.path()).view();
        assert!(view.key.is_err() && view.id.is_none() && view.problem.is_some());
        assert!(dir.path().join(KEY_FILE).is_dir());
        assert_eq!(aside(dir.path(), KEY_FILE), None);
    }

    #[test]
    fn a_damaged_link_file_is_told_and_set_aside_only_when_it_is_written_over() {
        let (dir, _) = store();
        std::fs::write(dir.path().join(LINK_FILE), "{ \"pc\": 7 }").unwrap();
        let store = Store::open(dir.path());
        let view = store.view();
        assert!(view.problem.is_some_and(|why| why.contains("damaged")));
        assert_eq!(view.pc, None);
        assert_eq!(aside(dir.path(), LINK_FILE), None);

        store.set(Edit::Pc(pc(1)));
        assert!(aside(dir.path(), LINK_FILE).is_some());
        assert_eq!(store.view().problem, None);
        assert_eq!(Store::open(dir.path()).view().pc, store.view().pc);
    }

    #[test]
    fn a_link_file_of_a_newer_app_is_not_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let newer = "{ \"version\": 2 }";
        std::fs::write(dir.path().join(LINK_FILE), newer).unwrap();
        let store = Store::open(dir.path());
        assert!(store.view().problem.is_some());
        assert!(store
            .change(Edit::Pc(pc(1)), |_| panic!("nothing was written"))
            .is_err());
        assert_eq!(store.view().pc, None, "a refused change changes nothing");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(LINK_FILE)).unwrap(),
            newer
        );
    }

    #[test]
    fn the_key_is_not_printed() {
        let (_dir, store) = store();
        let key = store.view().key.unwrap();
        let shown = format!("{key:?} {:?}", store.view());
        assert!(!shown.contains(&hex_lower(key.expose())), "{shown}");
    }
}
