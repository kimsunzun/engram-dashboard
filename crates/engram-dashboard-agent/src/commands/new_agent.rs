use std::path::PathBuf;

use engram_dashboard_base::path::normalize_spelling;
use engram_dashboard_command::{CommandError, ErrorCode};

use super::args::{reject_blanks, Blank};
use super::harness_choice::{create_mode, door_id, mode_refusal, output_format};
use super::host::{AgentCommandHost, RosterChanged};
use super::store_errors::store_refusal;
use super::{AgentNewArgs, AgentNewOk, AgentNewProgramArgs, AgentNewProgramOk, NewAgentPresetRow};
use crate::harness_lookup::HarnessLookup;
use crate::library_commands::{refusal_error, LibraryCommandHost};
use crate::profile::{AgentLaunch, AgentProfile, NewAgentPreset, DEFAULT_PRESET_PATH};
use crate::types::{PtyError, AGENT_STATE_SLEEPING};

pub(super) fn verb_new(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    library: &dyn LibraryCommandHost,
    harnesses: &dyn HarnessLookup,
    args: AgentNewArgs,
) -> Result<AgentNewOk, CommandError> {
    let (cwd, name) = (args.cwd.as_str(), args.name.as_deref());
    reject_blanks(&[
        ("cwd", Some(cwd), Blank::NeedsValue),
        ("name", name, Blank::OrOmit),
    ])?;
    // ★No default★ — unspecified is rejected by deserialization (`AgentNewArgs::harness` doc). Do not bring back a default: with
    //   two harnesses it silently folds 「did not choose」 into one (already removed from the spawn packet for the same reason).
    // ADR-0441: an id the registry does not accept now keeps the unknown-harness wording, with no wait. Sibling door: the
    //   one creation body [`create_and_start`] (daemon `SpawnByCwd` · bus `agent.spawn --cwd` · ADR-0348). The frontend
    //   `commands/registry.ts` is not a sibling door.
    let id = door_id(harnesses, &args.harness)?;
    let mode = create_mode(harnesses, &id, output_format(args.mode)).map_err(mode_refusal)?;
    // ADR-0490 decision 5: no list = the setting; a list (judged below) = exactly that list.
    let profile = exactly(&new_profile(
        cwd,
        name.map(str::to_string),
        AgentLaunch::harness(&id, mode, vec![]),
    ));
    // ADR-0386: judged before the create under one library read lock, released before `create_agent` takes the
    //   name-allocation gate; the profile is created with the accepted list in one registry write — no profile-edit
    //   port step after it, so no failure can follow the create. Without `presets` nothing is judged and
    //   `root_generation` is not read.
    // ADR-0400 decision 18: the registry insert inserts only while the library's change number is still the one the
    //   judgement was made at; on a change nothing is inserted, every lock is released, and the request — its paths
    //   as given — is judged again. It ends once no library change lands between a judgement and its insert.
    // ADR-0490: without `presets` the insert inserts only while the registry still holds the setting as applied — a
    //   rename, move, relink or delete rewriting it rewrites the roster in the same lock — else it is applied again.
    let (stored, skipped) = loop {
        let Some(presets) = &args.presets else {
            let setting = host.new_agent_preset();
            let mut attached = profile.clone();
            setting.apply_to(&mut attached, host.default_preset_present());
            match register_if(host, attached, &|now| *now == setting)? {
                Some(stored) => break (stored, Vec::new()),
                None => {
                    tracing::debug!("agent.new: the preset attached to new agents changed before the insert; applying it again");
                    continue;
                }
            }
        };
        let judged = library
            .judge_new_presets(&profile, presets, args.root_generation)
            .map_err(|refusal| refusal_error("agent.new", refusal))?;
        let mut judged_profile = profile.clone();
        judged_profile.default_preset = judged.attachments.default_preset;
        judged_profile.presets = judged.attachments.presets;
        let Some(at) = judged.change else {
            break (register(host, judged_profile)?, judged.skipped);
        };
        let still = |_: &NewAgentPreset| library.change_number() == Some(at);
        match register_if(host, judged_profile, &still)? {
            Some(stored) => break (stored, judged.skipped),
            None => tracing::debug!(
                judged_at = at,
                "agent.new: the library changed between the judgement and the insert; judging again"
            ),
        }
    };
    notify.roster_changed();
    Ok(AgentNewOk {
        agent_id: stored.id.to_string(),
        name: stored.canonical_name_when_live(),
        state: AGENT_STATE_SLEEPING.to_string(),
        skipped,
    })
}

/// `agent.newProgram` — a plain program registered asleep (R9). Not a harness: no id check, no presets.
// ADR-0441
pub(super) fn verb_new_program(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    args: AgentNewProgramArgs,
) -> Result<AgentNewProgramOk, CommandError> {
    let (cwd, name, program) = (
        args.cwd.as_str(),
        args.name.as_deref(),
        args.program.as_str(),
    );
    reject_blanks(&[
        ("cwd", Some(cwd), Blank::NeedsValue),
        ("name", name, Blank::OrOmit),
        ("program", Some(program), Blank::NeedsValue),
    ])?;
    let mut profile = new_profile(
        cwd,
        name.map(str::to_string),
        AgentLaunch::program(program, args.args.unwrap_or_default()),
    );
    // As `NewAgentPreset::apply_to` leaves a program: a new profile starts with the Default slot on.
    profile.default_preset = false;
    let stored = register(host, profile)?;
    notify.roster_changed();
    Ok(AgentNewProgramOk {
        agent_id: stored.id.to_string(),
        name: stored.canonical_name_when_live(),
        state: AGENT_STATE_SLEEPING.to_string(),
    })
}

/// The registration of `agent.new` (create without starting).
///
/// ★The settled name can differ from the requested one★: a suffix is attached for global roster uniqueness (ADR-0120/0123), so the response reads the name from **the registered value** — the requested name would diverge from the screen and address.
fn register(
    host: &dyn AgentCommandHost,
    profile: AgentProfile,
) -> Result<AgentProfile, CommandError> {
    let cwd = profile.cwd.to_string_lossy().into_owned();
    host.create_agent(profile)
        .map_err(|e| create_error(e, &cwd))
}

/// [`register`] whose insert inserts only while `still` answers `true` ([`AgentCommandHost::create_agent_if`]);
/// `Ok(None)` = nothing registered.
// ADR-0400 decision 18
fn register_if(
    host: &dyn AgentCommandHost,
    profile: AgentProfile,
    still: &dyn Fn(&NewAgentPreset) -> bool,
) -> Result<Option<AgentProfile>, CommandError> {
    let cwd = profile.cwd.to_string_lossy().into_owned();
    host.create_agent_if(profile, still)
        .map_err(|e| create_error(e, &cwd))
}

/// A new agent's profile for the folder the caller typed — both create doors (`agent.new` · the one creation body)
/// build it here.
// ADR-0348
pub(super) fn new_profile(cwd: &str, name: Option<String>, command: AgentLaunch) -> AgentProfile {
    // ★The typed spelling is settled here★: people and LLMs fill this field, and Windows paths come as
    //   `C:\work\thing`; values from a shell sometimes arrive still wrapped in `"…"` because of spaces. Absorb both
    //   here, or an agent with a garbled folder name sits in the roster with no verb to remove it (ADR-0122).
    //   Only the spelling is chosen here — whether the folder exists is not checked. For a stdio start a missing
    //   folder fails the process spawn (a failure after the add · ADR-0348); a PTY profile (`agent.new` can build
    //   one) has been observed to start with a missing folder — where that process then runs is unverified.
    //   An empty quote pair is not stripped, so `reject_blanks` still holds.
    let cwd = normalize_spelling(cwd);
    let mut profile = AgentProfile::new(cwd.clone(), command, PathBuf::from(&cwd), vec![], false);
    profile.display_name = name;
    profile
}

/// `profile` with nothing attached — the base an explicit creation list is judged over, so the list is exactly what
/// the agent gets.
// ADR-0490 decision 5
pub(super) fn exactly(profile: &AgentProfile) -> AgentProfile {
    let mut bare = profile.clone();
    bare.default_preset = false;
    bare.presets.clear();
    bare
}

/// "Preset attached to new agents" as an answer spells it ([`NewAgentPresetRow`]): the preset new agents get, and
/// whether it is set.
// ADR-0490
pub fn new_agent_preset_row(setting: &NewAgentPreset) -> NewAgentPresetRow {
    NewAgentPresetRow {
        preset: setting.effective().map(str::to_owned),
        set: *setting != NewAgentPreset::Unset,
    }
}

/// The attachments as spelled for an answer — [`DEFAULT_PRESET_PATH`] first when the Default slot is on.
pub(super) fn attached_spellings(profile: &AgentProfile) -> Vec<String> {
    profile
        .default_preset
        .then(|| DEFAULT_PRESET_PATH.to_owned())
        .into_iter()
        .chain(profile.presets.iter().map(|preset| preset.path.clone()))
        .collect()
}

/// A create refused or failed with nothing registered. `cwd` = the normalized folder, for the
/// out-of-workspace text. Shared by `agent.new` and the bus `agent.spawn --cwd` refusal.
// ADR-0348
pub(super) fn create_error(e: PtyError, cwd: &str) -> CommandError {
    // ★The caller has different things to do per failure reason★ — free a slot (CONFLICT) · fix the arguments
    //   (INVALID_ARGUMENT) · retrying is useless (INTERNAL). Mashing them into one code would lose that split.
    match e {
        // ★The text reveals the **nature** of the cap★: without this line, the first reaction of a caller (person · LLM) hitting the cap
        //   would be
        //   "raise the number" — that would be removing by oneself the backstop placed to stop runaway creation loops.
        PtyError::RosterFull { current, limit } => CommandError::of(
            ErrorCode::Conflict,
            format!(
                "the team already has {current} agents, which is the safety ceiling ({limit}) that stops a runaway create loop — it is not a product limit and raising it is not the fix. Remove agents you no longer need, then try again"
            ),
        ),
        PtyError::CwdDenied => CommandError::invalid_argument(format!(
            "cwd is outside the allowed workspace: {cwd}"
        )),
        PtyError::Unsupported(reason) => CommandError::of(
            ErrorCode::Conflict,
            format!("could not register a new agent: {reason}"),
        ),
        PtyError::Store(error) => store_refusal("register", &error, |reason| {
            format!("could not register a new agent: {reason} — nothing was registered")
        }),
        other => CommandError::internal(format!("could not register a new agent: {other}")),
    }
}
