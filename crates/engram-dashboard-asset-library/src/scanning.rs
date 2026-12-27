//! What walks the disk for the catalog and hands the result to it. The tickets, the locks and the merge rules are in `gate.rs`.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{path_key, PathKey};

use crate::backends::Backends;
use crate::catalog::{key, list_marker_folders, Catalog, Item, ItemContent, ScanItem, ScanResult};
use crate::folder::{JobKey, LaunchIo, TIMEOUT};
use crate::gate::{Gate, Tags};
use crate::mount_stat::unavailable_mounts;
use crate::mounts::{Mount, MountPath, Mounts};
use crate::path::{AssetRef, LibPath};
use crate::resolve::Resolution;
use crate::store::LibraryStore;
use crate::{catalog, LibraryService, Numbers, BOOT_SCAN_JOB, LIBRARY_READ_CAP, MERGE_JOB};

/// The answer of [`LibraryService::refresh`] — over the folder asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RefreshReport {
    /// Items inserted, replaced or removed (a skill counts its folder and its `SKILL.md`).
    pub changed: usize,
    /// The problems of the files re-read: a broken file's reason, a preset's line problems and the references it lists
    /// that the catalog does not hold ([`crate::NOT_FOUND`]), a settings asset's refusals.
    pub problems: Vec<(LibPath, Reason)>,
    /// Re-read `.yaml` / `.yml` files that declare no `kind` — not listed.
    pub no_kind: Vec<LibPath>,
    /// Links below a mount's folder that were not entered.
    // ADR-0365
    pub skipped_links: Vec<LibPath>,
    /// Where the walk or a read failed (a mount's top for its folder), with the error; those items are kept as they
    /// were. When nothing could be scanned (a mount's folder unreadable, a folder in no registered mount, or a
    /// refresh's own scan of a folder with a dot or temp name), the one entry is `(None, why)`.
    pub errors: Vec<(Option<LibPath>, String)>,
}

/// What one path on disk is, read the way the scan admits paths.
pub(super) enum Observed {
    /// The items read at or below it (none when it is gone).
    Items(Vec<Item>),
    /// It is at or below a link inside the library — not read.
    ThroughLink,
    /// Its name is not admitted (a dot name, a temp name) — not read.
    Refused,
}

impl LibraryService {
    /// Re-scans `folder` (`None` = the whole library) on its own ticket, or joins a covering scan queued and not yet
    /// walking (ADR-0324 decision 7). Before the first scan is raised a folder refresh passes through a full scan
    /// (decision 6): it joins a queued one or runs its own and takes its share; if a full scan is already walking, it
    /// waits for it and then scans its folder like any refresh — or, when what it waited for failed, goes through a full
    /// scan once more.
    pub fn refresh(&self, folder: Option<&LibPath>) -> RefreshReport {
        match self.gate.refresh(
            folder,
            &|mounts| self.scan_stats(mounts),
            &|mount, under, tags| self.build_scan(mount, under, tags),
        ) {
            Ok(report) => report.share(folder),
            Err(why) => failed(why),
        }
    }

    /// Stores the real answers `resolution` got for settings verdicts kept while their harness loaded
    /// ([`crate::resolve::Rechecked`]) — so the catalog rows, the problems report, the preset editor and later resolutions read
    /// the real verdict instead of asking again: for a library item, only its verdict is replaced, by a late merge handed
    /// to a job (never written under a walk's lock) that checks under the write lock that the item is still the one this
    /// answer judged ([`Catalog::replace_loading_verdict`]) — the built-in mount's items too, which are catalog items
    /// (ADR-0515). The answers stay in `resolution` (a view in the same response reads them — `preset.get`'s entry states).
    /// Call it after the walk, outside every library lock.
    // ADR-0441
    pub(crate) fn keep_rechecked(&self, resolution: &Resolution) {
        if resolution.rechecked.is_empty() {
            return;
        }
        let (noted, writes) = self.gate.with_read(|state| {
            let writes: Vec<catalog::VerdictWrite> = resolution
                .rechecked
                .iter()
                .filter_map(|kept| {
                    let AssetRef::Library(path) = &kept.at;
                    let item = state.catalog.get(&key(path))?;
                    let ItemContent::Settings { doc, verdict } = &item.content else {
                        return None;
                    };
                    (catalog::answered_while_loading(&item.content) && *doc == kept.doc).then(
                        || {
                            catalog::VerdictWrite {
                                key: key(path),
                                // The read this item came from — the merge checks it is still there, so a newer read wins.
                                read_seq: item.read_seq,
                                doc: doc.clone(),
                                loading: verdict.clone(),
                                verdict: kept.verdict.clone(),
                            }
                        },
                    )
                })
                .collect();
            (self.gate.numbers(), writes)
        });
        if writes.is_empty() {
            return;
        }
        let slot = Arc::new(Mutex::new(Some(writes)));
        let write_back = move |gate: &Gate, slot: &Mutex<Option<Vec<catalog::VerdictWrite>>>| {
            if let Some(writes) = lock(slot).take() {
                gate.late_merge(noted, |catalog, _| {
                    writes
                        .into_iter()
                        .filter_map(|write| catalog.replace_loading_verdict(write))
                        .collect()
                });
            }
        };
        let job = {
            let (slot, gate) = (Arc::clone(&slot), Arc::clone(&self.gate));
            Box::new(move || write_back(&gate, &slot))
        };
        if let Err(e) = self.io.spawner().spawn(MERGE_JOB, job) {
            tracing::warn!(
                "library-merge spawn failed; settings write-back on the calling thread: {e}"
            );
            write_back(&self.gate, &slot);
        }
    }

    /// Re-reads each settings file whose verdict was given while its harness was still loading
    /// ([`catalog::answered_while_loading`]) — a one-file refresh per such file, so a mount holding none is not walked; none
    /// such = no refresh at all. Returns how many files it re-read. The daemon calls it once its plugin modules have
    /// loaded; a re-read that changes a verdict tells the changed port like any write (ADR-0426).
    // ADR-0441
    pub fn recheck_settings_answered_while_loading(&self) -> usize {
        let paths: Vec<LibPath> = self.gate.with_read(|state| {
            state
                .catalog
                .items()
                .filter(|item| catalog::answered_while_loading(&item.content))
                .map(|item| item.path.clone())
                .collect()
        });
        for path in &paths {
            let report = self.refresh(Some(path));
            if !report.errors.is_empty() {
                tracing::warn!(
                    path = %escape_controls(path.as_str()),
                    "settings recheck after plugin load failed: {}",
                    escape_controls(&format!("{:?}", report.errors))
                );
            }
        }
        paths.len()
    }

    /// The first-scan entrance every method that reads the catalog passes first, before any ticket or lock (ADR-0324
    /// decision 6). `Err` = no full scan could be applied, with the reason (only a scan that ended unanswered); the
    /// catalog then holds only what late merges put in. A mount the scan could not walk is that mount's state
    /// ([`crate::State::seen`]), not this answer (ADR-0400 decision 17). The launch check does not pass it.
    pub fn first_scan_join(&self) -> Result<(), String> {
        self.gate
            .first_scan_join(&|mounts| self.scan_stats(mounts), &|mount, under, tags| {
                self.build_scan(mount, under, tags)
            })
    }

    /// The conditional late merge (ADR-0324 decision 5) — `f(catalog, may_insert)` under the write lock unless a
    /// generation moved since `noted`; `may_insert` is false when a scan was applied in between. `f` applies per item
    /// (`Catalog::apply_items`) and returns the touched keys. Positive observations only — a late merge never removes.
    pub fn late_merge(
        &self,
        noted: Numbers,
        f: impl FnOnce(&mut Catalog, bool) -> Vec<PathKey>,
    ) -> Vec<PathKey> {
        self.gate.late_merge(noted, f)
    }

    /// Hands a late merge of `items` (read after `noted`) to a short-lived job that takes the write lock normally, so
    /// the caller never waits on it and a contended lock delays it without dropping it (TRD S25 step-7 B26). The work
    /// sits in a take-once slot outside the job: if the job cannot be started (it is dropped unrun), the merge runs
    /// here instead, exactly once — so call it holding no library guard (the in-place merge takes the write lock).
    pub fn hand_off_merge(&self, noted: Numbers, items: Vec<Item>) {
        let slot = Arc::new(Mutex::new(Some(items)));
        let job = {
            let (slot, gate) = (Arc::clone(&slot), Arc::clone(&self.gate));
            Box::new(move || merge_from(&gate, noted, &slot))
        };
        if let Err(e) = self.io.spawner().spawn(MERGE_JOB, job) {
            tracing::warn!("library-merge spawn failed; merging on the calling thread: {e}");
            merge_from(&self.gate, noted, &slot);
        }
    }

    /// Starts the boot scan of the published mounts as a background job on the service's spawner and returns at once.
    /// The job first runs the load-time overlap judgement ([`LibraryService::judge_at_load`]) unless a reader, a
    /// launch, `status` or a mount command already ran it, then passes the first-scan entrance
    /// ([`LibraryService::first_scan_join`]), so it joins a first scan a reader already started instead of walking
    /// again, and readers arriving during its walk wait for it there. With no published mount no job is started; a job
    /// that cannot be started is logged, and the first stat of a mount runs the judgement and the first reader the
    /// scan. A failed scan is logged; the next reader walks again. The daemon calls it on every start, after the
    /// first-start step, and never waits for it.
    // ADR-0382
    // ADR-0400 decision 10
    pub fn start_boot_scan(self: &Arc<Self>) {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        if mounts.is_empty() {
            tracing::debug!("library boot scan: no mount; not started");
            return;
        }
        let names: Vec<&str> = mounts.iter().map(|mount| mount.name.as_str()).collect();
        let names = escape_controls(&names.join(", "));
        let service = Arc::clone(self);
        let job = Box::new(move || {
            tracing::info!(mounts = %names, "library boot scan started");
            let started = std::time::Instant::now();
            service.judge_at_load(&service.io.begin_read());
            match service.first_scan_join() {
                Ok(()) => {
                    tracing::info!(
                        mounts = %names,
                        elapsed_ms = started.elapsed().as_millis() as u64,
                        "library boot scan done"
                    );
                    // ADR-0400 decision 17: a mount the scan could not walk is that mount's state; its next reader
                    //   walks it again.
                    for left in service.gate.with_read(unavailable_mounts) {
                        tracing::warn!(
                            mount = %escape_controls(&left.mount),
                            "library mount not walked at boot: {}",
                            escape_controls(left.state.why())
                        );
                    }
                }
                Err(why) => tracing::warn!(
                    mounts = %names,
                    "library boot scan failed; the next reader scans again: {}",
                    escape_controls(&why)
                ),
            }
        });
        if let Err(e) = self.io.spawner().spawn(BOOT_SCAN_JOB, job) {
            tracing::warn!("library-boot-scan spawn failed; the first reader scans: {e}");
        }
    }

    /// Walks and reads `under` (`None` = its whole folder) in `mount` outside every lock.
    pub(super) fn build_scan(
        &self,
        mount: &Mount,
        under: Option<&MountPath>,
        tags: &Tags,
    ) -> io::Result<ScanResult> {
        let read = |path: &Path| self.store.read(path, LIBRARY_READ_CAP);
        self.build_scan_reading(mount, under, tags, &read, None)
    }

    /// [`LibraryService::build_scan`] with the file reads going through `read` (the launch overlay keeps the bytes) and
    /// the settings verdicts within `budget` (a launch's; `None` = the call cap per item).
    pub(super) fn build_scan_reading(
        &self,
        mount: &Mount,
        under: Option<&MountPath>,
        tags: &Tags,
        read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
        budget: Option<&CallCtx>,
    ) -> io::Result<ScanResult> {
        scan_reading(
            &*self.store,
            &self.gate,
            &*self.values.backends,
            mount,
            under,
            tags,
            read,
            budget,
        )
    }

    /// [`LibraryService::build_scan_reading`] of `under` in `mount` with no tags, on a bounded job against `io`'s
    /// required allowance — the walk and every read, each read's bytes kept by file — that joins a scan of the same range
    /// still in flight (`BoundedIo::run_shared`). `Err(why)` = it failed, or gave no answer in time (the job runs on).
    /// `budget` = the settings verdicts' launch budget (ADR-0441; `None` = the call cap per item).
    // ADR-0360 decision 4: a read computation's store calls are bounded by its budget too.
    pub(crate) fn scan_reading_bounded(
        &self,
        io: &LaunchIo,
        mount: &Mount,
        under: Option<&MountPath>,
        budget: Option<&CallCtx>,
    ) -> Result<(ScanResult, HashMap<PathKey, Vec<u8>>), String> {
        let budget = budget.copied();
        let (store, gate, backends) = (
            Arc::clone(&self.store),
            Arc::clone(&self.gate),
            Arc::clone(&self.values.backends),
        );
        let key = JobKey::Scan {
            mount: mount.name.as_str().to_owned(),
            folder: path_key(&mount.folder),
            under: under
                .map(|under| under.as_str().to_owned())
                .unwrap_or_default(),
        };
        let (mount, under) = (mount.clone(), under.cloned());
        let job = Box::new(move || {
            let bytes = std::cell::RefCell::new(HashMap::new());
            let read = |file: &Path| {
                let read = store.read(file, LIBRARY_READ_CAP)?;
                bytes.borrow_mut().insert(path_key(file), read.clone());
                Ok(read)
            };
            scan_reading(
                &*store,
                &gate,
                &*backends,
                &mount,
                under.as_ref(),
                &Tags::new(),
                &read,
                budget.as_ref(),
            )
            .map(|result| (result, bytes.into_inner()))
            .map_err(|e| e.to_string())
        }) as Box<dyn FnOnce() -> _ + Send>;
        match self.io.run_shared(io, vec![(key, job)]).pop() {
            Some(Ok(answer)) => answer,
            Some(Err(status)) => Err(status.why()),
            None => Err(TIMEOUT.to_owned()),
        }
    }

    /// One path read through the same partial scan a refresh of it would run — so it admits exactly what the scan
    /// admits (names, links, kinds), and every read draws its number first. A path in no mount of `mounts` is not read.
    pub(super) fn observe(&self, mounts: &Mounts, path: &LibPath) -> Observed {
        let Some((mount, under)) = mounts.locate(path) else {
            return Observed::Refused;
        };
        match self.build_scan(mount, under.as_ref(), &Tags::new()) {
            Err(e) => {
                tracing::debug!(
                    path = path.as_str(),
                    "build_scan failed; not read (Observed::Refused): {}",
                    escape_controls(&e.to_string())
                );
                Observed::Refused
            }
            Ok(result)
                if result
                    .skipped_links
                    .iter()
                    .any(|link| key(link) == key(path)) =>
            {
                Observed::ThroughLink
            }
            Ok(result) => Observed::Items(
                result
                    .entries
                    .into_iter()
                    .filter_map(|entry| match entry {
                        ScanItem::Fresh(item) => Some(item),
                        ScanItem::Unchanged(..) => None,
                    })
                    .collect(),
            ),
        }
    }
}

fn merge_from(gate: &Gate, noted: Numbers, slot: &Mutex<Option<Vec<Item>>>) {
    let work = lock(slot).take();
    if let Some(items) = work {
        gate.late_merge(noted, |catalog, may_insert| {
            catalog.apply_items(items, may_insert)
        });
    }
}

fn failed(why: String) -> RefreshReport {
    RefreshReport {
        errors: vec![(None, why)],
        ..RefreshReport::default()
    }
}

/// Walks `under` (`None` = its whole folder) in `mount` through `store` and builds its scan result with the file reads
/// going through `read` — the body of [`LibraryService::build_scan_reading`], free of the service so a bounded job can
/// run it.
fn scan_reading(
    store: &dyn LibraryStore,
    gate: &Gate,
    backends: &dyn Backends,
    mount: &Mount,
    under: Option<&MountPath>,
    tags: &Tags,
    read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
    budget: Option<&CallCtx>,
) -> io::Result<ScanResult> {
    // The racy rule's reference — taken before the walk (`ScanResult::build`).
    let now = SystemTime::now();
    let mut listing = store.scan(&mount.folder, under, &|| gate.next_seq())?;
    // ADR-0420: a one-file range of a `hooks.json` lists its folder too.
    list_marker_folders(&mut listing, &|path| store.list(path));
    Ok(ScanResult::build(
        listing,
        &mount.name,
        under,
        tags,
        read,
        backends,
        budget,
        now,
    ))
}
