//! The plugin manifest `plugin.toml` — our TOML format. A key the format does not know is a load error for that plugin
//! (`deny_unknown_fields` on every table), so a typo never silently drops a setting.
// ADR-0436
// ADR-0438

use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, Read};
use std::path::{Component, Path};

use engram_dashboard_agent::mechanisms::working_report::{InputReadyRule, WorkingRule};
use engram_dashboard_platform::fs::{self as pfs, is_reserved_device_name};
use serde::Deserialize;

use crate::runtime::one_line;
use crate::scan_fault::{self, ScanStep};

/// The manifest file name inside a plugin folder.
pub const MANIFEST_FILE: &str = "plugin.toml";

/// A manifest larger than this is refused before parsing (a manifest is a few KiB).
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The plugin id, unique across both plugin folders.
    pub id: String,
    pub version: String,
    /// The WIT package version the plugin was built against; must equal the module's `engram:api-version` section and
    /// the version this host speaks.
    pub api: String,
    /// The component file, relative to the plugin folder; `None` = a manifest-only plugin.
    #[serde(default)]
    pub wasm: Option<String>,
    #[serde(default)]
    pub agent_harnesses: Vec<HarnessManifest>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarnessManifest {
    pub id: String,
    pub name: String,
    /// The CLI name, resolved on PATH.
    #[serde(default)]
    pub cli: Option<String>,
    #[serde(default)]
    pub display: Option<Display>,
    #[serde(default)]
    pub mail: Option<Mail>,
    /// No table = no terminal mode.
    #[serde(default)]
    pub terminal: Option<Terminal>,
    /// No table = no chat mode.
    #[serde(default)]
    pub chat: Option<Chat>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Display {
    /// An image file, relative to the plugin folder.
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub accent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mail {
    pub cli_entrance: bool,
    pub cli_mail: bool,
    pub mcp_terminal: McpTerminal,
    pub mcp_chat: McpChat,
    pub reads_messages: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpTerminal {
    ConfigFile,
    Args,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum McpChat {
    Acp,
    None,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terminal {
    #[serde(default)]
    pub args: Vec<String>,
    /// A `{sid}` here means Engram assigns the session id.
    #[serde(default)]
    pub new_session_args: Vec<String>,
    /// Present = the terminal mode can resume.
    #[serde(default)]
    pub resume_args: Option<Vec<String>>,
    #[serde(default)]
    pub session_id_source: Option<SessionIdSource>,
    /// How the terminal's output says whether the harness works. Absent = nothing reads it, and a stop of a terminal never asks.
    #[serde(default)]
    pub working_report: Option<WorkingReport>,
    /// How the terminal's output says that a started harness takes input; mail waits until it does, or until the agent's first tool call.
    ///   Absent = it takes input from its start.
    #[serde(default)]
    pub input_ready: Option<InputReady>,
}

/// A host mechanism by name, with vendor knowledge only in its parameters (ADR-0438 decision 6). The kind list freezes
/// with the WIT.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum SessionIdSource {
    PidJson {
        dir_env: String,
        dir_default: String,
        subdir: String,
        field: String,
    },
    HeldFileThreadId {
        dir_env: String,
        dir_default: String,
        /// Where the child's lock file sits, relative to the folder `dir_env` / `dir_default` names:
        ///   `<lock folder>/{sid}.<extension>` — plain folder names joined by `/` (no `..`, no braces), then exactly one
        ///   `{sid}` (the thread id the file is named by) and an extension of its own. Checked at parse.
        pattern: String,
    },
}

/// A host mechanism by name with the vendor's values, like [`SessionIdSource`] (the agent's `mechanisms::working_report`).
// ADR-0579
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum WorkingReport {
    /// The harness reports its state by OSC 7501. ★Not a unit variant★: serde accepts unknown keys beside one.
    Osc7501 {},
    /// It works while its title starts with one of `signs` and a space.
    TitleSign { signs: Vec<SignRange> },
}

/// A host mechanism by name with the vendor's values, like [`WorkingReport`].
// ADR-0590
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum InputReady {
    /// It takes input from the first title on that starts with one of `signs` and a space.
    TitleSign { signs: Vec<SignRange> },
}

/// Every character from `from` to `to`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignRange {
    pub from: char,
    pub to: char,
}

impl WorkingReport {
    /// The agent's rule; `Err` = no sign, or a range the wrong way round.
    pub fn rule(&self) -> Result<WorkingRule, String> {
        match self {
            WorkingReport::Osc7501 {} => Ok(WorkingRule::osc7501()),
            WorkingReport::TitleSign { signs } => WorkingRule::title_sign(char_ranges(signs)),
        }
    }
}

impl InputReady {
    /// The agent's rule; `Err` as [`WorkingReport::rule`].
    pub fn rule(&self) -> Result<InputReadyRule, String> {
        match self {
            InputReady::TitleSign { signs } => InputReadyRule::title_sign(char_ranges(signs)),
        }
    }
}

fn char_ranges(signs: &[SignRange]) -> Vec<(char, char)> {
    signs.iter().map(|range| (range.from, range.to)).collect()
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    /// A key into the plugin's runtime lock file; exactly one of `adapter` and `command`.
    #[serde(default)]
    pub adapter: Option<String>,
    /// A native ACP command.
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cli_env: Option<String>,
    #[serde(default)]
    pub env_remove: Vec<String>,
    #[serde(default)]
    pub config_options: BTreeMap<String, String>,
    /// `false` = a chat launch takes no profile extra args: one that has any is refused, and the default launch never
    ///   appends them.
    #[serde(default = "yes")]
    pub extra_args: bool,
    #[serde(default)]
    pub input_tokens: InputTokens,
    #[serde(default)]
    pub first_turn_evidence: FirstTurnEvidence,
    #[serde(default)]
    pub usage_cost: UsageCost,
}

fn yes() -> bool {
    true
}

/// How the prompt response's `usage` maps to the input token count (the agent's `acp::InputTokens`).
// ADR-0475 decision 10
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputTokens {
    #[default]
    AsSent,
    WithCache,
}

/// What commits a chat session's first turn (the agent's `acp::FirstTurnEvidence`).
// ADR-0475 decision 13
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FirstTurnEvidence {
    #[default]
    Usage,
    Update,
}

/// What a `usage_update` with a `cost` means while no prompt is in flight (the agent's `acp::UsageCost`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UsageCost {
    #[default]
    Figure,
    EndsWork,
}

impl HarnessManifest {
    /// The modes this harness offers, in a fixed order: `terminal`, then `chat`.
    pub fn modes(&self) -> Vec<&'static str> {
        let mut modes = Vec::new();
        if self.terminal.is_some() {
            modes.push("terminal");
        }
        if self.chat.is_some() {
            modes.push("chat");
        }
        modes
    }
}

/// Why a plugin file was not read or not taken; its text is shown for the plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileError {
    message: String,
    io: Option<io::ErrorKind>,
    /// The plugin folder itself could not be opened.
    at_folder: bool,
}

impl FileError {
    fn refused(message: String) -> FileError {
        FileError {
            message,
            io: None,
            at_folder: false,
        }
    }

    fn failed(message: String, error: &io::Error) -> FileError {
        FileError {
            message,
            io: Some(error.kind()),
            at_folder: false,
        }
    }

    /// The kind of the OS error that failed a step (open, metadata, read): what the file holds is unknown. `None` = the
    /// file was refused for what it is or holds — outside the plugin folder, not a regular file, over its limit, not
    /// UTF-8, not a valid manifest.
    pub fn io_kind(&self) -> Option<io::ErrorKind> {
        self.io
    }

    /// The plugin folder opened but the file is not in it. A folder that cannot be found is not this: the plugin is gone.
    pub fn file_missing(&self) -> bool {
        self.io == Some(io::ErrorKind::NotFound) && !self.at_folder
    }
}

impl fmt::Display for FileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<FileError> for String {
    fn from(error: FileError) -> String {
        error.message
    }
}

/// Whether a follow-up probe finds nothing at `path` — a link counts as something, whatever it leads to. Only `NotFound`
/// is absence; any other error is returned, and the caller counts it as a failed scan step, never as "absent".
// ADR-0469: one rule for every probe that decides "missing" over "unreadable".
pub(crate) fn probe_absent(path: &Path) -> io::Result<bool> {
    match scan_fault::check(ScanStep::Probe, path).and_then(|()| std::fs::symlink_metadata(path)) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// Reads and checks `<folder>/plugin.toml` ([`read_plugin_file`]'s rule). The error's text is shown as the plugin's load
/// error.
pub fn read_manifest(folder: &Path) -> Result<Manifest, FileError> {
    let bytes = read_plugin_file(folder, MANIFEST_FILE, MAX_MANIFEST_BYTES)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| FileError::refused(format!("{MANIFEST_FILE} is not UTF-8")))?;
    parse_manifest(&text).map_err(FileError::refused)
}

/// Reads a file of the plugin folder — the manifest or a file it names — through the handle the platform opened: its
/// final path must lie inside the plugin folder's final path (links resolved), it must be a regular file, and it may hold
/// at most `max` bytes. Opening never waits on a FIFO and no more than `max + 1` bytes are read, so a read cannot block
/// or run unbounded.
pub(crate) fn read_plugin_file(
    folder: &Path,
    relative: &str,
    max: u64,
) -> Result<Vec<u8>, FileError> {
    let (_, folder_final) = pfs::open_final(folder).map_err(|e| FileError {
        at_folder: true,
        ..FileError::failed(format!("cannot open the plugin folder: {e}"), &e)
    })?;
    let path = folder.join(relative);
    let (file, final_path) = scan_fault::check(ScanStep::ReadFile, &path)
        .and_then(|()| pfs::open_final(&path))
        .map_err(|e| FileError::failed(format!("cannot read {relative:?}: {e}"), &e))?;
    if !pfs::is_within(&final_path, &folder_final) {
        return Err(FileError::refused(format!(
            "{relative:?} resolves outside the plugin folder"
        )));
    }
    let metadata = file
        .metadata()
        .map_err(|e| FileError::failed(format!("cannot read {relative:?}: {e}"), &e))?;
    if !metadata.is_file() {
        return Err(FileError::refused(format!(
            "{relative:?} is not a regular file"
        )));
    }
    let too_big = || FileError::refused(format!("{relative:?} is over the {max}-byte limit"));
    if metadata.len() > max {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    (&file)
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| FileError::failed(format!("cannot read {relative:?}: {e}"), &e))?;
    if bytes.len() as u64 > max {
        return Err(too_big());
    }
    Ok(bytes)
}

/// Parses and checks one manifest text.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let manifest: Manifest = toml::from_str(text)
        .map_err(|e| format!("{MANIFEST_FILE}: {}", one_line(&e.to_string())))?;
    check(&manifest)?;
    Ok(manifest)
}

fn check(manifest: &Manifest) -> Result<(), String> {
    check_id("plugin id", &manifest.id)?;
    if let Some(wasm) = &manifest.wasm {
        inside_folder("wasm", wasm)?;
    }
    if manifest.agent_harnesses.is_empty() {
        return Err("the manifest declares no agent_harnesses".to_owned());
    }
    let mut seen = std::collections::BTreeSet::new();
    for harness in &manifest.agent_harnesses {
        check_id("harness id", &harness.id)?;
        if !seen.insert(harness.id.as_str()) {
            return Err(format!("harness id {:?} is declared twice", harness.id));
        }
        if harness.name.trim().is_empty() {
            return Err(format!("harness {:?} has an empty name", harness.id));
        }
        if let Some(icon) = harness.display.as_ref().and_then(|d| d.icon.as_deref()) {
            inside_folder("display.icon", icon)?;
        }
        if let Some(SessionIdSource::HeldFileThreadId {
            dir_env,
            dir_default,
            pattern,
        }) = harness
            .terminal
            .as_ref()
            .and_then(|t| t.session_id_source.as_ref())
        {
            engram_dashboard_agent::mechanisms::HeldFileThreadId::new(
                dir_env,
                dir_default,
                pattern,
            )
            .map_err(|why| format!("harness {:?}: {why}", harness.id))?;
        }
        if let Some(report) = harness
            .terminal
            .as_ref()
            .and_then(|t| t.working_report.as_ref())
        {
            report
                .rule()
                .map_err(|why| format!("harness {:?}: {why}", harness.id))?;
        }
        if let Some(ready) = harness
            .terminal
            .as_ref()
            .and_then(|t| t.input_ready.as_ref())
        {
            ready
                .rule()
                .map_err(|why| format!("harness {:?}: input_ready: {why}", harness.id))?;
        }
        if let Some(chat) = &harness.chat {
            if chat.adapter.is_some() == chat.command.is_some() {
                return Err(format!(
                    "harness {:?}: chat needs exactly one of adapter and command",
                    harness.id
                ));
            }
            if let Some(adapter) = &chat.adapter {
                check_id(&format!("harness {:?} chat adapter", harness.id), adapter)?;
            }
        }
    }
    Ok(())
}

/// Ids are words other code keys on (asset sections, preset tags, the bus): lowercase ASCII letters, digits, `-` and
/// `_`, starting with a letter or digit, and not a Windows device name.
fn check_id(what: &str, id: &str) -> Result<(), String> {
    let mut chars = id.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    let rest_ok =
        chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    // ADR-0469: a plugin id and an adapter key are folder names in the runtime store (the agent's `RuntimeKey::new`).
    if first_ok && rest_ok && id.len() <= 64 && !is_reserved_device_name(id) {
        Ok(())
    } else {
        Err(format!(
            "{what} {id:?} is not 1-64 characters of a-z, 0-9, '-' and '_' starting with a letter or digit, or names a Windows device"
        ))
    }
}

/// A file named in the manifest must stay inside the plugin folder: relative, plain names only.
fn inside_folder(key: &str, value: &str) -> Result<(), String> {
    let path = Path::new(value);
    let plain = !value.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)));
    if plain {
        Ok(())
    } else {
        Err(format!(
            "{key} {value:?} must be a relative path inside the plugin folder"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r##"
id = "builtin-agent-harnesses"
version = "0.1.0"
api = "0.1.0"
wasm = "harnesses.wasm"
[[agent_harnesses]]
id = "claude"
name = "Claude Code"
cli = "claude"
display = { icon = "claude.svg", accent = "#d97757" }
[agent_harnesses.mail]
cli_entrance = true
cli_mail = true
mcp_terminal = "config-file"
mcp_chat = "acp"
reads_messages = true
[agent_harnesses.terminal]
args = []
new_session_args = ["--session-id", "{sid}"]
resume_args = ["--resume", "{sid}"]
session_id_source = { kind = "pid-json", dir_env = "CLAUDE_CONFIG_DIR", dir_default = "~/.claude", subdir = "sessions", field = "sessionId" }
[agent_harnesses.chat]
adapter = "claude-agent-acp"
cli_env = "CLAUDE_CODE_EXECUTABLE"
env_remove = ["CLAUDECODE"]
config_options = { mode = "bypassPermissions" }
"##;

    #[test]
    fn the_trd_example_parses_with_both_modes() {
        let manifest = parse_manifest(FULL).expect("the TRD example parses");
        assert_eq!(manifest.id, "builtin-agent-harnesses");
        assert_eq!(manifest.wasm.as_deref(), Some("harnesses.wasm"));
        let claude = &manifest.agent_harnesses[0];
        assert_eq!(claude.modes(), ["terminal", "chat"]);
        assert_eq!(
            claude.terminal.as_ref().unwrap().session_id_source,
            Some(SessionIdSource::PidJson {
                dir_env: "CLAUDE_CONFIG_DIR".to_owned(),
                dir_default: "~/.claude".to_owned(),
                subdir: "sessions".to_owned(),
                field: "sessionId".to_owned(),
            })
        );
        assert_eq!(
            claude.mail.as_ref().unwrap().mcp_terminal,
            McpTerminal::ConfigFile
        );
    }

    #[test]
    fn an_unknown_key_at_any_level_is_a_load_error() {
        for (needle, replacement) in [
            ("wasm = ", "wsam = "),
            ("cli = \"claude\"", "clii = \"claude\""),
            ("cli_mail = true", "cli_mail = true\nextra = 1"),
            ("args = []", "argz = []"),
            // `legacy` named a native chat path; the key was removed (S52.5 U5b-2).
            (
                "config_options = ",
                "legacy = \"claude-stream-json\"\nconfig_options = ",
            ),
            (
                "field = \"sessionId\"",
                "field = \"sessionId\", more = \"x\"",
            ),
        ] {
            let text = FULL.replacen(needle, replacement, 1);
            assert_ne!(text, FULL, "{needle}");
            assert!(parse_manifest(&text).is_err(), "{replacement:?} parsed");
        }
    }

    #[test]
    fn a_manifest_only_plugin_has_no_wasm() {
        let manifest = parse_manifest(
            "id = \"m\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"m\"\nname = \"M\"\n",
        )
        .unwrap();
        assert_eq!(manifest.wasm, None);
        assert!(manifest.agent_harnesses[0].modes().is_empty());
    }

    #[test]
    fn checks_refuse_bad_ids_duplicates_escaping_files_and_a_two_way_chat() {
        let base = "version = \"1\"\napi = \"0.1.0\"\n";
        for (text, why) in [
            (format!("id = \"Bad\"\n{base}[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n"), "upper case"),
            (format!("id = \"p\"\n{base}[[agent_harnesses]]\nid = \"\"\nname = \"A\"\n"), "empty id"),
            (format!("id = \"p\"\n{base}[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"B\"\n"), "duplicate"),
            (format!("id = \"p\"\n{base}wasm = \"../x.wasm\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n"), "escaping wasm"),
            (format!("id = \"p\"\n{base}wasm = \"C:/x.wasm\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n"), "absolute wasm"),
            (format!("id = \"p\"\n{base}[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\ndisplay = {{ icon = \"../i.svg\" }}\n"), "escaping icon"),
            (format!("id = \"p\"\n{base}[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[agent_harnesses.chat]\nadapter = \"x\"\ncommand = \"y\"\n"), "two-way chat"),
            (format!("id = \"p\"\n{base}"), "no harnesses"),
            (format!("id = \"p\"\n{base}[[agent_harnesses]]\nid = \"a\"\nname = \" \"\n"), "blank name"),
        ] {
            assert!(parse_manifest(&text).is_err(), "{why}");
        }
    }

    #[test]
    fn the_chat_reading_keys_default_and_parse() {
        let chat = |table: &str| {
            let text = format!(
                "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[agent_harnesses.chat]\ncommand = \"x\"\n{table}"
            );
            parse_manifest(&text).map(|m| m.agent_harnesses[0].chat.clone().expect("a chat table"))
        };
        let plain = chat("").expect("parses");
        assert!(plain.extra_args);
        assert_eq!(plain.input_tokens, InputTokens::AsSent);
        assert_eq!(plain.first_turn_evidence, FirstTurnEvidence::Usage);
        assert_eq!(plain.usage_cost, UsageCost::Figure);
        let set = chat(
            "extra_args = false\ninput_tokens = \"with-cache\"\nfirst_turn_evidence = \"update\"\nusage_cost = \"ends-work\"\n",
        )
        .expect("parses");
        assert!(!set.extra_args);
        assert_eq!(set.input_tokens, InputTokens::WithCache);
        assert_eq!(set.first_turn_evidence, FirstTurnEvidence::Update);
        assert_eq!(set.usage_cost, UsageCost::EndsWork);
        assert!(chat("input_tokens = \"cached\"\n").is_err());
        assert!(chat("first_turn_evidence = \"text\"\n").is_err());
        assert!(chat("usage_cost = \"end\"\n").is_err());
    }

    /// A plugin id and a chat adapter key name folders in the runtime store, so a Windows device name is refused for
    /// them (and for harness ids, which share the rule) on every OS — the agent's `RuntimeKey::new` refuses the same.
    #[test]
    fn ids_and_adapter_keys_that_name_a_windows_device_are_refused() {
        let with = |plugin: &str, harness: &str, adapter: &str| {
            format!(
                "id = \"{plugin}\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"{harness}\"\nname = \"A\"\n[agent_harnesses.chat]\nadapter = \"{adapter}\"\n"
            )
        };
        let manifest = parse_manifest(&with("console", "nulx", "com10")).expect("not devices");
        engram_dashboard_agent::runtime::snapshot::RuntimeKey::new(
            &manifest.id,
            manifest.agent_harnesses[0]
                .chat
                .as_ref()
                .and_then(|c| c.adapter.as_deref())
                .unwrap(),
        )
        .expect("an admitted manifest yields a runtime key");
        for device in ["con", "nul", "aux", "prn", "com1", "lpt9"] {
            for (text, what) in [
                (with(device, "a", "x"), "plugin id"),
                (with("p", device, "x"), "harness id"),
                (with("p", "a", device), "chat adapter"),
            ] {
                let error = parse_manifest(&text).unwrap_err();
                assert!(
                    error.contains(what) && error.contains("Windows device"),
                    "{device}: {error}"
                );
                assert!(
                    engram_dashboard_agent::runtime::snapshot::RuntimeKey::new(device, "x")
                        .is_err(),
                    "premise: the store refuses {device}"
                );
            }
        }
    }

    #[test]
    fn a_held_file_pattern_is_checked_at_parse() {
        let with = |pattern: &str| {
            format!(
                "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[agent_harnesses.terminal]\nsession_id_source = {{ kind = \"held-file-thread-id\", dir_env = \"H\", dir_default = \"~/.h\", pattern = \"{pattern}\" }}\n"
            )
        };
        assert!(parse_manifest(&with("thread-writer-locks/{sid}.lock")).is_ok());
        for bad in [
            "../locks/{sid}.lock",
            "locks/{id}.lock",
            "locks/{sid}{sid}.lock",
            "{sid}.lock",
        ] {
            let error = parse_manifest(&with(bad)).unwrap_err();
            assert!(error.contains("pattern"), "{bad}: {error}");
        }
    }

    #[test]
    fn a_working_report_is_checked_at_parse() {
        let with = |report: &str| {
            parse_manifest(&format!(
                "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[agent_harnesses.terminal]\n{report}\n"
            ))
        };
        let read = |text: &str| {
            let manifest = with(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let terminal = manifest.agent_harnesses[0].terminal.clone();
            terminal.expect("a terminal table").working_report
        };
        assert_eq!(read(""), None);
        assert_eq!(
            read("working_report = { kind = \"osc7501\" }"),
            Some(WorkingReport::Osc7501 {})
        );
        assert_eq!(
            read("working_report = { kind = \"title-sign\", signs = [{ from = \"a\", to = \"c\" }, { from = \"*\", to = \"*\" }] }"),
            Some(WorkingReport::TitleSign {
                signs: vec![
                    SignRange { from: 'a', to: 'c' },
                    SignRange { from: '*', to: '*' }
                ]
            })
        );
        for bad in [
            "working_report = { kind = \"screen-text\" }",
            "working_report = { kind = \"osc7501\", signs = [] }",
            "working_report = { kind = \"title-sign\" }",
            "working_report = { kind = \"title-sign\", signs = [] }",
            "working_report = { kind = \"title-sign\", signs = [{ from = \"c\", to = \"a\" }] }",
            "working_report = { kind = \"title-sign\", signs = [{ from = \"\", to = \"a\" }] }",
            "working_report = { kind = \"title-sign\", signs = [{ from = \"ab\", to = \"c\" }] }",
            "working_report = { kind = \"title-sign\", signs = [{ from = \"a\" }] }",
            "working_report = { kind = \"title-sign\", signs = [{ from = \"a\", to = \"c\", step = 1 }] }",
            "working_reports = { kind = \"osc7501\" }",
        ] {
            assert!(with(bad).is_err(), "{bad} parsed");
        }
        let error = with("working_report = { kind = \"title-sign\", signs = [] }").unwrap_err();
        assert!(error.contains("harness \"a\""), "{error}");
    }

    // ADR-0590
    #[test]
    fn an_input_ready_sign_is_checked_at_parse() {
        let with = |line: &str| {
            parse_manifest(&format!(
                "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\n[agent_harnesses.terminal]\n{line}\n"
            ))
        };
        let read = |text: &str| {
            let manifest = with(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            let terminal = manifest.agent_harnesses[0].terminal.clone();
            terminal.expect("a terminal table").input_ready
        };
        assert_eq!(read(""), None);
        assert_eq!(
            read("input_ready = { kind = \"title-sign\", signs = [{ from = \"a\", to = \"c\" }, { from = \"*\", to = \"*\" }] }"),
            Some(InputReady::TitleSign {
                signs: vec![
                    SignRange { from: 'a', to: 'c' },
                    SignRange { from: '*', to: '*' }
                ]
            })
        );
        for bad in [
            "input_ready = { kind = \"osc7501\" }",
            "input_ready = { kind = \"title-sign\" }",
            "input_ready = { kind = \"title-sign\", signs = [] }",
            "input_ready = { kind = \"title-sign\", signs = [{ from = \"c\", to = \"a\" }] }",
            "input_ready = { kind = \"title-sign\", signs = [{ from = \"ab\", to = \"c\" }] }",
            "input_ready = { kind = \"title-sign\", signs = [{ from = \"a\", to = \"c\" }], after = 1 }",
            "input_ready = true",
        ] {
            assert!(with(bad).is_err(), "{bad} parsed");
        }
        let error = with("input_ready = { kind = \"title-sign\", signs = [] }").unwrap_err();
        assert!(
            error.contains("harness \"a\"") && error.contains("input_ready"),
            "{error}"
        );
    }

    #[test]
    fn the_error_text_is_one_line() {
        let error = parse_manifest("id = \"p\"\nbogus = 1\n").unwrap_err();
        assert!(!error.contains('\n'), "{error}");
        assert!(error.contains("bogus"), "{error}");
    }

    /// The load error goes into a warn log line and `harness.list`, so a control character from the manifest is escaped
    /// (here an unknown key holding an ESC, which serde names as is).
    #[test]
    fn the_error_text_escapes_control_characters() {
        let error = parse_manifest("id = \"p\"\n\"x\\u001by\" = 1\n").unwrap_err();
        assert!(!error.chars().any(char::is_control), "{error:?}");
        assert!(error.contains(r"\u{1b}"), "{error}");
    }
}
