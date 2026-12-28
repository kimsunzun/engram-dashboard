//! The start-at-sign-in entry policy (ADR-0455) as decisions over ports: which install this is, what the start reconcile
//! writes, and which other installs' entries are dead. No Tauri, registry or disk here — [`super`] gives the production
//! ports and runs the decisions; the tests give fakes.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engram_dashboard_platform::fs::{same_path, RootKind};
use engram_dashboard_platform::startup::{
    approval_disabled, StartupValue, ValueData, APPROVED_ENABLED,
};

/// Every per-install value name is this prefix and the install id.
const NAME_PREFIX: &str = "engram-dashboard::";
const ID_LEN: usize = 12;
/// The fixed value names `tauri-plugin-autostart` wrote — the release and the dev `productName`.
const OLD_NAMES: [&str; 2] = ["engram-dashboard", "engram-dashboard-dev"];

/// This install's identity — what `install.json` holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) id: String,
    /// The exe path stored with the id.
    pub(crate) exe: String,
}

/// Whether `text` is an install id — 12 lowercase hex digits.
pub(crate) fn is_id(text: &str) -> bool {
    text.len() == ID_LEN && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn value_name(id: &str) -> String {
    format!("{NAME_PREFIX}{id}")
}

/// The data our values carry — the exe quoted, then the tray-only launch argument.
pub(crate) fn value_data(exe: &str) -> String {
    format!("\"{exe}\" {}", crate::pc::run::HIDDEN_ARG)
}

/// The exe a `REG_SZ` value starts. Quoted data must be exactly `"<exe>" --hidden`; unquoted data is the text before a
///   trailing ` --hidden`. Anything else = `None` (unparsable) — a `REG_EXPAND_SZ` too: its path is not the one Windows
///   starts.
fn data_exe(data: &ValueData) -> Option<PathBuf> {
    let ValueData::Text(data) = data else {
        return None;
    };
    let hidden = crate::pc::run::HIDDEN_ARG;
    let exe = match data.strip_prefix('"') {
        Some(quoted) => {
            let (exe, rest) = quoted.split_once('"')?;
            (rest.strip_prefix(' ')? == hidden).then_some(exe)?
        }
        None => data.strip_suffix(hidden)?.strip_suffix(' ')?,
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

fn is_install_name(name: &str) -> bool {
    name.strip_prefix(NAME_PREFIX).is_some_and(is_id)
}

/// Whether a fixed-name value is exactly this exe's — quoted or not, compared as paths are (the OS case rule, not Unicode
///   lowercase: names NTFS keeps apart stay apart).
fn is_legacy_of(data: &ValueData, current: &str) -> bool {
    data_exe(data).is_some_and(|exe| same_path(&exe, Path::new(current)))
}

/// Enabled = a string `Run` value and no Task Manager record saying it was turned off — the plugin's reading, so a Task
///   Manager disable still shows as off.
pub(crate) fn enabled(run: Option<&ValueData>, approved: Option<&ValueData>) -> bool {
    matches!(run, Some(ValueData::Text(_) | ValueData::Expand(_)))
        && !approved.is_some_and(approval_disabled)
}

/// One registry write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    SetRun {
        name: String,
        data: String,
    },
    /// Written only when the `StartupApproved\Run` key exists — as the plugin did.
    SetApproved {
        name: String,
        bytes: Vec<u8>,
    },
    /// An absent value counts as deleted.
    DeleteRun {
        name: String,
    },
    /// An absent value counts as deleted.
    DeleteApproved {
        name: String,
    },
}

pub(crate) fn enable_ops(name: &str, data: &str) -> Vec<Op> {
    vec![
        Op::SetRun {
            name: name.to_owned(),
            data: data.to_owned(),
        },
        Op::SetApproved {
            name: name.to_owned(),
            bytes: APPROVED_ENABLED.to_vec(),
        },
    ]
}

// ADR-0455: delete both values — the plugin left the `StartupApproved` one behind. The record goes first: only `Run` is
//   listed, so a record left after its `Run` value is gone would never be found again.
fn delete_ops(name: &str) -> Vec<Op> {
    vec![
        Op::DeleteApproved {
            name: name.to_owned(),
        },
        Op::DeleteRun {
            name: name.to_owned(),
        },
    ]
}

pub(crate) fn disable_ops(name: &str) -> Vec<Op> {
    delete_ops(name)
}

/// Why a registry step did not complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StepError {
    /// The shared mutex was not taken (held past the wait, or refused) — nothing ran.
    Busy(String),
    /// A read or write failed — what and why, for the log. The writes before it stand.
    Failed(String),
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy(e) => write!(f, "sign-in mutex not taken: {e}"),
            Self::Failed(detail) => f.write_str(detail),
        }
    }
}

fn failed(what: impl fmt::Debug, e: io::Error) -> StepError {
    StepError::Failed(format!("{what:?}: {e}"))
}

/// What the decisions read and write.
pub(crate) trait Ports {
    /// The kind of a path's root — no stat of the path.
    fn root(&self, path: &Path) -> RootKind;
    /// `Ok(false)` = not found.
    fn exists(&self, path: &Path) -> io::Result<bool>;
    /// Same file by file identity; by path key when either identity cannot be read.
    fn same_file(&self, a: &Path, b: &Path) -> bool;
    fn read_run(&self, name: &str) -> io::Result<Option<ValueData>>;
    fn read_approved(&self, name: &str) -> io::Result<Option<ValueData>>;
    fn write(&self, op: &Op) -> io::Result<()>;
    /// Runs `f` holding the mutex every install shares, waiting at most `wait` for it. `Busy` = not taken (`f` did not run).
    fn locked(
        &self,
        wait: Duration,
        f: &mut dyn FnMut() -> Result<(), StepError>,
    ) -> Result<(), StepError>;
}

fn write_all(ports: &dyn Ports, ops: &[Op]) -> Result<(), StepError> {
    ops.iter()
        .try_for_each(|op| ports.write(op).map_err(|e| failed(op, e)))
}

/// Runs `ops` in order under one hold of the shared mutex, stopping at the first failure.
// ADR-0455: every write to a sign-in value runs under the mutex all installs share; one hold covers one entry.
pub(crate) fn apply(ports: &dyn Ports, wait: Duration, ops: &[Op]) -> Result<(), StepError> {
    ports.locked(wait, &mut || write_all(ports, ops))
}

/// The `Run` and `StartupApproved\Run` values read at start.
#[derive(Debug, Default)]
pub(crate) struct Snapshot {
    pub(crate) run: Vec<StartupValue>,
    pub(crate) approved: Vec<StartupValue>,
}

impl Snapshot {
    fn run(&self, name: &str) -> Option<&ValueData> {
        find_value(&self.run, name)
    }

    fn approved(&self, name: &str) -> Option<&ValueData> {
        find_value(&self.approved, name)
    }

    fn enabled(&self, name: &str) -> bool {
        enabled(self.run(name), self.approved(name))
    }
}

fn find_value<'a>(values: &'a [StartupValue], name: &str) -> Option<&'a ValueData> {
    values.iter().find(|v| v.name == name).map(|v| &v.data)
}

/// How the stored identity relates to the running exe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    /// No identity stored (or none usable) — a new id.
    First,
    /// The stored exe is this exe — the id is kept.
    Same,
    /// The stored exe is gone — this install moved; the id is kept.
    Moved,
    /// The stored exe is another install's (or may be) — a new id; the copy starts off.
    Copy,
    /// No identity of ours was found (`First` or `Copy`), but a per-install value starts this exe — its id is taken.
    Adopted,
}

impl Found {
    /// The id is not one a value or the file already holds — it only lives once `install.json` is written.
    fn is_new(self) -> bool {
        matches!(self, Self::First | Self::Copy)
    }
}

// ADR-0455: only a path on a present local disk is probed (existence, identity), so no step waits on the network. A path
//   that may be another install's (network, unknown root) is this exe only by its path.
fn same_exe(exe: &Path, current: &str, ports: &dyn Ports) -> bool {
    let now = Path::new(current);
    if ports.root(exe) == RootKind::LocalPresent && ports.root(now) == RootKind::LocalPresent {
        ports.same_file(exe, now)
    } else {
        same_path(exe, now)
    }
}

// ADR-0455: a path that may be another install's is a copy unless it is this exe — never act on an entry that may belong to
//   another install.
fn find(stored: Option<&Identity>, current: &str, ports: &dyn Ports) -> Found {
    let Some(stored) = stored else {
        return Found::First;
    };
    let old = Path::new(&stored.exe);
    let same = || {
        if same_exe(old, current, ports) {
            Found::Same
        } else {
            Found::Copy
        }
    };
    match ports.root(old) {
        RootKind::LocalPresent => match ports.exists(old) {
            Ok(false) => Found::Moved,
            Ok(true) | Err(_) => same(),
        },
        // ADR-0455 (TRD hold H3): an unplugged or unmounted volume counts as a move — the two installs then share the id.
        RootKind::LocalAbsent => Found::Moved,
        RootKind::Network | RootKind::Unknown => same(),
    }
}

/// A per-install value seen in a snapshot — its exe parsed from the data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Candidate {
    pub(crate) name: String,
    data: ValueData,
    exe: PathBuf,
}

fn install_values<'a>(run: &'a [StartupValue]) -> impl Iterator<Item = Candidate> + 'a {
    run.iter()
        .filter(|value| is_install_name(&value.name))
        .filter_map(|value| {
            Some(Candidate {
                name: value.name.clone(),
                exe: data_exe(&value.data)?,
                data: value.data.clone(),
            })
        })
}

// ADR-0455: with no identity of ours (no file, an unusable one, or a copy), a per-install value that starts this exe is ours —
//   minting a new id would leave it starting the app with nothing able to turn it off. One is taken (an enabled one first, then
//   the lowest name); the others start this exe too and are removed.
fn adoption(
    current: &str,
    values: &Snapshot,
    ports: &dyn Ports,
) -> Option<(Candidate, Vec<Candidate>)> {
    let mut ours: Vec<Candidate> = install_values(&values.run)
        .filter(|candidate| same_exe(&candidate.exe, current, ports))
        .collect();
    ours.sort_by(|a, b| {
        (!values.enabled(&a.name), &a.name).cmp(&(!values.enabled(&b.name), &b.name))
    });
    let mut ours = ours.into_iter();
    let taken = ours.next()?;
    Some((taken, ours.collect()))
}

/// What the start reconcile does (steps 1–2), decided from what it read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StartPlan {
    pub(crate) found: Found,
    pub(crate) identity: Identity,
    /// `install.json` must be written — another id, or another exe path.
    pub(crate) store: bool,
    /// Step 1: our enabled entry's data rewritten to this exe (empty = nothing to rewrite).
    pub(crate) rewrite: Vec<Op>,
    /// Other per-install values that start this exe, removed when one was adopted.
    pub(crate) duplicates: Vec<Candidate>,
    /// Step 2: the old fixed names whose value started this exe when read — each is read again under the mutex.
    pub(crate) migrations: Vec<String>,
}

impl StartPlan {
    /// The plan when the values could not be read: no registry step, and a kept id is not stored again — a stored exe updated
    ///   without its rewrite would end the retry.
    pub(crate) fn without_registry(self) -> Self {
        Self {
            store: self.found.is_new(),
            rewrite: Vec::new(),
            duplicates: Vec::new(),
            migrations: Vec::new(),
            ..self
        }
    }
}

/// Steps 1–2 of the start reconcile as a plan: `stored` = `install.json` (`None` = absent or unusable), `current` = this exe,
///   `new_id` = the id a first run or a copy takes when no value of ours is found.
pub(crate) fn plan_start(
    stored: Option<&Identity>,
    current: &str,
    new_id: &str,
    values: &Snapshot,
    ports: &dyn Ports,
) -> StartPlan {
    let found = find(stored, current, ports);
    let (found, id, duplicates) = match stored {
        Some(stored) if !found.is_new() => (found, stored.id.clone(), Vec::new()),
        _ => match adoption(current, values, ports) {
            Some((taken, duplicates)) => (
                Found::Adopted,
                taken.name[NAME_PREFIX.len()..].to_owned(),
                duplicates,
            ),
            None => (found, new_id.to_owned(), Vec::new()),
        },
    };
    let name = value_name(&id);
    let data = value_data(current);
    // ADR-0455: only an enabled entry is rewritten — one Task Manager turned off keeps its data, and a copy starts off.
    let rewrite = if !found.is_new()
        && values.enabled(&name)
        && values.run(&name) != Some(&ValueData::Text(data.clone()))
    {
        vec![Op::SetRun { name, data }]
    } else {
        Vec::new()
    };
    let migrations = OLD_NAMES
        .iter()
        .filter(|old| {
            values
                .run(old)
                .is_some_and(|data| is_legacy_of(data, current))
        })
        .map(|old| (*old).to_owned())
        .collect();
    StartPlan {
        found,
        store: stored.is_none_or(|stored| stored.id != id || stored.exe != current),
        identity: Identity {
            id,
            exe: current.to_owned(),
        },
        rewrite,
        duplicates,
        migrations,
    }
}

/// The wait steps 1–2 share for the mutex. Once it is spent, or a step finds the mutex busy, the remaining registry steps are
///   skipped for this start (they run again at the next one) — logged once.
// ADR-0455: steps 1–2 run inline before the tray; one budget bounds the whole wait, not each step.
struct Budget {
    deadline: Instant,
    closed: bool,
}

impl Budget {
    fn new(wait: Duration) -> Self {
        Self {
            deadline: Instant::now() + wait,
            closed: false,
        }
    }

    /// Runs one step with the wait left; `None` = skipped.
    fn run<T>(
        &mut self,
        step: impl FnOnce(Duration) -> Result<T, StepError>,
    ) -> Option<Result<T, StepError>> {
        if self.closed {
            return None;
        }
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.close("wait spent");
            return None;
        }
        let result = step(left);
        if let Err(StepError::Busy(e)) = &result {
            self.close(e);
        }
        Some(result)
    }

    fn close(&mut self, why: &str) {
        self.closed = true;
        tracing::warn!(
            module = "sign_in",
            "sign-in mutex not taken; remaining start steps skipped: {why}"
        );
    }
}

/// Runs a [`StartPlan`]: step 1's rewrite, the identity store (`store`), the duplicates' removal, then the migrations — each
///   registry step under one hold of the shared mutex, all holds within `wait` together. Failures are logged and never stop the
///   start (nobody asked — no box).
/// `Err` = no usable identity this run: a new id that could not be stored (an entry under it would be unknown at the next
///   start, and alive, so never cleaned) — then no registry step runs.
pub(crate) fn run_start(
    plan: StartPlan,
    ports: &dyn Ports,
    wait: Duration,
    store: impl FnOnce(&Identity) -> io::Result<()>,
) -> Result<Identity, String> {
    let mut budget = Budget::new(wait);
    let mut stores = plan.store;
    if !plan.rewrite.is_empty() {
        match budget.run(|wait| apply(ports, wait, &plan.rewrite)) {
            Some(Ok(())) => {}
            failed => {
                if let Some(Err(e @ StepError::Failed(_))) = &failed {
                    tracing::warn!(module = "sign_in", "entry rewrite failed: {e}");
                }
                // ADR-0455: registry first, file second — the stored exe stays the old one, so the next start finds the move
                //   again and retries the rewrite.
                stores = false;
            }
        }
    }
    if stores {
        if let Err(e) = store(&plan.identity) {
            tracing::warn!(module = "sign_in", "install.json write failed: {e}");
            if plan.found.is_new() {
                return Err(format!("could not store the install id: {e}"));
            }
        }
    }
    let name = value_name(&plan.identity.id);
    let data = value_data(&plan.identity.exe);
    for duplicate in &plan.duplicates {
        if let Some(Err(e @ StepError::Failed(_))) =
            budget.run(|wait| remove_if(ports, wait, duplicate, &|| true))
        {
            tracing::warn!(module = "sign_in", name = %duplicate.name, "duplicate entry removal failed: {e}");
        }
    }
    for old in &plan.migrations {
        if let Some(Err(e @ StepError::Failed(_))) =
            budget.run(|wait| migrate(ports, wait, old, &plan.identity.exe, &name, &data))
        {
            tracing::warn!(module = "sign_in", "old entry migration failed: {e}");
        }
    }
    Ok(plan.identity)
}

/// Moves the old fixed-name value `old` to our `name` — read again under the mutex, and only while it still starts this exe.
///   `Ok(false)` = gone or changed; nothing written.
// ADR-0455: the state comes from the values read under the mutex (a Task Manager change after the start snapshot is kept), and
//   the record is written before `Run` — a failure after it leaves our value off or absent, never on while the old one was off.
fn migrate(
    ports: &dyn Ports,
    wait: Duration,
    old: &str,
    current: &str,
    name: &str,
    data: &str,
) -> Result<bool, StepError> {
    let mut moved = false;
    ports.locked(wait, &mut || {
        let Some(old_data) = ports.read_run(old).map_err(|e| failed(old, e))? else {
            return Ok(());
        };
        if !is_legacy_of(&old_data, current) {
            return Ok(());
        }
        let state = match ports.read_approved(old).map_err(|e| failed(old, e))? {
            Some(ValueData::Raw { bytes, .. }) => Op::SetApproved {
                name: name.to_owned(),
                bytes,
            },
            _ => Op::DeleteApproved {
                name: name.to_owned(),
            },
        };
        let mut ops = vec![
            state,
            Op::SetRun {
                name: name.to_owned(),
                data: data.to_owned(),
            },
        ];
        ops.extend(delete_ops(old));
        write_all(ports, &ops)?;
        moved = true;
        Ok(())
    })?;
    Ok(moved)
}

// ADR-0455: dead = on a present local disk and not found. A network path, an absent root or an unreadable exe is never dead.
fn dead(exe: &Path, ports: &dyn Ports) -> bool {
    ports.root(exe) == RootKind::LocalPresent && matches!(ports.exists(exe), Ok(false))
}

/// Step 3's candidates: exact per-install names other than `own` whose data parses and whose exe is dead.
pub(crate) fn cleanup_candidates(
    run: &[StartupValue],
    own: &str,
    ports: &dyn Ports,
) -> Vec<Candidate> {
    install_values(run)
        .filter(|candidate| candidate.name != own && dead(&candidate.exe, ports))
        .collect()
}

/// Deletes one value's `StartupApproved` and `Run` values — under the shared mutex, and only when a fresh read finds the same
///   type and data and `still` holds. `Ok(false)` = changed or already gone; nothing deleted.
// ADR-0455: the re-check sits under the mutex so an install that repairs or rewrites its entry meanwhile keeps it.
fn remove_if(
    ports: &dyn Ports,
    wait: Duration,
    candidate: &Candidate,
    still: &dyn Fn() -> bool,
) -> Result<bool, StepError> {
    let mut removed = false;
    ports.locked(wait, &mut || {
        let now = ports
            .read_run(&candidate.name)
            .map_err(|e| failed(&candidate.name, e))?;
        if now.as_ref() != Some(&candidate.data) || !still() {
            return Ok(());
        }
        write_all(ports, &delete_ops(&candidate.name))?;
        removed = true;
        Ok(())
    })?;
    Ok(removed)
}

/// Removes one dead candidate if it is still dead and unchanged — [`remove_if`].
pub(crate) fn clean(
    candidate: &Candidate,
    ports: &dyn Ports,
    wait: Duration,
) -> Result<bool, StepError> {
    remove_if(ports, wait, candidate, &|| dead(&candidate.exe, ports))
}

/// Step 3: every candidate, one mutex hold each (each waiting at most `wait`); failures are logged.
pub(crate) fn run_cleanup(run: &[StartupValue], own: &str, ports: &dyn Ports, wait: Duration) {
    for candidate in cleanup_candidates(run, own, ports) {
        match clean(&candidate, ports, wait) {
            Ok(true) => {
                tracing::info!(module = "sign_in", name = %candidate.name, "dead entry removed")
            }
            Ok(false) => {
                tracing::debug!(module = "sign_in", name = %candidate.name, "dead entry changed; kept")
            }
            Err(e) => {
                tracing::warn!(module = "sign_in", name = %candidate.name, "dead entry removal failed: {e}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::super::fake::{binary, disabled_record, Fake};
    use super::*;

    const EXE: &str = r"C:\Apps\Engram\engram-dashboard.exe";
    const OLD_EXE: &str = r"C:\Old\Engram\engram-dashboard.exe";
    const OTHER_EXE: &str = r"D:\Other\engram-dashboard.exe";
    const ID: &str = "0123456789ab";
    const NEW_ID: &str = "fedcba987654";
    const WAIT: Duration = Duration::from_secs(2);

    fn identity(id: &str, exe: &str) -> Identity {
        Identity {
            id: id.into(),
            exe: exe.into(),
        }
    }

    fn text(data: &str) -> Option<ValueData> {
        Some(ValueData::Text(data.into()))
    }

    fn plan_for(fake: &Fake, stored: Option<&Identity>, current: &str) -> StartPlan {
        plan_start(stored, current, NEW_ID, &fake.snapshot(), fake)
    }

    /// Plans and runs a start against the fake, storing into `stored`.
    fn start(
        fake: &Fake,
        stored: &RefCell<Option<Identity>>,
        current: &str,
    ) -> Result<Identity, String> {
        let plan = plan_for(fake, stored.borrow().as_ref(), current);
        run_start(plan, fake, WAIT, |identity| {
            *stored.borrow_mut() = Some(identity.clone());
            Ok(())
        })
    }

    // ── step 1: identity ──

    #[test]
    fn a_first_run_takes_a_new_id_and_stores_this_exe() {
        let fake = Fake::with_files(&[EXE]);
        assert_eq!(
            plan_for(&fake, None, EXE),
            StartPlan {
                found: Found::First,
                identity: identity(NEW_ID, EXE),
                store: true,
                rewrite: Vec::new(),
                duplicates: Vec::new(),
                migrations: Vec::new(),
            }
        );
    }

    #[test]
    fn the_same_exe_keeps_its_id_and_stores_nothing() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(EXE));
        let plan = plan_for(&fake, Some(&identity(ID, EXE)), EXE);
        assert_eq!((plan.found, plan.store), (Found::Same, false));
        assert_eq!(plan.identity, identity(ID, EXE));
        assert!(plan.rewrite.is_empty());
    }

    // ADR-0455: the same file reached by another spelling (case, a link) keeps the id; an enabled entry gets this spelling.
    #[test]
    fn the_same_file_by_another_path_keeps_the_id_and_rewrites_an_enabled_entry() {
        let alias = r"C:\Link\Engram\engram-dashboard.exe";
        let fake = Fake {
            same: vec![(alias.into(), EXE.into())],
            ..Fake::with_files(&[EXE, alias])
        };
        fake.set_run(&value_name(ID), &value_data(alias));
        let plan = plan_for(&fake, Some(&identity(ID, alias)), EXE);
        assert_eq!((plan.found, plan.store), (Found::Same, true));
        assert_eq!(
            plan.rewrite,
            [Op::SetRun {
                name: value_name(ID),
                data: value_data(EXE),
            }]
        );
    }

    #[test]
    fn a_moved_install_keeps_its_id_and_rewrites_only_an_enabled_entry() {
        // On.
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(OLD_EXE));
        let plan = plan_for(&fake, Some(&identity(ID, OLD_EXE)), EXE);
        assert_eq!((plan.found, plan.store), (Found::Moved, true));
        assert_eq!(plan.identity, identity(ID, EXE));
        assert_eq!(
            plan.rewrite,
            [Op::SetRun {
                name: value_name(ID),
                data: value_data(EXE),
            }]
        );

        // Off — no value.
        let fake = Fake::with_files(&[EXE]);
        let plan = plan_for(&fake, Some(&identity(ID, OLD_EXE)), EXE);
        assert_eq!(plan.found, Found::Moved);
        assert!(plan.rewrite.is_empty());

        // Turned off in Task Manager — its data is kept.
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(OLD_EXE));
        fake.set_approved(&value_name(ID), &disabled_record());
        let plan = plan_for(&fake, Some(&identity(ID, OLD_EXE)), EXE);
        assert_eq!(plan.found, Found::Moved);
        assert!(plan.rewrite.is_empty());
    }

    // ADR-0455: registry first, file second — a failed rewrite leaves the old exe stored, so the next start retries it.
    #[test]
    fn a_failed_rewrite_is_retried_at_the_next_start() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(OLD_EXE));
        let stored = RefCell::new(Some(identity(ID, OLD_EXE)));

        fake.fail_writes.set(true);
        assert_eq!(start(&fake, &stored, EXE), Ok(identity(ID, EXE)));
        assert_eq!(
            *stored.borrow(),
            Some(identity(ID, OLD_EXE)),
            "not stored after a failed rewrite"
        );
        assert_eq!(fake.run_of(&value_name(ID)), text(&value_data(OLD_EXE)));

        fake.fail_writes.set(false);
        assert_eq!(start(&fake, &stored, EXE), Ok(identity(ID, EXE)));
        assert_eq!(*stored.borrow(), Some(identity(ID, EXE)));
        assert_eq!(fake.run_of(&value_name(ID)), text(&value_data(EXE)));
    }

    #[test]
    fn a_copy_takes_a_new_id_starts_off_and_leaves_the_original_entry() {
        let fake = Fake::with_files(&[EXE, OTHER_EXE]);
        fake.set_run(&value_name(ID), &value_data(OTHER_EXE));
        let stored = RefCell::new(Some(identity(ID, OTHER_EXE)));
        assert_eq!(start(&fake, &stored, EXE), Ok(identity(NEW_ID, EXE)));
        assert_eq!(*stored.borrow(), Some(identity(NEW_ID, EXE)));
        assert_eq!(
            fake.run_of(&value_name(NEW_ID)),
            None,
            "the copy starts off"
        );
        assert_eq!(fake.run_of(&value_name(ID)), text(&value_data(OTHER_EXE)));
    }

    // A new id that cannot be stored is not used, and nothing is written under it — not even a migration.
    #[test]
    fn a_new_id_that_cannot_be_stored_is_not_used_and_skips_the_migration() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        let plan = plan_for(&fake, None, EXE);
        assert_eq!(plan.migrations, ["engram-dashboard"]);
        let failed = run_start(plan, &fake, WAIT, |_| {
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert!(failed.is_err());
        assert_eq!(fake.run_of(&value_name(NEW_ID)), None);
        assert_eq!(
            fake.run_of("engram-dashboard"),
            text(&format!("{EXE} --hidden"))
        );
        assert!(fake.log.borrow().is_empty());

        // A kept id stays usable when only the exe update fails.
        let plan = plan_for(&fake, Some(&identity(ID, OLD_EXE)), EXE);
        let kept = run_start(plan, &fake, WAIT, |_| {
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(kept, Ok(identity(ID, EXE)));
    }

    // ADR-0455: a stored exe on the network or an unknown root is never probed; it is this install only by its path.
    #[test]
    fn a_stored_exe_off_a_local_disk_is_compared_by_path_only() {
        let share = r"\\server\apps\Engram\engram-dashboard.exe";
        let fake = Fake::with_files(&[EXE]);
        let same = plan_for(&fake, Some(&identity(ID, share)), share);
        assert_eq!((same.found, same.store), (Found::Same, false));
        assert_eq!(
            same.identity,
            identity(ID, share),
            "the identity is unchanged"
        );
        let copy = plan_for(&fake, Some(&identity(ID, share)), EXE);
        assert_eq!(copy.found, Found::Copy);
        let unknown = plan_for(
            &fake,
            Some(&identity(ID, r"\\?\Volume{1}\engram-dashboard.exe")),
            EXE,
        );
        assert_eq!(unknown.found, Found::Copy);
        assert!(
            fake.probed.borrow().is_empty(),
            "{:?}",
            fake.probed.borrow()
        );
    }

    // ADR-0455 (TRD hold H3): a stored exe on a local drive whose volume is gone counts as a move.
    #[test]
    fn a_stored_exe_on_an_absent_volume_is_a_move() {
        let fake = Fake::with_files(&[EXE]);
        let plan = plan_for(
            &fake,
            Some(&identity(ID, r"E:\Engram\engram-dashboard.exe")),
            EXE,
        );
        assert_eq!((plan.found, plan.identity.id.as_str()), (Found::Moved, ID));
        assert!(fake.probed.borrow().is_empty());
    }

    // An exe whose existence cannot be read is neither moved nor dead: the same-file port decides (its path-key fallback is
    //   the production port's — tested in `super`).
    #[test]
    fn an_unreadable_stored_exe_is_decided_by_the_same_file_port() {
        let alias = r"C:\Apps\ENGRAM\engram-dashboard.exe";
        let fake = Fake {
            unreadable: [alias.to_owned()].into(),
            same: vec![(alias.into(), EXE.into())],
            ..Fake::with_files(&[EXE])
        };
        assert_eq!(
            plan_for(&fake, Some(&identity(ID, alias)), EXE).found,
            Found::Same
        );
        let fake = Fake {
            unreadable: [alias.to_owned()].into(),
            ..Fake::with_files(&[EXE])
        };
        assert_eq!(
            plan_for(&fake, Some(&identity(ID, alias)), EXE).found,
            Found::Copy
        );
    }

    #[test]
    fn values_unreadable_at_start_keep_the_stored_exe() {
        let fake = Fake::with_files(&[EXE]);
        let kept = plan_for(&fake, Some(&identity(ID, OLD_EXE)), EXE).without_registry();
        assert_eq!((kept.found, kept.store), (Found::Moved, false));
        let first = plan_for(&fake, None, EXE).without_registry();
        assert_eq!((first.found, first.store), (Found::First, true));
    }

    // ── adoption (no usable identity, but a value of ours) ──

    // ADR-0455: with no file (lost, unusable) a value that starts this exe is ours — its id is taken, so the tray reads and
    //   turns off the entry that actually starts the app.
    #[test]
    fn with_no_identity_a_value_that_starts_this_exe_is_adopted() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(EXE));
        fake.set_run(&value_name("111111111111"), &value_data(OTHER_EXE));
        let stored = RefCell::new(None);
        assert_eq!(start(&fake, &stored, EXE), Ok(identity(ID, EXE)));
        assert_eq!(*stored.borrow(), Some(identity(ID, EXE)));
        assert_eq!(
            fake.run_of(&value_name("111111111111")),
            text(&value_data(OTHER_EXE)),
            "another exe's value is never adopted nor removed"
        );
    }

    #[test]
    fn with_no_value_of_ours_a_new_id_is_taken() {
        let fake = Fake::with_files(&[EXE, OTHER_EXE]);
        fake.set_run(&value_name(ID), &value_data(OTHER_EXE));
        fake.set_run(&value_name("222222222222"), &value_data(OLD_EXE));
        let plan = plan_for(&fake, None, EXE);
        assert_eq!(
            (plan.found, plan.identity.id.as_str()),
            (Found::First, NEW_ID)
        );
        assert!(plan.duplicates.is_empty());
    }

    // A copy adopts too: the original install's value starts the original exe and stays, a value of this exe is taken.
    #[test]
    fn a_copy_adopts_a_value_of_its_own_exe_by_file_identity() {
        let alias = r"C:\Link\engram-dashboard.exe";
        let fake = Fake {
            same: vec![(alias.into(), EXE.into())],
            ..Fake::with_files(&[EXE, OTHER_EXE, alias])
        };
        fake.set_run(&value_name(ID), &value_data(OTHER_EXE));
        fake.set_run(&value_name("333333333333"), &value_data(alias));
        let stored = RefCell::new(Some(identity(ID, OTHER_EXE)));
        assert_eq!(
            start(&fake, &stored, EXE),
            Ok(identity("333333333333", EXE))
        );
        assert_eq!(
            fake.run_of(&value_name("333333333333")),
            text(&value_data(EXE)),
            "rewritten"
        );
        assert_eq!(fake.run_of(&value_name(ID)), text(&value_data(OTHER_EXE)));
    }

    // Several values start this exe: an enabled one is taken (then the lowest name), the others are removed with their records.
    #[test]
    fn of_several_values_of_this_exe_one_is_adopted_and_the_others_removed() {
        let fake = Fake::with_files(&[EXE]);
        for id in ["111111111111", "222222222222", "333333333333"] {
            fake.set_run(&value_name(id), &value_data(EXE));
        }
        fake.set_approved(&value_name("111111111111"), &disabled_record());
        fake.set_approved(&value_name("333333333333"), &APPROVED_ENABLED);
        let stored = RefCell::new(None);
        assert_eq!(
            start(&fake, &stored, EXE),
            Ok(identity("222222222222", EXE))
        );
        assert_eq!(
            fake.run_of(&value_name("222222222222")),
            text(&value_data(EXE))
        );
        for removed in ["111111111111", "333333333333"] {
            assert_eq!(fake.run_of(&value_name(removed)), None, "{removed}");
            assert_eq!(fake.approved_of(&value_name(removed)), None, "{removed}");
        }

        // All off: the lowest name.
        let fake = Fake::with_files(&[EXE]);
        for id in ["555555555555", "444444444444"] {
            fake.set_run(&value_name(id), &value_data(EXE));
            fake.set_approved(&value_name(id), &disabled_record());
        }
        let plan = plan_for(&fake, None, EXE);
        assert_eq!(plan.identity.id, "444444444444");
        assert_eq!(plan.duplicates.len(), 1);
    }

    // ── step 2: old fixed names ──

    #[test]
    fn an_old_value_of_this_exe_moves_to_our_name_with_its_state() {
        for old in OLD_NAMES {
            for data in [format!("{EXE} --hidden"), format!("\"{EXE}\" --hidden")] {
                let fake = Fake::with_files(&[EXE]);
                fake.set_run(old, &data);
                let stored = RefCell::new(Some(identity(ID, EXE)));
                start(&fake, &stored, EXE).unwrap();
                assert_eq!(fake.run_of(old), None, "{old}: {data}");
                assert_eq!(fake.run_of(&value_name(ID)), text(&value_data(EXE)));
                assert_eq!(fake.approved_of(&value_name(ID)), None, "{old}: {data}");
            }
        }

        // Turned off in Task Manager: the record moves with it, and the old one goes.
        let fake = Fake::with_files(&[EXE]);
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        fake.set_approved("engram-dashboard", &disabled_record());
        let stored = RefCell::new(None);
        start(&fake, &stored, EXE).unwrap();
        let ours = value_name(NEW_ID);
        assert_eq!(fake.approved_of(&ours), Some(binary(&disabled_record())));
        assert_eq!(fake.approved_of("engram-dashboard"), None);
        assert!(!enabled(
            fake.run_of(&ours).as_ref(),
            fake.approved_of(&ours).as_ref()
        ));
    }

    // Case differs only as the OS folds file names: the same exe.
    #[test]
    fn an_old_value_matches_by_the_os_path_rule() {
        let fake = Fake::with_files(&[EXE]);
        let spelled = format!("{} --hidden", EXE.to_uppercase());
        fake.set_run("engram-dashboard", &spelled);
        let same = same_path(Path::new(&EXE.to_uppercase()), Path::new(EXE));
        let plan = plan_for(&fake, Some(&identity(ID, EXE)), EXE);
        assert_eq!(!plan.migrations.is_empty(), same);
    }

    // ADR-0455: names NTFS keeps apart — KELVIN SIGN and K — stay apart, though Unicode lowercase folds them together.
    #[test]
    fn an_old_value_of_a_name_only_unicode_lowercase_equates_is_left_alone() {
        let exe = r"C:\Apps\k.exe";
        let kelvin = "C:\\Apps\\\u{212A}.exe";
        assert_eq!(kelvin.to_lowercase(), exe.to_lowercase(), "the trap");
        let fake = Fake::with_files(&[exe]);
        fake.set_run("engram-dashboard", &format!("{kelvin} --hidden"));
        let plan = plan_for(&fake, Some(&identity(ID, exe)), exe);
        assert!(plan.migrations.is_empty());
    }

    #[test]
    fn an_old_value_of_another_exe_is_left_alone() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run("engram-dashboard", &format!("{OTHER_EXE} --hidden"));
        fake.set_run("engram-dashboard-dev", &format!("{EXE} --hidden --other"));
        fake.set_run("engram-dashboard-other", &format!("{EXE} --hidden"));
        assert!(plan_for(&fake, Some(&identity(ID, EXE)), EXE)
            .migrations
            .is_empty());
    }

    #[test]
    fn an_unquoted_old_value_with_spaces_in_the_path_migrates() {
        let spaced = r"C:\Program Files\Engram Dashboard\engram-dashboard.exe";
        let fake = Fake::with_files(&[spaced]);
        fake.set_run("engram-dashboard", &format!("{spaced} --hidden"));
        let stored = RefCell::new(Some(identity(ID, spaced)));
        start(&fake, &stored, spaced).unwrap();
        assert_eq!(
            fake.run_of(&value_name(ID)),
            text(&format!("\"{spaced}\" --hidden"))
        );
        assert_eq!(fake.run_of("engram-dashboard"), None);
    }

    // ADR-0455: the record is written before the value — a failure never leaves our value on while the old one was off.
    #[test]
    fn a_failed_migration_never_leaves_an_enabled_value_for_a_disabled_one() {
        fn record_write(op: &Op) -> bool {
            matches!(op, Op::SetApproved { .. })
        }
        fn run_write(op: &Op) -> bool {
            matches!(op, Op::SetRun { .. })
        }
        for fails in [record_write as fn(&Op) -> bool, run_write] {
            let fake = Fake {
                fail_when: Some(fails),
                ..Fake::with_files(&[EXE])
            };
            fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
            fake.set_approved("engram-dashboard", &disabled_record());
            let stored = RefCell::new(Some(identity(ID, EXE)));
            start(&fake, &stored, EXE).unwrap();
            let ours = value_name(ID);
            assert!(!enabled(
                fake.run_of(&ours).as_ref(),
                fake.approved_of(&ours).as_ref()
            ));
            assert_eq!(
                fake.run_of("engram-dashboard"),
                text(&format!("{EXE} --hidden")),
                "kept for the retry"
            );
            assert_eq!(
                fake.approved_of("engram-dashboard"),
                Some(binary(&disabled_record()))
            );
        }
    }

    // ADR-0455: the migration reads the old value again under the mutex — a Task Manager change after the snapshot is kept.
    #[test]
    fn a_migration_takes_the_state_read_under_the_mutex() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        let stored = RefCell::new(Some(identity(ID, EXE)));
        let plan = plan_for(&fake, Some(&identity(ID, EXE)), EXE);
        *fake.before_hold.borrow_mut() = Some(Box::new(|fake: &Fake| {
            fake.set_approved("engram-dashboard", &disabled_record());
        }));
        run_start(plan, &fake, WAIT, |identity| {
            *stored.borrow_mut() = Some(identity.clone());
            Ok(())
        })
        .unwrap();
        let ours = value_name(ID);
        assert_eq!(fake.approved_of(&ours), Some(binary(&disabled_record())));
        assert!(!enabled(
            fake.run_of(&ours).as_ref(),
            fake.approved_of(&ours).as_ref()
        ));

        // Gone meanwhile: nothing is written.
        let fake = Fake::with_files(&[EXE]);
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        let plan = plan_for(&fake, Some(&identity(ID, EXE)), EXE);
        *fake.before_hold.borrow_mut() = Some(Box::new(|fake: &Fake| {
            fake.run.borrow_mut().remove("engram-dashboard");
        }));
        run_start(plan, &fake, WAIT, |_| Ok(())).unwrap();
        assert_eq!(fake.run_of(&value_name(ID)), None);
        assert!(fake.log.borrow().is_empty());
    }

    // ── the start's mutex budget ──

    // ADR-0455: steps 1–2 share one wait; a busy mutex skips the remaining registry steps of this start.
    #[test]
    fn a_busy_mutex_skips_the_remaining_start_steps() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(OLD_EXE));
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        fake.set_run("engram-dashboard-dev", &format!("{EXE} --hidden"));
        fake.busy.set(true);
        let stored = RefCell::new(Some(identity(ID, OLD_EXE)));
        assert_eq!(start(&fake, &stored, EXE), Ok(identity(ID, EXE)));
        assert_eq!(fake.waits.borrow().len(), 1, "one try, then skipped");
        assert_eq!(
            *stored.borrow(),
            Some(identity(ID, OLD_EXE)),
            "the rewrite is retried next start"
        );
        assert!(fake.log.borrow().is_empty());
    }

    #[test]
    fn every_start_hold_waits_within_one_budget() {
        let fake = Fake::with_files(&[EXE]);
        fake.set_run(&value_name(ID), &value_data(OLD_EXE));
        fake.set_run("engram-dashboard", &format!("{EXE} --hidden"));
        fake.set_run("engram-dashboard-dev", &format!("{EXE} --hidden"));
        let stored = RefCell::new(Some(identity(ID, OLD_EXE)));
        start(&fake, &stored, EXE).unwrap();
        let waits = fake.waits.borrow();
        assert_eq!(waits.len(), 3);
        assert!(waits.windows(2).all(|pair| pair[1] <= pair[0]), "{waits:?}");
        assert!(waits[0] <= WAIT);
    }

    // ── enable / disable ──

    #[test]
    fn enable_writes_the_record_only_where_the_key_exists_and_disable_deletes_both_record_first() {
        let fake = Fake::default();
        let name = value_name(ID);
        apply(&fake, WAIT, &enable_ops(&name, &value_data(EXE))).unwrap();
        assert_eq!(fake.run_of(&name), text(&value_data(EXE)));
        assert_eq!(fake.approved_of(&name), Some(binary(&APPROVED_ENABLED)));
        fake.log.borrow_mut().clear();
        apply(&fake, WAIT, &disable_ops(&name)).unwrap();
        assert_eq!(fake.snapshot().run, []);
        assert_eq!(
            fake.snapshot().approved,
            [],
            "the plugin left this one behind"
        );
        assert_eq!(
            *fake.log.borrow(),
            [
                Op::DeleteApproved { name: name.clone() },
                Op::DeleteRun { name: name.clone() },
            ]
        );

        let no_key = Fake {
            no_approved_key: true,
            ..Fake::default()
        };
        apply(&no_key, WAIT, &enable_ops(&name, &value_data(EXE))).unwrap();
        assert_eq!(no_key.snapshot().approved, []);
    }

    #[test]
    fn a_busy_mutex_and_a_failed_write_are_told_apart() {
        let fake = Fake::default();
        fake.busy.set(true);
        let busy = apply(&fake, WAIT, &disable_ops(&value_name(ID))).unwrap_err();
        assert!(matches!(busy, StepError::Busy(_)), "{busy:?}");
        assert!(fake.log.borrow().is_empty());

        let fake = Fake::default();
        fake.fail_writes.set(true);
        let failed = apply(&fake, WAIT, &disable_ops(&value_name(ID))).unwrap_err();
        assert!(matches!(failed, StepError::Failed(_)), "{failed:?}");
        assert!(
            failed.to_string().contains("DeleteApproved"),
            "the log keeps the detail"
        );
    }

    #[test]
    fn enabled_reads_like_the_plugin() {
        let on = ValueData::Text(value_data(EXE));
        assert!(enabled(Some(&on), None));
        assert!(enabled(Some(&ValueData::Expand(value_data(EXE))), None));
        assert!(enabled(Some(&on), Some(&binary(&APPROVED_ENABLED))));
        assert!(!enabled(Some(&on), Some(&binary(&disabled_record()))));
        assert!(!enabled(None, None));
        assert!(!enabled(Some(&binary(&[1, 2])), None));
    }

    // ── step 3: cleanup ──

    fn dead_name() -> String {
        value_name("aaaaaaaaaaaa")
    }

    #[test]
    fn a_dead_entry_of_another_install_is_deleted_record_first() {
        let fake = Fake::with_files(&[EXE]);
        let own = value_name(ID);
        fake.set_run(&own, &value_data(EXE));
        fake.set_run(&dead_name(), &value_data(OTHER_EXE));
        fake.set_approved(&dead_name(), &APPROVED_ENABLED);
        run_cleanup(&fake.snapshot().run, &own, &fake, WAIT);
        assert_eq!(fake.run_of(&dead_name()), None);
        assert_eq!(fake.approved_of(&dead_name()), None);
        assert_eq!(fake.run_of(&own), text(&value_data(EXE)));
        assert_eq!(
            *fake.log.borrow(),
            [
                Op::DeleteApproved { name: dead_name() },
                Op::DeleteRun { name: dead_name() },
            ]
        );
    }

    #[test]
    fn only_dead_parsable_exact_names_on_a_present_local_disk_are_candidates() {
        let fake = Fake::with_files(&[EXE, OTHER_EXE]);
        let own = value_name(ID);
        let gone = r"C:\Gone\engram-dashboard.exe";
        // Kept: alive, absent root, network, unknown root, unparsable, expandable, own entry, name near-misses.
        fake.set_run(&value_name("111111111111"), &value_data(OTHER_EXE));
        fake.set_run(
            &value_name("222222222222"),
            &value_data(r"E:\Gone\engram-dashboard.exe"),
        );
        fake.set_run(
            &value_name("333333333333"),
            &value_data(r"\\server\apps\engram-dashboard.exe"),
        );
        fake.set_run(
            &value_name("444444444444"),
            &value_data(r"Gone\engram-dashboard.exe"),
        );
        fake.set_run(
            &value_name("555555555555"),
            &format!("\"{gone}\" --hidden --x"),
        );
        fake.set_run(&value_name("666666666666"), &format!("\"{gone}\""));
        fake.set_run(&value_name("777777777777"), &format!("\"{gone} --hidden"));
        fake.run
            .borrow_mut()
            .insert(value_name("888888888888"), binary(&[1, 2, 3]));
        fake.run.borrow_mut().insert(
            value_name("cccccccccccc"),
            ValueData::Expand(value_data(gone)),
        );
        fake.set_run(&own, &value_data(gone));
        for near in [
            value_name("AAAAAAAAAAAA"),
            value_name("aaaaaaaaaaa"),
            value_name("aaaaaaaaaaaaa"),
            value_name("gggggggggggg"),
            "engram-dashboard:aaaaaaaaaaaa".to_owned(),
            "engram-dashboard-dev::aaaaaaaaaaaa".to_owned(),
            "engram-dashboard".to_owned(),
        ] {
            fake.set_run(&near, &value_data(gone));
        }
        // Candidates: quoted and unquoted.
        fake.set_run(&value_name("999999999999"), &value_data(gone));
        fake.set_run(&value_name("bbbbbbbbbbbb"), &format!("{gone} --hidden"));

        let names: Vec<String> = cleanup_candidates(&fake.snapshot().run, &own, &fake)
            .into_iter()
            .map(|candidate| candidate.name)
            .collect();
        assert_eq!(
            names,
            [value_name("999999999999"), value_name("bbbbbbbbbbbb")]
        );
    }

    // ADR-0455: the delete re-reads the value and re-checks the exe under the mutex — a value deleted, repaired, changed in
    //   type, or whose exe came back meanwhile is not deleted.
    #[test]
    fn a_candidate_changed_before_the_recheck_is_kept() {
        let own = value_name(ID);
        let gone = r"C:\Gone\engram-dashboard.exe";
        let setup = || {
            let fake = Fake::with_files(&[EXE]);
            fake.set_run(&dead_name(), &value_data(gone));
            fake.set_approved(&dead_name(), &APPROVED_ENABLED);
            let candidates = cleanup_candidates(&fake.snapshot().run, &own, &fake);
            assert_eq!(candidates.len(), 1);
            (fake, candidates.into_iter().next().unwrap())
        };

        let (fake, candidate) = setup();
        *fake.before_hold.borrow_mut() = Some(Box::new(|fake: &Fake| {
            fake.run.borrow_mut().remove(&dead_name());
        }));
        assert_eq!(clean(&candidate, &fake, WAIT), Ok(false), "already deleted");
        assert_eq!(
            fake.approved_of(&dead_name()),
            Some(binary(&APPROVED_ENABLED))
        );

        let (fake, candidate) = setup();
        *fake.before_hold.borrow_mut() = Some(Box::new(|fake: &Fake| {
            fake.set_run(&dead_name(), &value_data(r"C:\Moved\engram-dashboard.exe"));
        }));
        assert_eq!(clean(&candidate, &fake, WAIT), Ok(false), "repaired");

        let (fake, candidate) = setup();
        *fake.before_hold.borrow_mut() = Some(Box::new(move |fake: &Fake| {
            fake.run
                .borrow_mut()
                .insert(dead_name(), ValueData::Expand(value_data(gone)));
        }));
        assert_eq!(
            clean(&candidate, &fake, WAIT),
            Ok(false),
            "same text, another type"
        );

        let (fake, candidate) = setup();
        *fake.before_hold.borrow_mut() = Some(Box::new(move |fake: &Fake| {
            fake.files.borrow_mut().insert(gone.to_owned());
        }));
        assert_eq!(clean(&candidate, &fake, WAIT), Ok(false), "exe back");
        assert_eq!(fake.run_of(&dead_name()), text(&value_data(gone)));

        let (fake, candidate) = setup();
        assert_eq!(clean(&candidate, &fake, WAIT), Ok(true));
        assert_eq!(fake.run_of(&dead_name()), None);
    }

    #[test]
    fn data_parsing_is_exact() {
        let parse = |data: &str| data_exe(&ValueData::Text(data.into()));
        assert_eq!(
            parse(r#""C:\a b\x.exe" --hidden"#),
            Some(PathBuf::from(r"C:\a b\x.exe"))
        );
        assert_eq!(
            parse(r"C:\a b\x.exe --hidden"),
            Some(PathBuf::from(r"C:\a b\x.exe"))
        );
        for bad in [
            r#""C:\x.exe""#,
            r#""C:\x.exe"  --hidden"#,
            r#""C:\x.exe" --hidden "#,
            r#""" --hidden"#,
            r"C:\x.exe",
            r"C:\x.exe--hidden",
            " --hidden",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
        assert_eq!(
            data_exe(&ValueData::Expand(r"C:\x.exe --hidden".into())),
            None
        );
    }
}
