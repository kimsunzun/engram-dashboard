//! The native implementation of `Program` launches and the native-only harness port. Every harness id is served by a
//!   plugin harness since S52.5 (the built-in ids by the built-in plugin: terminal over a PTY, chat over ACP); the ids no
//!   plugin but the built-in one may claim are the daemon's (`harnesses::RESERVED_IDS`).
//! [`NativeHarnesses`] is the port for assemblies that scan no plugin folder — it admits no harness id.
//!
//! ★The one place outside the plugin host that names a built-in harness★: the usage vendor keys below (with `pub mod` in
//!   `backend/mod.rs`), kept until the usage wire is rewritten (T-223).
// ADR-0004
// ADR-0441

use std::sync::Arc;

use super::{AgentHarness, CallCtx, ShellBackend};
use crate::harness_lookup::{HarnessHandle, HarnessListing, HarnessLookup, HarnessUnavailable};
use crate::profile::{AgentLaunch, PROGRAM_WORD};
use crate::usage::UsageVendorKey;

static PROGRAM: ShellBackend = ShellBackend;

/// The native harness a launch runs — `Program` → the program implementation; a harness id → `None` (every harness is a
///   plugin's). ★For assemblies and tests that hold a launch and no port★ — production reaches a harness through the injected
///   port.
pub fn native_harness(launch: &AgentLaunch) -> Option<&'static dyn AgentHarness> {
    match launch {
        AgentLaunch::Program { .. } => Some(&PROGRAM),
        AgentLaunch::Harness { .. } => None,
    }
}

/// The handle of a `Program` launch — not a harness of the registry, so no lookup and no wait.
// ADR-0441
pub fn program_handle() -> HarnessHandle {
    HarnessHandle::new(PROGRAM_WORD, Arc::new(ShellBackend))
}

/// The usage vendor keys of the built-in harnesses — the table behind [`super::usage_vendor_keys`]. The probers are the
///   built-in plugin's (daemon `harnesses::usage_probes`); only the usage wire's vendor words stay here until T-223. Each word
///   is the wire's backend word (`AgentBackendKind` lowercase).
// ADR-0441
pub(crate) fn usage_vendor_keys() -> [UsageVendorKey; 2] {
    [UsageVendorKey::new("claude"), UsageVendorKey::new("codex")]
}

/// The native-only port — admits no harness id (every id is unknown) and lists nothing. For assemblies that scan no plugin
///   folder (smoke bins · tests · the manager's default); production plugs the daemon's registry, and tests that launch a
///   harness id plug the stand-ins (`backend::stand_in::StandInHarnesses`).
// ADR-0441
#[derive(Debug, Clone, Copy, Default)]
pub struct NativeHarnesses;

impl HarnessLookup for NativeHarnesses {
    fn get(&self, _id: &str, _ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        Err(HarnessUnavailable::Unknown)
    }

    fn known(&self, _id: &str) -> Result<(), HarnessUnavailable> {
        Err(HarnessUnavailable::Unknown)
    }

    fn list(&self) -> Vec<HarnessListing> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_lookup::{door_ids, unknown_id_text};
    use crate::profile::AgentOutputFormat;

    /// The native-only port admits no harness id — the built-in ones included — and lists nothing.
    #[test]
    fn the_native_lookup_refuses_every_harness_id() {
        let ctx = CallCtx::capped();
        for id in ["claude", "Codex", "", "shell", "gemini", PROGRAM_WORD] {
            assert_eq!(
                NativeHarnesses.get(id, &ctx).map(|h| h.id().to_owned()),
                Err(HarnessUnavailable::Unknown),
                "{id:?}"
            );
            assert_eq!(NativeHarnesses.known(id), Err(HarnessUnavailable::Unknown));
        }
        assert!(NativeHarnesses.list().is_empty());
    }

    /// Only a `Program` launch has a native harness; the program handle carries the program word.
    #[test]
    fn only_a_program_launch_has_a_native_harness() {
        let program = AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        assert!(native_harness(&program).is_some());
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            assert!(native_harness(&AgentLaunch::harness("claude", mode, vec![])).is_none());
        }
        assert_eq!(program_handle().id(), PROGRAM_WORD);
    }

    /// The unknown wording lists the door ids in serde's shape for an unknown variant.
    #[test]
    fn the_unknown_wording_is_serdes_unknown_variant_shape() {
        assert_eq!(
            unknown_id_text("gemini", &door_ids(&NativeHarnesses)),
            "unknown variant `gemini`, there are no variants"
        );
        let two = vec!["claude".to_owned(), "codex".to_owned()];
        assert_eq!(
            unknown_id_text("gemini", &two),
            "unknown variant `gemini`, expected `claude` or `codex`"
        );
        let mut three = two.clone();
        three.push("x".to_owned());
        assert_eq!(
            unknown_id_text("y", &three),
            "unknown variant `y`, expected one of `claude`, `codex`, `x`"
        );
        assert_eq!(
            unknown_id_text("y", &three[..1]),
            "unknown variant `y`, expected `claude`"
        );
    }
}
