//! codex chat over its ACP adapter (codex-acp): [`chat_launch`] turns the launch request and the materials
//! `materialize` produced (its JSON mode) into the adapter process. The host sends the system prompt (the merged
//! instructions) and the MCP entry itself, takes the folder entries as `additionalDirectories` when the live agent
//! advertises them (else it fails the start) and adds the manifest's `chat.env_remove`; everything else the materials
//! carry reaches the adapter here or refuses the launch, naming the material (ADR-0475 decision 3).
//!
//! - `CODEX_PATH` = the resolved CLI — for the `codex.cmd` npm generates, the native `codex.exe` it would start (`native_codex`); `CODEX_CONFIG` = the thread config: the profile's own `CODEX_CONFIG` object, the preset
//!   `-c` lines as dotted keys, and the hook assembly's `hooks` object with its per-run trust entries (`hooks.state`).
//! - codex-acp moves `CODEX_CONFIG.hooks` to one `-c hooks=…` argument of the `app-server` it starts, and adds the provider
//!   overrides it derives from `MODEL_PROVIDER` and the config. So the line budget (ADR-0420 decision 9) is counted on that
//!   command, rendered as the adapter will start it: an `.exe` directly (Node's argument quoting, 32,767 characters with the
//!   terminating NUL), a `.cmd` through `ComSpec` with the escaping of the cross-spawn the adapter bundles (8,191, less the
//!   room the terminal budget keeps for the npm shim's second expansion). The
//!   manifest removes `MODEL_PROVIDER`, `CODEX_CONFIG`, `DEFAULT_AUTH_REQUEST` and `ComSpec` from inheritance, so the guest
//!   sees every input of that command; `ComSpec` is set to the system `cmd.exe`.
//!
//! codex-acp 2.13.0 behaviour copied by hand from its bundle (Apache-2.0): `prepareCodexHookConfig`, `providerStartupConfig`,
//! `toToml` and its bundled cross-spawn 7.1.2 (MIT) `parse.js` / `escape.js`. A pin bump that changes them makes the count
//! drift from the real line. Measured live against codex-cli 0.172.0 (`acp_chat_live`): codex reads `hooks.state` from this
//! override in app-server mode (an attached hook runs trusted on a fresh and on a reopened chat), preset lines reach the
//! thread as undotted and dotted keys, and the rendered line is the line the process gets through an `.exe` and a `.cmd`.
// ADR-0420
// ADR-0475 decision 20

use engram_dashboard_agent_harness_api::{Artifacts, ChatSpec, LaunchReq, LaunchSpec};
use serde_json::{Map, Value};

use super::cmdline::SHIM_MARGIN;
use super::{APP_SERVER_SUBCOMMAND, CODEX_PROGRAM, CONFIG_OVERRIDE_FLAG};
use crate::os::Os;
use crate::shim::{is_script_shim, listed, parent, shim_entry, ShimReader};

/// The variables codex-acp reads at startup.
const CODEX_PATH_ENV: &str = "CODEX_PATH";
const CODEX_CONFIG_ENV: &str = "CODEX_CONFIG";
const MODEL_PROVIDER_ENV: &str = "MODEL_PROVIDER";
/// The shell cross-spawn starts a `.cmd` through.
const COMSPEC_ENV: &str = "ComSpec";

/// The native binaries `@openai/codex`'s `bin/codex.js` starts on Windows: (target triple, platform package under `@openai`).
const NATIVE_TARGETS: [(&str, &str); 2] = [
    ("x86_64-pc-windows-msvc", "codex-win32-x64"),
    ("aarch64-pc-windows-msvc", "codex-win32-arm64"),
];
/// The npm scope of the codex packages.
const NPM_SCOPE: &str = "@openai";
/// What `codex.js` sets for the binary it starts: its package root, and one manager flag after removing the others.
const PACKAGE_ROOT_ENV: &str = "CODEX_MANAGED_PACKAGE_ROOT";
const MANAGED_BY_NPM_ENV: &str = "CODEX_MANAGED_BY_NPM";
const OTHER_MANAGER_ENVS: [&str; 3] = [
    "CODEX_MANAGED_BY_BUN",
    "CODEX_MANAGED_BY_PNPM",
    "CODEX_MANAGED_BY_VITE_PLUS",
];

/// The manifest's `chat.config_options` for codex — a guest `chat-launch` answers them itself.
const CONFIG_OPTIONS: [(&str, &str); 1] = [("mode", "agent-full-access")];

/// The thread config key codex-acp moves to the `app-server` command line.
pub(crate) const HOOKS_KEY: &str = "hooks";

/// A command line a process gets, in UTF-16 units: 32,767 with the terminating NUL (`CreateProcessW`).
pub(crate) const DIRECT_LINE_LIMIT_UTF16: usize = 32_766;
/// The command line `cmd.exe` runs, in UTF-16 units.
const SHELL_LINE_LIMIT_UTF16: usize = 8_191;
/// The budget of a `.cmd` / `.bat` startup line: the shell limit less [`SHIM_MARGIN`] — the npm shim expands its line again
/// (`"%_prog%" "%dp0%\node_modules\@openai\codex\bin\codex.js" %*`), and the limit holds for that expansion too.
// ADR-0420
const SHELL_LINE_BUDGET_UTF16: usize = SHELL_LINE_LIMIT_UTF16 - SHIM_MARGIN;

/// The refusal over the chat budget — ADR-0420 decision 9's words for chat.
// ADR-0420
pub(crate) const CHAT_BUDGET_ADVICE: &str =
    "codex chat command line limit exceeded — reduce hooks or use terminal mode";

/// The codex `chat-launch`. `system_root` = the daemon's `SystemRoot` (the `env-var` import), for `ComSpec` on Windows; `fs`
/// reads an npm script shim the resolved CLI may be ([`native_codex`]).
/// The env is the profile's with the materials' env over it (a key both set takes the materials' value, as the manifest
/// default does), before the launch reads or replaces any variable in it. `Err` cancels the spawn: no adapter or CLI, a material codex chat cannot carry, a profile `CODEX_CONFIG` that is not a
/// JSON object, a preset `-c` line without `=`, on Windows a `CODEX_PATH` that is neither an `.exe` nor a `.cmd` or no
/// `SystemRoot`, or a startup command over its budget. A profile value the launch replaces is told to `warn` (ADR-0216). The
/// profile's extra args are never carried: `chat.extra_args = false` refuses a launch that has any in `chat_precheck` (fork F7).
// ADR-0216
// ADR-0420
// ADR-0475 decision 20
pub fn chat_launch(
    os: Os,
    req: &LaunchReq,
    artifacts: &Artifacts,
    system_root: Option<&str>,
    fs: &dyn ShimReader,
    warn: &mut dyn FnMut(&str),
) -> Result<ChatSpec, String> {
    if let Some(field) = uncarried(artifacts) {
        return Err(format!(
            "codex chat cannot carry the launch material {field} — use terminal mode or remove it from the agent's presets"
        ));
    }
    let adapter = req
        .adapter
        .as_ref()
        .ok_or("codex chat runs on its runtime adapter, which this launch was not given")?;
    let mut codex_path = req
        .resolved_cli
        .clone()
        .ok_or_else(|| format!("{CODEX_PROGRAM} not found on PATH"))?;

    let mut env = req.profile_env.clone();
    for (key, value) in &artifacts.env {
        env.retain(|(k, _)| !os.env_key_eq(k, key));
        env.push((key.clone(), value.clone()));
    }
    let mut env_remove = Vec::new();
    if os.windows_paths() && is_script_shim(&codex_path) {
        match native_codex(os, &codex_path, fs) {
            Some(native) => {
                // As `codex.js` sets them for the binary it starts — a profile value included.
                for key in OTHER_MANAGER_ENVS {
                    take(os, &mut env, key);
                    env_remove.push(key.to_owned());
                }
                take(os, &mut env, PACKAGE_ROOT_ENV);
                take(os, &mut env, MANAGED_BY_NPM_ENV);
                env.push((PACKAGE_ROOT_ENV.to_owned(), native.package_root));
                env.push((MANAGED_BY_NPM_ENV.to_owned(), "1".to_owned()));
                codex_path = native.exe;
            }
            None => warn(&format!(
                "codex chat starts the script shim {codex_path:?} as is — it is not npm's generated shim, or not exactly one native codex.exe is installed for it — so a cancel's sweep may end the shim's node process if the adapter restarts codex during a turn"
            )),
        }
    }
    let profile_config = take(os, &mut env, CODEX_CONFIG_ENV);
    let mut config = match &profile_config {
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(map)) => map,
            _ => {
                return Err(format!(
                    "the profile's {CODEX_CONFIG_ENV} is not a JSON object"
                ))
            }
        },
        None => Map::new(),
    };
    // Told once per key the profile's object set; a preset line over an earlier preset line is codex's own later-wins rule.
    let mut profile_keys: Vec<String> = config.keys().cloned().collect();
    let mut set = |config: &mut Map<String, Value>, key: String, value: Value| {
        if let Some(at) = profile_keys.iter().position(|k| *k == key) {
            profile_keys.swap_remove(at);
            warn(&format!(
                "the profile's {CODEX_CONFIG_ENV} sets {key:?} — the chat launch's value replaces it"
            ));
        }
        config.insert(key, value);
    };
    for (key, value) in preset_config(&artifacts.config_args)? {
        set(&mut config, key, value);
    }
    if let Some(hooks) = &artifacts.hook_config_json {
        let hooks: Value = serde_json::from_str(hooks)
            .map_err(|e| format!("the codex hook assembly is not JSON: {e}"))?;
        set(&mut config, HOOKS_KEY.to_owned(), hooks);
    }
    if take(os, &mut env, CODEX_PATH_ENV).is_some() {
        warn(&format!(
            "the codex profile sets {CODEX_PATH_ENV} — the chat launch sets it to the agent's CLI instead"
        ));
    }
    env.push((CODEX_PATH_ENV.to_owned(), codex_path.clone()));
    if !config.is_empty() {
        env.push((
            CODEX_CONFIG_ENV.to_owned(),
            Value::Object(config.clone()).to_string(),
        ));
    }
    if os.windows_paths() {
        let root = system_root.ok_or(
            "the daemon's SystemRoot is not set, so codex chat has no cmd.exe for ComSpec",
        )?;
        let comspec = os.join(&os.join(root, "System32"), "cmd.exe");
        if let Some(profile) = take(os, &mut env, COMSPEC_ENV) {
            if !os.same_path(&profile, &comspec) {
                warn(&format!(
                    "the codex profile sets {COMSPEC_ENV} — the chat launch sets it to the system cmd.exe, the shell its line budget counts"
                ));
            }
        }
        env.push((COMSPEC_ENV.to_owned(), comspec.clone()));
        let provider = last_value(os, &env, MODEL_PROVIDER_ENV);
        let args = startup_args(&config, provider.as_deref());
        let (line, limit) = startup_line(&codex_path, &args, &comspec)?;
        let needed = line.encode_utf16().count();
        if needed > limit {
            return Err(format!(
                "{CHAT_BUDGET_ADVICE} (the app-server command line needs {needed} of {limit} characters)"
            ));
        }
    }
    Ok(ChatSpec {
        launch: LaunchSpec {
            program: adapter.node.clone(),
            args: vec![adapter.script.clone()],
            env,
            cwd: req.cwd.clone(),
            env_remove,
        },
        session_meta_json: None,
        config_options: CONFIG_OPTIONS
            .iter()
            .map(|(id, value)| ((*id).to_owned(), (*value).to_owned()))
            .collect(),
        additional_dirs_meta_json: None,
        // ADR-0482 decision 5: the CLI codex-acp starts is `codex app-server`.
        cli_args: vec![APP_SERVER_SUBCOMMAND.to_owned()],
    })
}

/// The native binary an npm `codex.cmd` would start, and its package root.
struct NativeCodex {
    exe: String,
    package_root: String,
}

/// What the npm script shim `shim` would start in the end: the shim runs `@openai/codex`'s `bin/codex.js`, which starts the
/// platform package's `vendor\<triple>\bin\codex.exe` — the package found as Node's `require.resolve` finds it from the script
/// (else the `vendor` folder in the package root). Starting that binary directly gives the leftover sweep one CLI identity
/// (`codex.exe app-server`), which the `cmd.exe` → `node` → `codex.exe` chain has none of. The script picks the triple by
/// its Node's architecture, which the guest cannot read: exactly one installed binary is followed, none or both is `None`
/// (the shim is started as is), as is a shim npm did not generate (`shim_entry`). `codex.js` resolves its package root
/// through links (`realpathSync`); a guest cannot, so a linked install's `CODEX_MANAGED_PACKAGE_ROOT` is the linked
/// spelling — unverified whether codex tells the two spellings apart.
// ADR-0483
fn native_codex(os: Os, shim: &str, fs: &dyn ShimReader) -> Option<NativeCodex> {
    let entry = shim_entry(os, shim, fs)?;
    let bin = parent(&entry)?;
    let package_root = parent(bin)?;
    let found: Vec<String> = NATIVE_TARGETS
        .iter()
        .filter_map(|(triple, package)| {
            let vendor = match package_dir(os, bin, package, fs) {
                Some(dir) => os.join(&dir, "vendor"),
                None => os.join(package_root, "vendor"),
            };
            let exe = os.join(&os.join(&os.join(&vendor, triple), "bin"), "codex.exe");
            listed(os, &exe, fs).then_some(exe)
        })
        .collect();
    match found.as_slice() {
        [exe] => Some(NativeCodex {
            exe: exe.clone(),
            package_root: package_root.to_owned(),
        }),
        _ => None,
    }
}

/// Node's lookup of `@openai/<package>/package.json` from a script in folder `from`: `<dir>\node_modules\@openai\<package>`
/// for `from` and each folder above it, a folder itself named `node_modules` skipped; the first whose `package.json` is listed.
fn package_dir(os: Os, from: &str, package: &str, fs: &dyn ShimReader) -> Option<String> {
    let mut dir = Some(from);
    while let Some(here) = dir {
        let name = here.rsplit(['\\', '/']).next().unwrap_or_default();
        if !os.same_path(name, "node_modules") {
            let candidate = os.join(&os.join(&os.join(here, "node_modules"), NPM_SCOPE), package);
            if listed(os, &os.join(&candidate, "package.json"), fs) {
                return Some(candidate);
            }
        }
        dir = parent(here);
    }
    None
}

/// The first material codex chat has no channel for, by its WIT `artifacts` name: the skill roots (codex-acp has no
/// `skills/extraRoots/set`), the terminal-only pieces, and trust entries without the hook object that carries them. The
/// instructions file needs none: the host sends its text.
fn uncarried(artifacts: &Artifacts) -> Option<&'static str> {
    [
        ("args", !artifacts.args.is_empty()),
        ("skill-roots", !artifacts.skill_roots.is_empty()),
        ("settings-file", artifacts.settings_file.is_some()),
        ("hook-args", !artifacts.hook_args.is_empty()),
        (
            "hook-trust",
            !artifacts.hook_trust.is_empty() && artifacts.hook_config_json.is_none(),
        ),
        (
            "instructions-override",
            artifacts.instructions_override.is_some(),
        ),
    ]
    .into_iter()
    .find_map(|(field, set)| set.then_some(field))
}

/// Removes every entry named `key` from `env`, giving the last value.
fn take(os: Os, env: &mut Vec<(String, String)>, key: &str) -> Option<String> {
    let value = last_value(os, env, key);
    env.retain(|(k, _)| !os.env_key_eq(k, key));
    value
}

fn last_value(os: Os, env: &[(String, String)], key: &str) -> Option<String> {
    env.iter()
        .rev()
        .find(|(k, _)| os.env_key_eq(k, key))
        .map(|(_, v)| v.clone())
}

/// The preset `-c key=value` lines as thread config entries, in order (a later key wins): the key trimmed, the trimmed
/// value read as TOML, or kept as a string when it does not parse — codex's own reading of a `-c` value.
pub(crate) fn preset_config(config_args: &[String]) -> Result<Vec<(String, Value)>, String> {
    let mut out = Vec::new();
    for pair in config_args.chunks(2) {
        let [flag, line] = pair else {
            return Err(
                "codex chat cannot carry the launch material config-args (a dangling -c)"
                    .to_owned(),
            );
        };
        if flag != CONFIG_OVERRIDE_FLAG {
            return Err("codex chat cannot carry the launch material config-args (an argument that is not -c)".to_owned());
        }
        let Some((key, text)) = line.split_once('=') else {
            return Err(
                "codex chat cannot carry the launch material config-args (a -c line without =)"
                    .to_owned(),
            );
        };
        let text = text.trim();
        let value = toml::from_str::<toml::Table>(&format!("_x_ = {text}"))
            .ok()
            .and_then(|table| table.get("_x_").map(json_of))
            .unwrap_or_else(|| Value::String(text.to_owned()));
        out.push((key.trim().to_owned(), value));
    }
    Ok(out)
}

/// A TOML value as JSON; a date-time as its text, a float JSON cannot hold as a string.
fn json_of(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(text) => Value::String(text.clone()),
        toml::Value::Integer(number) => Value::from(*number),
        toml::Value::Float(number) => serde_json::Number::from_f64(*number)
            .map_or_else(|| Value::String(number.to_string()), Value::Number),
        toml::Value::Boolean(flag) => Value::Bool(*flag),
        toml::Value::Datetime(when) => Value::String(when.to_string()),
        toml::Value::Array(items) => Value::Array(items.iter().map(json_of).collect()),
        toml::Value::Table(table) => Value::Object(
            table
                .iter()
                .map(|(key, v)| (key.clone(), json_of(v)))
                .collect(),
        ),
    }
}

/// The arguments codex-acp starts `CODEX_PATH` with (`appServerStartup`): `app-server`, `-c hooks=…` when the config has
/// `hooks`, then the provider overrides — `model_provider` = `MODEL_PROVIDER` or else the config's `model_provider`, and that
/// provider's definition from `model_providers` with its `http_headers` moved to variables.
pub(crate) fn startup_args(
    config: &Map<String, Value>,
    model_provider: Option<&str>,
) -> Vec<String> {
    let mut args = vec![APP_SERVER_SUBCOMMAND.to_owned()];
    if let Some(hooks) = config.get(HOOKS_KEY) {
        args.push(CONFIG_OVERRIDE_FLAG.to_owned());
        args.push(format!("{HOOKS_KEY}={}", to_toml(hooks)));
    }
    let configured = config.get("model_provider").and_then(Value::as_str);
    let Some(provider) = model_provider.or(configured) else {
        return args;
    };
    args.push(CONFIG_OVERRIDE_FLAG.to_owned());
    args.push(format!(
        "model_provider={}",
        to_toml(&Value::from(provider))
    ));
    let definition = config
        .get("model_providers")
        .and_then(Value::as_object)
        .and_then(|providers| providers.get(provider))
        .and_then(Value::as_object);
    if let Some(definition) = definition {
        let mut written = definition.clone();
        let headers = written.remove("http_headers");
        let mut env_headers = written
            .get("env_http_headers")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        if let Some(Value::Object(headers)) = headers {
            let mut count = 0;
            for (name, value) in headers {
                if value.is_string() {
                    env_headers.insert(
                        name,
                        Value::from(format!("CODEX_ACP_PROVIDER_HEADER_{count}")),
                    );
                    count += 1;
                }
            }
        }
        if !env_headers.is_empty() {
            written.insert("env_http_headers".to_owned(), Value::Object(env_headers));
        }
        args.push(CONFIG_OVERRIDE_FLAG.to_owned());
        args.push(format!(
            "model_providers.{provider}={}",
            to_toml(&Value::Object(written))
        ));
    }
    args
}

/// codex-acp's `toToml`: arrays and objects in its inline spelling, every key and scalar as `JSON.stringify` writes it
/// (serde_json writes strings, integers, booleans and null the same; a float may differ in spelling).
fn to_toml(value: &Value) -> String {
    match value {
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(to_toml).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(fields) => format!(
            "{{ {} }}",
            fields
                .iter()
                .map(|(key, field)| format!("{} = {}", Value::from(key.as_str()), to_toml(field)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        scalar => scalar.to_string(),
    }
}

/// The command line the adapter starts `codex_path args` with on Windows, and its budget: an `.exe` or `.com` directly, each
/// argument quoted as Node quotes it; a `.cmd` or `.bat` through `comspec /d /e:on /v:off /s /c "…"` with cross-spawn's batch
/// escaping (the path in quotes, each argument quoted with `""` for a quote, every `%` as `%%cd:~,%`), against
/// [`SHELL_LINE_BUDGET_UTF16`]. `Err` = any other path, which the bundled cross-spawn would start through its shebang — a form
/// this count does not model.
pub(crate) fn startup_line(
    codex_path: &str,
    args: &[String],
    comspec: &str,
) -> Result<(String, usize), String> {
    let trimmed = codex_path.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    let ext = trimmed
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "exe" | "com" => Ok((direct_line(codex_path, args), DIRECT_LINE_LIMIT_UTF16)),
        "cmd" | "bat" => {
            let mut shell = format!("\"{}\"", escape_percent(codex_path));
            for arg in args {
                shell.push(' ');
                shell.push_str(&escape_percent(&quote_argument(arg, "\"\"")));
            }
            Ok((
                format!("{comspec} /d /e:on /v:off /s /c \"{shell}\""),
                SHELL_LINE_BUDGET_UTF16,
            ))
        }
        _ => Err(format!(
            "codex chat starts CODEX_PATH as an .exe or a .cmd, and {codex_path:?} is neither — put a codex.exe or codex.cmd ahead of it on the PATH this agent starts with (the agent's PATH variable or the system PATH)"
        )),
    }
}

/// The line of `codex_path` started directly with `args`, each quoted as Node quotes it.
pub(crate) fn direct_line(codex_path: &str, args: &[String]) -> String {
    std::iter::once(codex_path)
        .chain(args.iter().map(String::as_str))
        .map(node_quote)
        .collect::<Vec<_>>()
        .join(" ")
}

/// How Node (libuv) quotes one argument of a direct start: as is when it holds no space, TAB or `"`; an empty one as `""`;
/// else quoted with `\"` for a quote.
fn node_quote(arg: &str) -> String {
    if arg.is_empty() {
        "\"\"".to_owned()
    } else if !arg.contains([' ', '\t', '"']) {
        arg.to_owned()
    } else {
        quote_argument(arg, "\\\"")
    }
}

/// cross-spawn's `quoteArgument`: the argument in quotes, `escaped_quote` for each quote, and the backslashes before a quote
/// or the closing quote doubled.
fn quote_argument(arg: &str, escaped_quote: &str) -> String {
    let mut quoted = String::from('"');
    let mut backslashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            backslashes += 1;
            continue;
        }
        if c == '"' {
            quoted.push_str(&"\\".repeat(backslashes * 2));
            quoted.push_str(escaped_quote);
        } else {
            quoted.push_str(&"\\".repeat(backslashes));
            quoted.push(c);
        }
        backslashes = 0;
    }
    quoted.push_str(&"\\".repeat(backslashes * 2));
    quoted.push('"');
    quoted
}

/// cross-spawn's `escapePercent`: each `%` as `%%cd:~,%`, which `cmd.exe` expands back to one `%`.
fn escape_percent(text: &str) -> String {
    text.replace('%', "%%cd:~,%")
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::{
        AdapterRef, HookTrust, LaunchKit, LaunchMode, LaunchPlan, SessionRef,
    };
    use serde_json::json;

    use super::*;
    use crate::shim::Files;

    const EXE: &str = r"C:\tools\codex.exe";
    const COMSPEC: &str = r"C:\Windows\System32\cmd.exe";

    fn req(resolved_cli: Option<&str>, profile_env: &[(&str, &str)]) -> LaunchReq {
        LaunchReq {
            agent_id: "a1".to_owned(),
            epoch: 1,
            mode: LaunchMode::Chat,
            cwd: r"C:\work".to_owned(),
            session: SessionRef::Fresh,
            profile_env: profile_env
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            extra_args: Vec::new(),
            user_cli_path: None,
            kit: LaunchKit {
                plan: LaunchPlan {
                    instructions: Vec::new(),
                    skills: Vec::new(),
                    raw_settings: Vec::new(),
                    hooks: Vec::new(),
                    include_priming: false,
                    notices: Vec::new(),
                    real: false,
                    folders: Vec::new(),
                    extra_skill_roots: Vec::new(),
                },
                volatile_dir: None,
                instructions_file: None,
                instructions_text: None,
                skills: Vec::new(),
                instructions_hash: None,
                last_applied_instructions_hash: None,
            },
            mail: None,
            adapter: Some(AdapterRef {
                node: r"C:\rt\node.exe".to_owned(),
                script: r"C:\rt\codex-acp\dist\index.js".to_owned(),
            }),
            resolved_cli: resolved_cli.map(str::to_owned),
        }
    }

    fn launch(req: &LaunchReq, artifacts: &Artifacts) -> Result<ChatSpec, String> {
        chat_launch(
            Os::Windows,
            req,
            artifacts,
            Some(r"C:\Windows"),
            &Files::default(),
            &mut |_| {},
        )
    }

    fn env_of<'a>(spec: &'a ChatSpec, key: &str) -> Option<&'a str> {
        spec.launch
            .env
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    fn config_of(spec: &ChatSpec) -> Value {
        serde_json::from_str(env_of(spec, CODEX_CONFIG_ENV).expect("a CODEX_CONFIG")).unwrap()
    }

    /// A quote-heavy hook set as the assembly writes it: a command with quotes, a backslash path and a `%`, and its trust entry.
    fn hooks() -> Value {
        json!({
            "PreToolUse": [{ "hooks": [{ "type": "command", "command": "\"C:\\h\\run.cmd\" \"%X%\" \"a\"\"b\"", "timeout": 5 }] }],
            "state": { "C:\\<session-flags>\\config.toml:pre_tool_use:0:0": { "enabled": true, "trusted_hash": "sha256:ab" } }
        })
    }

    fn with_hooks() -> Artifacts {
        Artifacts {
            real: true,
            hook_config_json: Some(hooks().to_string()),
            hook_trust: vec![HookTrust {
                key: "C:\\<session-flags>\\config.toml:pre_tool_use:0:0".to_owned(),
                hash: "sha256:ab".to_owned(),
                from: "lib/hooks/h".to_owned(),
            }],
            ..Artifacts::default()
        }
    }

    /// The adapter's Node runs its script; `CODEX_PATH` is the resolved CLI, `ComSpec` the system `cmd.exe`; the CLI is
    ///   identified as `app-server` (ADR-0482 decision 5); the manifest's mode is answered here.
    #[test]
    fn the_adapter_runs_codex_with_its_path_the_system_shell_and_the_app_server_identity() {
        let spec = launch(
            &req(Some(EXE), &[("PATH", r"C:\bin")]),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(spec.launch.program, r"C:\rt\node.exe");
        assert_eq!(spec.launch.args, [r"C:\rt\codex-acp\dist\index.js"]);
        assert_eq!(env_of(&spec, CODEX_PATH_ENV), Some(EXE));
        assert_eq!(env_of(&spec, COMSPEC_ENV), Some(COMSPEC));
        assert_eq!(
            env_of(&spec, CODEX_CONFIG_ENV),
            None,
            "nothing to configure"
        );
        assert_eq!(env_of(&spec, "PATH"), Some(r"C:\bin"));
        assert_eq!(spec.cli_args, ["app-server"]);
        assert_eq!(
            spec.config_options,
            [("mode".to_owned(), "agent-full-access".to_owned())]
        );
        assert_eq!(
            (spec.session_meta_json, spec.additional_dirs_meta_json),
            (None, None)
        );
        assert_eq!(
            launch(&req(None, &[]), &Artifacts::default()).unwrap_err(),
            "codex not found on PATH"
        );
    }

    /// ADR-0475 decision 20: the hook assembly's object, trust entries included, goes in `CODEX_CONFIG.hooks`; the preset `-c`
    ///   lines go in as dotted keys, a value that is not TOML as its text; the profile's own object is kept, ours winning a key
    ///   both set — and the launch says so.
    #[test]
    fn codex_config_carries_the_hooks_with_their_trust_and_the_preset_lines() {
        let artifacts = Artifacts {
            config_args: [
                "-c",
                "model=\"o3\"",
                "-c",
                " sandbox_workspace_write.network_access = true",
                "-c",
                "note=plain words",
            ]
            .iter()
            .map(|a| (*a).to_owned())
            .collect(),
            ..with_hooks()
        };
        let profile = [(
            CODEX_CONFIG_ENV,
            r#"{"model":"o1","approval_policy":"never"}"#,
        )];
        let mut warned = Vec::new();
        let spec = chat_launch(
            Os::Windows,
            &req(Some(EXE), &profile),
            &artifacts,
            Some(r"C:\Windows"),
            &Files::default(),
            &mut |m| warned.push(m.to_owned()),
        )
        .unwrap();
        assert_eq!(
            config_of(&spec),
            json!({
                "approval_policy": "never",
                "model": "o3",
                "sandbox_workspace_write.network_access": true,
                "note": "plain words",
                "hooks": hooks(),
            })
        );
        assert_eq!(
            spec.launch
                .env
                .iter()
                .filter(|(k, _)| k == CODEX_CONFIG_ENV)
                .count(),
            1
        );
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(warned[0].contains("\"model\""), "{warned:?}");
        let bad = launch(
            &req(Some(EXE), &[(CODEX_CONFIG_ENV, "[1]")]),
            &Artifacts::default(),
        )
        .unwrap_err();
        assert!(bad.contains("not a JSON object"), "{bad}");
    }

    /// A material codex chat has no channel for refuses the launch, naming it.
    #[test]
    fn a_material_codex_chat_cannot_carry_refuses_the_launch_by_name() {
        for (field, artifacts) in [
            (
                "skill-roots",
                Artifacts {
                    skill_roots: vec![r"C:\run\skills".to_owned()],
                    ..Artifacts::default()
                },
            ),
            (
                "hook-args",
                Artifacts {
                    hook_args: vec!["-c".to_owned()],
                    ..Artifacts::default()
                },
            ),
            (
                "settings-file",
                Artifacts {
                    settings_file: Some("s".to_owned()),
                    ..Artifacts::default()
                },
            ),
            (
                "instructions-override",
                Artifacts {
                    instructions_override: Some("x".to_owned()),
                    ..Artifacts::default()
                },
            ),
            (
                "hook-trust",
                Artifacts {
                    hook_config_json: None,
                    ..with_hooks()
                },
            ),
        ] {
            let refused = launch(&req(Some(EXE), &[]), &artifacts).unwrap_err();
            assert!(refused.contains(field), "{field}: {refused}");
        }
    }

    /// The rendered `.exe` line: Node's quoting — an argument with a space or a quote quoted, each quote as `\"`, the
    ///   backslashes before a quote doubled.
    #[test]
    fn the_exe_line_is_rendered_with_nodes_quoting() {
        let mut config = Map::new();
        config.insert(HOOKS_KEY.to_owned(), hooks());
        let args = startup_args(&config, None);
        assert_eq!(
            args,
            [
                "app-server",
                "-c",
                r#"hooks={ "PreToolUse" = [{ "hooks" = [{ "command" = "\"C:\\h\\run.cmd\" \"%X%\" \"a\"\"b\"", "timeout" = 5, "type" = "command" }] }], "state" = { "C:\\<session-flags>\\config.toml:pre_tool_use:0:0" = { "enabled" = true, "trusted_hash" = "sha256:ab" } } }"#,
            ]
        );
        let (line, limit) = startup_line(EXE, &args, COMSPEC).unwrap();
        assert_eq!(limit, 32_766);
        assert_eq!(
            line,
            r#"C:\tools\codex.exe app-server -c "hooks={ \"PreToolUse\" = [{ \"hooks\" = [{ \"command\" = \"\\\"C:\\h\\run.cmd\\\" \\\"%X%\\\" \\\"a\\\"\\\"b\\\"\", \"timeout\" = 5, \"type\" = \"command\" }] }], \"state\" = { \"C:\\<session-flags>\\config.toml:pre_tool_use:0:0\" = { \"enabled\" = true, \"trusted_hash\" = \"sha256:ab\" } } }""#
        );
    }

    /// The rendered `.cmd` line: through `ComSpec`, the path quoted, each argument quoted with `""` for a quote and every `%`
    ///   as `%%cd:~,%` — and the bundled cross-spawn escapes a `node_modules/.bin` shim the same way as any other `.cmd`.
    #[test]
    fn the_cmd_line_is_rendered_with_the_bundled_cross_spawn_batch_escaping() {
        let args = vec![
            "app-server".to_owned(),
            "-c".to_owned(),
            r#"hooks={ "a" = "50% \"q\"" }"#.to_owned(),
        ];
        let (line, limit) = startup_line(r"C:\npm\codex.cmd", &args, COMSPEC).unwrap();
        assert_eq!(limit, 8_191 - 300);
        assert_eq!(
            line,
            r#"C:\Windows\System32\cmd.exe /d /e:on /v:off /s /c ""C:\npm\codex.cmd" "app-server" "-c" "hooks={ ""a"" = ""50%%cd:~,% \\""q\\"""" }"""#
        );
        let shim = r"C:\proj\node_modules\.bin\codex.cmd";
        let (in_bin, _) = startup_line(shim, &args, COMSPEC).unwrap();
        assert_eq!(in_bin, line.replace(r"C:\npm\codex.cmd", shim));
        let odd = startup_line(r"C:\tools\codex", &args, COMSPEC).unwrap_err();
        assert!(odd.contains("neither"), "{odd}");
    }

    /// The provider overrides follow `MODEL_PROVIDER` first (a profile value the guest sees), then the config's own; the
    ///   definition's headers become variables.
    #[test]
    fn the_provider_overrides_follow_model_provider_then_the_config() {
        let config = json!({
            "model_provider": "p1",
            "model_providers": {
                "p2": { "base_url": "http://h", "http_headers": { "X-A": "secret", "X-N": 1 } }
            }
        });
        let config = config.as_object().unwrap();
        assert_eq!(
            startup_args(config, None),
            ["app-server", "-c", r#"model_provider="p1""#]
        );
        assert_eq!(
            startup_args(config, Some("p2")),
            [
                "app-server",
                "-c",
                r#"model_provider="p2""#,
                "-c",
                r#"model_providers.p2={ "base_url" = "http://h", "env_http_headers" = { "X-A" = "CODEX_ACP_PROVIDER_HEADER_0" } }"#,
            ]
        );
        // The launch counts the profile's MODEL_PROVIDER, not the config's: only p2's definition is long enough to refuse.
        let config = json!({
            "model_provider": "p1",
            "model_providers": { "p2": { "base_url": format!("http://{}", "h".repeat(8_000)) } }
        })
        .to_string();
        let cmd = Some(r"C:\npm\codex.cmd");
        let refused = launch(
            &req(
                cmd,
                &[(MODEL_PROVIDER_ENV, "p2"), (CODEX_CONFIG_ENV, &config)],
            ),
            &Artifacts::default(),
        )
        .unwrap_err();
        assert!(refused.starts_with(CHAT_BUDGET_ADVICE), "{refused}");
        let spec = launch(
            &req(cmd, &[(CODEX_CONFIG_ENV, &config)]),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(env_of(&spec, MODEL_PROVIDER_ENV), None);
        let spec = launch(
            &req(
                cmd,
                &[(MODEL_PROVIDER_ENV, "p1"), (CODEX_CONFIG_ENV, &config)],
            ),
            &Artifacts::default(),
        )
        .unwrap();
        assert_eq!(env_of(&spec, MODEL_PROVIDER_ENV), Some("p1"));
    }

    /// ADR-0420 decision 9: a `.cmd` startup line keeps the terminal budget's room for the npm shim's second expansion — a
    ///   line of 8,191 less that room fits, one character more refuses.
    // ADR-0420
    #[test]
    fn a_cmd_line_keeps_the_shim_margin_at_the_boundary() {
        let cmd = r"C:\npm\codex.cmd";
        let hooks = |n: usize| json!({ "Stop": [{ "hooks": [{ "type": "command", "command": "x".repeat(n) }] }] });
        let rendered = |n: usize| {
            let mut config = Map::new();
            config.insert(HOOKS_KEY.to_owned(), hooks(n));
            let (line, _) = startup_line(cmd, &startup_args(&config, None), COMSPEC).unwrap();
            line.encode_utf16().count()
        };
        let fit = 8_191 - 300 - rendered(0);
        assert_eq!(rendered(fit), 7_891);
        let with = |n: usize| Artifacts {
            hook_config_json: Some(hooks(n).to_string()),
            ..Artifacts::default()
        };
        assert!(launch(&req(Some(cmd), &[]), &with(fit)).is_ok());
        let refused = launch(&req(Some(cmd), &[]), &with(fit + 1)).unwrap_err();
        assert!(
            refused.ends_with("(the app-server command line needs 7892 of 7891 characters)"),
            "{refused}"
        );
    }

    /// The materials' env reaches the adapter over the profile's, a key both set taking the materials' value — as the manifest
    ///   default carries it.
    #[test]
    fn the_materials_env_goes_over_the_profile_env() {
        let artifacts = Artifacts {
            env: vec![
                ("path".to_owned(), r"C:\other".to_owned()),
                ("X_MATERIAL".to_owned(), "1".to_owned()),
            ],
            ..Artifacts::default()
        };
        let spec = launch(&req(Some(EXE), &[("PATH", r"C:\bin")]), &artifacts).unwrap();
        assert_eq!(env_of(&spec, "PATH"), Some(r"C:\other"));
        assert_eq!(env_of(&spec, "X_MATERIAL"), Some("1"));
        assert_eq!(
            spec.launch
                .env
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case("PATH"))
                .count(),
            1
        );
    }

    /// The replaced-key warning names only keys the profile's object set — once each; a preset line over an earlier preset
    ///   line is codex's own later-wins rule and is not the profile's.
    #[test]
    fn only_a_key_the_profile_set_is_told_as_replaced() {
        let artifacts = Artifacts {
            config_args: ["-c", "model=\"o3\"", "-c", "model=\"o4\""]
                .iter()
                .map(|a| (*a).to_owned())
                .collect(),
            ..Artifacts::default()
        };
        let warned = |profile: &str| {
            let mut warned = Vec::new();
            let spec = chat_launch(
                Os::Windows,
                &req(Some(EXE), &[(CODEX_CONFIG_ENV, profile)]),
                &artifacts,
                Some(r"C:\Windows"),
                &Files::default(),
                &mut |m| warned.push(m.to_owned()),
            )
            .unwrap();
            assert_eq!(config_of(&spec)["model"], json!("o4"));
            warned
        };
        assert_eq!(
            warned(r#"{"approval_policy":"never"}"#),
            Vec::<String>::new()
        );
        let told = warned(r#"{"model":"o1"}"#);
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(told[0].contains("\"model\""), "{told:?}");
    }

    /// An inherited `ComSpec` is removed by the manifest; a profile one pointing elsewhere is replaced by the system `cmd.exe`,
    ///   the shell the count assumes, and the launch says so.
    #[test]
    fn a_profile_comspec_elsewhere_is_normalized_and_warned() {
        let mut warned = Vec::new();
        let spec = chat_launch(
            Os::Windows,
            &req(
                Some(r"C:\npm\codex.cmd"),
                &[("comspec", r"C:\tools\tcc.exe")],
            ),
            &Artifacts::default(),
            Some(r"C:\Windows"),
            &Files::default(),
            &mut |m| warned.push(m.to_owned()),
        )
        .unwrap();
        assert_eq!(env_of(&spec, COMSPEC_ENV), Some(COMSPEC));
        assert_eq!(
            spec.launch
                .env
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(COMSPEC_ENV))
                .count(),
            1
        );
        // The other warning: this `.cmd` is no npm shim the launch can follow.
        let about_comspec: Vec<&String> =
            warned.iter().filter(|m| m.contains(COMSPEC_ENV)).collect();
        assert_eq!(about_comspec.len(), 1, "{warned:?}");
        let quiet = chat_launch(
            Os::Windows,
            &req(Some(EXE), &[("ComSpec", r"c:\windows\system32\CMD.EXE")]),
            &Artifacts::default(),
            Some(r"C:\Windows"),
            &Files::default(),
            &mut |m| panic!("{m}"),
        );
        assert!(quiet.is_ok());
        assert!(launch_without_root().is_err());
    }

    fn launch_without_root() -> Result<ChatSpec, String> {
        chat_launch(
            Os::Windows,
            &req(Some(EXE), &[]),
            &Artifacts::default(),
            None,
            &Files::default(),
            &mut |_| {},
        )
    }

    /// ADR-0420 decision 9: a hook set over the budget refuses the launch with the chat wording — the `.cmd` form, whose
    ///   budget is a quarter and whose escaping grows a quote-dense line, before the `.exe` one.
    // ADR-0420
    #[test]
    fn a_hook_set_over_the_budget_refuses_the_launch() {
        let command = "\"x\" ".repeat(900);
        let artifacts = Artifacts {
            hook_config_json: Some(
                json!({ "Stop": [{ "hooks": [{ "type": "command", "command": command }] }], "state": {} }).to_string(),
            ),
            ..Artifacts::default()
        };
        assert!(launch(&req(Some(EXE), &[]), &artifacts).is_ok());
        let refused = launch(&req(Some(r"C:\npm\codex.cmd"), &[]), &artifacts).unwrap_err();
        assert!(refused.starts_with(CHAT_BUDGET_ADVICE), "{refused}");
        let huge = Artifacts {
            hook_config_json: Some(
                json!({ "Stop": [{ "hooks": [{ "type": "command", "command": "\"x\" ".repeat(9_000) }] }] }).to_string(),
            ),
            ..Artifacts::default()
        };
        let refused = launch(&req(Some(EXE), &[]), &huge).unwrap_err();
        assert!(refused.starts_with(CHAT_BUDGET_ADVICE), "{refused}");
    }

    /// Off Windows codex-acp spawns the CLI directly: no `ComSpec` and no line budget.
    #[test]
    fn off_windows_there_is_no_shell_and_no_budget() {
        let huge = Artifacts {
            hook_config_json: Some(json!({ "Stop": "x".repeat(40_000) }).to_string()),
            ..Artifacts::default()
        };
        let spec = chat_launch(
            Os::Linux,
            &req(Some("/usr/bin/codex"), &[]),
            &huge,
            None,
            &Files::default(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(env_of(&spec, COMSPEC_ENV), None);
        assert_eq!(env_of(&spec, CODEX_PATH_ENV), Some("/usr/bin/codex"));
    }
    /// The npm shim as npm writes `codex.cmd`.
    const CODEX_CMD_SHIM: &str = "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@openai\\codex\\bin\\codex.js\" %*\r\n";

    const NPM_CMD: &str = r"C:\npm\codex.cmd";
    const PACKAGE: &str = r"C:\npm\node_modules\@openai\codex";
    /// The platform package where npm 7+ puts it: nested under the codex package.
    const NESTED: &str = r"C:\npm\node_modules\@openai\codex\node_modules\@openai\codex-win32-x64";
    const NESTED_EXE: &str = r"C:\npm\node_modules\@openai\codex\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe";

    /// An npm global install: the shim, the package script, and the platform packages at `packages` (folder, triple).
    fn npm_install(packages: &[(&str, &str)]) -> Files {
        let mut files = Files::default();
        files
            .texts
            .insert(NPM_CMD.to_owned(), CODEX_CMD_SHIM.to_owned());
        files
            .folders
            .insert(format!(r"{PACKAGE}\bin"), vec!["codex.js".to_owned()]);
        for (folder, triple) in packages {
            files.folders.insert(
                (*folder).to_owned(),
                vec!["package.json".to_owned(), "vendor".to_owned()],
            );
            files.folders.insert(
                format!(r"{folder}\vendor\{triple}\bin"),
                vec![
                    "codex-code-mode-host.exe".to_owned(),
                    "codex.exe".to_owned(),
                ],
            );
        }
        files
    }

    fn launch_with(
        files: &Files,
        req: &LaunchReq,
        artifacts: &Artifacts,
    ) -> (Result<ChatSpec, String>, Vec<String>) {
        let mut warned = Vec::new();
        let spec = chat_launch(
            Os::Windows,
            req,
            artifacts,
            Some(r"C:\Windows"),
            files,
            &mut |m| warned.push(m.to_owned()),
        );
        (spec, warned)
    }

    /// ADR-0483: an npm `codex.cmd` is followed to the native `codex.exe` its `codex.js` would start, with the variables the
    ///   script sets for it — so the CLI the adapter starts is `codex.exe app-server`, one identity for the sweep, and the
    ///   `.exe` budget applies.
    // ADR-0483
    #[test]
    fn an_npm_codex_cmd_is_followed_to_the_native_codex_exe() {
        let files = npm_install(&[(NESTED, "x86_64-pc-windows-msvc")]);
        let profile = [
            ("CODEX_MANAGED_BY_PNPM", "1"),
            ("codex_managed_package_root", r"C:\x"),
        ];
        let (spec, warned) =
            launch_with(&files, &req(Some(NPM_CMD), &profile), &Artifacts::default());
        let spec = spec.unwrap();
        assert_eq!(env_of(&spec, CODEX_PATH_ENV), Some(NESTED_EXE));
        assert_eq!(env_of(&spec, PACKAGE_ROOT_ENV), Some(PACKAGE));
        assert_eq!(env_of(&spec, MANAGED_BY_NPM_ENV), Some("1"));
        assert_eq!(env_of(&spec, "CODEX_MANAGED_BY_PNPM"), None);
        assert_eq!(
            spec.launch
                .env
                .iter()
                .filter(|(k, _)| k.eq_ignore_ascii_case(PACKAGE_ROOT_ENV))
                .count(),
            1
        );
        assert_eq!(spec.launch.env_remove, OTHER_MANAGER_ENVS);
        assert_eq!(spec.cli_args, ["app-server"]);
        assert!(warned.is_empty(), "{warned:?}");
        // The `.exe` budget: a hook set the `.cmd` line cannot hold starts once the shim is followed.
        let big = Artifacts {
            hook_config_json: Some(
                json!({ "Stop": [{ "hooks": [{ "type": "command", "command": "x".repeat(9_000) }] }] }).to_string(),
            ),
            ..Artifacts::default()
        };
        assert!(launch_with(&files, &req(Some(NPM_CMD), &[]), &big)
            .0
            .is_ok());
        let refused = launch(&req(Some(NPM_CMD), &[]), &big).unwrap_err();
        assert!(refused.starts_with(CHAT_BUDGET_ADVICE), "{refused}");
    }

    /// Node's lookup order: the package nested under `codex` wins over a hoisted one; a hoisted one is found walking up; with no
    ///   platform package the `vendor` folder in the package root.
    #[test]
    fn the_platform_package_is_found_as_node_resolves_it() {
        let hoisted = r"C:\npm\node_modules\@openai\codex-win32-arm64";
        let both = npm_install(&[
            (NESTED, "x86_64-pc-windows-msvc"),
            (hoisted, "aarch64-pc-windows-msvc"),
        ]);
        // Two installed binaries: the script's architecture decides, which the guest cannot read.
        let (spec, warned) = launch_with(&both, &req(Some(NPM_CMD), &[]), &Artifacts::default());
        assert_eq!(env_of(&spec.unwrap(), CODEX_PATH_ENV), Some(NPM_CMD));
        assert_eq!(warned.len(), 1, "{warned:?}");

        let only_hoisted = npm_install(&[(hoisted, "aarch64-pc-windows-msvc")]);
        let (spec, _) = launch_with(
            &only_hoisted,
            &req(Some(NPM_CMD), &[]),
            &Artifacts::default(),
        );
        assert_eq!(
            env_of(&spec.unwrap(), CODEX_PATH_ENV),
            Some(
                r"C:\npm\node_modules\@openai\codex-win32-arm64\vendor\aarch64-pc-windows-msvc\bin\codex.exe"
            )
        );

        // A nested package without the binary shadows a hoisted one that has it, as `require.resolve` does.
        let hoisted_x64 = r"C:\npm\node_modules\@openai\codex-win32-x64";
        let mut shadowed = npm_install(&[(hoisted_x64, "x86_64-pc-windows-msvc")]);
        let (spec, _) = launch_with(&shadowed, &req(Some(NPM_CMD), &[]), &Artifacts::default());
        assert_eq!(
            env_of(&spec.unwrap(), CODEX_PATH_ENV),
            Some(
                r"C:\npm\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe"
            )
        );
        shadowed
            .folders
            .insert(NESTED.to_owned(), vec!["package.json".to_owned()]);
        let (spec, _) = launch_with(&shadowed, &req(Some(NPM_CMD), &[]), &Artifacts::default());
        assert_eq!(env_of(&spec.unwrap(), CODEX_PATH_ENV), Some(NPM_CMD));

        let mut vendored = npm_install(&[]);
        vendored.folders.insert(
            format!(r"{PACKAGE}\vendor\x86_64-pc-windows-msvc\bin"),
            vec!["codex.exe".to_owned()],
        );
        let (spec, _) = launch_with(&vendored, &req(Some(NPM_CMD), &[]), &Artifacts::default());
        assert_eq!(
            env_of(&spec.unwrap(), CODEX_PATH_ENV),
            Some(r"C:\npm\node_modules\@openai\codex\vendor\x86_64-pc-windows-msvc\bin\codex.exe")
        );
    }

    /// A shim that cannot be followed is started as is, with the `.cmd` budget, and the launch says so; nothing it would set
    ///   is set. A wrapper that sets a variable before the npm entry is such a shim: started in its place, `codex.exe` would
    ///   lose the variable.
    #[test]
    fn a_shim_that_cannot_be_followed_runs_as_is_and_is_told() {
        let unreadable = Files::default();
        let no_binary = npm_install(&[]);
        let mut wrapper = npm_install(&[(NESTED, "x86_64-pc-windows-msvc")]);
        wrapper.texts.insert(
            NPM_CMD.to_owned(),
            CODEX_CMD_SHIM.replace(
                "SETLOCAL\r\n",
                "SETLOCAL\r\nSET CODEX_HOME=C:\\codex-work\r\n",
            ),
        );
        for files in [&unreadable, &no_binary, &wrapper] {
            let (spec, warned) =
                launch_with(files, &req(Some(NPM_CMD), &[]), &Artifacts::default());
            let spec = spec.unwrap();
            assert_eq!(env_of(&spec, CODEX_PATH_ENV), Some(NPM_CMD));
            assert_eq!(env_of(&spec, PACKAGE_ROOT_ENV), None);
            assert!(spec.launch.env_remove.is_empty());
            assert_eq!(warned.len(), 1, "{warned:?}");
            assert!(
                warned[0].contains("starts the script shim") && warned[0].contains("as is"),
                "{warned:?}"
            );
        }
        // An `.exe`, and any path off Windows, is never read as a shim.
        let (spec, warned) = launch_with(&no_binary, &req(Some(EXE), &[]), &Artifacts::default());
        assert_eq!(env_of(&spec.unwrap(), CODEX_PATH_ENV), Some(EXE));
        assert!(warned.is_empty());
    }
    /// ADR-0483: the check's ACP chat count (`cmdline::acp_chat_fits`) is this launch's count for an `.exe` `CODEX_PATH` at its
    ///   bound — the same hook set fits both at the boundary and is refused by both one character over.
    // ADR-0420
    // ADR-0483
    #[test]
    fn the_checks_acp_count_is_the_launchs_exe_count() {
        use super::super::cmdline::acp_chat_fits;
        use super::super::hook_assembly::HookAssembly;
        let bound = {
            let mut path = String::from(r"C:\ ");
            path.push_str(&"x".repeat(260 - path.len() - ".exe".len()));
            path + ".exe"
        };
        let hooks = |n: usize| json!({ "Stop": [{ "hooks": [{ "type": "command", "command": "x".repeat(n) }] }] });
        let mut config = Map::new();
        config.insert(HOOKS_KEY.to_owned(), hooks(0));
        let (line, limit) = startup_line(&bound, &startup_args(&config, None), COMSPEC).unwrap();
        let fit = limit - line.encode_utf16().count();
        let preset = ["-c".to_owned(), "model=\"o3\"".to_owned()];
        for (n, fits) in [(fit, true), (fit + 1, false)] {
            let checked = acp_chat_fits(&HookAssembly {
                config_args: preset.to_vec(),
                hook_config: Some(hooks(n)),
                ..HookAssembly::default()
            });
            let launched = launch(
                &req(Some(&bound), &[]),
                &Artifacts {
                    config_args: preset.to_vec(),
                    hook_config_json: Some(hooks(n).to_string()),
                    ..Artifacts::default()
                },
            );
            assert_eq!(checked.is_ok(), fits, "{n}: {checked:?}");
            assert_eq!(launched.is_ok(), fits, "{n}");
        }
    }
}
