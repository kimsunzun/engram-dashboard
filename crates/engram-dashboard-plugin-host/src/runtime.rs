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
//!   One budget covers a call and, on a cold call, the instantiation before it. The engine's epoch ticks only while at
//!   least one call is in flight ([`EpochTicker`]); between calls nothing reads it.
//! - **Shutdown** ([`PluginShared::stop`]): the stop itself answers every call still queued — [`CallError::Stopped`], or
//!   `Disabled` when a trap disabled the plugin — so no queued caller waits on the running call; that call runs to its
//!   end within its budget, and the plugin thread then ends by itself. Nobody joins a plugin thread or the
//!   ticker thread: a caller never waits longer than its own deadline, and process exit ends what is left.
//! - **Store limits**: all linear memories of a store together hold at most [`MEMORY_LIMIT`], and instances, memories
//!   and tables are few and tables bounded, so the whole store stays bounded (wasmtime's `StoreLimits` limits size per
//!   memory and per table, and its counts default to 10,000).
//! - **A trap drops the store**; the next call builds a new one from the cached `InstancePre`. Three counted traps within
//!   a minute disable the plugin until the daemon restarts. A cap trap where file imports took most of the time, or one
//!   cut by the caller's shorter budget, is reported but not counted; busy refusals and late answers never count.
// ADR-0438
// ADR-0439

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use engram_dashboard_agent_harness_api::{API_VERSION, API_VERSION_SECTION};
use engram_dashboard_base::sync::{lock, wait_timeout};
use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Config, Engine, EngineWeak, ResourceLimiter, Store, Trap};
use wasmtime_wasi::{WasiCtx, WasiCtxView, WasiView};

use crate::bindings::engram::agent_harness::host as wh;
use crate::bindings::{Harness, HarnessPre};
use crate::imports::{self, CallUse, PluginImports};

/// Fuel for one guest call — about 200 ms of guest compute. Measured 2026-12-03 on the development machine (Windows 11):
/// the `trap-call` test plugin's `spin` mode (release-built guest) burned 400,000,000 fuel in 31 ms, and this value in
/// 162 ms. To measure again, time `resume_failure_kind("spin")` in the plugin-host integration test
/// `three_counted_traps_within_a_minute_disable_the_plugin_until_restart`. Real guest code burns fuel per instruction
/// at a different rate than a tight loop; the 5 s cap stays the outer bound. The built-in module's heaviest calls,
/// measured 2026-12-06 (`tests/builtin.rs`, debug host, release guest): claude `settings-folder-load-set` on 8,002
/// entries 446,000,000 fuel in 0.6 s (codex 246,000,000), claude `usage-parse` on a 3.5 MB probe output 241,000,000 (codex
/// 7,700,000), claude `materialize` on a 200-skill kit 96,000,000 — under a fifth of this value.
pub const FUEL_PER_CALL: u64 = 2_500_000_000;
/// The wall-clock cap of one guest call — the agent crate's harness call cap, one value for both sides.
// ADR-0439
pub const CALL_CAP: Duration = engram_dashboard_agent::backend::CALL_CAP;
/// Calls that may be queued or running on one plugin at a time.
pub const MAX_WAITING: usize = 4;
/// The linear memory all memories of one store may hold together (spike W3: without a limit a guest took 4.1 GiB of
/// the host). The built-in module's store peaked at 10.8 MB, measured 2026-12-06 (`tests/builtin.rs`): folder listings
/// filled to the 8 MiB cap of one call (`settings_view` `FOLDER_LISTING_CAP_BYTES`), lowered whole into guest memory.
pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
/// The store's core instances, memories and tables, and the elements of one table. Measured 2026-12-03 on every test
/// plugin (`wasm32-wasip2` guests built by `scripts/build-plugins.mjs`, as the built-in plugin is): 3 instances, 1
/// memory, 2 tables and at most 78 table elements, a call included; 2026-12-06 on the built-in module and its heaviest
/// calls (`tests/builtin.rs`): 3 instances, 1 memory, 2 tables and 479 table elements. The counts leave room for a guest
/// of another toolchain (memory is bounded by its total, not by the count); the elements allow a much larger guest.
pub const MAX_INSTANCES: usize = 8;
pub const MAX_MEMORIES: usize = 8;
pub const MAX_TABLES: usize = 8;
pub const MAX_TABLE_ELEMENTS: usize = 10_000;
/// Counted traps within [`TRAP_WINDOW`] that disable a plugin.
pub const TRAPS_TO_DISABLE: usize = 3;
pub const TRAP_WINDOW: Duration = Duration::from_secs(60);
/// The epoch ticks this often while a call is in flight; a call's cap is rounded up to whole ticks.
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

/// One wasmtime engine for every plugin, with its epoch ticker. Every plugin thread holds a clone, so the ticker lives as
/// long as any plugin thread does.
#[derive(Clone)]
pub struct HostEngine {
    engine: Engine,
    ticker: Arc<EpochTicker>,
}

/// Whether rayon's global pool started — decided once per process by the first [`HostEngine::new`].
// ADR-0461
static COMPILE_POOL: OnceLock<bool> = OnceLock::new();

impl HostEngine {
    /// `cache_dir` = where compiled modules are cached (`<data>/cache/wasm/`); `None` = no cache.
    pub fn new(cache_dir: Option<&Path>) -> Result<Self, String> {
        Self::new_with_pool(cache_dir, &COMPILE_POOL, || {
            rayon::ThreadPoolBuilder::new()
                .thread_name(|i| format!("wasm-compile-{i}"))
                .build_global()
        })
    }

    /// `start_pool` starts rayon's global pool, where wasmtime's `parallel-compilation` compiles; it runs only while `pool`
    /// is empty, and `pool` keeps whether it started. Left to wasmtime's first compile, rayon panics when the OS cannot
    /// start its threads — on the plugin-load thread, outside any panic containment, so the daemon's panic hook ends the
    /// process; started here the failure is a value and compile runs serially (rayon then refuses every later use of the
    /// global pool, so serial is the only way on). Every engine is built through [`HostEngine::new`], so this is the pool's
    /// first start; if something else started it first, `build_global` fails here too and engines compile serially —
    /// slower, never a panic. The outcome is kept because every later `build_global` fails with "already initialized",
    /// which must not turn parallel compile off.
    // ADR-0461
    fn new_with_pool(
        cache_dir: Option<&Path>,
        pool: &OnceLock<bool>,
        start_pool: impl FnOnce() -> Result<(), rayon::ThreadPoolBuildError>,
    ) -> Result<Self, String> {
        let parallel = *pool.get_or_init(|| {
            start_pool()
                .inspect_err(|e| {
                    tracing::warn!("rayon build_global failed; wasm parallel_compilation off: {e}")
                })
                .is_ok()
        });
        let mut config = Config::new();
        config
            .wasm_component_model(true)
            // Spike W1: 85–143 ns per call with it off, 0.7–1.8 µs with it on; the host never runs guests concurrently.
            .concurrency_support(false)
            .consume_fuel(true)
            .epoch_interruption(true)
            // ADR-0461
            .parallel_compilation(parallel);
        if let Some(dir) = cache_dir {
            let mut cache = wasmtime::CacheConfig::new();
            cache.with_directory(dir);
            let cache = wasmtime::Cache::new(cache)
                .map_err(|e| format!("wasm cache at {}: {e}", dir.display()))?;
            config.cache(Some(cache));
        }
        let engine = Engine::new(&config).map_err(|e| format!("wasm engine: {e}"))?;
        let ticker = EpochTicker::start(engine.weak())?;
        Ok(Self {
            engine,
            ticker: Arc::new(ticker),
        })
    }

    pub(crate) fn compile(&self, bytes: &[u8]) -> Result<Component, String> {
        Component::new(&self.engine, bytes).map_err(|e| one_line(&e.to_string()))
    }
}

/// Advances the engine's epoch every [`EPOCH_TICK`] while at least one guest call is in flight ([`EpochTicker::in_flight`])
/// and sleeps on a condvar otherwise, so an idle host wakes no thread. Dropping it (with the last [`HostEngine`] clone)
/// ends its thread; nobody joins that thread.
// ADR-0439
struct EpochTicker {
    shared: Arc<TickerShared>,
}

#[derive(Default)]
struct TickerShared {
    state: Mutex<TickerState>,
    /// Wakes the ticker when the first call starts or the owner goes; in tests it also tells every phase change and tick.
    changed: Condvar,
}

#[derive(Default)]
struct TickerState {
    /// Calls in flight over every plugin of the engine ([`InFlight`] guards).
    in_flight: usize,
    /// The owner is gone: the thread ends.
    closed: bool,
    /// What the thread does now and how often it ticked.
    #[cfg(test)]
    seen: (TickerPhase, u64),
}

/// The ticker thread's phase, as the tests observe it.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum TickerPhase {
    #[default]
    Starting,
    /// Waiting on the condvar with no call in flight: the epoch does not move.
    Parked,
    Ticking,
    Ended,
}

impl EpochTicker {
    fn start(engine: EngineWeak) -> Result<Self, String> {
        let shared = Arc::new(TickerShared::default());
        let thread_shared = shared.clone();
        std::thread::Builder::new()
            .name("plugin-epoch".to_owned())
            .spawn(move || tick_while_in_flight(&engine, &thread_shared))
            .map_err(|e| format!("epoch thread: {e}"))?;
        Ok(Self { shared })
    }

    /// Marks one guest call in flight until the guard drops; the first one wakes the thread.
    fn in_flight(&self) -> InFlight {
        let mut state = lock(&self.shared.state);
        state.in_flight += 1;
        if state.in_flight == 1 {
            self.shared.changed.notify_all();
        }
        InFlight(self.shared.clone())
    }
}

impl Drop for EpochTicker {
    fn drop(&mut self) {
        lock(&self.shared.state).closed = true;
        self.shared.changed.notify_all();
    }
}

/// One guest call in flight ([`EpochTicker::in_flight`]).
struct InFlight(Arc<TickerShared>);

impl Drop for InFlight {
    fn drop(&mut self) {
        // The thread sees the count at its next tick and parks; no wake needed.
        lock(&self.0.state).in_flight -= 1;
    }
}

/// The ticker thread: parked while no call is in flight, else one tick per [`EPOCH_TICK`] — the sleep comes before the
/// tick, so a call that starts on an idle engine gets its whole cap ([`ticks`]). Ends when the owner closes it or the engine
/// is gone.
fn tick_while_in_flight(engine: &EngineWeak, shared: &TickerShared) {
    let mut state = lock(&shared.state);
    while !state.closed {
        if state.in_flight == 0 {
            #[cfg(test)]
            shared.observe(&mut state, |seen| seen.0 = TickerPhase::Parked);
            state = shared
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        #[cfg(test)]
        shared.observe(&mut state, |seen| seen.0 = TickerPhase::Ticking);
        drop(state);
        std::thread::sleep(EPOCH_TICK);
        let alive = engine
            .upgrade()
            .map(|engine| engine.increment_epoch())
            .is_some();
        state = lock(&shared.state);
        if !alive {
            break;
        }
        #[cfg(test)]
        shared.observe(&mut state, |seen| seen.1 += 1);
    }
    #[cfg(test)]
    shared.observe(&mut state, |seen| seen.0 = TickerPhase::Ended);
}

#[cfg(test)]
impl TickerShared {
    /// Records a phase change or tick under the state lock and wakes the tests waiting on it.
    fn observe(&self, state: &mut TickerState, change: impl FnOnce(&mut (TickerPhase, u64))) {
        change(&mut state.seen);
        self.changed.notify_all();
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
    /// Test seam: the most elements one table of the store was allowed to hold ([`StoreUse::table_elements`]).
    #[cfg(feature = "test-support")]
    table_peak: usize,
}

/// Test seam: a store's size as its limiter saw it after a guest call — what the plugin-host tests measure the real
///   built-in module against (`tests/builtin.rs`).
#[cfg(feature = "test-support")]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreUse {
    /// The bytes all linear memories of the store hold — the total [`MEMORY_LIMIT`] bounds. Linear memory never shrinks,
    ///   so this is the store's high-water mark over every call it served.
    pub memory_bytes: usize,
    /// The most elements one table of the store was allowed to hold, at its creation or a growth — what
    ///   [`MAX_TABLE_ELEMENTS`] bounds.
    pub table_elements: usize,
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
        #[cfg(feature = "test-support")]
        {
            self.table_peak = self.table_peak.max(desired);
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
/// the budget ([`arm`]) and runs guest code only inside [`Runtime::run`] — the epoch moves only while an [`InFlight`]
/// guard is held.
fn new_store(engine: &Engine, imports: Arc<PluginImports>) -> Store<HostState> {
    let mut store = Store::new(engine, HostState::new(imports));
    store.limiter(|state| &mut state.limits);
    store.epoch_deadline_trap();
    store
}

/// Gives a store the budget of one call: fresh fuel, the epoch deadline `cap` of ticked time from now and an empty use
/// record. The epoch only advances while an [`InFlight`] guard is held ([`EpochTicker`]), so the cap bounds guest code
/// only inside [`Runtime::run`], which holds one; a guest run without a guard is bounded by fuel alone.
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
        self.imports.env_var(&mut self.used, &name)
    }

    fn env_vars(&mut self, prefix: String) -> Vec<(String, String)> {
        self.imports.env_vars(&mut self.used, &prefix)
    }

    fn home_dir(&mut self) -> Option<String> {
        self.imports.home_dir(&mut self.used)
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
    /// Test seam: the fuel the last guest call that returned used ([`PluginShared::last_fuel_used`]).
    #[cfg(feature = "test-support")]
    last_fuel_used: std::sync::atomic::AtomicU64,
    /// Test seam: the store's size after the last guest call that returned ([`PluginShared::last_store_use`]).
    #[cfg(feature = "test-support")]
    last_store_use: Mutex<StoreUse>,
}

/// The plugin thread's queue. `stopped` = [`PluginShared::stop`] ran, so no thread may start any more.
#[derive(Default)]
struct Queue {
    sender: Option<Sender<Job>>,
    stopped: bool,
    /// The calls sent and not yet taken by the plugin thread, each with a way to answer its caller at once. A job runs
    ///   only if it still finds its entry ([`PluginShared::take_queued`]); [`PluginShared::stop`] empties the map, so a
    ///   call is either answered by the stop or run, never both.
    queued: BTreeMap<u64, Answer>,
    next_id: u64,
}

/// Answers one queued caller with an error, without its job running.
type Answer = Box<dyn FnOnce(CallError) + Send>;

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
            #[cfg(feature = "test-support")]
            last_fuel_used: std::sync::atomic::AtomicU64::new(0),
            #[cfg(feature = "test-support")]
            last_store_use: Mutex::default(),
        })
    }

    /// Test seam: the fuel the last guest call that returned (a value or a guest error, not a trap) used, out of
    ///   [`FUEL_PER_CALL`] — a cold call's instantiation included.
    #[cfg(feature = "test-support")]
    pub(crate) fn last_fuel_used(&self) -> u64 {
        self.last_fuel_used.load(Ordering::SeqCst)
    }

    /// Test seam: the store's size after the last guest call that returned (a value or a guest error, not a trap) — a cold
    ///   call's instantiation included.
    #[cfg(feature = "test-support")]
    pub(crate) fn last_store_use(&self) -> StoreUse {
        *lock(&self.last_store_use)
    }

    pub(crate) fn state(&self) -> PluginState {
        lock(&self.state).clone()
    }

    /// Sets the state, then signals the change (the state lock is released first — [`StateSignal::wait_while`]).
    pub(crate) fn set_state(&self, state: PluginState) {
        *lock(&self.state) = state;
        self.signal.bump();
    }

    /// Shuts the queue: every call not yet started is answered at once, from here — `Disabled(why)` when the plugin was
    /// disabled (its trap counter sets the state before it stops), else [`CallError::Stopped`] — and never runs, so no
    /// queued caller waits on the running call or its own deadline. The call running now runs to its end within its
    /// budget, and no thread starts later. The plugin thread ends by itself once the last sender is gone; nobody joins it.
    pub(crate) fn stop(&self) {
        let answer = match self.state() {
            PluginState::Disabled(why) => CallError::Disabled(why),
            _ => CallError::Stopped,
        };
        let queued = {
            let mut queue = lock(&self.queue);
            queue.stopped = true;
            queue.sender = None;
            std::mem::take(&mut queue.queued)
        };
        for answer_caller in queued.into_values() {
            answer_caller(answer.clone());
        }
    }

    /// Claims queued call `id` for running; `false` = [`PluginShared::stop`] already answered it.
    fn take_queued(&self, id: u64) -> bool {
        lock(&self.queue).queued.remove(&id).is_some()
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
        let (reply, answer) = mpsc::channel();
        {
            // Registered and sent under the queue lock `stop` takes: a call is in the map before a stop can see the queue
            //   open, so a stop either refuses it here or answers it from the map.
            let mut queue = lock(&self.queue);
            let sender = queue.sender.clone().ok_or(CallError::Stopped)?;
            if self.waiting.fetch_add(1, Ordering::SeqCst) >= MAX_WAITING {
                self.waiting.fetch_sub(1, Ordering::SeqCst);
                return Err(CallError::Busy);
            }
            // The slot goes with the job: given back when the job has run or been skipped, or dropped unrun with the
            //   queue — not when this caller stops waiting.
            let slot = Slot(self.waiting.clone());
            let id = queue.next_id;
            queue.next_id += 1;
            let early = reply.clone();
            queue
                .queued
                .insert(id, Box::new(move |error| drop(early.send(Err(error)))));
            let job: Job = Box::new(move |runtime: &mut Runtime| {
                if runtime.shared.take_queued(id) {
                    let outcome = runtime.call(deadline, f);
                    release_then_reply(slot, move || drop(reply.send(outcome)));
                }
                // A job the stop answered gives its slot back as it is dropped here.
            });
            if sender.send(job).is_err() {
                queue.queued.remove(&id);
                return Err(CallError::Stopped);
            }
        }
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

/// Gives the admission slot back, then answers — in that order, so a caller that has its answer and calls again at once
/// never finds its own slot still taken (a spurious `Busy` on a full queue).
fn release_then_reply(slot: Slot, reply: impl FnOnce()) {
    drop(slot);
    reply();
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// What the plugin thread owns.
pub(crate) struct Runtime {
    shared: Arc<PluginShared>,
    engine: HostEngine,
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
        if used.withheld > 0 {
            tracing::warn!(plugin = %self.shared.id, withheld = used.withheld, "plugin import values withheld (secret rule)");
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
    /// call's instantiation and the call share it; the answer carries what both used (file-import time included). The
    /// epoch ticks for as long as this runs — it is the only place guest code runs.
    fn run<R>(
        &mut self,
        cap: Duration,
        f: impl FnOnce(&Harness, &mut Store<HostState>) -> wasmtime::Result<R>,
    ) -> (wasmtime::Result<R>, CallUse) {
        let _in_flight = self.engine.ticker.in_flight();
        let (store, harness) = match &mut self.live {
            Some(live) => {
                if let Err(e) = arm(&mut live.0, cap) {
                    return (Err(e), CallUse::default());
                }
                live
            }
            None => {
                let mut store = new_store(&self.engine.engine, self.imports.clone());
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
        #[cfg(feature = "test-support")]
        if outcome.is_ok() {
            if let Ok(left) = store.get_fuel() {
                self.shared
                    .last_fuel_used
                    .store(FUEL_PER_CALL.saturating_sub(left), Ordering::SeqCst);
            }
            let limits = &store.data().limits;
            *lock(&self.shared.last_store_use) = StoreUse {
                memory_bytes: limits.memory_total,
                table_elements: limits.table_peak,
            };
        }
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
        engine: engine.clone(),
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
            // Stops the plugin when this thread ends: after a normal end `stop` already ran (a second one changes
            //   nothing); if a job panics, the unwind answers the queued callers instead of leaving them to their deadlines
            //   (their queue entries keep their reply channels open). Made here, not before the spawn: `start` holds the
            //   queue lock while spawning, and `stop` takes it.
            let _stop = StopOnExit(runtime.shared.clone());
            for job in jobs {
                job(&mut runtime);
            }
        })
        .map_err(|e| format!("plugin thread: {e}"))?;
    queue.sender = Some(sender);
    Ok(())
}

/// Runs [`PluginShared::stop`] when dropped — the plugin thread's exit guard (see [`start`]).
struct StopOnExit(Arc<PluginShared>);

impl Drop for StopOnExit {
    fn drop(&mut self) {
        self.0.stop();
    }
}

pub(crate) fn one_line(text: &str) -> String {
    imports::escape_controls(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::BearerSlot;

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

    /// Instantiates a component written in wasmtime's text format in a store limited and armed as a plugin call's. No
    /// [`InFlight`] guard: these components run a few instructions or trap on a store limit — the epoch cap is not what
    /// they test, so they run bounded by fuel alone.
    fn instantiate_text(engine: &HostEngine, text: &str) -> wasmtime::Result<()> {
        let component = Component::new(&engine.engine, text)?;
        let imports = PluginImports::new(
            "t-limits",
            &std::env::temp_dir(),
            None,
            BearerSlot::none_live(),
        );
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
            PluginImports::new("trap-call", &folder, None, BearerSlot::none_live()),
        )
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let answer = shared.call_while_loading(deadline, |harness, store| {
            harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "hello")
        });
        assert_eq!(answer, Ok(Some("hello".to_owned())));
        shared.stop();
    }

    /// Instantiates a component, then calls its export `f: func() -> u32` — with no [`InFlight`] guard, as
    /// [`instantiate_text`].
    fn call_text(engine: &HostEngine, text: &str) -> wasmtime::Result<u32> {
        let component = Component::new(&engine.engine, text)?;
        let imports = PluginImports::new(
            "t-limits",
            &std::env::temp_dir(),
            None,
            BearerSlot::none_live(),
        );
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
    fn a_compile_pool_that_fails_to_start_leaves_compile_serial_and_the_engine_working() {
        // A cell and a pool of the test's own, not the process-wide ones: the global pool starts once per process.
        let pool = OnceLock::new();
        let engine = HostEngine::new_with_pool(None, &pool, || {
            rayon::ThreadPoolBuilder::new()
                .num_threads(1)
                .spawn_handler(|_| Err(std::io::Error::other("no threads")))
                .build()
                .map(drop)
        })
        .unwrap();
        assert!(!engine.engine.get_parallel_compilation());
        assert_eq!(call_text(&engine, &two_memories_growing_by(10)).unwrap(), 7);
        // The outcome is kept: a later start that would succeed is not tried.
        let later = HostEngine::new_with_pool(None, &pool, || Ok(())).unwrap();
        assert!(!later.engine.get_parallel_compilation());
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

    /// Waits until `ready` holds for the ticker's state; the bound only turns a hang into a failure.
    fn wait_for_ticker(ticker: &TickerShared, ready: impl Fn(&TickerState) -> bool) -> u64 {
        let state = lock(&ticker.state);
        let (state, waited) = ticker
            .changed
            .wait_timeout_while(state, Duration::from_secs(20), |state| !ready(state))
            .unwrap();
        assert!(
            !waited.timed_out(),
            "ticker state never came: {:?}",
            state.seen.0
        );
        state.seen.1
    }

    /// The ticker parks with no call in flight (so the epoch cannot move: the thread waits on the condvar until a call
    /// starts), ticks while a call runs — the call's closure runs inside `Runtime::run` and sees itself in flight — parks
    /// again after it, and ends once the last engine clone is gone.
    #[test]
    fn the_epoch_ticker_parks_with_no_call_in_flight_and_ticks_during_one() {
        let engine = HostEngine::new(None).unwrap();
        let ticker = engine.ticker.shared.clone();
        let at_start = wait_for_ticker(&ticker, |s| s.seen.0 == TickerPhase::Parked);
        assert_eq!(at_start, 0, "the ticker ticked with no call in flight");

        let (folder, bytes) = test_plugin("trap-call");
        let shared = PluginShared::new("trap-call", PluginState::Loading);
        start(
            &engine,
            &shared,
            &bytes,
            PluginImports::new("trap-call", &folder, None, BearerSlot::none_live()),
        )
        .unwrap();
        let during = ticker.clone();
        let answer = shared.call_while_loading(
            Instant::now() + Duration::from_secs(20),
            move |harness, store| {
                let in_flight = lock(&during.state).in_flight;
                wait_for_ticker(&during, |s| s.seen.1 >= 2);
                let kind =
                    harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "hello")?;
                Ok((kind, in_flight))
            },
        );
        assert_eq!(answer, Ok((Some("hello".to_owned()), 1)));

        let parked_at = wait_for_ticker(&ticker, |s| s.seen.0 == TickerPhase::Parked);
        assert_eq!(lock(&ticker.state).in_flight, 0);
        assert!(parked_at >= 2, "{parked_at}");
        shared.stop();
        drop(engine);
        wait_for_ticker(&ticker, |s| s.seen.0 == TickerPhase::Ended);
    }

    /// `trap-call` started on `engine`, still `Loading` (calls go through `call_while_loading`).
    fn start_trap_call(engine: &HostEngine) -> Arc<PluginShared> {
        let (folder, bytes) = test_plugin("trap-call");
        let shared = PluginShared::new("trap-call", PluginState::Loading);
        start(
            engine,
            &shared,
            &bytes,
            PluginImports::new("trap-call", &folder, None, BearerSlot::none_live()),
        )
        .unwrap();
        shared
    }

    type Answer = Result<Option<String>, CallError>;

    /// What the held call's caller saw: its answer, the admission count the moment it came, and — when asked — the
    /// answer of the call it made again at once.
    struct HeldAnswer {
        answer: Answer,
        waiting: usize,
        again: Option<Answer>,
    }

    /// One call running on the plugin thread, held in host code inside its own closure until `release` is sent (or
    /// dropped), then making the guest call `mode` (`host-panic` = panicking in host code instead); and `queued` calls
    /// behind it, each with `deadline`, that count into `ran` if they ever run and then wait until `open_queued`.
    struct Held {
        release: mpsc::Sender<()>,
        running: std::thread::JoinHandle<HeldAnswer>,
        queued: Vec<std::thread::JoinHandle<Answer>>,
        ran: Arc<AtomicUsize>,
        /// Opened by the test, and on every exit — a failed assertion included — so a queued job that ran by mistake and
        ///   waits on it never keeps the plugin thread alive.
        queued_gate: QueuedGate,
    }

    impl Held {
        fn open_queued(&self) {
            self.queued_gate.open();
        }
    }

    /// The gate the queued calls of [`Held`] wait on once they run; opens when dropped.
    struct QueuedGate(Arc<(Mutex<bool>, Condvar)>);

    impl QueuedGate {
        fn open(&self) {
            *lock(&self.0 .0) = true;
            self.0 .1.notify_all();
        }
    }

    impl Drop for QueuedGate {
        fn drop(&mut self) {
            self.open();
        }
    }

    /// Starts [`Held`] and returns once every queued call holds its admission slot — taken under the queue lock together
    /// with the call's queue entry, so each one is in the queue by then. `call_again` = the held call's caller calls
    /// again the moment it has its answer.
    fn hold_and_queue(
        shared: &Arc<PluginShared>,
        mode: &'static str,
        queued: usize,
        deadline: Instant,
        call_again: bool,
    ) -> Held {
        let (entered, started) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let far = Instant::now() + Duration::from_secs(60);
        let running = std::thread::spawn({
            let shared = shared.clone();
            move || {
                let answer = shared.call_while_loading(far, move |harness, store| {
                    entered.send(()).unwrap();
                    let _ = gate.recv();
                    if mode == "host-panic" {
                        panic!("test: host code panics on the plugin thread");
                    }
                    harness.call_resume_failure_kind(store, &"trap-call".to_owned(), mode)
                });
                let waiting = shared.waiting.load(Ordering::SeqCst);
                let again = call_again.then(|| {
                    shared.call_while_loading(far, |harness, store| {
                        harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "again")
                    })
                });
                HeldAnswer {
                    answer,
                    waiting,
                    again,
                }
            }
        });
        started
            .recv_timeout(Duration::from_secs(20))
            .expect("the held call never started");
        let ran = Arc::new(AtomicUsize::new(0));
        let queued_gate = Arc::new((Mutex::new(false), Condvar::new()));
        let queued = (0..queued)
            .map(|_| {
                let shared = shared.clone();
                let ran = ran.clone();
                let queued_gate = queued_gate.clone();
                std::thread::spawn(move || {
                    shared.call_while_loading(deadline, move |harness, store| {
                        ran.fetch_add(1, Ordering::SeqCst);
                        let open = lock(&queued_gate.0);
                        drop(queued_gate.1.wait_while(open, |open| !*open).unwrap());
                        harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "queued")
                    })
                })
            })
            .collect::<Vec<_>>();
        wait_for_waiting(
            shared,
            1 + queued.len(),
            "the queued calls never took their slots",
        );
        Held {
            release,
            running,
            queued,
            ran,
            queued_gate: QueuedGate(queued_gate),
        }
    }

    /// Waits until exactly `count` calls hold admission slots; the bound only turns a hang into a failure.
    fn wait_for_waiting(shared: &PluginShared, count: usize, why: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        while shared.waiting.load(Ordering::SeqCst) != count {
            assert!(Instant::now() < until, "{why}");
            std::thread::yield_now();
        }
    }

    /// At stop, the calls queued behind a running call are answered `Stopped` by the stop itself — at once, though their
    /// own deadlines (10 s) are shorter than the running call, which is still held: they are joined before it is
    /// released — and they never run: `ran` is read only after every job has left the queue (all slots back), so a
    /// skipped job cannot still be on its way to running.
    #[test]
    fn at_stop_queued_calls_answer_stopped_at_once_and_the_running_call_finishes() {
        let engine = HostEngine::new(None).unwrap();
        let shared = start_trap_call(&engine);
        let held = hold_and_queue(
            &shared,
            "finished",
            MAX_WAITING - 1,
            Instant::now() + Duration::from_secs(10),
            false,
        );

        shared.stop();
        for caller in held.queued {
            assert_eq!(caller.join().unwrap(), Err(CallError::Stopped));
        }
        held.release.send(()).unwrap();
        assert_eq!(
            held.running.join().unwrap().answer,
            Ok(Some("finished".to_owned()))
        );
        wait_for_waiting(&shared, 0, "the stopped jobs never left the queue");
        assert_eq!(
            held.ran.load(Ordering::SeqCst),
            0,
            "a queued call ran after the stop"
        );
    }

    /// The calls queued behind the trap that disables a plugin (its third counted one) answer `Disabled` with the reason,
    /// not `Stopped`, and never run (`ran` read once every job has left the queue).
    #[test]
    fn calls_queued_behind_the_disabling_trap_answer_disabled_with_the_reason() {
        let engine = HostEngine::new(None).unwrap();
        let shared = start_trap_call(&engine);
        let soon = || Instant::now() + Duration::from_secs(20);
        for _ in 1..TRAPS_TO_DISABLE {
            let trapped = shared.call_while_loading(soon(), |harness, store| {
                harness.call_resume_failure_kind(store, &"trap-call".to_owned(), "panic")
            });
            assert!(
                matches!(trapped, Err(CallError::Trap { counted: true, .. })),
                "{trapped:?}"
            );
        }
        let held = hold_and_queue(&shared, "panic", MAX_WAITING - 1, soon(), false);

        held.release.send(()).unwrap();
        let last = held.running.join().unwrap().answer;
        assert!(
            matches!(last, Err(CallError::Trap { counted: true, .. })),
            "{last:?}"
        );
        for caller in held.queued {
            let answer = caller.join().unwrap();
            assert!(
                matches!(&answer, Err(CallError::Disabled(why)) if why.contains("traps within")),
                "{answer:?}"
            );
        }
        wait_for_waiting(&shared, 0, "the disabled jobs never left the queue");
        assert_eq!(
            held.ran.load(Ordering::SeqCst),
            0,
            "a queued call ran after the disable"
        );
        assert!(matches!(shared.state(), PluginState::Disabled(_)));
    }

    /// A call gives its admission slot back before its answer goes out: with all four slots taken (the held call and three
    /// queued ones, the first of which then runs and waits on its gate, so none of them leaves meanwhile), the held
    /// call's caller sees three slots taken the moment its answer comes, and the call it makes at once is admitted, not
    /// `Busy`.
    #[test]
    fn a_caller_that_has_its_answer_can_call_again_at_once_on_a_full_queue() {
        let engine = HostEngine::new(None).unwrap();
        let shared = start_trap_call(&engine);
        let held = hold_and_queue(
            &shared,
            "first",
            MAX_WAITING - 1,
            Instant::now() + Duration::from_secs(20),
            true,
        );

        held.release.send(()).unwrap();
        // The first queued call running (`ran` = 1, and it waits on its gate) means the held call has answered; the four
        //   slots taken again then can only be the again call admitted.
        let until = Instant::now() + Duration::from_secs(20);
        while held.ran.load(Ordering::SeqCst) < 1 {
            assert!(Instant::now() < until, "the first queued call never ran");
            std::thread::yield_now();
        }
        wait_for_waiting(&shared, MAX_WAITING, "the again call was never admitted");
        held.open_queued();
        let seen = held.running.join().unwrap();
        assert_eq!(seen.answer, Ok(Some("first".to_owned())));
        assert_eq!(
            seen.waiting,
            MAX_WAITING - 1,
            "the answer came before the slot was given back"
        );
        assert_eq!(seen.again, Some(Ok(Some("again".to_owned()))));
        for caller in held.queued {
            assert_eq!(caller.join().unwrap(), Ok(Some("queued".to_owned())));
        }
    }

    /// The ordering behind the test above, which passes whenever the slot comes back before the answer but cannot force
    /// the other order to show: the reply runs only once the slot is back.
    #[test]
    fn the_slot_is_given_back_before_the_reply() {
        let waiting = Arc::new(AtomicUsize::new(1));
        let mut seen = None;
        release_then_reply(Slot(waiting.clone()), || {
            seen = Some(waiting.load(Ordering::SeqCst))
        });
        assert_eq!(seen, Some(0));
    }

    /// A job that panics on the plugin thread ends it, and the thread's exit guard stops the plugin: the calls queued
    /// behind it answer `Stopped` at once instead of waiting out their deadlines, its own caller gets `Stopped`, and the
    /// queued jobs never run.
    #[test]
    fn a_job_that_panics_on_the_plugin_thread_answers_the_queued_calls_stopped() {
        let engine = HostEngine::new(None).unwrap();
        let shared = start_trap_call(&engine);
        let held = hold_and_queue(
            &shared,
            "host-panic",
            MAX_WAITING - 1,
            Instant::now() + Duration::from_secs(20),
            false,
        );

        held.release.send(()).unwrap();
        for caller in held.queued {
            assert_eq!(caller.join().unwrap(), Err(CallError::Stopped));
        }
        assert_eq!(held.running.join().unwrap().answer, Err(CallError::Stopped));
        wait_for_waiting(&shared, 0, "the queued jobs were never dropped");
        assert_eq!(held.ran.load(Ordering::SeqCst), 0);
        assert!(matches!(
            shared.call_while_loading(Instant::now() + Duration::from_secs(5), |_, _| Ok(())),
            Err(CallError::Stopped)
        ));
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
            PluginImports::new("ok", &folder, None, BearerSlot::none_live()),
        )
        .unwrap_err();
        assert!(refused.contains("shut down"), "{refused}");
        assert!(lock(&shared.queue).sender.is_none());
    }
}
