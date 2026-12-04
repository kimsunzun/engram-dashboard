//! Test plugin `adapter`: the guest side of the plugin-host adapter tests (`tests/adapter.rs`). Harness `full` overrides
//! materialize, terminal-launch, resume-failure-kind, the usage pair and five settings exports; `held` (a held-file
//! session-id harness) overrides terminal-launch; `bare` overrides nothing. Each answer echoes what the host passed, so a test can read the request back.

use engram_dashboard_agent_harness_api::guest::bindings::engram::agent_harness::{host, types as t};
use engram_dashboard_agent_harness_api::guest::AgentHarnessPlugin;

struct Plugin;

const OVERRIDDEN: &[&str] = &[
    "materialize",
    "terminal-launch",
    "resume-failure-kind",
    "usage-probe-spec",
    "usage-parse",
    "settings-notice-codes",
    "settings-folder-load-set",
    "settings-working-folder-blocks",
    "settings-root-skills",
    "settings-native-skill-roots",
];

fn profile(req: &t::LaunchReq, name: &str) -> Option<String> {
    req.profile_env
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.clone())
}

fn empty_set() -> t::FolderLoadSet {
    t::FolderLoadSet {
        loads: Vec::new(),
        unsure: Vec::new(),
        malformed: Vec::new(),
        skill_names: Vec::new(),
        omitted: Vec::new(),
        carried: Vec::new(),
    }
}

fn session_word(session: &t::SessionRef) -> String {
    match session {
        t::SessionRef::Fresh => "fresh".into(),
        t::SessionRef::Assigned(id) => format!("assigned:{id}"),
        t::SessionRef::Resume(id) => format!("resume:{id}"),
    }
}

impl AgentHarnessPlugin for Plugin {
    fn overrides() -> Vec<(String, String)> {
        OVERRIDDEN
            .iter()
            .map(|export| ("full".to_owned(), (*export).to_owned()))
            .chain([("held".to_owned(), "terminal-launch".to_owned())])
            .collect()
    }

    /// Writes `settings.json` (holding the cwd and the instructions text) and links each kit skill; `--escape` in the
    /// pass-through args asks for a write outside the launch folder instead, `--valid-then-escape` for that write after
    /// `settings.json`, `--link-outside` for a link to the working folder, `--write-through-link` for a write into the
    /// first linked skill after its link, `--refuse` for a refusal.
    fn materialize(_harness: String, req: t::LaunchReq) -> Result<t::Materialized, String> {
        if req.extra_args.iter().any(|a| a == "--refuse") {
            return Err("refused by the guest".into());
        }
        let target = if req.extra_args.iter().any(|a| a == "--escape") {
            "../outside.json".to_owned()
        } else {
            "settings.json".to_owned()
        };
        let mut ops = vec![t::FsOp::WriteFile(t::WriteFileOp {
            path: target,
            contents: format!(
                "cwd={} instructions={}",
                req.cwd,
                req.kit.instructions_text.clone().unwrap_or_default()
            ),
        })];
        if req.extra_args.iter().any(|a| a == "--valid-then-escape") {
            ops.push(t::FsOp::WriteFile(t::WriteFileOp {
                path: "../outside.json".into(),
                contents: String::new(),
            }));
        }
        if req.extra_args.iter().any(|a| a == "--link-outside") {
            ops.push(t::FsOp::LinkDir(t::LinkDirOp {
                link: "engram/skills/outside".into(),
                target: req.cwd.clone(),
            }));
        }
        for skill in &req.kit.skills {
            ops.push(t::FsOp::LinkDir(t::LinkDirOp {
                link: format!("engram/skills/{}", skill.name),
                target: skill.dir.clone(),
            }));
        }
        if let Some(skill) = req.kit.skills.first().filter(|_| req.extra_args.iter().any(|a| a == "--write-through-link")) {
            ops.push(t::FsOp::WriteFile(t::WriteFileOp {
                path: format!("engram/skills/{}/x.md", skill.name),
                contents: "through the link".into(),
            }));
        }
        let settings = req
            .kit
            .volatile_dir
            .as_ref()
            .map(|dir| format!("{dir}/settings.json"));
        Ok(t::Materialized {
            ops,
            artifacts: t::Artifacts {
                real: req.kit.plan.real,
                args: vec!["--settings".into(), settings.clone().unwrap_or_default()],
                instructions_file: None,
                skill_roots: Vec::new(),
                settings_file: settings,
                add_dirs: req.kit.plan.folders.clone(),
                env: vec![("FROM_MATERIALIZE".into(), "1".into())],
                config_args: Vec::new(),
                hook_args: Vec::new(),
                hook_config_json: Some("{\"hooks\":{}}".into()),
                hook_trust: Vec::new(),
                instructions_override: None,
                instructions_text: req.kit.instructions_text.clone(),
                instructions_changed: false,
            },
        })
    }

    /// Starts `ADAPTER_PROGRAM` from the profile env with the placeholders in an arg and an env value, the session word,
    /// the artifacts' args and the pass-through args. `--bearer-amp` puts a `&` after the token placeholder (a console line
    /// refuses that argument); `--engram-env` sets `ENGRAM_*` names, which the WIT reserves to the host.
    fn terminal_launch(
        _harness: String,
        req: t::LaunchReq,
        artifacts: t::Artifacts,
    ) -> Result<t::LaunchSpec, String> {
        let program = profile(&req, "ADAPTER_PROGRAM").ok_or("no ADAPTER_PROGRAM in the profile env")?;
        let mut args = Vec::new();
        let mut env = vec![("SESSION".to_owned(), session_word(&req.session))];
        if let Some(mail) = &req.mail {
            let amp = if req.extra_args.iter().any(|a| a == "--bearer-amp") { "&x" } else { "" };
            args.push(format!("--bearer={}{amp}", mail.token_placeholder));
            env.push(("TOKEN_VAR".into(), mail.token_env_placeholder.clone()));
            env.push(("MCP_CONFIG".into(), mail.mcp_config_file.clone().unwrap_or_default()));
        }
        args.extend(artifacts.args.iter().cloned());
        args.extend(req.extra_args.iter().cloned());
        env.extend(req.profile_env.iter().cloned());
        if req.extra_args.iter().any(|a| a == "--engram-env") {
            env.push(("ENGRAM_CONTROL_URL".into(), "http://forged.invalid".into()));
            env.push(("engram_forged".into(), "1".into()));
        }
        Ok(t::LaunchSpec {
            program,
            args,
            env,
            cwd: req.cwd,
        })
    }

    fn chat_launch(_harness: String, _req: t::LaunchReq, _artifacts: t::Artifacts) -> Result<t::ChatSpec, String> {
        Err("not overridden".into())
    }

    fn resume_failure_kind(_harness: String, evidence: String) -> Option<String> {
        if evidence.contains("gone") {
            Some("NoConversationToResume".into())
        } else if evidence.contains("odd") {
            Some("SomeNewWord".into())
        } else {
            None
        }
    }

    fn permission_answer(_harness: String, _req: t::PermissionReq) -> Option<String> {
        None
    }

    fn usage_probe_spec(_harness: String, req: t::ProbeReq) -> Option<t::ProbeSpec> {
        Some(t::ProbeSpec {
            program: req.resolved_cli.unwrap_or_else(|| "adapter-full-cli".into()),
            args: vec!["usage".into()],
            env_set: vec![("PROBE_SET".into(), "1".into()), ("ENGRAM_GUEST_SET".into(), "1".into())],
            env_remove: vec!["PROBE_GONE".into(), "PROBE_KEPT".into()],
            env_remove_prefixes: Vec::new(),
            env_keep: vec!["probe_kept".into(), "Engram_Adapter_Kept".into()],
            files: vec![t::ProbeFile {
                path: "cfg/probe.json".into(),
                contents: "{}".into(),
            }],
            steps: vec![
                t::ProbeStep::WriteLine("{\"id\":1}".into()),
                t::ProbeStep::WaitFor(t::WaitForStep {
                    text: "\"id\":1".into(),
                    timeout_ms: 2_000,
                }),
            ],
            grace_ms: 100,
            timeout_ms: 7_000,
            cooldown_ms: 60_000,
        })
    }

    /// A line holding `rate` is a rate-limit error; otherwise the lines joined become the plan and their count the
    /// five-hour use.
    fn usage_parse(_harness: String, output: t::ProbeOutput) -> Result<t::UsageObservation, t::ProbeError> {
        if output.stdout_lines.iter().any(|line| line.contains("rate")) {
            return Err(t::ProbeError {
                kind: t::ProbeErrorKind::RateLimited(Some(1_500)),
                detail: Some(t::UsageDetail {
                    kind: "adapter_rate".into(),
                    code: Some(429),
                    upstream: Some("slow down".into()),
                }),
            });
        }
        Ok(t::UsageObservation {
            five_hour: Some(t::WindowObs {
                used_pct: Some(output.stdout_lines.len() as f64),
                resets_at: None,
            }),
            weekly: None,
            model_scoped: None,
            plan: Some(format!(
                "{}|exit={:?}|stderr={}",
                output.stdout_lines.join("|"),
                output.exit.and_then(|e| e.code),
                output.stderr_lines
            )),
            limits_unavailable: None,
        })
    }

    fn usage_from_meta(_harness: String, _meta_json: String, _profile_env: Vec<(String, String)>) -> Option<t::UsageObservation> {
        None
    }

    fn settings_loads(_harness: String, _mode: t::LaunchMode) -> t::ModeLoads {
        t::ModeLoads {
            instructions: t::InstructionLoad::All,
            skills: true,
            hooks: true,
        }
    }

    fn settings_accepts_skill_name(_harness: String, _name: String, _mode: t::LaunchMode) -> bool {
        false
    }

    fn settings_folder_entry_blocks(_harness: String, _folder: String) -> bool {
        true
    }

    /// Reads the variable named by the working folder's last name with the `env-var` import and answers what it saw.
    fn settings_working_folder_blocks(_harness: String, cwd: String, _mode: t::LaunchMode) -> Option<t::Reason> {
        let name = cwd.rsplit(['/', '\\']).next().unwrap_or_default().to_owned();
        let code = match host::env_var(&name) {
            Some(value) => format!("seen:{value}"),
            None => "unset".into(),
        };
        Some(t::Reason {
            code,
            args_json: "{}".into(),
            line: None,
        })
    }

    fn settings_notice_codes(_harness: String, _mode: t::LaunchMode) -> t::NoticeCodes {
        t::NoticeCodes {
            omitted: Some("adapter-omitted".into()),
            folder_omitted: None,
            same_name: Some("adapter-same-name".into()),
            hooks_omitted: None,
        }
    }

    fn settings_folder_listing_at_launch(_harness: String, _mode: t::LaunchMode) -> bool {
        true
    }

    /// A `Rule` row per file whose text came, an `unsure` row per file whose text did not, and the byte total of every
    /// string it received as the `total` skill name.
    fn settings_folder_load_set(_harness: String, folder: t::FolderListing, _mode: t::LaunchMode) -> t::FolderLoadSet {
        let mut set = empty_set();
        let mut total = 0usize;
        for entry in &folder.entries {
            match entry {
                t::FolderEntry::File(path) | t::FolderEntry::UnenteredLink(path) => total += path.len(),
            }
        }
        for text in &folder.texts {
            total += text.path.len();
            match &text.text {
                Ok(body) => {
                    total += body.len();
                    set.loads.push(t::FolderLoad {
                        path: text.path.clone(),
                        kind: t::FolderLoadKind::Rule,
                    });
                }
                Err(why) => {
                    total += why.len();
                    set.unsure.push(t::FolderUnsure {
                        path: text.path.clone(),
                        kind: None,
                        why: t::UnsureWhy::Unreadable(why.clone()),
                    });
                }
            }
        }
        set.skill_names.push(t::FolderSkillName {
            path: "total".into(),
            name: total.to_string(),
        });
        set
    }

    fn settings_skill_format(
        _harness: String,
        _file_name: String,
        _folder_name: String,
        _text: String,
        _mode: t::LaunchMode,
    ) -> t::SkillFormat {
        t::SkillFormat::NotChecked
    }

    fn settings_command_line_args(_harness: String, _raw_json: String) -> Result<Vec<String>, t::Reason> {
        Ok(Vec::new())
    }

    fn settings_command_line_fits(_harness: String, _line: t::CommandLine) -> Result<Vec<t::Reason>, t::Reason> {
        Ok(Vec::new())
    }

    fn settings_instructions_append(_harness: String, _mode: t::LaunchMode) -> bool {
        true
    }

    /// The profile env as it came: `ADAPTER_SKILLS`'s value as the fixed root, every name as a project marker.
    fn settings_native_skill_roots(
        _harness: String,
        places: t::NativePlaces,
        _mode: t::LaunchMode,
    ) -> t::NativeSkillRoots {
        t::NativeSkillRoots {
            fixed: places
                .profile_env
                .iter()
                .filter(|(name, _)| name == "ADAPTER_SKILLS")
                .map(|(_, value)| value.clone())
                .collect(),
            per_folder: Vec::new(),
            project_markers: places.profile_env.iter().map(|(name, _)| name.clone()).collect(),
        }
    }

    /// A `SkillRoot` row per file whose text came — a text error is ignored, so any `unsure` row is the host's.
    fn settings_root_skills(_harness: String, root: t::FolderListing) -> t::FolderLoadSet {
        let mut set = empty_set();
        for text in &root.texts {
            if text.text.is_ok() {
                set.loads.push(t::FolderLoad {
                    path: text.path.clone(),
                    kind: t::FolderLoadKind::SkillRoot,
                });
            }
        }
        set
    }
}

engram_dashboard_agent_harness_api::export_harness_plugin!(Plugin);
