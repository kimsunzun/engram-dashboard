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
/// which answers the trait default `false`). [`fake::Registry`] — [`fake::Scripted`] views, under the built-in ids
/// ([`fake::Registry::builtin_like`]) or under an id no code here names (a harness the registry admits later). The
/// built-in ids' real settings answers are the built-in plugin's, tested in plugin-host `tests/builtin.rs`.
#[cfg(test)]
pub(crate) mod fake {
    use std::path::Path;

    use engram_dashboard_agent::backend::settings_check::{
        CommandLine, ConfigOrigin, FolderEntry, FolderLoad, FolderLoadKind, FolderLoadSet,
        FolderMalformed, FolderSkillName, FolderUnsure, FrontMatterParser, InstructionLoad,
        ModeLoads, NativePlaces, NativeSkillRoots, NoticeCodes, SkillFormat, UnsureWhy,
    };
    use engram_dashboard_agent::backend::{
        AgentHarness, CallCtx, HarnessCallError, SettingsView, ShellBackend,
    };
    use engram_dashboard_agent::harness_lookup::{
        HarnessHandle, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
        HarnessUnavailable,
    };
    use engram_dashboard_agent::launch::{
        LaunchArtifacts, Notice, Reason, CODEX_SAME_NAME_SKILLS, CODEX_TERMINAL_FOLDER_OMITTED,
        CODEX_TERMINAL_OMITTED,
    };
    use engram_dashboard_agent::profile::{
        fold_harness_id, AgentLaunch, AgentOutputFormat, SpawnMode,
    };
    use engram_dashboard_agent::types::{BackendCaps, CommandSpec, ControlEndpoint};
    use serde_json::Value;
    use std::path::PathBuf;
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

    /// A registry of any views — [`Scripted`] fakes under the built-in ids or under an id that stands for a harness the
    /// registry admits later. A test that reads a fake's records after the run leaks it and passes the `'static`
    /// reference ([`Registry::of`]).
    pub(crate) struct Registry(pub Vec<Arc<dyn SettingsView>>);

    impl Registry {
        /// The built-in ids' stand-ins ([`Scripted::claude_like`], [`Scripted::codex_like`]), in registry order — the
        ///   registry a test runs on when its subject is the library, not a harness's own rules.
        pub(crate) fn builtin_like() -> Self {
            Self::builtin_like_and(Vec::new())
        }

        /// [`Registry::builtin_like`], then `extra` in order.
        pub(crate) fn builtin_like_and(extra: Vec<Scripted>) -> Self {
            let mut views: Vec<Arc<dyn SettingsView>> = vec![
                Arc::new(Scripted::claude_like()),
                Arc::new(Scripted::codex_like()),
            ];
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

    /// The built-in harness ids, in built-in order.
    pub(crate) const BUILTIN_IDS: [&str; 2] = ["claude", "codex"];

    /// The built-in id `id` names, folded and trimmed like every id entry (ADR-0441).
    fn builtin_id(id: &str) -> Option<&'static str> {
        let id = fold_harness_id(id);
        BUILTIN_IDS.into_iter().find(|builtin| *builtin == id)
    }

    /// A harness port that admits the built-in ids ([`BUILTIN_IDS`], folded and trimmed) and lists their rows, each
    ///   handle's harness answering a [`Scripted`] view of its id — the port [`super::AgentBackends`] reads in its tests.
    ///   No other harness call is answered.
    pub(crate) struct ViewPort;

    impl HarnessLookup for ViewPort {
        fn get(&self, id: &str, _: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            builtin_id(id)
                .map(|id| HarnessHandle::new(id, Arc::new(ViewHarness(id))))
                .ok_or(HarnessUnavailable::Unknown)
        }
        fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
            builtin_id(id)
                .map(|_| ())
                .ok_or(HarnessUnavailable::Unknown)
        }
        fn list(&self) -> Vec<HarnessListing> {
            BUILTIN_IDS
                .iter()
                .map(|id| HarnessListing {
                    id: (*id).to_owned(),
                    name: (*id).to_owned(),
                    source: HarnessSource::Builtin,
                    selectable: true,
                    selectable_why: None,
                    modes: vec!["terminal".to_owned(), "chat".to_owned()],
                    plugin: None,
                    folder: None,
                    state: HarnessListState::Ready,
                    icon: None,
                })
                .collect()
        }
    }

    /// The harness of a [`ViewPort`] handle: its settings view is a [`Scripted`] of its id; it launches nothing.
    struct ViewHarness(&'static str);

    impl AgentHarness for ViewHarness {
        fn assigns_session_id(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn can_resume_stored_session(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn supports_control_channel(&self) -> bool {
            false
        }
        fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
            false
        }
        #[allow(clippy::too_many_arguments)]
        fn build_spec(
            &self,
            _: &AgentLaunch,
            _: SpawnMode,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: PathBuf,
            _: Vec<(String, String)>,
            _: Option<ControlEndpoint>,
            _: &LaunchArtifacts,
            _: &CallCtx,
        ) -> Result<CommandSpec, HarnessCallError> {
            Err(HarnessCallError::Refused(
                "a settings-only test harness".into(),
            ))
        }
        fn capabilities(&self, command: &AgentLaunch) -> BackendCaps {
            ShellBackend.capabilities(command)
        }
        fn settings_view(
            &self,
            _: &CallCtx,
        ) -> Result<Option<Arc<dyn SettingsView>>, HarnessCallError> {
            Ok(Some(Arc::new(Scripted::new(self.0))))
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
        ///   failed read of the file it loads as `unsure`.
        pub reads_every_file: bool,
        /// The rules it answers by — [`Shape::Plain`] unless built by [`Scripted::claude_like`] / [`Scripted::codex_like`].
        pub shape: Shape,
    }

    /// The rules a [`Scripted`] answers by. `Plain` = the simple fixed answers above. `ClaudeLike` / `CodexLike` = a
    ///   stand-in shaped like that built-in harness, for tests whose subject is the library: a few of its rules in
    ///   simplified form under its real codes, not its real answers — those are the built-in plugin's (plugin-host
    ///   `tests/builtin.rs`, the guest crate's golden replay of `harness-golden/settings.json`).
    ///
    /// - `ClaudeLike`: loads everything in both modes and names no notice; reads its folder entries itself (no listing at
    ///   launch, nothing carried; a top-level `CLAUDE.md` is the preview's row); a folder path holding `%` or a character cmd
    ///   would act on blocks it;
    ///   no skill check, no command-line refusal; its instructions append.
    /// - `CodexLike`: the terminal mode loads only the built-in priming and the hooks (the omission codes are codex's);
    ///   chat checks skill names (`[a-z0-9-]`, 1–64) and formats (a `---` front matter the caller's parser reads, a
    ///   description that is not blank); a folder entry's chat set is a top-level `AGENTS.md` and the root
    ///   `.agents/skills` with every `SKILL.md` under it; its own skill roots are `<CODEX_HOME>/skills`,
    ///   `<home>/.agents/skills` and `.agents/skills` · `.codex/skills` per folder up to a `.git` root; the terminal
    ///   working folder and priming follow a simplified cmd rule; raw settings are `-c` lines.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Shape {
        Plain,
        ClaudeLike,
        CodexLike,
    }

    impl Scripted {
        /// The stand-in for the built-in `claude` harness ([`Shape::ClaudeLike`]).
        pub(crate) fn claude_like() -> Self {
            Self {
                shape: Shape::ClaudeLike,
                append: true,
                ..Self::new("claude")
            }
        }

        /// The stand-in for the built-in `codex` harness ([`Shape::CodexLike`]).
        pub(crate) fn codex_like() -> Self {
            Self {
                shape: Shape::CodexLike,
                omitted: CODEX_TERMINAL_OMITTED,
                folder_omitted: CODEX_TERMINAL_FOLDER_OMITTED,
                same_name: CODEX_SAME_NAME_SKILLS,
                hooks_omitted: None,
                ..Self::new("codex")
            }
        }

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
                shape: Shape::Plain,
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
            let everything = ModeLoads {
                instructions: InstructionLoad::All,
                skills: true,
                hooks: true,
            };
            match (self.shape, mode) {
                (_, AgentOutputFormat::StreamJson) | (Shape::ClaudeLike, _) => everything,
                (Shape::Plain | Shape::CodexLike, AgentOutputFormat::Terminal) => ModeLoads {
                    instructions: InstructionLoad::BuiltinPrimingOnly,
                    skills: false,
                    hooks: self.shape == Shape::CodexLike,
                },
            }
        }
        fn accepts_skill_name(&self, name: &str, mode: AgentOutputFormat) -> bool {
            match (self.shape, mode) {
                (Shape::Plain, _) => !name.contains("bad"),
                (Shape::CodexLike, AgentOutputFormat::StreamJson) => {
                    (1..=64).contains(&name.len())
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                }
                (Shape::ClaudeLike, _) | (Shape::CodexLike, AgentOutputFormat::Terminal) => true,
            }
        }
        fn folder_entry_blocks(&self, folder: &Path) -> bool {
            let text = folder.to_string_lossy();
            match self.shape {
                Shape::Plain => text.contains("blocked"),
                Shape::ClaudeLike => {
                    text.contains("blocked") || text.contains('%') || !cmd_safe(&text)
                }
                Shape::CodexLike => false,
            }
        }
        fn working_folder_blocks(&self, cwd: &Path, mode: AgentOutputFormat) -> Option<Reason> {
            let text = cwd.to_string_lossy();
            (self.shape == Shape::CodexLike
                && mode == AgentOutputFormat::Terminal
                && !cmd_safe(&text))
            .then(|| {
                coded(
                    "codex-working-folder-unsafe",
                    serde_json::json!({ "cwd": text }),
                    None,
                )
            })
        }
        fn notice_codes(&self, mode: AgentOutputFormat) -> NoticeCodes {
            match (self.shape, mode) {
                (Shape::ClaudeLike, _) => NoticeCodes::default(),
                (_, AgentOutputFormat::Terminal) => NoticeCodes {
                    omitted: Some(self.omitted),
                    folder_omitted: Some(self.folder_omitted),
                    same_name: None,
                    hooks_omitted: self.hooks_omitted,
                },
                (_, AgentOutputFormat::StreamJson) => NoticeCodes {
                    same_name: Some(self.same_name),
                    ..NoticeCodes::default()
                },
            }
        }
        fn folder_listing_at_launch(&self, _: AgentOutputFormat) -> bool {
            self.shape != Shape::ClaudeLike
        }
        fn folder_load_set(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
            parser: &dyn FrontMatterParser,
            mode: AgentOutputFormat,
        ) -> FolderLoadSet {
            match self.shape {
                Shape::Plain => self.plain_folder_load_set(entries, read, mode),
                // claude reads the folder itself: the rows are the preview's, nothing is carried.
                Shape::ClaudeLike => {
                    let mut set = FolderLoadSet::default();
                    for entry in entries {
                        if let FolderEntry::File(path) = entry {
                            if path == Path::new("CLAUDE.md") {
                                instruction_row(&mut set, path, read);
                            }
                        }
                    }
                    set
                }
                Shape::CodexLike => {
                    let json = codex_like_json_set(entries, read, parser);
                    match mode {
                        AgentOutputFormat::StreamJson => {
                            let carried = json
                                .loads
                                .iter()
                                .filter(|row| {
                                    matches!(
                                        row.kind,
                                        FolderLoadKind::Instructions | FolderLoadKind::SkillRoot
                                    )
                                })
                                .cloned()
                                .collect();
                            FolderLoadSet { carried, ..json }
                        }
                        AgentOutputFormat::Terminal => FolderLoadSet {
                            omitted: json.loads,
                            ..FolderLoadSet::default()
                        },
                    }
                }
            }
        }
        fn plain_folder_load_set(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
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
            file_name: &str,
            folder_name: &str,
            text: &str,
            parser: &dyn FrontMatterParser,
            mode: AgentOutputFormat,
        ) -> SkillFormat {
            match (self.shape, mode) {
                (Shape::Plain, _) if text.contains("refuse") => {
                    SkillFormat::Invalid(self.reason("skill-refused", None))
                }
                (Shape::Plain, _) => SkillFormat::Valid {
                    name: folder_name.to_owned(),
                    description: String::new(),
                },
                (Shape::CodexLike, AgentOutputFormat::StreamJson) => {
                    codex_like_skill(file_name, folder_name, text, parser)
                }
                (Shape::ClaudeLike, _) | (Shape::CodexLike, AgentOutputFormat::Terminal) => {
                    SkillFormat::NotChecked
                }
            }
        }
        fn command_line_args(&self, raw: &Value) -> Result<Vec<String>, Reason> {
            match self.shape {
                Shape::Plain => match raw.get("unsafe") {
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
                },
                Shape::ClaudeLike => Ok(Vec::new()),
                Shape::CodexLike => codex_like_config_args(raw),
            }
        }
        fn command_line_fits(&self, line: &CommandLine<'_>) -> Result<Vec<Notice>, Reason> {
            let instructions = line.instructions.map(str::to_owned);
            engram_dashboard_base::sync::lock(&self.lines).push(instructions);
            engram_dashboard_base::sync::lock(&self.config)
                .push((line.config_args.to_vec(), line.config_origins.to_vec()));
            engram_dashboard_base::sync::lock(&self.hook_paths)
                .push(line.hooks.iter().map(|hook| hook.path.clone()).collect());
            if self.shape == Shape::CodexLike && line.mode == AgentOutputFormat::Terminal {
                let bad = line
                    .instructions
                    .and_then(|text| text.chars().find(|c| matches!(c, '\'' | '"' | '%' | '\\')));
                if let Some(bad) = bad {
                    return Err(coded(
                        "codex-priming-unsafe-char",
                        serde_json::json!({ "char": bad.to_string() }),
                        None,
                    ));
                }
            }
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
            places: &NativePlaces<'_>,
            mode: AgentOutputFormat,
        ) -> NativeSkillRoots {
            if self.shape != Shape::CodexLike || mode != AgentOutputFormat::StreamJson {
                return NativeSkillRoots::default();
            }
            let codex_home = (places.env)("CODEX_HOME")
                .filter(|home| !home.is_empty())
                .map_or_else(|| places.home.join(".codex"), PathBuf::from);
            NativeSkillRoots {
                fixed: vec![
                    codex_home.join("skills"),
                    places.home.join(".agents").join("skills"),
                ],
                per_folder: vec![
                    Path::new(".agents").join("skills"),
                    Path::new(".codex").join("skills"),
                ],
                project_markers: vec![".git".to_owned()],
            }
        }
        fn root_skills(
            &self,
            entries: &[FolderEntry],
            read: &dyn Fn(&Path) -> std::io::Result<String>,
            parser: &dyn FrontMatterParser,
        ) -> FolderLoadSet {
            let mut set = FolderLoadSet::default();
            if self.shape == Shape::CodexLike {
                for entry in entries {
                    let (path, is_link) = entry_path(entry);
                    codex_like_walk(
                        &mut set,
                        path,
                        &parts(path),
                        is_link,
                        "skills",
                        read,
                        parser,
                    );
                }
            }
            set
        }
    }

    /// A reason with `code` and `args`.
    fn coded(code: &str, args: Value, line: Option<u32>) -> Reason {
        Reason {
            code: code.to_owned(),
            args,
            line,
        }
    }

    /// Whether a path survives cmd as one argument — fewer than two `%`, no `"` or control character, and none of
    ///   `& ^ | < >` unless it holds a space (then it is quoted). The stand-ins' path rule, in simplified form.
    fn cmd_safe(text: &str) -> bool {
        text.matches('%').count() < 2
            && !text.chars().any(|c| c == '"' || c.is_control())
            && (text.contains(' ') || !text.contains(['&', '^', '|', '<', '>']))
    }

    fn entry_path(entry: &FolderEntry) -> (&Path, bool) {
        match entry {
            FolderEntry::File(path) => (path, false),
            FolderEntry::UnenteredLink(path) => (path, true),
        }
    }

    /// A listed path's components as text.
    fn parts(path: &Path) -> Vec<&str> {
        path.iter().filter_map(|part| part.to_str()).collect()
    }

    /// An instruction file that reads and is not blank is a row; one that does not read is `unsure`.
    fn instruction_row(
        set: &mut FolderLoadSet,
        path: &Path,
        read: &dyn Fn(&Path) -> std::io::Result<String>,
    ) {
        match read(path) {
            Ok(text) if text.trim().is_empty() => {}
            Ok(_) => set.loads.push(FolderLoad {
                path: path.to_owned(),
                kind: FolderLoadKind::Instructions,
            }),
            Err(error) => set.unsure.push(FolderUnsure {
                path: path.to_owned(),
                kind: Some(FolderLoadKind::Instructions),
                why: UnsureWhy::Unreadable(error.to_string()),
            }),
        }
    }

    /// The codex-like chat set of a folder: a top-level `AGENTS.md`, and the root `.agents/skills` with the skills its
    ///   walk finds ([`codex_like_walk`]).
    fn codex_like_json_set(
        entries: &[FolderEntry],
        read: &dyn Fn(&Path) -> std::io::Result<String>,
        parser: &dyn FrontMatterParser,
    ) -> FolderLoadSet {
        let mut set = FolderLoadSet::default();
        let mut root_reported = false;
        for entry in entries {
            let (path, is_link) = entry_path(entry);
            match parts(path).as_slice() {
                ["AGENTS.md"] if is_link => set.unsure.push(FolderUnsure {
                    path: path.to_owned(),
                    kind: Some(FolderLoadKind::Instructions),
                    why: UnsureWhy::Link,
                }),
                ["AGENTS.md"] => instruction_row(&mut set, path, read),
                [".agents", "skills", below @ ..] if !below.is_empty() => {
                    if !root_reported {
                        root_reported = true;
                        set.loads.push(FolderLoad {
                            path: Path::new(".agents").join("skills"),
                            kind: FolderLoadKind::SkillRoot,
                        });
                    }
                    codex_like_walk(&mut set, path, below, is_link, "skills", read, parser);
                }
                _ => {}
            }
        }
        set
    }

    /// One listed entry under a skill root (`below` = its components below the root): a `SKILL.md` at any depth under
    ///   no hidden folder is a skill named by [`codex_like_skill`] (`malformed` when it fails), a link is `unsure`.
    fn codex_like_walk(
        set: &mut FolderLoadSet,
        path: &Path,
        below: &[&str],
        is_link: bool,
        root_name: &str,
        read: &dyn Fn(&Path) -> std::io::Result<String>,
        parser: &dyn FrontMatterParser,
    ) {
        let Some((name, folders)) = below.split_last() else {
            return;
        };
        if folders.iter().any(|folder| folder.starts_with('.')) {
            return;
        }
        if is_link {
            set.unsure.push(FolderUnsure {
                path: path.to_owned(),
                kind: Some(FolderLoadKind::Skill),
                why: UnsureWhy::Link,
            });
            return;
        }
        if *name != "SKILL.md" {
            return;
        }
        let text = match read(path) {
            Ok(text) => text,
            Err(error) => {
                set.unsure.push(FolderUnsure {
                    path: path.to_owned(),
                    kind: Some(FolderLoadKind::Skill),
                    why: UnsureWhy::Unreadable(error.to_string()),
                });
                return;
            }
        };
        let folder = folders.last().copied().unwrap_or(root_name);
        match codex_like_skill("SKILL.md", folder, &text, parser) {
            SkillFormat::Valid { name, .. } => {
                set.loads.push(FolderLoad {
                    path: path.to_owned(),
                    kind: FolderLoadKind::Skill,
                });
                set.skill_names.push(FolderSkillName {
                    path: path.to_owned(),
                    name,
                });
            }
            SkillFormat::Invalid(reason) => set.malformed.push(FolderMalformed {
                path: path.to_owned(),
                reason,
            }),
            SkillFormat::NotChecked => {}
        }
    }

    /// The codex-like skill check: the file is `SKILL.md`; a `---` front matter that `parser` reads; the name (inner
    ///   whitespace folded) or else the folder's; a description that is not blank.
    fn codex_like_skill(
        file_name: &str,
        folder_name: &str,
        text: &str,
        parser: &dyn FrontMatterParser,
    ) -> SkillFormat {
        let invalid = |code: &str, args: Value, line| SkillFormat::Invalid(coded(code, args, line));
        if file_name != "SKILL.md" {
            return invalid("codex-skill-file-name", serde_json::json!({}), None);
        }
        let mut lines = text.lines();
        if lines.next().map(str::trim) != Some("---") {
            return invalid("codex-skill-no-front-matter", serde_json::json!({}), None);
        }
        let body: Vec<&str> = lines.take_while(|line| line.trim() != "---").collect();
        let front = parser.skill(&body.join("\n"));
        let front = match front {
            Ok(front) => front,
            Err(error) => {
                return invalid(
                    "codex-skill-front-matter",
                    serde_json::json!({ "message": error.message }),
                    error.line.map(|line| line + 1),
                )
            }
        };
        let name = front
            .name
            .map(|name| name.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| folder_name.to_owned());
        match front.description.filter(|text| !text.trim().is_empty()) {
            Some(description) => SkillFormat::Valid { name, description },
            None => invalid("codex-skill-description-empty", serde_json::json!({}), None),
        }
    }

    /// The codex-like `-c` lines of one raw value: a list of strings, each `key=value` with a key, no leading `-`, none
    ///   of `& ^ | < > %` and an even number of `"`.
    fn codex_like_config_args(raw: &Value) -> Result<Vec<String>, Reason> {
        let Value::Array(items) = raw else {
            return Err(coded(
                "codex-config-not-a-list",
                serde_json::json!({}),
                None,
            ));
        };
        let mut args = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(line) = item.as_str() else {
                return Err(coded(
                    "codex-config-not-a-list",
                    serde_json::json!({ "index": index }),
                    None,
                ));
            };
            let at = serde_json::json!({ "index": index, "line": line });
            let key_ok = line
                .split_once('=')
                .is_some_and(|(key, _)| !key.trim().is_empty());
            if !key_ok || line.trim_start().starts_with('-') {
                return Err(coded("codex-config-line-invalid", at, None));
            }
            if line.contains(['&', '^', '|', '<', '>', '%']) || line.matches('"').count() % 2 == 1 {
                return Err(coded("codex-config-unsafe-char", at, None));
            }
            args.push("-c".to_owned());
            args.push(line.to_owned());
        }
        Ok(args)
    }

    engram_dashboard_agent::infallible_settings_view!(Scripted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::fake::ViewPort;
    use crate::backends::fake::BUILTIN_IDS;
    use engram_dashboard_agent::harness_lookup::{HarnessHandle, HarnessListing};

    /// The registry over a port admitting the built-in ids.
    fn builtin_port() -> AgentBackends {
        AgentBackends::new(Arc::new(ViewPort))
    }

    #[test]
    fn all_is_the_agent_registry_in_its_order() {
        let ours = builtin_port().all(&CallCtx::capped());
        let ids: Vec<&str> = BUILTIN_IDS.to_vec();
        assert_eq!(
            ours.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
            ids
        );
        for (id, lookup) in ours {
            let view = lookup.ready().unwrap_or_else(|| panic!("{id}: a view"));
            assert_eq!(view.backend(), id, "a view answers its own id");
        }
    }

    /// The settings entry folds case and trims like every id entry (ADR-0441).
    #[test]
    fn for_word_answers_like_the_agent_registry_in_any_case() {
        let backends = builtin_port();
        for id in BUILTIN_IDS {
            for spelled in [
                id.to_owned(),
                id.to_ascii_uppercase(),
                capitalized(id),
                format!(" {id} "),
            ] {
                assert!(backends.knows(&spelled), "{spelled:?}");
                let view = backends
                    .for_word(&spelled, &CallCtx::capped())
                    .ready()
                    .unwrap_or_else(|| panic!("{spelled:?}"));
                assert_eq!(view.backend(), id, "{spelled:?}");
                assert_eq!(known_id(&backends, &spelled).as_deref(), Some(id));
            }
        }
    }

    #[test]
    fn an_unknown_word_has_no_check() {
        let backends = builtin_port();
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
            builtin_port().for_word("codex", &ctx),
            SettingsAnswer::Ready(_)
        ));
    }

    /// A port that records the deadline each lookup was given and answers `Loading`, or [`ViewPort`]'s harness once loaded.
    struct Records(std::sync::Mutex<Vec<std::time::Instant>>, bool);

    impl HarnessLookup for Records {
        fn get(&self, id: &str, ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            self.0.lock().unwrap().push(ctx.deadline());
            match self.1 {
                true => ViewPort.get(id, ctx),
                false => Err(HarnessUnavailable::Loading),
            }
        }
        fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
            ViewPort.known(id)
        }
        fn list(&self) -> Vec<HarnessListing> {
            ViewPort.list()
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
