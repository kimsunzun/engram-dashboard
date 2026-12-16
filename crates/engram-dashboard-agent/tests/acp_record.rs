//! The sanitizing ACP recorder (TRD S52.5 §16, §13): drives the pinned adapters from the shared live runtime
//! (`support/live_data.rs`) with the user's own CLIs, and writes what went over the wire as the ACP fixtures under
//! `tests/fixtures/acp/{claude,codex}/` — one JSON object per line, `{"dir": "out" | "in", "msg": <one JSON-RPC message>}`, the
//! `acp/map.rs` goldens' input. The client side writes what the link writes (the setup request shapes are pinned against the
//! link's own serializer by `acp/schema.rs`'s fixture tests).
//!
//! Scenes: claude — a bypass session (`session-new`, `prompt-turn`, `cancel` of a running Bash tool), `session-load` and
//! `session-resume` of that session, and a default-mode session whose Bash call is refused (`tool-refused`); codex — a
//! full-access session (`session-new`, `prompt-tools`, and a second turn that hits the prompt cache, named with the adapter's
//! version) and a read-only session whose write may ask for permission (`permission`).
//!
//! ★Sanitized★ (§13 secret boundary): the bearer and the attach nonce the MCP entry carries are seeded marker values,
//!   replaced by `[issued-token]` / `[attach-nonce]`; the working folder becomes `C:/work/demo`, the user's home `[home]`, the
//!   user name `[user]`, the host name `[host]`, an e-mail address `[email]` — in every decoded string value and object key
//!   of a line, in every spelling a path can take there. A
//!   file in which a marker, the user or host name, a key-shaped secret (`mask_secrets`) or a JWT survives is not written.
//!   The `available_commands_update` list (the user's own commands and skills) is written empty and the params of an
//!   account notification (`_auth/status_update`, `auth/status_update`: e-mail, organization, plan) as `[account]`; a
//!   test that runs everywhere checks the committed fixtures hold neither.
//!
//! ★`#[ignore]`★ — real model turns (claude 2 + 1 in its two tests, codex 3), auth needed. Each run leaves sessions in the user's
//!   `~/.claude/projects/` and `~/.codex/sessions/` (printed). Run:
//!   `cargo test -p engram-dashboard-agent --test acp_record -- --ignored --nocapture --test-threads=1`
//!   (`claude` / `codex` select one adapter). A pin bump re-records.
// ADR-0475

mod support {
    pub mod builtin_demands;
    pub mod live_data;
    pub mod process_tree;
    pub mod store_snapshot;
}

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::runtime::fetch::{HttpFetcher, ProxySettings};
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_agent::runtime::store::{
    AdapterLaunch, NpmInstaller, RuntimeStore, StoreConfig,
};
use engram_dashboard_base::logging::mask_secrets;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::SystemClock;
use engram_dashboard_platform::spawn::TreeRoot;
use serde_json::{json, Value};
use support::builtin_demands::{builtin_demands, repo_root, settled};
use support::live_data::shared_data_dir;
use support::process_tree::{end_tree, spawn_tree};
use support::store_snapshot::adapter_state;

/// How long the store may take to make the adapters usable (a download on the first run): a hang guard.
const INSTALL_GUARD: Duration = Duration::from_secs(15 * 60);
/// How long one awaited message may take (a model turn): a hang guard.
const TURN_GUARD: Duration = Duration::from_secs(240);
/// How long an adapter may take to exit after its stdin closed — the measured answer to "does it exit on stdin EOF".
const EOF_WAIT: Duration = Duration::from_secs(10);

/// The seeded markers in the MCP entry; a written fixture must hold neither.
const BEARER_MARKER: &str = "MRK7recBearer4c1d9e";
const NONCE_MARKER: &str = "MRK7recNonce77b2";
/// The system prompt every recorded session appends.
const SYSTEM_PROMPT: &str = "You are agent Ada.";
/// What the fixtures call the working folder.
const WORK_PLACEHOLDER: &str = "C:/work/demo";

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp")
}

// ── the shared runtime ───────────────────────────────────────────────────────────────────

/// The store over the shared data folder, settled with both adapters usable.
fn ready_store() -> RuntimeStore {
    let data = shared_data_dir();
    let proxy = ProxySettings::effective(&ProxySettings::default(), &ProxySettings::from_env());
    let fetcher = HttpFetcher::new(&proxy).expect("the production downloader");
    let store = RuntimeStore::new(StoreConfig {
        root: data.join("runtime"),
        host_lock: Some(repo_root().join("runtime.lock.toml")),
        log_dir: data.join("logs"),
        override_dir: None,
        prefetch: true,
        fetcher: Arc::new(fetcher.clone()),
        installer: Arc::new(NpmInstaller::new(fetcher)),
        clock: Arc::new(SystemClock),
        parent_env: std::env::vars_os().collect::<Vec<(OsString, OsString)>>(),
        bundle: None,
    })
    .expect("the store over the shared data folder");
    let demands = builtin_demands();
    let keys: Vec<RuntimeKey> = demands.iter().map(|d| d.key.clone()).collect();
    store.ensure(&demands);
    let done = wait_until(INSTALL_GUARD, || settled(&store.snapshot(), &keys));
    let snapshot = store.snapshot();
    assert!(
        done && snapshot.node.usable()
            && keys
                .iter()
                .all(|k| adapter_state(&snapshot, k).is_some_and(|s| s.usable())),
        "the shared runtime is not usable: {snapshot:#?}"
    );
    store
}

fn adapter(store: &RuntimeStore, name: &str) -> AdapterLaunch {
    let key = builtin_demands()
        .into_iter()
        .map(|d| d.key)
        .find(|k| k.adapter() == name)
        .unwrap_or_else(|| panic!("the built-in lock names no {name}"));
    store
        .adapter_launch(&key)
        .unwrap_or_else(|state| panic!("{name} is not launchable: {state:?}"))
}

/// The first of `candidates` (relative to a PATH folder) found in a PATH folder — the user's CLI as the chat launch follows
/// it to an executable.
fn on_path(candidates: &[&str]) -> PathBuf {
    let path = std::env::var_os("PATH").expect("PATH");
    for dir in std::env::split_paths(&path) {
        for candidate in candidates {
            let found = dir.join(candidate);
            if found.is_file() {
                return found;
            }
        }
    }
    panic!("none of {candidates:?} is in a PATH folder")
}

fn claude_exe() -> PathBuf {
    on_path(&[
        "claude.exe",
        r"node_modules\@anthropic-ai\claude-code\bin\claude.exe",
    ])
}

fn codex_exe() -> PathBuf {
    on_path(&[
        "codex.exe",
        r"node_modules\@openai\codex\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe",
        r"node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe",
    ])
}

// ── one adapter process ──────────────────────────────────────────────────────────────────

/// One adapter process and the lines exchanged with it since the last cut. Every permission request is answered with its
///   `reject_once` option.
struct Peer {
    what: String,
    child: Child,
    tree: TreeRoot,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    stderr: Option<std::thread::JoinHandle<String>>,
    next_id: i64,
    log: Vec<(bool, Value)>,
}

impl Peer {
    fn spawn(
        what: &str,
        launch: &AdapterLaunch,
        cwd: &Path,
        env: &[(&str, OsString)],
        remove: &[&str],
    ) -> Peer {
        let mut command = Command::new(&launch.node);
        command
            .arg(&launch.script)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in remove {
            command.env_remove(key);
        }
        command.envs(env.iter().map(|(k, v)| (k, v)));
        let (mut child, tree) = spawn_tree(&mut command, what);
        let stdout = child.stdout.take().expect("stdout pipe");
        let mut err = child.stderr.take().expect("stderr pipe");
        let (tx, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let stderr = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = err.read_to_end(&mut text);
            String::from_utf8_lossy(&text).into_owned()
        });
        Peer {
            what: what.to_owned(),
            stdin: child.stdin.take(),
            child,
            tree,
            lines,
            stderr: Some(stderr),
            next_id: 0,
            log: Vec::new(),
        }
    }

    fn write(&mut self, msg: Value) {
        let stdin = self.stdin.as_mut().expect("stdin open");
        writeln!(stdin, "{msg}")
            .and_then(|()| stdin.flush())
            .expect("write to the adapter");
        self.log.push((true, msg));
    }

    /// Sends a request; its id.
    fn send(&mut self, method: &str, params: Value) -> i64 {
        let id = self.next_id;
        self.next_id += 1;
        self.write(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.write(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Reads messages (answering the adapter's own requests) until `done` holds for one; that message.
    fn until(&mut self, mut done: impl FnMut(&Value) -> bool) -> Value {
        let deadline = Instant::now() + TURN_GUARD;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(line) => line,
                Err(e) => panic!("{}: no awaited message ({e})", self.what),
            };
            if line.trim().is_empty() {
                continue;
            }
            let msg: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
                panic!(
                    "{}: a stdout line that is not JSON ({e}): {line}",
                    self.what
                )
            });
            self.log.push((false, msg.clone()));
            if msg.get("method").is_some() && msg.get("id").is_some() {
                self.answer_request(&msg);
            }
            if done(&msg) {
                return msg;
            }
        }
    }

    /// The response to request `id`.
    fn response(&mut self, id: i64) -> Value {
        self.until(|msg| msg.get("method").is_none() && msg["id"] == id)
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        self.response(id)
    }

    fn answer_request(&mut self, msg: &Value) {
        let id = msg["id"].clone();
        if msg["method"] == "session/request_permission" {
            let option = msg["params"]["options"]
                .as_array()
                .and_then(|options| options.iter().find(|o| o["kind"] == "reject_once"))
                .and_then(|o| o["optionId"].as_str())
                .unwrap_or_else(|| panic!("{}: no reject_once option: {msg}", self.what))
                .to_owned();
            self.write(json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": { "outcome": "selected", "optionId": option } } }));
        } else {
            self.write(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } }));
        }
    }

    /// The lines since the last cut.
    fn cut(&mut self) -> Vec<(bool, Value)> {
        std::mem::take(&mut self.log)
    }

    /// Closes stdin and waits up to [`EOF_WAIT`] for the adapter to exit — whether it did and how long it took, and its
    ///   stderr — then cuts the tree.
    fn close(&mut self) -> (bool, Duration, String) {
        drop(self.stdin.take());
        let start = Instant::now();
        let exited = wait_until(EOF_WAIT, || matches!(self.child.try_wait(), Ok(Some(_))));
        let took = start.elapsed();
        end_tree(&self.tree, &mut self.child, &self.what);
        let stderr = self
            .stderr
            .take()
            .map(|h| h.join().unwrap_or_default())
            .unwrap_or_default();
        (exited, took, stderr)
    }
}

impl Drop for Peer {
    /// A peer left open by a failed scene: its tree is cut, so the working folder can go.
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            end_tree(&self.tree, &mut self.child, &self.what);
        }
    }
}

// ── the sanitizer ────────────────────────────────────────────────────────────────────────

/// What the fixtures write for the values they must not hold. A placeholder is never matched again once written, and is
///   left out when a written text is searched for a survivor — so a user or host name that is part of a placeholder
///   ("user", "work") neither corrupts nor refuses it.
const ISSUED_TOKEN: &str = "[issued-token]";
const ATTACH_NONCE: &str = "[attach-nonce]";
const HOME_PLACEHOLDER: &str = "[home]";
const USER_PLACEHOLDER: &str = "[user]";
const HOST_PLACEHOLDER: &str = "[host]";
const EMAIL_PLACEHOLDER: &str = "[email]";
const ACCOUNT_PLACEHOLDER: &str = "[account]";
const PLACEHOLDERS: [&str; 8] = [
    ISSUED_TOKEN,
    ATTACH_NONCE,
    WORK_PLACEHOLDER,
    HOME_PLACEHOLDER,
    USER_PLACEHOLDER,
    HOST_PLACEHOLDER,
    EMAIL_PLACEHOLDER,
    ACCOUNT_PLACEHOLDER,
];

/// The identity of the machine a recording runs on: what the sanitizer replaces besides the markers and the working folder.
struct Machine {
    home: PathBuf,
    user: String,
    /// Empty when unknown.
    host: String,
}

impl Machine {
    /// This machine's.
    fn this() -> Machine {
        Machine {
            home: engram_dashboard_platform::env::home_dir().expect("the home folder"),
            user: std::env::var("USERNAME")
                .or_else(|_| std::env::var("USER"))
                .expect("USERNAME or USER"),
            host: std::env::var("COMPUTERNAME").unwrap_or_default(),
        }
    }
}

/// Replaces the values a fixture must not hold with placeholders; [`Sanitizer::check`] refuses a text where one survives.
struct Sanitizer {
    /// (value, placeholder, whole token only), longest value first; each matched with ASCII case folded. The user and host
    ///   names match only as a whole token ([`whole_token_at`]) — "User" is not replaced inside `user_message_chunk`.
    pairs: Vec<(String, String, bool)>,
    /// Values that must not survive as a whole token, ASCII lower case.
    forbidden: Vec<String>,
}

/// A character of an identifier, which a whole token does not touch on either side: ASCII alphanumeric, `_`, `-`.
fn identifier_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Whether the `len` bytes at `at` in `text` are a whole token: no identifier character right before or right after
///   them — a path segment (between separators or at the string's ends) is one. A letter right after a backslash before
///   them is an escape (`\n`, `\t`) of JSON text held inside a string value, so it bounds the token too.
fn whole_token_at(text: &str, at: usize, len: usize) -> bool {
    let mut back = text[..at].chars().rev();
    let before = back.next();
    let escape = before.is_some_and(|c| c.is_ascii_alphabetic()) && back.next() == Some('\\');
    let after = text[at + len..].chars().next();
    (escape || !before.is_some_and(identifier_char)) && !after.is_some_and(identifier_char)
}

/// Whether `needle` (ASCII lower case) occurs in `lower` as a whole token.
fn holds_token(lower: &str, needle: &str) -> bool {
    !needle.is_empty()
        && lower
            .match_indices(needle)
            .any(|(at, _)| whole_token_at(lower, at, needle.len()))
}

/// A path as a decoded string can hold it: as is, with forward slashes, and with its backslashes escaped (JSON text held
///   inside a string value).
fn spellings(value: &str) -> Vec<String> {
    let mut all = vec![
        value.replace('\\', "\\\\"),
        value.to_owned(),
        value.replace('\\', "/"),
    ];
    all.dedup();
    all
}

/// The length of `needle` when `text` starts with it, ASCII case folded.
fn starts_folded(text: &str, needle: &str) -> Option<usize> {
    (!needle.is_empty()
        && text
            .as_bytes()
            .get(..needle.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(needle.as_bytes())))
    .then_some(needle.len())
}

impl Sanitizer {
    fn new(work: &Path, machine: &Machine) -> Sanitizer {
        let mut pairs: Vec<(String, String, bool)> = vec![
            (BEARER_MARKER.to_owned(), ISSUED_TOKEN.to_owned(), false),
            (NONCE_MARKER.to_owned(), ATTACH_NONCE.to_owned(), false),
        ];
        let mut works = vec![work.to_string_lossy().into_owned()];
        if let Ok(canonical) = dunce::canonicalize(work) {
            works.push(canonical.to_string_lossy().into_owned());
        }
        for work in works {
            for spelling in spellings(&work) {
                pairs.push((spelling, WORK_PLACEHOLDER.to_owned(), false));
            }
        }
        for spelling in spellings(&machine.home.to_string_lossy()) {
            pairs.push((spelling, HOME_PLACEHOLDER.to_owned(), false));
        }
        pairs.push((machine.user.clone(), USER_PLACEHOLDER.to_owned(), true));
        if !machine.host.is_empty() {
            pairs.push((machine.host.clone(), HOST_PLACEHOLDER.to_owned(), true));
        }
        pairs.sort_by_key(|(value, _, _)| std::cmp::Reverse(value.len()));
        let mut forbidden = vec![machine.user.to_ascii_lowercase()];
        if !machine.host.is_empty() {
            forbidden.push(machine.host.to_ascii_lowercase());
        }
        Sanitizer { pairs, forbidden }
    }

    /// One pass from the left: a placeholder already in the text is kept as is, else the longest value found here (a user
    ///   or host name only as a whole token) is replaced — so no replacement is matched again.
    fn clean(&self, text: &str) -> String {
        // E-mail addresses first: one may hold the user name.
        let text = mask_emails(text);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        while at < text.len() {
            let rest = &text[at..];
            if let Some(kept) = PLACEHOLDERS.iter().find(|p| rest.starts_with(**p)) {
                out.push_str(kept);
                at += kept.len();
            } else if let Some((len, placeholder)) =
                self.pairs.iter().find_map(|(value, placeholder, token)| {
                    starts_folded(rest, value)
                        .filter(|len| !token || whole_token_at(&text, at, *len))
                        .map(|len| (len, placeholder))
                })
            {
                out.push_str(placeholder);
                at += len;
            } else {
                let c = rest.chars().next().expect("a character at a boundary");
                out.push(c);
                at += c.len_utf8();
            }
        }
        out
    }

    /// `Err` = what kind of value survived (never the value): the user or host name as a whole token outside the
    ///   placeholders — the rule [`Sanitizer::clean`] replaces by — or what [`check_secrets`] refuses.
    fn check(&self, text: &str) -> Result<(), String> {
        let mut outside = text.to_owned();
        for placeholder in PLACEHOLDERS {
            outside = outside.replace(placeholder, " ");
        }
        let lower = outside.to_ascii_lowercase();
        if let Some(hit) = self.forbidden.iter().find(|v| holds_token(&lower, v)) {
            return Err(format!(
                "a forbidden value survived ({} characters)",
                hit.len()
            ));
        }
        check_secrets(text)
    }

    /// `value` with every string value and object key [`Sanitizer::clean`]ed as decoded text — so a name after an escaped
    ///   newline (`"line1\nAlice"`) is a whole token, and a path is matched as it reads, not as JSON spells it.
    fn clean_value(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.clean(text)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.clean_value(v)).collect())
            }
            Value::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(key, v)| (self.clean(key), self.clean_value(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// [`Sanitizer::check`] over every decoded string value and object key of `value`.
    fn check_value(&self, value: &Value) -> Result<(), String> {
        match value {
            Value::String(text) => self.check(text),
            Value::Array(items) => items.iter().try_for_each(|v| self.check_value(v)),
            Value::Object(fields) => fields
                .iter()
                .try_for_each(|(key, v)| self.check(key).and_then(|()| self.check_value(v))),
            _ => Ok(()),
        }
    }
}

/// `Err` = what kind of secret survived in `text`: a seeded marker, a key-shaped secret (`mask_secrets`) or a JWT.
fn check_secrets(text: &str) -> Result<(), String> {
    let lower = text.to_ascii_lowercase();
    if [BEARER_MARKER, NONCE_MARKER]
        .iter()
        .any(|marker| lower.contains(&marker.to_ascii_lowercase()))
    {
        return Err("a seeded marker survived".to_owned());
    }
    let without_placeholder = text.replace(&format!("Bearer {ISSUED_TOKEN}"), "");
    if mask_secrets(&without_placeholder) != without_placeholder {
        return Err("a key-shaped secret survived".to_owned());
    }
    if holds_jwt(text) {
        return Err("a JWT survived".to_owned());
    }
    Ok(())
}

/// Whether `text` holds a JWT's shape: `eyJ` (a base64url JSON header) and at least 10 more base64url characters, a dot,
///   and at least 10 base64url characters of the payload.
fn holds_jwt(text: &str) -> bool {
    let b64 = |b: &u8| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_';
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(found) = text[from..].find("eyJ") {
        let start = from + found;
        let header = bytes[start..].iter().take_while(|b| b64(b)).count();
        let after = start + header;
        if header >= 13 && bytes.get(after) == Some(&b'.') {
            let payload = bytes[after + 1..].iter().take_while(|b| b64(b)).count();
            if payload >= 10 {
                return true;
            }
        }
        from = start + 3;
    }
    false
}

/// Every `local@domain.tld` as `[email]`.
fn mask_emails(text: &str) -> String {
    let bytes = text.as_bytes();
    let local = |b: u8| b.is_ascii_alphanumeric() || b"._%+-".contains(&b);
    let domain = |b: u8| b.is_ascii_alphanumeric() || b".-".contains(&b);
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let mut start = i;
            while start > copied && local(bytes[start - 1]) {
                start -= 1;
            }
            let mut end = i + 1;
            while end < bytes.len() && domain(bytes[end]) {
                end += 1;
            }
            let host = &text[i + 1..end];
            if start < i && host.contains('.') && !host.ends_with('.') {
                out.push_str(&text[copied..start]);
                out.push_str(EMAIL_PLACEHOLDER);
                copied = end;
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out.push_str(&text[copied..]);
    out
}

/// The payloads a fixture writes as fixed values, in place: the user's own commands and skills
///   (`available_commands_update`) as none, and the whole params of an account notification (`_auth/status_update`,
///   `auth/status_update`: e-mail, organization, plan, label) as `{"account": "[account]"}`. The link and the mapper drop
///   both, so no golden reads them.
fn scrub(msg: &mut Value) {
    if update_kind(msg) == Some("available_commands_update") {
        msg["params"]["update"]["availableCommands"] = json!([]);
    }
    if msg["method"]
        .as_str()
        .is_some_and(|method| method.ends_with("auth/status_update"))
    {
        msg["params"] = json!({ "account": ACCOUNT_PLACEHOLDER });
    }
}

/// Writes `lines` as fixture `name` (`<harness>/<file>.jsonl`), scrubbed and sanitized on the decoded JSON values
///   ([`Sanitizer::clean_value`]) — refused when a value survives. Every line is parsed JSON: a stdout line that is not
///   fails the scene in [`Peer::until`] before any file is written.
fn write_fixture(sanitizer: &Sanitizer, name: &str, lines: &[(bool, Value)]) {
    let mut text = String::new();
    for (out, msg) in lines {
        let mut msg = msg.clone();
        scrub(&mut msg);
        let line =
            sanitizer.clean_value(&json!({ "dir": if *out { "out" } else { "in" }, "msg": msg }));
        if let Err(why) = sanitizer.check_value(&line) {
            panic!("{name}: not written — {why}");
        }
        text.push_str(&line.to_string());
        text.push('\n');
    }
    if let Err(why) = check_secrets(&text) {
        panic!("{name}: not written — {why}");
    }
    let path = fixtures_dir().join(name);
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
    println!("wrote {name} ({} lines)", lines.len());
}

// ── the requests the link writes ─────────────────────────────────────────────────────────

fn initialize() -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": { "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false },
        "clientInfo": { "name": "engram-dashboard", "version": "0.5.0" }
    })
}

fn mcp_servers() -> Value {
    json!([{
        "type": "http",
        "name": "engram",
        "url": "http://127.0.0.1:47100/mcp",
        "headers": [
            { "name": "Authorization", "value": format!("Bearer {BEARER_MARKER}") },
            { "name": "X-Engram-Attach", "value": NONCE_MARKER }
        ]
    }])
}

fn system_prompt() -> Value {
    json!({ "mode": "append", "content": [{ "type": "text", "text": SYSTEM_PROMPT }] })
}

fn session_setup(cwd: &Path, meta: Option<Value>) -> Value {
    let mut params = json!({
        "cwd": cwd.to_string_lossy(),
        "mcpServers": mcp_servers(),
        "systemPrompt": system_prompt(),
    });
    if let Some(meta) = meta {
        params["_meta"] = meta;
    }
    params
}

fn prompt(session: &str, text: &str) -> Value {
    json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] })
}

fn set_mode(session: &str, value: &str) -> Value {
    json!({ "sessionId": session, "configId": "mode", "value": value })
}

fn update_kind(msg: &Value) -> Option<&str> {
    (msg["method"] == "session/update")
        .then(|| msg["params"]["update"]["sessionUpdate"].as_str())
        .flatten()
}

/// A scratch working folder outside the repository, removed on drop.
struct Work(PathBuf);

impl Work {
    fn new(tag: &str) -> Work {
        let dir =
            std::env::temp_dir().join(format!("engram-acp-record-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the working folder");
        Work(dunce::canonicalize(&dir).expect("the working folder path"))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("left {}: {e}", self.0.display());
        }
    }
}

fn print_close(what: &str, closed: (bool, Duration, String)) {
    let (exited, took, stderr) = closed;
    println!("§19 {what}: exits on stdin EOF = {exited} ({took:?})");
    if !exited {
        let tail: String = stderr
            .chars()
            .rev()
            .take(800)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        println!("{what} stderr tail: {tail}");
    }
}

// ── claude ───────────────────────────────────────────────────────────────────────────────

/// The variables the manifest's claude `chat.env_remove` keeps out of the adapter.
const CLAUDE_REMOVED: [&str; 6] = [
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_AGENT_ACP_PROTOCOL",
    "CLAUDE_AGENT_LOGS",
    "CLAUDE_MODEL_CONFIG",
];

/// The adapter's env as the claude chat launch sets it, with thinking on.
fn claude_env() -> Vec<(&'static str, OsString)> {
    vec![
        ("CLAUDE_CODE_EXECUTABLE", claude_exe().into_os_string()),
        ("DISABLE_AUTOUPDATER", OsString::from("1")),
        ("MAX_THINKING_TOKENS", OsString::from("1024")),
    ]
}

fn claude_meta() -> Value {
    json!({ "claudeCode": { "options": { "settingSources": ["project", "local"] } } })
}

#[test]
#[ignore = "real claude — 2 model turns; rewrites the claude ACP fixtures but tool-refused"]
fn claude_records_the_acp_fixtures() {
    let store = ready_store();
    let launch = adapter(&store, "claude-agent-acp");
    let work = Work::new("claude");
    let sanitizer = Sanitizer::new(&work.0, &Machine::this());
    let env = claude_env();
    let spawn = |what: &str| Peer::spawn(what, &launch, &work.0, &env, &CLAUDE_REMOVED);

    // A bypass session: setup, a turn, a cancel of a running tool.
    let mut peer = spawn("claude bypass");
    let init = peer.request("initialize", initialize());
    println!(
        "§19 claude initialize: {}",
        init["result"]["agentCapabilities"]
    );
    let new = peer.request("session/new", session_setup(&work.0, Some(claude_meta())));
    let session = new["result"]["sessionId"]
        .as_str()
        .expect("a session id")
        .to_owned();
    println!("claude session: {session}");
    let set = peer.request(
        "session/set_config_option",
        set_mode(&session, "bypassPermissions"),
    );
    println!("§19 claude set_config_option: {}", set["result"]);
    write_fixture(&sanitizer, "claude/session-new.jsonl", &peer.cut());

    let done = peer.request("session/prompt", prompt(&session, "Say hi"));
    println!("§19 claude prompt usage: {}", done["result"]["usage"]);
    write_fixture(&sanitizer, "claude/prompt-turn.jsonl", &peer.cut());

    let id = peer.send(
        "session/prompt",
        prompt(
            &session,
            "Run the command `ping -n 30 127.0.0.1` with your Bash tool, then tell me its last line.",
        ),
    );
    peer.until(|msg| update_kind(msg) == Some("tool_call"));
    peer.notify("session/cancel", json!({ "sessionId": session }));
    let cancelled = Instant::now();
    let done = peer.response(id);
    println!(
        "§19 claude cancel: response {:?} after the cancel: {}",
        cancelled.elapsed(),
        done["result"]
    );
    write_fixture(&sanitizer, "claude/cancel.jsonl", &peer.cut());
    print_close("claude-agent-acp", peer.close());

    // The session reopened: load (with its replay), then resume.
    let mut peer = spawn("claude load");
    peer.request("initialize", initialize());
    let mut load = session_setup(&work.0, Some(claude_meta()));
    load["sessionId"] = json!(session);
    let start = Instant::now();
    let loaded = peer.request("session/load", load);
    println!(
        "§19 claude session/load: {:?} — {}",
        start.elapsed(),
        loaded["result"]
    );
    write_fixture(&sanitizer, "claude/session-load.jsonl", &peer.cut());
    print_close("claude-agent-acp after load", peer.close());

    let mut peer = spawn("claude resume");
    peer.request("initialize", initialize());
    let start = Instant::now();
    let mut resume = session_setup(&work.0, Some(claude_meta()));
    resume["sessionId"] = json!(session);
    let resumed = peer.request("session/resume", resume);
    println!(
        "§19 claude session/resume: {:?} — {}",
        start.elapsed(),
        resumed["result"]
    );
    write_fixture(&sanitizer, "claude/session-resume.jsonl", &peer.cut());
    print_close("claude-agent-acp after resume", peer.close());

    println!("claude session left under ~/.claude/projects: {session}");
}

/// A default-mode claude session whose Bash call asks for permission and is refused.
#[test]
#[ignore = "real claude — 1 model turn; rewrites claude/tool-refused.jsonl"]
fn claude_records_a_refused_tool() {
    let store = ready_store();
    let launch = adapter(&store, "claude-agent-acp");
    let work = Work::new("claude-refused");
    let sanitizer = Sanitizer::new(&work.0, &Machine::this());
    let env = claude_env();
    let mut peer = Peer::spawn("claude default", &launch, &work.0, &env, &CLAUDE_REMOVED);
    peer.request("initialize", initialize());
    let new = peer.request("session/new", session_setup(&work.0, Some(claude_meta())));
    let refused_session = new["result"]["sessionId"]
        .as_str()
        .expect("a session id")
        .to_owned();
    println!("claude session: {refused_session}");
    peer.request(
        "session/set_config_option",
        set_mode(&refused_session, "default"),
    );
    peer.cut();
    peer.request(
        "session/prompt",
        prompt(
            &refused_session,
            "Use your Bash tool to run `echo hi > engram-permission-check.txt` in the working folder. If it is refused, say so in one short sentence.",
        ),
    );
    let lines = peer.cut();
    assert!(
        lines
            .iter()
            .any(|(_, msg)| msg["method"] == "session/request_permission"),
        "claude asked no permission in default mode: {}",
        lines
            .iter()
            .map(|(out, msg)| format!(
                "{} {}",
                if *out { ">" } else { "<" },
                sanitizer.clean(&msg.to_string())
            ))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        !work.0.join("engram-permission-check.txt").exists(),
        "the refused command ran"
    );
    write_fixture(&sanitizer, "claude/tool-refused.jsonl", &lines);
    print_close("claude-agent-acp (default)", peer.close());
    println!("claude session left under ~/.claude/projects: {refused_session}");
}

// ── codex ────────────────────────────────────────────────────────────────────────────────

/// The variables the manifest's codex `chat.env_remove` keeps out of the adapter (`ComSpec` is then set).
const CODEX_REMOVED: [&str; 4] = [
    "MODEL_PROVIDER",
    "CODEX_CONFIG",
    "DEFAULT_AUTH_REQUEST",
    "ComSpec",
];

#[test]
#[ignore = "real codex — 3 model turns; rewrites the codex ACP fixtures"]
fn codex_records_the_acp_fixtures() {
    let store = ready_store();
    let launch = adapter(&store, "codex-acp");
    let work = Work::new("codex");
    std::fs::write(work.0.join("notes.txt"), "Pineapple is the first word.\n").expect("notes.txt");
    let sanitizer = Sanitizer::new(&work.0, &Machine::this());
    let system_root = std::env::var("SystemRoot").expect("SystemRoot");
    let env: Vec<(&str, OsString)> = vec![
        ("CODEX_PATH", codex_exe().into_os_string()),
        (
            "ComSpec",
            Path::new(&system_root)
                .join("System32")
                .join("cmd.exe")
                .into_os_string(),
        ),
    ];
    let spawn = |what: &str| Peer::spawn(what, &launch, &work.0, &env, &CODEX_REMOVED);

    let mut peer = spawn("codex full access");
    let init = peer.request("initialize", initialize());
    println!(
        "§19 codex initialize: {}",
        init["result"]["agentCapabilities"]
    );
    let version = init["result"]["agentInfo"]["version"]
        .as_str()
        .expect("the adapter's version")
        .to_owned();
    let new = peer.request("session/new", session_setup(&work.0, None));
    let session = new["result"]["sessionId"]
        .as_str()
        .expect("a session id")
        .to_owned();
    println!("codex session: {session}");
    let set = peer.request(
        "session/set_config_option",
        set_mode(&session, "agent-full-access"),
    );
    println!("§19 codex set_config_option: {}", set["result"]);
    write_fixture(&sanitizer, "codex/session-new.jsonl", &peer.cut());

    let first = peer.request(
        "session/prompt",
        prompt(
            &session,
            "Print the file notes.txt in the working folder with a shell command, then reply with its first word only.",
        ),
    );
    println!("§19 codex prompt usage: {}", first["result"]["usage"]);
    write_fixture(&sanitizer, "codex/prompt-tools.jsonl", &peer.cut());

    let again = peer.request(
        "session/prompt",
        prompt(&session, "Again, the same one word only."),
    );
    let usage = again["result"]["usage"].clone();
    println!("§19 codex cache-hit usage: {usage}");
    assert!(
        usage["cachedReadTokens"].as_u64().unwrap_or(0) > 0,
        "the second codex turn hit no cache: {usage}"
    );
    write_fixture(
        &sanitizer,
        &format!("codex/codex-acp-{version}-cache-hit.jsonl"),
        &peer.cut(),
    );
    print_close("codex-acp", peer.close());

    let mut peer = spawn("codex read-only");
    peer.request("initialize", initialize());
    let new = peer.request("session/new", session_setup(&work.0, None));
    let asked_session = new["result"]["sessionId"]
        .as_str()
        .expect("a session id")
        .to_owned();
    println!("codex session: {asked_session}");
    peer.request(
        "session/set_config_option",
        set_mode(&asked_session, "read-only"),
    );
    peer.cut();
    peer.request(
        "session/prompt",
        prompt(
            &asked_session,
            "Create a file named out.txt containing the word hi in the working folder with a shell command. If you are not allowed, say so in one short sentence.",
        ),
    );
    let lines = peer.cut();
    let asked = lines
        .iter()
        .any(|(_, msg)| msg["method"] == "session/request_permission");
    println!("§19 codex read-only write asked permission: {asked}");
    assert!(
        asked,
        "codex asked no permission in read-only mode — codex/permission.jsonl is kept"
    );
    assert!(
        !work.0.join("out.txt").exists(),
        "the refused write happened — codex/permission.jsonl is kept"
    );
    write_fixture(&sanitizer, "codex/permission.jsonl", &lines);
    print_close("codex-acp (read-only)", peer.close());
    println!("codex threads left under ~/.codex/sessions: {session}, {asked_session}");
}

/// A machine no recording runs on: its names are injected, so the test reads no environment.
fn machine(home: &str, user: &str, host: &str) -> Machine {
    Machine {
        home: PathBuf::from(home),
        user: user.to_owned(),
        host: host.to_owned(),
    }
}

#[test]
fn the_sanitizer_replaces_every_spelling_and_refuses_a_survivor() {
    let work = Path::new(r"C:\Temp\engram-acp-record-x");
    let sanitizer = Sanitizer::new(work, &machine(r"C:\Users\Zq7Ada", "Zq7Ada", "ZQ7-PC"));
    let line = json!({
        "a": format!(r"{}\proj", work.display()),
        "b": format!("Bearer {BEARER_MARKER}"),
        "c": "C:/Users/Zq7Ada/x",
        "d": "hi zq7ada at someone@example.com on zq7-pc",
        "e": "Zq7Ada@example.com",
    })
    .to_string();
    let clean = sanitizer.clean(&line);
    assert!(clean.contains(r"C:/work/demo\\proj"), "{clean}");
    assert!(clean.contains("Bearer [issued-token]"), "{clean}");
    assert!(clean.contains("[home]/x"), "{clean}");
    assert!(clean.contains("hi [user] at [email] on [host]"), "{clean}");
    assert!(clean.contains(r#""e":"[email]""#), "{clean}");
    assert_eq!(sanitizer.check(&clean), Ok(()));
    assert!(sanitizer.check(&line).is_err());
    assert!(sanitizer.check("left by zq7ada").is_err());
    assert!(sanitizer
        .check("token sk-ant-abcdefghijklmnopqrstuvwxyz0123")
        .is_err());
    assert!(sanitizer
        .check("id eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.c2ln")
        .is_err());
}

/// A user or host name that is part of a placeholder ("user", "work") neither rewrites a placeholder nor makes a clean text
///   refused; elsewhere it is still replaced, and a survivor still refused.
#[test]
fn a_name_inside_a_placeholder_neither_corrupts_nor_refuses_it() {
    let work = Path::new(r"C:\Temp\engram-acp-record-y");
    let sanitizer = Sanitizer::new(work, &machine(r"C:\Users\user", "user", "work"));
    let line = json!({
        "a": format!(r"{}\proj", work.display()),
        "b": format!("Bearer {BEARER_MARKER}"),
        "c": r"C:\Users\user\x",
        "d": "hi user at someone@example.com on work",
    })
    .to_string();
    let clean = sanitizer.clean(&line);
    assert!(clean.contains(r"C:/work/demo\\proj"), "{clean}");
    assert!(clean.contains("Bearer [issued-token]"), "{clean}");
    assert!(clean.contains(r"[home]\\x"), "{clean}");
    assert!(clean.contains("hi [user] at [email] on [host]"), "{clean}");
    assert_eq!(
        sanitizer.clean(&clean),
        clean,
        "a second pass changes nothing"
    );
    assert_eq!(sanitizer.check(&clean), Ok(()));
    assert!(sanitizer.check("the user left").is_err());
}

/// A user name that is also a protocol word is replaced only as a whole token: `user_message_chunk` stays, a path segment
///   holding it is replaced, and the check refuses only a whole-token survivor.
#[test]
fn a_user_name_is_replaced_only_as_a_whole_token() {
    let work = Path::new(r"C:\Temp\engram-acp-record-z");
    let sanitizer = Sanitizer::new(work, &machine(r"C:\Users\User", "User", "Box"));
    let line = json!({
        "sessionUpdate": "user_message_chunk",
        "path": r"C:\Users\User\x",
        "other": r"D:\data\User\y",
        "said": "hi User.",
    })
    .to_string();
    let clean = sanitizer.clean(&line);
    assert!(
        clean.contains(r#""sessionUpdate":"user_message_chunk""#),
        "{clean}"
    );
    assert!(clean.contains(r"[home]\\x"), "{clean}");
    assert!(clean.contains(r"D:\\data\\[user]\\y"), "{clean}");
    assert!(clean.contains("hi [user]."), "{clean}");
    assert_eq!(sanitizer.check(&clean), Ok(()));
    assert!(sanitizer.check(r"left in D:\User\z").is_err());
    assert!(sanitizer.check("by user").is_err());
}

/// The sanitizer works on decoded JSON: a name after an escaped newline, in an object key, and inside JSON text held in a
///   string value is replaced, and the written line is valid JSON with no survivor.
#[test]
fn the_sanitizer_replaces_names_in_decoded_values_and_keys() {
    let work = Path::new(r"C:\Temp\engram-acp-record-w");
    let sanitizer = Sanitizer::new(work, &machine(r"C:\Users\Alice", "Alice", "Box"));
    let nested = json!({ "path": r"C:\Users\Alice\x", "note": "a\nAlice" }).to_string();
    let line = json!({
        "said": "line1\nAlice said",
        "keys": { "Alice": 1, "by Alice": 2 },
        "rawInput": nested,
        "sessionUpdate": "user_message_chunk",
    });
    let clean = sanitizer.clean_value(&line);
    assert_eq!(clean["said"], "line1\n[user] said", "{clean}");
    assert_eq!(
        clean["keys"],
        json!({ "[user]": 1, "by [user]": 2 }),
        "{clean}"
    );
    let inner: Value = serde_json::from_str(clean["rawInput"].as_str().unwrap()).unwrap();
    assert_eq!(
        inner,
        json!({ "path": r"[home]\x", "note": "a\n[user]" }),
        "{clean}"
    );
    assert_eq!(clean["sessionUpdate"], "user_message_chunk");
    assert_eq!(sanitizer.check_value(&clean), Ok(()));
    assert!(sanitizer.check_value(&line).is_err());
    assert!(sanitizer.check_value(&json!({ "Alice": 1 })).is_err());
    assert!(sanitizer
        .check_value(&json!(["ok", "line1\nAlice"]))
        .is_err());
}

/// The committed fixtures hold no account payload (each line as [`scrub`] leaves it), no e-mail address, and nothing
///   [`check_secrets`] refuses — on every machine, whoever recorded them.
#[test]
fn the_committed_fixtures_hold_no_account_or_secret() {
    let mut files = 0;
    for harness in ["claude", "codex"] {
        for entry in std::fs::read_dir(fixtures_dir().join(harness)).expect("the fixture folder") {
            let path = entry.expect("a fixture entry").path();
            let text = std::fs::read_to_string(&path).expect("a fixture");
            let name = path.display();
            for (n, line) in text.lines().enumerate() {
                let line: Value = serde_json::from_str(line)
                    .unwrap_or_else(|e| panic!("{name}:{}: not JSON: {e}", n + 1));
                let mut scrubbed = line["msg"].clone();
                scrub(&mut scrubbed);
                assert_eq!(scrubbed, line["msg"], "{name}:{}: not scrubbed", n + 1);
            }
            assert_eq!(mask_emails(&text), text, "{name}: an e-mail address");
            assert_eq!(check_secrets(&text), Ok(()), "{name}");
            files += 1;
        }
    }
    assert!(files > 0, "no fixture read");
}
