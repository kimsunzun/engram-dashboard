//! The peer state over real files in a temp folder, with the OS behind a fake: sealing tags each blob with its account (another account
//!   cannot open it, as with DPAPI), unseal errors are injected, the identity lock is a shared in-memory set and the clock is fixed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use engram_dashboard_platform::secret::UnsealError;

use super::*;
use crate::link::peer::trusted::{Helper, Permission};

mod phones;

const ACCOUNT_X: &str = "S-1-5-21-10-20-30-1001";
const ACCOUNT_Y: &str = "S-1-5-21-10-20-30-1002";
const MACHINE_1: &str = "aaaa-1111";
const MACHINE_2: &str = "bbbb-2222";

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-peer-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone, Copy)]
enum FakeUnseal {
    Unreadable,
    Transient,
    Unsupported,
}

/// The OS fake. `master` stands for the account's DPAPI master key: a blob sealed under another master does not open.
struct FakeOs {
    master: u8,
    fail: Mutex<Option<FakeUnseal>>,
    now: Mutex<SystemTime>,
    locks: Arc<Mutex<HashSet<String>>>,
}

impl FakeOs {
    fn new(master: u8, locks: Arc<Mutex<HashSet<String>>>) -> Arc<Self> {
        Arc::new(Self {
            master,
            fail: Mutex::new(None),
            now: Mutex::new(UNIX_EPOCH + Duration::from_secs(1_795_257_005)),
            locks,
        })
    }

    fn alone(master: u8) -> Arc<Self> {
        Self::new(master, Arc::default())
    }

    fn fail_unseal(&self, how: Option<FakeUnseal>) {
        *self.fail.lock().unwrap() = how;
    }
}

struct Release {
    name: String,
    locks: Arc<Mutex<HashSet<String>>>,
}

impl Drop for Release {
    fn drop(&mut self) {
        self.locks.lock().unwrap().remove(&self.name);
    }
}

impl PeerOs for FakeOs {
    fn seal(&self, secret: &[u8]) -> io::Result<Vec<u8>> {
        let mut blob = vec![b'F', self.master];
        blob.extend(secret.iter().map(|b| b ^ self.master));
        Ok(blob)
    }

    fn unseal(&self, blob: &[u8]) -> Result<Vec<u8>, UnsealError> {
        let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
        match *self.fail.lock().unwrap() {
            Some(FakeUnseal::Unreadable) => return Err(UnsealError::Unreadable(bad("bad data"))),
            Some(FakeUnseal::Transient) => {
                return Err(UnsealError::Transient(io::Error::other(
                    "master key not ready",
                )))
            }
            Some(FakeUnseal::Unsupported) => return Err(UnsealError::Unsupported),
            None => {}
        }
        match blob {
            [b'F', master, rest @ ..] if *master == self.master => {
                Ok(rest.iter().map(|b| b ^ self.master).collect())
            }
            [b'F', _, ..] => Err(UnsealError::Unreadable(bad(
                "not this account's master key",
            ))),
            _ => Err(UnsealError::Unreadable(bad("bad data"))),
        }
    }

    fn lock(&self, name: &str) -> LockAttempt {
        let mut locks = self.locks.lock().unwrap();
        if !locks.insert(name.to_string()) {
            return LockAttempt::HeldByThisAccount;
        }
        LockAttempt::Held(Box::new(Release {
            name: name.to_string(),
            locks: self.locks.clone(),
        }))
    }

    fn now(&self) -> SystemTime {
        *self.now.lock().unwrap()
    }
}

fn open(dir: &Path, account: &str, machine: &str, os: &Arc<FakeOs>) -> PeerStore {
    PeerStore::load(
        dir.to_path_buf(),
        Ok(account.to_string()),
        Ok(machine.to_string()),
        os.clone(),
    )
}

fn peer(n: u8, name: &str) -> TrustedPeer {
    TrustedPeer {
        id: PeerId::from_bytes([n; 32]),
        name: name.to_string(),
        address: None,
        permission: Permission::Mail,
    }
}

fn key_path(dir: &Path, account: &str, machine: &str) -> PathBuf {
    dir.join(format!("peer-key.{account}.{machine}"))
}

fn list_path(dir: &Path, account: &str, machine: &str) -> PathBuf {
    dir.join(format!("peers.{account}.{machine}.json"))
}

/// Accepts the list that waits (or tries to, when none does), as the question about it showed it.
fn accept_as_shown(store: &mut PeerStore) -> Result<(), PeerError> {
    let shown = store.list_to_accept().unwrap_or(ShownList {
        corrupt: false,
        list: TrustedList::default(),
    });
    store.accept_list(&shown)
}

/// Adopts `machine`'s identity, as the question about it showed its phones.
fn adopt_as_shown(store: &mut PeerStore, machine: &str) -> Result<(), PeerError> {
    let shown = store.saved_phones().get(machine).cloned();
    store.adopt(machine, &shown.unwrap_or(SavedPhones::Damaged))
}

fn names(store: &PeerStore) -> Vec<String> {
    store.peers().iter().map(|p| p.name.clone()).collect()
}

/// A loaded store with one PC listed.
fn paired(dir: &Path, os: &Arc<FakeOs>) -> PeerStore {
    let mut store = open(dir, ACCOUNT_X, MACHINE_1, os);
    store.add(peer(1, "home")).unwrap();
    store
}

// ── identity ──

#[test]
fn no_key_file_gives_a_fresh_identity_on_first_need_without_a_prompt() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::NoIdentityYet);
    assert_eq!(store.id(), None);
    assert!(
        !key_path(dir.path(), ACCOUNT_X, MACHINE_1).exists(),
        "loading creates nothing"
    );

    let id = store.ensure_identity().unwrap();
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(store.ensure_identity().unwrap(), id, "made once");
    assert!(key_path(dir.path(), ACCOUNT_X, MACHINE_1).exists());

    drop(store); // a restart — the identity lock goes with the process
    let again = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(again.status(), PeerStatus::Ready);
    assert_eq!(again.id(), Some(id));
}

/// ADR-0586 decision 1: `Blocked::State` is only for a state that blocks ([`PeerStatus::blocks`]).
#[test]
fn a_change_before_the_first_key_is_refused_with_words_of_its_own() {
    let dir = TempDir::new();
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
    let refusals = [
        store.switch_phones_off().map(drop),
        store.remove(&PeerId::from_bytes([1; 32])).map(drop),
        store.remove_phone(&PeerId::from_bytes([1; 32])).map(drop),
        store.edit(&PeerId::from_bytes([1; 32]), PeerEdit::default()),
        store.rename_phone(&PeerId::from_bytes([1; 32]), "x".to_string()),
    ];
    for refused in refusals {
        assert!(
            matches!(refused, Err(PeerError::Blocked(Blocked::Other(_)))),
            "{refused:?}"
        );
    }
    assert_eq!(store.status(), PeerStatus::NoIdentityYet);
}

/// What an agent's approved request for a new key is held against: a block other than an unreadable key, and another ID than the one its question had.
///   A person's own new key ([`PeerStore::regenerate`]) is not held against it.
// ADR-0586 decision 6
#[test]
fn an_approved_new_key_is_refused_under_a_block_and_for_another_id() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = furnished(dir.path(), &os);
    let asked = store.id();
    assert_eq!(store.check_new_key_as_asked(asked), Ok(()));
    assert_eq!(store.keys_made(), 1, "the first one");
    let made = store.regenerate().unwrap();
    assert_eq!(store.keys_made(), 2);
    assert!(matches!(
        store.check_new_key_as_asked(asked),
        Err(PeerError::NotAsShown(_))
    ));
    assert_eq!(store.check_new_key_as_asked(Some(made.id)), Ok(()));
    drop(store);

    edit_body(&list_path(dir.path(), ACCOUNT_X, MACHINE_1), |body| {
        body.replace("\"home\"", "\"evil\"")
    });
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(
        store.check_new_key_as_asked(store.id()),
        Err(PeerError::Blocked(Blocked::State(
            PeerStatus::ListChangedOutside
        )))
    );
    store.regenerate().expect("the person's own");
    drop(store);

    std::fs::write(key_path(dir.path(), ACCOUNT_X, MACHINE_1), "not a blob").unwrap();
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(store.status(), PeerStatus::KeyUnreadable(_)));
    assert_eq!(store.check_new_key_as_asked(None), Ok(()), "the way out");
}

#[test]
fn the_key_file_holds_the_sealed_blob_not_the_secret() {
    let dir = TempDir::new();
    let os = FakeOs::alone(7);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    store.ensure_identity().unwrap();
    let on_disk = std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    let secret = store.secret().unwrap().expose().to_vec();
    assert_eq!(on_disk, os.seal(&secret).unwrap());
    assert_ne!(on_disk, secret);
}

#[test]
fn a_set_network_also_makes_the_key_on_first_need() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    let network = NetworkSettings {
        port: Some(5000),
        relay: Helper::Url("https://relay.example.net".to_string()),
        ..NetworkSettings::default()
    };
    store.set_network(network.clone(), |_| {}).unwrap();
    assert!(store.id().is_some());
    drop(store);
    let again = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(again.network(), Some(&network));
}

#[test]
fn two_accounts_in_one_folder_keep_separate_keys_and_lists() {
    let dir = TempDir::new();
    let os_x = FakeOs::alone(1);
    let os_y = FakeOs::alone(2);
    let mut x = open(dir.path(), ACCOUNT_X, MACHINE_1, &os_x);
    x.add(peer(1, "home")).unwrap();
    let mut y = open(dir.path(), ACCOUNT_Y, MACHINE_1, &os_y);
    assert_eq!(
        y.status(),
        PeerStatus::NoIdentityYet,
        "x's files are not y's"
    );
    y.add(peer(2, "office")).unwrap();
    drop((x, y));

    let x = open(dir.path(), ACCOUNT_X, MACHINE_1, &os_x);
    let y = open(dir.path(), ACCOUNT_Y, MACHINE_1, &os_y);
    assert_eq!(
        (x.status(), y.status()),
        (PeerStatus::Ready, PeerStatus::Ready)
    );
    assert_ne!(x.id(), y.id());
    assert_eq!(names(&x), ["home"]);
    assert_eq!(names(&y), ["office"]);
}

#[test]
fn this_accounts_key_under_another_machine_id_asks_adopt_or_fresh_and_is_never_adopted_silently() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let old_id = paired(dir.path(), &os).id().unwrap();

    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    assert_eq!(
        moved.status(),
        PeerStatus::AdoptOrFresh {
            machines: vec![MACHINE_1.to_string()]
        }
    );
    assert_eq!(moved.id(), None);
    assert!(matches!(
        moved.ensure_identity(),
        Err(PeerError::Blocked(_))
    ));
    assert!(matches!(
        moved.add(peer(2, "x")),
        Err(PeerError::Blocked(_))
    ));
    assert!(matches!(moved.regenerate(), Err(PeerError::NotOffered(_))));
    assert!(!key_path(dir.path(), ACCOUNT_X, MACHINE_2).exists());

    // Loading again still asks — nothing was taken over meanwhile.
    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    assert!(matches!(moved.status(), PeerStatus::AdoptOrFresh { .. }));
    assert!(matches!(
        adopt_as_shown(&mut moved, "cccc-3333"),
        Err(PeerError::Invalid(_))
    ));
    adopt_as_shown(&mut moved, MACHINE_1).unwrap();
    assert_eq!(moved.status(), PeerStatus::Ready);
    assert_eq!(moved.id(), Some(old_id));
    assert_eq!(
        names(&moved),
        ["home"],
        "the list came along and its MAC holds"
    );
    assert!(
        key_path(dir.path(), ACCOUNT_X, MACHINE_1).exists(),
        "the other machine's files stay"
    );
}

#[test]
fn starting_fresh_instead_of_adopting_leaves_the_other_machines_files_alone() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let old_id = paired(dir.path(), &os).id().unwrap();
    let old_key = std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    let old_list = std::fs::read(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();

    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    let new_id = moved.start_fresh().unwrap();
    assert_ne!(new_id, old_id);
    assert_eq!(moved.status(), PeerStatus::Ready);
    assert!(moved.peers().is_empty());
    assert_eq!(
        std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap(),
        old_key
    );
    assert_eq!(
        std::fs::read(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap(),
        old_list
    );
    assert!(matches!(moved.start_fresh(), Err(PeerError::NotOffered(_))));
}

#[test]
fn adopting_a_key_this_account_cannot_open_lands_in_unreadable() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    // Same SID, another master key — a roaming copy or a forced password reset.
    let other_master = FakeOs::alone(9);
    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &other_master);
    adopt_as_shown(&mut moved, MACHINE_1).unwrap();
    assert!(matches!(
        moved.status(),
        PeerStatus::KeyUnreadable(Unreadable::NotThisAccount(_))
    ));
}

#[test]
fn files_of_other_names_are_left_untouched() {
    let dir = TempDir::new();
    let others = [
        ("agents.json", "{}"),
        ("peer-key.S-1-5-21-other.aaaa-1111", "foreign"),
        ("peers.S-1-5-21-other.aaaa-1111.json", "foreign list"),
        (
            "peer-key.S-1-5-21-10-20-30-1001.aaaa-1111.note",
            "not a key name",
        ),
    ];
    for (name, text) in others {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add(peer(2, "office")).unwrap();
    store.regenerate().unwrap();
    for (name, text) in others {
        assert_eq!(
            std::fs::read_to_string(dir.path().join(name)).unwrap(),
            text,
            "{name}"
        );
    }
}

#[test]
fn a_blob_sealed_for_another_account_is_unreadable_and_is_not_replaced_on_its_own() {
    let dir = TempDir::new();
    paired(dir.path(), &FakeOs::alone(1));
    let blob = std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(2));
    assert!(matches!(
        store.status(),
        PeerStatus::KeyUnreadable(Unreadable::NotThisAccount(_))
    ));
    assert_eq!(store.id(), None);
    assert!(matches!(
        store.ensure_identity(),
        Err(PeerError::Blocked(_))
    ));
    assert!(matches!(
        store.add(peer(2, "x")),
        Err(PeerError::Blocked(_))
    ));
    assert_eq!(
        std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap(),
        blob
    );
}

#[test]
fn an_unreadable_unseal_is_unreadable_and_any_other_unseal_error_is_transient() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let id = paired(dir.path(), &os).id().unwrap();

    os.fail_unseal(Some(FakeUnseal::Unreadable));
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(
        store.status(),
        PeerStatus::KeyUnreadable(Unreadable::NotThisAccount(_))
    ));

    os.fail_unseal(Some(FakeUnseal::Transient));
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(store.status(), PeerStatus::KeyTransient(_)));
    assert!(
        matches!(store.regenerate(), Err(PeerError::NotOffered(_))),
        "not offered for a transient failure"
    );
    assert!(store.retry(), "a transient failure is retried");
    assert!(matches!(store.status(), PeerStatus::KeyTransient(_)));
    os.fail_unseal(None);
    assert!(store.retry());
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(store.id(), Some(id), "it recovers with the old ID");
    assert!(!store.retry(), "nothing to retry once ready");

    os.fail_unseal(Some(FakeUnseal::Unsupported));
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(store.status(), PeerStatus::Unavailable(_)));
}

#[test]
fn a_missing_key_while_the_list_names_pcs_is_unreadable_and_not_recreated() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    std::fs::remove_file(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(
        store.status(),
        PeerStatus::KeyUnreadable(Unreadable::MissingUnderList)
    );
    assert!(matches!(
        store.ensure_identity(),
        Err(PeerError::Blocked(_))
    ));
    assert!(!key_path(dir.path(), ACCOUNT_X, MACHINE_1).exists());
    // The list is not checked without its key; the human-approved regenerate is offered and then the list needs accepting.
    assert_eq!(names(&store), ["home"]);
    store.regenerate().unwrap();
    assert_eq!(store.status(), PeerStatus::ListChangedOutside);
}

#[test]
fn a_corrupt_key_file_is_unreadable() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let key = key_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let cases: [(&str, Vec<u8>); 4] = [
        ("empty", Vec::new()),
        ("garbage", b"not a blob".to_vec()),
        ("31 bytes sealed", os.seal(&[5; 31]).unwrap()),
        ("over the cap", vec![b'F'; (64 << 10) + 1]),
    ];
    for (what, bytes) in cases {
        std::fs::write(&key, &bytes).unwrap();
        let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
        assert!(
            matches!(store.status(), PeerStatus::KeyUnreadable(_)),
            "{what}: {:?}",
            store.status()
        );
        assert_eq!(std::fs::read(&key).unwrap(), bytes, "{what}: left as it is");
    }
}

#[test]
fn regenerate_keeps_timestamped_backups_and_changes_the_id() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let first_id = store.id().unwrap();
    let first_blob = std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();

    let done = store.regenerate().unwrap();
    assert_eq!(done.old, Some(first_id));
    assert_ne!(done.id, first_id);
    assert_eq!(store.id(), Some(done.id));
    let first_backup = done.backup.clone().unwrap();
    assert_eq!(
        first_backup.file_name().unwrap().to_str().unwrap(),
        format!("peer-key.{ACCOUNT_X}.{MACHINE_1}.bak-20261121T103005Z")
    );
    assert_eq!(std::fs::read(&first_backup).unwrap(), first_blob);

    // A second regenerate in the same second keeps both backups.
    let second_blob = std::fs::read(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    let again = store.regenerate().unwrap();
    let second_backup = again.backup.unwrap();
    assert_ne!(second_backup, first_backup);
    assert_eq!(std::fs::read(&second_backup).unwrap(), second_blob);
    assert_eq!(std::fs::read(&first_backup).unwrap(), first_blob);
    assert_ne!(again.id, done.id);
}

// ── the list under a new key ──

/// A store whose list holds a PC, a phone and settings of its own.
fn furnished(dir: &Path, os: &Arc<FakeOs>) -> PeerStore {
    let mut store = paired(dir, os);
    store
        .add_phone(TrustedPhone {
            id: PeerId::from_bytes([9; 32]),
            name: "pixel".to_string(),
        })
        .unwrap();
    store
        .set_network(
            NetworkSettings {
                enabled: true,
                direct: true,
                port: Some(5000),
                phone_access: true,
                ..NetworkSettings::default()
            },
            |_| {},
        )
        .unwrap();
    store
}

fn whole_list(store: &PeerStore) -> TrustedList {
    TrustedList {
        peers: store.peers().to_vec(),
        phones: store.phones().to_vec(),
        network: store.network().unwrap().clone(),
    }
}

fn list_bytes(dir: &Path) -> Vec<u8> {
    std::fs::read(list_path(dir, ACCOUNT_X, MACHINE_1)).unwrap()
}

/// Three in a row, as a person who presses again: each one leaves the list in use, now and after a start.
// ADR-0585
#[test]
fn a_new_key_signs_a_list_that_passed_its_check_and_changes_nothing_in_it() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = furnished(dir.path(), &os);
    let list = whole_list(&store);
    for round in 1..=3 {
        let made = store.regenerate().unwrap();
        assert_eq!(made.list, ListUnderNewKey::InUse, "{round}");
        assert_eq!(store.status(), PeerStatus::Ready, "{round}");
        assert_eq!(whole_list(&store), list, "{round}");
        assert_eq!(store.list_to_accept(), None, "{round}");

        // The lock of the running copy is not this one's business.
        let fresh = open(dir.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
        assert_eq!(
            (fresh.status(), fresh.id()),
            (PeerStatus::Ready, Some(made.id)),
            "{round}: its MAC holds under the new key"
        );
        assert_eq!(whole_list(&fresh), list, "{round}");
    }
    store.add(peer(2, "office")).unwrap();
}

/// Nothing vouches for such a list, so a new key signs none of them: the file stays byte for byte and the question comes, now and at the next
///   start.
// ADR-0585 decision 2
#[test]
fn a_new_key_signs_no_list_that_did_not_pass_its_check() {
    type Break = fn(&Path);
    let cases: [(&str, Break); 5] = [
        ("changed outside", |dir| {
            edit_body(&list_path(dir, ACCOUNT_X, MACHINE_1), |body| {
                body.replace("\"home\"", "\"evil\"")
            })
        }),
        ("damaged", |dir| {
            std::fs::write(list_path(dir, ACCOUNT_X, MACHINE_1), "not json").unwrap()
        }),
        ("key missing", |dir| {
            std::fs::remove_file(key_path(dir, ACCOUNT_X, MACHINE_1)).unwrap()
        }),
        ("key unreadable", |dir| {
            std::fs::write(key_path(dir, ACCOUNT_X, MACHINE_1), "not a blob").unwrap()
        }),
        ("written by a newer Engram", |dir| {
            std::fs::write(list_path(dir, ACCOUNT_X, MACHINE_1), r#"{"version":5}"#).unwrap()
        }),
    ];
    for (what, damage) in cases {
        let dir = TempDir::new();
        let os = FakeOs::alone(1);
        drop(furnished(dir.path(), &os));
        damage(dir.path());
        let file = list_bytes(dir.path());
        let expected: fn(&PeerStatus) -> bool = match what {
            "damaged" => |status| matches!(status, PeerStatus::ListCorrupt(_)),
            "written by a newer Engram" => {
                |status| *status == PeerStatus::ListRefused(ListRefusal::Newer { found: 5 })
            }
            _ => |status| *status == PeerStatus::ListChangedOutside,
        };

        let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
        assert_ne!(store.status(), PeerStatus::Ready, "{what}");
        // The second one replaces a key that is loaded in every case.
        for round in 1..=2 {
            let made = store.regenerate().unwrap();
            if what == "written by a newer Engram" {
                assert!(
                    matches!(
                        made.list,
                        ListUnderNewKey::NotWritten(PeerError::Conflict(_))
                    ),
                    "{what} {round}: {:?}",
                    made.list
                );
            } else {
                assert_eq!(made.list, ListUnderNewKey::Waits, "{what} {round}");
            }
            assert!(
                expected(&store.status()),
                "{what} {round}: {:?}",
                store.status()
            );
            assert_eq!(list_bytes(dir.path()), file, "{what} {round}: not signed");
        }
        drop(store);
        let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
        assert!(expected(&store.status()), "{what}: {:?}", store.status());
    }
}

/// ★The status hides it★: while another copy holds the identity it reads "in use" and says nothing of the list, whose check decides alone.
// ADR-0585 decision 2
#[test]
fn a_new_key_signs_no_changed_list_while_the_identity_is_in_use() {
    let dir = TempDir::new();
    let locks: Arc<Mutex<HashSet<String>>> = Arc::default();
    let _first = paired(dir.path(), &FakeOs::new(1, locks.clone()));
    let copy = TempDir::new();
    for path in [key_path, list_path] {
        std::fs::copy(
            path(dir.path(), ACCOUNT_X, MACHINE_1),
            path(copy.path(), ACCOUNT_X, MACHINE_1),
        )
        .unwrap();
    }
    edit_body(&list_path(copy.path(), ACCOUNT_X, MACHINE_1), |body| {
        body.replace("\"home\"", "\"evil\"")
    });
    let file = list_bytes(copy.path());

    let mut second = open(copy.path(), ACCOUNT_X, MACHINE_1, &FakeOs::new(1, locks));
    assert_eq!(second.status(), PeerStatus::IdentityInUse);
    assert_eq!(names(&second), ["evil"]);
    assert_eq!(second.regenerate().unwrap().list, ListUnderNewKey::Waits);
    assert_eq!(list_bytes(copy.path()), file, "not signed");
    assert_eq!(second.status(), PeerStatus::ListChangedOutside);
}

/// The key stands, the answer says why the list does not, and a person's accept ends it.
// ADR-0585 decision 3
#[test]
fn a_new_key_whose_list_cannot_be_written_says_so_and_the_list_waits() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = furnished(dir.path(), &os);
    let list = whole_list(&store);
    let before = list_bytes(dir.path());
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    // A folder in the file's place refuses the write.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let made = store.regenerate().unwrap();
    assert!(
        matches!(&made.list, ListUnderNewKey::NotWritten(PeerError::Conflict(why)) if why.contains("could not be read")),
        "{:?}",
        made.list
    );
    assert_eq!(store.id(), Some(made.id), "the new key stands");
    assert_eq!(store.status(), PeerStatus::ListChangedOutside);
    assert_eq!(whole_list(&store), list, "nothing is lost in memory");

    std::fs::remove_dir(&path).unwrap();
    std::fs::write(&path, before).unwrap();
    let fresh = open(dir.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
    assert_eq!(fresh.id(), Some(made.id));
    assert_eq!(fresh.status(), PeerStatus::ListChangedOutside);
    drop(fresh);
    accept_as_shown(&mut store).unwrap();
    drop(store);
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(whole_list(&store), list);
}

/// The folder as a crash right before the list is written leaves it: the new key, the list signed with the old one.
// ADR-0585 decision 3
#[test]
fn a_crash_between_the_new_key_and_its_list_brings_the_accept_state_back() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = furnished(dir.path(), &os);
    let old_id = store.id().unwrap();
    let list = whole_list(&store);
    let hold = |store: &mut PeerStore| {
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (release, release_rx) = std::sync::mpsc::channel();
        store.write_holds.push_back((reached_tx, release_rx));
        (reached, release)
    };
    let (at_key, write_key) = hold(&mut store);
    let (at_list, write_list) = hold(&mut store);
    let crashed = TempDir::new();
    let new_id = std::thread::scope(|scope| {
        let made = scope.spawn(|| store.regenerate().unwrap());
        at_key.recv_timeout(Duration::from_secs(30)).unwrap();
        write_key.send(()).unwrap();
        at_list.recv_timeout(Duration::from_secs(30)).unwrap();
        for path in [key_path, list_path] {
            std::fs::copy(
                path(dir.path(), ACCOUNT_X, MACHINE_1),
                path(crashed.path(), ACCOUNT_X, MACHINE_1),
            )
            .unwrap();
        }
        write_list.send(()).unwrap();
        made.join().unwrap().id
    });
    assert_ne!(new_id, old_id);

    for start in 1..=2 {
        let store = open(crashed.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
        assert_eq!(
            store.id(),
            Some(new_id),
            "start {start}: the key was written first"
        );
        assert_eq!(
            store.status(),
            PeerStatus::ListChangedOutside,
            "every start until accepted"
        );
    }
    let mut store = open(crashed.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
    accept_as_shown(&mut store).unwrap();
    drop(store);
    let store = open(crashed.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(whole_list(&store), list);
}

/// What was put into the file since it was loaded is written over, as every other list change does — it is never what gets signed.
// ADR-0585 decision 1
#[test]
fn a_new_key_signs_the_list_in_memory_not_a_file_changed_since() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    edit_body(&path, |body| body.replace("\"home\"", "\"evil\""));
    assert_eq!(store.regenerate().unwrap().list, ListUnderNewKey::InUse);
    assert_eq!(names(&store), ["home"]);

    // A PC removed while its save was refused stays removed.
    store.add(peer(2, "office")).unwrap();
    let with_office = std::fs::read(&path).unwrap();
    std::fs::write(&path, r#"{"version":9}"#).unwrap();
    let removal = store.remove(&PeerId::from_bytes([2; 32])).unwrap();
    assert!(removal.saved.is_err());
    std::fs::write(&path, with_office).unwrap();
    assert_eq!(store.regenerate().unwrap().list, ListUnderNewKey::InUse);
    drop(store);
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(names(&store), ["home"]);
}

#[test]
fn a_new_key_without_a_list_file_makes_none() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    store.ensure_identity().unwrap();
    assert_eq!(store.regenerate().unwrap().list, ListUnderNewKey::InUse);
    assert_eq!(store.status(), PeerStatus::Ready);
    assert!(!list_path(dir.path(), ACCOUNT_X, MACHINE_1).exists());
    store.add(peer(1, "home")).unwrap();
    assert_eq!(names(&store), ["home"]);
}

/// The way out for a copied data folder: its new key takes a lock of its own, its list with it, and the first copy keeps its identity.
#[test]
fn a_new_key_in_a_copy_whose_identity_is_in_use_makes_that_copy_ready() {
    let dir = TempDir::new();
    let locks: Arc<Mutex<HashSet<String>>> = Arc::default();
    let first = paired(dir.path(), &FakeOs::new(1, locks.clone()));
    let copy = TempDir::new();
    for path in [key_path, list_path] {
        std::fs::copy(
            path(dir.path(), ACCOUNT_X, MACHINE_1),
            path(copy.path(), ACCOUNT_X, MACHINE_1),
        )
        .unwrap();
    }
    let os = FakeOs::new(1, locks);
    let mut second = open(copy.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(second.status(), PeerStatus::IdentityInUse);
    let made = second.regenerate().unwrap();
    assert_eq!(made.list, ListUnderNewKey::InUse);
    assert_eq!(second.status(), PeerStatus::Ready);
    assert_ne!(second.id(), first.id());
    assert_eq!(names(&second), ["home"]);
    assert_eq!(first.status(), PeerStatus::Ready);
}

// ── trusted list ──

/// Rewrites the stored body through `edit` and keeps the old MAC — a hand edit.
fn edit_body(path: &Path, edit: impl FnOnce(&str) -> String) {
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let body = edit(doc["body"].as_str().unwrap());
    doc["body"] = serde_json::Value::from(body);
    std::fs::write(path, serde_json::to_string(&doc).unwrap()).unwrap();
}

#[test]
fn an_edited_list_turns_the_feature_off_until_accepted_and_accept_re_signs() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    edit_body(&path, |body| body.replace("\"home\"", "\"evil\""));

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::ListChangedOutside);
    assert_eq!(
        store.status().to_string(),
        "trusted list was changed outside Engram"
    );
    assert_eq!(
        names(&store),
        ["evil"],
        "the accept question shows the list as it is"
    );
    assert!(matches!(
        store.add(peer(2, "x")),
        Err(PeerError::Blocked(_))
    ));
    assert!(matches!(
        store.remove(&PeerId::from_bytes([1; 32])),
        Err(PeerError::Blocked(_))
    ));

    accept_as_shown(&mut store).unwrap();
    assert_eq!(store.status(), PeerStatus::Ready);
    assert!(matches!(
        accept_as_shown(&mut store),
        Err(PeerError::NotOffered(_))
    ));
    drop(store);
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(names(&store), ["evil"]);
}

#[test]
fn a_list_replaced_by_one_signed_under_another_key_is_changed_outside() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    // Another account's well-formed list for this account's name.
    let other = TempDir::new();
    let mut theirs = open(other.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(2));
    theirs.add(peer(3, "intruder")).unwrap();
    std::fs::copy(
        list_path(other.path(), ACCOUNT_X, MACHINE_1),
        list_path(dir.path(), ACCOUNT_X, MACHINE_1),
    )
    .unwrap();

    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::ListChangedOutside);
}

#[test]
fn a_newer_list_file_is_refused_and_writes_answer_conflict() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    store.ensure_identity().unwrap();
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let newer = r#"{"version":2,"anything":"else"}"#;
    std::fs::write(&path, newer).unwrap();
    drop(store);

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(
        store.status(),
        PeerStatus::ListRefused(ListRefusal::Newer { found: 2 })
    );
    assert!(matches!(
        store.add(peer(1, "home")),
        Err(PeerError::Blocked(Blocked::State(PeerStatus::ListRefused(
            _
        ))))
    ));
    assert!(matches!(
        store.set_network(NetworkSettings::default(), |_| {}),
        Err(PeerError::Blocked(Blocked::State(PeerStatus::ListRefused(
            _
        ))))
    ));
    assert!(!store.retry(), "a newer file is not retried");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn a_newer_list_file_that_appears_during_the_run_is_not_overwritten() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let newer = r#"{"version":3}"#;
    std::fs::write(&path, newer).unwrap();
    assert!(matches!(
        store.add(peer(2, "office")),
        Err(PeerError::ListNotWritable(_))
    ));
    assert_eq!(names(&store), ["home"], "a refused add is not kept");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
}

#[test]
fn a_list_file_that_cannot_be_read_is_refused_until_it_reads() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    store.ensure_identity().unwrap();
    // A folder in the file's place: opening or reading it fails, which is not corruption.
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    std::fs::create_dir(&path).unwrap();
    drop(store);

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(
        store.status(),
        PeerStatus::ListRefused(ListRefusal::ReadFailed(_))
    ));
    assert!(matches!(
        store.add(peer(1, "home")),
        Err(PeerError::Blocked(Blocked::State(PeerStatus::ListRefused(
            _
        ))))
    ));
    std::fs::remove_dir(&path).unwrap();
    assert!(store.retry());
    assert_eq!(store.status(), PeerStatus::Ready);
}

#[test]
fn a_corrupt_list_file_with_a_key_keeps_the_feature_off_until_accepted() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let corrupt_bodies = [
        "not json".to_string(),
        r#"{"version":1,"mac":"00","body":"{}"}"#.to_string(),
        format!(
            r#"{{"version":1,"mac":"{}","body":"not a list"}}"#,
            "0".repeat(64)
        ),
        "x".repeat((1 << 20) + 1),
    ];
    for corrupt in corrupt_bodies {
        // A list with a PC and own settings, then damaged.
        let _ = std::fs::remove_file(&path);
        let mut store = paired(dir.path(), &os);
        store
            .set_network(
                NetworkSettings {
                    port: Some(5000),
                    ..NetworkSettings::default()
                },
                |_| {},
            )
            .unwrap();
        drop(store);
        std::fs::write(&path, &corrupt).unwrap();

        let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
        assert!(
            matches!(store.status(), PeerStatus::ListCorrupt(_)),
            "{:?}",
            store.status()
        );
        assert!(store.peers().is_empty());
        assert!(matches!(
            store.add(peer(2, "office")),
            Err(PeerError::Blocked(_))
        ));
        assert!(matches!(
            store.set_network(NetworkSettings::default(), |_| {}),
            Err(PeerError::Blocked(_))
        ));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            corrupt,
            "nothing written before the accept"
        );

        accept_as_shown(&mut store).unwrap();
        assert_eq!(store.status(), PeerStatus::Ready);
        let aside = dir
            .path()
            .join(format!("peers.{ACCOUNT_X}.{MACHINE_1}.json.corrupt"));
        assert_eq!(
            std::fs::read_to_string(&aside).unwrap(),
            corrupt,
            "set aside by the accept"
        );
        drop(store);

        let mut again = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
        assert_eq!(again.status(), PeerStatus::Ready, "signed");
        assert!(again.peers().is_empty());
        assert_eq!(again.network(), Some(&NetworkSettings::default()));
        again.add(peer(1, "home")).unwrap();
        drop(again);
        std::fs::remove_file(&aside).unwrap();
    }
}

#[test]
fn a_missing_list_file_is_an_empty_list_without_a_question() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    std::fs::remove_file(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready);
    assert!(store.peers().is_empty());
    assert_eq!(store.network(), Some(&NetworkSettings::default()));
    assert!(matches!(
        accept_as_shown(&mut store),
        Err(PeerError::NotOffered(_))
    ));
    store.add(peer(1, "home")).unwrap();
}

/// No key yet (first run) with a corrupt list: the key is still made on first need without a prompt, and from then on the corrupt
///   list waits for the accept like any other — it may have held pairings, and with the file unreadable "the list names PCs" cannot be
///   ruled out.
#[test]
fn a_corrupt_list_file_without_a_key_asks_once_the_key_is_made() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    std::fs::write(&path, "not json").unwrap();
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::NoIdentityYet);
    assert!(matches!(
        store.add(peer(1, "home")),
        Err(PeerError::Blocked(_))
    ));
    assert!(store.id().is_some(), "the key was made on first need");
    assert!(matches!(store.status(), PeerStatus::ListCorrupt(_)));
    accept_as_shown(&mut store).unwrap();
    store.add(peer(1, "home")).unwrap();
    assert_eq!(names(&store), ["home"]);
}

#[test]
fn entries_follow_the_rules_and_our_own_id_is_refused() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let own = store.id().unwrap();
    let mut mine = peer(0, "me");
    mine.id = own;
    assert_eq!(
        store.add(mine),
        Err(PeerError::Invalid(Invalid::OwnId(Visitor::Pc)))
    );
    assert!(
        matches!(store.add(peer(1, "again")), Err(PeerError::Invalid(_))),
        "listed ID"
    );
    assert!(
        matches!(store.add(peer(2, "HOME")), Err(PeerError::Invalid(_))),
        "listed name"
    );
    assert!(matches!(
        store.add(peer(2, "a@b")),
        Err(PeerError::Invalid(_))
    ));
    assert_eq!(names(&store), ["home"]);
    drop(store);
    let again = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(names(&again), ["home"], "refused adds wrote nothing");
}

#[test]
fn edit_and_remove_change_the_stored_list() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add(peer(2, "office")).unwrap();
    let home = PeerId::from_bytes([1; 32]);
    let address: SocketAddr = "192.168.0.7:47120".parse().unwrap();
    store
        .edit(
            &home,
            PeerEdit {
                name: Some("house".to_string()),
                address: Some(Some(address)),
            },
        )
        .unwrap();
    assert!(matches!(
        store.edit(
            &home,
            PeerEdit {
                name: Some("OFFICE".to_string()),
                address: None
            }
        ),
        Err(PeerError::Invalid(_))
    ));
    let unknown = PeerId::from_bytes([9; 32]);
    assert_eq!(
        store.edit(&unknown, PeerEdit::default()),
        Err(PeerError::NotFound(unknown))
    );
    assert!(matches!(
        store.remove(&unknown),
        Err(PeerError::NotFound(_))
    ));
    let removal = store.remove(&PeerId::from_bytes([2; 32])).unwrap();
    assert_eq!(removal.removed.name, "office");
    assert_eq!(removal.saved, Ok(()));
    drop(store);

    let again = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(names(&again), ["house"]);
    assert_eq!(again.peers()[0].address, Some(address));
    assert_eq!(again.peers()[0].id, home, "the ID stays on an edit");
}

#[test]
fn a_removal_whose_save_is_refused_still_revokes_for_this_run() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add(peer(2, "office")).unwrap();
    std::fs::write(
        list_path(dir.path(), ACCOUNT_X, MACHINE_1),
        r#"{"version":9}"#,
    )
    .unwrap();

    let removal = store.remove(&PeerId::from_bytes([1; 32])).unwrap();
    assert!(matches!(removal.saved, Err(PeerError::ListNotWritable(_))));
    assert_eq!(names(&store), ["office"], "revoked in memory");
}

// ── local identity lock ──

#[test]
fn a_second_copy_with_the_same_identity_on_this_machine_and_account_is_refused() {
    let dir = TempDir::new();
    let locks: Arc<Mutex<HashSet<String>>> = Arc::default();
    let first_os = FakeOs::new(1, locks.clone());
    let first = paired(dir.path(), &first_os);
    assert_eq!(first.status(), PeerStatus::Ready);

    // A copy of the folder elsewhere loads the same identity.
    let copy = TempDir::new();
    for name in [
        format!("peer-key.{ACCOUNT_X}.{MACHINE_1}"),
        format!("peers.{ACCOUNT_X}.{MACHINE_1}.json"),
    ] {
        std::fs::copy(dir.path().join(&name), copy.path().join(&name)).unwrap();
    }
    let mut second = open(
        copy.path(),
        ACCOUNT_X,
        MACHINE_1,
        &FakeOs::new(1, locks.clone()),
    );
    assert_eq!(second.id(), first.id());
    assert_eq!(second.status(), PeerStatus::IdentityInUse);
    assert_eq!(
        second.status().to_string(),
        "this PC identity is already in use by another Engram copy on this PC"
    );
    assert!(matches!(
        second.add(peer(2, "x")),
        Err(PeerError::Blocked(_))
    ));

    // A retry while the first copy runs finds it still held; once the first copy is gone, the retry takes the lock in the same run.
    assert!(second.retry());
    assert_eq!(second.status(), PeerStatus::IdentityInUse);
    drop(first);
    assert!(second.retry());
    assert_eq!(second.status(), PeerStatus::Ready);
    assert_eq!(locks.lock().unwrap().len(), 1);
    drop(second);
    let third = open(copy.path(), ACCOUNT_X, MACHINE_1, &FakeOs::new(1, locks));
    assert_eq!(
        third.status(),
        PeerStatus::Ready,
        "released with its holder"
    );
}

#[test]
fn a_regenerate_moves_the_lock_to_the_new_identity() {
    let dir = TempDir::new();
    let locks: Arc<Mutex<HashSet<String>>> = Arc::default();
    let os = FakeOs::new(1, locks.clone());
    let mut store = paired(dir.path(), &os);
    let old = store.id().unwrap();
    let new = store.regenerate().unwrap().id;
    let held = locks.lock().unwrap().clone();
    assert_eq!(held.len(), 1);
    assert!(held.contains(&new.to_text()));
    assert!(!held.contains(&old.to_text()));
}

/// A lock that fails for an OS reason (its folder not made, no such lock on this OS) is gone without, and said so.
#[test]
fn a_lock_that_fails_for_an_os_reason_does_not_stop_the_feature_and_is_noted() {
    struct NotOurs(Arc<FakeOs>);
    impl PeerOs for NotOurs {
        fn seal(&self, secret: &[u8]) -> io::Result<Vec<u8>> {
            self.0.seal(secret)
        }
        fn unseal(&self, blob: &[u8]) -> Result<Vec<u8>, UnsealError> {
            self.0.unseal(blob)
        }
        fn lock(&self, _name: &str) -> LockAttempt {
            LockAttempt::NotHeld("the lock folder could not be made".to_string())
        }
        fn now(&self) -> SystemTime {
            self.0.now()
        }
    }
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    paired(dir.path(), &os);
    let store = PeerStore::load(
        dir.path().to_path_buf(),
        Ok(ACCOUNT_X.to_string()),
        Ok(MACHINE_1.to_string()),
        Arc::new(NotOurs(os)),
    );
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(store.lock_note(), Some("the lock folder could not be made"));
}

#[test]
fn unreadable_account_or_machine_ids_leave_peer_links_unavailable() {
    let dir = TempDir::new();
    let os: Arc<dyn PeerOs> = FakeOs::alone(1);
    for (account, machine) in [
        (Err(io::Error::other("no token")), Ok(MACHINE_1.to_string())),
        (
            Ok(ACCOUNT_X.to_string()),
            Err(io::Error::other("no registry value")),
        ),
        (Ok("a.b".to_string()), Ok(MACHINE_1.to_string())),
    ] {
        let mut store = PeerStore::load(dir.path().to_path_buf(), account, machine, os.clone());
        assert!(matches!(store.status(), PeerStatus::Unavailable(_)));
        assert!(matches!(
            store.ensure_identity(),
            Err(PeerError::Blocked(_))
        ));
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

// ── adopt with a list already here ──

/// A key of this account under MACHINE_1 (with a one-PC list), opened as MACHINE_2.
fn moved_folder(dir: &Path, os: &Arc<FakeOs>) -> PathBuf {
    paired(dir, os);
    list_path(dir, ACCOUNT_X, MACHINE_2)
}

#[test]
fn a_local_list_that_must_not_be_written_over_wins_over_the_adopt_or_fresh_question() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let ours = moved_folder(dir.path(), &os);
    for (what, make) in [
        (
            "newer",
            Box::new(|p: &Path| std::fs::write(p, r#"{"version":5}"#).unwrap())
                as Box<dyn Fn(&Path)>,
        ),
        (
            "unreadable",
            Box::new(|p: &Path| std::fs::create_dir(p).unwrap()),
        ),
    ] {
        make(&ours);
        let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
        assert!(
            matches!(moved.status(), PeerStatus::ListRefused(_)),
            "{what}: {:?}",
            moved.status()
        );
        assert!(
            matches!(
                adopt_as_shown(&mut moved, MACHINE_1),
                Err(PeerError::NotOffered(_))
            ),
            "{what}"
        );
        assert!(
            matches!(moved.start_fresh(), Err(PeerError::NotOffered(_))),
            "{what}"
        );
        assert!(
            matches!(moved.ensure_identity(), Err(PeerError::Blocked(_))),
            "{what}"
        );
        assert!(
            matches!(moved.regenerate(), Err(PeerError::Conflict(_))),
            "{what}"
        );
        assert!(
            !key_path(dir.path(), ACCOUNT_X, MACHINE_2).exists(),
            "{what}: no key written"
        );
        if ours.is_dir() {
            std::fs::remove_dir(&ours).unwrap();
            assert!(moved.retry(), "a failed read is retried");
            assert!(matches!(moved.status(), PeerStatus::AdoptOrFresh { .. }));
        } else {
            assert_eq!(std::fs::read_to_string(&ours).unwrap(), r#"{"version":5}"#);
            std::fs::remove_file(&ours).unwrap();
        }
    }
}

#[test]
fn adopt_refuses_a_local_list_that_turned_newer_after_the_question_and_writes_nothing() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let ours = moved_folder(dir.path(), &os);
    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    assert!(matches!(moved.status(), PeerStatus::AdoptOrFresh { .. }));
    std::fs::write(&ours, r#"{"version":5}"#).unwrap();
    assert!(matches!(
        adopt_as_shown(&mut moved, MACHINE_1),
        Err(PeerError::Conflict(_))
    ));
    assert!(!key_path(dir.path(), ACCOUNT_X, MACHINE_2).exists());
    assert_eq!(std::fs::read_to_string(&ours).unwrap(), r#"{"version":5}"#);
}

#[test]
fn adopt_sets_a_corrupt_or_settings_only_local_list_aside_before_taking_the_other_list() {
    let settings_only = format!(
        r#"{{"version":1,"mac":"{}","body":"{{\"network\":{{\"port\":5000}}}}"}}"#,
        "0".repeat(64)
    );
    for (what, local) in [
        ("corrupt", "not json".to_string()),
        ("settings only", settings_only),
    ] {
        let dir = TempDir::new();
        let os = FakeOs::alone(1);
        let ours = moved_folder(dir.path(), &os);
        std::fs::write(&ours, &local).unwrap();
        let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
        assert!(
            matches!(moved.status(), PeerStatus::AdoptOrFresh { .. }),
            "{what}"
        );
        adopt_as_shown(&mut moved, MACHINE_1).unwrap();
        assert_eq!(moved.status(), PeerStatus::Ready, "{what}");
        assert_eq!(names(&moved), ["home"], "{what}");
        let aside = dir
            .path()
            .join(format!("peers.{ACCOUNT_X}.{MACHINE_2}.json.corrupt"));
        assert_eq!(
            std::fs::read_to_string(&aside).unwrap(),
            local,
            "{what}: kept aside"
        );
    }
}

#[test]
fn adopt_keeps_a_local_list_when_the_other_machine_has_none() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let ours = moved_folder(dir.path(), &os);
    std::fs::remove_file(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    std::fs::write(&ours, "not json").unwrap();
    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    adopt_as_shown(&mut moved, MACHINE_1).unwrap();
    assert_eq!(std::fs::read_to_string(&ours).unwrap(), "not json");
    assert!(
        matches!(moved.status(), PeerStatus::ListCorrupt(_)),
        "the kept corrupt list waits for the accept"
    );
    assert!(!dir
        .path()
        .join(format!("peers.{ACCOUNT_X}.{MACHINE_2}.json.corrupt"))
        .exists());
}

// ── the switch and the method flags ──

/// Re-signs the list file with `network` as its body's settings, as a file written by an earlier development build would be.
fn resign_network(dir: &Path, store: &PeerStore, network: serde_json::Value) {
    let path = list_path(dir, ACCOUNT_X, MACHINE_1);
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(doc["body"].as_str().unwrap()).unwrap();
    body["network"] = network;
    let body = serde_json::to_string(&body).unwrap();
    let mac = mac::sign(store.secret().unwrap(), &body).unwrap();
    doc["body"] = serde_json::Value::from(body);
    doc["mac"] = serde_json::Value::from(engram_dashboard_base::text::hex_lower(&mac));
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
}

#[test]
fn a_new_list_has_the_switch_and_every_method_off() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let store = paired(dir.path(), &os);
    let network = store.network().unwrap();
    assert!(!network.enabled);
    assert!(!network.lan && !network.relay_on && !network.direct && !network.lookup_on);
    assert!(!network.endpoint_runs());
}

#[test]
fn a_stored_mdns_is_ignored_and_a_stored_none_reads_as_default_with_its_method_off() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let store = paired(dir.path(), &os);
    resign_network(
        dir.path(),
        &store,
        serde_json::json!({ "port": 5000, "relay": "none", "address_lookup": "none", "mdns": true }),
    );
    drop(store);

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready, "not read as corrupt");
    assert_eq!(
        store.network(),
        Some(&NetworkSettings {
            port: Some(5000),
            ..NetworkSettings::default()
        })
    );
    // The next save writes the current shape: no `mdns`, no `none`.
    store.add(peer(2, "office")).unwrap();
    let text = std::fs::read_to_string(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    assert!(!text.contains("mdns") && !text.contains("none"), "{text}");
}

/// An approved turn-on whose methods moved since it was asked writes nothing; one that still matches applies.
#[test]
fn an_approved_turn_on_is_refused_when_what_it_starts_moved_since_it_was_asked() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let asked = store.network().unwrap().clone();
    let enable = NetworkPatch {
        enabled: Some(true),
        ..NetworkPatch::default()
    };
    store
        .patch_network(
            &NetworkPatch {
                lookup_on: Some(true),
                ..NetworkPatch::default()
            },
            |_| {},
        )
        .unwrap();
    assert!(matches!(
        store.patch_network_as_asked(&enable, Some((&asked, store.id())), None, |_| {}),
        Err(PeerError::NotAsShown(_))
    ));
    assert!(!store.network().unwrap().enabled, "nothing written");
    let asked = store.network().unwrap().clone();
    let id = store.id();
    store
        .patch_network_as_asked(&enable, Some((&asked, id)), None, |_| {})
        .unwrap();
    assert!(store.network().unwrap().enabled);
}

// ── the link adapter's URL check runs on writes only ──

/// A URL whose form `Helper::parse` accepts but the link adapter's own parse refuses (invalid punycode).
const ADAPTER_REFUSES: &str = "https://xn--a.example";

#[test]
fn a_stored_setting_the_adapter_refuses_still_loads_but_setting_it_is_refused() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let store = paired(dir.path(), &os);
    // Re-sign a body carrying that URL, as a list saved before a stricter adapter would be.
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut body: serde_json::Value = serde_json::from_str(doc["body"].as_str().unwrap()).unwrap();
    body["network"]["relay"] = serde_json::Value::from(ADAPTER_REFUSES);
    let body = serde_json::to_string(&body).unwrap();
    let mac = mac::sign(store.secret().unwrap(), &body).unwrap();
    doc["body"] = serde_json::Value::from(body);
    doc["mac"] = serde_json::Value::from(engram_dashboard_base::text::hex_lower(&mac));
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();
    drop(store);

    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::Ready, "not read as corrupt");
    assert_eq!(names(&store), ["home"], "the peers stay");
    assert_eq!(
        store.network().unwrap().relay,
        Helper::Url(ADAPTER_REFUSES.to_string())
    );
    // Other list changes are not blocked by it.
    store.add(peer(2, "office")).unwrap();
    // Setting it is refused, and the stored settings are unchanged.
    let network = NetworkSettings {
        address_lookup: Helper::Url(ADAPTER_REFUSES.to_string()),
        ..store.network().unwrap().clone()
    };
    assert!(matches!(
        store.set_network(network, |_| {}),
        Err(PeerError::Invalid(_))
    ));
    assert_eq!(store.network().unwrap().address_lookup, Helper::Default);
}
