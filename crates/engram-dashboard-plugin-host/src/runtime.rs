//! The wasmtime host: one engine per daemon, one thread per plugin that owns that plugin's `Store`, and the two budgets
//! of every guest call (ADR-0438 decision 3, ADR-0439 decisions 3–4).
//!
//! - **Guest calls run only on the plugin thread** — never on the caller's: `wasmtime-wasi`'s sync bindings `block_on` a
//!   tokio runtime, which panics on a tokio worker. The thread owns the store, so calls of one plugin are serialised by
//!   its queue; callers block on the reply until their own deadline.
//! - **Admission**: at most [`MAX_WAITING`] calls are queued or running per plugin; more get [`CallError::Busy`] at once.
//!   A call holds its slot until the plugin thread has run or skipped it — even after its caller gave up at its deadline —
//!   so expired calls never pile up behind a long one. A request still queued at its deadline is skipped without running.
//! - **Budgets**: fuel ([`FUEL_PER_CALL`]) for guest compute — host import time never consumes it — and a wall-clock cap
//!   (the shorter of [`CALL_CAP`] and the caller's remaining budget) through the epoch deadline, which bounds import loops.
//!   One budget covers a call and, on a cold call, the instantiation before it.
//! - **Store limits**: all linear memories of a store together hold at most [`MEMORY_LIMIT`], and instances, memories
//!   and tables are few and tables bounded, so the whole store stays bounded (wasmtime's `StoreLimits` limits size per
//!   memory and per table, and its counts default to 10,000).
//! - **A trap drops the store**; the next call builds a new one from the cached `InstancePre`. Three counted traps within
//!   a minute disable the plugin until the daemon restarts. A cap trap where file imports took most of the time, or one
//!   cut by the caller's shorter budget, is reported but not counted; busy refusals and late answers never count.
// ADR-0438
// ADR-0439

use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_agent_harness_api::{API_VERSION, API_VERSION_SECTION};
use engram_dashboard_base::sync::{lock, wait_timeout};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, ResourceLimiter, Store, Trap};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::bindings::engram::agent_harness::host as wh;
use crate::bindings::{Harness, HarnessPre};
use crate::imports::{self, CallUse, PluginImports};

/// Fuel for one guest call — about 200 ms of guest compute. Measured 2026-12-03 on the development machine (Windows 11):
/// the `trap-call` test plugin's `spin` mode (release-built guest) burned 400,000,000 fuel in 31 ms, and this value in
/// 162 ms. To measure again, time `resume_failure_kind("spin")` in the plugin-host integration test
/// `three_counted_traps_within_a_minute_disable_the_plugin_until_restart`. Real guest code burns fuel per instruction
/// at a different rate than a tight loop; the 5 s cap stays the outer bound.
pub const FUEL_PER_CALL: u64 = 2_500_000_000;
/// The wall-clock cap of one guest call.
pub const CALL_CAP: Duration = Duration::from_secs(5);
/// Calls that may be queued or running on one plugin at a time.
pub const MAX_WAITING: usize = 4;
/// The linear memory all memories of one store may hold together (spike W3: without a limit a guest took 4.1 GiB of
/// the host).
pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// The store's core instances, memories and tables, and the elements of one table. Measured 2026-12-03 on every test
/// plugin (`wasm32-wasip2` guests built by `scripts/build-plugins.mjs`, as the built-in plugin is): 3 instances, 1
/// memory, 2 tables and at most 78 table elements, a call included. The counts leave room for a guest of another
/// toolchain (memory is bounded by its total, not by the count); the elements allow a much larger guest.
const MAX_INSTANCES: usize = 8;
const MAX_MEMORIES: usize = 8;
const MAX_TABLES: usize = 8;
const MAX_TABLE_ELEMENTS: usize = 10_000;
/// Counted traps within [`TRAP_WINDOW`] that disable a plugin.
pub const TRAPS_TO_DISABLE: usize = 3;
pub const TRAP_WINDOW: Duration = Duration::from_secs(60);
/// The epoch ticks this often; a call's cap is rounded up to whole ticks.
const EPOCH_TICK: Duration = Duration::from_millis(10);
/// Host-side WASI allocations: one `get-random-bytes` request, and live resource handles (streams, pollables, sockets)
/// of one store.
const MAX_RANDOM_BYTES: u64 = 64 * 1024;
const MAX_LIVE_HANDLES: usize = 64;

/// Why a guest call gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// The module is still compiling.
    Loading,
    /// The plugin failed to load.
    LoadFailed(String),
    /// Disabled after repeated traps, until the daemon restarts.
    Disabled(String),
    /// [`MAX_WAITING`] callers already wait on this plugin. Not counted toward disabling.
    Busy,
    /// The caller's deadline passed before the answer came. Not counted toward disabling.
    DeadlineExpired,
    /// The plugin thread is gone (shutdown).
    Stopped,
    /// The guest trapped; `counted` = it counts toward disabling.
    Trap { message: String, counted: bool },
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Loading => write!(f, "the plugin is still loading"),
            Self::LoadFailed(why) => write!(f, "the plugin failed to load: {why}"),
            Self::Disabled(why) => write!(f, "the plugin is disabled: {why}"),
            Self::Busy => write!(f, "the plugin is busy"),
            Self::DeadlineExpired => write!(f, "the plugin did not answer in time"),
            Self::Stopped => write!(f, "the plugin thread has stopped"),
            Self::Trap { message, .. } => write!(f, "the plugin trapped: {message}"),
        }
    }
}

/// One wasmtime engine for every plugin, with its epoch ticker.
#[derive(Clone)]
pub struct HostEngine {
    engine: Engine,
}

impl HostEngine {
    /// `cache_dir` = where compiled modules are cached (`<data>/cache/wasm/`); `None` = no cache.
    pub fn new(cache_dir: Option<&Path>) -> Result<Self, String> {
        let mut config = Config::new();
        config
            .wasm_component_model(true)
            // Spike W1: 85–143 ns per call with it off, 0.7–1.8 µs with it on; the host never runs guests concurrently.
            .concurrency_support(false)
            .consume_fuel(true)
            .epoch_interruption(true);
        if let Some(dir) = cache_dir {
            let mut cache = wasmtime::CacheConfig::new();
            cache.with_directory(dir);
            let cache = wasmtime::Cache::new(cache)
                .map_err(|e| format!("wasm cache at {}: {e}", dir.display()))?;
            config.cache(Some(cache));
        }
        let engine = Engine::new(&config).map_err(|e| format!("wasm engine: {e}"))?;
        let weak = engine.weak();
        std::thread::Builder::new()
            .name("plugin-epoch".to_owned())
            .spawn(move || {
                // Ends once every clone of the engine is gone.
                while let Some(engine) = weak.upgrade() {
                    engine.increment_epoch();
                    drop(engine);
                    std::thread::sleep(EPOCH_TICK);
                }
            })
            .map_err(|e| format!("epoch thread: {e}"))?;
        Ok(Self { engine })
    }

    pub(crate) fn compile(&self, bytes: &[u8]) -> Result<Component, String> {
        Component::new(&self.engine, bytes).map_err(|e| one_line(&e.to_string()))
    }
}

/// Every `engram:api-version` custom section in a component (nested modules included), as text.
pub(crate) fn api_version_sections(bytes: &[u8]) -> Result<Vec<String>, String> {
    use wasmtime::wasmparser::{Parser, Payload};
    let mut found = Vec::new();
    for payload in Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|e| format!("not a wasm component: {e}"))?;
        if let Payload::CustomSection(section) = payload {
            if section.name() == API_VERSION_SECTION {
                let text = std::str::from_utf8(section.data())
                    .map_err(|_| format!("the {API_VERSION_SECTION} section is not UTF-8"))?;
                found.push(text.to_owned());
            }
        }
    }
    Ok(found)
}

/// The version check of a module against its manifest: at least one `engram:api-version` section, every copy equal,
/// equal to the manifest `api`, and a version this host speaks.
pub(crate) fn check_api_version(bytes: &[u8], manifest_api: &str) -> Result<(), String> {
    let sections = api_version_sections(bytes)?;
    let Some(first) = sections.first() else {
        return Err(format!("the module has no {API_VERSION_SECTION} section"));
    };
    if let Some(other) = sections.iter().find(|s| *s != first) {
        return Err(format!(
            "the module's {API_VERSION_SECTION} sections differ: {first:?} and {other:?}"
        ));
    }
    if first != manifest_api {
        return Err(format!(
            "api mismatch: the manifest says {manifest_api:?}, the module {first:?}"
        ));
    }
    check_supported(manifest_api)
}

/// Whether this host speaks the plugin API version `api`.
pub(crate) fn check_supported(api: &str) -> Result<(), String> {
    if api == API_VERSION {
        Ok(())
    } else {
        Err(format!(
            "api {api:?} is not supported; this host speaks {API_VERSION:?}"
        ))
    }
}

/// The data of one plugin store.
pub(crate) struct HostState {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: Limits,
    imports: Arc<PluginImports>,
    used: CallUse,
}

impl HostState {
    fn new(imports: Arc<PluginImports>) -> Self {
        // No preopens, no environment, no args, no network, stdin closed, stdout/stderr discarded — the host imports
        //   are the only way out (ADR-0439 decision 4).
        let wasi = WasiCtx::builder()
            .stdout(std::io::empty())
            .stderr(std::io::empty())
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .max_random_size(MAX_RANDOM_BYTES)
            .build();
        let mut table = ResourceTable::new();
        table.set_max_capacity(MAX_LIVE_HANDLES);
        Self {
            wasi,
            table,
            limits: Limits::default(),
            imports,
            used: CallUse::default(),
        }
    }
}

/// The store's resource limits: [`MEMORY_LIMIT`] over all its linear memories together (wasmtime asks for each memory's
/// initial size and every growth), the counts and table size above, and a refused or failed growth is a trap (as
/// `StoreLimits::trap_on_grow_failure`), so a guest never runs on after an allocation it could not get.
#[derive(Default)]
struct Limits {
    /// Bytes all memories of the store hold.
    memory_total: usize,
    /// The bytes the last allowed memory growth added — taken back when that growth then fails.
    last_growth: usize,
}

impl ResourceLimiter for Limits {
    fn memory_growing(
        &mut self,
        current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        let growth = desired.saturating_sub(current);
        let total = self.memory_total.saturating_add(growth);
        if total > MEMORY_LIMIT {
            wasmtime::bail!(
                "forcing trap when growing memory to {desired} bytes: the store's memories would hold {total} bytes, over the {MEMORY_LIMIT}-byte limit"
            );
        }
        if maximum.is_some_and(|max| desired > max) {
            wasmtime::bail!(
                "forcing trap when growing memory to {desired} bytes: over the memory's maximum"
            );
        }
        self.memory_total = total;
        self.last_growth = growth;
        Ok(true)
    }

    // wasmtime may call this without a `memory_growing` just before it, so `last_growth` can be a growth that did
    // succeed; the undercount cannot outlive the failure because the returned error is a trap and a trap drops the
    // whole store, totals included.
    fn memory_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        self.memory_total -= std::mem::take(&mut self.last_growth);
        Err(error.context("forcing a memory growth failure to be a trap"))
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> wasmtime::Result<bool> {
        if desired > MAX_TABLE_ELEMENTS || maximum.is_some_and(|max| desired > max) {
            wasmtime::bail!("forcing trap when growing table to {desired} elements");
        }
        Ok(true)
    }

    fn table_grow_failed(&mut self, error: wasmtime::Error) -> wasmtime::Result<()> {
        Err(error.context("forcing a table growth failure to be a trap"))
    }

    fn instances(&self) -> usize {
        MAX_INSTANCES
    }

    fn tables(&self) -> usize {
        MAX_TABLES
    }

    fn memories(&self) -> usize {
        MAX_MEMORIES
    }
}

/// A store as every plugin call gets it: the limits of [`HostState`] and a trap at the epoch deadline. The caller arms
/// the budget ([`arm`]).
fn new_store(engine: &Engine, imports: Arc<PluginImports>) -> Store<HostState> {
    let mut store = Store::new(engine, HostState::new(imports));
    store.limiter(|state| &mut state.limits);
    store.epoch_deadline_trap();
    store
}

/// Gives a store the budget of one call: fresh fuel, the epoch deadline `cap` from now and an empty use record.
fn arm(store: &mut Store<HostState>, cap: Duration) -> wasmtime::Result<()> {
    store.set_fuel(FUEL_PER_CALL)?;
    store.set_epoch_deadline(ticks(cap));
    store.data_mut().used = CallUse::default();
    Ok(())
}

impl WasiView for HostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl wh::Host for HostState {
    fn log(&mut self, level: wh::LogLevel, msg: String) {
        self.imports.log(&mut self.used, level.into(), msg);
    }

    fn env_var(&mut self, name: String) -> Option<String> {
        imports::env_var(&name)
    }

    fn env_vars(&mut self, prefix: String) -> Vec<(String, String)> {
        imports::env_vars(&prefix)
    }

    fn home_dir(&mut self) -> Option<String> {
        imports::home_dir()
    }

    fn host_os(&mut self) -> wh::OsKind {
        imports::os_kind().into()
    }

    fn read_file(&mut self, path: String) -> Result<String, String> {
        self.imports.read_file(&mut self.used, path)
    }

    fn list_dir(&mut self, path: String) -> Result<Vec<wh::DirEntry>, String> {
        self.imports
            .list_dir(&mut self.used, path)
            .map(|entries| entries.into_iter().map(Into::into).collect())
    }
}

impl crate::bindings::engram::agent_harness::types::Host for HostState {}

/// The WASI interfaces whose functions wait, by the version `wasmtime-wasi` 51 defines (a guest importing an older 0.2.x
/// version links to these by semver). Epoch and fuel cannot interrupt a host wait, so each is a trap.
const WAITING_IMPORTS: &[(&str, &[&str])] = &[
    ("wasi:io/poll@0.2.12", &["poll", "[method]pollable.block"]),
    (
        "wasi:clocks/monotonic-clock@0.2.12",
        &["subscribe-duration", "subscribe-instant"],
    ),
    (
        "wasi:io/streams@0.2.12",
        &[
            "[method]input-stream.blocking-read",
            "[method]input-stream.blocking-skip",
            "[method]output-stream.blocking-splice",
        ],
    ),
];

fn linker(engine: &Engine, component: &Component) -> wasmtime::Result<Linker<HostState>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    Harness::add_to_linker::<HostState, HasSelf<HostState>>(&mut linker, |state| state)?;
    linker.allow_shadowing(true);
    for (interface, functions) in WAITING_IMPORTS {
        let mut instance = linker.instance(interface)?;
        for function in *functions {
            let what = format!("{interface} {function}");
            instance.func_new(function, move |_, _, _, _| {
                Err(wasmtime::format_err!(
                    "{what} waits, which a plugin may not do"
                ))
            })?;
        }
    }
    linker.allow_shadowing(false);
    // Anything else the module imports and nothing defines traps when called instead of failing the instantiation.
    linker.define_unknown_imports_as_traps(component)?;
    Ok(linker)
}

/// The state changes of one registry's plugins: every change bumps one revision, wakes the waiters and then tells the
/// listener the new revision (outside the lock). Shared by every plugin of the registry.
// ADR-0441
#[derive(Default)]
pub(crate) struct StateSignal {
    revision: Mutex<u64>,
    changed: Condvar,
    listener: OnceLock<Box<dyn Fn(u64) + Send + Sync>>,
}

impl StateSignal {
    fn bump(&self) {
        let revision = {
            let mut revision = lock(&self.revision);
            *revision += 1;
            *revision
        };
        self.changed.notify_all();
        if let Some(listener) = self.listener.get() {
            listener(revision);
        }
    }

    pub(crate) fn revision(&self) -> u64 {
        *lock(&self.revision)
    }

    /// Sets the listener — the first call wins; `false` = one was already set.
    pub(crate) fn listen(&self, listener: Box<dyn Fn(u64) + Send + Sync>) -> bool {
        self.listener.set(listener).is_ok()
    }

    /// Waits while `still` answers `true`, at most until `until`. `still` reads state under its own lock; a setter changes the
    /// state before it takes this signal's lock, so a change between the check and the wait still wakes it.
    pub(crate) fn wait_while(&self, until: Instant, still: impl Fn() -> bool) {
        let mut guard = lock(&self.revision);
        while still() {
            let now = Instant::now();
            if now >= until {
                return;
            }
            guard = wait_timeout(&self.changed, guard, until - now).0;
        }
    }
}

/// The shared part of one plugin's runtime: its state as the registry lists it and its thread's queue.
pub(crate) struct PluginShared {
    pub(crate) id: String,
    pub(crate) state: Mutex<PluginState>,
    /// The registry's state-change signal ([`StateSignal`]).
    signal: Arc<StateSignal>,
    /// The (harness id, export name) pairs the guest answers — set once `overrides()` answered at load.
    pub(crate) overrides: OnceLock<BTreeSet<(String, String)>>,
    queue: Mutex<Queue>,
    /// Calls queued or running ([`MAX_WAITING`]); a job gives its slot back when it leaves the queue.
    waiting: Arc<AtomicUsize>,
}

/// The plugin thread's queue. `stopped` = [`PluginShared::stop`] ran, so no thread may start any more.
#[derive(Default)]
struct Queue {
    sender: Option<Sender<Job>>,
    stopped: bool,
}

/// A plugin's load state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    Loading,
    Ready,
    Error(String),
    Disabled(String),
}

type Job = Box<dyn FnOnce(&mut Runtime) + Send>;

impl PluginShared {
    #[cfg(test)]
    pub(crate) fn new(id: &str, state: PluginState) -> Arc<Self> {
        Self::with_signal(id, state, Arc::default())
    }

    /// A plugin of a registry whose state changes go to `signal`.
    pub(crate) fn with_signal(id: &str, state: PluginState, signal: Arc<StateSignal>) -> Arc<Self> {
        Arc::new(Self {
            id: id.to_owned(),
            state: Mutex::new(state),
            signal,
            overrides: OnceLock::new(),
            queue: Mutex::new(Queue::default()),
            waiting: Arc::new(AtomicUsize::new(0)),
        })
    }

    pub(crate) fn state(&self) -> PluginState {
        lock(&self.state).clone()
    }

    /// Sets the state, then signals the change (the state lock is released first — [`StateSignal::wait_while`]).
    pub(crate) fn set_state(&self, state: PluginState) {
        *lock(&self.state) = state;
        self.signal.bump();
    }

    /// Ends the plugin thread once the calls already queued are answered, and keeps one from starting later.
    pub(crate) fn stop(&self) {
        let mut queue = lock(&self.queue);
        queue.stopped = true;
        queue.sender = None;
    }

    /// Runs `f` on the plugin thread against a live instance and waits for the answer until `deadline` — only for a
    /// `Ready` plugin; a loading one answers [`CallError::Loading`] (fail-closed, ADR-0438 decision 5).
    pub(crate) fn call<R: Send + 'static>(
        &self,
        deadline: Instant,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R> + Send + 'static,
    ) -> Result<R, CallError> {
        match self.state() {
            PluginState::Loading => Err(CallError::Loading),
            PluginState::Ready => self.dispatch(deadline, f),
            PluginState::Error(why) => Err(CallError::LoadFailed(why)),
            PluginState::Disabled(why) => Err(CallError::Disabled(why)),
        }
    }

    /// The load's own `overrides()` call, made while the plugin is still `Loading`.
    pub(crate) fn call_while_loading<R: Send + 'static>(
        &self,
        deadline: Instant,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R> + Send + 'static,
    ) -> Result<R, CallError> {
        self.dispatch(deadline, f)
    }

    fn dispatch<R: Send + 'static>(
        &self,
        deadline: Instant,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R> + Send + 'static,
    ) -> Result<R, CallError> {
        let queue = lock(&self.queue).sender.clone().ok_or(CallError::Stopped)?;
        if self.waiting.fetch_add(1, Ordering::SeqCst) >= MAX_WAITING {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            return Err(CallError::Busy);
        }
        // The slot goes with the job: given back when the job has run or been skipped, or dropped unrun with the queue —
        //   not when this caller stops waiting.
        let slot = Slot(self.waiting.clone());
        let (reply, answer) = mpsc::channel();
        let job: Job = Box::new(move |runtime: &mut Runtime| {
            let outcome = runtime.call(deadline, f);
            drop(slot);
            let _ = reply.send(outcome);
        });
        queue.send(job).map_err(|_| CallError::Stopped)?;
        drop(queue);
        let left = deadline.saturating_duration_since(Instant::now());
        match answer.recv_timeout(left) {
            Ok(outcome) => outcome,
            // The call still runs to its end on the plugin thread; its answer is dropped.
            Err(RecvTimeoutError::Timeout) => Err(CallError::DeadlineExpired),
            Err(RecvTimeoutError::Disconnected) => Err(CallError::Stopped),
        }
    }
}

struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What the plugin thread owns.
pub(crate) struct Runtime {
    shared: Arc<PluginShared>,
    engine: Engine,
    pre: HarnessPre<HostState>,
    imports: Arc<PluginImports>,
    live: Option<(Store<HostState>, Harness)>,
    traps: VecDeque<Instant>,
}

impl Runtime {
    fn call<R>(
        &mut self,
        deadline: Instant,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R>,
    ) -> Result<R, CallError> {
        if let PluginState::Disabled(why) = self.shared.state() {
            return Err(CallError::Disabled(why));
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(CallError::DeadlineExpired);
        }
        let left = deadline - now;
        let cut_by_caller = left < CALL_CAP;
        let cap = left.min(CALL_CAP);
        let started = Instant::now();
        let (outcome, used) = self.run(cap, f);
        let elapsed = started.elapsed();
        if used.dropped_logs > 0 {
            tracing::warn!(plugin = %self.shared.id, dropped = used.dropped_logs, "plugin log messages dropped");
        }
        match outcome {
            Ok(value) => Ok(value),
            Err(error) => {
                // ADR-0439 decision 3: a trapped instance is dropped with its store; the next call builds a new one.
                self.live = None;
                let interrupted = error.downcast_ref::<Trap>() == Some(&Trap::Interrupt);
                let counted = trap_counts(interrupted, cut_by_caller, used.file_time, elapsed);
                let message = one_line(&format!("{error:#}"));
                tracing::warn!(plugin = %self.shared.id, counted, elapsed_ms = elapsed.as_millis() as u64, "plugin trapped: {message}");
                if counted {
                    self.count_trap();
                }
                if interrupted && cut_by_caller {
                    return Err(CallError::DeadlineExpired);
                }
                Err(CallError::Trap { message, counted })
            }
        }
    }

    /// Runs `f` against the live instance, making one first when there is none. The budget is armed once, so a cold
    /// call's instantiation and the call share it; the answer carries what both used (file-import time included).
    fn run<R>(
        &mut self,
        cap: Duration,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R>,
    ) -> (wasmtime::Result<R>, CallUse) {
        let (store, harness) = match &mut self.live {
            Some(live) => {
                if let Err(e) = arm(&mut live.0, cap) {
                    return (Err(e), CallUse::default());
                }
                live
            }
            None => {
                let mut store = new_store(&self.engine, self.imports.clone());
                if let Err(e) = arm(&mut store, cap) {
                    return (Err(e), CallUse::default());
                }
                match self.pre.instantiate(&mut store) {
                    Ok(harness) => self.live.insert((store, harness)),
                    Err(e) => return (Err(e), std::mem::take(&mut store.data_mut().used)),
                }
            }
        };
        let outcome = f(harness, store);
        (outcome, std::mem::take(&mut store.data_mut().used))
    }

    fn count_trap(&mut self) {
        let now = Instant::now();
        self.traps.push_back(now);
        while self
            .traps
            .front()
            .is_some_and(|t| now.duration_since(*t) > TRAP_WINDOW)
        {
            self.traps.pop_front();
        }
        if self.traps.len() >= TRAPS_TO_DISABLE {
            let why = format!(
                "{TRAPS_TO_DISABLE} traps within {} s",
                TRAP_WINDOW.as_secs()
            );
            tracing::warn!(plugin = %self.shared.id, "plugin disabled until restart: {why}");
            self.shared.set_state(PluginState::Disabled(why));
            self.shared.stop();
        }
    }
}

/// Whether a trap counts toward disabling the plugin: every trap does, except an interrupt (the wall-clock cap) that the
/// caller's own shorter budget cut, or one where file imports took more than half of the call's `elapsed` time — a slow
/// disk must not switch a plugin off. A fuel trap (`interrupted` = false) always counts.
fn trap_counts(
    interrupted: bool,
    cut_by_caller: bool,
    file_time: Duration,
    elapsed: Duration,
) -> bool {
    !(interrupted && (cut_by_caller || file_time * 2 > elapsed))
}

fn ticks(cap: Duration) -> u64 {
    (cap.as_nanos().div_ceil(EPOCH_TICK.as_nanos())) as u64
}

/// Compiles a module, links it and starts its plugin thread — unless the plugin was stopped meanwhile. The state stays
/// `Loading`; the caller marks it.
pub(crate) fn start(
    engine: &HostEngine,
    shared: &Arc<PluginShared>,
    bytes: &[u8],
    imports: Arc<PluginImports>,
) -> Result<(), String> {
    let component = engine.compile(bytes)?;
    let linker = linker(&engine.engine, &component).map_err(|e| one_line(&format!("{e:#}")))?;
    let pre = linker
        .instantiate_pre(&component)
        .map_err(|e| one_line(&format!("{e:#}")))?;
    let pre = HarnessPre::new(pre).map_err(|e| one_line(&format!("{e:#}")))?;
    let mut runtime = Runtime {
        shared: shared.clone(),
        engine: engine.engine.clone(),
        pre,
        imports,
        live: None,
        traps: VecDeque::new(),
    };
    let (sender, jobs) = mpsc::channel::<Job>();
    // Checked under the queue lock `stop` takes, so a load that finishes after a shutdown starts no thread.
    let mut queue = lock(&shared.queue);
    if queue.stopped {
        return Err("the plugin host shut down before the plugin started".to_owned());
    }
    std::thread::Builder::new()
        .name(format!("plugin-{}", shared.id))
        .spawn(move || {
            for job in jobs {
                job(&mut runtime);
            }
        })
        .map_err(|e| format!("plugin thread: {e}"))?;
    queue.sender = Some(sender);
    Ok(())
}

pub(crate) fn one_line(text: &str) -> String {
    imports::escape_controls(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test plugin's folder and component (built by `node scripts/build-plugins.mjs`).
    fn test_plugin(name: &str) -> (std::path::PathBuf, Vec<u8>) {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("plugins")
            .join(name);
        let bytes = std::fs::read(folder.join("plugin.wasm")).unwrap_or_else(|e| {
            panic!(
                "{}: {e} — run: node scripts/build-plugins.mjs",
                folder.display()
            )
        });
        (folder, bytes)
    }

    /// Instantiates a component written in wasmtime's text format in a store limited and armed as a plugin call's.
    fn instantiate_text(engine: &HostEngine, text: &str) -> wasmtime::Result<()> {
        let component = Component::new(&engine.engine, text)?;
        let imports = PluginImports::new("t-limits", &std::env::temp_dir(), None);
        let mut store = new_store(&engine.engine, imports);
        arm(&mut store, CALL_CAP)?;
        Linker::<HostState>::new(&engine.engine).instantiate(&mut store, &component)?;
        Ok(())
    }

    /// A refused store hurt no one else: a real plugin started on the same engine answers.
    fn assert_a_plugin_still_answers(engine: &HostEngine) {
        let (folder, bytes) = test_plugin("trap-call");
        let shared = PluginShared::new("trap-call", PluginState::Loading);
        start(
            engine,
            &shared,
            &bytes,
            PluginImports::new("trap-call", &folder, None),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let answer = shared.call_while_loading(deadline, |harness, store| {
            harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "hello")
        });
        assert_eq!(answer, Ok(Some("hello".to_owned())));
        shared.stop();
    }

    /// Instantiates a component, then calls its export `f: func() -> u32`.
    fn call_text(engine: &HostEngine, text: &str) -> wasmtime::Result<u32> {
        let component = Component::new(&engine.engine, text)?;
        let imports = PluginImports::new("t-limits", &std::env::temp_dir(), None);
        let mut store = new_store(&engine.engine, imports);
        arm(&mut store, CALL_CAP)?;
        let instance =
            Linker::<HostState>::new(&engine.engine).instantiate(&mut store, &component)?;
        let f = instance.get_typed_func::<(), (u32,)>(&mut store, "f")?;
        Ok(f.call(&mut store, ())?.0)
    }

    /// Two memories, each growing by `pages` 64 KiB pages when its instance starts.
    fn two_memories_growing_by(pages: u32) -> String {
        format!(
            r#"(component
                (core module $m
                    (memory 1)
                    (func $grow (drop (memory.grow (i32.const {pages}))))
                    (start $grow)
                    (func (export "f") (result i32) (i32.const 7)))
                (core instance $a (instantiate $m))
                (core instance $b (instantiate $m))
                (func (export "f") (result u32) (canon lift (core func $b "f"))))"#
        )
    }

    #[test]
    fn memories_growing_past_the_store_total_fail_with_the_limit_message_and_other_plugins_keep_answering(
    ) {
        let engine = HostEngine::new(None).unwrap();
        // 1 + 600 pages each: one memory fits in 64 MiB, the second one's growth goes past the total.
        let error = format!(
            "{:#}",
            call_text(&engine, &two_memories_growing_by(600)).unwrap_err()
        );
        assert!(error.contains("the store's memories would hold"), "{error}");
        assert_a_plugin_still_answers(&engine);
    }

    #[test]
    fn two_small_memories_load_and_answer() {
        let engine = HostEngine::new(None).unwrap();
        assert_eq!(call_text(&engine, &two_memories_growing_by(10)).unwrap(), 7);
    }

    #[test]
    fn more_memories_than_the_store_count_fail_the_instantiation() {
        let engine = HostEngine::new(None).unwrap();
        let memories = "(memory 0) ".repeat(MAX_MEMORIES + 1);
        let text =
            format!("(component (core module $m {memories}) (core instance (instantiate $m)))");
        let error = format!("{:#}", instantiate_text(&engine, &text).unwrap_err());
        assert!(error.contains("memory count too high"), "{error}");
    }

    #[test]
    fn a_table_grow_past_the_element_limit_traps_with_the_limit_error_and_other_plugins_keep_answering(
    ) {
        let engine = HostEngine::new(None).unwrap();
        let grow_by = |n: usize| {
            format!(
                r#"(component
                    (core module $m
                        (table 1 funcref)
                        (func $grow (drop (table.grow (ref.null func) (i32.const {n}))))
                        (start $grow))
                    (core instance (instantiate $m)))"#
            )
        };
        let error = format!(
            "{:#}",
            instantiate_text(&engine, &grow_by(1_000_000)).unwrap_err()
        );
        assert!(error.contains("forcing trap when growing table"), "{error}");
        instantiate_text(&engine, &grow_by(MAX_TABLE_ELEMENTS - 1)).unwrap();
        assert_a_plugin_still_answers(&engine);
    }

    #[test]
    fn a_cap_trap_counts_unless_file_imports_took_over_half_or_the_caller_cut_it_and_a_fuel_trap_always_counts(
    ) {
        let s = Duration::from_secs;
        let ms = Duration::from_millis;
        // The wall-clock cap, the caller's budget not shorter: decided by the file-import share.
        assert!(
            !trap_counts(true, false, s(3), s(5)),
            "over half in file imports"
        );
        assert!(
            trap_counts(true, false, s(2), s(5)),
            "under half in file imports"
        );
        assert!(
            trap_counts(true, false, ms(2500), s(5)),
            "exactly half is not over half"
        );
        assert!(
            trap_counts(true, false, Duration::ZERO, s(5)),
            "no file imports"
        );
        // Cut by the caller's shorter budget: never counted.
        assert!(!trap_counts(true, true, Duration::ZERO, ms(200)));
        // Fuel (or any trap that is no interrupt): always counted.
        assert!(trap_counts(false, false, Duration::ZERO, ms(160)));
        assert!(trap_counts(false, false, s(5), s(5)));
        assert!(trap_counts(false, true, s(5), s(5)));
    }

    #[test]
    fn a_load_finishing_after_stop_starts_no_plugin_thread() {
        let engine = HostEngine::new(None).unwrap();
        let (folder, bytes) = test_plugin("ok");
        let shared = PluginShared::new("ok", PluginState::Loading);
        shared.stop();
        let refused = start(
            &engine,
            &shared,
            &bytes,
            PluginImports::new("ok", &folder, None),
        )
        .unwrap_err();
        assert!(refused.contains("shut down"), "{refused}");
        assert!(lock(&shared.queue).sender.is_none());
    }
}
