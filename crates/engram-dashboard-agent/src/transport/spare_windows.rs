//! The programs of one plain terminal: who started whom, and their end, which spares window programs - a Notepad with unsaved text must not
//!   go because the shell it was started from ends (ADR-0604). Every other member of the process group is ended through a pinned handle, the
//!   group is listed again until nobody is left to end, and then the group is let go, so its owner's drop ends nobody.
//!
//! Spared = a program linked for windows and everything below it, also when the programs in between are over by then: the group announces
//!   who joins, and who stands below a window program is noted then, while its parent is still known. The console host is neither ended nor
//!   spared: it is linked as a window program too, but ends by itself with the last program on its console.
//!
//! ★Known limit★ (`Known::below_a_spared`): a program counts as an orphan and is ended if the one that started it is over and was never
//!   looked at - it lived for less than a wake-up of the listener, it could not be held, or its announcement never came (delivery is not
//!   guaranteed) - or if that one's file could not be read while it ran: the handle of a program that is over does not name its file any more
//!   (measured, Windows 26200).
//!
//! ★When not everybody who should end is known to have ended★ (the group could not be listed, a member could not be held or did not go in
//!   time, the rounds ran out): the whole group is ended as an agent's is, unless a window program is known in it. If one is, its work is
//!   worth more than a leftover, and the group is let go.
// ADR-0604

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_platform::group::{GroupOwner, GroupRef, LeaderExitSweep};
use engram_dashboard_platform::process::is_console_host;
use engram_dashboard_platform::program_file::{subsystem, Subsystem};
use engram_dashboard_platform::window::has_visible_window;

use crate::transport::process_group::{pin_member, Births, Pinned, PortEvent};

/// A member can start another program between its listing and its end; that one is found by the next round. Unverified; it stops a chain of
///   programs that keep starting each other.
const MAX_ROUNDS: u32 = 5;
/// How long all rounds together wait for ended members to be gone and for a list that is briefly incomplete meanwhile — the time a spawn
///   failure gives its child (`transport/spawn.rs` `REAP_BUDGET`).
pub(crate) const EXIT_BUDGET: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);
/// What the whole group's end gives its members too (`PtyTransport::shutdown`).
const EXIT_CODE: u32 = 1;
/// Below this many noted programs nobody looks for the ones that are over. Unverified; each costs a process handle.
const KEPT_AT_LEAST: usize = 64;
/// A stop for a group that announces faster than it is read; the look for programs that are over is then left for later.
const DRAINED_AT_MOST: usize = 4096;

/// What a program's file says of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Window,
    Console,
    ConsoleHost,
    /// The file cannot be read. Such a program is one for windows only while it shows a window.
    Unreadable,
}

/// ★Known limit★: the file is read while the caller waits, so one on a share that cannot be reached holds it up for as long as the system
///   tries.
fn kind_of(image: &str) -> Kind {
    if is_console_host(image) {
        return Kind::ConsoleHost;
    }
    match subsystem(Path::new(image)) {
        Ok(Subsystem::Windowed) => Kind::Window,
        Ok(_) => Kind::Console,
        Err(_) => Kind::Unreadable,
    }
}

/// The group, and what is asked of its programs — a fake in tests.
pub(crate) trait Members: Send + Sync {
    fn member_pids(&self) -> io::Result<Vec<u32>>;
    /// `kill` = with the right to end it. `None` = no member any more.
    fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>>;
    fn outlive_owner(&self) -> io::Result<()>;
    /// Ends every member at once, window programs too.
    fn end_all(&self) -> io::Result<()>;
    /// Attaches a port that hears who joins, the present members first. Once per group.
    fn watch_births(&self) -> io::Result<Arc<dyn Births>>;
    /// ★Before the port is let go★ (`Births`).
    fn unwatch_births(&self) -> io::Result<()>;
    fn kind_of(&self, image: &str) -> Kind;
    fn shows_window(&self, pid: u32) -> bool;
}

/// The real one. It does not hold the group.
struct ProcessGroup {
    group: GroupRef,
    everybody: LeaderExitSweep,
}

impl Members for ProcessGroup {
    fn member_pids(&self) -> io::Result<Vec<u32>> {
        self.group.member_pids()
    }

    fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>> {
        pin_member(&self.group, pid, kill)
    }

    fn outlive_owner(&self) -> io::Result<()> {
        self.group.outlive_owner()
    }

    fn end_all(&self) -> io::Result<()> {
        self.everybody.end_rest()
    }

    fn watch_births(&self) -> io::Result<Arc<dyn Births>> {
        let kept = OnceLock::new();
        self.group.watch_births(|port| {
            let port: Arc<dyn Births> = port;
            let _ = kept.set(port);
            Ok(())
        })?;
        kept.into_inner()
            .ok_or_else(|| io::Error::other("the group handed out no port"))
    }

    fn unwatch_births(&self) -> io::Result<()> {
        self.group.unwatch_births()
    }

    fn kind_of(&self, image: &str) -> Kind {
        kind_of(image)
    }

    fn shows_window(&self, pid: u32) -> bool {
        has_visible_window(pid)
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
    /// The whole group was ended for it (head of this file).
    pub(crate) ended_whole: bool,
}

/// The programs of one run of a terminal. Its lock is a leaf: nothing here calls out of this file but to the OS.
pub(crate) struct Family {
    group: Box<dyn Members>,
    /// `None` = the group announces nobody; the end then goes by who is there.
    births: Option<Arc<dyn Births>>,
    known: Mutex<Known>,
}

struct Known {
    /// Everybody noted who is not known to be over. ★Each is held★, so its number is given to nobody else as long as it stands here. The hold
    ///   on one that is over keeps nobody from writing its file anew or deleting it (measured, Windows 26200).
    members: BTreeMap<u32, Member>,
    /// At this many the ones that are over are looked for.
    look_at: usize,
    swept: bool,
}

struct Member {
    pin: Box<dyn Pinned>,
    kind: Kind,
    /// It is a window program or stands below one. Never taken back.
    spared: bool,
}

impl Member {
    /// A wait query that fails counts as "still there".
    fn has_exited(&self) -> bool {
        matches!(self.pin.exited(), Ok(true))
    }

    /// It was looked at while it was only being created, so not even its file is known.
    fn is_nameless(&self) -> bool {
        self.pin.facts().image.is_empty()
    }

    /// Asks a program again whose file said nothing. It is held all the while, so `pid` is its own.
    fn look_again(&mut self, group: &dyn Members, pid: u32) {
        if let Ok(Some(pin)) = hold(group, pid) {
            self.kind = group.kind_of(&pin.facts().image);
            self.spared |= self.kind == Kind::Window;
            self.pin = pin;
        }
    }
}

impl Family {
    /// The programs of `owner`'s group; `None` on an OS that has no list of them.
    pub(crate) fn of(owner: &GroupOwner) -> Option<Self> {
        let group = owner.downgrade()?;
        let everybody = owner.after_leader_exit();
        Some(Self::watch(Box::new(ProcessGroup { group, everybody })))
    }

    /// Watches the group from now on. ★Make it before the program can have started others★.
    fn watch(group: Box<dyn Members>) -> Self {
        let births = match group.watch_births() {
            Ok(births) => Some(births),
            Err(e) => {
                tracing::warn!("PTY group cannot be watched: {e}");
                None
            }
        };
        Self {
            group,
            births,
            known: Mutex::new(Known {
                members: BTreeMap::new(),
                look_at: KEPT_AT_LEAST,
                swept: false,
            }),
        }
    }

    /// Notes at most one program that joined, waiting up to `wait` for it. ★For one thread that calls it again and again while the terminal
    ///   runs★: a program that was started and is over before the next call is not known ("Known limit" above). [`Self::end`] cuts the wait
    ///   short.
    pub(crate) fn listen(&self, wait: Duration) {
        if let Some(births) = &self.births {
            let mut known = sync::lock(&self.known);
            if !known.swept {
                let heard = births.next(wait);
                // ★Before the next one is over★: one that ended without a name is never known for what it was.
                known.look_again_at_the_nameless(&*self.group);
                match heard {
                    Ok(PortEvent::Joined(pid)) => {
                        let _ = known.note(&*self.group, pid);
                        known.forget_the_dead(&*self.group, &**births);
                        return;
                    }
                    Ok(PortEvent::Other | PortEvent::Timeout) => return,
                    Err(e) => tracing::debug!("PTY group birth not read: {e}"),
                }
            }
        }
        std::thread::sleep(wait);
    }

    /// Ends the console programs and lets the rest live on. ★Before the console closes★: a program that goes on writing to it can keep the
    ///   close from returning (ADR-0562 decision 7).
    ///
    /// ★Once per run★ — `None` = it was done before; a call beside another returns after it. A second one would judge anew who is left, with
    ///   ancestors gone meanwhile.
    ///
    /// ★The shell's exit code is read before this★ — a shell still being torn down is a member and gets another code here.
    pub(crate) fn end(&self, budget: Duration) -> Option<Swept> {
        if let Some(births) = &self.births {
            let _ = births.wake();
        }
        let mut known = sync::lock(&self.known);
        if std::mem::replace(&mut known.swept, true) {
            return None;
        }
        let mut swept = known.end(&*self.group, self.births.as_deref(), budget);
        known.members.clear();
        if self.births.is_some() {
            let _ = self.group.unwatch_births();
        }
        // The policy of this file's head. Kill-on-close stays with a group that is ended whole, so whoever joins it still goes with it.
        if swept.incomplete.is_some() && swept.spared == 0 {
            swept.ended_whole = true;
            if let Err(e) = self.group.end_all() {
                swept.incomplete = Some(format!("the group could not be ended: {e}"));
            }
        } else if let Err(e) = self.group.outlive_owner() {
            swept.incomplete = Some(format!("the group could not be let go: {e}"));
        }
        Some(swept)
    }
}

impl Drop for Family {
    fn drop(&mut self) {
        if self.births.is_some() && !sync::lock(&self.known).swept {
            let _ = self.group.unwatch_births();
        }
    }
}

impl Known {
    /// Looks at a member that is not known yet. `Err` = it is one, but nothing can be said of it.
    fn note(&mut self, group: &dyn Members, pid: u32) -> io::Result<()> {
        if self.members.contains_key(&pid) {
            return Ok(());
        }
        if let Some(pin) = hold(group, pid)? {
            let kind = group.kind_of(&pin.facts().image);
            let spared = kind == Kind::Window;
            self.members.insert(pid, Member { pin, kind, spared });
        }
        Ok(())
    }

    /// Whether the program that started `child` is known and spared. One that is younger than `child` got the number of its real parent.
    ///   ★Known limit★: a parent that is over and was never looked at is not known, so `child` is an orphan then, whoever stood above it.
    fn below_a_spared(&self, child: &dyn Pinned) -> bool {
        let facts = child.facts();
        self.members.get(&facts.ppid).is_some_and(|parent| {
            let born = parent.pin.facts().create;
            parent.spared && born != 0 && born <= facts.create
        })
    }

    /// Passes "spared" down to everybody below a spared program. ★Before a program that is over is forgotten★: only then its children are
    ///   told by it.
    fn settle(&mut self) {
        loop {
            let below: Vec<u32> = self
                .members
                .iter()
                .filter(|(_, member)| !member.spared && self.below_a_spared(&*member.pin))
                .map(|(pid, _)| *pid)
                .collect();
            if below.is_empty() {
                return;
            }
            for pid in below {
                if let Some(member) = self.members.get_mut(&pid) {
                    member.spared = true;
                }
            }
        }
    }

    /// Notes everybody announced by now. `false` = there may be more.
    fn drain(&mut self, group: &dyn Members, births: &dyn Births) -> bool {
        for _ in 0..DRAINED_AT_MOST {
            match births.next(Duration::ZERO) {
                Ok(PortEvent::Joined(pid)) => {
                    let _ = self.note(group, pid);
                }
                Ok(PortEvent::Other) => {}
                Ok(PortEvent::Timeout) => return true,
                Err(_) => return false,
            }
        }
        false
    }

    /// Keeps the notes as small as twice the programs that run. ★Who is over is asked before the announcements are read★: a program joins
    ///   while its parent lives, so every child of theirs is noted, with what it has from them, before they are forgotten.
    fn forget_the_dead(&mut self, group: &dyn Members, births: &dyn Births) {
        if self.members.len() < self.look_at {
            return;
        }
        let over: Vec<u32> = self
            .members
            .iter()
            .filter(|(_, member)| member.has_exited())
            .map(|(pid, _)| *pid)
            .collect();
        if self.drain(group, births) {
            self.look_again_at_the_unreadable(group);
            self.settle();
            for pid in over {
                self.members.remove(&pid);
            }
        }
        self.look_at = KEPT_AT_LEAST.max(2 * self.members.len());
    }

    fn end(&mut self, group: &dyn Members, births: Option<&dyn Births>, budget: Duration) -> Swept {
        let deadline = Instant::now() + budget;
        let mut swept = Swept::default();
        // Members nothing is known of but what the desktop shows.
        let mut unheld: Vec<(u32, io::Error)> = Vec::new();
        swept.incomplete = loop {
            if let Some(births) = births {
                self.drain(group, births);
            }
            let pids = match list(group, deadline) {
                Ok(pids) => pids,
                Err(e) => break Some(format!("the members could not be listed: {e}")),
            };
            unheld.clear();
            for pid in pids {
                if let Err(e) = self.note(group, pid) {
                    unheld.push((pid, e));
                }
            }
            self.look_again_at_the_unreadable(group);
            self.settle();
            let mut to_end: Vec<&Member> = self
                .running()
                .filter(|member| !member.spared && member.kind != Kind::ConsoleHost)
                .collect();
            if to_end.is_empty() {
                break unheld
                    .first()
                    .map(|(pid, e)| format!("member {pid} could not be held: {e}"));
            }
            if swept.rounds == MAX_ROUNDS {
                break Some(format!(
                    "{} still run after {MAX_ROUNDS} rounds",
                    to_end.len()
                ));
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
            while to_end.iter().any(|member| !member.has_exited()) && Instant::now() < deadline {
                std::thread::sleep(POLL);
            }
            if let Some(member) = to_end.iter().find(|member| !member.has_exited()) {
                break Some(format!(
                    "{:?} did not end: {}",
                    member.pin.facts().image,
                    refused.map_or("no error".to_owned(), |e| e.to_string())
                ));
            }
        };
        self.look_again_at_the_unreadable(group);
        self.settle();
        let shown = unheld
            .iter()
            .filter(|(pid, _)| group.shows_window(*pid))
            .count();
        swept.spared = shown + self.running().filter(|member| member.spared).count();
        swept
    }

    fn running(&self) -> impl Iterator<Item = &Member> {
        self.members.values().filter(|member| !member.has_exited())
    }

    fn look_again_at_the_nameless(&mut self, group: &dyn Members) {
        for (pid, member) in &mut self.members {
            if member.is_nameless() && !member.has_exited() {
                member.look_again(group, *pid);
            }
        }
    }

    /// If the file still says nothing, the windows decide. ★Before the notes are settled★, or what such a program started is told nothing.
    fn look_again_at_the_unreadable(&mut self, group: &dyn Members) {
        for (pid, member) in &mut self.members {
            if member.kind != Kind::Unreadable || member.has_exited() {
                continue;
            }
            member.look_again(group, *pid);
            if member.kind == Kind::Unreadable {
                member.spared |= group.shows_window(*pid);
            }
        }
    }
}

/// One that may not be ended is still somebody's parent.
fn hold(group: &dyn Members, pid: u32) -> io::Result<Option<Box<dyn Pinned>>> {
    group.pin(pid, true).or_else(|_| group.pin(pid, false))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet, VecDeque};
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::transport::process_group::{MemberKill, ProcessFacts};

    /// Long enough for every end below; nothing here waits for it to run out.
    const BUDGET: Duration = Duration::from_secs(60);

    struct Process {
        facts: ProcessFacts,
        /// Shared with everybody who holds the process.
        exited: Arc<AtomicBool>,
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
        announced: VecDeque<PortEvent>,
        /// The port tells nobody who joins.
        silent: bool,
        /// Nobody gets the right to end these.
        protected: HashSet<u32>,
        /// Nobody gets to hold these at all.
        closed: HashSet<u32>,
        with_a_window: HashSet<u32>,
        /// This many listings fail before one answers.
        listings_that_fail: u32,
        ended: Vec<u32>,
        let_go: bool,
        ended_whole: bool,
        watched: bool,
    }

    #[derive(Clone)]
    struct Group(Arc<Mutex<World>>);

    impl Group {
        /// (pid, parent, born, program).
        fn of(processes: &[(u32, u32, u64, &str)]) -> Self {
            let group = Self(Arc::default());
            for (pid, ppid, create, image) in processes {
                group.start(*pid, *ppid, *create, image);
            }
            group
        }

        /// As the OS does it: a number is given anew only when its process is over and nobody holds it.
        fn start(&self, pid: u32, ppid: u32, create: u64, image: &str) {
            let mut world = self.0.lock().unwrap();
            if let Some(before) = world.processes.get(&pid) {
                assert!(before.exited.load(Ordering::SeqCst), "{pid} runs");
                assert_eq!(Arc::strong_count(&before.exited), 1, "{pid} is held");
            }
            let facts = ProcessFacts {
                ppid,
                create,
                image: image.to_owned(),
                cmdline: String::new(),
            };
            let process = Process {
                facts,
                exited: Arc::default(),
                on_end: OnEnd::Goes,
            };
            world.processes.insert(pid, process);
            if !world.silent {
                world.announced.push_back(PortEvent::Joined(pid));
            }
        }

        fn exits(&self, pid: u32) {
            let mut world = self.0.lock().unwrap();
            world.processes[&pid].exited.store(true, Ordering::SeqCst);
            world.announced.push_back(PortEvent::Other);
        }

        fn when_ended(self, pid: u32, on_end: OnEnd) -> Self {
            let mut world = self.0.lock().unwrap();
            world.processes.get_mut(&pid).expect("started").on_end = on_end;
            drop(world);
            self
        }

        fn watch(&self) -> Family {
            Family::watch(Box::new(self.clone()))
        }

        fn sweep(&self, budget: Duration) -> Swept {
            self.sweep_of(&self.watch(), budget)
        }

        /// The group is either let go or ended whole, and nobody listens to it any more.
        fn sweep_of(&self, family: &Family, budget: Duration) -> Swept {
            let swept = family.end(budget).expect("the first end");
            let world = self.0.lock().unwrap();
            assert!(!world.watched);
            assert_eq!(world.ended_whole, swept.ended_whole);
            assert_eq!(world.let_go, !swept.ended_whole);
            swept
        }

        fn left(&self) -> Vec<u32> {
            let world = self.0.lock().unwrap();
            let living = world
                .processes
                .iter()
                .filter(|(_, p)| !p.exited.load(Ordering::SeqCst));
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

        fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>> {
            let world = self.0.lock().unwrap();
            if world.closed.contains(&pid) || (kill && world.protected.contains(&pid)) {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            let running = world
                .processes
                .get(&pid)
                .filter(|process| !process.exited.load(Ordering::SeqCst));
            Ok(running.map(|process| {
                Box::new(Held {
                    pid,
                    facts: process.facts.clone(),
                    exited: process.exited.clone(),
                    world: self.0.clone(),
                }) as Box<dyn Pinned>
            }))
        }

        fn outlive_owner(&self) -> io::Result<()> {
            self.0.lock().unwrap().let_go = true;
            Ok(())
        }

        fn end_all(&self) -> io::Result<()> {
            let mut world = self.0.lock().unwrap();
            world.ended_whole = true;
            for process in world.processes.values() {
                process.exited.store(true, Ordering::SeqCst);
            }
            Ok(())
        }

        fn watch_births(&self) -> io::Result<Arc<dyn Births>> {
            self.0.lock().unwrap().watched = true;
            Ok(Arc::new(Port(self.0.clone())))
        }

        fn unwatch_births(&self) -> io::Result<()> {
            self.0.lock().unwrap().watched = false;
            Ok(())
        }

        fn kind_of(&self, image: &str) -> Kind {
            match image {
                CONHOST => Kind::ConsoleHost,
                "" | "unreadable" => Kind::Unreadable,
                window if window.starts_with("window") => Kind::Window,
                _ => Kind::Console,
            }
        }

        fn shows_window(&self, pid: u32) -> bool {
            self.0.lock().unwrap().with_a_window.contains(&pid)
        }
    }

    struct Port(Arc<Mutex<World>>);

    impl Births for Port {
        fn next(&self, _wait: Duration) -> io::Result<PortEvent> {
            let event = self.0.lock().unwrap().announced.pop_front();
            Ok(event.unwrap_or(PortEvent::Timeout))
        }
    }

    struct Held {
        pid: u32,
        facts: ProcessFacts,
        exited: Arc<AtomicBool>,
        world: Arc<Mutex<World>>,
    }

    impl Pinned for Held {
        fn exited(&self) -> io::Result<bool> {
            Ok(self.exited.load(Ordering::SeqCst))
        }
        fn facts(&self) -> &ProcessFacts {
            &self.facts
        }
        fn terminate_raw(&self, _exit_code: u32) -> io::Result<()> {
            let on_end = {
                let mut world = self.world.lock().unwrap();
                world.ended.push(self.pid);
                if world.protected.contains(&self.pid) {
                    OnEnd::Stays
                } else {
                    world.processes[&self.pid].on_end.clone()
                }
            };
            let goes = !matches!(on_end, OnEnd::Stays);
            self.exited.store(goes, Ordering::SeqCst);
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

    /// With and without an announcement of any of them: who is there is judged by who is there.
    #[test]
    fn window_programs_and_what_they_started_are_spared_and_everybody_else_ends() {
        for silent in [false, true] {
            let group = Group::of(&[]);
            group.0.lock().unwrap().silent = silent;
            for (pid, ppid, create, image) in [
                (1, 0, 10, "shell"),
                (2, 1, 20, "server"),
                (9, 1, 30, "window"),
                (4, 9, 40, "console of the window program"),
                (5, 4, 50, "below it"),
                (6, 2, 60, "below the server"),
            ] {
                group.start(pid, ppid, create, image);
            }
            let swept = group.sweep(BUDGET);
            assert_eq!(group.left(), [4, 5, 9]);
            let expected = Swept {
                rounds: 1,
                ended: 3,
                spared: 3,
                incomplete: None,
                ended_whole: false,
            };
            assert_eq!(swept, expected);
            assert_eq!(group.0.lock().unwrap().ended, [1, 2, 6], "the oldest first");
        }
    }

    /// An IDE starts a console launcher, which starts a server and is over; the IDE runs, or is over too.
    // ADR-0604
    #[test]
    fn what_a_window_program_started_is_spared_after_those_between_are_over() {
        for the_ide_too in [false, true] {
            let group = Group::of(&[(1, 0, 10, "shell")]);
            let family = group.watch();
            let hear = || family.listen(Duration::ZERO);
            hear();
            group.start(2, 1, 20, "window");
            hear();
            group.start(3, 2, 30, "launcher");
            hear();
            group.start(4, 3, 40, "server");
            group.exits(3);
            if the_ide_too {
                group.exits(2);
            }
            // The server and both ends stand in the port still, as they do when the end of the terminal comes at once.
            for (parent, child) in [(5, 6), (7, 8)] {
                group.start(parent, 1, 50, "launcher of the shell");
                group.start(child, parent, 60, "server of the shell");
                group.exits(parent);
            }
            let swept = group.sweep_of(&family, BUDGET);
            let left: &[u32] = if the_ide_too { &[4] } else { &[2, 4] };
            assert_eq!(group.left(), left);
            assert_eq!(swept.incomplete, None);
            assert_eq!(group.0.lock().unwrap().ended, [1, 6, 8], "orphans end");
        }
    }

    /// Nobody may end it, so its first hold is refused; what it is and what it started can still be seen.
    #[test]
    fn a_window_program_that_may_not_be_ended_is_still_the_parent_of_what_it_started() {
        for silent in [false, true] {
            let group = Group::of(&[(1, 0, 10, "shell")]);
            {
                let mut world = group.0.lock().unwrap();
                world.silent = silent;
                world.protected.insert(2);
            }
            group.start(2, 1, 20, "window");
            group.start(3, 2, 30, "helper");
            let swept = group.sweep(BUDGET);
            assert_eq!(group.left(), [2, 3]);
            assert_eq!(swept.incomplete, None);
        }
    }

    /// Thousands of short programs, and in between a window program with a launcher that is over long before the end. The number of the
    ///   launcher goes to a program of the shell then.
    #[test]
    fn a_long_run_is_kept_small_and_a_number_given_anew_says_nothing() {
        const LAUNCHER: u32 = 3;
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "window")]);
        group.start(LAUNCHER, 2, 3, "launcher");
        group.start(4, LAUNCHER, 4, "server");
        let family = group.watch();
        let hear = || {
            while !group.0.lock().unwrap().announced.is_empty() {
                family.listen(Duration::ZERO);
            }
        };
        hear();
        group.exits(LAUNCHER);
        let mut most = 0;
        for pid in 100..5_100 {
            group.start(pid, 1, u64::from(pid), "short");
            hear();
            group.exits(pid);
            most = most.max(sync::lock(&family.known).members.len());
        }
        hear();
        assert!(most <= 2 * KEPT_AT_LEAST, "{most} were kept");

        group.start(LAUNCHER, 1, 6_000, "another program of the shell");
        hear();
        group.start(5, LAUNCHER, 6_001, "below it");
        hear();
        group.sweep_of(&family, BUDGET);
        assert_eq!(group.left(), [2, 4]);
    }

    /// The child was announced and its parent is over while nobody listened: the child is noted before the parent is forgotten.
    #[test]
    fn a_program_that_is_over_is_forgotten_only_after_its_children_were_noted() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "window")]);
        let family = group.watch();
        for _ in 0..2 {
            family.listen(Duration::ZERO);
        }
        let last = 100 + u32::try_from(KEPT_AT_LEAST).unwrap();
        for pid in 100..last {
            group.start(pid, 1, u64::from(pid), "short");
        }
        group.start(3, 2, 1_000, "helper");
        group.exits(2);
        for _ in 100..last {
            family.listen(Duration::ZERO);
        }
        assert!(!sync::lock(&family.known).members.contains_key(&2));
        group.sweep_of(&family, BUDGET);
        assert_eq!(group.left(), [3]);
    }

    /// The watcher and a close both come to the end of one run. The second would find the window program gone and end what it started.
    #[test]
    fn a_run_is_swept_once() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "window"), (3, 2, 3, "helper")]);
        let family = group.watch();
        group.sweep_of(&family, BUDGET);
        group.exits(2);
        assert_eq!(family.end(BUDGET), None);
        assert_eq!(group.left(), [3]);
    }

    /// The limit that the head of this file names.
    #[test]
    fn a_program_whose_parent_nobody_ever_saw_is_an_orphan() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "window")]);
        let family = group.watch();
        group.start(3, 2, 3, "launcher");
        group.start(4, 3, 4, "server");
        group.exits(3);
        group.sweep_of(&family, BUDGET);
        assert_eq!(group.left(), [2]);
    }

    #[test]
    fn a_program_that_cannot_be_read_is_spared_only_while_it_shows_a_window() {
        for shows in [false, true] {
            let group = Group::of(&[
                (1, 0, 1, "shell"),
                (2, 1, 2, "unreadable"),
                (3, 2, 3, "helper"),
            ]);
            let family = group.watch();
            for _ in 0..3 {
                family.listen(Duration::ZERO);
            }
            if shows {
                group.0.lock().unwrap().with_a_window.insert(2);
            }
            group.sweep_of(&family, BUDGET);
            let left: &[u32] = if shows { &[2, 3] } else { &[] };
            assert_eq!(group.left(), left);
        }
    }

    /// Looked at while it was only being created, a window program says nothing yet.
    #[test]
    fn a_program_that_could_not_be_read_at_first_is_looked_at_again() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "unreadable")]);
        let family = group.watch();
        for _ in 0..2 {
            family.listen(Duration::ZERO);
        }
        let mut world = group.0.lock().unwrap();
        world.processes.get_mut(&2).unwrap().facts.image = "window".to_owned();
        drop(world);
        group.sweep_of(&family, BUDGET);
        assert_eq!(group.left(), [2]);
    }

    impl Group {
        fn says(&self, pid: u32, image: &str) {
            let mut world = self.0.lock().unwrap();
            world.processes.get_mut(&pid).unwrap().facts.image = image.to_owned();
        }
    }

    /// A window program had no name at its first look. It starts a launcher, and both are over when the terminal ends; only the server runs.
    #[test]
    fn a_program_without_a_name_is_asked_again_before_it_is_over() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "")]);
        let family = group.watch();
        for _ in 0..2 {
            family.listen(Duration::ZERO);
        }
        group.says(2, "window");
        family.listen(Duration::ZERO);
        group.start(3, 2, 3, "server");
        group.exits(2);
        group.sweep_of(&family, BUDGET);
        assert_eq!(group.left(), [3]);
    }

    /// The notes of its dead launcher are dropped while the window program still runs, and its file could not be read at first.
    #[test]
    fn an_unreadable_program_is_looked_at_again_before_the_dead_are_forgotten() {
        for by_its_window in [false, true] {
            let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "unreadable")]);
            let family = group.watch();
            group.start(3, 2, 3, "launcher");
            group.start(4, 3, 4, "server");
            for _ in 0..4 {
                family.listen(Duration::ZERO);
            }
            group.exits(3);
            if by_its_window {
                group.0.lock().unwrap().with_a_window.insert(2);
            } else {
                group.says(2, "window");
            }
            for pid in 100..100 + u32::try_from(KEPT_AT_LEAST).unwrap() {
                group.start(pid, 1, u64::from(pid), "short");
            }
            while !group.0.lock().unwrap().announced.is_empty() {
                family.listen(Duration::ZERO);
            }
            assert!(!sync::lock(&family.known).members.contains_key(&3));
            group.sweep_of(&family, BUDGET);
            assert_eq!(group.left(), [2, 4], "by its window: {by_its_window}");
        }
    }

    /// Everything that keeps a sweep from its end, with a window program in the group and without one.
    // ADR-0604
    #[test]
    fn an_end_that_stays_incomplete_ends_the_whole_group_unless_a_window_program_is_in_it() {
        type Break = fn(&Group);
        let breaks: [(&str, Break); 4] = [
            ("no list", |group| {
                group.0.lock().unwrap().listings_that_fail = u32::MAX;
            }),
            ("a member that stays", |group| {
                let mut world = group.0.lock().unwrap();
                world.processes.get_mut(&2).unwrap().on_end = OnEnd::Stays;
            }),
            ("a member nobody can hold", |group| {
                group.0.lock().unwrap().closed.insert(2);
            }),
            ("no end of rounds", |group| {
                let mut world = group.0.lock().unwrap();
                world.processes.get_mut(&2).unwrap().on_end =
                    OnEnd::GoesAfterStarting(100, u32::MAX);
            }),
        ];
        for (what, spoil) in breaks {
            for with_window in [false, true] {
                let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "server")]);
                if with_window {
                    group.start(3, 1, 3, "window");
                }
                spoil(&group);
                let rounds = what == "no end of rounds";
                let swept = group.sweep(if rounds { BUDGET } else { Duration::ZERO });
                assert!(swept.incomplete.is_some(), "{what}");
                assert_eq!(swept.ended_whole, !with_window, "{what}");
                assert_eq!(group.left().contains(&3), with_window, "{what}");
                assert_eq!(group.left().is_empty(), !with_window, "{what}");
            }
        }
    }

    /// Of a member that nobody can hold only the desktop says something.
    #[test]
    fn a_member_nobody_can_hold_counts_as_a_window_program_while_it_shows_a_window() {
        let group = Group::of(&[(1, 0, 1, "shell"), (2, 1, 2, "whatever")]);
        {
            let mut world = group.0.lock().unwrap();
            world.closed.insert(2);
            world.with_a_window.insert(2);
        }
        let swept = group.sweep(BUDGET);
        assert!(swept.incomplete.is_some() && !swept.ended_whole);
        assert_eq!(group.left(), [2]);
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
        assert!(swept.ended_whole && group.left().is_empty());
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
    fn a_program_is_known_by_its_file() {
        assert_eq!(kind_of(CONHOST), Kind::ConsoleHost);
        for unreadable in ["no such file", ""] {
            assert_eq!(kind_of(unreadable), Kind::Unreadable);
        }
    }
}
