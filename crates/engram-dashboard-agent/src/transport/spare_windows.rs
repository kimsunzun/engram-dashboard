//! The end of a terminal's process group that spares window programs: a Notepad with unsaved text must not go because the shell it was
//!   started from ends (ADR-0604). Every other member is ended through a pinned handle, the group is listed again until nobody is left to
//!   end, and then the group is let go, so its owner's drop ends nobody.
//!
//! Spared = a program linked for windows and what it started. The console host is neither ended nor spared: it is linked as a window
//!   program too, but ends by itself with the last program on its console.
// ADR-0604

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

use engram_dashboard_platform::group::GroupRef;
use engram_dashboard_platform::process::is_console_host;
use engram_dashboard_platform::program_file::{subsystem, Subsystem};
use engram_dashboard_platform::window::has_visible_window;

use crate::transport::process_group::{pin_member, Pinned};

/// A member can start another program between its listing and its end; that one is found by the next round. Unverified; it stops a chain of
///   programs that keep starting each other.
const MAX_ROUNDS: u32 = 5;
/// How long all rounds together wait for ended members to be gone and for a list that is briefly incomplete meanwhile — the time a spawn
///   failure gives its child (`transport/spawn.rs` `REAP_BUDGET`).
pub(crate) const EXIT_BUDGET: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);
/// What the whole group's end gives its members too (`PtyTransport::shutdown`).
const EXIT_CODE: u32 = 1;

/// The group as this end needs it — a fake in tests.
pub(crate) trait Members {
    fn member_pids(&self) -> io::Result<Vec<u32>>;
    /// Pinned with the right to end it; `None` = no member any more.
    fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>>;
    fn outlive_owner(&self) -> io::Result<()>;
}

impl Members for GroupRef {
    fn member_pids(&self) -> io::Result<Vec<u32>> {
        GroupRef::member_pids(self)
    }

    fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
        pin_member(self, pid, true)
    }

    fn outlive_owner(&self) -> io::Result<()> {
        GroupRef::outlive_owner(self)
    }
}

/// What one end did, for its log line.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Swept {
    /// Listings that found somebody to end.
    pub(crate) rounds: u32,
    pub(crate) ended: usize,
    pub(crate) spared: usize,
    /// Why somebody who should have ended may be left.
    pub(crate) incomplete: Option<String>,
}

/// Whether the program `image`, running as `pid`, is one for windows. A file that cannot be read says nothing, so its process is one only
///   while it shows a window.
pub(crate) fn is_window_program(pid: u32, image: &str) -> bool {
    match subsystem(Path::new(image)) {
        Ok(subsystem) => subsystem == Subsystem::Windowed,
        Err(_) => has_visible_window(pid),
    }
}

struct Member {
    pin: Box<dyn Pinned>,
    window: bool,
    console_host: bool,
}

/// Ends the console programs of `group` and lets the rest live on. ★Before the console closes★: a program that goes on writing to it can
///   keep the close from returning (ADR-0562 decision 7).
///
/// ★The shell's exit code is read before this★ — a shell still being torn down is a member and gets another code here.
pub(crate) fn end_console_programs(
    group: &dyn Members,
    is_window_program: &dyn Fn(u32, &str) -> bool,
    budget: Duration,
) -> Swept {
    let deadline = Instant::now() + budget;
    let mut swept = Swept::default();
    // Kept over the rounds: a pinned number is not given to another process, so a parent that has ended still names its children.
    let mut members: BTreeMap<u32, Member> = BTreeMap::new();
    loop {
        let pids = match list(group, deadline) {
            Ok(pids) => pids,
            Err(e) => {
                swept.incomplete = Some(format!("the members could not be listed: {e}"));
                break;
            }
        };
        for pid in pids {
            if members.contains_key(&pid) {
                continue;
            }
            match group.pin(pid) {
                Ok(Some(pin)) => {
                    let image = &pin.facts().image;
                    let console_host = is_console_host(image);
                    let window = !console_host && is_window_program(pid, image);
                    members.insert(
                        pid,
                        Member {
                            pin,
                            window,
                            console_host,
                        },
                    );
                }
                Ok(None) => {}
                Err(e) => swept.incomplete = Some(format!("member {pid} could not be held: {e}")),
            }
        }
        let spared = spared(&members);
        swept.spared = spared
            .iter()
            .filter(|pid| !has_exited(&members[*pid]))
            .count();
        let mut to_end: Vec<&Member> = members
            .iter()
            .filter(|(pid, member)| !spared.contains(pid) && !member.console_host)
            .map(|(_, member)| member)
            .filter(|member| !has_exited(member))
            .collect();
        if to_end.is_empty() {
            break;
        }
        if swept.rounds == MAX_ROUNDS {
            swept.incomplete = Some(format!(
                "{} still run after {MAX_ROUNDS} rounds",
                to_end.len()
            ));
            break;
        }
        swept.rounds += 1;
        // The oldest first: one that starts others is older than they are.
        to_end.sort_by_key(|member| member.pin.facts().create);
        let mut refused = None;
        for member in &to_end {
            match member.pin.classify(member.pin.terminate_raw(EXIT_CODE)) {
                Ok(_) => swept.ended += 1,
                // A member that is being torn down already refuses it too - the shell does, right after its end (measured). Whether it
                //   went shows below.
                Err(e) => refused = Some(e),
            }
        }
        while to_end.iter().any(|member| !has_exited(member)) && Instant::now() < deadline {
            std::thread::sleep(POLL);
        }
        if let Some(member) = to_end.iter().find(|member| !has_exited(member)) {
            swept.incomplete = Some(format!(
                "{:?} did not end: {}",
                member.pin.facts().image,
                refused.map_or("no error".to_owned(), |e| e.to_string())
            ));
            break;
        }
    }
    if let Err(e) = group.outlive_owner() {
        swept.incomplete = Some(format!("the group could not be let go: {e}"));
    }
    swept
}

/// The list is briefly incomplete while a member is torn down, so an `Err` is asked again until `deadline`.
fn list(group: &dyn Members, deadline: Instant) -> io::Result<Vec<u32>> {
    loop {
        match group.member_pids() {
            Err(_) if Instant::now() < deadline => std::thread::sleep(POLL),
            answer => return answer,
        }
    }
}

/// A wait query that fails counts as "still there".
fn has_exited(member: &Member) -> bool {
    matches!(member.pin.exited(), Ok(true))
}

/// The window programs and everything below them. A child is one only if it is not older than the process that holds its parent's number.
fn spared(members: &BTreeMap<u32, Member>) -> BTreeSet<u32> {
    let mut spared: BTreeSet<u32> = members
        .iter()
        .filter(|(_, member)| member.window)
        .map(|(pid, _)| *pid)
        .collect();
    loop {
        let below: Vec<u32> = members
            .iter()
            .filter(|(pid, _)| !spared.contains(pid))
            .filter(|(_, member)| {
                let facts = member.pin.facts();
                spared.contains(&facts.ppid)
                    && members.get(&facts.ppid).is_some_and(|parent| {
                        let born = parent.pin.facts().create;
                        born != 0 && born <= facts.create
                    })
            })
            .map(|(pid, _)| *pid)
            .collect();
        if below.is_empty() {
            return spared;
        }
        spared.extend(below);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use crate::transport::process_group::{MemberKill, ProcessFacts};

    /// Long enough for every end below; nothing here waits for it to run out.
    const BUDGET: Duration = Duration::from_secs(60);

    #[derive(Clone)]
    struct Process {
        facts: ProcessFacts,
        exited: bool,
        /// What an end does to it.
        on_end: OnEnd,
    }

    #[derive(Clone)]
    enum OnEnd {
        Goes,
        /// It had started another program since the listing, which does the same up to the number in the second place.
        GoesAfterStarting(u32, u32),
        /// It is torn down already: the end is refused, and it goes.
        IsGoing,
        Stays,
    }

    #[derive(Default)]
    struct World {
        processes: HashMap<u32, Process>,
        /// This many listings fail before one answers.
        listings_that_fail: u32,
        ended: Vec<u32>,
        let_go: bool,
    }

    struct Group(Arc<Mutex<World>>);

    impl Group {
        /// `(pid, parent, born, program)`.
        fn of(processes: &[(u32, u32, u64, &str)]) -> Self {
            let world = World::default();
            let group = Self(Arc::new(Mutex::new(world)));
            for (pid, ppid, create, image) in processes {
                group.start(*pid, *ppid, *create, image);
            }
            group
        }

        fn start(&self, pid: u32, ppid: u32, create: u64, image: &str) {
            let facts = ProcessFacts {
                ppid,
                create,
                image: image.to_owned(),
                cmdline: String::new(),
            };
            let process = Process {
                facts,
                exited: false,
                on_end: OnEnd::Goes,
            };
            self.0.lock().unwrap().processes.insert(pid, process);
        }

        fn when_ended(self, pid: u32, on_end: OnEnd) -> Self {
            let mut world = self.0.lock().unwrap();
            world.processes.get_mut(&pid).expect("started").on_end = on_end;
            drop(world);
            self
        }

        fn sweep(&self, budget: Duration) -> Swept {
            let window = |_pid: u32, image: &str| image.starts_with("window");
            let swept = end_console_programs(self, &window, budget);
            assert!(self.0.lock().unwrap().let_go, "whatever happened");
            swept
        }

        fn left(&self) -> Vec<u32> {
            let world = self.0.lock().unwrap();
            let living = world.processes.iter().filter(|(_, p)| !p.exited);
            let mut left: Vec<u32> = living.map(|(pid, _)| *pid).collect();
            left.sort_unstable();
            left
        }
    }

    impl Members for Group {
        fn member_pids(&self) -> io::Result<Vec<u32>> {
            let mut world = self.0.lock().unwrap();
            if world.listings_that_fail > 0 {
                world.listings_that_fail -= 1;
                return Err(io::Error::other("incomplete"));
            }
            drop(world);
            Ok(self.left())
        }

        fn pin(&self, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
            let facts = self.0.lock().unwrap().processes[&pid].facts.clone();
            let world = Arc::clone(&self.0);
            Ok(Some(Box::new(Held { pid, facts, world })))
        }

        fn outlive_owner(&self) -> io::Result<()> {
            self.0.lock().unwrap().let_go = true;
            Ok(())
        }
    }

    struct Held {
        pid: u32,
        facts: ProcessFacts,
        world: Arc<Mutex<World>>,
    }

    impl Pinned for Held {
        fn exited(&self) -> io::Result<bool> {
            Ok(self.world.lock().unwrap().processes[&self.pid].exited)
        }
        fn facts(&self) -> &ProcessFacts {
            &self.facts
        }
        fn terminate_raw(&self, _exit_code: u32) -> io::Result<()> {
            let on_end = {
                let mut world = self.world.lock().unwrap();
                world.ended.push(self.pid);
                let process = world.processes.get_mut(&self.pid).unwrap();
                process.exited = !matches!(process.on_end, OnEnd::Stays);
                process.on_end.clone()
            };
            match on_end {
                OnEnd::Goes => Ok(()),
                OnEnd::GoesAfterStarting(pid, last) => {
                    let next = Group(Arc::clone(&self.world));
                    next.start(pid, self.pid, u64::from(pid), "console");
                    if pid < last {
                        let _ = next.when_ended(pid, OnEnd::GoesAfterStarting(pid + 1, last));
                    }
                    Ok(())
                }
                OnEnd::IsGoing | OnEnd::Stays => Err(io::ErrorKind::PermissionDenied.into()),
            }
        }
        fn classify(&self, raw: io::Result<()>) -> io::Result<MemberKill> {
            raw.map(|()| MemberKill::Terminated)
        }
    }

    const CONHOST: &str = r"C:\Windows\System32\conhost.exe";

    #[test]
    fn window_programs_and_what_they_started_are_spared_and_everybody_else_ends() {
        let group = Group::of(&[
            (1, 0, 10, "shell"),
            (2, 1, 20, "server"),
            (3, 1, 30, "window"),
            (4, 3, 40, "console of the window program"),
            (5, 4, 50, "below it"),
            (6, 2, 60, "below the server"),
        ]);
        let swept = group.sweep(BUDGET);
        assert_eq!(group.left(), [3, 4, 5]);
        let expected = Swept {
            rounds: 1,
            ended: 3,
            spared: 3,
            incomplete: None,
        };
        assert_eq!(swept, expected);
        assert_eq!(group.0.lock().unwrap().ended, [1, 2, 6], "the oldest first");
    }

    /// It ends with its own console; ending it would take a spared program's console away, and sparing it would spare what it does not own.
    #[test]
    fn the_console_host_is_left_to_itself() {
        let group = Group::of(&[(1, 0, 10, "shell"), (2, 1, 20, CONHOST), (3, 2, 30, "x")]);
        let swept = group.sweep(BUDGET);
        assert_eq!(group.left(), [2]);
        assert_eq!((swept.ended, swept.spared), (2, 0));
    }

    /// The number of its dead parent was given to a window program that is younger than it.
    #[test]
    fn a_stale_parent_number_spares_nobody() {
        let group = Group::of(&[
            (1, 0, 10, "shell"),
            (2, 7, 20, "orphan"),
            (7, 1, 30, "window"),
        ]);
        group.sweep(BUDGET);
        assert_eq!(group.left(), [7]);
    }

    #[test]
    fn a_program_started_after_the_listing_ends_in_the_next_round() {
        let group = Group::of(&[(1, 0, 1, "shell")]).when_ended(1, OnEnd::GoesAfterStarting(2, 2));
        let swept = group.sweep(BUDGET);
        assert_eq!((swept.rounds, swept.ended, swept.incomplete), (2, 2, None));
        assert!(group.left().is_empty());
    }

    #[test]
    fn a_chain_that_never_ends_stops_after_the_last_round() {
        let group =
            Group::of(&[(1, 0, 1, "shell")]).when_ended(1, OnEnd::GoesAfterStarting(2, u32::MAX));
        let swept = group.sweep(BUDGET);
        assert_eq!(swept.rounds, MAX_ROUNDS);
        assert!(swept.incomplete.is_some());
        assert_eq!(group.left().len(), 1);
    }

    #[test]
    fn a_list_that_is_incomplete_for_a_moment_is_asked_again() {
        let group = Group::of(&[(1, 0, 1, "shell")]);
        group.0.lock().unwrap().listings_that_fail = 3;
        let swept = group.sweep(BUDGET);
        assert_eq!((swept.ended, swept.incomplete), (1, None));

        let group = Group::of(&[(1, 0, 1, "shell")]);
        group.0.lock().unwrap().listings_that_fail = u32::MAX;
        assert!(group.sweep(Duration::ZERO).incomplete.is_some());
    }

    #[test]
    fn a_refused_end_counts_only_when_the_member_stays() {
        let group = Group::of(&[(1, 0, 1, "shell")]).when_ended(1, OnEnd::IsGoing);
        assert_eq!(group.sweep(BUDGET).incomplete, None);
        let group = Group::of(&[(1, 0, 1, "shell")]).when_ended(1, OnEnd::Stays);
        assert!(group.sweep(Duration::ZERO).incomplete.is_some());
    }

    #[test]
    fn an_unreadable_program_without_a_window_is_no_window_program() {
        assert!(!is_window_program(u32::MAX, "no such file"));
        assert!(!is_window_program(u32::MAX, ""));
    }
}
