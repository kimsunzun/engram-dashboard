//! In-memory ports for the sign-in tests — a disk and a registry.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::time::Duration;

use engram_dashboard_platform::fs::RootKind;
use engram_dashboard_platform::startup::{StartupValue, ValueData};

use super::reconcile::{Op, Ports, Snapshot, StepError};

/// Paths under `C:\` and `D:\` are on present local disks, `E:\` on an absent one, UNC paths on the network, anything else
///   unknown. `files` = the paths that exist; `same` = pairs of paths that are one file by identity (a path is always the same
///   file as itself — no path-key fallback here; that is the production port's).
#[derive(Default)]
pub(super) struct Fake {
    pub(super) files: RefCell<BTreeSet<String>>,
    pub(super) unreadable: BTreeSet<String>,
    pub(super) same: Vec<(String, String)>,
    pub(super) run: RefCell<BTreeMap<String, ValueData>>,
    pub(super) approved: RefCell<BTreeMap<String, ValueData>>,
    /// No `StartupApproved\Run` key — `SetApproved` writes nothing.
    pub(super) no_approved_key: bool,
    pub(super) fail_writes: Cell<bool>,
    /// A write this answers true for fails.
    pub(super) fail_when: Option<fn(&Op) -> bool>,
    /// The mutex is held elsewhere — every hold answers `Busy`.
    pub(super) busy: Cell<bool>,
    /// The writes made, in order.
    pub(super) log: RefCell<Vec<Op>>,
    /// The wait each hold was given.
    pub(super) waits: RefCell<Vec<Duration>>,
    /// Paths whose existence or identity was asked.
    pub(super) probed: RefCell<Vec<String>>,
    pub(super) holding: Cell<bool>,
    /// Runs inside the next mutex hold, before its body — another install, or Task Manager, acting first.
    pub(super) before_hold: RefCell<Option<Box<dyn FnOnce(&Fake)>>>,
}

impl Fake {
    pub(super) fn with_files(files: &[&str]) -> Self {
        Self {
            files: RefCell::new(files.iter().map(|f| f.to_string()).collect()),
            ..Self::default()
        }
    }

    pub(super) fn set_run(&self, name: &str, data: &str) {
        self.run
            .borrow_mut()
            .insert(name.into(), ValueData::Text(data.into()));
    }

    pub(super) fn set_approved(&self, name: &str, bytes: &[u8]) {
        self.approved
            .borrow_mut()
            .insert(name.into(), binary(bytes));
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let list = |map: &BTreeMap<String, ValueData>| {
            map.iter()
                .map(|(name, data)| StartupValue {
                    name: name.clone(),
                    data: data.clone(),
                })
                .collect()
        };
        Snapshot {
            run: list(&self.run.borrow()),
            approved: list(&self.approved.borrow()),
        }
    }

    pub(super) fn run_of(&self, name: &str) -> Option<ValueData> {
        self.run.borrow().get(name).cloned()
    }

    pub(super) fn approved_of(&self, name: &str) -> Option<ValueData> {
        self.approved.borrow().get(name).cloned()
    }

    fn probe(&self, path: &Path) -> String {
        let text = path.to_string_lossy().into_owned();
        assert_eq!(
            self.root(path),
            RootKind::LocalPresent,
            "probed off a present local disk: {text}"
        );
        self.probed.borrow_mut().push(text.clone());
        text
    }
}

pub(super) fn binary(bytes: &[u8]) -> ValueData {
    ValueData::Raw {
        kind: 3,
        bytes: bytes.to_vec(),
    }
}

/// A Task Manager "turned off" record.
pub(super) fn disabled_record() -> Vec<u8> {
    vec![3, 0, 0, 0, 0x10, 0x20, 0x30, 0x40, 0x50, 0x60, 0x70, 0x01]
}

impl Ports for Fake {
    fn root(&self, path: &Path) -> RootKind {
        let text = path.to_string_lossy();
        if text.starts_with(r"C:\") || text.starts_with(r"D:\") {
            RootKind::LocalPresent
        } else if text.starts_with(r"E:\") {
            RootKind::LocalAbsent
        } else if text.starts_with(r"\\") {
            RootKind::Network
        } else {
            RootKind::Unknown
        }
    }

    fn exists(&self, path: &Path) -> io::Result<bool> {
        let text = self.probe(path);
        if self.unreadable.contains(&text) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(self.files.borrow().contains(&text))
    }

    fn same_file(&self, a: &Path, b: &Path) -> bool {
        let (a, b) = (self.probe(a), self.probe(b));
        a == b
            || self
                .same
                .iter()
                .any(|(x, y)| (x == &a && y == &b) || (x == &b && y == &a))
    }

    fn read_run(&self, name: &str) -> io::Result<Option<ValueData>> {
        Ok(self.run_of(name))
    }

    fn read_approved(&self, name: &str) -> io::Result<Option<ValueData>> {
        Ok(self.approved_of(name))
    }

    fn write(&self, op: &Op) -> io::Result<()> {
        assert!(self.holding.get(), "a write outside the mutex: {op:?}");
        if self.fail_writes.get() || self.fail_when.is_some_and(|fails| fails(op)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.log.borrow_mut().push(op.clone());
        match op {
            Op::SetRun { name, data } => self.set_run(name, data),
            Op::SetApproved { name, bytes } => {
                if !self.no_approved_key {
                    self.set_approved(name, bytes);
                }
            }
            Op::DeleteRun { name } => {
                self.run.borrow_mut().remove(name);
            }
            Op::DeleteApproved { name } => {
                self.approved.borrow_mut().remove(name);
            }
        }
        Ok(())
    }

    fn locked(
        &self,
        wait: Duration,
        f: &mut dyn FnMut() -> Result<(), StepError>,
    ) -> Result<(), StepError> {
        self.waits.borrow_mut().push(wait);
        if self.busy.get() {
            return Err(StepError::Busy("held elsewhere".into()));
        }
        let first = self.before_hold.borrow_mut().take();
        if let Some(first) = first {
            first(self);
        }
        self.holding.set(true);
        let result = f();
        self.holding.set(false);
        result
    }
}
