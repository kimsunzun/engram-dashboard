//! # engram-dashboard-plugin-host — the agent harness plugin host
//!
//! Owns what turns plugin folders into harnesses: the manifest parser ([`manifest`]), the folder scan and the
//! [`HarnessRegistry`] (harness id → [`PluginHarness`] + state loading / ready / error / disabled), the wasmtime host
//! ([`HostEngine`], per-plugin threads, fuel and wall-clock budgets, host imports, the WASI surface), and
//! [`PluginHarness`] as the agent crate's `AgentHarness` — manifest defaults, guest overrides, the host side of the
//! launch, settings and usage calls, and the secret rule ([`LiveBearers`]). A harness whose manifest has a chat table serves
//! chat mode over ACP (`PluginHarness::chat_launch`, its live guest calls through the link — ADR-0475); the built-in plugin's
//! harnesses still serve theirs through the native chat path their manifest names ([`RoutedHarness`], until the ACP chat
//! lands for them). It also
//! tells the runtime store what the plugins need — [`engram_dashboard_agent::runtime::demand::RuntimeDemand`]s, the keep
//! set and what keeps a GC from running (`demand` module header) — reading the plugins' runtime locks and npm files with
//! the agent crate's parsers.
//!
//! **Why its own crate** (ADR-0439 decision 1): `wasmtime-wasi` 51 depends on tokio unconditionally, and the agent crate
//! must stay free of an async runtime (CI platform gate 7, ADR-0282). So the agent crate never depends on this crate: it
//! reaches the registry only through a port it defines, and the daemon adapts this registry to that port.
//!
//! **Invariants**
//! - Workspace dependencies are exactly `agent-harness-api`, `agent`, `base` and `platform`; Tauri-free. Gates = the
//!   per-crate CI gates on this package.
//! - Guest calls run only on the plugin's own thread, never on the caller's (`runtime` module header).
//! - No registry lock exists, so none is held while a caller waits on a plugin thread; lookups hand out owned handles.
//! - OS-dependent code (final paths of handles, listing through a handle, the host OS, resolving a program) lives in the
//!   platform crate.
//! - A guest never sees a bearer token: every string the adapter or an import sends into a guest — a live ACP payload (a
//!   permission request, a usage `_meta`) included — is checked against the live bearers first, and the token reaches a
//!   terminal child only through the host's placeholder substitution (`secret`); a chat adapter gets it only in the
//!   `ENGRAM_TOKEN` the host sets and over its stdin, and a chat command line or other env value holding a live bearer is
//!   refused.
//! - The scan never hides a read the OS failed: an unknown install folder, a failed folder listing (an unreachable link
//!   included), `plugin.toml` check, manifest read or runtime lock / npm file read makes
//!   [`HarnessRegistry::scan_complete`] false, and [`HarnessRegistry::gc_blocker`] then names a reason, so the runtime
//!   store's GC deletes nothing on a partial view (ADR-0469).
// ADR-0436
// ADR-0438
// ADR-0439
// ADR-0469

/// The wasmtime bindgen output for the `harness` world of the api crate's WIT.
// The generated canonical-ABI glue passes flattened records as many arguments.
#[allow(clippy::too_many_arguments)]
pub(crate) mod bindings {
    wasmtime::component::bindgen!({
        path: "../engram-dashboard-agent-harness-api/wit",
        world: "harness",
    });
}

mod agent_impl;
mod convert;
mod demand;
mod harness;
mod imports;
pub mod manifest;
mod registry;
mod routed;
mod runtime;
mod scan_fault;
mod secret;
mod settings_view;
mod usage;

pub use demand::{LockIssue, LockProblem, PLUGIN_LOCK_FILE};
pub use harness::{GuestAnswer, PluginHarness};
pub use registry::{
    HarnessRegistry, HarnessRow, PluginFolders, Trust, BUILTIN_PLUGIN_FOLDER, NOT_TRUSTED,
};
pub use routed::RoutedHarness;
pub use runtime::{CallError, HostEngine, PluginState, CALL_CAP, FUEL_PER_CALL, MAX_WAITING};
/// Test seam: the store limits and a store's size as its limiter saw it (`PluginHarness::last_store_use`).
#[cfg(feature = "test-support")]
pub use runtime::{
    StoreUse, MAX_INSTANCES, MAX_MEMORIES, MAX_TABLES, MAX_TABLE_ELEMENTS, MEMORY_LIMIT,
};
/// Test seam: failing the scan's file-system steps the OS cannot fail on demand.
#[cfg(feature = "test-support")]
pub use scan_fault::{fail_scan_steps, ScanFaultGuard, ScanStep};
pub use secret::LiveBearers;
pub use settings_view::{PluginSettingsView, FOLDER_LISTING_CAP_BYTES, FOLDER_LISTING_PARTIAL};
pub use usage::PluginUsageProbe;
