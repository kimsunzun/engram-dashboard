//! The native harness registrations — the claude and codex chat paths behind [`AgentHarness`] — and the native
//! implementation of `Program` launches. The daemon serves these ids from the built-in plugin, both modes (chat over ACP
//! since S52.5 U5b-2, when the manifest key `chat.legacy` that named these chat paths went) and reaches the native code
//! through `harness_for_encoder` and the usage wire's word mapping. The chat paths leave in U7 (TRD §14.1). Terminal mode
//! of these ids is the built-in plugin's since S52.3b: a native harness refuses a terminal launch ([`super::refuse_native_terminal`]). A native harness has no settings view either: the built-in ids'
//! views are the built-in plugin's since S52.3b chunk 7c. The ids no plugin but the built-in one may claim are the
//! daemon's (`harnesses::RESERVED_IDS`).
//! [`NativeHarnesses`] is the native-only port for assemblies that scan no plugin folder — chat mode only, no settings view.
//!
//! ★The one place outside the harness folders that names a native harness★ (with `pub mod` · `pub use` in `backend/mod.rs`):
//!   the registrations, the chat mechanism words, the usage vendor keys and the encoder exception below.
// ADR-0004
// ADR-0441

use std::sync::Arc;

use super::{
    claude, codex, AgentHarness, CallCtx, ClaudeBackend, CodexBackend, InputEncoder, ShellBackend,
};
use crate::harness_lookup::{
    HarnessHandle, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
    HarnessUnavailable,
};
use crate::profile::{fold_harness_id, AgentLaunch, PROGRAM_WORD};
use crate::usage::UsageVendorKey;

/// One native harness as the registry admits it.
pub struct NativeRegistration {
    pub id: &'static str,
    pub name: &'static str,
    /// A fresh owned harness for a handle.
    pub harness: fn() -> Arc<dyn AgentHarness>,
}

static CLAUDE: ClaudeBackend = ClaudeBackend;
static CODEX: CodexBackend = CodexBackend;
static PROGRAM: ShellBackend = ShellBackend;

static REGISTRATIONS: [NativeRegistration; 2] = [
    NativeRegistration {
        id: "claude",
        name: "Claude Code",
        harness: || Arc::new(ClaudeBackend),
    },
    // ★codex's LLM refusal was removed because the premise it was built on was overturned by measurement★. Old reason: 「in a
    //   never-seen folder codex shows its own trust modal and a non-human caller cannot get past it」. Measured (codex 0.155.1):
    //   the `app-server` path returns `thread/start` as **success** for a never-seen folder (~338 ms · no error · no inbound trust
    //   request) and **writes that folder itself** into its `config.toml` as `trust_level = "trusted"` — the modal was **TUI-only**.
    // ★No code checking trust is kept★ — the path has no gate, and a pretend check would only add a dependency reading codex's TOML
    //   settings while guarding nothing.
    // ADR-0219
    NativeRegistration {
        id: "codex",
        name: "Codex",
        harness: || Arc::new(CodexBackend),
    },
];

/// The native harnesses, in built-in order.
pub fn registrations() -> &'static [NativeRegistration] {
    &REGISTRATIONS
}

/// The native harness a launch runs — `Program` → the program implementation; a native id → its harness; any other id →
///   `None`. ★For assemblies and tests that hold a launch and no port★ — production reaches a harness through the injected port.
pub fn native_harness(launch: &AgentLaunch) -> Option<&'static dyn AgentHarness> {
    match launch {
        AgentLaunch::Program { .. } => Some(&PROGRAM),
        AgentLaunch::Harness { harness, .. } => match fold_harness_id(harness).as_str() {
            "claude" => Some(&CLAUDE),
            "codex" => Some(&CODEX),
            _ => None,
        },
    }
}

/// The native chat path by the mechanism name the removed manifest key `chat.legacy` used — no production caller since
///   S52.5 U5b-2 (tests compare the plugin with it until U7); `None` = no native chat path has this name.
// ADR-0441
pub fn legacy_chat(mechanism: &str) -> Option<Arc<dyn AgentHarness>> {
    match mechanism {
        "claude-stream-json" => Some(Arc::new(ClaudeBackend)),
        "codex-app-server" => Some(Arc::new(CodexBackend)),
        _ => None,
    }
}

/// The handle of a `Program` launch — not a harness of the registry, so no lookup and no wait.
// ADR-0441
pub fn program_handle() -> HarnessHandle {
    HarnessHandle::new(PROGRAM_WORD, Arc::new(ShellBackend))
}

/// The harness that owns an input encoding tag — the session layer holds only the tag. `None` = that tag has no harness
///   knowledge (bytes pass through).
/// ★Static exception until the legacy chat path leaves★: the claude stream-json tag belongs to the native claude chat.
// ADR-0441
pub(crate) fn harness_for_encoder(e: InputEncoder) -> Option<&'static dyn AgentHarness> {
    match e {
        InputEncoder::Raw => None,
        InputEncoder::ClaudeStreamJson => Some(&CLAUDE),
        // A tag whose envelope is made by the link, so the harness has nothing to wrap — `encode` passes through, and there is no echo.
        InputEncoder::TransportFramed => None,
    }
}

/// The usage vendor keys of the built-in harnesses — the table behind [`super::usage_vendor_keys`]. The probers are the
///   built-in plugin's (daemon `harnesses::usage_probes`); only the usage wire's vendor words stay here until S52.6.
// ADR-0441
pub(crate) fn usage_vendor_keys() -> [UsageVendorKey; 2] {
    [claude::USAGE_VENDOR, codex::USAGE_VENDOR]
}

/// The `harness.list` rows of the native harnesses: built-in, ready, selectable, chat only (terminal mode is the built-in
///   plugin's since S52.3b — a native harness refuses it).
pub fn native_listings() -> Vec<HarnessListing> {
    REGISTRATIONS
        .iter()
        .map(|r| HarnessListing {
            id: r.id.to_owned(),
            name: r.name.to_owned(),
            source: HarnessSource::Builtin,
            selectable: true,
            selectable_why: None,
            modes: vec!["chat".to_owned()],
            plugin: None,
            folder: None,
            state: HarnessListState::Ready,
            icon: None,
        })
        .collect()
}

/// The native registration with this id (folded), if any.
pub fn native_registration(id: &str) -> Option<&'static NativeRegistration> {
    let id = fold_harness_id(id);
    REGISTRATIONS.iter().find(|r| r.id == id)
}

/// The native-only port — every native harness is ready (chat mode only, no settings view: the asset library sees its
///   ids as unknown words), every other id unknown. For assemblies that scan
///   no plugin folder (smoke bins · tests · the manager's default); production plugs the daemon's registry.
// ADR-0441
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeHarnesses;

impl HarnessLookup for NativeHarnesses {
    fn get(&self, id: &str, _ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        native_registration(id)
            .map(|r| HarnessHandle::new(r.id, (r.harness)()))
            .ok_or(HarnessUnavailable::Unknown)
    }

    fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
        native_registration(id)
            .map(|_| ())
            .ok_or(HarnessUnavailable::Unknown)
    }

    fn list(&self) -> Vec<HarnessListing> {
        native_listings()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_lookup::{door_ids, unknown_id_text};
    use crate::profile::AgentOutputFormat;

    /// The lookup entry folds case and trims (ADR-0441 — like every id entry) and refuses everything else as unknown, the
    ///   program word included.
    #[test]
    fn the_native_lookup_folds_case_and_trims_and_refuses_other_ids() {
        let ctx = CallCtx::capped();
        for (word, id) in [
            ("claude", "claude"),
            ("Claude", "claude"),
            (" CLAUDE ", "claude"),
            ("codex", "codex"),
            ("Codex\t", "codex"),
        ] {
            assert_eq!(
                NativeHarnesses.get(word, &ctx).expect(word).id(),
                id,
                "{word:?}"
            );
            assert_eq!(NativeHarnesses.known(word), Ok(()), "{word:?}");
        }
        for unknown in ["", "shell", "gemini", "claud", "codex-cli", "cl aude"] {
            assert_eq!(
                NativeHarnesses
                    .get(unknown, &ctx)
                    .map(|h| h.id().to_owned()),
                Err(HarnessUnavailable::Unknown),
                "{unknown:?}"
            );
            assert_eq!(
                NativeHarnesses.known(unknown),
                Err(HarnessUnavailable::Unknown)
            );
        }
    }

    /// A handle carries the registration's harness: the native lookup and the static dispatch answer the same axes.
    #[test]
    fn a_native_handle_is_the_registered_harness() {
        for r in registrations() {
            let launch = AgentLaunch::harness(r.id, AgentOutputFormat::StreamJson, vec![]);
            let handle = NativeHarnesses.get(r.id, &CallCtx::capped()).unwrap();
            let fixed = native_harness(&launch).unwrap();
            assert_eq!(
                handle.harness().transport_shape(&launch),
                fixed.transport_shape(&launch),
                "{}",
                r.id
            );
            assert_eq!(
                handle.harness().input_encoder(&launch),
                fixed.input_encoder(&launch),
                "{}",
                r.id
            );
        }
        assert_eq!(program_handle().id(), PROGRAM_WORD);
    }

    /// Each chat mechanism word names the native harness whose chat mode it is; any other word names none.
    #[test]
    fn the_legacy_chat_words_name_the_native_chat_paths() {
        let json = |id: &str| AgentLaunch::harness(id, AgentOutputFormat::StreamJson, vec![]);
        for (word, id) in [
            ("claude-stream-json", "claude"),
            ("codex-app-server", "codex"),
        ] {
            let chat = legacy_chat(word).expect(word);
            let native = native_harness(&json(id)).unwrap();
            assert_eq!(
                chat.transport_shape(&json(id)),
                native.transport_shape(&json(id)),
                "{word}"
            );
            assert_eq!(
                chat.input_encoder(&json(id)),
                native.input_encoder(&json(id)),
                "{word}"
            );
        }
        for unknown in ["", "claude", "acp", "Claude-Stream-Json"] {
            assert!(legacy_chat(unknown).is_none(), "{unknown:?}");
        }
    }

    /// A native harness refuses a terminal launch — build and materialize alike — and still builds its chat launch: terminal
    ///   mode of these ids is the built-in plugin's since S52.3b (ADR-0458).
    #[test]
    fn a_native_harness_refuses_a_terminal_launch_and_builds_its_chat_launch() {
        use crate::launch::{LaunchArtifacts, LaunchKit, LaunchPlan, StdLaunchFs};
        use crate::profile::SpawnMode;
        let ctx = CallCtx::capped();
        let cwd = std::path::PathBuf::from("/native-terminal-refusal");
        for r in registrations() {
            let harness = (r.harness)();
            for (mode, refused) in [
                (AgentOutputFormat::Terminal, true),
                (AgentOutputFormat::StreamJson, false),
            ] {
                let launch = AgentLaunch::harness(r.id, mode, vec![]);
                let spec = harness.build_spec(
                    &launch,
                    SpawnMode::Fresh,
                    None,
                    None,
                    cwd.clone(),
                    Vec::new(),
                    None,
                    &LaunchArtifacts::default(),
                    &ctx,
                );
                assert_eq!(spec.is_err(), refused, "{} {mode:?}: {spec:?}", r.id);
                // Not real materials: nothing is written either way.
                let kit = LaunchKit {
                    plan: LaunchPlan {
                        backend: r.id.into(),
                        instructions: Vec::new(),
                        skills: Vec::new(),
                        raw_settings: Vec::new(),
                        hooks: Vec::new(),
                        include_priming: false,
                        notices: Vec::new(),
                        real: false,
                        folders: Vec::new(),
                        extra_skill_roots: Vec::new(),
                        stamp: None,
                    },
                    volatile_dir: None,
                    instructions_file: None,
                    skills: Vec::new(),
                    instructions_hash: None,
                    last_applied_instructions_hash: None,
                };
                let artifacts = harness.materialize(&launch, &kit, &cwd, &StdLaunchFs, &ctx);
                assert_eq!(artifacts.is_err(), refused, "{} {mode:?}", r.id);
            }
        }
    }

    /// Native rows: built-in, ready, selectable, chat only, no plugin or folder.
    #[test]
    fn native_rows_are_builtin_ready_and_selectable() {
        let rows = NativeHarnesses.list();
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["claude", "codex"]
        );
        for row in &rows {
            assert_eq!(row.source, HarnessSource::Builtin);
            assert_eq!(row.state, HarnessListState::Ready);
            assert!(row.selectable && row.selectable_why.is_none(), "{row:?}");
            assert_eq!(row.modes, ["chat"]);
            assert_eq!((row.plugin.as_deref(), row.folder.as_deref()), (None, None));
        }
    }

    /// The unknown wording lists the door ids in serde's shape for an unknown variant.
    #[test]
    fn the_unknown_wording_is_serdes_unknown_variant_shape() {
        assert_eq!(
            unknown_id_text("gemini", &door_ids(&NativeHarnesses)),
            "unknown variant `gemini`, expected `claude` or `codex`"
        );
        let mut three = door_ids(&NativeHarnesses);
        three.push("x".to_owned());
        assert_eq!(
            unknown_id_text("y", &three),
            "unknown variant `y`, expected one of `claude`, `codex`, `x`"
        );
        assert_eq!(
            unknown_id_text("y", &three[..1]),
            "unknown variant `y`, expected `claude`"
        );
        assert_eq!(
            unknown_id_text("y", &[]),
            "unknown variant `y`, there are no variants"
        );
    }
}
