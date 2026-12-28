//! `host.folders` — the folders of this PC, one level at a time: what a client on another machine picks a working folder from (the phone's folder
//!   picker). A bus command of the daemon, declared beside its producer and joined into the daemon table behind
//!   `control::commands::call_daemon_command` (the only entrance).
//!
//! The PC spells every path, in the answer and in each row; a client passes one back as it got it and never joins two. A path is answered with
//!   `/` as its separator, as the library's are (ADR-0420).
//!
//! A read runs on a thread of its own and is waited for at most [`LIMIT`]: a dead network share does not answer for minutes, and the OS call
//!   cannot be cancelled. So that tries do not pile up behind it, the reads that run are bounded, and ★a read keeps its place until its OS call
//!   has returned★, whoever still waits for it:
//! - per drive or share [`MAX_READS_PER_VOLUME`], one of them per caller, and [`MAX_READS`] in total;
//! - one listing at a time per caller — a newer one gives the older one up, which is then answered at once and starts no read any more;
//! - a listing without a place waits for one within its own limit, and is answered "still waiting" if none came free — at once while a read there
//!   is stuck past the limit.
//!
//! ★A path that goes through a link is booked under that link, not under its drive★: the link may lead to a dead share, and the drive it stands on
//!   must stay usable. A link in a list is not followed where the system tells its kind without (`leads_to_folder`).
//!
//! ★The limit must stay inside the seat of an ordinary command★ (`CommandDeliveries::DEFAULT_DEADLINE`, 7 s), or the caller gets the seat's
//!   `TIMEOUT` instead of the reason given here.
//!
//! Lock: one leaf mutex, not held while reading or spawning.
// ADR-0553, ADR-0420

use std::collections::HashMap;
use std::io;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use engram_dashboard_agent::types::AgentId;
use engram_dashboard_base::sync::lock;
use engram_dashboard_base::time::{Clock, SystemClock};
use engram_dashboard_command::{
    blocking_handler, declare_commands, CommandDecl, CommandError, CommandFuture, CommandSpec,
    CommandTable, ErrorCode, RetryMode,
};
use engram_dashboard_platform::fs::{
    drive_roots, forward_slash_text, is_hidden_entry, leads_to_folder,
};

use crate::command_delivery::{Caller, CommandDeliveries};
use crate::conn_port::ConnId;

declare_commands! {
    catalog_version: 1;

    /// One folder.
    struct HostFolderRow {
        name: String,
        /// Pass it back as `path` to list what is in it.
        path: String,
        /// A name with a leading dot, or the hidden attribute on Windows.
        hidden: bool,
    }

    /// The folders in one folder of this PC, by name — folders only, one level, at most 1000. Without `path`: the home folder, then the drives.
    /// A folder that cannot be opened is listed and refused when asked for. Every refusal but INVALID_ARGUMENT carries `args.reason`: not_found |
    /// timed_out (no answer within 5 s, as a disconnected network share) | still_waiting (not read: earlier reads there, or too many elsewhere,
    /// have not come back) | superseded (the same caller asked for another listing meanwhile) | unreadable.
    #[effect(Read)]
    #[since(1)]
    "host.folders" => args HostFoldersArgs {
        /// An absolute path; absent = where to start.
        path: Option<String>,
    } -> ok HostFoldersOk {
        /// The folder listed, as this PC spells it; empty for the start list.
        path: String,
        /// The same for reading: the home folder as `~`. Empty for the start list.
        display: String,
        /// The folder above; absent at a drive's root and for the start list.
        parent: Option<String>,
        entries: Vec<HostFolderRow>,
        /// More folders exist than are listed — name the path of one that is not.
        truncated: bool,
        /// Folders left out because their name is not valid Unicode, so no path text leads to them.
        unspellable: u32,
    } errors [NOT_FOUND, CONFLICT, TIMEOUT];
}

const FOLDERS: &str = "host.folders";

/// How long one listing is waited for — the library's limit for a folder (`engram_dashboard_asset_library` `folder::IO_LIMIT`).
const LIMIT: Duration = Duration::from_secs(5);

const _: () = assert!(
    LIMIT.as_millis() < CommandDeliveries::DEFAULT_DEADLINE.as_millis(),
    "the listing outlasts its command's seat"
);

/// Unverified value: a longer list is of little use for picking, and a path beyond it can be typed.
const MAX_ENTRIES: usize = 1000;

/// Two, so that one caller's slow folder does not keep the others off the drive. Unverified value.
const MAX_READS_PER_VOLUME: usize = 2;

/// Each stuck read holds an OS thread. Unverified value.
const MAX_READS: usize = 16;

const THREAD_NAME: &str = "host-folders";

/// Whose listing it is — a newer one of the same caller gives the older one up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Asker {
    Conn(ConnId),
    Agent(AgentId),
}

impl From<&Caller> for Asker {
    fn from(caller: &Caller) -> Self {
        match caller {
            Caller::Shell(conn) | Caller::Phone(conn, _) => Self::Conn(*conn),
            Caller::Agent(identity) => Self::Agent(identity.agent_id),
        }
    }
}

/// The `host.*` table. ★The table is not handed out★: the only way to its handler is [`HostCommands::call`].
pub(crate) struct HostCommands {
    folders: Arc<HostFolders>,
}

impl HostCommands {
    pub(crate) fn new() -> Self {
        Self::over(HostFolders::new(
            Arc::new(OsFolders),
            Arc::new(SystemClock),
            LIMIT,
        ))
    }

    fn over(folders: HostFolders) -> Self {
        Self {
            folders: Arc::new(folders),
        }
    }

    pub(crate) fn contains(&self, name: &str) -> bool {
        self.specs().any(|spec| spec.name == name)
    }

    pub(crate) fn specs(&self) -> impl Iterator<Item = &'static CommandSpec> + '_ {
        COMMAND_SPECS.iter().copied()
    }

    pub(crate) fn decls(&self) -> Vec<CommandDecl> {
        // A declaration does not depend on the caller.
        self.table_for(Asker::Conn(0)).decls()
    }

    /// The argument check (ADR-0157), then the handler's future — blocking, finished on its first poll.
    pub(crate) fn call(
        &self,
        name: &str,
        args: &mut serde_json::Value,
        caller: &Caller,
    ) -> Result<CommandFuture, CommandError> {
        let table = self.table_for(caller.into());
        table.check_args(name, args)?;
        table
            .call(name, args)
            .ok_or_else(|| CommandError::internal(format!("'{name}' is not in the host table")))
    }

    /// Made per call: a handler sees its arguments only, and this one must know its caller.
    fn table_for(&self, asker: Asker) -> CommandTable {
        let folders = self.folders.clone();
        let mut table = CommandTable::new(COMMAND_SPECS);
        table
            .insert(
                FOLDERS,
                blocking_handler(move |args: HostFoldersArgs| folders.list(asker, args.path)),
            )
            .expect("could not plug host.folders into the table");
        table
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    name: String,
    /// As the answer spells it ([`Level::add`]).
    path: String,
    hidden: bool,
}

#[derive(Debug, Clone, Default)]
struct Level {
    folders: Vec<Found>,
    unspellable: u32,
}

impl Level {
    /// ★The one way in★: a lossy path would be passed back and name nothing, or another folder.
    fn add(&mut self, name: String, path: &Path, hidden: bool) {
        if path.to_str().is_none() {
            self.unspellable += 1;
            return;
        }
        self.folders.push(Found {
            name,
            path: forward_slash_text(path),
            hidden,
        });
    }
}

/// The disk side — tests plug in reads they hold.
trait FolderReads: Send + Sync {
    fn home(&self) -> Option<PathBuf>;
    fn drives(&self) -> Vec<PathBuf>;
    /// The first link on the way to `dir`, itself included. It is not followed.
    fn link_on_the_way(&self, dir: &Path) -> Option<PathBuf>;
    /// The folders in `dir`, in any order.
    fn level(&self, dir: &Path) -> io::Result<Level>;
}

struct OsFolders;

impl FolderReads for OsFolders {
    fn home(&self) -> Option<PathBuf> {
        engram_dashboard_platform::env::home_dir()
    }

    fn drives(&self) -> Vec<PathBuf> {
        drive_roots()
    }

    fn link_on_the_way(&self, dir: &Path) -> Option<PathBuf> {
        let mut from_the_root: Vec<&Path> = dir.ancestors().collect();
        from_the_root.reverse();
        // Nothing past the first link is looked at: the system would follow it to get there.
        from_the_root
            .into_iter()
            .find(|part| std::fs::symlink_metadata(part).is_ok_and(|meta| meta.is_symlink()))
            .map(Path::to_path_buf)
    }

    fn level(&self, dir: &Path) -> io::Result<Level> {
        let mut level = Level::default();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let folder = leads_to_folder(&entry).unwrap_or_else(|e| {
                tracing::debug!("host.folders left out an entry whose type could not be read: {e}");
                false
            });
            if folder {
                level.add(
                    entry.file_name().to_string_lossy().into_owned(),
                    &entry.path(),
                    is_hidden_entry(&entry),
                );
            }
        }
        Ok(level)
    }
}

/// What a call asks for.
#[derive(Debug, Clone)]
enum Place {
    Start,
    Folder(PathBuf),
}

impl Place {
    fn of(path: Option<String>) -> Result<Self, CommandError> {
        let Some(text) = path.filter(|text| !text.trim().is_empty()) else {
            return Ok(Self::Start);
        };
        let given = Path::new(&text);
        if !given.is_absolute() {
            return Err(CommandError::invalid_argument(
                "path must be absolute — call host.folders without it for the home folder and the drives",
            ));
        }
        // Text only, no disk: the separators are made this PC's, and on Windows `.` and `..` are folded.
        std::path::absolute(given)
            .map(Self::Folder)
            .map_err(|e| CommandError::invalid_argument(format!("path cannot be read: {e}")))
    }

    /// What a stuck read blocks when no link is on the way: the drive or the share. Where a path names neither, the folder itself — a dead mount
    ///   there must not block the whole tree.
    fn volume(&self) -> String {
        let Self::Folder(path) = self else {
            return String::new();
        };
        match path.components().next() {
            Some(Component::Prefix(prefix)) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    format!("{}:", char::from(letter).to_ascii_uppercase())
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                    r"\\{}\{}",
                    server.to_string_lossy().to_uppercase(),
                    share.to_string_lossy().to_uppercase()
                ),
                _ => path.to_string_lossy().into_owned(),
            },
            _ => path.to_string_lossy().into_owned(),
        }
    }
}

/// What a read thread brings back.
enum Came {
    Read(io::Result<Level>),
    /// Nothing was listed: the path goes through this link.
    Through(PathBuf),
}

struct Reading {
    asker: Asker,
    /// The listing it reads for.
    listing: u64,
    volume: String,
    since: Instant,
    /// `false` = the caller asked for another listing: a read that has not begun does not begin.
    wanted: bool,
}

/// May a listing start its read now?
#[derive(Debug, PartialEq, Eq)]
enum ReadPlace {
    Free,
    Busy,
    /// Waiting is no use: what is in the way is past the limit.
    Stuck,
}

#[derive(Default)]
struct State {
    /// The newest listing of each caller that has one under way, by its number.
    latest: HashMap<Asker, u64>,
    /// Every read whose thread has not come back, given up or not, by a number of its own: a listing through a link reads twice.
    reading: HashMap<u64, Reading>,
    /// What came back and has not been taken yet, by its listing.
    came: HashMap<u64, Came>,
    last_number: u64,
}

impl State {
    fn next_number(&mut self) -> u64 {
        self.last_number += 1;
        self.last_number
    }

    fn is_latest(&self, asker: Asker, number: u64) -> bool {
        self.latest.get(&asker) == Some(&number)
    }

    fn place_for(&self, asker: Asker, volume: &str, now: Instant, limit: Duration) -> ReadPlace {
        let is_stuck = |reading: &&Reading| now.duration_since(reading.since) >= limit;
        let there: Vec<&Reading> = self
            .reading
            .values()
            .filter(|reading| reading.volume == volume)
            .collect();
        if there.iter().any(is_stuck) || self.reading.values().filter(is_stuck).count() >= MAX_READS
        {
            return ReadPlace::Stuck;
        }
        if there.len() >= MAX_READS_PER_VOLUME
            || there.iter().any(|reading| reading.asker == asker)
            || self.reading.len() >= MAX_READS
        {
            return ReadPlace::Busy;
        }
        ReadPlace::Free
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// A read came back, or a caller asked for another listing.
    moved: Condvar,
}

impl Shared {
    /// The body of a read thread. The place is given back in the same step as the answer: whoever asks again on it finds the drive free.
    fn carry_out(&self, place: ReadingGuard, job: impl FnOnce() -> Came) {
        let wanted = lock(&self.state)
            .reading
            .get(&place.read)
            .is_some_and(|reading| reading.wanted);
        if !wanted {
            return;
        }
        let came = job();
        let mut state = lock(&self.state);
        if let Some(reading) = state.reading.remove(&place.read) {
            if state.is_latest(reading.asker, reading.listing) {
                state.came.insert(reading.listing, came);
            }
        }
        drop(state);
        self.moved.notify_all();
    }
}

struct HostFolders {
    reads: Arc<dyn FolderReads>,
    clock: Arc<dyn Clock>,
    limit: Duration,
    shared: Arc<Shared>,
}

/// One read's place in [`State::reading`] — given back however its thread ends.
struct ReadingGuard {
    shared: Arc<Shared>,
    read: u64,
}

impl Drop for ReadingGuard {
    fn drop(&mut self) {
        lock(&self.shared.state).reading.remove(&self.read);
        self.shared.moved.notify_all();
    }
}

/// One listing under way.
#[derive(Clone, Copy)]
struct Listing {
    asker: Asker,
    number: u64,
    /// The end of its limit — one for the waits of all its steps.
    until: Instant,
}

impl HostFolders {
    fn new(reads: Arc<dyn FolderReads>, clock: Arc<dyn Clock>, limit: Duration) -> Self {
        Self {
            reads,
            clock,
            limit,
            shared: Arc::default(),
        }
    }

    fn list(&self, asker: Asker, path: Option<String>) -> Result<HostFoldersOk, CommandError> {
        let place = Place::of(path)?;
        let listing = self.begin(asker);
        let level = self.level_of(listing, &place);
        self.end(listing);
        Ok(self.answer(&place, level?))
    }

    /// The older listing of the same caller is given up here, before the newer one asks for a place.
    fn begin(&self, asker: Asker) -> Listing {
        let mut state = lock(&self.shared.state);
        let number = state.next_number();
        state.latest.insert(asker, number);
        for reading in state.reading.values_mut() {
            if reading.asker == asker {
                reading.wanted = false;
            }
        }
        drop(state);
        self.shared.moved.notify_all();
        Listing {
            asker,
            number,
            until: Instant::now() + self.limit,
        }
    }

    fn end(&self, listing: Listing) {
        let mut state = lock(&self.shared.state);
        state.came.remove(&listing.number);
        if state.is_latest(listing.asker, listing.number) {
            state.latest.remove(&listing.asker);
        }
    }

    /// A path through a link takes two reads: the first finds the link, the second lists under the link's own name.
    fn level_of(&self, listing: Listing, place: &Place) -> Result<Level, CommandError> {
        let mut volume = place.volume();
        let mut known_link = false;
        loop {
            let (reads, place) = (self.reads.clone(), place.clone());
            let came = self.read(listing, volume, move || {
                read_place(reads.as_ref(), &place, known_link)
            })?;
            match came {
                Came::Read(read) => return read.map_err(|e| unreadable(&e)),
                Came::Through(link) => {
                    volume = forward_slash_text(&link).to_uppercase();
                    known_link = true;
                }
            }
        }
    }

    /// One read of a listing: a place under `volume`, then `job` on a thread of its own, then what it brings.
    fn read(
        &self,
        listing: Listing,
        volume: String,
        job: impl FnOnce() -> Came + Send + 'static,
    ) -> Result<Came, CommandError> {
        let Listing { asker, number, .. } = listing;
        let mut state = lock(&self.shared.state);
        loop {
            if !state.is_latest(asker, number) {
                return Err(superseded());
            }
            match state.place_for(asker, &volume, self.clock.now(), self.limit) {
                ReadPlace::Free => break,
                ReadPlace::Stuck => return Err(still_waiting()),
                ReadPlace::Busy => {}
            }
            state = self.wait(state, listing.until).ok_or_else(still_waiting)?;
        }
        let read = state.next_number();
        state.reading.insert(
            read,
            Reading {
                asker,
                listing: number,
                volume,
                since: self.clock.now(),
                wanted: true,
            },
        );
        drop(state);

        let place = ReadingGuard {
            shared: self.shared.clone(),
            read,
        };
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name(THREAD_NAME.to_string())
            .spawn(move || shared.carry_out(place, job))
            .map_err(|e| unreadable(&e))?;

        let mut state = lock(&self.shared.state);
        loop {
            if let Some(came) = state.came.remove(&number) {
                return Ok(came);
            }
            if !state.is_latest(asker, number) {
                return Err(superseded());
            }
            state = self.wait(state, listing.until).ok_or_else(|| {
                refused(
                    ErrorCode::Timeout,
                    "timed_out",
                    "the folder did not answer in time — it may be on a disconnected network share",
                )
            })?;
        }
    }

    /// Waits until something moved; `None` = the listing's limit has passed.
    fn wait<'a>(
        &self,
        state: MutexGuard<'a, State>,
        until: Instant,
    ) -> Option<MutexGuard<'a, State>> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let (state, _) = self
            .shared
            .moved
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner);
        Some(state)
    }

    fn answer(&self, place: &Place, level: Level) -> HostFoldersOk {
        let Level {
            folders: mut found,
            unspellable,
        } = level;
        let truncated = found.len() > MAX_ENTRIES;
        found.truncate(MAX_ENTRIES);
        let entries = found
            .into_iter()
            .map(|folder| HostFolderRow {
                name: folder.name,
                path: folder.path,
                hidden: folder.hidden,
            })
            .collect();
        let (path, display, parent) = match place {
            Place::Start => (String::new(), String::new(), None),
            Place::Folder(dir) => (
                forward_slash_text(dir),
                display(dir, self.reads.home().as_deref()),
                dir.parent().map(forward_slash_text),
            ),
        };
        HostFoldersOk {
            path,
            display,
            parent,
            entries,
            truncated,
            unspellable,
        }
    }
}

fn by_name(found: &mut [Found]) {
    found.sort_by_cached_key(|folder| (folder.name.to_lowercase(), folder.name.clone()));
}

/// What a read thread does. `known_link` = the read is booked under the link on the way already.
fn read_place(reads: &dyn FolderReads, place: &Place, known_link: bool) -> Came {
    let dir = match place {
        Place::Start => return Came::Read(Ok(start_list(reads))),
        Place::Folder(dir) => dir,
    };
    if !known_link {
        if let Some(link) = reads.link_on_the_way(dir) {
            return Came::Through(link);
        }
    }
    Came::Read(reads.level(dir).map(|mut level| {
        by_name(&mut level.folders);
        level
    }))
}

fn start_list(reads: &dyn FolderReads) -> Level {
    let mut level = Level::default();
    for path in reads.home().into_iter().chain(reads.drives()) {
        let name = match path.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            // A root has no last name.
            None => path.to_string_lossy().trim_end_matches('\\').to_string(),
        };
        level.add(name, &path, false);
    }
    level
}

fn display(dir: &Path, home: Option<&Path>) -> String {
    let below_home = home.and_then(|home| dir.strip_prefix(home).ok());
    match below_home {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => dir.display().to_string(),
    }
}

fn unreadable(e: &io::Error) -> CommandError {
    match e.kind() {
        io::ErrorKind::NotFound => refused(
            ErrorCode::NotFound,
            "not_found",
            "there is no such folder on this PC",
        ),
        io::ErrorKind::NotADirectory => {
            CommandError::invalid_argument("path names a file, not a folder")
        }
        _ => refused(
            ErrorCode::Conflict,
            "unreadable",
            &format!("the folder cannot be read: {e}"),
        ),
    }
}

fn superseded() -> CommandError {
    refused(
        ErrorCode::Conflict,
        "superseded",
        "another listing was asked for meanwhile — this one was given up",
    )
}

fn still_waiting() -> CommandError {
    refused(
        ErrorCode::Conflict,
        "still_waiting",
        "earlier folder reads have not come back yet, so this folder was not read — one may be on a disconnected network share",
    )
}

/// A refusal with its machine-readable reason. No retry: the daemon keeps no finished request to answer again (`command_delivery`).
fn refused(code: ErrorCode, reason: &str, message: &str) -> CommandError {
    CommandError::with_retry(code, message, RetryMode::Never).with_args(serde_json::Map::from_iter(
        [("reason".to_owned(), serde_json::json!(reason))],
    ))
}

#[cfg(test)]
mod tests;
