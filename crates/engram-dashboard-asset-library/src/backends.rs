//! The harness registry seam. Every per-harness answer this crate uses comes from a [`SettingsView`] reached through
//! [`Backends`], so a harness added to the registry works here with no change, and tests inject a registry with a
//! fake extra harness.
//!
//! ★Through the port only★ (ADR-0311 · ADR-0441): the production registry asks the injected harness port
//! ([`HarnessLookup`]) — a settings answer is owned ([`SettingsAnswer::Ready`]), and a harness that cannot answer is a notice
//! ([`SettingsAnswer::Unavailable`]), never an unknown word. Tag classification ("is this word a harness") uses the no-wait
//! known-id check ([`Backends::knows`]).
// TRD S25 step-7 §1-1 · §3-3a
// ADR-0334
// ADR-0367
// ADR-0441

use std::sync::Arc;

use engram_dashboard_agent::backend::native::NativeHarnesses;
use engram_dashboard_agent::backend::{CallCtx, SettingsView};
use engram_dashboard_agent::harness_lookup::{HarnessLookup, HarnessUnavailable};
use engram_dashboard_agent::launch::{escape_controls, Reason, AGENT_HARNESS_UNAVAILABLE};
use engram_dashboard_agent::profile::fold_harness_id;

/// A harness's settings answer.
// ADR-0441
#[derive(Clone)]
pub enum SettingsAnswer {
    /// No harness of this word takes settings now — today's unknown-word problem.
    Unknown,
    /// The harness exists but could not answer — the reason; a launch check fails closed on it and preset editing shows
    /// it as a notice, never as an unknown word.
    Unavailable(String),
    Ready(Arc<dyn SettingsView>),
}

impl SettingsAnswer {
    /// The view, when there is one.
    pub fn ready(self) -> Option<Arc<dyn SettingsView>> {
        match self {
            SettingsAnswer::Ready(view) => Some(view),
            SettingsAnswer::Unknown | SettingsAnswer::Unavailable(_) => None,
        }
    }
}

impl std::fmt::Debug for SettingsAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SettingsAnswer::Unknown => f.write_str("Unknown"),
            SettingsAnswer::Unavailable(why) => f.debug_tuple("Unavailable").field(why).finish(),
            SettingsAnswer::Ready(view) => f.debug_tuple("Ready").field(&view.backend()).finish(),
        }
    }
}

/// The registered harness settings views.
// ADR-0367
// ADR-0441
pub trait Backends: Send + Sync {
    /// Whether `word` names a harness the registry accepts now (folded and trimmed) — no wait. Tag classification and
    /// canonical spellings use this.
    fn knows(&self, word: &str) -> bool;

    /// The settings view of the harness named `word` (folded and trimmed). May wait for a loading harness up to `ctx`'s
    /// deadline.
    fn for_word(&self, word: &str, ctx: &CallCtx) -> SettingsAnswer;

    /// Every harness the registry accepts now with its answer, in registry order.
    fn all(&self, ctx: &CallCtx) -> Vec<(String, SettingsAnswer)>;

    /// [`Backends::for_word`] without the loading wait: a harness still loading answers `Unavailable` with its loading
    /// reason at once; any other answer is `for_word`'s, its harness calls within `ctx`. For a caller that must not
    /// block — the service's construction, before the daemon's modules load (ADR-0441). The default is `for_word` (a
    /// registry that never waits).
    fn for_word_now(&self, word: &str, ctx: &CallCtx) -> SettingsAnswer {
        self.for_word(word, ctx)
    }
}

/// The reason of a harness that could not answer a settings question (`why` = its reason): a launch check fails closed on it
/// and preset editing shows it — never an unknown word (ADR-0441).
// ADR-0441
pub(crate) fn harness_unavailable_reason(harness: &str, why: &str) -> Reason {
    Reason {
        code: AGENT_HARNESS_UNAVAILABLE.to_owned(),
        args: serde_json::json!({ "harness": escape_controls(harness), "why": escape_controls(why) }),
        line: None,
    }
}

/// The id a known `word` is stored and compared as — `None` = no harness has it.
pub(crate) fn known_id(backends: &dyn Backends, word: &str) -> Option<String> {
    backends.knows(word).then(|| fold_harness_id(word))
}

/// The production registry: the injected harness port. ★The only caller of the port in this crate★ — everything else
/// takes `&dyn Backends`.
// ADR-0367
// ADR-0441
#[derive(Clone)]
pub struct AgentBackends(Arc<dyn HarnessLookup>);

impl AgentBackends {
    pub fn new(harnesses: Arc<dyn HarnessLookup>) -> Self {
        Self(harnesses)
    }

    /// The native harnesses only — for assemblies that scan no plugin folder (and tests).
    pub fn native() -> Self {
        Self(Arc::new(NativeHarnesses))
    }

    /// The settings answer for `word`: the harness looked up within `lookup` (how long a loading harness is waited for),
    /// then asked for its view within `ctx`.
    fn answer(&self, word: &str, lookup: &CallCtx, ctx: &CallCtx) -> SettingsAnswer {
        // ADR-0441: the no-wait known-id check first — a word no harness the doors accept has (unknown, or an untrusted
        //   third-party plugin harness — ADR-0453) answers `Unknown` at once, never after a loading wait.
        if self.0.known(word).is_err() {
            return SettingsAnswer::Unknown;
        }
        match self.0.get(word, lookup) {
            // An untrusted third-party plugin harness answers like a word no harness has, as before plugins.
            Err(HarnessUnavailable::Unknown | HarnessUnavailable::Untrusted) => {
                SettingsAnswer::Unknown
            }
            Err(other) => SettingsAnswer::Unavailable(other.to_string()),
            Ok(handle) => match handle.harness().settings_view(ctx) {
                Ok(Some(view)) => SettingsAnswer::Ready(view),
                Ok(None) => SettingsAnswer::Unknown,
                Err(why) => SettingsAnswer::Unavailable(why.to_string()),
            },
        }
    }
}

impl Backends for AgentBackends {
    fn knows(&self, word: &str) -> bool {
        self.0.known(word).is_ok()
    }

    fn for_word(&self, word: &str, ctx: &CallCtx) -> SettingsAnswer {
        self.answer(word, ctx, ctx)
    }

    fn for_word_now(&self, word: &str, ctx: &CallCtx) -> SettingsAnswer {
        // The lookup's deadline is now, so `get` does not wait (its contract: up to the shorter of the loading wait and
        //   the deadline); the harness calls after it keep the caller's whole `ctx` — a loaded harness answers as ever,
        //   never "past the deadline".
        self.answer(word, &CallCtx::until(std::time::Instant::now()), ctx)
    }

    fn all(&self, ctx: &CallCtx) -> Vec<(String, SettingsAnswer)> {
        let mut answers: Vec<(String, SettingsAnswer)> = Vec::new();
        for row in self.0.list() {
            if answers.iter().any(|(id, _)| *id == row.id) || !self.knows(&row.id) {
                continue;
            }
            let lookup = self.for_word(&row.id, ctx);
            if !matches!(lookup, SettingsAnswer::Unknown) {
                answers.push((row.id, lookup));
            }
        }
        answers
    }
}

/// Test registries. [`fake::WordBackends`] — backends that only know their word, for tests whose subject asks the
/// registry nothing but whether a word is known (every other port method panics, except `instructions_append`,
/// which answers the trait default `false`). [`fake::Registry`] — the native harnesses' real views plus
/// [`fake::Scripted`] backends. A fake backend stands for a harness the registry admits later.
#[cfg(test)]
pub(crate) mod fake {
    use std::path::Path;

    use engram_dashboard_agent::backend::settings_check::{
        CommandLine, ConfigOrigin, FolderEntry, FolderLoad, FolderLoadKind, FolderLoadSet,
        FolderUnsure, FrontMatterParser, InstructionLoad, ModeLoads, NativePlaces,
        NativeSkillRoots, NoticeCodes, SkillFormat, UnsureWhy,
    };
    use engram_dashboard_agent::backend::{CallCtx, HarnessCallError, SettingsView};
    use engram_dashboard_agent::launch::{Notice, Reason};
    use engram_dashboard_agent::profile::AgentOutputFormat;
    use serde_json::Value;
    use std::sync::Arc;

    use super::{Backends, SettingsAnswer};

    pub(crate) struct WordOnly(pub &'static str);

    pub(crate) struct WordBackends(pub Vec<WordOnly>);

    impl WordBackends {
        pub(crate) fn new(words: &[&'static str]) -> Self {
            Self(words.iter().map(|&word| WordOnly(word)).collect())
        }
    }

    impl WordBackends {
        fn find(&self, word: &str) -> Option<&'static str> {
            self.0
                .iter()
                .find(|check| check.0.eq_ignore_ascii_case(word.trim()))
                .map(|check| check.0)
        }
    }

    impl Backends for WordBackends {
        fn knows(&self, word: &str) -> bool {
            self.find(word).is_some()
        }

        fn for_word(&self, word: &str, _: &CallCtx) -> SettingsAnswer {
            match self.find(word) {
                Some(word) => SettingsAnswer::Ready(Arc::new(WordOnly(word))),
                None => SettingsAnswer::Unknown,
            }
        }

        fn all(&self, _: &CallCtx) -> Vec<(String, SettingsAnswer)> {
            self.0
                .iter()
                .map(|check| {
                    let view: Arc<dyn SettingsView> = Arc::new(WordOnly(check.0));
                    (check.0.to_owned(), SettingsAnswer::Ready(view))
                })
                .collect()
        }
    }

    impl WordOnly {
        fn backend(&self) -> &str {
            self.0
        }
        fn loads(&self, _: AgentOutputFormat) -> ModeLoads {
            unimplemented!("word-only fake")
        }
        fn accepts_skill_name(&self, _: &str, _: AgentOutputFormat) -> bool {
            unimplemented!("word-only fake")
        }
        fn folder_entry_blocks(&self, _: &Path) -> bool {
            unimplemented!("word-only fake")
        }
        fn working_folder_blocks(&self, _: &Path, _: AgentOutputFormat) -> Option<Reason> {
            unimplemented!("word-only fake")
        }
        fn notice_codes(&self, _: AgentOutputFormat) -> NoticeCodes {
            unimplemented!("word-only fake")
        }
        fn folder_listing_at_launch(&self, _: AgentOutputFormat) -> bool {
            unimplemented!("word-only fake")
        }
        fn folder_load_set(
            &self,
            _: &[FolderEntry],
            _: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
            _: AgentOutputFormat,
        ) -> FolderLoadSet {
            unimplemented!("word-only fake")
        }
        fn skill_format(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &dyn FrontMatterParser,
            _: AgentOutputFormat,
        ) -> SkillFormat {
            unimplemented!("word-only fake")
        }
        fn command_line_args(&self, _: &Value) -> Result<Vec<String>, Reason> {
            unimplemented!("word-only fake")
        }
        fn command_line_fits(&self, _: &CommandLine<'_>) -> Result<Vec<Notice>, Reason> {
            unimplemented!("word-only fake")
        }
        fn native_skill_roots(
            &self,
            _: &NativePlaces<'_>,
            _: AgentOutputFormat,
        ) -> NativeSkillRoots {
            unimplemented!("word-only fake")
        }
        fn root_skills(
            &self,
            _: &[FolderEntry],
            _: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
        ) -> FolderLoadSet {
            unimplemented!("word-only fake")
        }
        fn instructions_append(&self, _: AgentOutputFormat) -> bool {
            false
        }
    }

    engram_dashboard_agent::infallible_settings_view!(WordOnly);

    /// A registry of any views — the native harnesses' real ones beside [`Scripted`] fakes that stand for a harness the
    /// registry admits later. A test that reads a fake's records after the run leaks it and passes the `'static`
    /// reference ([`Registry::of`]).
    pub(crate) struct Registry(pub Vec<Arc<dyn SettingsView>>);

    impl Registry {
        /// The native harnesses' real views, then `extra` in order.
        pub(crate) fn real_and(extra: Vec<Scripted>) -> Self {
            let mut views: Vec<Arc<dyn SettingsView>> = super::AgentBackends::native()
                .all(&CallCtx::capped())
                .into_iter()
                .filter_map(|(_, lookup)| lookup.ready())
                .collect();
            views.extend(
                extra
                    .into_iter()
                    .map(|check| Arc::new(check) as Arc<dyn SettingsView>),
            );
            Self(views)
        }

        /// A registry of `'static` views, in order.
        pub(crate) fn of(views: Vec<&'static dyn SettingsView>) -> Self {
            Self(
                views
                    .into_iter()
                    .map(|view| Arc::new(StaticView(view)) as Arc<dyn SettingsView>)
                    .collect(),
            )
        }
    }

    impl Backends for Registry {
        fn knows(&self, word: &str) -> bool {
            self.0
                .iter()
                .any(|check| check.backend().eq_ignore_ascii_case(word.trim()))
        }

        fn for_word(&self, word: &str, _: &CallCtx) -> SettingsAnswer {
            self.0
                .iter()
                .find(|check| check.backend().eq_ignore_ascii_case(word.trim()))
                .map_or(SettingsAnswer::Unknown, |check| {
                    SettingsAnswer::Ready(check.clone())
                })
        }

        fn all(&self, _: &CallCtx) -> Vec<(String, SettingsAnswer)> {
            self.0
                .iter()
                .map(|check| {
                    (
                        check.backend().to_owned(),
                        SettingsAnswer::Ready(check.clone()),
                    )
                })
                .collect()
        }
    }

    /// A `'static` view behind an `Arc` — answers as the view it holds.
    struct StaticView(&'static dyn SettingsView);

    impl SettingsView for StaticView {
        fn backend(&self) -> &str {
            self.0.backend()
        }
        fn loads(
            &self,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<ModeLoads, HarnessCallError> {
            self.0.loads(mode, ctx)
        }
        fn accepts_skill_name(
            &self,
            name: &str,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            self.0.accepts_skill_name(name, mode, ctx)
        }
        fn folder_entry_blocks(
            &self,
            folder: &Path,
            ctx: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            self.0.folder_entry_blocks(folder, ctx)
        }
        fn working_folder_blocks(
            &self,
            cwd: &Path,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<Option<Reason>, HarnessCallError> {
            self.0.working_folder_blocks(cwd, mode, ctx)
        }
        fn notice_codes(
            &self,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<NoticeCodes, HarnessCallError> {
            self.0.notice_codes(mode, ctx)
        }
        fn folder_listing_at_launch(
            &self,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            self.0.folder_listing_at_launch(mode, ctx)
        }
        fn folder_load_set(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
            parser: &dyn FrontMatterParser,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<FolderLoadSet, HarnessCallError> {
            self.0.folder_load_set(entries, read, parser, mode, ctx)
        }
        fn skill_format(
            &self,
            file_name: &str,
            folder_name: &str,
            text: &str,
            parser: &dyn FrontMatterParser,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<SkillFormat, HarnessCallError> {
            self.0
                .skill_format(file_name, folder_name, text, parser, mode, ctx)
        }
        fn command_line_args(
            &self,
            raw: &Value,
            ctx: &CallCtx,
        ) -> Result<Result<Vec<String>, Reason>, HarnessCallError> {
            self.0.command_line_args(raw, ctx)
        }
        fn command_line_fits(
            &self,
            line: &CommandLine<'_>,
            ctx: &CallCtx,
        ) -> Result<Result<Vec<Notice>, Reason>, HarnessCallError> {
            self.0.command_line_fits(line, ctx)
        }
        fn instructions_append(
            &self,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            self.0.instructions_append(mode, ctx)
        }
        fn native_skill_roots(
            &self,
            places: &NativePlaces<'_>,
            mode: AgentOutputFormat,
            ctx: &CallCtx,
        ) -> Result<NativeSkillRoots, HarnessCallError> {
            self.0.native_skill_roots(places, mode, ctx)
        }
        fn root_skills(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
            parser: &dyn FrontMatterParser,
            ctx: &CallCtx,
        ) -> Result<FolderLoadSet, HarnessCallError> {
            self.0.root_skills(entries, read, parser, ctx)
        }
    }

    /// A view whose harness never answers: every settings question is `Unavailable(<word> busy)` — what a guest past its
    /// deadline or switched off answers (ADR-0441).
    pub(crate) struct Failing(pub &'static str);

    impl Failing {
        fn why(&self) -> HarnessCallError {
            HarnessCallError::Unavailable(format!("{} busy", self.0))
        }
    }

    impl SettingsView for Failing {
        fn backend(&self) -> &str {
            self.0
        }
        fn loads(&self, _: AgentOutputFormat, _: &CallCtx) -> Result<ModeLoads, HarnessCallError> {
            Err(self.why())
        }
        fn accepts_skill_name(
            &self,
            _: &str,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            Err(self.why())
        }
        fn folder_entry_blocks(&self, _: &Path, _: &CallCtx) -> Result<bool, HarnessCallError> {
            Err(self.why())
        }
        fn working_folder_blocks(
            &self,
            _: &Path,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<Option<Reason>, HarnessCallError> {
            Err(self.why())
        }
        fn notice_codes(
            &self,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<NoticeCodes, HarnessCallError> {
            Err(self.why())
        }
        fn folder_listing_at_launch(
            &self,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<bool, HarnessCallError> {
            Err(self.why())
        }
        fn folder_load_set(
            &self,
            _: &[FolderEntry],
            _: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<FolderLoadSet, HarnessCallError> {
            Err(self.why())
        }
        fn skill_format(
            &self,
            _: &str,
            _: &str,
            _: &str,
            _: &dyn FrontMatterParser,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<SkillFormat, HarnessCallError> {
            Err(self.why())
        }
        fn command_line_args(
            &self,
            _: &Value,
            _: &CallCtx,
        ) -> Result<Result<Vec<String>, Reason>, HarnessCallError> {
            Err(self.why())
        }
        fn command_line_fits(
            &self,
            _: &CommandLine<'_>,
            _: &CallCtx,
        ) -> Result<Result<Vec<Notice>, Reason>, HarnessCallError> {
            Err(self.why())
        }
        fn native_skill_roots(
            &self,
            _: &NativePlaces<'_>,
            _: AgentOutputFormat,
            _: &CallCtx,
        ) -> Result<NativeSkillRoots, HarnessCallError> {
            Err(self.why())
        }
        fn root_skills(
            &self,
            _: &[FolderEntry],
            _: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
            _: &CallCtx,
        ) -> Result<FolderLoadSet, HarnessCallError> {
            Err(self.why())
        }
    }

    /// A fake backend with simple, fixed answers — what a test needs from a backend no code here knows by name:
    ///
    /// - `command_line_args`: an object holding the key `unsafe` is refused (`<word>-line-unsafe`), carrying the line
    ///   that key's value names when it is a number (a line the port cannot know — the check must replace it), else
    ///   no line; an object whose `args` is a list gives its string items; anything else is `Ok([])`.
    /// - `skill_format`: `Invalid(<word>-skill-refused)` when the text holds `refuse`, else `Valid` named after the
    ///   folder.
    /// - `loads`: `StreamJson` every instruction, skill and hook; `Terminal` only the built-in priming, no skill and
    ///   no hook.
    /// - `accepts_skill_name`: a name not holding `bad`. `folder_entry_blocks`: a path holding `blocked`.
    /// - `notice_codes`: `Terminal` → `omitted` = `<word>-omitted`, `folder_omitted` = `<word>-folder-omitted`,
    ///   `hooks_omitted` = [`Scripted::hooks_omitted`] (`<word>-hooks-omitted` by default); `StreamJson` → `same_name` =
    ///   `<word>-same-name`.
    /// - `folder_listing_at_launch`: always. `folder_load_set`: a top-level `RULES.md` that reads is an instruction row
    ///   — `StreamJson` loads and carries it, `Terminal` omits it; nothing else.
    /// - `working_folder_blocks`: never. `command_line_fits`: fits unless the line's `instructions` hold
    ///   [`Scripted::refuse_holding`] (`<word>-line-too-long` with [`Scripted::refusal_args`]), and records every
    ///   line's `instructions` in [`Scripted::lines`], its `config_args` with their `config_origins` in
    ///   [`Scripted::config`] and its hooks' paths in [`Scripted::hook_paths`]; a line that fits answers one notice of
    ///   code [`Scripted::fit_notice`] whose `args` = `{instructions}` (that line's text, or `null`), none when it is
    ///   `None`. No native skill roots; `root_skills` finds nothing.
    /// - `instructions_append`: [`Scripted::append`] — `false` by default, the trait default (instructions replace the
    ///   user's own).
    pub(crate) struct Scripted {
        pub word: &'static str,
        omitted: &'static str,
        folder_omitted: &'static str,
        same_name: &'static str,
        /// The `Terminal` `hooks_omitted` code — `None` stands for a backend that names no such notice.
        pub hooks_omitted: Option<&'static str>,
        /// The `instructions` of every line `command_line_fits` was asked about, in order.
        pub lines: std::sync::Arc<std::sync::Mutex<Vec<Option<String>>>>,
        /// A text whose presence in the instructions makes `command_line_fits` refuse the line.
        pub refuse_holding: Option<&'static str>,
        /// The `args` of that refusal (`{}` by default — the command line as a whole).
        pub refusal_args: Value,
        /// The `config_args` and `config_origins` of every line `command_line_fits` was asked about, in order.
        pub config: std::sync::Arc<std::sync::Mutex<Vec<(Vec<String>, Vec<ConfigOrigin>)>>>,
        /// The library paths of the `hooks` of every line `command_line_fits` was asked about, in order.
        pub hook_paths: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        /// The code of the notice `command_line_fits` answers for a line that fits — `None` (the default) = none.
        pub fit_notice: Option<&'static str>,
        pub append: bool,
        /// Whether `folder_load_set` reads every listed file first, as a plugin harness's host does (ADR-0438), naming a
        ///   failed read of the file it loads as `unsure`, as the native views do.
        pub reads_every_file: bool,
    }

    impl Scripted {
        pub(crate) fn new(word: &'static str) -> Self {
            let code = |what: &str| -> &'static str {
                Box::leak(format!("{word}-{what}").into_boxed_str())
            };
            Self {
                word,
                omitted: code("omitted"),
                folder_omitted: code("folder-omitted"),
                same_name: code("same-name"),
                hooks_omitted: Some(code("hooks-omitted")),
                lines: Default::default(),
                refuse_holding: None,
                refusal_args: serde_json::json!({}),
                config: Default::default(),
                hook_paths: Default::default(),
                fit_notice: None,
                append: false,
                reads_every_file: false,
            }
        }

        fn reason(&self, what: &str, line: Option<u32>) -> Reason {
            Reason {
                code: format!("{}-{what}", self.word),
                args: serde_json::json!({}),
                line,
            }
        }
    }

    impl Scripted {
        fn backend(&self) -> &str {
            self.word
        }
        fn loads(&self, mode: AgentOutputFormat) -> ModeLoads {
            match mode {
                AgentOutputFormat::StreamJson => ModeLoads {
                    instructions: InstructionLoad::All,
                    skills: true,
                    hooks: true,
                },
                AgentOutputFormat::Terminal => ModeLoads {
                    instructions: InstructionLoad::BuiltinPrimingOnly,
                    skills: false,
                    hooks: false,
                },
            }
        }
        fn accepts_skill_name(&self, name: &str, _: AgentOutputFormat) -> bool {
            !name.contains("bad")
        }
        fn folder_entry_blocks(&self, folder: &Path) -> bool {
            folder.to_string_lossy().contains("blocked")
        }
        fn working_folder_blocks(&self, _: &Path, _: AgentOutputFormat) -> Option<Reason> {
            None
        }
        fn notice_codes(&self, mode: AgentOutputFormat) -> NoticeCodes {
            match mode {
                AgentOutputFormat::Terminal => NoticeCodes {
                    omitted: Some(self.omitted),
                    folder_omitted: Some(self.folder_omitted),
                    same_name: None,
                    hooks_omitted: self.hooks_omitted,
                },
                AgentOutputFormat::StreamJson => NoticeCodes {
                    same_name: Some(self.same_name),
                    ..NoticeCodes::default()
                },
            }
        }
        fn folder_listing_at_launch(&self, _: AgentOutputFormat) -> bool {
            true
        }
        fn folder_load_set(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
            mode: AgentOutputFormat,
        ) -> FolderLoadSet {
            let mut unsure = Vec::new();
            if self.reads_every_file {
                for entry in entries {
                    let FolderEntry::File(path) = entry else {
                        continue;
                    };
                    if let Err(error) = read(path) {
                        if path == Path::new("RULES.md") {
                            unsure.push(FolderUnsure {
                                path: path.clone(),
                                kind: Some(FolderLoadKind::Instructions),
                                why: UnsureWhy::Unreadable(error.to_string()),
                            });
                        }
                    }
                }
            }
            let rows: Vec<FolderLoad> = entries
                .iter()
                .filter_map(|entry| match entry {
                    FolderEntry::File(path) if path == Path::new("RULES.md") => Some(path),
                    _ => None,
                })
                .filter(|path| read(path).is_ok())
                .map(|path| FolderLoad {
                    path: path.clone(),
                    kind: FolderLoadKind::Instructions,
                })
                .collect();
            match mode {
                AgentOutputFormat::StreamJson => FolderLoadSet {
                    loads: rows.clone(),
                    carried: rows,
                    unsure,
                    ..FolderLoadSet::default()
                },
                AgentOutputFormat::Terminal => FolderLoadSet {
                    omitted: rows,
                    unsure,
                    ..FolderLoadSet::default()
                },
            }
        }
        fn skill_format(
            &self,
            _: &str,
            folder_name: &str,
            text: &str,
            _: &dyn FrontMatterParser,
            _: AgentOutputFormat,
        ) -> SkillFormat {
            if text.contains("refuse") {
                SkillFormat::Invalid(self.reason("skill-refused", None))
            } else {
                SkillFormat::Valid {
                    name: folder_name.to_owned(),
                    description: String::new(),
                }
            }
        }
        fn command_line_args(&self, raw: &Value) -> Result<Vec<String>, Reason> {
            match raw.get("unsafe") {
                Some(at) => {
                    let line = at.as_u64().and_then(|n| u32::try_from(n).ok());
                    Err(self.reason("line-unsafe", line))
                }
                None => Ok(raw
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|args| {
                        args.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default()),
            }
        }
        fn command_line_fits(&self, line: &CommandLine<'_>) -> Result<Vec<Notice>, Reason> {
            let instructions = line.instructions.map(str::to_owned);
            engram_dashboard_base::sync::lock(&self.lines).push(instructions);
            engram_dashboard_base::sync::lock(&self.config)
                .push((line.config_args.to_vec(), line.config_origins.to_vec()));
            engram_dashboard_base::sync::lock(&self.hook_paths)
                .push(line.hooks.iter().map(|hook| hook.path.clone()).collect());
            match (line.instructions, self.refuse_holding) {
                (Some(text), Some(refused)) if text.contains(refused) => Err(Reason {
                    args: self.refusal_args.clone(),
                    ..self.reason("line-too-long", None)
                }),
                _ => Ok(self
                    .fit_notice
                    .map(|code| Notice {
                        code: code.to_owned(),
                        args: serde_json::json!({ "instructions": line.instructions }),
                        line: None,
                    })
                    .into_iter()
                    .collect()),
            }
        }
        fn instructions_append(&self, _: AgentOutputFormat) -> bool {
            self.append
        }
        fn native_skill_roots(
            &self,
            _: &NativePlaces<'_>,
            _: AgentOutputFormat,
        ) -> NativeSkillRoots {
            NativeSkillRoots::default()
        }
        fn root_skills(
            &self,
            _: &[FolderEntry],
            _: &dyn Fn(&Path) -> std::io::Result<String>,
            _: &dyn FrontMatterParser,
        ) -> FolderLoadSet {
            FolderLoadSet::default()
        }
    }

    engram_dashboard_agent::infallible_settings_view!(Scripted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_agent::backend::native::registrations;
    use engram_dashboard_agent::harness_lookup::{HarnessHandle, HarnessListing};

    #[test]
    fn all_is_the_agent_registry_in_its_order() {
        let ours = AgentBackends::native().all(&CallCtx::capped());
        let ids: Vec<&str> = registrations().iter().map(|r| r.id).collect();
        assert_eq!(
            ours.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ids
        );
        for (id, lookup) in ours {
            let view = lookup
                .ready()
                .unwrap_or_else(|| panic!("{id}: a native view"));
            assert_eq!(view.backend(), id, "a view answers its own id");
        }
    }

    /// The settings entry folds case and trims like every id entry (ADR-0441).
    #[test]
    fn for_word_answers_like_the_agent_registry_in_any_case() {
        let backends = AgentBackends::native();
        for r in registrations() {
            for spelled in [
                r.id.to_owned(),
                r.id.to_ascii_uppercase(),
                capitalized(r.id),
                format!(" {} ", r.id),
            ] {
                assert!(backends.knows(&spelled), "{spelled:?}");
                let view = backends
                    .for_word(&spelled, &CallCtx::capped())
                    .ready()
                    .unwrap_or_else(|| panic!("{spelled:?}"));
                assert_eq!(view.backend(), r.id, "{spelled:?}");
                assert_eq!(known_id(&backends, &spelled).as_deref(), Some(r.id));
            }
        }
    }

    #[test]
    fn an_unknown_word_has_no_check() {
        let backends = AgentBackends::native();
        for word in ["", "nope", " ", "engram", "shell"] {
            assert!(!backends.knows(word), "{word:?}");
            assert!(
                matches!(
                    backends.for_word(word, &CallCtx::capped()),
                    SettingsAnswer::Unknown
                ),
                "{word:?}"
            );
        }
    }

    /// A port answering every unavailability in turn — the tri-state seam reads each one.
    struct Answers(HarnessUnavailable);

    impl HarnessLookup for Answers {
        fn get(&self, _: &str, _: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            Err(self.0.clone())
        }
        fn known(&self, _: &str) -> Result<(), HarnessUnavailable> {
            Ok(())
        }
        fn list(&self) -> Vec<HarnessListing> {
            Vec::new()
        }
    }

    /// A port whose `known` refuses — `get` would wait, so it must not be asked.
    struct Refuses(HarnessUnavailable, std::sync::atomic::AtomicUsize);

    impl HarnessLookup for Refuses {
        fn get(&self, _: &str, _: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(HarnessUnavailable::Loading)
        }
        fn known(&self, _: &str) -> Result<(), HarnessUnavailable> {
            Err(self.0.clone())
        }
        fn list(&self) -> Vec<HarnessListing> {
            Vec::new()
        }
    }

    /// `for_word` asks the no-wait known-id check first: an id the doors do not accept answers `Unknown` without asking
    /// `get` (which may wait for a loading harness) — tag classification never waits (ADR-0441).
    #[test]
    fn for_word_answers_unknown_from_the_no_wait_check_without_asking_get() {
        for refusal in [HarnessUnavailable::Unknown, HarnessUnavailable::Untrusted] {
            let port = Arc::new(Refuses(refusal.clone(), Default::default()));
            let backends = AgentBackends::new(port.clone());
            assert!(
                matches!(
                    backends.for_word("gemini", &CallCtx::capped()),
                    SettingsAnswer::Unknown
                ),
                "{refusal:?}"
            );
            assert_eq!(
                port.1.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "{refusal:?}: get was asked"
            );
        }
    }

    /// The seam is tri-state (ADR-0441): an id no harness has — or an untrusted third-party plugin harness — is today's
    /// unknown word; a harness that is loading, failed or switched off is a notice with its reason, never an unknown word.
    #[test]
    fn the_seam_answers_unknown_unavailable_or_ready() {
        let ctx = CallCtx::capped();
        for unknown in [HarnessUnavailable::Unknown, HarnessUnavailable::Untrusted] {
            let backends = AgentBackends::new(Arc::new(Answers(unknown.clone())));
            assert!(
                matches!(backends.for_word("x", &ctx), SettingsAnswer::Unknown),
                "{unknown:?}"
            );
        }
        for (unavailable, why) in [
            (
                HarnessUnavailable::Loading,
                "the agent harness is still loading",
            ),
            (
                HarnessUnavailable::Error("bad manifest".into()),
                "bad manifest",
            ),
            (HarnessUnavailable::Disabled("3 traps".into()), "3 traps"),
        ] {
            let backends = AgentBackends::new(Arc::new(Answers(unavailable)));
            match backends.for_word("x", &ctx) {
                SettingsAnswer::Unavailable(reason) => assert_eq!(reason, why),
                other => panic!("{why}: {other:?}"),
            }
        }
        assert!(matches!(
            AgentBackends::native().for_word("codex", &ctx),
            SettingsAnswer::Ready(_)
        ));
    }

    /// A port that records the deadline each lookup was given and answers `Loading`, or the native harness once loaded.
    struct Records(std::sync::Mutex<Vec<std::time::Instant>>, bool);

    impl HarnessLookup for Records {
        fn get(&self, id: &str, ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            self.0.lock().unwrap().push(ctx.deadline());
            match self.1 {
                true => NativeHarnesses.get(id, ctx),
                false => Err(HarnessUnavailable::Loading),
            }
        }
        fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
            NativeHarnesses.known(id)
        }
        fn list(&self) -> Vec<HarnessListing> {
            NativeHarnesses.list()
        }
    }

    /// The no-wait lookup gives the registry a deadline already reached, so a loading harness answers at once as
    /// loading; a loaded one still answers `Ready` (ADR-0441).
    #[test]
    fn for_word_now_never_waits_for_a_loading_harness_and_answers_a_loaded_one() {
        let ctx = CallCtx::capped();
        let loading = Arc::new(Records(Default::default(), false));
        let asked = std::time::Instant::now();
        match AgentBackends::new(loading.clone()).for_word_now("claude", &ctx) {
            SettingsAnswer::Unavailable(why) => {
                assert_eq!(why, HarnessUnavailable::Loading.to_string())
            }
            other => panic!("{other:?}"),
        }
        let given = loading.0.lock().unwrap().clone();
        assert!(
            given.len() == 1 && given[0] <= std::time::Instant::now() && given[0] >= asked,
            "the lookup's deadline is now, not the caller's: {given:?}"
        );
        assert!(given[0] < ctx.deadline());
        let loaded = Arc::new(Records(Default::default(), true));
        assert!(matches!(
            AgentBackends::new(loaded).for_word_now("claude", &ctx),
            SettingsAnswer::Ready(_)
        ));
    }

    fn capitalized(word: &str) -> String {
        let mut chars = word.chars();
        chars
            .next()
            .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
            .unwrap_or_default()
    }
}
