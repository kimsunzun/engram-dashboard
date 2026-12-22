//! `PluginHarness` — the one host-side harness: every function has a default built from the manifest, and a call goes to
//! the guest only for the (harness id, function) pairs the guest listed in `overrides()` (ADR-0438 decision 1). Here each
//! export is a raw guest call (`guest_*`) that answers `None` when the guest does not answer that pair; the agent crate's
//! `AgentHarness` over these calls — the manifest defaults, the conversions and the secret rule — is `agent_impl`.
//!
//! **The raw calls are crate-private**: they send their inputs unchecked, so every outside caller goes through
//! `AgentHarness`, which runs the secret check first (`secret`). The one exception is a test-support seam.
// ADR-0438
// ADR-0439

use std::sync::Arc;
use std::time::Instant;

use engram_dashboard_agent_harness_api as api;

use crate::manifest::HarnessManifest;
use crate::runtime::{CallError, PluginShared, PluginState};
use crate::secret::BearerSlot;

/// One harness of a plugin. Cheap to clone and owned, so a caller holds it with no registry lock while it waits on the
/// plugin thread (ADR-0439 decision 3).
#[derive(Clone)]
pub struct PluginHarness {
    manifest: HarnessManifest,
    plugin_id: String,
    shared: Arc<PluginShared>,
    /// The registry's live-bearer source, which the adapter checks guest inputs against (`secret`).
    bearers: Arc<BearerSlot>,
}

/// The answer of one export: `None` = the guest does not answer this pair (the manifest default applies); `Some(Err)` =
/// the guest should answer but did not (loading, disabled, busy, late or trapped).
pub type GuestAnswer<T> = Option<Result<T, CallError>>;

macro_rules! guest_call {
    ($self:ident, $function:literal, $deadline:ident, |$harness:ident, $store:ident, $id:ident| $call:expr) => {{
        if !$self.overrides($function) {
            return None;
        }
        let $id = $self.manifest.id.clone();
        Some($self.shared.call($deadline, move |$harness, $store| $call))
    }};
}

impl PluginHarness {
    pub(crate) fn new(
        manifest: HarnessManifest,
        plugin_id: String,
        shared: Arc<PluginShared>,
        bearers: Arc<BearerSlot>,
    ) -> Self {
        Self {
            manifest,
            plugin_id,
            shared,
            bearers,
        }
    }

    pub(crate) fn bearers(&self) -> &BearerSlot {
        &self.bearers
    }

    /// Test seam: the fuel the plugin's last guest call that returned used, out of [`crate::FUEL_PER_CALL`].
    #[cfg(feature = "test-support")]
    pub fn last_fuel_used(&self) -> u64 {
        self.shared.last_fuel_used()
    }

    /// Test seam: the plugin's store size after its last guest call that returned ([`crate::StoreUse`]).
    #[cfg(feature = "test-support")]
    pub fn last_store_use(&self) -> crate::StoreUse {
        self.shared.last_store_use()
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn manifest(&self) -> &HarnessManifest {
        &self.manifest
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    /// The plugin's state, which is this harness's state.
    pub fn state(&self) -> PluginState {
        self.shared.state()
    }

    /// Whether the guest answers `function` (an export name as written in the WIT) for this harness. While the module's
    /// pairs are not known (loading, or a load that failed) every pair counts as answered, so a call fails with the
    /// plugin's state instead of silently taking a manifest default (fail-closed, ADR-0438 decision 5).
    pub fn overrides(&self, function: &str) -> bool {
        match self.shared.overrides.get() {
            Some(pairs) => pairs.contains(&(self.manifest.id.clone(), function.to_owned())),
            None => true,
        }
    }

    /// The pairs of this harness the guest answers, by export name.
    pub fn overridden_functions(&self) -> Vec<String> {
        self.shared
            .overrides
            .get()
            .map(|pairs| {
                pairs
                    .iter()
                    .filter(|(harness, _)| *harness == self.manifest.id)
                    .map(|(_, function)| function.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn guest_materialize(
        &self,
        req: api::LaunchReq,
        deadline: Instant,
    ) -> GuestAnswer<Result<api::Materialized, String>> {
        guest_call!(self, "materialize", deadline, |h, store, id| {
            Ok(h.call_materialize(store, &id, &req.into())?.map(Into::into))
        })
    }

    pub(crate) fn guest_terminal_launch(
        &self,
        req: api::LaunchReq,
        artifacts: api::Artifacts,
        deadline: Instant,
    ) -> GuestAnswer<Result<api::LaunchSpec, String>> {
        guest_call!(self, "terminal-launch", deadline, |h, store, id| {
            Ok(
                h.call_terminal_launch(store, &id, &req.into(), &artifacts.into())?
                    .map(Into::into),
            )
        })
    }

    pub(crate) fn guest_chat_launch(
        &self,
        req: api::LaunchReq,
        artifacts: api::Artifacts,
        deadline: Instant,
    ) -> GuestAnswer<Result<api::ChatSpec, String>> {
        guest_call!(self, "chat-launch", deadline, |h, store, id| {
            Ok(
                h.call_chat_launch(store, &id, &req.into(), &artifacts.into())?
                    .map(Into::into),
            )
        })
    }

    pub(crate) fn guest_permission_answer(
        &self,
        req: api::PermissionReq,
        deadline: Instant,
    ) -> GuestAnswer<Option<String>> {
        guest_call!(self, "permission-answer", deadline, |h, store, id| {
            h.call_permission_answer(store, &id, &req.into())
        })
    }

    pub(crate) fn guest_usage_from_meta(
        &self,
        meta_json: String,
        profile_env: api::EnvList,
        deadline: Instant,
    ) -> GuestAnswer<Option<api::UsageObservation>> {
        guest_call!(self, "usage-from-meta", deadline, |h, store, id| {
            Ok(
                h.call_usage_from_meta(store, &id, &meta_json, &profile_env)?
                    .map(Into::into),
            )
        })
    }

    /// Test seam: the raw `resume-failure-kind` call without the adapter's secret check — the registry tests drive a test
    ///   guest's modes through it.
    #[cfg(feature = "test-support")]
    pub fn raw_resume_failure_kind(
        &self,
        evidence: String,
        deadline: Instant,
    ) -> GuestAnswer<Option<String>> {
        self.guest_resume_failure_kind(evidence, deadline)
    }

    /// Test seam: the raw `usage-parse` call without the adapter's secret check — the built-in plugin's fuel tests feed it
    ///   a full-size probe output.
    #[cfg(feature = "test-support")]
    pub fn raw_usage_parse(
        &self,
        output: api::ProbeOutput,
        deadline: Instant,
    ) -> GuestAnswer<Result<api::UsageObservation, api::ProbeError>> {
        self.guest_usage_parse(output, deadline)
    }

    pub(crate) fn guest_resume_failure_kind(
        &self,
        evidence: String,
        deadline: Instant,
    ) -> GuestAnswer<Option<String>> {
        guest_call!(self, "resume-failure-kind", deadline, |h, store, id| {
            h.call_resume_failure_kind(store, &id, &evidence)
        })
    }

    pub(crate) fn guest_usage_probe_spec(
        &self,
        req: api::ProbeReq,
        deadline: Instant,
    ) -> GuestAnswer<Option<api::ProbeSpec>> {
        guest_call!(self, "usage-probe-spec", deadline, |h, store, id| {
            Ok(h.call_usage_probe_spec(store, &id, &req.into())?
                .map(Into::into))
        })
    }

    pub(crate) fn guest_usage_parse(
        &self,
        output: api::ProbeOutput,
        deadline: Instant,
    ) -> GuestAnswer<Result<api::UsageObservation, api::ProbeError>> {
        guest_call!(self, "usage-parse", deadline, |h, store, id| {
            Ok(h.call_usage_parse(store, &id, &output.into())?
                .map(Into::into)
                .map_err(Into::into))
        })
    }

    pub(crate) fn guest_settings_loads(
        &self,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<api::ModeLoads> {
        guest_call!(self, "settings-loads", deadline, |h, store, id| {
            Ok(h.call_settings_loads(store, &id, mode.into())?.into())
        })
    }

    pub(crate) fn guest_settings_accepts_skill_name(
        &self,
        name: String,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<bool> {
        guest_call!(
            self,
            "settings-accepts-skill-name",
            deadline,
            |h, store, id| { h.call_settings_accepts_skill_name(store, &id, &name, mode.into()) }
        )
    }

    pub(crate) fn guest_settings_folder_entry_blocks(
        &self,
        folder: String,
        deadline: Instant,
    ) -> GuestAnswer<bool> {
        guest_call!(
            self,
            "settings-folder-entry-blocks",
            deadline,
            |h, store, id| { h.call_settings_folder_entry_blocks(store, &id, &folder) }
        )
    }

    pub(crate) fn guest_settings_working_folder_blocks(
        &self,
        cwd: String,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<Option<api::Reason>> {
        guest_call!(
            self,
            "settings-working-folder-blocks",
            deadline,
            |h, store, id| {
                Ok(
                    h.call_settings_working_folder_blocks(store, &id, &cwd, mode.into())?
                        .map(Into::into),
                )
            }
        )
    }

    pub(crate) fn guest_settings_notice_codes(
        &self,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<api::NoticeCodes> {
        guest_call!(self, "settings-notice-codes", deadline, |h, store, id| {
            Ok(h.call_settings_notice_codes(store, &id, mode.into())?
                .into())
        })
    }

    pub(crate) fn guest_settings_folder_listing_at_launch(
        &self,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<bool> {
        guest_call!(
            self,
            "settings-folder-listing-at-launch",
            deadline,
            |h, store, id| { h.call_settings_folder_listing_at_launch(store, &id, mode.into()) }
        )
    }

    pub(crate) fn guest_settings_folder_load_set(
        &self,
        folder: api::FolderListing,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<api::FolderLoadSet> {
        guest_call!(
            self,
            "settings-folder-load-set",
            deadline,
            |h, store, id| {
                Ok(
                    h.call_settings_folder_load_set(store, &id, &folder.into(), mode.into())?
                        .into(),
                )
            }
        )
    }

    pub(crate) fn guest_settings_skill_format(
        &self,
        file_name: String,
        folder_name: String,
        text: String,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<api::SkillFormat> {
        guest_call!(self, "settings-skill-format", deadline, |h, store, id| {
            Ok(h.call_settings_skill_format(
                store,
                &id,
                &file_name,
                &folder_name,
                &text,
                mode.into(),
            )?
            .into())
        })
    }

    pub(crate) fn guest_settings_command_line_args(
        &self,
        raw_json: String,
        deadline: Instant,
    ) -> GuestAnswer<Result<Vec<String>, api::Reason>> {
        guest_call!(
            self,
            "settings-command-line-args",
            deadline,
            |h, store, id| {
                Ok(h.call_settings_command_line_args(store, &id, &raw_json)?
                    .map_err(Into::into))
            }
        )
    }

    pub(crate) fn guest_settings_command_line_fits(
        &self,
        line: api::CommandLine,
        deadline: Instant,
    ) -> GuestAnswer<Result<Vec<api::Reason>, api::Reason>> {
        guest_call!(
            self,
            "settings-command-line-fits",
            deadline,
            |h, store, id| {
                Ok(h.call_settings_command_line_fits(store, &id, &line.into())?
                    .map(|notices| notices.into_iter().map(Into::into).collect())
                    .map_err(Into::into))
            }
        )
    }

    pub(crate) fn guest_settings_instructions_append(
        &self,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<bool> {
        guest_call!(
            self,
            "settings-instructions-append",
            deadline,
            |h, store, id| { h.call_settings_instructions_append(store, &id, mode.into()) }
        )
    }

    pub(crate) fn guest_settings_native_skill_roots(
        &self,
        places: api::NativePlaces,
        mode: api::LaunchMode,
        deadline: Instant,
    ) -> GuestAnswer<api::NativeSkillRoots> {
        guest_call!(
            self,
            "settings-native-skill-roots",
            deadline,
            |h, store, id| {
                Ok(
                    h.call_settings_native_skill_roots(store, &id, &places.into(), mode.into())?
                        .into(),
                )
            }
        )
    }

    pub(crate) fn guest_settings_root_skills(
        &self,
        root: api::FolderListing,
        deadline: Instant,
    ) -> GuestAnswer<api::FolderLoadSet> {
        guest_call!(self, "settings-root-skills", deadline, |h, store, id| {
            Ok(h.call_settings_root_skills(store, &id, &root.into())?
                .into())
        })
    }
}
