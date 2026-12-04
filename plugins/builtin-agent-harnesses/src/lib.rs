//! The built-in agent harness plugin: the claude and codex terminal policy as one wasm32-wasip2 guest module
//! (`plugin.toml` beside this crate is its manifest).
//!
//! The policy code is written against the plain record mirrors of the agent-harness-api crate and takes the host OS as
//! a value ([`Os`]), so it builds and tests on the host target too; the wasm-only module `wit` is the thin glue between
//! those records and the wit-bindgen ones, and the one place that calls host imports. Every export is pure and short:
//! no export spawns, waits or writes — the host performs the writes, runs the processes and keeps the state.
//!
//! The codex half (chunk S52.3b-4b) is not answered yet: `overrides` lists claude pairs only, so the host answers every
//! codex call from the manifest.
// ADR-0436
// ADR-0438
// ADR-0441

pub mod claude;
pub mod frontmatter;
mod hooks;
pub mod os;
mod usage_text;
#[cfg(target_arch = "wasm32")]
mod wit;

pub use os::Os;

/// The harness id this module answers for (`plugin.toml`; the codex half is not answered yet).
pub const CLAUDE: &str = "claude";

/// The (harness id, export name) pairs the guest answers; the host answers every other call from the manifest.
pub fn overrides() -> Vec<(String, String)> {
    claude::OVERRIDES
        .iter()
        .map(|export| (CLAUDE.to_owned(), (*export).to_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The manifest names the module file `build-plugins.mjs` writes and the harness ids `overrides` answers for.
    /// Compared line by line: a CRLF checkout (core.autocrlf) changes the line ends of `plugin.toml`.
    #[test]
    fn the_manifest_names_the_module_and_the_overridden_harness() {
        let lines: Vec<&str> = include_str!("../plugin.toml")
            .lines()
            .map(str::trim_end)
            .collect();
        assert!(lines.contains(&"wasm = \"harnesses.wasm\""));
        for (harness, _) in overrides() {
            assert!(
                lines.contains(&format!("id = \"{harness}\"").as_str()),
                "{harness}"
            );
        }
        assert_eq!(overrides().len(), claude::OVERRIDES.len());
    }
}
