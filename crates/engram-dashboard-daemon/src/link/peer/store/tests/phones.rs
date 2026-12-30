//! The phones in the signed list: one change path with the PCs, narrowing that bites before the save, and what adopting may bring along.
// ADR-0552

use super::*;

fn phone(byte: u8, name: &str) -> TrustedPhone {
    TrustedPhone {
        id: PeerId::from_bytes([byte; 32]),
        name: name.to_string(),
    }
}

fn phones_on() -> NetworkPatch {
    NetworkPatch {
        phone_access: Some(true),
        ..NetworkPatch::default()
    }
}

/// The first switch-on of a fresh PC: the key is made, Local network goes on with it, PCs stay off, and all of it is in the file.
#[test]
fn the_first_switch_on_makes_the_identity_and_turns_same_network_on() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.status(), PeerStatus::NoIdentityYet);
    let mut before_save = None;
    store
        .patch_network(&phones_on(), |next| before_save = Some(next.clone()))
        .unwrap();
    assert!(store.id().is_some());
    let saved = open(dir.path(), ACCOUNT_X, MACHINE_1, &FakeOs::alone(1));
    let network = saved.network().unwrap();
    assert!(network.phone_access && network.lan && !network.enabled);
    assert!(network.endpoint_runs() && !network.pcs_may_link());
    assert_eq!(
        before_save.as_ref(),
        Some(network),
        "told before it was written"
    );
}

#[test]
fn a_phone_is_added_renamed_and_removed_and_never_shares_a_key_with_a_pc() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add_phone(phone(9, "pixel")).unwrap();
    let own = TrustedPhone {
        id: store.id().unwrap(),
        name: "me".to_string(),
    };
    for refused in [
        store.add_phone(phone(1, "the-pc")),
        store.add(peer(9, "the-phone")),
        store.add_phone(phone(9, "again")),
        store.add_phone(phone(8, "PIXEL")),
        store.add_phone(own),
    ] {
        assert!(matches!(refused, Err(PeerError::Invalid(_))), "{refused:?}");
    }
    store
        .rename_phone(&phone(9, "").id, "work".to_string())
        .unwrap();
    drop(store);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert_eq!(store.phones(), [phone(9, "work")], "kept across a start");
    assert_eq!(names(&store), ["home"], "the PCs stay");
    let removal = store.remove_phone(&phone(9, "").id).unwrap();
    assert_eq!(removal.removed, phone(9, "work"));
    assert!(removal.saved.is_ok());
    assert!(matches!(
        store.remove_phone(&phone(9, "").id),
        Err(PeerError::PhoneNotFound(_))
    ));
    assert!(matches!(
        store.rename_phone(&phone(9, "").id, "x".to_string()),
        Err(PeerError::PhoneNotFound(_))
    ));
}

/// ADR-0552 decision 6: removal and access off stay in memory when the file refuses the write.
#[test]
fn a_refused_save_leaves_the_phone_out_and_access_off_for_this_run() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add_phone(phone(9, "pixel")).unwrap();
    store.patch_network(&phones_on(), |_| {}).unwrap();
    let path = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    std::fs::write(&path, r#"{"version":3}"#).unwrap();
    assert!(store.switch_phones_off().unwrap().is_err());
    assert!(!store.network().unwrap().phone_access);
    let removal = store.remove_phone(&phone(9, "").id).unwrap();
    assert!(removal.saved.is_err());
    assert!(store.phones().is_empty());
}

/// Switching off checks nothing: a stored server the adapter refuses does not hold the phones in.
#[test]
fn access_goes_off_whatever_the_other_settings_are() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let store = paired(dir.path(), &os);
    resign_network(
        dir.path(),
        &store,
        serde_json::json!({ "relay_on": true, "relay": ADAPTER_REFUSES }),
    );
    drop(store);
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(
        matches!(
            store.patch_network(&phones_on(), |_| panic!("told before it was checked")),
            Err(PeerError::Invalid(_))
        ),
        "on checks the methods that are on"
    );
    assert!(store.switch_phones_off().unwrap().is_ok());
}

/// A key missing under a list that names only phones is no fresh start: the ID the phones know would change silently.
#[test]
fn a_missing_key_under_a_list_of_phones_is_unreadable_not_fresh() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    store.add_phone(phone(9, "pixel")).unwrap();
    store.remove(&peer(1, "").id).unwrap();
    drop(store);
    std::fs::remove_file(key_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    let store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    assert!(matches!(
        store.status(),
        PeerStatus::KeyUnreadable(Unreadable::MissingUnderList)
    ));
}

/// ★One yes lets in only the phones its own question showed★: a phone written into the other machine's list after it was asked is not adopted, by
///   that yes or by a second one to the same question — also when the store has read the file again meanwhile. A yes to the question written
///   from the file as it is now works.
#[test]
fn adopting_lets_in_only_the_phones_that_were_shown() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut old = paired(dir.path(), &os);
    old.add_phone(phone(9, "Galaxy S24")).unwrap();
    let mut moved = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    let shown = |store: &PeerStore| store.saved_phones().get(MACHINE_1).cloned().unwrap();
    let first = shown(&moved);
    assert_eq!(
        first,
        SavedPhones::Listed {
            phones: vec![phone(9, "Galaxy S24")],
            access: false
        }
    );

    old.add_phone(phone(8, "stranger")).unwrap();
    old.patch_network(&phones_on(), |_| {}).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            moved.adopt(MACHINE_1, &first),
            Err(PeerError::NotAsShown(_))
        ));
        assert!(matches!(moved.status(), PeerStatus::AdoptOrFresh { .. }));
        assert!(!key_path(dir.path(), ACCOUNT_X, MACHINE_2).exists());
    }
    let second = shown(&moved);
    assert_eq!(
        second,
        SavedPhones::Listed {
            phones: vec![phone(9, "Galaxy S24"), phone(8, "stranger")],
            access: true
        },
        "what the next question shows"
    );

    // The switch alone is a change too.
    old.switch_phones_off().unwrap().unwrap();
    assert!(matches!(
        moved.adopt(MACHINE_1, &second),
        Err(PeerError::NotAsShown(_))
    ));

    // The identity's own lock: the old copy has to be gone.
    drop(old);
    adopt_as_shown(&mut moved, MACHINE_1).unwrap();
    assert_eq!(moved.status(), PeerStatus::Ready);
    assert_eq!(moved.phones().len(), 2);
    assert!(moved.saved_phones().is_empty(), "nothing is asked any more");
}

/// The same for the list changed outside: a yes takes the PCs, the phones and the settings its question showed, or nothing.
#[test]
fn accepting_takes_only_the_list_that_was_shown() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut store = paired(dir.path(), &os);
    let empty_of_phones = ShownList {
        corrupt: false,
        list: TrustedList {
            peers: store.peers().to_vec(),
            phones: Vec::new(),
            network: store.network().unwrap().clone(),
        },
    };
    store.add_phone(phone(9, "pixel")).unwrap();
    drop(store);
    edit_body(&list_path(dir.path(), ACCOUNT_X, MACHINE_1), |body| {
        body.replace("\"home\"", "\"house\"")
    });
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_1, &os);
    let waiting = store.list_to_accept().expect("it waits");
    assert_eq!(waiting.list.phones, [phone(9, "pixel")]);
    let access_shown_on = {
        let mut other = waiting.clone();
        other.list.network.phone_access = true;
        other
    };
    let shown_damaged = ShownList {
        corrupt: true,
        ..waiting.clone()
    };
    let file = std::fs::read(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap();
    for other in [empty_of_phones, access_shown_on, shown_damaged] {
        assert!(matches!(
            store.accept_list(&other),
            Err(PeerError::NotAsShown(_))
        ));
        assert_eq!(store.status(), PeerStatus::ListChangedOutside);
    }
    assert_eq!(
        std::fs::read(list_path(dir.path(), ACCOUNT_X, MACHINE_1)).unwrap(),
        file,
        "nothing written"
    );
    store.accept_list(&waiting).unwrap();
    assert_eq!(store.status(), PeerStatus::Ready);
    assert_eq!(store.phones().len(), 1);
}

/// A saved identity whose list cannot be read, now or by this version, is not adopted: nobody could be shown whom it lets in. One that only failed to
///   read is tried again until it can be shown.
#[test]
fn an_identity_whose_list_cannot_be_read_is_not_adopted_until_it_can_be() {
    let dir = TempDir::new();
    let os = FakeOs::alone(1);
    let mut old = paired(dir.path(), &os);
    old.add_phone(phone(9, "pixel")).unwrap();
    drop(old);
    let theirs = list_path(dir.path(), ACCOUNT_X, MACHINE_1);
    let saved = std::fs::read(&theirs).unwrap();
    let ours = key_path(dir.path(), ACCOUNT_X, MACHINE_2);

    std::fs::write(&theirs, r#"{"version":3}"#).unwrap();
    let mut newer = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    assert_eq!(
        newer.saved_phones()[MACHINE_1],
        SavedPhones::Unreadable(ListRefusal::Newer { found: 3 })
    );
    assert!(matches!(
        adopt_as_shown(&mut newer, MACHINE_1),
        Err(PeerError::Conflict(_))
    ));
    assert!(!newer.retry(), "only an update helps");
    drop(newer);

    std::fs::remove_file(&theirs).unwrap();
    // A folder in the file's place: reading it fails, which is not corruption.
    std::fs::create_dir(&theirs).unwrap();
    let mut store = open(dir.path(), ACCOUNT_X, MACHINE_2, &os);
    assert!(matches!(
        store.saved_phones()[MACHINE_1],
        SavedPhones::Unreadable(ListRefusal::ReadFailed(_))
    ));
    assert!(matches!(
        adopt_as_shown(&mut store, MACHINE_1),
        Err(PeerError::Conflict(_))
    ));
    assert!(!ours.exists(), "nothing written");
    std::fs::remove_dir(&theirs).unwrap();
    std::fs::write(&theirs, saved).unwrap();
    assert!(store.retries() && store.retry());
    assert!(!store.retries(), "nothing left to try");
    adopt_as_shown(&mut store, MACHINE_1).unwrap();
    assert_eq!(store.phones(), [phone(9, "pixel")]);
}
