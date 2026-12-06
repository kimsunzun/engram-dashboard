//! # engram-dashboard-plugin-host — the agent harness plugin host
//!
//! Owns what turns plugin folders into harnesses: the manifest parser ([`manifest`]), the folder scan and the
//! [`HarnessRegistry`] (harness id → [`PluginHarness`] + state loading / ready / error / disabled), the wasmtime host
//! ([`HostEngine`], per-plugin threads, fuel and wall-clock budgets, host imports, the WASI surface), and
//! [`PluginHarness`] as the agent crate's `AgentHarness` — manifest defaults, guest overrides, the host side of the
//! launch, settings and usage calls, and the secret rule ([`LiveBearers`]). The built-in plugin's harnesses serve their
//! chat mode through the native chat path their manifest names ([`RoutedHarness`], until the ACP chat lands).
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
//! - A guest never sees a bearer token: every string the adapter or an import sends into a guest is checked against the
//!   live bearers first, and the token reaches a child only through the host's placeholder substitution (`secret`).
// ADR-0436
// ADR-0438
// ADR-0439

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
mod harness;
mod imports;
pub mod manifest;
mod registry;
mod routed;
mod runtime;
mod secret;
mod settings_view;
mod usage;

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
pub use secret::LiveBearers;
pub use settings_view::{PluginSettingsView, FOLDER_LISTING_CAP_BYTES, FOLDER_LISTING_PARTIAL};
pub use usage::PluginUsageProbe;
