//! Source shared by the test plugins. A plugin's `lib.rs` takes it in with
//! `#[macro_use] #[path = "../../common.rs"] mod common;` and invokes [`cheap_exports!`] inside its
//! `AgentHarnessPlugin` impl, writing `overrides` and `resume_failure_kind` itself.

#[allow(unused_imports)]
pub use engram_dashboard_agent_harness_api::guest::bindings::engram::agent_harness::{host, types};

/// Every export but `overrides` and `resume_failure_kind`, each answering with the cheapest valid value. The host
/// never calls them: no test plugin lists them in `overrides`.
macro_rules! cheap_exports {
    () => {
        fn materialize(
            _harness: String,
            _req: $crate::common::types::LaunchReq,
        ) -> Result<$crate::common::types::Materialized, String> {
            Err(String::from("not overridden"))
        }

        fn terminal_launch(
            _harness: String,
            _req: $crate::common::types::LaunchReq,
            _artifacts: $crate::common::types::Artifacts,
        ) -> Result<$crate::common::types::LaunchSpec, String> {
            Err(String::from("not overridden"))
        }

        fn chat_launch(
            _harness: String,
            _req: $crate::common::types::LaunchReq,
            _artifacts: $crate::common::types::Artifacts,
        ) -> Result<$crate::common::types::ChatSpec, String> {
            Err(String::from("not overridden"))
        }

        fn permission_answer(
            _harness: String,
            _req: $crate::common::types::PermissionReq,
        ) -> Option<String> {
            None
        }

        fn usage_probe_spec(
            _harness: String,
            _req: $crate::common::types::ProbeReq,
        ) -> Option<$crate::common::types::ProbeSpec> {
            None
        }

        fn usage_parse(
            _harness: String,
            _output: $crate::common::types::ProbeOutput,
        ) -> Result<$crate::common::types::UsageObservation, $crate::common::types::ProbeError> {
            Err($crate::common::types::ProbeError {
                kind: $crate::common::types::ProbeErrorKind::Unsupported,
                detail: None,
            })
        }

        fn usage_from_meta(
            _harness: String,
            _meta_json: String,
            _profile_env: Vec<(String, String)>,
        ) -> Option<$crate::common::types::UsageObservation> {
            None
        }

        fn settings_loads(
            _harness: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> $crate::common::types::ModeLoads {
            $crate::common::types::ModeLoads {
                instructions: $crate::common::types::InstructionLoad::BuiltinPrimingOnly,
                skills: false,
                hooks: false,
            }
        }

        fn settings_accepts_skill_name(
            _harness: String,
            _name: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> bool {
            true
        }

        fn settings_folder_entry_blocks(_harness: String, _folder: String) -> bool {
            false
        }

        fn settings_working_folder_blocks(
            _harness: String,
            _cwd: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> Option<$crate::common::types::Reason> {
            None
        }

        fn settings_notice_codes(
            _harness: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> $crate::common::types::NoticeCodes {
            $crate::common::types::NoticeCodes {
                omitted: None,
                folder_omitted: None,
                same_name: None,
                hooks_omitted: None,
            }
        }

        fn settings_folder_listing_at_launch(
            _harness: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> bool {
            false
        }

        fn settings_folder_load_set(
            _harness: String,
            _folder: $crate::common::types::FolderListing,
            _mode: $crate::common::types::LaunchMode,
        ) -> $crate::common::types::FolderLoadSet {
            $crate::common::empty_load_set()
        }

        fn settings_skill_format(
            _harness: String,
            _file_name: String,
            _folder_name: String,
            _text: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> $crate::common::types::SkillFormat {
            $crate::common::types::SkillFormat::NotChecked
        }

        fn settings_command_line_args(
            _harness: String,
            _raw_json: String,
        ) -> Result<Vec<String>, $crate::common::types::Reason> {
            Ok(Vec::new())
        }

        fn settings_command_line_fits(
            _harness: String,
            _line: $crate::common::types::CommandLine,
        ) -> Result<Vec<$crate::common::types::Reason>, $crate::common::types::Reason> {
            Ok(Vec::new())
        }

        fn settings_instructions_append(
            _harness: String,
            _mode: $crate::common::types::LaunchMode,
        ) -> bool {
            true
        }

        fn settings_native_skill_roots(
            _harness: String,
            _places: $crate::common::types::NativePlaces,
            _mode: $crate::common::types::LaunchMode,
        ) -> $crate::common::types::NativeSkillRoots {
            $crate::common::types::NativeSkillRoots {
                fixed: Vec::new(),
                per_folder: Vec::new(),
                project_markers: Vec::new(),
            }
        }

        fn settings_root_skills(
            _harness: String,
            _root: $crate::common::types::FolderListing,
        ) -> $crate::common::types::FolderLoadSet {
            $crate::common::empty_load_set()
        }
    };
}

pub fn empty_load_set() -> types::FolderLoadSet {
    types::FolderLoadSet {
        loads: Vec::new(),
        unsure: Vec::new(),
        malformed: Vec::new(),
        skill_names: Vec::new(),
        omitted: Vec::new(),
        carried: Vec::new(),
    }
}
