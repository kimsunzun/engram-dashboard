//! Golden of launch-material translation (`AgentHarness::materialize` → WIT `materialize`) and of the launch the result
//! feeds (`AgentHarness::build_spec` with those artifacts → WIT `terminal-launch`): the file-system operations the native
//! claude and codex harnesses ask for, the `LaunchArtifacts` they return or their refusal text, and the argv of the
//! launch that carries the artifacts. Pinned before the policy moves into the built-in plugin guest, whose tests replay
//! `fixtures/harness-golden/materialize.json` and must answer the same.
//!
//! `launch_argv_golden.rs` pins the argv of launches without materials; the `launch` output here covers real artifacts
//! (instructions, merged settings, skills, folder entries, codex `-c` and hook lines, the priming value).
//!
//! Replay = `materialize_matches_the_golden`; regenerate with the ignored `regenerate_materialize_golden` only for an
//! intended native change.
// ADR-0334
// ADR-0420
// ADR-0441

mod harness_golden;

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::{self, native::native_harness, CallCtx, HarnessCallError};
use engram_dashboard_agent::launch::{
    LaunchArtifacts, LaunchFs, LaunchKit, LaunchPlan, RawSetting, SkillRef, SourceRef,
};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::types::{ControlEndpoint, ToolGrant};
use harness_golden::{
    assert_header, assert_replay, assert_same_cases, at, fill, guest_expectation, guest_matches,
    read_fixture, regenerate_requested, root, unwrap_console, write_fixture, GoldenFile, GuestRule,
    NativeCases, Norm, Replay, Rule, TempDir,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

const NAME: &str = "materialize.json";

/// The launch inputs every case shares — written into the fixture (`constants`), so a crate that cannot link this one
/// builds the launch request from the JSON alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Constants {
    /// The session id of a fresh spawn of a harness that assigns ids (`session-ref.assigned`).
    fresh_session_id: Uuid,
    /// The stored session id a resumed spawn carries (`session-ref.resume`, and `assigned` where the harness assigns).
    stored_session_id: Uuid,
    /// The control endpoint a case with `launch.control` gets (WIT `mail-attachment` + `launch-req.agent-id` / `epoch`).
    endpoint: Endpoint,
    /// The profile env of every launch, in order; `PATH` entries joined with `;` (the replay joins them with the OS
    /// separator).
    profile_env: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Endpoint {
    agent_id: Uuid,
    epoch: u32,
    url: String,
    token: String,
    /// The mcp-config file per harness (`null` = the harness takes none — codex).
    mcp_config_file: BTreeMap<String, Option<String>>,
    /// The engram CLI executable.
    cli_exe: Option<String>,
    /// WIT `mail-attachment.token-placeholder` — what a guest writes where the bearer token belongs (native never
    /// sees it).
    token_placeholder: String,
    /// WIT `mail-attachment.token-env-placeholder` — what a guest writes where the name of the variable holding the
    /// token belongs; the host substitutes `ENGRAM_TOKEN` after the call (native writes the name itself).
    token_env_placeholder: String,
    /// WIT `tool-grant` shape: `{"mcp": {"server", "tool"}}` or `{"cli": exe}`.
    grants: Vec<Value>,
    mail_allowed: bool,
}

impl Constants {
    /// The values the cases were generated with — the same shapes as `launch_argv_golden.rs`.
    fn generated() -> Self {
        Self {
            fresh_session_id: Uuid::from_u128(0x1111_1111_1111_4111_8111_1111_1111_1111),
            stored_session_id: Uuid::from_u128(0x2222_2222_2222_4222_8222_2222_2222_2222),
            endpoint: Endpoint {
                agent_id: Uuid::from_u128(0x3333_3333_3333_4333_8333_3333_3333_3333),
                epoch: 7,
                url: "http://127.0.0.1:47000/mcp".to_owned(),
                token: "golden-token".to_owned(),
                mcp_config_file: BTreeMap::from([
                    (
                        "claude".to_owned(),
                        Some("/golden/mcp/agent.mcp.json".to_owned()),
                    ),
                    ("codex".to_owned(), None),
                ]),
                cli_exe: Some("/golden/bin/engram.exe".to_owned()),
                token_placeholder: "{mcp_token:golden-nonce}".to_owned(),
                token_env_placeholder: "{mcp_token_env:golden-nonce}".to_owned(),
                grants: vec![json!({"mcp": {"server": "engram", "tool": "eg_send"}})],
                mail_allowed: false,
            },
            profile_env: vec![
                ("PATH".to_owned(), "/golden/sys;/golden/tools".to_owned()),
                ("GOLDEN_FLAG".to_owned(), "1".to_owned()),
            ],
        }
    }

    /// The endpoint the daemon gives `harness`.
    fn endpoint(&self, harness: &str) -> ControlEndpoint {
        let e = &self.endpoint;
        ControlEndpoint {
            agent_id: e.agent_id,
            epoch: e.epoch,
            url: e.url.clone(),
            token: e.token.clone(),
            config_path: e
                .mcp_config_file
                .get(harness)
                .cloned()
                .flatten()
                .map(PathBuf::from),
            send_exe: e.cli_exe.as_ref().map(PathBuf::from),
            mail_allowed: e.mail_allowed,
            grants: e
                .grants
                .iter()
                .map(|g| match (g.get("mcp"), g.get("cli")) {
                    (Some(m), _) => ToolGrant::Mcp {
                        server: m["server"].as_str().expect("a grant server").to_owned(),
                        tool: m["tool"].as_str().expect("a grant tool").to_owned(),
                    },
                    (_, Some(exe)) => ToolGrant::Cli {
                        exe: exe.as_str().expect("a grant exe").to_owned(),
                    },
                    _ => panic!("a grant is mcp or cli: {g}"),
                })
                .collect(),
        }
    }

    /// The folder of the engram CLI — what the host puts first on `PATH` of a launch with the control channel.
    fn cli_dir(&self) -> Option<String> {
        let exe = self.endpoint.cli_exe.as_deref()?;
        exe.rsplit_once('/').map(|(dir, _)| dir.to_owned())
    }

    /// The profile env with `PATH` joined by the OS separator — what the launch reads.
    fn env(&self) -> Vec<(String, String)> {
        self.profile_env
            .iter()
            .map(|(k, v)| {
                if k.eq_ignore_ascii_case("PATH") {
                    let joined = std::env::join_paths(v.split(';'))
                        .expect("a PATH")
                        .into_string()
                        .expect("UTF-8");
                    (k.clone(), joined)
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Case {
    id: String,
    input: Input,
    /// The spots the guest's answer is compared at differently ([`harness_golden::COMPARISON`]) — what the host adds
    /// or replaces under the WIT contract; every other spot binds the guest exactly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    guest_rules: Vec<GuestRule>,
    expected: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    Terminal,
    Chat,
}

/// One launch — the fields of WIT `launch-req` the native translation reads.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Input {
    harness: String,
    mode: Mode,
    #[serde(default)]
    extra_args: Vec<String>,
    cwd: String,
    kit: Kit,
    #[serde(default)]
    launch: Launch,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Kit {
    plan: Plan,
    #[serde(default)]
    volatile_dir: Option<String>,
    #[serde(default)]
    instructions_file: Option<String>,
    /// The text of `instructions_file` (the host passes it in — the guest cannot read the data folder). The native codex
    /// translation reads the file itself, so the replay writes this text to a temporary file for it.
    #[serde(default)]
    instructions_text: Option<String>,
    #[serde(default)]
    skills: Vec<Skill>,
    #[serde(default)]
    instructions_hash: Option<String>,
    #[serde(default)]
    last_applied_instructions_hash: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Plan {
    #[serde(default)]
    instructions: Vec<Source>,
    #[serde(default)]
    skills: Vec<Skill>,
    #[serde(default)]
    raw_settings: Vec<Raw>,
    #[serde(default)]
    hooks: Vec<Hook>,
    #[serde(default)]
    include_priming: bool,
    real: bool,
    #[serde(default)]
    folders: Vec<String>,
    #[serde(default)]
    extra_skill_roots: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Source {
    path: String,
    file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Skill {
    name: String,
    dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Raw {
    preset: String,
    source: String,
    line: Option<u32>,
    value: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Hook {
    path: String,
    dir: String,
    definition: Map<String, Value>,
}

/// The launch built from the artifacts: a fresh or resumed spawn, with or without the control channel.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Launch {
    #[serde(default)]
    resume: bool,
    #[serde(default)]
    control: bool,
}

/// Records every write and link; a link answers as a link afterwards, nothing else exists (the disk is never touched).
struct RecordingFs {
    ops: Mutex<Vec<Value>>,
    links: Mutex<HashSet<PathBuf>>,
    norm: Norm,
    /// The kit's volatile folder — the WIT launch folder that `fs-op` paths are relative to.
    launch_folder: Option<PathBuf>,
}

impl RecordingFs {
    fn new(launch_folder: Option<PathBuf>) -> Self {
        Self {
            ops: Mutex::default(),
            links: Mutex::default(),
            norm: Norm::default(),
            launch_folder,
        }
    }

    /// An op's path as a WIT `fs-op` gives it: relative to the launch folder, written with /, when it lies under it
    ///   (by text — a trailing separator stays); otherwise normalized as an absolute path, so a write outside shows.
    fn op_path(&self, path: &Path) -> String {
        let text = path.to_string_lossy();
        let inside = self.launch_folder.as_ref().and_then(|folder| {
            text.strip_prefix(folder.to_string_lossy().as_ref())
                .and_then(|rest| rest.strip_prefix(std::path::MAIN_SEPARATOR))
                .map(str::to_owned)
        });
        match inside {
            Some(rest) => self.norm.path(Path::new(&rest)),
            None => self.norm.path(path),
        }
    }

    fn take(self) -> Vec<Value> {
        self.ops.into_inner().unwrap()
    }
}

impl LaunchFs for RecordingFs {
    fn write_file(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        self.ops.lock().unwrap().push(json!({ "write_file": {
            "path": self.op_path(path),
            // Kept as written: the only folder in it is a hook command's, rewritten as forward-slash text on every OS.
            "contents": Norm::hooks().text(&String::from_utf8_lossy(bytes)),
        }}));
        Ok(())
    }

    fn link_dir(&self, link: &Path, target: &Path) -> io::Result<()> {
        self.ops.lock().unwrap().push(json!({ "link_dir": {
            "link": self.op_path(link),
            "target": self.norm.path(target),
        }}));
        self.links.lock().unwrap().insert(link.to_path_buf());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.links.lock().unwrap().contains(path)
    }

    fn is_link(&self, path: &Path) -> io::Result<bool> {
        if self.links.lock().unwrap().contains(path) {
            Ok(true)
        } else {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }
}

fn opt_at(text: &Option<String>) -> Option<PathBuf> {
    text.as_deref().map(at)
}

fn skill_refs(skills: &[Skill]) -> Vec<SkillRef> {
    skills
        .iter()
        .map(|s| SkillRef {
            name: s.name.clone(),
            dir: at(&s.dir),
        })
        .collect()
}

fn command(input: &Input) -> AgentLaunch {
    let mode = match input.mode {
        Mode::Terminal => AgentOutputFormat::Terminal,
        Mode::Chat => AgentOutputFormat::StreamJson,
    };
    AgentLaunch::harness(&input.harness, mode, input.extra_args.clone())
}

/// The native kit; `instructions_file` points at a real temporary copy of the text for codex (it reads the file).
fn kit(input: &Input, temp: &TempDir) -> LaunchKit {
    let k = &input.kit;
    let plan = &k.plan;
    let instructions_file = match (&k.instructions_file, &k.instructions_text) {
        (Some(_), Some(text)) if input.harness == "codex" => {
            let file = temp.path().join("instructions.md");
            std::fs::write(&file, text).expect("write the instructions copy");
            Some(file)
        }
        (file, _) => opt_at(file),
    };
    LaunchKit {
        plan: LaunchPlan {
            backend: input.harness.clone(),
            instructions: plan
                .instructions
                .iter()
                .map(|s| SourceRef {
                    path: s.path.clone(),
                    file: at(&s.file),
                })
                .collect(),
            skills: skill_refs(&plan.skills),
            raw_settings: plan
                .raw_settings
                .iter()
                .map(|r| RawSetting {
                    preset: r.preset.clone(),
                    source: r.source.clone(),
                    line: r.line,
                    value: fill(&r.value),
                })
                .collect(),
            hooks: plan
                .hooks
                .iter()
                .map(|h| HookRef {
                    path: h.path.clone(),
                    dir: at(&h.dir),
                    definition: h.definition.clone(),
                })
                .collect(),
            include_priming: plan.include_priming,
            notices: Vec::new(),
            real: plan.real,
            folders: plan.folders.iter().map(|f| at(f)).collect(),
            extra_skill_roots: plan.extra_skill_roots.iter().map(|f| at(f)).collect(),
            stamp: None,
        },
        volatile_dir: opt_at(&k.volatile_dir),
        instructions_file,
        skills: skill_refs(&k.skills),
        instructions_hash: k.instructions_hash.clone(),
        last_applied_instructions_hash: k.last_applied_instructions_hash.clone(),
    }
}

fn artifacts_json(a: &LaunchArtifacts, norm: &Norm) -> Value {
    json!({
        "real": a.real,
        "args": a.args.iter().map(|x| norm.text(x)).collect::<Vec<_>>(),
        "instructions_file": norm.opt_path(a.instructions_file.as_deref()),
        "skill_roots": norm.paths(&a.skill_roots),
        "settings_file": norm.opt_path(a.settings_file.as_deref()),
        "add_dirs": norm.paths(&a.add_dirs),
        "env": a.env,
        "config_args": a.config_args.iter().map(|x| norm.text(x)).collect::<Vec<_>>(),
        "hook_args": a.hook_args.iter().map(|x| Norm::hooks().text(x)).collect::<Vec<_>>(),
        "hook_config": a.hook_config.as_ref().map(|v| Norm::hooks().json(v)),
        "hook_trust": a.hook_trust.iter().map(|t| json!({
            "key": norm.text(&t.key),
            "hash": t.hash,
            "from": norm.text(&t.from),
        })).collect::<Vec<_>>(),
        "instructions_override": a.instructions_override,
        "instructions_text": a.instructions_text,
        "instructions_changed": a.instructions_changed,
    })
}

/// `PATH` written with `;` whatever the OS separator.
fn neutral_env(env: &[(String, String)]) -> Vec<(String, String)> {
    env.iter()
        .map(|(k, v)| {
            if k.eq_ignore_ascii_case("PATH") {
                let parts: Vec<String> = std::env::split_paths(v)
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                (k.clone(), parts.join(";"))
            } else {
                (k.clone(), v.clone())
            }
        })
        .collect()
}

/// One output text: a hook line (`hooks.…`) is kept as written apart from the session-flags source (its folder is
/// forward-slash text on every OS), any other through `norm`.
fn arg_text(norm: &Norm, text: &str) -> String {
    if text.starts_with("hooks.") || text.starts_with("hooks=") {
        Norm::hooks().text(text)
    } else {
        norm.text(text)
    }
}

/// A refusal text: one naming a hook folder (`hook-path-unsafe` — forward-slash text) is kept as written.
fn refusal_text(norm: &Norm, text: &str) -> String {
    if text.contains("hook-path-unsafe") {
        Norm::hooks().text(text)
    } else {
        norm.text(text)
    }
}

fn launch_json(
    input: &Input,
    constants: &Constants,
    command: &AgentLaunch,
    artifacts: &LaunchArtifacts,
    norm: &Norm,
) -> Value {
    let harness = native_harness(command).expect("a native launch");
    let mode = if input.launch.resume {
        SpawnMode::Resume
    } else {
        SpawnMode::Fresh
    };
    let session_id = backend::assigns_session_id(harness, command).then_some(match mode {
        SpawnMode::Fresh => constants.fresh_session_id,
        SpawnMode::Resume => constants.stored_session_id,
    });
    let resume_session_id = (mode == SpawnMode::Resume
        && backend::can_resume_stored_session(harness, command))
    .then_some(constants.stored_session_id);
    let control = input
        .launch
        .control
        .then(|| constants.endpoint(&input.harness));
    let spec = backend::build_command_spec(
        harness,
        command,
        mode,
        session_id.map(SessionId::from),
        resume_session_id.map(SessionId::from),
        at(&input.cwd),
        constants.env(),
        control,
        artifacts,
        &CallCtx::capped(),
    );
    match spec {
        Ok(spec) => {
            let (_, program, args) = unwrap_console(&spec.program, &spec.args);
            json!({ "ok": {
                "program": norm.text(&program),
                "args": args.iter().map(|a| arg_text(norm, a)).collect::<Vec<_>>(),
                "env": neutral_env(&spec.env).into_iter().map(|(k, v)| (k, norm.text(&v))).collect::<Vec<_>>(),
                "cwd": norm.path(&spec.cwd),
            }})
        }
        Err(error) => json!({ "err": refusal_text(norm, &error.to_string()) }),
    }
}

/// What a materialize call gives as the golden holds it: the artifacts and the launch built from them, or the refusal.
fn outcome(
    result: Result<LaunchArtifacts, HarnessCallError>,
    input: &Input,
    constants: &Constants,
    command: &AgentLaunch,
    norm: &Norm,
) -> Value {
    match result {
        Ok(artifacts) => json!({ "ok": {
            "artifacts": artifacts_json(&artifacts, norm),
            "launch": launch_json(input, constants, command, &artifacts, norm),
        }}),
        Err(error) => json!({ "err": refusal_text(norm, &error.to_string()) }),
    }
}

/// The case's answer through the dispatch (`ops` = what the harness asked for, `result` = the dispatch's), and what
/// the harness itself answered without the dispatch's confinement (its artifacts, no launch) — the guest's own
/// materialize answer under the WIT contract.
fn run(input: &Input, constants: &Constants) -> (Value, Value) {
    let temp = TempDir::new("materialize");
    let norm = Norm::default();
    let command = command(input);
    let kit = kit(input, &temp);
    let harness = native_harness(&command).expect("a native launch");
    let cwd = at(&input.cwd);
    let fs = RecordingFs::new(kit.volatile_dir.clone());
    let result = backend::materialize(harness, &command, &kit, &cwd, &fs, &CallCtx::capped());
    let own_fs = RecordingFs::new(kit.volatile_dir.clone());
    let own = harness.materialize(&command, &kit, &cwd, &own_fs, &CallCtx::capped());
    let (handed_on, asked) = (fs.take(), own_fs.take());
    // The confinement passes every admitted op on unchanged and stops at the first refused one, so what reached the
    //   file system is the start of what the harness asked; without a refusal it is all of it (launch::place_in_volatile).
    assert!(
        asked.starts_with(&handed_on),
        "the dispatch hands on the harness's ops unchanged"
    );
    let result = outcome(result, input, constants, &command, &norm);
    if !confinement_refused(&result) {
        assert_eq!(
            handed_on, asked,
            "without a confinement refusal every op reaches the file system"
        );
    }
    // The guest's own answer is its materialize result alone: where the host refuses an op it never calls
    //   terminal-launch, so no launch is built from it.
    let own = match own {
        Ok(artifacts) => json!({ "ok": { "artifacts": artifacts_json(&artifacts, &norm) } }),
        Err(error) => json!({ "err": refusal_text(&norm, &error.to_string()) }),
    };
    (json!({ "ops": asked, "result": result }), own)
}

/// The refusal text the dispatch's volatile-folder confinement (`launch::place_in_volatile`) gives.
const CONFINEMENT_REFUSAL: &str = "blocked a volatile-folder placement write";

fn confinement_refused(result: &Value) -> bool {
    result["err"]
        .as_str()
        .is_some_and(|e| e.starts_with(CONFINEMENT_REFUSAL))
}

/// The codex MCP server field that names the token variable, holding `name` — the one spot the host substitutes the
/// token-env placeholder (WIT `mail-attachment`).
fn token_env_field(name: &str) -> String {
    format!("bearer_token_env_var='{name}'")
}

/// The env names the host sets on a launch with the control channel (WIT `mail-attachment`).
const HOST_ENV: [&str; 3] = ["ENGRAM_TOKEN", "ENGRAM_CONTROL_URL", "ENGRAM_CLI_EXE"];

/// The rules that turn a case's native answer into the guest expectation ([`harness_golden::COMPARISON`]): what the
///   host adds or replaces under the WIT contract, found in the recorded answer. They change the expected side only,
///   so a guest that does this host work itself fails.
fn guest_rules(answer: &Value, own: &Value, constants: &Constants) -> Vec<GuestRule> {
    let mut out = Vec::new();
    if confinement_refused(&answer["result"]) {
        out.push(GuestRule::new(
            "/result",
            Rule::HostReplaces { guest: own.clone() },
            "the host runs the ops confined to the launch folder (launch::place_in_volatile), refuses the op that \
             breaks it with this text and never calls terminal-launch; the guest still asks for every op (ops, \
             binding) and its own materialize answer is guest — its artifacts, no launch",
        ));
    }
    let launch = "/result/ok/launch/ok";
    let env = answer
        .pointer(&format!("{launch}/env"))
        .and_then(Value::as_array);
    let names: Vec<String> = HOST_ENV
        .iter()
        .filter(|name| env.into_iter().flatten().any(|pair| pair[0] == **name))
        .map(|name| (*name).to_owned())
        .collect();
    if !names.is_empty() {
        out.push(GuestRule::new(
            format!("{launch}/env"),
            Rule::RemoveEnv(names),
            "the host's control-channel injection (WIT mail-attachment: the host sets the variable that carries the \
             token) — a guest that sets any of these names fails; every other pair, the profile env and its order \
             included, is the guest's",
        ));
        let path_first = env
            .into_iter()
            .flatten()
            .find(|pair| pair[0] == "PATH")
            .and_then(|pair| pair[1].as_str())
            .and_then(|path| path.split(';').next());
        if let Some(dir) = constants
            .cli_dir()
            .filter(|dir| path_first == Some(dir.as_str()))
        {
            out.push(GuestRule::new(
                format!("{launch}/env"),
                Rule::UnprependPath(dir),
                "the host puts the engram CLI folder first on PATH of a launch with the control channel — a guest that \
                 prepends it fails; the rest of PATH is the guest's",
            ));
        }
    }
    let args = answer
        .pointer(&format!("{launch}/args"))
        .and_then(Value::as_array);
    let host_field = token_env_field("ENGRAM_TOKEN");
    for (i, arg) in args.into_iter().flatten().enumerate() {
        if arg
            .as_str()
            .is_some_and(|a| a.contains(host_field.as_str()))
        {
            out.push(GuestRule::new(
                format!("{launch}/args/{i}"),
                Rule::Placeholder {
                    host_value: host_field.clone(),
                    placeholder: token_env_field(&constants.endpoint.token_env_placeholder),
                },
                "the field naming the token variable in the harness's MCP server line: the guest writes \
                 mail-attachment's token-env-placeholder there and the host substitutes ENGRAM_TOKEN after the call — \
                 a guest that writes ENGRAM_TOKEN there fails; any other ENGRAM_TOKEN text (a caller's) is the guest's \
                 as written",
            ));
        }
    }
    out
}

// ── cases ────────────────────────────────────────────────────────────────────

const VOL: &str = "<root>/data/launch/a-1";
const WORK: &str = "<root>/work";

fn s(text: &str) -> String {
    text.to_owned()
}

fn input(harness: &str, mode: Mode, plan: Plan) -> Input {
    Input {
        harness: s(harness),
        mode,
        extra_args: Vec::new(),
        cwd: s(WORK),
        kit: Kit {
            plan,
            volatile_dir: Some(s(VOL)),
            ..Kit::default()
        },
        launch: Launch::default(),
    }
}

fn real() -> Plan {
    Plan {
        real: true,
        include_priming: true,
        ..Plan::default()
    }
}

fn raw(preset: &str, line: Option<u32>, value: Value) -> Raw {
    Raw {
        preset: s(preset),
        source: format!("{preset}.json"),
        line,
        value,
    }
}

fn skill(name: &str, dir: &str) -> Skill {
    Skill {
        name: s(name),
        dir: format!("<root>/library/{dir}"),
    }
}

fn hook(path: &str, dir: &str, definition: Value) -> Hook {
    let Value::Object(definition) = definition else {
        panic!("a hook definition is an object")
    };
    Hook {
        path: s(path),
        dir: s(dir),
        definition,
    }
}

fn notify_hook() -> Hook {
    hook(
        "team/hooks/notify",
        "<root>/library/team/hooks/notify",
        json!({
            "PreToolUse": [{"matcher": "Bash", "hooks": [
                {"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/run.sh\" pre", "timeout": 30},
                {"type": "command", "command": "$CLAUDE_PLUGIN_ROOT/log.sh $CLAUDE_PLUGIN_ROOTX $CLAUDE_PLUGIN_DATA $CLAUDE_PROJECT_DIR"}
            ]}],
            "Stop": [{"hooks": [{"type": "command", "command": "echo stop", "async": true, "statusMessage": "stopping"}]}]
        }),
    )
}

fn placeholder_stop() -> Value {
    json!({"Stop": [{"hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/x"}]}]})
}

const PRIMING: &str = "You are an Engram agent.\nReply to <mail> with eg_send.";

fn cases() -> Vec<(String, Input)> {
    let mut out: Vec<(String, Input)> = Vec::new();
    let mut add = |id: String, input: Input| out.push((id, input));
    let modes = || [("terminal", Mode::Terminal), ("chat", Mode::Chat)];

    for harness in ["claude", "codex"] {
        for (m, mode) in modes() {
            add(
                format!("{harness}/{m}/noop-kit"),
                input(harness, mode.clone(), Plan::default()),
            );
            let mut empty = input(harness, mode.clone(), real());
            empty.kit.volatile_dir = None;
            add(format!("{harness}/{m}/real-empty-without-volatile"), empty);
        }
    }

    // ── claude ──
    for (m, mode) in modes() {
        let mut full = input(
            "claude",
            mode.clone(),
            Plan {
                raw_settings: vec![
                    raw(
                        "builtin",
                        None,
                        json!({"env": {"DISABLE_AUTOUPDATER": "1"}, "allowedMcpServers": [{"serverName": "engram"}]}),
                    ),
                    raw(
                        "later",
                        Some(3),
                        json!({"allowedMcpServers": [], "env": {"FOO": "x"}, "model": "opus"}),
                    ),
                ],
                folders: vec![s("<root>/rules/zeta"), s("<root>/rules/alpha")],
                ..real()
            },
        );
        full.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
        full.kit.instructions_text = Some(s(PRIMING));
        full.kit.skills = vec![
            skill("alpha", "alpha"),
            skill("ns:beta", "beta"),
            skill("\u{dc}n\u{ef}code name.v2", "uni"),
        ];
        add(format!("claude/{m}/full-kit"), full.clone());
        let mut resumed = full;
        resumed.launch = Launch {
            resume: true,
            control: true,
        };
        add(format!("claude/{m}/full-kit-resume-with-control"), resumed);
    }
    add(
        s("claude/terminal/settings-merge-rules"),
        input(
            "claude",
            Mode::Terminal,
            Plan {
                raw_settings: vec![
                    raw(
                        "a",
                        None,
                        json!({"permissions": {"allow": ["Bash(ls)", "Bash(ls)", "Read"]}, "list": [1, 2], "scalar": "a", "obj": {"x": 1}}),
                    ),
                    raw(
                        "b",
                        None,
                        json!({"permissions": {"allow": ["Read", "Write"], "deny": []}, "list": null, "scalar": ["now", "a", "list"], "obj": "flat"}),
                    ),
                    raw("c", None, json!({"list": [3], "obj": {"y": [1, 1]}})),
                ],
                ..real()
            },
        ),
    );
    let mut hooks_merge = input(
        "claude",
        Mode::Terminal,
        Plan {
            raw_settings: vec![raw(
                "settings",
                Some(7),
                json!({"hooks": {"PreToolUse": [
                    {"matcher": "Bash", "hooks": [{"type": "command", "command": "preset.sh"}]}
                ]}}),
            )],
            hooks: vec![
                notify_hook(),
                hook(
                    "team/hooks/same",
                    "<root>/library/team/hooks/same",
                    json!({"PreToolUse": [
                        {"matcher": "Bash", "hooks": [{"type": "command", "command": "preset.sh"}]}
                    ]}),
                ),
            ],
            ..real()
        },
    );
    hooks_merge.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
    add(
        s("claude/terminal/hooks-merged-after-raw-settings"),
        hooks_merge,
    );
    for (id, dir) in [
        ("hook-dir-backtick", "<root>/library/odd\u{60}dir/notify"),
        ("hook-dir-dollar-in-name", "<root>/library/hooks/notify$"),
        (
            "hook-dir-dollar-mid-component",
            "<root>/library/te$am/notify",
        ),
        (
            "hook-dir-typographic-quote",
            "<root>/library/\u{201C}q\u{201D}/notify",
        ),
        (
            "hook-dir-dollar-at-component-end",
            "<root>/team$/hooks/notify",
        ),
    ] {
        add(
            format!("claude/terminal/{id}"),
            input(
                "claude",
                Mode::Terminal,
                Plan {
                    hooks: vec![hook("team/hooks/notify", dir, placeholder_stop())],
                    ..real()
                },
            ),
        );
    }
    add(
        s("claude/terminal/hook-odd-dir-without-placeholder"),
        input(
            "claude",
            Mode::Terminal,
            Plan {
                hooks: vec![hook(
                    "team/hooks/notify",
                    "<root>/odd\u{60}dir/notify$",
                    json!({"Stop": [{"hooks": [{"type": "command", "command": "echo hi"}]}]}),
                )],
                ..real()
            },
        ),
    );
    let mut colliding = input("claude", Mode::Terminal, real());
    colliding.kit.skills = vec![skill("a:b", "one"), skill("a-b", "two")];
    add(
        s("claude/terminal/skills-collide-after-sanitizing"),
        colliding,
    );
    let mut empty_name = input("claude", Mode::Terminal, real());
    empty_name.kit.skills = vec![skill("", "empty")];
    add(s("claude/terminal/skill-empty-name"), empty_name);
    let mut no_vol_skills = input("claude", Mode::Terminal, real());
    no_vol_skills.kit.volatile_dir = None;
    no_vol_skills.kit.skills = vec![skill("alpha", "alpha")];
    add(s("claude/terminal/skills-without-volatile"), no_vol_skills);
    let mut no_vol_settings = input(
        "claude",
        Mode::Terminal,
        Plan {
            raw_settings: vec![raw("a", None, json!({"model": "x"}))],
            ..real()
        },
    );
    no_vol_settings.kit.volatile_dir = None;
    add(
        s("claude/terminal/settings-without-volatile"),
        no_vol_settings,
    );
    for (id, folder) in [
        ("folder-with-percent", "<root>/100% done"),
        ("folder-with-ampersand", "<root>/R&D"),
        ("folder-with-caret", "<root>/a^b"),
        ("folder-with-space-and-paren", "<root>/My Rules (v2)"),
    ] {
        add(
            format!("claude/terminal/{id}"),
            input(
                "claude",
                Mode::Terminal,
                Plan {
                    folders: vec![s(folder)],
                    ..real()
                },
            ),
        );
    }
    let mut unsafe_vol = input(
        "claude",
        Mode::Terminal,
        Plan {
            raw_settings: vec![raw("a", None, json!({"model": "x"}))],
            ..real()
        },
    );
    unsafe_vol.kit.volatile_dir = Some(s("<root>/data|x/launch"));
    add(s("claude/terminal/volatile-path-unsafe"), unsafe_vol);

    // ── codex ──
    let config = || {
        vec![
            raw(
                "model",
                Some(2),
                json!(["model=o3", "model_reasoning_effort=\"high\""]),
            ),
            raw(
                "sandbox",
                None,
                json!(["sandbox_workspace_write.network_access=true"]),
            ),
        ]
    };
    for (m, mode) in modes() {
        let mut base = input(
            "codex",
            mode.clone(),
            Plan {
                raw_settings: config(),
                ..real()
            },
        );
        base.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
        base.kit.instructions_text = Some(s(PRIMING));
        base.kit.instructions_hash = Some(s("h-new"));
        base.kit.last_applied_instructions_hash = Some(s("h-old"));
        add(format!("codex/{m}/config-and-priming"), base.clone());
        let mut resumed = base.clone();
        resumed.launch = Launch {
            resume: true,
            control: true,
        };
        add(
            format!("codex/{m}/config-and-priming-resume-with-control"),
            resumed,
        );
        let mut same_hash = base.clone();
        same_hash.kit.last_applied_instructions_hash = Some(s("h-new"));
        add(format!("codex/{m}/instructions-hash-unchanged"), same_hash);
        let mut blank = base.clone();
        blank.kit.instructions_text = Some(s(" \n\t "));
        add(format!("codex/{m}/instructions-blank"), blank);
        let mut hooks = input("codex", mode.clone(), Plan {
            raw_settings: vec![
                raw("model", Some(2), json!(["model=o3"])),
                raw("raw-hooks", Some(5), json!([
                    "hooks.PostToolUse=[{matcher=\"Edit\",hooks=[{type=\"command\",command=\"fmt.sh\",timeout=0}]}]",
                    "hooks.state={'/home/u/.codex/config.toml:post_tool_use:0:0'={enabled=false}, ' {session-flags}:stop:0:0 '={enabled=true}, ''={enabled=true}}",
                    "hooks.Unknown=[{hooks=[{type=\"command\",command=\"x\"}]}]",
                ])),
            ],
            hooks: vec![
                notify_hook(),
                hook("team/hooks/odd", "<root>/library/team/hooks/odd", json!({
                    "SessionEnd": [{"hooks": [{"type": "command", "command": "bye", "timeout": 99}]}],
                    "UserPromptSubmit": [{"matcher": "ignored", "hooks": [
                        {"type": "command", "command": "ctx", "additionalContextLimit": 2500},
                        {"type": "command", "command": "ctx2", "additionalContextLimit": 10}
                    ]}],
                    "PreCompact": [{"matcher": 7, "hooks": [{"type": "command", "command": "x"}]}],
                    "PostCompact": [{"hooks": [{"type": "prompt", "prompt": "p"}, {"type": "command", "command": "  "}, {"type": "command", "command": "ok", "timeout": -1}]}],
                    "NotAnEvent": [{"hooks": [{"type": "command", "command": "x"}]}]
                })),
            ],
            ..real()
        });
        hooks.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
        hooks.kit.instructions_text = Some(s(PRIMING));
        add(format!("codex/{m}/hooks-assembled"), hooks);
        add(
            format!("codex/{m}/raw-hooks-table-line-last-wins"),
            input(
                "codex",
                mode.clone(),
                Plan {
                    raw_settings: vec![raw(
                        "raw",
                        Some(1),
                        json!([
                            "hooks.Stop=[{hooks=[{type=\"command\",command=\"first\"}]}]",
                            "hooks={SessionStart=[{hooks=[{type=\"command\",command=\"start\"}]}]}",
                        ]),
                    )],
                    ..real()
                },
            ),
        );
        add(
            format!("codex/{m}/passthrough-hooks-with-hook-inputs"),
            Input {
                extra_args: vec![s("-c"), s("hooks.Stop=[]")],
                ..input(
                    "codex",
                    mode.clone(),
                    Plan {
                        hooks: vec![notify_hook()],
                        ..real()
                    },
                )
            },
        );
        add(
            format!("codex/{m}/passthrough-hooks-without-hook-inputs"),
            Input {
                extra_args: vec![s("--config"), s("hooks.Stop=[]")],
                ..input("codex", mode.clone(), real())
            },
        );
        for (id, value) in [
            ("raw-not-a-list", json!({"model": "o3"})),
            ("raw-item-not-a-string", json!(["model=o3", 5])),
            ("raw-line-without-equals", json!(["model"])),
            ("raw-line-empty-key", json!([" =x"])),
            ("raw-line-leading-dash", json!(["  -model=o3"])),
            ("raw-line-ampersand", json!(["model=a&b"])),
            ("raw-line-percent", json!(["model=%PATH%"])),
            ("raw-line-odd-quotes", json!(["model=\"o3"])),
            (
                "raw-line-even-quotes-and-apostrophe",
                json!(["model=\"o3\"", "note='it''s'"]),
            ),
            ("raw-hooks-line-unreadable-toml", json!(["hooks.Stop=[{"])),
            ("raw-hooks-line-too-deep", json!(["hooks.Stop.x=1"])),
            (
                "raw-hooks-line-float",
                json!(["hooks.Stop=[{hooks=[{type=\"command\",command=\"x\",timeout=1.5}]}]"]),
            ),
            (
                "raw-hooks-state-duplicate-trimmed-keys",
                json!(["hooks.state={\"a \"={enabled=true}, \" a\"={enabled=false}}"]),
            ),
            (
                "raw-hooks-line-with-ampersand-is-assembled",
                json!(["hooks.Stop=[{hooks=[{type=\"command\",command=\"a && b | c > d\"}]}]"]),
            ),
        ] {
            add(
                format!("codex/{m}/{id}"),
                input(
                    "codex",
                    mode.clone(),
                    Plan {
                        raw_settings: vec![raw("p", Some(4), value)],
                        ..real()
                    },
                ),
            );
        }
        add(
            format!("codex/{m}/hook-dir-unsafe"),
            input(
                "codex",
                mode.clone(),
                Plan {
                    hooks: vec![hook(
                        "team/hooks/notify",
                        "<root>/library/odd\u{60}dir/notify",
                        placeholder_stop(),
                    )],
                    ..real()
                },
            ),
        );
        // A relative cwd in the budget cases: the terminal line carries it (`--cd`) and the count includes each backslash.
        add(
            format!("codex/{m}/budget-exceeded-by-raw-line"),
            Input {
                cwd: s("work"),
                ..input(
                    "codex",
                    mode.clone(),
                    Plan {
                        raw_settings: vec![raw(
                            "big",
                            Some(9),
                            json!([format!("model={}", "x".repeat(9000))]),
                        )],
                        ..real()
                    },
                )
            },
        );
        add(
            format!("codex/{m}/budget-exceeded-by-hooks"),
            input(
                "codex",
                mode.clone(),
                Plan {
                    hooks: vec![hook(
                        "team/hooks/big",
                        "<root>/library/team/hooks/big",
                        json!({
                            "Stop": (0..40).map(|i| json!({"hooks": [{"type": "command", "command": format!("{i}-{}", "y".repeat(200))}]})).collect::<Vec<_>>()
                        }),
                    )],
                    ..real()
                },
            ),
        );
    }
    // terminal-only refusals and rules
    // A caller's own ENGRAM_TOKEN text beside the control channel: only the MCP server line's token-variable field is
    //   the host's.
    add(
        s("codex/terminal/caller-literal-engram-token-with-control"),
        Input {
            launch: Launch {
                resume: false,
                control: true,
            },
            ..input(
                "codex",
                Mode::Terminal,
                Plan {
                    raw_settings: vec![raw("p", Some(1), json!(["model=ENGRAM_TOKEN"]))],
                    ..real()
                },
            )
        },
    );
    let mut sources = input(
        "codex",
        Mode::Terminal,
        Plan {
            instructions: vec![Source {
                path: s("team/rules.md"),
                file: s("<root>/library/team/rules.md"),
            }],
            ..real()
        },
    );
    sources.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
    sources.kit.instructions_text = Some(s(PRIMING));
    add(s("codex/terminal/plan-with-instruction-sources"), sources);
    for (id, cwd) in [
        ("cwd-one-percent", "<root>/100% done"),
        ("cwd-two-percents", "<root>/%a%b"),
        ("cwd-ampersand-without-space", "<root>/R&D"),
        ("cwd-ampersand-with-space", "<root>/R & D"),
        ("cwd-caret-without-space", "<root>/a^b"),
        ("cwd-tab", "<root>/a\tb"),
    ] {
        add(
            format!("codex/terminal/{id}"),
            Input {
                cwd: s(cwd),
                ..input(
                    "codex",
                    Mode::Terminal,
                    Plan {
                        raw_settings: config(),
                        ..real()
                    },
                )
            },
        );
    }
    for (id, text) in [
        ("priming-apostrophe", "Don't do that."),
        ("priming-double-quote", "Say \"hi\" please."),
        ("priming-backslash", "a \\ b"),
        ("priming-percent", "100% sure"),
        ("priming-control-char", "bell \u{7} here"),
        ("priming-no-space-with-angle", "<mail>reply</mail>"),
        ("priming-no-space-plain", "Reply."),
        (
            "priming-crlf-and-cr",
            "line one\r\nline two\rline three\nend",
        ),
        ("priming-ampersand-with-space", "R & D <mail> | ok"),
    ] {
        let mut p = input("codex", Mode::Terminal, real());
        p.kit.instructions_file = Some(format!("{VOL}/instructions.md"));
        p.kit.instructions_text = Some(s(text));
        add(format!("codex/terminal/{id}"), p);
    }
    // chat-only: skills and extra roots
    let mut skills = input(
        "codex",
        Mode::Chat,
        Plan {
            extra_skill_roots: vec![
                s("<root>/rules/team/.agents/skills"),
                s("<root>/rules/team/.codex/skills"),
            ],
            ..real()
        },
    );
    skills.kit.skills = vec![skill("alpha", "alpha"), skill("beta-2", "beta")];
    add(s("codex/chat/skills-and-extra-roots"), skills);
    let long = "a".repeat(65);
    for (id, name) in [
        ("skill-name-upper", "Alpha"),
        ("skill-name-colon", "ns:alpha"),
        ("skill-name-too-long", long.as_str()),
        ("skill-name-empty", ""),
    ] {
        let mut bad = input("codex", Mode::Chat, real());
        bad.kit.skills = vec![skill(name, "x")];
        add(format!("codex/chat/{id}"), bad);
    }
    let mut dup = input("codex", Mode::Chat, real());
    dup.kit.skills = vec![skill("alpha", "one"), skill("alpha", "two")];
    add(s("codex/chat/skills-same-name"), dup);
    let mut no_vol = input("codex", Mode::Chat, real());
    no_vol.kit.volatile_dir = None;
    no_vol.kit.skills = vec![skill("alpha", "alpha")];
    add(s("codex/chat/skills-without-volatile"), no_vol);
    add(
        s("codex/chat/extra-root-relative"),
        input(
            "codex",
            Mode::Chat,
            Plan {
                extra_skill_roots: vec![s("rules/.agents/skills")],
                ..real()
            },
        ),
    );
    let mut ignored = input(
        "codex",
        Mode::Terminal,
        Plan {
            extra_skill_roots: vec![s("<root>/rules/team/.agents/skills")],
            folders: vec![s("<root>/rules/team")],
            ..real()
        },
    );
    ignored.kit.skills = vec![skill("Not Checked Here", "x")];
    add(
        s("codex/terminal/skills-roots-and-folders-ignored"),
        ignored,
    );
    out
}

fn constants_of(golden: &GoldenFile<Case>) -> Constants {
    serde_json::from_value(golden.constants.clone()).expect("the golden's constants")
}

/// The cases that pin the native chat path (no production launch reaches it; removed in S52.5 U7) — not replayed on the guest.
fn native_cases() -> NativeCases {
    NativeCases {
        why: "the native chat path, which no production launch reaches (built-in chat runs over ACP) and S52.5 U7 \
              removes — not a guest export; the guest crate replays the terminal cases only"
            .to_owned(),
        ids: cases()
            .into_iter()
            .map(|(id, _)| id)
            .filter(|id| id.contains("/chat/"))
            .collect(),
    }
}

/// The cases whose native answer depends on the host OS: the refusal counts the hook trust keys, which name codex's
/// session-flags source (spelled with a different length per OS), and the terminal `--cd` of the absolute working folder.
const OS_DEPENDENT: &[&str] = &["codex/terminal/budget-exceeded-by-hooks"];

#[test]
fn materialize_matches_the_golden() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let constants = constants_of(&golden);
    // The terminal cases are fixed answers since S52.3b: the native harnesses refuse a terminal launch, and the built-in
    //   plugin's guest replays those cases (`plugins/builtin-agent-harnesses/tests/golden.rs`). The chat cases keep pinning
    //   the native chat path until U7 removes it.
    let results = golden
        .cases
        .iter()
        .filter(|case| matches!(case.input.mode, Mode::Chat))
        .map(|case| {
            let (answer, own) = run(&case.input, &constants);
            Replay {
                id: case.id.clone(),
                expected: case.expected.clone(),
                rules: case.guest_rules.clone(),
                rules_now: guest_rules(&answer, &own, &constants),
                answer,
            }
        })
        .collect();
    let os_dependent: Vec<&str> = OS_DEPENDENT
        .iter()
        .copied()
        .filter(|id| !id.contains("/terminal/"))
        .collect();
    assert_replay(
        NAME,
        "regenerate_materialize_golden",
        &os_dependent,
        results,
    );
}

/// The golden holds the generator's cases (ids and inputs), constants and header — a stale or cut-down golden fails;
/// every case whose answer counts hook trust keys is in [`OS_DEPENDENT`].
#[test]
fn the_materialize_golden_holds_every_generated_case() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    assert_header(NAME, &golden, OS_DEPENDENT);
    assert_eq!(
        golden.native_cases,
        native_cases(),
        "the native cases of {NAME} — regenerate it"
    );
    assert_eq!(
        constants_of(&golden),
        Constants::generated(),
        "the constants of {NAME} — regenerate it"
    );
    for case in &golden.cases {
        let text = serde_json::to_string(&case.expected).expect("serialize");
        assert!(
            !text.contains(r#"hooks_counted\":true"#) || OS_DEPENDENT.contains(&case.id.as_str()),
            "case {} counts hook trust keys — list it in OS_DEPENDENT",
            case.id
        );
    }
    assert_same_cases(
        NAME,
        golden
            .cases
            .iter()
            .map(|c| (c.id.clone(), json!(c.input)))
            .collect(),
        cases()
            .into_iter()
            .map(|(id, input)| (id, json!(input)))
            .collect(),
    );
}

/// A guest that does the host's work fails the comparison (no rule changes the guest's answer): it sets a host env
/// name, puts the CLI folder first on PATH, writes ENGRAM_TOKEN instead of the placeholder, or builds a launch the host
/// never asks for after it refused an op.
#[test]
fn a_guest_doing_the_hosts_work_fails_the_materialize_comparison() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let case = |id: &str| {
        golden
            .cases
            .iter()
            .find(|c| c.id == id)
            .expect("the case")
            .clone()
    };
    let control = case("codex/terminal/config-and-priming-resume-with-control");
    let rules = &control.guest_rules;
    let right = guest_expectation(&control.expected, rules);
    assert!(guest_matches(&right, &right, rules));
    let launch = "/result/ok/launch/ok";
    let env = format!("{launch}/env");
    for name in ["ENGRAM_TOKEN", "ENGRAM_CONTROL_URL", "ENGRAM_CLI_EXE"] {
        let mut wrong = right.clone();
        let host_pair = control
            .expected
            .pointer(&env)
            .and_then(Value::as_array)
            .and_then(|pairs| pairs.iter().find(|pair| pair[0] == name).cloned());
        wrong
            .pointer_mut(&env)
            .and_then(Value::as_array_mut)
            .expect("env")
            .push(host_pair.expect("a host pair"));
        assert!(
            !guest_matches(&right, &wrong, rules),
            "a guest that sets {name}"
        );
    }
    let mut prepended = right.clone();
    for pair in prepended
        .pointer_mut(&env)
        .and_then(Value::as_array_mut)
        .expect("env")
    {
        if pair[0] == "PATH" {
            pair[1] = json!(format!("/golden/bin;{}", pair[1].as_str().expect("PATH")));
        }
    }
    assert!(
        !guest_matches(&right, &prepended, rules),
        "a guest that prepends the CLI folder"
    );
    let token_arg = rules
        .iter()
        .find(|r| matches!(r.rule, Rule::Placeholder { .. }))
        .expect("the placeholder rule")
        .at
        .clone();
    let mut literal = right.clone();
    *literal.pointer_mut(&token_arg).expect("the arg") = control
        .expected
        .pointer(&token_arg)
        .expect("the arg")
        .clone();
    assert!(
        !guest_matches(&right, &literal, rules),
        "a guest that writes ENGRAM_TOKEN"
    );
    let placeholder = &constants_of(&golden).endpoint.token_env_placeholder;
    assert!(
        right
            .pointer(&token_arg)
            .and_then(Value::as_str)
            .is_some_and(|a| a.contains(placeholder.as_str())),
        "the expectation carries the placeholder"
    );

    let literal_case = case("codex/terminal/caller-literal-engram-token-with-control");
    let right_literal = guest_expectation(&literal_case.expected, &literal_case.guest_rules);
    let args = right_literal
        .pointer(&format!("{launch}/args"))
        .and_then(Value::as_array)
        .expect("args");
    assert!(
        args.iter().any(|a| a == "model=ENGRAM_TOKEN"),
        "a caller's ENGRAM_TOKEN stays as written"
    );
    assert_eq!(
        literal_case
            .guest_rules
            .iter()
            .filter(|r| matches!(r.rule, Rule::Placeholder { .. }))
            .count(),
        1,
        "one placeholder spot"
    );

    let refused = case("claude/terminal/skill-empty-name");
    let right = guest_expectation(&refused.expected, &refused.guest_rules);
    assert!(
        right["result"]["ok"].get("launch").is_none(),
        "no launch after a refused op"
    );
    assert_eq!(
        right["ops"].as_array().map(Vec::len),
        Some(1),
        "the link op the host refuses"
    );
    let mut launched = right.clone();
    launched["result"]["ok"]["launch"] = json!({"ok": {}});
    assert!(
        !guest_matches(&right, &launched, &refused.guest_rules),
        "a launch the host never builds"
    );
}

#[test]
#[ignore = "regenerates the golden — run only when native launch-material translation changed on purpose"]
fn regenerate_materialize_golden() {
    if !regenerate_requested(NAME) {
        return;
    }
    assert!(root().is_absolute(), "the fake root is absolute");
    let constants = Constants::generated();
    // A terminal case keeps its recorded answer — the native harnesses refuse a terminal launch since S52.3b, so only the
    //   chat cases can be recorded again.
    let recorded: GoldenFile<Case> = read_fixture(NAME);
    let cases = cases()
        .into_iter()
        .map(|(id, input)| {
            if matches!(input.mode, Mode::Terminal) {
                return recorded
                    .cases
                    .iter()
                    .find(|case| case.id == id)
                    .cloned()
                    .unwrap_or_else(|| {
                        panic!("{id}: a new terminal case has no native recorder any more")
                    });
            }
            let (expected, own) = run(&input, &constants);
            Case {
                guest_rules: guest_rules(&expected, &own, &constants),
                expected,
                id,
                input,
            }
        })
        .collect();
    write_fixture(NAME, &GoldenFile::new(
        "AgentHarness::materialize (WIT materialize) of the native claude and codex harnesses through the dispatch \
         (backend::materialize, which confines writes to the volatile folder), then AgentHarness::build_spec with the \
         artifacts (WIT terminal-launch; chat = the JSON-mode launch). input = the launch-req fields the translation \
         reads: harness, mode (terminal | chat), extra_args, cwd, kit (volatile_dir = the launch folder; \
         instructions_text = the text of instructions_file, which the host passes in), launch = {resume: a resumed \
         spawn of the stored session, control: with the control endpoint}; constants = the session ids, the control \
         endpoint (agent id, epoch, url, token, mcp-config file per harness, CLI path, grants, mail_allowed, and the \
         token and token-env placeholders a guest gets in mail-attachment) and the profile env every case shares. \
         expected.ops = the write_file / link_dir operations the harness asks for, in order, also when the result is \
         a refusal (the guest's ops); expected.result = {ok: {artifacts, launch}} or {err: the refusal text}; launch \
         = {ok: {program, args, env, cwd}} or {err}. The guest must reproduce every terminal case; a case's guest_rules \
         turn the native answer into the guest expectation (comparison says how) — the control-channel env names and \
         PATH entry the host adds are taken out, the token-env placeholder stands where the host substituted \
         ENGRAM_TOKEN, and where the host refused an op the result is the guest's own materialize answer (artifacts, \
         no launch: the guest test calls terminal-launch only where the expectation holds a launch). native_cases = \
         the chat cases (the native chat path, which S52.5 U7 removes).",
        "<root> = a fixed fake root (never on disk); every spelling of it in a path field, an argument or a refusal \
         (native, forward slashes, backslashes doubled up to three times by quoting) is the token, and the path after \
         it is written with /. An op's path (write_file path, link_dir link) under the launch folder is written \
         relative to it with / — as a WIT fs-op gives it; link_dir target stays absolute. Text holding a hook command \
         rewritten with its folder — write_file contents, hook_args, hook_config, launch arguments that are hook \
         lines, hook-path-unsafe refusals — is kept as written: that folder is //localhost/golden/root/… in \
         forward-slash text on every OS (so the codex trust hashes do not depend on the OS either). <session-flags> = \
         codex's session-flags source in a hook trust key as the recording OS spells it (Windows: \
         C:\\<session-flags>\\config.toml), in any quoting; the other OS's spelling is not the token. PATH in launch \
         env is joined with ;. Budget cases without hooks use a relative cwd so the terminal --cd count is the same on \
         every OS. On the native recording the host console wrapping (Windows cmd.exe /c) is taken off the launch; \
         guest output is compared as it is, nothing is unwrapped (the WIT launch-spec says the guest never wraps).",
        OS_DEPENDENT,
        serde_json::to_value(&constants).expect("serialize the constants"),
        cases,
    )
    .with_native_cases(native_cases()));
}
