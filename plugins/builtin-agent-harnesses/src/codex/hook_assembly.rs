//! The codex hook assembly — the one function ([`hook_assembly`]) that turns a launch's hook inputs into what codex
//! reads: the plan's hook components, the raw settings hooks lines folded with codex's own last-wins rule, and a trust
//! entry for every handler Engram writes. The check (`settings-command-line-fits`) and `materialize` call it through
//! [`super::cmdline::assembled`], so the check counts exactly what goes on the line. A port of the agent crate's
//! `backend/codex/hook_assembly.rs`.
//!
//! - **Only what codex reads is written** — codex's 14 events ([`EVENTS`]), a group's `matcher` and `hooks`, and the
//!   typed handler fields codex normalizes. A handler Engram cannot trust (another event, a type other than
//!   `command`, a field it cannot normalize) or a group whose `matcher` is not a string is left off and named in a
//!   [`CODEX_HOOKS_LEFT_OFF`] notice. Indexes in the trust keys are positions in the arrays Engram writes (an emptied
//!   group is not written), which is how codex numbers what it receives.
//! - **Raw settings hooks lines are always consumed** — every `hooks`, `hooks.<Event>` and `hooks.state` line leaves
//!   the non-hook lines and is folded, carried or left off with a notice; none is re-emitted raw. Hook output is written
//!   only when at least one group or one carried state entry would be written.
//! - **Trust is generated only for Engram's own session-flags keys** (`enabled = true` and the hash); other-source state
//!   entries of the effective raw result are carried verbatim, keys trimmed.
//! - **Pure** — a dropped raw session-flags state entry is handed back ([`HookAssembly::dropped_state_keys`]).
//!
//! Codex behaviour copied by hand from the codex source at `rust-v0.171.0` (openai/codex, Apache-2.0): the 14 events
//! and handler fields, their normalization and the hash, the matcher drop, the key (the session-flags source),
//! state-key trimming, the `-c` split and value parse and the last-wins override. A codex release that changes one of
//! them leaves an Engram hook untrusted.
// ADR-0353
// ADR-0359
// ADR-0420

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

use engram_dashboard_agent_harness_api::{ConfigOrigin, LaunchMode};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use super::cmdline::Line;
use super::{Reason, CONFIG_OVERRIDE_FLAG};
use crate::hooks;
use crate::os::{text_is_cli_safe, Os};

/// Problem code: a raw settings hooks line Engram cannot fold — its value does not parse as TOML, its path goes deeper
/// than `hooks.<Event>` / `hooks.state`, its shape is not the one codex reads, or it holds a float or a date-time.
/// `args` = `{index, line}` from [`hooks_line_readable`], or `{source, line}` from the assembly. Also a hook
/// component whose definition the host passed is not a JSON object (`{hook, definition}` — the native code never
/// receives one).
// ADR-0420
const CODEX_HOOKS_UNREADABLE: &str = "codex-hooks-unreadable";

/// Problem code: a hook line the codex terminal command line cannot carry — `args` = `{hook | source, event, why}`,
/// `why` = `odd-quotes` · `value` · `unsafe-char` (a writer-regression backstop only).
// ADR-0353
// ADR-0420
const CODEX_HOOK_LINE_REFUSED: &str = "codex-hook-line-refused";

/// Problem code: a pass-through argument sets `hooks` or `hooks.*` while the launch has hook inputs. `args` =
/// `{arg, advice}`.
// ADR-0420
const CODEX_PASSTHROUGH_HOOKS: &str = "codex-passthrough-hooks";

/// The guidance a [`CODEX_PASSTHROUGH_HOOKS`] refusal carries.
// ADR-0420: decision 11
const PASSTHROUGH_HOOKS_ADVICE: &str =
    "move this hooks line into a hook component or a codex settings asset";

/// Notice code: a hook handler or group is left off (agent `launch.rs` `CODEX_HOOKS_LEFT_OFF`).
const CODEX_HOOKS_LEFT_OFF: &str = "codex-hooks-left-off";
/// Notice code: raw settings hooks Engram trusts (agent `launch.rs` `CODEX_RAW_HOOKS_TRUSTED`).
const CODEX_RAW_HOOKS_TRUSTED: &str = "codex-raw-hooks-trusted";

/// The argument naming a hook component / a settings asset in a reason (agent `settings_check.rs`
/// `SUBJECT_HOOK_ARG` · `SUBJECT_SOURCE_ARG`) — the host carries the refusal on what it names.
const SUBJECT_HOOK_ARG: &str = "hook";
const SUBJECT_SOURCE_ARG: &str = "source";

/// codex's 14 hook events, spelled as `HookEventsToml` names them, each with its key label.
const EVENTS: [(&str, &str); 14] = [
    ("PreModelRequest", "pre_model_request"),
    ("PostModelRequest", "post_model_request"),
    ("PreToolUse", "pre_tool_use"),
    ("PermissionRequest", "permission_request"),
    ("PostToolUse", "post_tool_use"),
    ("PreCompact", "pre_compact"),
    ("PostCompact", "post_compact"),
    ("SessionStart", "session_start"),
    ("SessionEnd", "session_end"),
    ("UserPromptSubmit", "user_prompt_submit"),
    ("SubagentStart", "subagent_start"),
    ("SubagentStop", "subagent_stop"),
    ("Stop", "stop"),
    ("Interrupt", "interrupt"),
];

/// The events whose matcher codex drops before hashing.
const MATCHER_DROPPED: [&str; 5] = [
    "PreModelRequest",
    "PostModelRequest",
    "UserPromptSubmit",
    "Stop",
    "Interrupt",
];

/// The events whose `additionalContextLimit` codex keeps; on any other event it is ignored (and not hashed).
const CONTEXT_LIMIT_EVENTS: [&str; 5] = [
    "PreToolUse",
    "PostToolUse",
    "SessionStart",
    "UserPromptSubmit",
    "SubagentStart",
];

/// codex's default `additionalContextLimit` — hashed as absent.
const DEFAULT_CONTEXT_LIMIT: u64 = 2_500;

/// The events whose timeout codex defaults to 1 second and clamps to 1..=3 (every other event: 600, at least 1).
const SHORT_TIMEOUT_EVENTS: [&str; 2] = ["SessionEnd", "Interrupt"];

/// The `-c` path of the hooks table, and its state member — a member name, never an event.
const HOOKS_KEY: &str = "hooks";
const STATE_KEY: &str = "state";

/// The refusal text over the terminal budget with hook lines on the line.
// ADR-0420
pub(crate) const TERMINAL_HOOK_BUDGET_ADVICE: &str =
    "codex terminal command line limit exceeded — reduce hooks or use JSON mode";

/// Why a handler or group is left off ([`CODEX_HOOKS_LEFT_OFF`] `why`).
const WHY_EVENT: &str = "event";
const WHY_TYPE: &str = "type";
const WHY_FIELD: &str = "field";
const WHY_MATCHER: &str = "matcher";

/// What the assembly produced for one launch.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct HookAssembly {
    /// The raw settings' arguments minus their hooks lines (each line leaves with its `-c`), in order.
    pub(crate) config_args: Vec<String>,
    /// Terminal: `-c`, `hooks.<Event>=[…]` per event in sorted order, then `-c`, `hooks.state={…}` — placed right
    /// after `config_args`. Empty when nothing is written, and always in JSON mode.
    pub(crate) hook_args: Vec<String>,
    /// JSON: the thread config's `hooks` object (events and `state`). `None` when nothing is written, and always in
    /// terminal mode — never an empty object.
    pub(crate) hook_config: Option<Value>,
    /// One trust entry per handler written, in write order — what codex must list trusted and enabled.
    pub(crate) expected: Vec<TrustEntry>,
    /// [`CODEX_HOOKS_LEFT_OFF`] notices in the order met, then one [`CODEX_RAW_HOOKS_TRUSTED`].
    pub(crate) notices: Vec<Reason>,
    /// The trimmed keys of the effective raw `state` entries that name a session-flags hook — dropped, because Engram
    /// writes every session-flags entry itself.
    pub(crate) dropped_state_keys: Vec<String>,
}

/// The trust entry Engram writes for one handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TrustEntry {
    /// `<session-flags source>:<event label>:<group index>:<handler index>`, unescaped.
    pub(crate) key: String,
    /// `sha256:<hex>` — codex's hash of the normalized handler.
    pub(crate) hash: String,
    /// The hook component or settings asset the handler came from.
    pub(crate) subject: Subject,
}

/// What a notice, a refusal or a written group came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A hook component — its library path.
    Hook(String),
    /// A settings asset at its field's line.
    Source(ConfigOrigin),
    /// A raw line whose origin the caller did not give.
    Unnamed,
}

impl Subject {
    /// A reason of `code` with `args` (an object) plus the subject's key (`hook` or `source`), and the field's line
    /// for a settings asset.
    fn reason(&self, code: &str, args: Value) -> Reason {
        let Value::Object(mut args) = args else {
            unreachable!("reason args are built as objects");
        };
        let line = match self {
            Subject::Hook(path) => {
                args.insert(SUBJECT_HOOK_ARG.to_owned(), json!(path));
                None
            }
            Subject::Source(origin) => {
                args.insert(SUBJECT_SOURCE_ARG.to_owned(), json!(origin.source));
                origin.line
            }
            Subject::Unnamed => None,
        };
        Reason::new(code, Value::Object(args), line)
    }
}

/// The session-flags layer's source path as codex spells it in a trust key (it hard-codes a `C:` root on Windows).
pub(crate) fn session_flags_source(os: Os) -> &'static str {
    if os.windows_paths() {
        r"C:\<session-flags>\config.toml"
    } else {
        "/<session-flags>/config.toml"
    }
}

/// The assembly for `line` (the same input the check counts): `config_args` with their origins, the pass-through
/// `extra_args`, the plan's `hooks` and the mode. `Err`, in this order:
/// - [`CODEX_PASSTHROUGH_HOOKS`] — a hook component is attached or a raw settings line is a hooks line, and a
///   pass-through argument sets `hooks` (decided on the inputs, whatever is written);
/// - [`CODEX_HOOKS_UNREADABLE`] — a raw hooks line Engram cannot fold, on its settings asset;
/// - `hook-path-unsafe` — a component's placeholder rewrite refused ([`hooks::rewrite`]);
/// - [`CODEX_HOOK_LINE_REFUSED`] — terminal only: a written group or state entry the line cannot carry.
// ADR-0420
pub(crate) fn hook_assembly(os: Os, line: &Line<'_>) -> Result<HookAssembly, Reason> {
    let (config_args, raw_lines) = split_hooks_lines(line.config_args, line.config_origins);
    if !line.hooks.is_empty() || !raw_lines.is_empty() {
        if let Some(arg) = passthrough_hooks_arg(line.extra_args) {
            return Err(Reason::new(
                CODEX_PASSTHROUGH_HOOKS,
                json!({ "arg": arg, "advice": PASSTHROUGH_HOOKS_ADVICE }),
                None,
            ));
        }
    }
    let mut built = Built::default();
    let mut carried: Vec<Carried> = Vec::new();
    let mut dropped_state_keys = Vec::new();
    for (name, member) in fold(&raw_lines)? {
        if name == STATE_KEY {
            (carried, dropped_state_keys) = carried_state(os, &member.value, &member.subject);
        } else {
            built.event(os, &member.subject, &name, &member.value);
        }
    }
    for hook in line.hooks {
        let subject = Subject::Hook(hook.path.clone());
        let definition: Map<String, Value> =
            serde_json::from_str(&hook.definition_json).map_err(|_| {
                subject.reason(
                    CODEX_HOOKS_UNREADABLE,
                    json!({ "definition": "not a JSON object" }),
                )
            })?;
        let definition = hooks::rewrite(os, &hook.path, &hook.dir, &definition)
            .map_err(|refused| Reason::new(refused.code, refused.args, None))?;
        for (event, groups) in &definition {
            built.event(os, &subject, event, groups);
        }
    }
    let expected = built.trust_entries(os);
    let (mut hook_args, mut hook_config) = (Vec::new(), None);
    if !built.events.is_empty() || !carried.is_empty() {
        match line.mode {
            LaunchMode::Terminal => {
                hook_args = terminal_lines(&built, &expected, &carried)?;
            }
            LaunchMode::Chat => {
                hook_config = Some(thread_config(&built, &expected, &carried));
            }
        }
    }
    let trusted = raw_trusted_notice(&built);
    let mut notices = built.left_off;
    notices.extend(trusted);
    Ok(HookAssembly {
        config_args,
        hook_args,
        hook_config,
        expected,
        notices,
        dropped_state_keys,
    })
}

/// Whether one raw codex `-c` line is a hooks line (`hooks`, `hooks.<name>` or deeper) — the one predicate that both
/// splits the hooks lines out of `config_args` here and exempts them from `cmdline::config_args`'s line guard.
// ADR-0420
pub(crate) fn is_hooks_line(line: &str) -> bool {
    hooks_path(line).is_some()
}

/// Whether one raw codex `-c` line (at `index` of its raw value) is either not a hooks line or one Engram can fold.
/// `Err` = [`CODEX_HOOKS_UNREADABLE`] `{index, line}`.
// ADR-0420
pub(crate) fn hooks_line_readable(index: usize, line: &str) -> Result<(), Reason> {
    read_hooks_line(line).map(|_| ()).map_err(|()| {
        Reason::new(
            CODEX_HOOKS_UNREADABLE,
            json!({ "index": index, "line": line }),
            None,
        )
    })
}

// ── raw settings hooks lines ─────────────────────────────────────────────────────

/// Where a raw hooks line writes in the `hooks` table.
#[derive(Debug, Clone, PartialEq, Eq)]
enum HooksPath {
    /// `hooks` — replaces the whole table.
    Table,
    /// `hooks.<name>` — one member (an event, or `state`).
    Member(String),
}

/// `config_args` split into the non-hook arguments and the hooks lines (each leaving with its `-c`), each line with
/// the origin at its own index.
fn split_hooks_lines(
    config_args: &[String],
    config_origins: &[ConfigOrigin],
) -> (Vec<String>, Vec<(String, Subject)>) {
    let mut kept = Vec::new();
    let mut raw = Vec::new();
    for (pair_index, pair) in config_args.chunks(2).enumerate() {
        match pair {
            [flag, value] if flag == CONFIG_OVERRIDE_FLAG && is_hooks_line(value) => {
                let subject = config_origins
                    .get(pair_index * 2 + 1)
                    .map_or(Subject::Unnamed, |origin| Subject::Source(origin.clone()));
                raw.push((value.clone(), subject));
            }
            _ => kept.extend(pair.iter().cloned()),
        }
    }
    (kept, raw)
}

/// The path of a hooks line, `None` for any other line: the key (before the first `=`) is trimmed, then split on `.`
/// with segments untrimmed and case kept, as codex does. `Some(Err(()))` = a deeper path, which cannot be folded.
fn hooks_path(line: &str) -> Option<Result<HooksPath, ()>> {
    let (key, _) = line.split_once('=')?;
    let mut segments = key.trim().split('.');
    if segments.next() != Some(HOOKS_KEY) {
        return None;
    }
    Some(match (segments.next(), segments.next()) {
        (None, _) => Ok(HooksPath::Table),
        (Some(name), None) => Ok(HooksPath::Member(name.to_owned())),
        (Some(_), Some(_)) => Err(()),
    })
}

/// A raw line read: `Ok(None)` = not a hooks line; `Err(())` = a hooks line Engram cannot fold.
fn read_hooks_line(line: &str) -> Result<Option<(HooksPath, Value)>, ()> {
    let (Some(path), Some((_, text))) = (hooks_path(line), line.split_once('=')) else {
        return Ok(None);
    };
    let path = path?;
    // codex parses the trimmed value as `_x_ = <value>`; a value that does not parse becomes a string there, which
    //   its hooks table cannot hold.
    let table: toml::Table = toml::from_str(&format!("_x_ = {}", text.trim())).map_err(|_| ())?;
    let value = json_of(table.get("_x_").ok_or(())?).ok_or(())?;
    let readable = match &path {
        HooksPath::Table => value
            .as_object()
            .is_some_and(|members| members.iter().all(|(name, v)| member_readable(name, v))),
        HooksPath::Member(name) => member_readable(name, &value),
    };
    if readable {
        Ok(Some((path, value)))
    } else {
        Err(())
    }
}

/// A TOML value as JSON — `None` for a float or a date-time, which no codex hook field holds and the line writer does
/// not write.
fn json_of(value: &toml::Value) -> Option<Value> {
    Some(match value {
        toml::Value::String(text) => Value::String(text.clone()),
        toml::Value::Integer(number) => Value::from(*number),
        toml::Value::Boolean(flag) => Value::Bool(*flag),
        toml::Value::Array(items) => {
            Value::Array(items.iter().map(json_of).collect::<Option<_>>()?)
        }
        toml::Value::Table(table) => Value::Object(
            table
                .iter()
                .map(|(key, v)| Some((key.clone(), json_of(v)?)))
                .collect::<Option<_>>()?,
        ),
        toml::Value::Float(_) | toml::Value::Datetime(_) => return None,
    })
}

/// Whether one member of the hooks table has the shape the assembly folds: `state` a table of tables with no two keys
/// equal after trimming; one of the 14 events an array of group tables whose `hooks` (if present) is an array of
/// tables. Another event name is left off whole, whatever it holds.
fn member_readable(name: &str, value: &Value) -> bool {
    if name == STATE_KEY {
        let Some(entries) = value.as_object() else {
            return false;
        };
        let mut seen = HashSet::new();
        return entries
            .iter()
            .all(|(key, entry)| entry.is_object() && seen.insert(key.trim()));
    }
    if event_label(name).is_none() {
        return true;
    }
    value.as_array().is_some_and(|groups| {
        groups.iter().all(|group| {
            group
                .as_object()
                .is_some_and(|group| match group.get(HOOKS_KEY) {
                    None => true,
                    Some(handlers) => handlers
                        .as_array()
                        .is_some_and(|handlers| handlers.iter().all(Value::is_object)),
                })
        })
    })
}

/// One member of the effective hooks table and the line that set it.
struct Member {
    value: Value,
    subject: Subject,
}

/// codex's last-wins over every raw hooks line (attach order, then file order): a `hooks` line replaces the whole
/// table, `state` included; a `hooks.<name>` line sets that member. The effective members, by name.
fn fold(raw_lines: &[(String, Subject)]) -> Result<BTreeMap<String, Member>, Reason> {
    let mut table = BTreeMap::new();
    for (text, subject) in raw_lines {
        let Ok(Some((path, value))) = read_hooks_line(text) else {
            return Err(subject.reason(CODEX_HOOKS_UNREADABLE, json!({ "line": text })));
        };
        let member = |value| Member {
            value,
            subject: subject.clone(),
        };
        match (path, value) {
            (HooksPath::Table, Value::Object(members)) => {
                table = members
                    .into_iter()
                    .map(|(name, value)| (name, member(value)))
                    .collect();
            }
            (HooksPath::Table, _) => unreachable!("read_hooks_line checked the table"),
            (HooksPath::Member(name), value) => {
                table.insert(name, member(value));
            }
        }
    }
    Ok(table)
}

/// One carried state entry: its trimmed key, its value and the settings asset it came from.
type Carried = (String, Value, Subject);

/// The other-source entries of the effective raw `state`, keys trimmed, and the trimmed keys dropped. An entry whose
/// trimmed key is a session-flags key is dropped: Engram rebuilds every session-flags position. An empty key is dropped
/// as codex drops it (not reported).
// ADR-0420
fn carried_state(os: Os, state: &Value, subject: &Subject) -> (Vec<Carried>, Vec<String>) {
    let session_flags = format!("{}:", session_flags_source(os));
    let mut carried = Vec::new();
    let mut dropped = Vec::new();
    for (key, entry) in state.as_object().into_iter().flatten() {
        let key = key.trim();
        if key.is_empty() {
            continue;
        }
        if key.starts_with(&session_flags) {
            dropped.push(key.to_owned());
            continue;
        }
        carried.push((key.to_owned(), entry.clone(), subject.clone()));
    }
    (carried, dropped)
}

// ── groups, handlers and trust ───────────────────────────────────────────────────

/// One group as written: its subject, its matcher and the handlers kept.
struct Group {
    subject: Subject,
    matcher: Option<String>,
    handlers: Vec<Handler>,
}

/// One `command` handler with the fields codex reads, as given (`None` = absent or `null`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Handler {
    command: String,
    command_windows: Option<String>,
    timeout: Option<u64>,
    is_async: Option<bool>,
    status_message: Option<String>,
    context_limit: Option<u64>,
}

/// The groups written per event (sorted by event name) and the left-off notices met on the way.
#[derive(Default)]
struct Built {
    events: BTreeMap<&'static str, Vec<Group>>,
    left_off: Vec<Reason>,
    /// The key of every notice in `left_off` ([`notice_key`]) — the duplicate check stays O(log n) per notice, so a
    /// definition with thousands of unknown event names cannot spend the call's fuel on a quadratic scan.
    left_off_keys: BTreeSet<NoticeKey>,
}

/// A notice's identity for the duplicate check: its code, its args as JSON text (keys sorted) and its line.
type NoticeKey = (String, String, Option<u32>);

fn notice_key(notice: &Reason) -> NoticeKey {
    (notice.code.clone(), notice.args.to_string(), notice.line)
}

impl Built {
    /// One event of one subject: its groups appended after what is there (raw groups come first, then components in
    /// plan order).
    fn event(&mut self, os: Os, subject: &Subject, event: &str, groups: &Value) {
        let Some((name, _)) = EVENTS.iter().find(|(name, _)| *name == event) else {
            self.leave_off(subject, WHY_EVENT, event);
            return;
        };
        let Some(groups) = groups.as_array() else {
            self.leave_off(subject, WHY_FIELD, event);
            return;
        };
        for group in groups {
            let Some(group) = group.as_object() else {
                self.leave_off(subject, WHY_FIELD, event);
                continue;
            };
            let matcher = match group.get("matcher") {
                None | Some(Value::Null) => None,
                Some(Value::String(matcher)) => Some(matcher.clone()),
                Some(_) => {
                    self.leave_off(subject, WHY_MATCHER, event);
                    continue;
                }
            };
            let handlers = match group.get(HOOKS_KEY) {
                None => &[][..],
                Some(Value::Array(handlers)) => handlers,
                Some(_) => {
                    self.leave_off(subject, WHY_FIELD, event);
                    continue;
                }
            };
            let mut kept = Vec::new();
            for handler in handlers {
                match checked_handler(os, handler) {
                    Ok(handler) => kept.push(handler),
                    Err(why) => self.leave_off(subject, why, event),
                }
            }
            if !kept.is_empty() {
                self.events.entry(name).or_default().push(Group {
                    subject: subject.clone(),
                    matcher,
                    handlers: kept,
                });
            }
        }
    }

    fn leave_off(&mut self, subject: &Subject, why: &str, event: &str) {
        let notice = subject.reason(CODEX_HOOKS_LEFT_OFF, json!({ "why": why, "event": event }));
        // The set holds what the Vec holds; the Vec keeps the order met.
        if self.left_off_keys.insert(notice_key(&notice)) {
            self.left_off.push(notice);
        }
    }

    /// One entry per written handler, in write order (events sorted, then group, then handler).
    fn trust_entries(&self, os: Os) -> Vec<TrustEntry> {
        let mut entries = Vec::new();
        for (event, groups) in &self.events {
            for (group_index, group) in groups.iter().enumerate() {
                for (handler_index, handler) in group.handlers.iter().enumerate() {
                    entries.push(TrustEntry {
                        key: trust_key(os, event, group_index, handler_index),
                        hash: trust_hash(os, event, group.matcher.as_deref(), handler),
                        subject: group.subject.clone(),
                    });
                }
            }
        }
        entries
    }
}

/// A handler Engram can trust, or why it is left off: `type` must be `"command"`; `command` a string, and the command
/// codex runs here (`commandWindows` on Windows when set) not blank; `commandWindows` (or its alias
/// `command_windows`, not both) and `statusMessage` strings; `timeout` and `additionalContextLimit` integers from 0 to
/// `i64::MAX`; `async` a boolean. `null` counts as absent where codex reads an optional field. The strictness is the
/// point — on one type error codex drops the whole session-flags `hooks` table.
// ADR-0420
fn checked_handler(os: Os, handler: &Value) -> Result<Handler, &'static str> {
    let fields = handler.as_object().ok_or(WHY_FIELD)?;
    if fields.get("type").and_then(Value::as_str) != Some("command") {
        return Err(WHY_TYPE);
    }
    let command = fields
        .get("command")
        .and_then(Value::as_str)
        .ok_or(WHY_FIELD)?;
    let command_windows = match (fields.get("commandWindows"), fields.get("command_windows")) {
        (Some(_), Some(_)) => return Err(WHY_FIELD),
        (Some(value), None) | (None, Some(value)) => optional_text(value)?,
        (None, None) => None,
    };
    let is_async = match fields.get("async") {
        None => None,
        Some(Value::Bool(flag)) => Some(*flag),
        Some(_) => return Err(WHY_FIELD),
    };
    let handler = Handler {
        command: command.to_owned(),
        command_windows,
        timeout: optional(fields, "timeout", optional_count)?,
        is_async,
        status_message: optional(fields, "statusMessage", optional_text)?,
        context_limit: optional(fields, "additionalContextLimit", optional_count)?,
    };
    if handler.run_command(os).trim().is_empty() {
        return Err(WHY_FIELD);
    }
    Ok(handler)
}

/// An optional field read by `read` — absent is `None`.
fn optional<T>(
    fields: &Map<String, Value>,
    name: &str,
    read: fn(&Value) -> Result<Option<T>, &'static str>,
) -> Result<Option<T>, &'static str> {
    fields.get(name).map_or(Ok(None), read)
}

fn optional_text(value: &Value) -> Result<Option<String>, &'static str> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => Ok(Some(text.clone())),
        _ => Err(WHY_FIELD),
    }
}

/// An integer codex reads as `u64` / `usize` that its TOML can hold (at most `i64::MAX`).
fn optional_count(value: &Value) -> Result<Option<u64>, &'static str> {
    match value {
        Value::Null => Ok(None),
        Value::Number(number) => number
            .as_u64()
            .filter(|count| i64::try_from(*count).is_ok())
            .map(Some)
            .ok_or(WHY_FIELD),
        _ => Err(WHY_FIELD),
    }
}

impl Handler {
    /// The command codex runs on this host: `commandWindows` on Windows when set, else `command`.
    fn run_command(&self, os: Os) -> &str {
        match (&self.command_windows, os.windows_paths()) {
            (Some(windows), true) => windows,
            _ => &self.command,
        }
    }

    /// The handler as written: the fields codex reads, as given.
    fn written(&self) -> Value {
        let mut fields = Map::new();
        fields.insert("type".to_owned(), json!("command"));
        fields.insert("command".to_owned(), json!(self.command));
        let optional = [
            (
                "commandWindows",
                self.command_windows.as_ref().map(|v| json!(v)),
            ),
            ("timeout", self.timeout.map(|v| json!(v))),
            ("async", self.is_async.map(|v| json!(v))),
            (
                "statusMessage",
                self.status_message.as_ref().map(|v| json!(v)),
            ),
            (
                "additionalContextLimit",
                self.context_limit.map(|v| json!(v)),
            ),
        ];
        for (name, value) in optional {
            if let Some(value) = value {
                fields.insert(name.to_owned(), value);
            }
        }
        Value::Object(fields)
    }
}

/// The key label of one of codex's 14 events.
fn event_label(event: &str) -> Option<&'static str> {
    EVENTS
        .iter()
        .find(|(name, _)| *name == event)
        .map(|(_, label)| *label)
}

/// The trust key — `<session-flags source>:<event label>:<group index>:<handler index>`.
fn trust_key(os: Os, event: &str, group_index: usize, handler_index: usize) -> String {
    let label = event_label(event).expect("only codex's 14 events are written");
    format!(
        "{}:{label}:{group_index}:{handler_index}",
        session_flags_source(os)
    )
}

/// codex's normalized identity of one handler, as the compact JSON it hashes: `{event_name, matcher?, hooks:
/// [handler]}` with every object key sorted. The handler: `command` = the command run here (`commandWindows` itself
/// dropped); `timeout` always (SessionEnd / Interrupt: given or 1, clamped to 1..=3; others: given or 600, at least 1);
/// `async` always, as configured; `statusMessage` if set; `additionalContextLimit` only on the five events that keep
/// it, and only when not 2500; `type`. The matcher is kept as written except on the five events that drop it.
// Behaviour mirrors codex-rs/hooks/src/engine/discovery.rs append_matcher_groups · hook_hash @ rust-v0.171.0 (Apache-2.0).
fn identity_text(os: Os, event: &str, matcher: Option<&str>, handler: &Handler) -> String {
    let timeout = if SHORT_TIMEOUT_EVENTS.contains(&event) {
        handler.timeout.unwrap_or(1).clamp(1, 3)
    } else {
        handler.timeout.unwrap_or(600).max(1)
    };
    let mut normalized = Map::new();
    normalized.insert("type".to_owned(), json!("command"));
    normalized.insert("command".to_owned(), json!(handler.run_command(os)));
    normalized.insert("timeout".to_owned(), json!(timeout));
    normalized.insert("async".to_owned(), json!(handler.is_async.unwrap_or(false)));
    if let Some(message) = &handler.status_message {
        normalized.insert("statusMessage".to_owned(), json!(message));
    }
    if let Some(limit) = handler
        .context_limit
        .filter(|limit| CONTEXT_LIMIT_EVENTS.contains(&event) && *limit != DEFAULT_CONTEXT_LIMIT)
    {
        normalized.insert("additionalContextLimit".to_owned(), json!(limit));
    }
    let mut identity = Map::new();
    identity.insert(
        "event_name".to_owned(),
        json!(event_label(event).expect("only codex's 14 events are hashed")),
    );
    if let Some(matcher) = matcher.filter(|_| !MATCHER_DROPPED.contains(&event)) {
        identity.insert("matcher".to_owned(), json!(matcher));
    }
    identity.insert("hooks".to_owned(), json!([normalized]));
    let mut identity = Value::Object(identity);
    identity.sort_all_objects();
    identity.to_string()
}

/// `sha256:` + the lowercase hex sha256 of [`identity_text`].
// Behaviour mirrors codex-rs/config/src/fingerprint.rs version_for_toml @ rust-v0.171.0 (Apache-2.0).
fn trust_hash(os: Os, event: &str, matcher: Option<&str>, handler: &Handler) -> String {
    format!(
        "sha256:{}",
        sha256_hex(identity_text(os, event, matcher, handler).as_bytes())
    )
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

impl Group {
    fn written(&self) -> Value {
        let mut group = Map::new();
        if let Some(matcher) = &self.matcher {
            group.insert("matcher".to_owned(), json!(matcher));
        }
        group.insert(
            HOOKS_KEY.to_owned(),
            Value::Array(self.handlers.iter().map(Handler::written).collect()),
        );
        Value::Object(group)
    }
}

/// Engram's own state entry for one handler: `enabled = true` overrides a stale user-layer `enabled = false` on the
/// same session-flags key (codex merges state per key and field).
fn own_state_entry(entry: &TrustEntry) -> Value {
    json!({ "enabled": true, "trusted_hash": entry.hash })
}

/// The JSON thread config `hooks` object: each written event's groups, and `state`.
fn thread_config(built: &Built, expected: &[TrustEntry], carried: &[Carried]) -> Value {
    let mut config = Map::new();
    for (event, groups) in &built.events {
        config.insert(
            (*event).to_owned(),
            Value::Array(groups.iter().map(Group::written).collect()),
        );
    }
    let mut state = Map::new();
    for entry in expected {
        state.insert(entry.key.clone(), own_state_entry(entry));
    }
    for (key, entry, _) in carried {
        state.insert(key.clone(), entry.clone());
    }
    config.insert(STATE_KEY.to_owned(), Value::Object(state));
    Value::Object(config)
}

/// The terminal lines: one `hooks.<Event>=[…]` per written event (sorted), then one `hooks.state={…}` — codex keeps
/// only the last line for a repeated path, so every entry goes in one state line. Every group and every state entry
/// passes the guard on its own, so the whole line does.
// ADR-0353
fn terminal_lines(
    built: &Built,
    expected: &[TrustEntry],
    carried: &[Carried],
) -> Result<Vec<String>, Reason> {
    let mut args = Vec::new();
    for (event, groups) in &built.events {
        let pieces = groups
            .iter()
            .map(|group| guarded(&group.written(), &group.subject, event))
            .collect::<Result<Vec<_>, _>>()?;
        args.push(CONFIG_OVERRIDE_FLAG.to_owned());
        args.push(format!("{HOOKS_KEY}.{event}=[{}]", pieces.join(",")));
    }
    let own = expected
        .iter()
        .map(|entry| (&entry.key, own_state_entry(entry), &entry.subject));
    let raw = carried
        .iter()
        .map(|(key, entry, subject)| (key, entry.clone(), subject));
    let mut entries = Vec::with_capacity(expected.len() + carried.len());
    for (key, entry, subject) in own.chain(raw) {
        let entry = format!(
            "{}={}",
            toml_key(key),
            toml_text(&entry, subject, STATE_KEY)?
        );
        guard(&entry, subject, STATE_KEY)?;
        entries.push(entry);
    }
    args.push(CONFIG_OVERRIDE_FLAG.to_owned());
    args.push(format!("{HOOKS_KEY}.{STATE_KEY}={{{}}}", entries.join(",")));
    Ok(args)
}

/// `value` as TOML that passes the guard; refused as [`CODEX_HOOK_LINE_REFUSED`] otherwise.
fn guarded(value: &Value, subject: &Subject, event: &str) -> Result<String, Reason> {
    let text = toml_text(value, subject, event)?;
    guard(&text, subject, event)?;
    Ok(text)
}

fn toml_text(value: &Value, subject: &Subject, event: &str) -> Result<String, Reason> {
    let mut text = String::new();
    toml_value(value, &mut text).map_err(|()| {
        subject.reason(
            CODEX_HOOK_LINE_REFUSED,
            json!({ "event": event, "why": "value" }),
        )
    })?;
    Ok(text)
}

/// The codex `-c` guard on one piece of a hook line: [`text_is_cli_safe`] and an even `"` count (as
/// `cmdline::config_args`). After the writer's escapes only an odd `"` count trips it from input; `unsafe-char` is the
/// backstop for a writer regression.
fn guard(text: &str, subject: &Subject, event: &str) -> Result<(), Reason> {
    let why = if !text_is_cli_safe(text) {
        "unsafe-char"
    } else if text.matches('"').count() % 2 == 1 {
        "odd-quotes"
    } else {
        return Ok(());
    };
    Err(subject.reason(
        CODEX_HOOK_LINE_REFUSED,
        json!({ "event": event, "why": why }),
    ))
}

/// [`CODEX_RAW_HOOKS_TRUSTED`] `{settings: [{source, digest}]}` — each settings asset with at least one written group,
/// in write order, with the first 16 hex digits of a sha256 over its written groups. `None` when no raw group is
/// written.
// ADR-0420
fn raw_trusted_notice(built: &Built) -> Option<Reason> {
    let mut sources: Vec<(&str, Vec<Value>)> = Vec::new();
    for (event, groups) in &built.events {
        for group in groups {
            let Subject::Source(origin) = &group.subject else {
                continue;
            };
            let written = json!({ "event": event, "group": group.written() });
            match sources
                .iter_mut()
                .find(|(source, _)| *source == origin.source)
            {
                Some((_, groups)) => groups.push(written),
                None => sources.push((&origin.source, vec![written])),
            }
        }
    }
    if sources.is_empty() {
        return None;
    }
    let settings: Vec<Value> = sources
        .into_iter()
        .map(|(source, groups)| {
            let digest = sha256_hex(Value::Array(groups).to_string().as_bytes());
            json!({ "source": source, "digest": &digest[..16] })
        })
        .collect();
    Some(Reason::new(
        CODEX_RAW_HOOKS_TRUSTED,
        json!({ "settings": settings }),
        None,
    ))
}

// ── the TOML writer ──────────────────────────────────────────────────────────────

/// The characters the writer always writes as `\u00XX`, in keys and string values alike: cmd's `% & ^ | < >` and
/// `!` (cmd drops `!…!` under `DelayedExpansion`). Escaped, not refused — cmd sees the line before codex's TOML
/// parser decodes it, and codex hashes the decoded value as Engram does.
// ADR-0420
const CMD_ESCAPED: [char; 7] = ['%', '&', '^', '|', '<', '>', '!'];

/// One value as TOML: every key a quoted basic key ([`toml_key`]); a string as a literal `'…'` unless it holds `'`, a
/// control character or one of [`CMD_ESCAPED`], then a basic string ([`basic_string`]); integers; booleans; arrays;
/// inline tables. `Err` = a `null` or a number that is not an integer TOML holds.
// ADR-0420
fn toml_value(value: &Value, out: &mut String) -> Result<(), ()> {
    match value {
        Value::Null => return Err(()),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            let integer = number.as_i64().ok_or(())?;
            let _ = write!(out, "{integer}");
        }
        Value::String(text)
            if text.contains('\'')
                || text.contains(CMD_ESCAPED)
                || text.chars().any(char::is_control) =>
        {
            basic_string(text, out);
        }
        Value::String(text) => {
            out.push('\'');
            out.push_str(text);
            out.push('\'');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                toml_value(item, out)?;
            }
            out.push(']');
        }
        Value::Object(fields) => {
            out.push('{');
            for (index, (key, field)) in fields.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&toml_key(key));
                out.push('=');
                toml_value(field, out)?;
            }
            out.push('}');
        }
    }
    Ok(())
}

/// A key as a TOML basic string — so the session-flags source (`<session-flags>`) is written with `<` and `>` escaped
/// and passes the cmd guard.
fn toml_key(key: &str) -> String {
    let mut out = String::new();
    basic_string(key, &mut out);
    out
}

/// `text` as a TOML basic string: `"` and the backslash escaped, a control character never raw (cmd cuts the line at
/// a real LF), and [`CMD_ESCAPED`] as `\u00XX`, which TOML decodes to the character itself.
fn basic_string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if CMD_ESCAPED.contains(&c) || c.is_control() => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

// ── pass-through ─────────────────────────────────────────────────────────────────

/// The first pass-through override that sets `hooks` or `hooks.*`, read the way codex's clap reads `-c` / `--config`:
/// the next element after `-c` or `--config`, the rest after `--config=`, or the rest after `-c` with one leading `=`
/// stripped (`-c=k=v`, `-ck=v`); nothing after `--`. The key (before the first `=`) is trimmed and matches when its
/// first `.`-segment is `hooks`.
// ADR-0420
fn passthrough_hooks_arg(extra_args: &[String]) -> Option<&str> {
    let mut args = extra_args.iter();
    while let Some(arg) = args.next() {
        let value = match arg.as_str() {
            "--" => return None,
            "-c" | "--config" => args.next()?.as_str(),
            other => match (other.strip_prefix("--config="), other.strip_prefix("-c")) {
                (Some(value), _) => value,
                (None, Some(rest)) => rest.strip_prefix('=').unwrap_or(rest),
                (None, None) => continue,
            },
        };
        let key = value.split_once('=').map_or(value, |(key, _)| key).trim();
        if key.split('.').next() == Some(HOOKS_KEY) {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn the_pass_through_hooks_override_is_read_in_every_clap_spelling() {
        for args in [
            &["-c", "hooks.Stop=[]"][..],
            &["--config", " hooks =x"],
            &["--config=hooks.state={}"],
            &["-c=hooks=x"],
            &["-chooks.Stop=[]"],
        ] {
            assert!(passthrough_hooks_arg(&strings(args)).is_some(), "{args:?}");
        }
        for args in [&["--", "-c", "hooks=x"][..], &["-c", "hooksy=x"], &["-c"]] {
            assert_eq!(passthrough_hooks_arg(&strings(args)), None, "{args:?}");
        }
    }

    #[test]
    fn the_writer_escapes_cmd_characters_and_keeps_plain_strings_literal() {
        let mut out = String::new();
        toml_value(&json!({ "a b": ["x", "it's", "50%", 3, true] }), &mut out).unwrap();
        assert_eq!(out, r#"{"a b"=['x',"it's","50\u0025",3,true]}"#);
        assert_eq!(toml_key(r"C:\<s>"), r#""C:\\\u003cs\u003e""#);
        assert!(toml_value(&json!(1.5), &mut String::new()).is_err());
        assert!(toml_value(&Value::Null, &mut String::new()).is_err());
    }

    #[test]
    fn a_hooks_line_is_readable_only_in_the_shape_codex_folds() {
        assert!(read_hooks_line("model=o3").unwrap().is_none());
        assert!(
            read_hooks_line("hooks.Stop=[{hooks=[{type='command',command='x'}]}]")
                .unwrap()
                .is_some()
        );
        assert!(read_hooks_line("hooks.Unknown=42").unwrap().is_some());
        for odd in [
            "hooks.Stop.x=1",
            "hooks.Stop=[{hooks=[1]}]",
            "hooks.Stop=[{timeout=1.5}]",
            "hooks.state={' a'={}, 'a '={}}",
            "hooks=[1",
        ] {
            assert!(read_hooks_line(odd).is_err(), "{odd}");
        }
    }

    /// A definition with thousands of unknown event names leaves one notice per (component, event), in the order met —
    /// and the duplicate check stays cheap (a quadratic scan here could spend the call's fuel and disable the plugin).
    #[test]
    fn thousands_of_unknown_events_leave_one_notice_each_in_order() {
        use crate::codex::cmdline::Line;
        use engram_dashboard_agent_harness_api::HookRef;

        const N: usize = 20_000;
        let definition: Map<String, Value> = (0..N)
            .map(|i| (format!("Unknown{i:05}"), json!([])))
            .collect();
        let definition_json = Value::Object(definition).to_string();
        let hook = |path: &str| HookRef {
            path: path.to_owned(),
            dir: r"C:\hooks\h".to_owned(),
            definition_json: definition_json.clone(),
        };
        // The same component twice: its notices are met twice and kept once.
        let hooks = vec![hook("hooks/a"), hook("hooks/a"), hook("hooks/b")];
        let line = Line {
            mode: LaunchMode::Chat,
            cwd: r"C:\w",
            extra_args: &[],
            config_args: &[],
            config_origins: &[],
            hooks: &hooks,
            instructions: None,
        };
        let notices = hook_assembly(Os::Windows, &line).unwrap().notices;
        assert_eq!(notices.len(), 2 * N);
        assert_eq!(notices[0].args["event"], "Unknown00000");
        assert_eq!(notices[0].args["hook"], "hooks/a");
        assert_eq!(notices[N - 1].args["event"], format!("Unknown{:05}", N - 1));
        assert_eq!(notices[N].args["hook"], "hooks/b");
        assert!(notices
            .iter()
            .all(|notice| notice.code == CODEX_HOOKS_LEFT_OFF));
    }

    #[test]
    fn the_session_flags_source_follows_the_os() {
        assert_eq!(
            session_flags_source(Os::Windows),
            r"C:\<session-flags>\config.toml"
        );
        assert_eq!(
            session_flags_source(Os::Linux),
            "/<session-flags>/config.toml"
        );
    }
}
