//! Tests of `host.folders`. A read is held at a gate, never slept through: a limit of zero is "the limit has passed", a long one is a hang
//! guard only.

use super::*;

use std::sync::mpsc;

use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::ManualClock;
use engram_dashboard_platform::fs::{link_dir, unlink_dir};
use engram_dashboard_platform::testing::non_utf8_path;
use serde_json::json;

const HANG_GUARD: Duration = Duration::from_secs(30);

/// An absolute path as the command answers it — on the drive this runs from, where there are drives.
fn abs(rest: &str) -> String {
    let root = std::path::absolute("/").expect("a root");
    format!("{}{rest}", forward_slash_text(&root))
}

fn found(name: &str) -> Found {
    Found {
        name: name.to_string(),
        path: abs(name),
        hidden: name.starts_with('.'),
    }
}

/// Reads of a folder whose path holds `stuck` wait until the sender is dropped; every other read answers `folders`. A path component named
///   `link` is a link.
struct FakeReads {
    folders: Vec<Found>,
    home: PathBuf,
    gate: Mutex<mpsc::Receiver<()>>,
    started: Mutex<mpsc::Sender<PathBuf>>,
}

impl FolderReads for FakeReads {
    fn home(&self) -> Option<PathBuf> {
        Some(self.home.clone())
    }

    fn link_on_the_way(&self, dir: &Path) -> Option<PathBuf> {
        dir.ancestors()
            .find(|part| part.ends_with("link"))
            .map(Path::to_path_buf)
    }

    fn drives(&self) -> Vec<PathBuf> {
        vec![PathBuf::from(abs(""))]
    }

    fn level(&self, dir: &Path) -> io::Result<Level> {
        let _ = lock(&self.started).send(dir.to_path_buf());
        if dir.to_string_lossy().contains("stuck") {
            let _ = lock(&self.gate).recv();
        }
        Ok(Level {
            folders: self.folders.clone(),
            unspellable: 0,
        })
    }
}

struct Rig {
    folders: Arc<HostFolders>,
    clock: Arc<ManualClock>,
    /// Emptied = the stuck reads come back.
    gate: Mutex<Option<mpsc::Sender<()>>>,
    started: mpsc::Receiver<PathBuf>,
}

fn rig(folders: Vec<Found>, limit: Duration) -> Rig {
    rig_at(folders, limit, PathBuf::from(abs("home/me")))
}

fn rig_at(folders: Vec<Found>, limit: Duration, home: PathBuf) -> Rig {
    let (gate, held) = mpsc::channel();
    let (started_tx, started) = mpsc::channel();
    let clock = Arc::new(ManualClock::new());
    let reads = FakeReads {
        folders,
        home,
        gate: Mutex::new(held),
        started: Mutex::new(started_tx),
    };
    Rig {
        folders: Arc::new(HostFolders::new(Arc::new(reads), clock.clone(), limit)),
        clock,
        gate: Mutex::new(Some(gate)),
        started,
    }
}

impl Rig {
    fn release(&self) {
        lock(&self.gate).take();
    }

    /// A listing on a thread of its own.
    fn spawn(
        &self,
        asker: Asker,
        rest: &str,
    ) -> std::thread::JoinHandle<Result<HostFoldersOk, CommandError>> {
        let (folders, path) = (self.folders.clone(), abs(rest));
        std::thread::spawn(move || folders.list(asker, Some(path)))
    }

    fn list(&self, asker: Asker, rest: &str) -> Result<HostFoldersOk, CommandError> {
        self.folders.list(asker, Some(abs(rest)))
    }

    fn begun(&self) -> PathBuf {
        self.started.recv_timeout(HANG_GUARD).expect("a read began")
    }

    fn running(&self) -> usize {
        lock(&self.folders.shared.state).reading.len()
    }

    /// The number of listings under way.
    fn waiting(&self) -> usize {
        lock(&self.folders.shared.state).latest.len()
    }
}

fn reason(refused: &CommandError) -> &str {
    refused
        .args()
        .and_then(|args| args.get("reason"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-")
}

const ME: Asker = Asker::Conn(1);

#[test]
fn a_folder_lists_its_folders_by_name_with_paths_to_pass_back() {
    let rig = rig(vec![found("b"), found("A"), found(".git")], HANG_GUARD);

    let listed = rig.folders.list(ME, Some(abs("work"))).expect("listed");

    let names: Vec<&str> = listed.entries.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, [".git", "A", "b"]);
    assert_eq!(listed.path, abs("work"));
    assert_eq!(listed.parent, Some(abs("")));
    assert_eq!(listed.entries[1].path, abs("A"));
    assert!(listed.entries[0].hidden && !listed.entries[1].hidden);
    assert!(!listed.truncated);
}

#[test]
fn without_a_path_the_home_folder_comes_first_then_the_drives() {
    let rig = rig(Vec::new(), HANG_GUARD);
    for start in [None, Some("  ".to_string())] {
        let listed = rig.folders.list(ME, start).expect("listed");
        let paths: Vec<&str> = listed.entries.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, [abs("home/me"), abs("")]);
        assert_eq!(listed.entries[0].name, "me");
        assert_eq!(listed.path, "");
        assert_eq!(listed.parent, None);
    }
}

#[test]
fn the_home_folder_reads_as_a_tilde_and_a_root_has_no_parent() {
    let rig = rig(Vec::new(), HANG_GUARD);
    let of = |rest: &str| rig.folders.list(ME, Some(abs(rest))).expect("listed");
    assert_eq!(of("home/me").display, "~");
    assert_eq!(
        of("home/me/work").display,
        format!("~{}work", std::path::MAIN_SEPARATOR)
    );
    assert!(!of("other").display.contains('~'));
    let root = of("");
    assert_eq!(root.parent, None);
    assert_eq!(root.path, abs(""));
}

#[test]
fn a_list_over_the_cap_is_cut_and_says_so() {
    let many = (0..MAX_ENTRIES + 1)
        .map(|i| found(&format!("f{i:05}")))
        .collect();
    let rig = rig(many, HANG_GUARD);
    let listed = rig.folders.list(ME, Some(abs("many"))).expect("listed");
    assert!(listed.truncated);
    assert_eq!(listed.entries.len(), MAX_ENTRIES);
    assert_eq!(listed.entries[0].name, "f00000");
}

#[test]
fn a_relative_path_is_refused_before_any_read() {
    let rig = rig(Vec::new(), HANG_GUARD);
    let refused = rig
        .folders
        .list(ME, Some("work".to_string()))
        .expect_err("not absolute");
    assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    assert!(rig.started.try_recv().is_err());
}

/// The limit passed with the read still out: the caller is told, and until that read comes back nobody starts another there.
#[test]
fn a_stuck_read_times_out_and_blocks_its_drive_until_it_comes_back() {
    let rig = rig(vec![found("a")], Duration::ZERO);

    let timed_out = rig
        .folders
        .list(ME, Some(abs("stuck")))
        .expect_err("no answer within the limit");
    assert_eq!(timed_out.code(), ErrorCode::Timeout);
    assert_eq!(reason(&timed_out), "timed_out");
    assert!(rig.started.recv_timeout(HANG_GUARD).is_ok());

    let again = rig
        .folders
        .list(Asker::Conn(2), Some(abs("stuck")))
        .expect_err("the read is still out");
    assert_eq!(again.code(), ErrorCode::Conflict);
    assert_eq!(reason(&again), "still_waiting");
    assert!(
        rig.started.try_recv().is_err(),
        "no second read was started behind the stuck one"
    );

    rig.release();
    assert!(
        wait_until(HANG_GUARD, || rig.running() == 0),
        "the stuck read gives its place back"
    );
}

/// Only a read past the limit blocks its drive.
#[test]
fn a_read_within_the_limit_does_not_block_the_drive() {
    let rig = rig(vec![found("a")], HANG_GUARD);
    let waiting = {
        let folders = rig.folders.clone();
        std::thread::spawn(move || folders.list(ME, Some(abs("stuck"))))
    };
    rig.started
        .recv_timeout(HANG_GUARD)
        .expect("the first read started");

    rig.folders
        .list(Asker::Conn(2), Some(abs("quick")))
        .expect("another caller reads the same drive meanwhile");
    rig.clock.advance(HANG_GUARD);
    let refused = rig
        .folders
        .list(Asker::Conn(2), Some(abs("quick")))
        .expect_err("the first read is past the limit now");
    assert_eq!(reason(&refused), "still_waiting");

    rig.release();
    waiting.join().unwrap().expect("the first read came back");
}

#[test]
fn a_newer_listing_of_the_same_caller_gives_the_older_one_up() {
    let rig = rig(vec![found("a")], HANG_GUARD);
    let older = rig.spawn(ME, "stuck");
    rig.begun();

    // The start list, which does not need the older one's place.
    rig.folders
        .list(ME, None)
        .expect("the newer one is answered");

    // The older read is still held at the gate: it was answered without coming back.
    let given_up = older.join().unwrap().expect_err("given up");
    assert_eq!(reason(&given_up), "superseded");
    assert_eq!(rig.waiting(), 0);
    rig.release();
}

/// ★A burst on a share that does not answer starts one read★: each newer listing gives up the one before and waits for the read that runs.
#[test]
fn a_burst_of_one_caller_on_one_drive_runs_one_read() {
    let rig = rig(vec![found("a")], HANG_GUARD);
    let mut listings = vec![rig.spawn(ME, "stuck")];
    rig.begun();
    for _ in 0..5 {
        listings.push(rig.spawn(ME, "stuck"));
        let older = listings.remove(0).join().unwrap().expect_err("given up");
        assert_eq!(reason(&older), "superseded");
        assert_eq!(rig.running(), 1);
    }
    assert!(rig.started.try_recv().is_err(), "no second read began");

    rig.release();
    let last = listings.remove(0).join().unwrap();
    last.expect("the last one reads once the place is free");
    rig.begun();
    assert!(
        rig.started.try_recv().is_err(),
        "the ones given up while they waited never read"
    );
}

#[test]
fn a_drive_takes_two_reads_and_a_third_caller_waits_for_a_place() {
    let rig = rig(vec![found("a")], HANG_GUARD);
    let running = [
        rig.spawn(Asker::Conn(1), "stuck"),
        rig.spawn(Asker::Conn(2), "stuck"),
    ];
    rig.begun();
    rig.begun();
    let third = rig.spawn(Asker::Conn(3), "stuck");
    assert!(wait_until(HANG_GUARD, || rig.waiting() == 3));
    let volume = Place::Folder(PathBuf::from(abs("stuck"))).volume();
    assert_eq!(
        lock(&rig.folders.shared.state).place_for(
            Asker::Conn(3),
            &volume,
            rig.clock.now(),
            HANG_GUARD
        ),
        ReadPlace::Busy
    );
    assert!(rig.started.try_recv().is_err(), "it has not begun");

    rig.release();
    third.join().unwrap().expect("read when a place came free");
    for listing in running {
        listing.join().unwrap().expect("came back");
    }
}

/// No place came free within the listing's own limit: the reason is the reads in the way, not the folder asked for.
#[test]
fn a_listing_that_never_got_a_place_is_answered_still_waiting() {
    let rig = rig(Vec::new(), Duration::from_millis(1));
    for number in 1..=2 {
        book(&rig, number, Asker::Conn(number), "C:");
    }
    // The clock stands still, so neither is past the limit by it; the listing's own wait is.
    let listing = rig.folders.begin(ME);
    let refused = rig
        .folders
        .read(listing, "C:".to_string(), || panic!("no place, no read"))
        .err()
        .expect("no place");
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert_eq!(reason(&refused), "still_waiting");
}

fn book(rig: &Rig, read: u64, asker: Asker, volume: &str) {
    lock(&rig.folders.shared.state).reading.insert(
        read,
        Reading {
            asker,
            listing: 0,
            volume: volume.to_string(),
            since: rig.clock.now(),
            wanted: true,
        },
    );
}

#[test]
fn the_reads_of_all_drives_together_are_bounded() {
    let rig = rig(Vec::new(), HANG_GUARD);
    for number in 1..=MAX_READS as u64 {
        book(
            &rig,
            number,
            Asker::Conn(number),
            &format!("share {number}"),
        );
    }
    let place = |rig: &Rig| {
        lock(&rig.folders.shared.state).place_for(ME, "C:", rig.clock.now(), HANG_GUARD)
    };
    assert_eq!(place(&rig), ReadPlace::Busy);
    rig.clock.advance(HANG_GUARD);
    assert_eq!(place(&rig), ReadPlace::Stuck, "none will come free soon");
    lock(&rig.folders.shared.state).reading.remove(&1);
    assert_eq!(place(&rig), ReadPlace::Free);
}

/// The thread of a read was made, and the caller asked for another listing before it ran.
#[test]
fn a_read_that_was_given_up_before_it_began_does_not_begin() {
    let rig = rig(Vec::new(), HANG_GUARD);
    book(&rig, 1, ME, "C:");
    book(&rig, 2, Asker::Conn(2), "C:");
    rig.folders.begin(ME);
    let ran = |read: u64| {
        let mut ran = false;
        let place = ReadingGuard {
            shared: rig.folders.shared.clone(),
            read,
        };
        rig.folders.shared.carry_out(place, || {
            ran = true;
            Came::Read(Ok(Level::default()))
        });
        ran
    };
    assert!(!ran(1), "given up");
    assert!(ran(2), "another caller's");
    assert_eq!(rig.running(), 0, "both places are given back");
}

/// ★A dead link does not take its drive with it★: the read through it is booked under the link.
#[test]
fn a_stuck_link_leaves_its_drive_usable() {
    let rig = rig(vec![found("a")], HANG_GUARD);
    let through = rig.spawn(ME, "link/stuck");
    rig.begun();
    rig.clock.advance(HANG_GUARD);

    rig.list(Asker::Conn(2), "quick")
        .expect("the drive answers while the link does not");
    let again = rig
        .list(Asker::Conn(2), "link/other")
        .expect_err("the link is stuck");
    assert_eq!(reason(&again), "still_waiting");

    rig.release();
    through.join().unwrap().expect("came back");
}

#[test]
fn a_folder_whose_name_is_not_unicode_is_left_out_and_counted() {
    let rig = rig_at(Vec::new(), HANG_GUARD, non_utf8_path(&abs("home/me")));
    let listed = rig.folders.list(ME, None).expect("listed");
    let paths: Vec<&str> = listed.entries.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(paths, [abs("")], "the home folder has no path to give");
    assert_eq!(listed.unspellable, 1);
}

/// The disk side: links are found and not followed, and what is no folder is left out.
#[test]
fn the_disk_names_the_first_link_on_the_way() {
    let dir = std::env::temp_dir().join(format!("engram-host-folders-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("target").join("inner")).unwrap();
    let link = dir.join("link");
    link_dir(&dir.join("target"), &link).unwrap();

    let first = |path: &Path| OsFolders.link_on_the_way(path);
    // The temp folder itself may stand behind a link (macOS).
    if first(&dir).is_none() {
        assert_eq!(first(&dir.join("target").join("inner")), None);
        assert_eq!(first(&link), Some(link.clone()));
        assert_eq!(first(&link.join("inner")), Some(link.clone()));
    }
    let level = OsFolders.level(&dir).expect("listed");
    let mut names: Vec<&str> = level.folders.iter().map(|row| row.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["link", "target"]);

    unlink_dir(&link).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_command_checks_its_arguments_and_answers_the_declared_shape() {
    let host = HostCommands::over(HostFolders::new(
        Arc::new(OsFolders),
        Arc::new(SystemClock),
        HANG_GUARD,
    ));
    let typo = host
        .call(FOLDERS, &mut json!({ "pth": "x" }), &Caller::Shell(1))
        .err()
        .expect("an unknown field is bounced");
    assert_eq!(typo.code(), ErrorCode::InvalidArgument);

    let dir = std::env::temp_dir().join(format!("engram-host-folders-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(dir.join("inner")).unwrap();
    std::fs::write(dir.join("file.txt"), "x").unwrap();
    let mut args = json!({ "path": dir.to_string_lossy() });
    let future = host
        .call(FOLDERS, &mut args, &Caller::Shell(1))
        .expect("accepted");
    let listed = engram_dashboard_command::testing::block_on(future).expect("listed");
    assert_eq!(
        listed["entries"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
    assert_eq!(listed["entries"][0]["name"], "inner");

    let mut args = json!({ "path": dir.join("gone").to_string_lossy() });
    let future = host
        .call(FOLDERS, &mut args, &Caller::Shell(1))
        .expect("accepted");
    let missing = engram_dashboard_command::testing::block_on(future).expect_err("no such folder");
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert_eq!(reason(&missing), "not_found");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_declaration_is_clean() {
    for spec in COMMAND_SPECS {
        engram_dashboard_command::lint_spec(spec).expect(spec.name);
    }
}
