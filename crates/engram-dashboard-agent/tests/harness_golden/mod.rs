//! Shared helpers of the harness goldens (`*_golden.rs` beside this folder): where the fixtures live, how a fixture path
//! becomes a native path, and how native output is normalized so a golden compares across machines and OSes.
//!
//! The goldens pin what today's native claude and codex code answers before that policy moves into the built-in plugin
//! guest (`plugins/builtin-agent-harnesses`), whose host-run tests read the same files by relative path and must give the
//! same answers. Each fixture states its own normalization in its `normalization` field and how a guest's answer is
//! compared in its `comparison` field ([`COMPARISON`]: exact, apart from the guest rules a case names); this module is
//! the one implementation on the native side.
// ADR-0436
// ADR-0441
#![allow(dead_code)]
// Two more compile this file by `#[path]` for the settings golden: plugin-host `tests/builtin.rs` (through the built-in
//   module) and this crate's `src/backend/codex/chat_golden.rs` (the native chat rules) — use only what plugin-host's
//   tests also have (agent, platform, serde, serde_json, uuid), and no `engram_dashboard_agent::` path.

use std::path::{Path, PathBuf};

use engram_dashboard_platform::os::windows_paths;
use engram_dashboard_platform::shell::console_command;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The folder of the harness goldens — the guest crate's tests read the same files.
pub const FIXTURE_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/harness-golden");

/// The token a fixture writes for [`root`].
pub const ROOT_TOKEN: &str = "<root>";
/// The token output carries for codex's session-flags source in a hook trust key (codex spells it per OS).
pub const SESSION_FLAGS_TOKEN: &str = "<session-flags>";

/// The fixed fake root every fixture path under `<root>` hangs off — never touched on disk.
///
/// ★A share-shaped root on purpose★: `\\localhost\golden\root` on Windows and `//localhost/golden/root` elsewhere are
///   both absolute and both give the same forward-slash text (`//localhost/golden/root`), so a value the native code
///   derives from that text (a hook command rewritten with its folder, the codex trust hash over it) is the same on
///   every OS. The share is on `localhost`, so an accidental disk touch never leaves the machine.
pub fn root() -> PathBuf {
    if windows_paths() {
        PathBuf::from(r"\\localhost\golden\root")
    } else {
        PathBuf::from("//localhost/golden/root")
    }
}

/// A fixture path as a native path: `<root>/a/b` → [`root`] joined with `a`, `b`; any other text as it is (a path
/// relative to a listed folder keeps its `/` — both OSes accept it).
pub fn at(text: &str) -> PathBuf {
    match text.strip_prefix(ROOT_TOKEN) {
        Some(rest) => rest
            .split('/')
            .filter(|part| !part.is_empty())
            .fold(root(), |path, part| path.join(part)),
        None => PathBuf::from(text),
    }
}

/// A fresh real folder under the OS temp folder, removed on drop — for the few inputs the native code reads from disk.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "engram-golden-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&path).expect("create the temp folder");
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The token an input string carries where the host OS's session-flags source belongs (codex's trust-key prefix); the
/// replay puts in this OS's spelling ([`session_flags_source`]) — the guest does the same with its `host-os`.
pub const SESSION_FLAGS_INPUT: &str = "{session-flags}";

/// codex's session-flags source as this OS spells it — what `backend/codex/hook_assembly.rs` writes in a trust key.
pub fn session_flags_source() -> &'static str {
    if windows_paths() {
        r"C:\<session-flags>\config.toml"
    } else {
        "/<session-flags>/config.toml"
    }
}

/// Every string of an input value with [`SESSION_FLAGS_INPUT`] replaced by [`session_flags_source`].
pub fn fill(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(fill_text(text)),
        Value::Array(items) => Value::Array(items.iter().map(fill).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(k, v)| (fill_text(k), fill(v))).collect())
        }
        other => other.clone(),
    }
}

pub fn fill_text(text: &str) -> String {
    text.replace(SESSION_FLAGS_INPUT, session_flags_source())
}

/// Output normalization: every spelling of a known folder becomes its token, and the separators of the path that
/// follows a folder token become `/`.
///
/// Spellings matched for each folder: its native text, its forward-slash text, and both with every backslash doubled
/// once, twice or three times (a path inside `{:?}` text, a JSON string, a TOML basic string, or one of those inside
/// another); for this OS's session-flags source ([`session_flags_source`] — the other OS's spelling stays as written, so
/// an answer spelled for the wrong OS shows) also with `<` `>` written as the unicode escapes u003c / u003e (the codex
/// hook line writer escapes them). After a folder token, every run of backslashes at least as long as that spelling's
/// separator becomes `/` followed by the rest of the run (an escape of the next character); the walk stops at a quote,
/// a line end or the end of the text. A relative path field also has its native separators turned into `/`.
pub struct Norm {
    /// (spelling, token, backslashes per separator after it — 0 = none to rewrite), longest spelling first.
    forms: Vec<(String, &'static str, usize)>,
}

impl Default for Norm {
    fn default() -> Self {
        Self::with(&[])
    }
}

impl Norm {
    /// The session-flags source only — for text holding a hook command rewritten with its folder: that text is
    ///   [`root`]'s forward-slash spelling (`//localhost/golden/root/…`) on every OS, so it is kept as written and a
    ///   rewrite that kept native backslashes shows.
    pub fn hooks() -> Self {
        Self::build(false, &[])
    }

    /// [`root`] and the session-flags source, plus `extra` folders with their tokens.
    pub fn with(extra: &[(&Path, &'static str)]) -> Self {
        Self::build(true, extra)
    }

    fn build(with_root: bool, extra: &[(&Path, &'static str)]) -> Self {
        let mut forms: Vec<(String, &'static str, usize)> = Vec::new();
        let mut push = |form: String, token: &'static str, sep: usize| {
            if !forms.iter().any(|(f, _, _)| *f == form) {
                forms.push((form, token, sep));
            }
        };
        let mut folder = |text: &str, token: &'static str| {
            for depth in 0..4u32 {
                let width = 1usize << depth;
                let sep = if text.contains('\\') { width } else { 0 };
                push(text.replace('\\', &"\\".repeat(width)), token, sep);
                push(text.replace('\\', "/"), token, 0);
            }
        };
        if with_root {
            folder(&root().to_string_lossy(), ROOT_TOKEN);
        }
        for (path, token) in extra {
            folder(&path.to_string_lossy(), token);
        }
        for source in [session_flags_source()] {
            for depth in 0..4u32 {
                let width = 1usize << depth;
                let doubled = source.replace('\\', &"\\".repeat(width));
                push(doubled.clone(), SESSION_FLAGS_TOKEN, 0);
                if depth > 0 {
                    let escape = "\\".repeat(width / 2);
                    push(
                        doubled
                            .replace('<', &format!("{escape}u003c"))
                            .replace('>', &format!("{escape}u003e")),
                        SESSION_FLAGS_TOKEN,
                        0,
                    );
                }
            }
        }
        forms.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        Self { forms }
    }

    pub fn text(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        'scan: while let Some(c) = rest.chars().next() {
            for (form, token, sep) in &self.forms {
                if let Some(after) = rest.strip_prefix(form.as_str()) {
                    out.push_str(token);
                    rest = Self::walk(after, *sep, &mut out);
                    continue 'scan;
                }
            }
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
        out
    }

    /// The path after a folder token: a run of at least `sep` backslashes becomes `/` plus the rest of the run, up to
    /// a quote, a line end or the end. `sep` 0 = nothing to rewrite.
    fn walk<'a>(mut rest: &'a str, sep: usize, out: &mut String) -> &'a str {
        if sep == 0 {
            return rest;
        }
        loop {
            let Some(c) = rest.chars().next() else {
                return rest;
            };
            match c {
                '"' | '\'' | '\n' | '\r' => return rest,
                '\\' => {
                    let run = rest.len() - rest.trim_start_matches('\\').len();
                    if run >= sep {
                        out.push('/');
                        out.push_str(&rest[sep..run]);
                    } else {
                        out.push_str(&rest[..run]);
                    }
                    rest = &rest[run..];
                }
                _ => {
                    out.push(c);
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
    }

    pub fn path(&self, path: &Path) -> String {
        let text = self.text(&path.to_string_lossy());
        if windows_paths() {
            text.replace('\\', "/")
        } else {
            text
        }
    }

    pub fn opt_path(&self, path: Option<&Path>) -> Option<String> {
        path.map(|p| self.path(p))
    }

    pub fn paths(&self, paths: &[PathBuf]) -> Vec<String> {
        paths.iter().map(|p| self.path(p)).collect()
    }

    /// Every string of `value` (object keys included) through [`Norm::text`].
    pub fn json(&self, value: &Value) -> Value {
        match value {
            Value::String(text) => Value::String(self.text(text)),
            Value::Array(items) => Value::Array(items.iter().map(|v| self.json(v)).collect()),
            Value::Object(map) => Value::Object(
                map.iter()
                    .map(|(k, v)| (self.text(k), self.json(v)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }
}

/// The env var a `regenerate_*` test needs, so a run that includes ignored tests (the mutation wrapper's
///   `--include-ignored`) does not rewrite a golden while replaying it.
pub const REGENERATE_ENV: &str = "ENGRAM_REGENERATE_GOLDEN";

/// Whether a `regenerate_*` test should write: only with [`REGENERATE_ENV`] set to `1`, and only on Windows (the
///   goldens hold Windows answers; another OS skips the cases listed in a golden's `os_dependent`).
pub fn regenerate_requested(name: &str) -> bool {
    if std::env::var(REGENERATE_ENV).as_deref() != Ok("1") {
        eprintln!("skipped: set {REGENERATE_ENV}=1 to regenerate {name}");
        return false;
    }
    assert!(
        windows_paths(),
        "regenerate {name} on Windows — the goldens hold Windows answers"
    );
    true
}

/// Asserts the golden's cases are the generator's — same ids in the same order, same inputs — so a stale or cut-down
///   golden fails.
pub fn assert_same_cases(
    name: &str,
    golden: Vec<(String, Value)>,
    generated: Vec<(String, Value)>,
) {
    let ids =
        |cases: &[(String, Value)]| cases.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    assert_eq!(
        ids(&golden),
        ids(&generated),
        "the case ids of {name} — regenerate it"
    );
    for ((id, in_golden), (_, made)) in golden.iter().zip(&generated) {
        assert_eq!(
            in_golden, made,
            "the input of case {id} of {name} — regenerate it"
        );
    }
}

/// How every harness golden is compared — written into each fixture (`comparison`) for the guest crate's author.
pub const COMPARISON: &str = "Recorded from the native code on Windows (host-os windows); CI replays these goldens on \
    Windows only. A case's expected value is the native recording. Its guest_rules, applied in their listed order to \
    the expected side only, turn it into the guest expectation; the guest's raw answer, built in the same shape, is \
    then compared with that expectation exactly. No rule changes the guest's answer, so a guest that does the host's \
    work (sets an env name the host sets, puts the folder the host prepends on PATH, writes the value the host \
    substitutes instead of the placeholder, writes an absolute path where the WIT gives a relative one) fails. Each \
    rule names one spot of expected by a JSON pointer (at, RFC 6901): host_replaces {guest} = the spot becomes guest \
    (the guest's own answer where the host answers in its place); remove_env [names] = the env pairs with those names \
    go (the host sets them); unprepend_path D = the PATH value (entries joined with ;) loses its first entry D (the \
    host puts it first); placeholder {host_value, placeholder} = the one occurrence of host_value (the exact field the host fills) in the \
    string at the spot becomes placeholder (the guest writes the placeholder the WIT gives it, the host substitutes \
    the value after the call; the same text anywhere else is the guest's as written); \
    strip_prefix P = every string at the spot loses a leading P (native wrote an absolute path where the guest writes \
    it relative). skip {kind, guest_may_carry} = the object member at the spot goes from the expectation; kind = \
    native-only (native behaviour the WIT contract cannot carry), host-answered (the host answers itself and never \
    calls the guest), host-set (the host sets the value) or host-observed (the host's record of what it did, not a \
    guest output). guest_may_carry false = the guest's answer must not hold that member either; true = the WIT gives \
    the guest a value there that cannot be compared, so that member is taken off the guest's answer before the \
    compare — the only change ever made to the guest's side. A skip names an object member holding a single value; \
    only /result (where the WIT gives the guest no way to give the native answer) and /written (host-observed) may \
    hold an array or object. native_cases = cases that pin native code the guest does not implement (why says which); \
    the guest crate does not replay them. os_dependent = the cases whose native answer depends on the host OS (they \
    count codex's session-flags source, which each OS spells with a different length); the native replay skips \
    exactly these on an OS other than Windows. A guest replaying with host-os windows compares them like every other \
    case.";

/// Cases that pin native code the guest does not implement — the guest crate does not replay them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NativeCases {
    pub why: String,
    pub ids: Vec<String>,
}

impl NativeCases {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// One golden file: what it pins, how its output is normalized, how it is compared, and its cases (inputs and expected
/// outputs together).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoldenFile<C> {
    pub about: String,
    pub normalization: String,
    /// [`COMPARISON`] — the same text in every harness golden.
    pub comparison: String,
    /// The ids of the cases whose native answer depends on the host OS — skipped by the native replay off Windows.
    pub os_dependent: Vec<String>,
    #[serde(default, skip_serializing_if = "NativeCases::is_empty")]
    pub native_cases: NativeCases,
    /// Inputs every case shares (a fixture that has none leaves it out).
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub constants: Value,
    pub cases: Vec<C>,
}

impl<C> GoldenFile<C> {
    pub fn new(
        about: &str,
        normalization: &str,
        os_dependent: &[&str],
        constants: Value,
        cases: Vec<C>,
    ) -> Self {
        Self {
            about: about.to_owned(),
            normalization: normalization.to_owned(),
            comparison: COMPARISON.to_owned(),
            os_dependent: os_dependent.iter().map(|id| (*id).to_owned()).collect(),
            native_cases: NativeCases::default(),
            constants,
            cases,
        }
    }

    pub fn with_native_cases(mut self, native_cases: NativeCases) -> Self {
        self.native_cases = native_cases;
        self
    }
}

/// Asserts the golden's header states today's comparison rules and the test's OS-dependent list.
pub fn assert_header<C>(name: &str, golden: &GoldenFile<C>, os_dependent: &[&str]) {
    assert_eq!(
        golden.comparison, COMPARISON,
        "the comparison text of {name} — regenerate it"
    );
    assert_eq!(
        golden.os_dependent, os_dependent,
        "the os_dependent list of {name} — regenerate it"
    );
}

pub fn fixture_path(name: &str) -> PathBuf {
    Path::new(FIXTURE_DIR).join(name)
}

pub fn read_fixture<C: DeserializeOwned>(name: &str) -> GoldenFile<C> {
    let path = fixture_path(name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read the golden {}: {e}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("the golden {name} is not its shape: {e}"))
}

/// Writes the golden as pretty JSON with a final newline — only from a `regenerate_*` test.
pub fn write_fixture<C: Serialize>(name: &str, golden: &GoldenFile<C>) {
    let text = serde_json::to_string_pretty(golden).expect("serialize the golden") + "\n";
    std::fs::create_dir_all(FIXTURE_DIR).expect("create the golden folder");
    std::fs::write(fixture_path(name), text).expect("write the golden");
}

// ── guest rules ──────────────────────────────────────────────────────────────

/// Why a skipped member is not the guest's ([`COMPARISON`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Skip {
    /// Native behaviour the WIT contract cannot carry.
    NativeOnly,
    /// The host answers here itself and never calls the guest.
    HostAnswered,
    /// The host sets this value.
    HostSet,
    /// The host's record of what it did — not a guest output.
    HostObserved,
}

/// What a guest rule does to the expected side at its spot ([`COMPARISON`] says it in words for the guest crate).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Skip {
        kind: Skip,
        guest_may_carry: bool,
    },
    HostReplaces {
        guest: Value,
    },
    StripPrefix(String),
    RemoveEnv(Vec<String>),
    UnprependPath(String),
    Placeholder {
        host_value: String,
        placeholder: String,
    },
}

/// One spot of a case's expected value that a rule turns into the guest expectation, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuestRule {
    /// A JSON pointer into the recorded expected value.
    pub at: String,
    pub rule: Rule,
    pub why: String,
}

impl GuestRule {
    pub fn new(at: impl Into<String>, rule: Rule, why: &str) -> Self {
        Self {
            at: at.into(),
            rule,
            why: why.to_owned(),
        }
    }

    pub fn skip(at: impl Into<String>, kind: Skip, guest_may_carry: bool, why: &str) -> Self {
        Self::new(
            at,
            Rule::Skip {
                kind,
                guest_may_carry,
            },
            why,
        )
    }
}

/// Every string at or below `value`, changed by `change`.
fn each_string(value: &mut Value, change: &dyn Fn(&mut String)) {
    match value {
        Value::String(text) => change(text),
        Value::Array(items) => items.iter_mut().for_each(|v| each_string(v, change)),
        Value::Object(map) => map.values_mut().for_each(|v| each_string(v, change)),
        _ => {}
    }
}

/// One non-skip rule on the expected side at its spot.
fn apply(value: &mut Value, rule: &Rule) {
    match rule {
        Rule::HostReplaces { guest } => *value = guest.clone(),
        Rule::StripPrefix(prefix) => each_string(value, &|text| {
            if let Some(rest) = text.strip_prefix(prefix.as_str()) {
                *text = rest.to_owned();
            }
        }),
        Rule::Placeholder {
            host_value,
            placeholder,
        } => each_string(value, &|text| {
            *text = text.replacen(host_value, placeholder, 1)
        }),
        Rule::RemoveEnv(names) => {
            if let Value::Array(pairs) = value {
                pairs.retain(|pair| {
                    !pair[0]
                        .as_str()
                        .is_some_and(|k| names.iter().any(|n| n == k))
                });
            }
        }
        Rule::UnprependPath(dir) => {
            for pair in value.as_array_mut().into_iter().flatten() {
                if pair[0] != "PATH" {
                    continue;
                }
                let Some(path) = pair[1].as_str() else {
                    continue;
                };
                let mut entries: Vec<&str> = path.split(';').collect();
                if entries.first() == Some(&dir.as_str()) {
                    entries.remove(0);
                    pair[1] = Value::String(entries.join(";"));
                }
            }
        }
        Rule::Skip { .. } => {}
    }
}

/// The parent pointer and the member name of `at`.
fn split_pointer(at: &str) -> (&str, String) {
    let (parent, last) = at.rsplit_once('/').unwrap_or(("", at));
    (parent, last.replace("~1", "/").replace("~0", "~"))
}

fn remove_member(value: &mut Value, at: &str) {
    let (parent, member) = split_pointer(at);
    if let Some(Value::Object(map)) = value.pointer_mut(parent) {
        map.remove(&member);
    }
}

/// The guest expectation ([`COMPARISON`]): `expected` with the rules applied in order, then the skipped members
///   taken off. Only ever applied to an expected (native) value — never to a guest's answer.
pub fn guest_expectation(expected: &Value, rules: &[GuestRule]) -> Value {
    let mut out = expected.clone();
    for r in rules {
        if let Some(spot) = out.pointer_mut(&r.at) {
            apply(spot, &r.rule);
        }
    }
    for r in rules {
        if matches!(r.rule, Rule::Skip { .. }) {
            remove_member(&mut out, &r.at);
        }
    }
    out
}

/// Whether a guest's raw answer meets the expectation: exactly equal, once the members a skip lets the guest carry
///   (`guest_may_carry`) are taken off the guest's answer — the only change made to the guest's side.
pub fn guest_matches(expectation: &Value, guest: &Value, rules: &[GuestRule]) -> bool {
    let mut guest = guest.clone();
    for r in rules {
        if let Rule::Skip {
            guest_may_carry: true,
            ..
        } = r.rule
        {
            remove_member(&mut guest, &r.at);
        }
    }
    *expectation == guest
}

/// What is wrong with `rules` against the recorded `expected`: a spot that is not there, a skip that does not name
///   an object member or skips a whole array or object (other than /result and /written), a rule that changes nothing.
pub fn rule_problems(expected: &Value, rules: &[GuestRule]) -> Vec<String> {
    let mut out = Vec::new();
    for r in rules {
        let Some(spot) = expected.pointer(&r.at) else {
            out.push(format!("guest rule at {} names no spot", r.at));
            continue;
        };
        let strings = || {
            let mut all = Vec::new();
            collect_strings(spot, &mut all);
            all
        };
        let fine = match &r.rule {
            Rule::Skip { .. } => {
                let member = expected
                    .pointer(split_pointer(&r.at).0)
                    .is_some_and(Value::is_object);
                let whole = spot.is_array() || spot.is_object();
                member && (!whole || r.at == "/result" || r.at == "/written")
            }
            Rule::HostReplaces { guest } => guest != spot,
            Rule::StripPrefix(prefix) => strings().iter().any(|s| s.starts_with(prefix.as_str())),
            Rule::Placeholder { host_value, .. } => {
                strings()
                    .iter()
                    .map(|s| s.matches(host_value.as_str()).count())
                    .sum::<usize>()
                    == 1
            }
            Rule::RemoveEnv(names) => names.iter().all(|n| {
                spot.as_array()
                    .into_iter()
                    .flatten()
                    .any(|pair| pair[0].as_str() == Some(n.as_str()))
            }),
            Rule::UnprependPath(dir) => spot.as_array().into_iter().flatten().any(|pair| {
                pair[0] == "PATH"
                    && pair[1].as_str().and_then(|p| p.split(';').next()) == Some(dir.as_str())
            }),
        };
        if !fine {
            out.push(format!(
                "guest rule at {} does not fit the recorded value",
                r.at
            ));
        }
    }
    out
}

fn collect_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.push(text.clone()),
        Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

// ── replay ───────────────────────────────────────────────────────────────────

/// One case replayed: the golden's expected value and guest rules beside what the native code answers now and the
///   rules this run derives.
pub struct Replay {
    pub id: String,
    pub expected: Value,
    pub rules: Vec<GuestRule>,
    pub answer: Value,
    pub rules_now: Vec<GuestRule>,
}

impl Replay {
    /// A case without guest rules.
    pub fn plain(id: String, expected: Value, answer: Value) -> Self {
        Self {
            id,
            expected,
            rules: Vec::new(),
            answer,
            rules_now: Vec::new(),
        }
    }
}

/// Asserts every case agrees — the native answer exactly, the guest rules (as this run derives them, and fitting the
///   recorded value), and the guest expectation ([`COMPARISON`]) met by the native answer with the host's work taken
///   off by this run's rules (what a guest gives) — listing every case that drifted with its current answer. Off
///   Windows the cases in `os_dependent` are skipped, counted and printed.
pub fn assert_replay(name: &str, regenerate: &str, os_dependent: &[&str], results: Vec<Replay>) {
    assert!(!results.is_empty(), "the golden {name} has no case");
    for id in os_dependent {
        assert!(
            results.iter().any(|r| r.id == *id),
            "the OS-dependent case {id} is a case of {name}"
        );
    }
    let skip_here = |id: &str| !windows_paths() && os_dependent.contains(&id);
    let skipped: Vec<&str> = results
        .iter()
        .map(|r| r.id.as_str())
        .filter(|id| skip_here(id))
        .collect();
    eprintln!(
        "{name}: {} cases compared, {} OS-dependent cases skipped on this OS {skipped:?}",
        results.len() - skipped.len(),
        skipped.len()
    );
    let drift: Vec<String> = results
        .iter()
        .filter(|r| !skip_here(&r.id))
        .filter_map(|r| {
            let mut why = rule_problems(&r.expected, &r.rules);
            if r.expected != r.answer {
                why.push("the native answer differs".to_owned());
            }
            if r.rules != r.rules_now {
                why.push("the guest rules differ".to_owned());
            }
            let expectation = guest_expectation(&r.expected, &r.rules);
            let as_guest = guest_expectation(&r.answer, &r.rules_now);
            if !guest_matches(&expectation, &as_guest, &r.rules) {
                why.push("the guest expectation differs".to_owned());
            }
            (!why.is_empty()).then(|| {
                format!(
                    "case {} ({}):\n{}\nguest rules now: {}",
                    r.id,
                    why.join("; "),
                    serde_json::to_string_pretty(&r.answer).expect("serialize"),
                    serde_json::to_string(&r.rules_now).expect("serialize")
                )
            })
        })
        .collect();
    assert!(
        drift.is_empty(),
        "{} of {} cases of {name} differ — the guest must reproduce these goldens, so change them only for an intended \
         native change (regenerate with `{regenerate}`). Current answers:\n{}",
        drift.len(),
        results.len(),
        drift.join("\n")
    );
}

/// The console wrapping prefix — `Some((wrapping program, leading args))` only on an OS where `console_command` wraps.
fn console_wrapper() -> Option<(String, Vec<String>)> {
    const PROBE: &str = "harness-golden-probe";
    let (program, mut args) = console_command(PROBE, Vec::new());
    if program == PROBE {
        return None;
    }
    assert_eq!(
        args.pop().as_deref(),
        Some(PROBE),
        "the end of the wrapped form = the wrapped program"
    );
    Some((program, args))
}

/// `(wrapped, program, args)` with the console wrapping taken off — the wrapping is the host's (the guest gives a plain
/// program), so a golden records the unwrapped form and whether it was wrapped. Same rule as `launch_argv_golden.rs`.
pub fn unwrap_console(program: &str, args: &[String]) -> (bool, String, Vec<String>) {
    if let Some((wrapper, head)) = console_wrapper() {
        if program == wrapper && args.len() > head.len() && args[..head.len()] == head[..] {
            return (
                true,
                args[head.len()].clone(),
                args[head.len() + 1..].to_vec(),
            );
        }
    }
    (false, program.to_string(), args.to_vec())
}
