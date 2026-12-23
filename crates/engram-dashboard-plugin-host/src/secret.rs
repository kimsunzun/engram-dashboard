//! The secret rule on the host side (ADR-0438 decision 4): a guest never sees a bearer token. Guest inputs are built
//! from data taken before token injection, and before a guest call the adapter checks every string it sends into the
//! guest against the live bearer values ([`LiveBearers`]) and refuses the call when one appears — a live ACP payload a chat
//! link hands its guest (a permission request, a usage `_meta`) included (ADR-0475 decision 3); the imports (`env-var`,
//! `env-vars`, `read-file`, `list-dir`, `log`) withhold what holds one. A launch's token reaches the child only through
//! the host's substitution of the per-launch placeholders after the guest answered (`agent_impl`) — a chat adapter's
//! command line, which carries none, and its env values but the host's own `ENGRAM_TOKEN` are refused when they hold a live
//! bearer all the same.
//!
//! **Fail-closed**: until the daemon hands the registry its bearer source ([`crate::HarnessRegistry::set_live_bearers`])
//! there is nothing to check against, so the adapter refuses every guest call it checks — a settings call that sends only
//! a mode included — and the imports withhold every value.
//!
//! **Limit**: the check finds a token's exact text — and, where a split is likely by accident, a `read-file` text with its
//! NUL bytes removed and the probe's stdout lines joined. It catches accidental leaks, not a token encoded, split or
//! transformed on purpose by whatever wrote the text.
// ADR-0438

use std::sync::{Arc, OnceLock};

use engram_dashboard_agent::backend::HarnessCallError;
use engram_dashboard_agent_harness_api as api;

/// The daemon's live bearer tokens, asked without handing them out.
pub trait LiveBearers: Send + Sync {
    /// Whether `text` holds a bearer token that is live now. An implementation never logs or returns the token.
    fn appears_in(&self, text: &str) -> bool;
}

/// The registry's one slot for the daemon's [`LiveBearers`], shared by every plugin harness and every plugin's imports.
#[derive(Default)]
pub(crate) struct BearerSlot(OnceLock<Arc<dyn LiveBearers>>);

impl BearerSlot {
    /// The first call wins (`false` = one was already set).
    pub(crate) fn set(&self, bearers: Arc<dyn LiveBearers>) -> bool {
        self.0.set(bearers).is_ok()
    }

    /// Whether an import may hand `value` to the guest: `Err` = withheld, with the reason (never the token) — it holds a
    ///   live bearer, or no source is set (nothing to check against, fail-closed).
    pub(crate) fn admits(&self, value: &str) -> Result<(), &'static str> {
        match self.0.get() {
            None => Err("withheld: no live-bearer check is wired yet (secret rule)"),
            Some(bearers) if bearers.appears_in(value) => {
                Err("withheld: it holds a live bearer token (secret rule)")
            }
            Some(_) => Ok(()),
        }
    }

    /// A slot whose source knows no live token — for tests of code that needs the check wired.
    #[cfg(test)]
    pub(crate) fn none_live() -> Arc<Self> {
        struct NoneLive;
        impl LiveBearers for NoneLive {
            fn appears_in(&self, _: &str) -> bool {
                false
            }
        }
        let slot = Self::default();
        slot.set(Arc::new(NoneLive));
        Arc::new(slot)
    }

    /// Refuses a guest call whose inputs hold a live bearer, or any call while no bearer source is set. The reason names
    ///   the call, never the token.
    pub(crate) fn check(
        &self,
        call: &str,
        inputs: &[&dyn GuestBound],
    ) -> Result<(), HarnessCallError> {
        if self.holds_live(call, inputs)? {
            tracing::warn!(
                call,
                "guest call refused: an input holds a live bearer token (secret rule)"
            );
            return Err(HarnessCallError::Unavailable(format!(
                "{call}: an input holds a live bearer token, so the guest call is refused (secret rule)"
            )));
        }
        Ok(())
    }

    /// Refuses a chat adapter's command line (program and args) that holds a live bearer — any process can read a command
    ///   line (ADR-0475 decision 4) — or any command line while no bearer source is set. The reason names the call, never the
    ///   token.
    pub(crate) fn check_command_line(
        &self,
        call: &str,
        items: &[&dyn GuestBound],
    ) -> Result<(), HarnessCallError> {
        if self.holds_live(call, items)? {
            tracing::warn!(
                call,
                "launch refused: its command line holds a live bearer token (secret rule)"
            );
            return Err(HarnessCallError::Refused(format!(
                "{call}: the command line holds a live bearer token, so the launch is refused (secret rule)"
            )));
        }
        Ok(())
    }

    /// Refuses a chat adapter's env when an entry holds a live bearer (ADR-0475 decision 4) — the caller leaves out the host's
    ///   own token entry. The reason names the key of a value that holds one, never the value, and no key at all when the key
    ///   holds one.
    pub(crate) fn check_launch_env<'a>(
        &self,
        call: &str,
        env: impl IntoIterator<Item = &'a (String, String)>,
    ) -> Result<(), HarnessCallError> {
        for (key, value) in env {
            if self.holds_live(call, &[key as &dyn GuestBound])? {
                tracing::warn!(
                    call,
                    "launch refused: an environment entry holds a live bearer token (secret rule)"
                );
                return Err(HarnessCallError::Refused(format!(
                    "{call}: an environment entry holds a live bearer token, so the launch is refused (secret rule)"
                )));
            }
            if self.holds_live(call, &[value as &dyn GuestBound])? {
                tracing::warn!(
                    call,
                    key = %key.escape_debug(),
                    "launch refused: an env value holds a live bearer token (secret rule)"
                );
                return Err(HarnessCallError::Refused(format!(
                    "{call}: the env value of {key:?} holds a live bearer token, so the launch is refused (secret rule)"
                )));
            }
        }
        Ok(())
    }

    /// Whether one of `inputs`' strings holds a live bearer; `Err` = no bearer source is set (nothing to check against).
    fn holds_live(&self, call: &str, inputs: &[&dyn GuestBound]) -> Result<bool, HarnessCallError> {
        let Some(bearers) = self.0.get() else {
            return Err(HarnessCallError::Unavailable(format!(
                "{call}: no live-bearer check is wired, so the call is refused (secret rule)"
            )));
        };
        Ok(inputs
            .iter()
            .any(|input| input.any_str(&mut |text| bearers.appears_in(text))))
    }
}

/// A value sent into the guest: `any_str` = whether `hit` holds for one of its strings. Every string field counts — a
///   record added to a guest input needs its impl here, or that input does not compile.
pub(crate) trait GuestBound {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool;
}

impl GuestBound for String {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        hit(self)
    }
}

impl GuestBound for &str {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        hit(self)
    }
}

impl<T: GuestBound> GuestBound for Option<T> {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        self.as_ref().is_some_and(|value| value.any_str(hit))
    }
}

impl<T: GuestBound> GuestBound for Vec<T> {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        self.iter().any(|value| value.any_str(hit))
    }
}

impl<A: GuestBound, B: GuestBound> GuestBound for (A, B) {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        self.0.any_str(hit) || self.1.any_str(hit)
    }
}

impl<A: GuestBound, B: GuestBound> GuestBound for Result<A, B> {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        match self {
            Ok(value) => value.any_str(hit),
            Err(value) => value.any_str(hit),
        }
    }
}

/// `bound!(Record { string fields … } no_str { other fields … })` — every field of the record is named, so a field added to
///   it fails to compile here instead of going unchecked; the `no_str` fields hold no string (numbers, flags, enums of
///   unit cases).
macro_rules! bound {
    ($ty:path { $($field:ident),* $(,)? } $(no_str { $($other:ident),* $(,)? })?) => {
        impl GuestBound for $ty {
            fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
                let $ty { $($field,)* $($($other: _,)*)? } = self;
                false $(|| $field.any_str(hit))*
            }
        }
    };
}

bound!(api::LaunchReq {
    agent_id,
    cwd,
    session,
    profile_env,
    extra_args,
    user_cli_path,
    kit,
    mail,
    adapter,
    resolved_cli
} no_str { epoch, mode });
bound!(api::AdapterRef { node, script });
bound!(api::LaunchKit {
    plan,
    volatile_dir,
    instructions_file,
    instructions_text,
    skills,
    instructions_hash,
    last_applied_instructions_hash,
});
bound!(api::LaunchPlan {
    instructions,
    skills,
    raw_settings,
    hooks,
    notices,
    folders,
    extra_skill_roots
} no_str { include_priming, real });
bound!(api::SourceRef { path, file });
bound!(api::SkillRef { name, dir });
bound!(api::RawSetting {
    preset,
    source,
    value_json
} no_str { line });
bound!(api::HookRef {
    path,
    dir,
    definition_json
});
bound!(api::Reason { code, args_json } no_str { line });
bound!(api::MailAttachment {
    url,
    mcp_config_file,
    token_placeholder,
    token_env_placeholder,
    grants,
    cli_exe
} no_str { cli_mail_allowed });
bound!(api::McpTool { server, tool });
bound!(api::Artifacts {
    args,
    instructions_file,
    skill_roots,
    settings_file,
    add_dirs,
    env,
    config_args,
    hook_args,
    hook_config_json,
    hook_trust,
    instructions_override,
    instructions_text,
} no_str { real, instructions_changed });
bound!(api::HookTrust { key, hash, from });
bound!(api::FolderListing { entries, texts });
bound!(api::FileText { path, text });
bound!(api::CommandLine {
    cwd,
    extra_args,
    config_args,
    config_origins,
    hooks,
    instructions
} no_str { mode });
bound!(api::ConfigOrigin { source } no_str { line });
bound!(api::NativePlaces {
    home,
    cwd,
    profile_env
});
bound!(api::PermissionReq {
    tool_call_json,
    options
});
bound!(api::PermissionOption {
    option_id,
    name,
    kind
});
bound!(api::ProbeReq { resolved_cli });
bound!(api::ProbeOutput {
    stdout_lines,
    write_error,
    read_error
} no_str { exit, timed_out_step, eof_step, stderr_lines });

impl GuestBound for api::SessionRef {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        match self {
            api::SessionRef::Fresh => false,
            api::SessionRef::Assigned(id) | api::SessionRef::Resume(id) => hit(id),
        }
    }
}

impl GuestBound for api::ToolGrant {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        match self {
            api::ToolGrant::Mcp(tool) => tool.any_str(hit),
            api::ToolGrant::Cli(name) => hit(name),
        }
    }
}

impl GuestBound for api::FolderEntry {
    fn any_str(&self, hit: &mut dyn FnMut(&str) -> bool) -> bool {
        match self {
            api::FolderEntry::File(path) | api::FolderEntry::UnenteredLink(path) => hit(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Live(&'static str);

    impl LiveBearers for Live {
        fn appears_in(&self, text: &str) -> bool {
            text.contains(self.0)
        }
    }

    fn slot(token: &'static str) -> BearerSlot {
        let slot = BearerSlot::default();
        assert!(slot.set(Arc::new(Live(token))));
        slot
    }

    #[test]
    fn without_a_bearer_source_every_call_is_refused_and_imports_withhold_everything() {
        let slot = BearerSlot::default();
        let error = slot.check("settings-loads", &[]).unwrap_err();
        assert!(
            matches!(error, HarnessCallError::Unavailable(_)),
            "{error:?}"
        );
        assert!(slot.admits("anything").is_err());
        assert!(BearerSlot::none_live().admits("anything").is_ok());
    }

    #[test]
    fn a_live_token_in_any_nested_string_refuses_the_call_without_naming_the_token() {
        let slot = slot("tok-live-1");
        let listing = api::FolderListing {
            entries: vec![api::FolderEntry::File("a.md".into())],
            texts: vec![api::FileText {
                path: "a.md".into(),
                text: Err("read failed near tok-live-1".into()),
            }],
        };
        let error = slot
            .check("settings-folder-load-set", &[&listing])
            .unwrap_err();
        assert!(!error.reason().contains("tok-live-1"), "{error}");
        let clean = api::FolderListing {
            entries: listing.entries.clone(),
            texts: Vec::new(),
        };
        assert_eq!(slot.check("settings-folder-load-set", &[&clean]), Ok(()));
        assert!(slot.admits("x tok-live-1 y").is_err());
        assert!(slot.admits("x").is_ok());
    }

    #[test]
    fn grants_and_session_ids_are_checked_too() {
        let slot = slot("tok-live-2");
        assert!(slot
            .check("c", &[&api::SessionRef::Resume("tok-live-2".into())])
            .is_err());
        assert!(slot
            .check(
                "c",
                &[&vec![api::ToolGrant::Mcp(api::McpTool {
                    server: "s".into(),
                    tool: "tok-live-2".into(),
                })]]
            )
            .is_err());
        assert!(slot.check("c", &[&api::SessionRef::Fresh]).is_ok());
    }
}
