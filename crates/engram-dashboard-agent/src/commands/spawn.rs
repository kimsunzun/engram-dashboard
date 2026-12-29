use std::cell::Cell;

use engram_dashboard_base::path::normalize_spelling;
use engram_dashboard_command::{CommandError, ErrorCode, RetryMode};

use super::args::{blank_fields, reject_blanks, Blank};
use super::harness_choice::{create_mode, mode_refusal, output_format};
use super::host::{AgentCommandHost, RosterChanged};
use super::launch_reply::{
    launch_blocked_reason, started_payload, LAUNCH_RACED_CAUSE, LAUNCH_REFUSAL,
    WORKING_FOLDER_CHANGING_CAUSE,
};
use super::new_agent::{attached_spellings, create_error, exactly, new_profile};
use super::resolve::{not_found, resolve};
use super::runtime_status::RuntimeStatusHost;
use super::store_errors::{store_error, store_error_cause, store_refusal};
use super::{AgentSpawnArgs, AgentSpawnOk, SkippedRow};
use crate::harness_lookup::{door_ids, unknown_id_text, HarnessLookup};
use crate::library_commands::{refusal_error, LibraryCommandHost, PortRefusal};
use crate::manager::{Activated, LaunchOrigin, NotStarted, NoticeDelivery};
use crate::persistence::PROFILES_FILE;
use crate::profile::{
    fold_harness_id, AgentLaunch, AgentOutputFormat as CoreAgentOutputFormat, NewAgentPreset,
};
use crate::types::{AgentId, PtyError};

pub(super) fn verb_spawn(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    harnesses: &dyn HarnessLookup,
    runtime: &dyn RuntimeStatusHost,
    library: &dyn LibraryCommandHost,
    args: AgentSpawnArgs,
) -> Result<AgentSpawnOk, CommandError> {
    let (target, cwd, name) = (
        args.target.as_deref(),
        args.cwd.as_deref(),
        args.name.as_deref(),
    );
    // ADR-0441: `harness` · `mode` pick what `cwd` creates — waking keeps the agent's own.
    if target.is_some() && (args.harness.is_some() || args.mode.is_some()) {
        return Err(CommandError::invalid_argument(
            "harness and mode apply only when creating with cwd — waking an existing agent keeps its own, so drop them",
        ));
    }
    // ★The constraint of this verb is **a combination**, not one field★: all three are `Option` by declaration but a call needs `target`
    //   or `cwd`. 「May be omitted」 guidance would get the omitting retry **rejected again** with 「one of the two must be given」; a text
    //   looking at one field cannot state this, so it is written here.
    let blanks = blank_fields(&[("target", target), ("cwd", cwd), ("name", name)]);
    if !blanks.is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "blank value(s) for: {} — an empty argument is usually an unset shell variable. spawn needs exactly one of target (an existing agent to wake) or cwd (a folder to create one in); name only applies when creating",
            blanks.join(", ")
        )));
    }

    // ★Two verbs use one name (wake / create and launch)★: which one is decided by the arguments. If both are given
    //   there is no ground to choose, and silently choosing one would wake someone else instead of the agent meant to be created.
    match (target, cwd) {
        (Some(_), Some(_)) => Err(CommandError::invalid_argument(
            "spawn takes either an existing agent (target) or cwd for a new one, not both",
        )),
        (None, None) => Err(CommandError::invalid_argument(
            "spawn needs either an existing agent to wake (target) or cwd to create a new one",
        )),
        // Waking does not change the name, so a name does nothing — silently ignoring it would make the caller think the name changed.
        // ★No command identifier in the text★: `agent.rename` is a catalog name, not a typeable command, and writing it would make the LLM
        //   type it into the shell; the adapter attaches per-surface notation.
        (Some(token), None) if name.is_some() => Err(CommandError::invalid_argument(format!(
            "name does not apply when waking an existing agent ({token}) — changing a name is a separate verb, so drop this field"
        ))),
        // ADR-0490 decision 5: a wake attaches nothing, so presets would silently do nothing.
        (Some(token), None) if args.presets.is_some() => Err(CommandError::invalid_argument(format!(
            "presets do not apply when waking an existing agent ({token}) — they are attached only when creating one with cwd, so drop this field"
        ))),
        (Some(token), None) => wake_existing(host, notify, runtime, token),
        // ADR-0448: no creation door picks the harness for the caller — without `harness` nothing is created.
        (None, Some(cwd)) => {
            // A blank `harness` is no choice either — the same answer as the shell's `agent.spawnInto` gives it.
            let Some(word) = args.harness.as_deref().filter(|word| !word.trim().is_empty()) else {
                return Err(CommandError::invalid_argument(MISSING_HARNESS));
            };
            create_and_start(
                host,
                notify,
                NewAgent {
                    cwd: cwd.to_string(),
                    name: name.map(str::to_string),
                    launch: NewLaunch::Harness {
                        harness: word.to_string(),
                        mode: output_format(args.mode),
                        extra_args: Vec::new(),
                    },
                    harnesses,
                    delivery: NoticeDelivery::Delivered,
                    origin: LaunchOrigin::Other,
                    attach: match args.presets {
                        Some(presets) => NewAgentAttach::Listed { presets, library },
                        None => NewAgentAttach::Setting,
                    },
                },
            )
            .map(|created| {
                let mut ok = started_payload(created.activated.into(), true, runtime);
                if let Some(judged) = created.presets {
                    ok.attached = Some(judged.attached);
                    ok.skipped = judged.skipped;
                }
                ok
            })
            .map_err(|refused| spawn_create_refusal(refused, &normalize_spelling(cwd)))
        }
    }
}

/// ★Waking also emits a roster notification — even with entry count, names and hierarchy unchanged★: the activation outcome changes that entry's 「last failure」 (success = clear / failure = record, ADR-0172), an axis that flows **only through the profile list**.
/// It is also what makes every page read `agent.rosterSummary` again, the one source of the mark of a block that is not recorded (ADR-0582).
/// The manager's liveness transitions (`agent_list_updated`) are the live session list and do not carry it — unannounced, an LLM wake-up result would never appear on screen (the human click path does; CLAUDE.md 「LLM-first control」).
// ADR-0172
fn wake_existing(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    runtime: &dyn RuntimeStatusHost,
    token: &str,
) -> Result<AgentSpawnOk, CommandError> {
    let id = resolve(host, token)?.id;
    let Some(profile) = host.agent_snapshot(id) else {
        return Err(not_found(token));
    };
    // ★The mode derivation rule is the same as the WS path (ADR-0076)★: resume if there is a stored session, otherwise new — a different
    //   rule would make one agent lose its history depending on which entry wakes it.
    //   ★Not split by sid presence alone (ADR-0185)★: first ask the backend whether the stored sid is **resumable with that command** —
    //   owned by the same dispatch as boot restore and the WS entry; otherwise a non-resumable shape would launch as Resume,
    //     opening a new conversation reported as 「resumed」.
    //   The harness answers through the injected port; an unavailable harness fails the wake with its reason, recorded like
    //   any activation failure (ADR-0441 · ADR-0082).
    // ADR-0441: one launch budget for this wake — the mode decision and the activation answer within the same deadline.
    let call = crate::manager::launch_budget();
    let started = host
        .activation_mode(&profile, &call)
        .and_then(|mode| host.activate_profile(&profile, mode, &call));
    // ★It announces on failure too — even on a save refusal★: an activation failure writes that entry's 「last failure」 (ADR-0172 ·
    //   ADR-0291 E2 — this notification was excluded from 「side effects after a change only on `Ok`」). After a block that writes
    //   none, the pages read the roster summary again on it.
    // ADR-0582
    notify.roster_changed();
    let started = started.map_err(|e| match e {
        PtyError::Store(error) => store_refusal("start", &error, |reason| {
            format!("could not start agent '{token}': {reason}")
        }),
        // A launch refused before any process is a `CONFLICT` so the daemon releases the request id
        //   (`command_delivery::retains_the_id`) — `INTERNAL` would hold it and swallow the fixed retry as
        //   `ALREADY_APPLIED` (TRD S25 §1-5 (ga) 1 ①).
        PtyError::LaunchBlocked(blocked) => CommandError::of(
            ErrorCode::Conflict,
            format!(
                "{LAUNCH_REFUSAL} for agent '{token}': {}; nothing was started — fix the listed items, then start it again",
                launch_blocked_reason(&blocked)
            ),
        )
        .with_args(blocked.to_args()),
        PtyError::LaunchRaced => CommandError::with_retry(
            ErrorCode::Conflict,
            format!(
                "{LAUNCH_REFUSAL} for agent '{token}': {LAUNCH_RACED_CAUSE}; nothing was started — try again"
            ),
            RetryMode::AfterCondition,
        ),
        // ADR-0386: lost the reservation to `agent.setWorkspace` — retryable, so not `INTERNAL` (which keeps the id).
        PtyError::WorkingFolderChanging => CommandError::with_retry(
            ErrorCode::Conflict,
            format!(
                "{LAUNCH_REFUSAL} for agent '{token}': {WORKING_FOLDER_CHANGING_CAUSE}; nothing was started — start it again once that change is done"
            ),
            RetryMode::AfterCondition,
        ),
        other => CommandError::internal(format!("could not start agent '{token}': {other}")),
    })?;
    Ok(started_payload(started, false, runtime))
}

/// The refusal of a create that names no harness — every door that creates a harness agent answers it (bus
/// `agent.spawn --cwd`, the daemon's `SpawnByCwd` · `CreateProfile`, the shell's `agent.spawnInto` through them), so it is
/// one plain sentence that holds at each of them: the id is required and where the ids are listed.
// ADR-0448
pub const MISSING_HARNESS: &str = "the agent harness is required — name it by its id from harness.list; there is no default, so nothing was created.";

/// Which presets a new agent of [`create_and_start`] is created with.
// ADR-0490 decision 5
pub enum NewAgentAttach<'a> {
    /// "Preset attached to new agents", as the roster holds it at the create.
    Setting,
    /// Exactly `presets`, judged by `library` as `agent.new {presets}` judges them (partial application) before
    /// anything is registered.
    Listed {
        presets: Vec<String>,
        library: &'a dyn LibraryCommandHost,
    },
}

/// A new agent to create in a folder and start — the input of [`create_and_start`].
// ADR-0348
pub struct NewAgent<'a> {
    /// As the caller typed it — the body normalizes the spelling.
    pub cwd: String,
    /// The requested name; the registered one may differ (roster uniqueness suffix).
    pub name: Option<String>,
    /// What it launches.
    pub launch: NewLaunch,
    /// The registry the body checks a harness id and reads its modes through (a program never asks it).
    pub harnesses: &'a dyn HarnessLookup,
    /// Whether the caller shows the success reply's notices to a reader.
    pub delivery: NoticeDelivery,
    /// Who asked — a screen create keeps the launch-only rows of a block after the add.
    pub origin: LaunchOrigin,
    pub attach: NewAgentAttach<'a>,
}

/// A started new agent — [`create_and_start`]'s answer.
#[derive(Debug)]
pub struct Created {
    pub activated: Activated,
    /// The judgement of a [`NewAgentAttach::Listed`] create; `None` for the setting.
    pub presets: Option<JudgedPresets>,
}

/// What a listed create attached and left out.
#[derive(Debug)]
pub struct JudgedPresets {
    /// In order — [`DEFAULT_PRESET_PATH`](crate::profile::DEFAULT_PRESET_PATH) first when the Default slot is on.
    pub attached: Vec<String>,
    pub skipped: Vec<SkippedRow>,
}

/// What a [`NewAgent`] launches — the creation packets carry both shapes (ADR-0441).
// ADR-0441
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewLaunch {
    /// A harness by its id as the caller typed it (the body folds it); `mode` `None` = the harness's default; `extra_args`
    /// are carried into the stored launch as given.
    Harness {
        harness: String,
        mode: Option<CoreAgentOutputFormat>,
        extra_args: Vec<String>,
    },
    /// A plain program — resolved by its kind: no id check, no registry lookup.
    Program { program: String, args: Vec<String> },
}

/// The refusal of a blank program — the same words `agent.newProgram` answers a blank `program` with; `None` = not blank.
/// Every door that creates a program agent asks it.
pub fn blank_program_refusal(program: &str) -> Option<String> {
    reject_blanks(&[("program", Some(program), Blank::NeedsValue)])
        .err()
        .map(|refusal| refusal.message().to_owned())
}

/// Why [`create_and_start`] did not answer with a started agent.
// ADR-0348
#[derive(Debug)]
pub enum CreateRefused {
    /// The registry does not accept the id now — the unknown-harness wording (`text`, [`unknown_id_text`]); nothing
    /// registered, no last failure, the host was not called.
    // ADR-0441
    UnknownHarness { word: String, text: String },
    /// A program launch whose program is blank — [`blank_program_refusal`]'s text; nothing registered.
    BlankProgram { text: String },
    /// The harness does not launch in the requested mode now — [`create_mode`]'s reason; nothing registered.
    // ADR-0441
    Mode { reason: String },
    /// The library refused to judge a [`NewAgentAttach::Listed`] list — nothing registered, the host was not called.
    // ADR-0490
    Presets(PortRefusal),
    /// Refused or failed with nothing registered now. In practice: a store refusal or write failure, the roster
    /// ceiling, name space, or a launch block before the add (the pre-create check returns only `LaunchBlocked`); also
    /// a failure after the add whose row a concurrent delete removed before the `created` probe (TRD §5).
    NotCreated(PtyError),
    /// The agent was registered and is asleep under `id` / `name`; `error` is why it did not start.
    CreatedAsleep {
        id: AgentId,
        name: String,
        error: PtyError,
    },
}

/// ★The one creation body★ — every entrance that creates a new agent for a folder and starts it calls this; do not
/// add a second body. The id check, spelling, the default launch command, the presets it is created with
/// ([`NewAgentAttach`]), the roster notify and the created/not-created split live here; the pre-create launch check,
/// link verdict, last-failure record and notice delivery come from
/// the host's Fresh activation path ([`AgentCommandHost::create_and_activate`]).
///
/// Notifies the roster once, after the activation, exactly when the agent was registered (success or
/// [`CreateRefused::CreatedAsleep`]) — never for a refusal that left the roster as it was.
/// Blocking — call it off async workers.
// ADR-0348
pub fn create_and_start(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    req: NewAgent<'_>,
) -> Result<Created, CreateRefused> {
    let command = match req.launch {
        // ADR-0441 · ADR-0448: the id first (no wait), then the mode — both before anything is registered.
        NewLaunch::Harness {
            harness,
            mode,
            extra_args,
        } => {
            let id = fold_harness_id(&harness);
            if req.harnesses.known(&id).is_err() {
                let word = harness.trim().to_owned();
                let text = unknown_id_text(&word, &door_ids(req.harnesses));
                return Err(CreateRefused::UnknownHarness { word, text });
            }
            let mode = create_mode(req.harnesses, &id, mode)
                .map_err(|reason| CreateRefused::Mode { reason })?;
            AgentLaunch::harness(&id, mode, extra_args)
        }
        // ADR-0441: a program is resolved by its kind — the registry is not asked.
        NewLaunch::Program { program, args } => {
            if let Some(text) = blank_program_refusal(&program) {
                return Err(CreateRefused::BlankProgram { text });
            }
            AgentLaunch::program(program, args)
        }
    };
    let bare = exactly(&new_profile(&req.cwd, req.name, command));
    let id = bare.id;
    // ADR-0490: judged before the add, so a refusal registers nothing.
    // ADR-0400 decision 18: the add inserts only while what the presets were taken from still holds — the setting as
    //   applied, or the library's change number of the judgement — asked inside the registry's insert. Else nothing is
    //   registered and the create is built again: the setting read again, or the list (its paths as given) judged again.
    let (activated, presets) = loop {
        let mut profile = bare.clone();
        let (presets, guard): (
            Option<JudgedPresets>,
            Box<dyn Fn(&NewAgentPreset) -> bool + '_>,
        ) = match &req.attach {
            NewAgentAttach::Setting => {
                let setting = host.new_agent_preset();
                setting.apply_to(&mut profile, host.default_preset_present());
                (None, Box::new(move |now| *now == setting))
            }
            NewAgentAttach::Listed { presets, library } => {
                let judged = library
                    .judge_new_presets(&profile, presets, None)
                    .map_err(CreateRefused::Presets)?;
                profile.default_preset = judged.attachments.default_preset;
                profile.presets = judged.attachments.presets;
                let judged_presets = JudgedPresets {
                    attached: attached_spellings(&profile),
                    skipped: judged.skipped,
                };
                let library = *library;
                let guard: Box<dyn Fn(&NewAgentPreset) -> bool + '_> = match judged.change {
                    Some(at) => Box::new(move |_| library.change_number() == Some(at)),
                    None => Box::new(|_| true),
                };
                (Some(judged_presets), guard)
            }
        };
        let stale = Cell::new(false);
        let still = |now: &NewAgentPreset| {
            let holds = guard(now);
            stale.set(!holds);
            holds
        };
        match host.create_and_activate(&profile, req.delivery, req.origin, &still) {
            Ok(activated) => break (activated, presets),
            Err(NotStarted { created: false, .. }) if stale.get() => tracing::debug!(
                "create_and_start: the presets changed between their read and the insert; building the create again"
            ),
            Err(NotStarted {
                error,
                created: false,
            }) => return Err(CreateRefused::NotCreated(error)),
        // Announced even though it failed: the asleep row, and its last failure when it has one, reach the screen only through
        //   the roster frames (ADR-0172); a block may have none, and its mark is read again on them (ADR-0582).
            Err(NotStarted {
                error,
                created: true,
            }) => {
                notify.roster_changed();
                let name = host
                    .agent_snapshot(id)
                    .map_or_else(|| id.to_string(), |p| p.canonical_name_when_live());
                return Err(CreateRefused::CreatedAsleep { id, name, error });
            }
        }
    };
    notify.roster_changed();
    Ok(Created { activated, presets })
}

/// The text of a create that registered the agent but did not start it:
/// `agent '<name>' (<id>) was created but did not start: <cause> — it is registered and asleep, so <next> instead of
/// creating another`. `<cause>` carries no "try again" (it reads as "create again"; a start past its time limit says "start
/// it again", the act `<next>` names); `<next>`
/// says to start that agent by name — after fixing the listed items for a block, which does not clear by waiting.
// ADR-0348
pub fn created_but_not_started(name: &str, id: AgentId, error: &PtyError) -> String {
    const AGAIN: &str = "start it again by that name (in a moment)";
    let (cause, next) = match error {
        PtyError::Store(store) => (store_error_cause(PROFILES_FILE, store), AGAIN),
        PtyError::LaunchBlocked(blocked) => (
            launch_blocked_reason(blocked),
            "fix the listed items first, then start it by that name",
        ),
        // The cause only — `PtyError::LaunchRaced`'s text ends in "try again".
        PtyError::LaunchRaced => (LAUNCH_RACED_CAUSE.to_string(), AGAIN),
        other => (other.to_string(), AGAIN),
    };
    format!(
        "agent '{name}' ({id}) was created but did not start: {cause} — it is registered and asleep, so {next} instead of creating another"
    )
}

/// The bus answer of a [`create_and_start`] refusal. `cwd` names the folder in a block's text.
// Every failure after the add answers INTERNAL with `args.agent_id`: the agent stays registered, and a CONFLICT would
//   release the request id so a same-id retry creates an undeletable duplicate. A refusal before the add is a
//   CONFLICT so the fixed retry is not swallowed (`command_delivery::retains_the_id`).
// ADR-0122
// ADR-0348
pub(super) fn spawn_create_refusal(refused: CreateRefused, cwd: &str) -> CommandError {
    match refused {
        CreateRefused::UnknownHarness { text, .. } | CreateRefused::BlankProgram { text } => {
            CommandError::invalid_argument(text)
        }
        CreateRefused::Mode { reason } => mode_refusal(reason),
        CreateRefused::Presets(refusal) => refusal_error("agent.spawn", refusal),
        CreateRefused::NotCreated(PtyError::LaunchBlocked(blocked)) => CommandError::of(
            ErrorCode::Conflict,
            format!(
                "{LAUNCH_REFUSAL} for a new agent in '{cwd}': {}; nothing was created — fix the listed items, then try again",
                launch_blocked_reason(&blocked)
            ),
        )
        .with_args(blocked.to_args()),
        // The pre-create check never races (it returns only a block); this arm is reached only when a concurrent
        //   delete removed a row that raced after the add — "nothing was created" is then true of the end state.
        CreateRefused::NotCreated(PtyError::LaunchRaced) => CommandError::with_retry(
            ErrorCode::Conflict,
            format!(
                "{LAUNCH_REFUSAL} for a new agent in '{cwd}': {LAUNCH_RACED_CAUSE}; nothing was created — try again"
            ),
            RetryMode::AfterCondition,
        ),
        CreateRefused::NotCreated(other) => create_error(other, cwd),
        CreateRefused::CreatedAsleep { id, name, error } => {
            let text = created_but_not_started(&name, id, &error);
            let (failure, mut args) = match error {
                // ADR-0291 R17
                PtyError::Store(store) => (
                    store_error("start", &store, CommandError::internal(text)),
                    serde_json::Map::new(),
                ),
                PtyError::LaunchBlocked(blocked) => {
                    (CommandError::internal(text), blocked.to_args())
                }
                _ => (CommandError::internal(text), serde_json::Map::new()),
            };
            args.insert("agent_id".into(), id.to_string().into());
            failure.with_args(args)
        }
    }
}
