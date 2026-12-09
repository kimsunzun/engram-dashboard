//! The built-in agent harness plugin: the claude and codex policy (terminal and ACP chat) as one wasm32-wasip2 guest module
//! (`plugin.toml` beside this crate is its manifest).
//!
//! The policy code is written against the plain record mirrors of the agent-harness-api crate and takes the host OS as
//! a value ([`Os`]), so it builds and tests on the host target too; the wasm-only module `wit` is the thin glue between
//! those records and the wit-bindgen ones, and the one place that calls host imports. Every export is pure and short:
//! no export spawns, waits or writes — the host performs the writes, runs the processes and keeps the state. The one
//! side effect is a warning line: policy code that must not override silently (ADR-0216) takes a `warn` callback,
//! which `wit` routes to the host `log` import and host tests collect.
//!
//! Both harnesses answer the launch, settings and usage exports (`claude::OVERRIDES`, `codex::OVERRIDES`), `chat-launch`
//! included; `permission-answer` stays with the host's default, and so does codex's `usage-from-meta`. The built-in chat
//! still runs through `chat.legacy` in the host until the ACP switch, so `chat-launch` serves only an ACP launch of
//! these harnesses.
// ADR-0436
// ADR-0438
// ADR-0441

pub mod claude;
pub mod codex;
pub mod frontmatter;
mod hooks;
pub mod os;
pub mod shim;
mod usage_text;
#[cfg(target_arch = "wasm32")]
mod wit;

pub use os::Os;

/// The harness ids this module answers for (`plugin.toml`).
pub const CLAUDE: &str = "claude";
pub const CODEX: &str = "codex";

/// The (harness id, export name) pairs the guest answers; the host answers every other call from the manifest.
pub fn overrides() -> Vec<(String, String)> {
    let pairs = |harness: &str, exports: &[&str]| {
        exports
            .iter()
            .map(|export| (harness.to_owned(), (*export).to_owned()))
            .collect::<Vec<_>>()
    };
    let mut all = pairs(CLAUDE, &claude::OVERRIDES);
    all.extend(pairs(CODEX, &codex::OVERRIDES));
    all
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
        assert_eq!(
            overrides().len(),
            claude::OVERRIDES.len() + codex::OVERRIDES.len()
        );
    }
}
