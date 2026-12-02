//! The guest side of the contract, for a plugin module built for `wasm32-wasip2`.
//!
//! A plugin implements [`AgentHarnessPlugin`] on one type and exports it with [`export_harness_plugin!`](crate::export_harness_plugin),
//! which also writes the module's [`API_VERSION_SECTION`](crate::API_VERSION_SECTION) custom section.
//! [`bindings`] holds the generated types (`bindings::engram::agent_harness::types`) and host imports
//! (`bindings::engram::agent_harness::host`); the crate-root records are their plain Rust mirrors.

/// The wit-bindgen output for the `harness` world.
// The generated canonical-ABI glue passes flattened records as many arguments.
#[allow(clippy::too_many_arguments)]
pub mod bindings {
    wit_bindgen::generate!({
        path: "wit/agent-harness.wit",
        world: "harness",
        pub_export_macro: true,
        default_bindings_module: "engram_dashboard_agent_harness_api::guest::bindings",
    });
}

/// The plugin-side harness trait — one method per export of the `harness` world (ADR-0438 decision 1).
pub use bindings::Guest as AgentHarnessPlugin;

/// [`API_VERSION`](crate::API_VERSION) as the bytes of a fixed-size array, for the custom section static. `N` must be its length.
#[doc(hidden)]
pub const fn api_version_bytes<const N: usize>() -> [u8; N] {
    let version = crate::API_VERSION.as_bytes();
    assert!(version.len() == N);
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = version[i];
        i += 1;
    }
    out
}

/// Exports `$ty` (the name of an [`AgentHarnessPlugin`] implementation in scope — the generated export macro takes a bare
/// name, not a path) as the module's `harness` world and writes
/// [`API_VERSION`](crate::API_VERSION) as UTF-8 into the `engram:api-version` custom section, where the host reads which
/// contract version the module was built against (the Zed pattern, spike W5). Call it once, in the plugin crate.
///
/// The static is defined in the plugin crate itself, so the section does not depend on whether the linker pulls in an
/// object file of this crate's rlib.
#[macro_export]
macro_rules! export_harness_plugin {
    ($ty:ident) => {
        // The section name literal must equal `API_VERSION_SECTION` — an attribute cannot take a const.
        #[unsafe(link_section = "engram:api-version")]
        #[used]
        static ENGRAM_API_VERSION: [u8; $crate::API_VERSION.len()] =
            $crate::guest::api_version_bytes();
        $crate::guest::bindings::export!($ty);
    };
}
