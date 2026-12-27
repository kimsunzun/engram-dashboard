use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::launch::{backend_word, BlockReason, Reason};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, AgentProfile};
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use crate::folder::{JobKey, LaunchIo, Need};
use crate::mount_stat::{reached_mounts, read_states};
use crate::mounts::{MountPath, Mounts};
use crate::path::{AssetRef, LibPath, PathError, WellKnown};
use crate::resolve::{CatalogLookup, Lookup, MountStates, Resolution, TagRule, Target};
use crate::{edit, launch, resolve, LibraryService, State, NOT_FOUND, PATH_THROUGH_LINK};

/// What one read computation resolves, before the root state is known.
pub(super) struct Want {
    pub(super) backend: Option<String>,
    pub(super) mode: Option<AgentOutputFormat>,
    pub(super) default_preset: bool,
    pub(super) presets: Vec<AssetRef>,
    pub(super) unparsed: Vec<(String, PathError)>,
}

impl LibraryService {
    /// What each agent gets (tree ⛔; `agent.presets` resolves the one profile it read the same way): one first-scan
    /// entrance, the stats of the mounts the attached library presets reach ([`reached_mounts`]), one read lock for all
    /// of them, then the folder
    /// stats — all on one read-computation budget, each distinct folder stat'ed once; then, with no lock, a link probe
    /// for each ① `not-found` library row. `None` = no such agent, or its backend has no settings check (it takes no
    /// preset — B13).
    pub fn resolve_agents(&self, ids: &[AgentId]) -> Vec<(AgentId, Option<Resolution>)> {
        let found: Vec<(AgentId, Option<Want>)> =
            ids.iter().map(|&id| (id, self.agent_want(id))).collect();
        let wants: Vec<&Want> = found.iter().filter_map(|(_, want)| want.as_ref()).collect();
        let mut resolved = self.resolve_wants(&wants).into_iter();
        found
            .into_iter()
            .map(|(id, want)| (id, want.and_then(|_| resolved.next())))
            .collect()
    }

    /// One resolution per want, in order. Locks: the first-scan entrance, a brief read lock for the mounts the attached
    /// library presets reach, their stats with no lock, one read lock that judges the mounts and resolves every want,
    /// the folder stats with no lock, then the link probes of `mark_links` with no lock. The items of a mount that
    /// cannot be used are not looked up, so they are neither stat'ed nor probed.
    pub(super) fn resolve_wants(&self, wants: &[&Want]) -> Vec<Resolution> {
        self.resolve_over(wants, true, None, |_, _, _| ()).0
    }

    /// [`LibraryService::resolve_wants`] with `draft` standing in for the catalog item at its path (`preset.check`)
    /// and `extra` run over the state, the same lookup and the same mount states inside the read lock that takes what the
    /// resolutions read — they resolve after it is released (ADR-0441).
    /// `library` = the computation reads library items; `false` skips the first-scan entrance and the mount stats and
    /// takes every mount as usable (only `draft` is looked up).
    pub(crate) fn resolve_over<R>(
        &self,
        wants: &[&Want],
        library: bool,
        draft: Option<&edit::Draft>,
        extra: impl FnOnce(&State, &dyn Lookup, &MountStates) -> R,
    ) -> (Vec<Resolution>, R) {
        let joined = if library {
            self.first_scan_join()
        } else {
            Ok(())
        };
        let backends = &*self.values.backends;
        // ADR-0441: one call context for this read.
        let ctx = CallCtx::capped();
        // The Default slot's preset is reached like an attached one: its mount and those it reaches are stat'ed too.
        let default = AssetRef::Library(WellKnown::DefaultPreset.path());
        let attached: Vec<(TagRule, &AssetRef)> = wants
            .iter()
            .flat_map(|want| {
                let rule = TagRule::of(backends, want.backend.as_deref(), want.mode);
                want.default_preset
                    .then_some(&default)
                    .into_iter()
                    .chain(&want.presets)
                    .map(move |preset| (rule.clone(), preset))
            })
            .collect();
        let reached = match library {
            true => self
                .gate
                .with_read(|state| reached_mounts(&state.catalog, &state.mounts, &attached)),
            false => Vec::new(),
        };
        let io = self.io.begin_read();
        let stats = self.stat_reached(&io, &reached);
        // ADR-0441: the read lock below only takes what the resolutions read (`Snapshot`); every registry question and
        //   harness call — a loading wait, the guest's answers — runs after it is released.
        let (mounts, targets, snapshot, extra) = self.gate.with_read(|state| {
            // The states are judged over the mounts this lock resolves with: a mount renamed or removed after the
            //   stats is not judged under a name the lookup no longer knows.
            let states = match library {
                true => read_states(&state.mounts, |name| state.seen(name), &stats, &joined),
                false => MountStates::new(&state.mounts, false),
            };
            let catalog = CatalogLookup {
                catalog: &state.catalog,
                mounts: &state.mounts,
            };
            let overlaid = draft.map(|draft| draft.over(&catalog));
            let lookup: &dyn Lookup = match &overlaid {
                Some(overlaid) => overlaid,
                None => &catalog,
            };
            let targets: Vec<Target> = wants
                .iter()
                .map(|want| Target {
                    backend: want.backend.clone(),
                    mode: want.mode,
                    default_preset: want.default_preset,
                    presets: want.presets.clone(),
                    unparsed: want.unparsed.clone(),
                    mounts: states.clone(),
                })
                .collect();
            let snapshot = resolve::Snapshot::take(&targets, lookup);
            let extra = extra(state, lookup, &states);
            (state.mounts.clone(), targets, snapshot, extra)
        });
        let mut resolved: Vec<Resolution> = targets
            .iter()
            .map(|target| {
                let asked = resolve::ask(target.backend.as_deref(), target.mode, backends, &ctx);
                let resolution = resolve::resolve_asked(target, &asked, &snapshot, backends, &ctx);
                self.keep_rechecked(&resolution);
                resolution
            })
            .collect();
        let folders: Vec<(PathBuf, Need)> = resolved
            .iter()
            .flat_map(Resolution::folder_paths)
            .map(|path| (path, Need::Required))
            .collect();
        let statuses = self.io.stat_all(&io, &folders);
        for resolution in &mut resolved {
            resolution.attach_folder_status(&statuses);
            self.mark_links(&mounts, resolution, None);
        }
        (resolved, extra)
    }

    /// Finishes a resolution built under a library lock, outside every lock: its folders stat'ed on a fresh read budget,
    /// then the link probes of its `not-found` rows in `mounts`.
    pub(crate) fn settle_resolution(&self, resolution: &mut Resolution, mounts: &Mounts) {
        let asks: Vec<(PathBuf, Need)> = resolution
            .folder_paths()
            .into_iter()
            .map(|path| (path, Need::Required))
            .collect();
        let statuses = self.io.stat_all(&self.io.begin_read(), &asks);
        resolution.attach_folder_status(&statuses);
        self.mark_links(mounts, resolution, None);
    }

    /// Turns each ① `not-found` row of a library reference that lies at or below a link inside the library into ②
    /// [`PATH_THROUGH_LINK`] (R11), or into ② [`launch::LIBRARY_READ_FAILED`] when the probe fails — the rule of
    /// [`link_verdict`]. Asks the store's `first_link` per row in its mount's folder (a row of a mount not in `mounts`,
    /// of a mount's top, or of a mount the resolution found absent is left as it is) — call it outside every lock. With
    /// `bound` (a read computation's dry launch check) each probe is bounded by that budget.
    // ADR-0387
    // ADR-0400 decision 19: an absent mount's folder is not touched.
    pub(crate) fn mark_links(
        &self,
        mounts: &Mounts,
        resolution: &mut Resolution,
        bound: Option<&LaunchIo>,
    ) {
        let absent: Vec<PathKey> = resolution
            .absent_mounts
            .iter()
            .map(|(name, _)| path_key(Path::new(name)))
            .collect();
        let mut rows = Vec::new();
        let mut asks = Vec::new();
        for (at, problem) in resolution.problems.iter().enumerate() {
            let BlockReason::Missing { item, reason, .. } = problem else {
                continue;
            };
            let Ok(AssetRef::Library(path)) = AssetRef::parse(item) else {
                continue;
            };
            if reason.code != NOT_FOUND {
                continue;
            }
            let first = path.as_str().split('/').next().unwrap_or_default();
            if absent.contains(&path_key(Path::new(first))) {
                continue;
            }
            let Some((mount, Some(rest))) = mounts.locate(&path) else {
                continue;
            };
            rows.push(at);
            asks.push((mount.folder.clone(), rest));
        }
        for (at, probe) in rows.into_iter().zip(self.first_links(asks, bound)) {
            let BlockReason::Missing { item, via, reason } = &resolution.problems[at] else {
                continue;
            };
            if let Some(verdict) = link_verdict(probe, item, reason.line) {
                resolution.problems[at] = BlockReason::Broken {
                    item: item.clone(),
                    via: via.clone(),
                    reason: verdict,
                };
            }
        }
    }

    /// The store's link probe of `path` in its mount's folder (`LibraryStore::first_link`); `None` = nothing to probe —
    /// its mount is not in `mounts`, or it names a mount's top. A store call — run it outside every lock.
    pub(crate) fn first_link(
        &self,
        mounts: &Mounts,
        path: &LibPath,
    ) -> Option<io::Result<Option<MountPath>>> {
        let (mount, Some(rest)) = mounts.locate(path)? else {
            return None;
        };
        Some(self.store.first_link(&mount.folder, &rest))
    }

    /// What agent `id` attaches, read from the registry (outside every library lock).
    fn agent_want(&self, id: AgentId) -> Option<Want> {
        self.want_of(&self.values.registry.get(id)?)
    }

    /// The tag rule `profile`'s resolution follows references by ([`TagRule::of`] over what
    /// [`LibraryService::want_of`] reads).
    pub(crate) fn tag_rule(&self, profile: &AgentProfile) -> TagRule<'_> {
        TagRule::of(
            &*self.values.backends,
            Some(&backend_word(&profile.command)),
            Some(output_format(&profile.command)),
        )
    }

    /// What `profile` attaches; `None` = no harness the registry accepts has its word (it takes no preset — B13). A known
    /// harness whose settings view cannot answer is the launch check's to refuse (ADR-0441), not a reason to drop the
    /// presets here — so this asks only the no-wait known-id check.
    pub(super) fn want_of(&self, profile: &AgentProfile) -> Option<Want> {
        let backend = backend_word(&profile.command);
        if !self.values.backends.knows(&backend) {
            return None;
        }
        let mut presets = Vec::new();
        let mut unparsed = Vec::new();
        for attached in &profile.presets {
            match AssetRef::parse(&attached.path) {
                Ok(preset) => presets.push(preset),
                Err(why) => unparsed.push((attached.path.clone(), why)),
            }
        }
        Some(Want {
            backend: Some(backend),
            mode: Some(output_format(&profile.command)),
            default_preset: profile.default_preset,
            presets,
            unparsed,
        })
    }

    /// The store's link probe of each of `asks` (a mount folder and a path in it) — direct, or with `bound` each on a
    /// bounded job against its required allowance that joins a probe of the same path still in flight
    /// (`BoundedIo::run_shared`), one that gives no answer in time answering an `Err`.
    // ADR-0360 decision 4
    pub(super) fn first_links(
        &self,
        asks: Vec<(PathBuf, MountPath)>,
        bound: Option<&LaunchIo>,
    ) -> Vec<io::Result<Option<MountPath>>> {
        let Some(io) = bound else {
            return asks
                .iter()
                .map(|(folder, rest)| self.store.first_link(folder, rest))
                .collect();
        };
        // An `io::Error` is kept as (kind, text) so one answer can be handed to every joiner.
        type Probe = Result<Option<MountPath>, (io::ErrorKind, String)>;
        let jobs = asks
            .into_iter()
            .map(|(folder, rest)| {
                let key = JobKey::Link {
                    folder: path_key(&folder),
                    path: rest.as_str().to_owned(),
                };
                let store = Arc::clone(&self.store);
                let job = Box::new(move || {
                    store
                        .first_link(&folder, &rest)
                        .map_err(|e| (e.kind(), e.to_string()))
                }) as Box<dyn FnOnce() -> Probe + Send>;
                (key, job)
            })
            .collect();
        self.io
            .run_shared(io, jobs)
            .into_iter()
            .map(|answer| match answer {
                Ok(probe) => probe.map_err(|(kind, text)| io::Error::new(kind, text)),
                Err(status) => Err(io::Error::other(status.why())),
            })
            .collect()
    }
}

/// The mode of an agent launch. A program launch is `Terminal` (a terminal by nature).
pub(super) fn output_format(command: &AgentLaunch) -> AgentOutputFormat {
    command.mode().unwrap_or_default()
}

/// The pass-through arguments of a harness launch; none for a program launch.
pub(super) fn extra_args(command: &AgentLaunch) -> Vec<String> {
    match command {
        AgentLaunch::Harness { extra_args, .. } => extra_args.clone(),
        AgentLaunch::Program { .. } => Vec::new(),
    }
}

/// What a link probe of a `not-found` library reference makes of it (ADR-0387): `Ok(Some)` — the path lies at or below
/// a link inside the library, which the scan never enters — is [`PATH_THROUGH_LINK`]; a path under a file
/// (`NotADirectory`) is absent, so `None` (the row stays `not-found`), as is `Ok(None)`; any other failure is
/// [`launch::LIBRARY_READ_FAILED`] — the path could not be checked, so it is not known to be absent. The one rule of
/// `LibraryService::mark_links` (the launch's and the answer's problems) and `mark_row_link` (a preset line's state),
/// so the two agree. `path` is the reference as written, `line` its preset line.
// ADR-0387
pub(crate) fn link_verdict(
    probe: io::Result<Option<MountPath>>,
    path: &str,
    line: Option<u32>,
) -> Option<Reason> {
    match probe {
        Ok(None) => None,
        Err(e) if e.kind() == io::ErrorKind::NotADirectory => None,
        Ok(Some(_)) => Some(Reason {
            code: PATH_THROUGH_LINK.to_owned(),
            args: json!({ "path": path }),
            line,
        }),
        Err(e) => Some(Reason {
            code: launch::LIBRARY_READ_FAILED.to_owned(),
            args: json!({ "path": path, "why": e.to_string() }),
            line,
        }),
    }
}
