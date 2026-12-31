use engram_dashboard_command::CommandError;

use crate::harness_lookup::{
    door_ids, unknown_id_text, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
};
// An alias telling the core enum apart from the declaration vocabulary of the same name.
use super::{
    AgentModeWord, AgentOutputFormat, HarnessListArgs, HarnessListOk, HarnessRow,
    HarnessSourceWord, HarnessStateWord,
};
use crate::profile::fold_harness_id;
use crate::profile::AgentOutputFormat as CoreAgentOutputFormat;

/// The backend output format of a newly created agent.
///
/// ★Why StreamJson★: the LLM is the caller and the frontend creation command the LLM calls (`agentlist.createAgent`) already defaults to StreamJson (ADR-0078); different defaults per entry would give "created it, but the screen is different".
/// ★The home of the value is here alone★ — new create-verb entries reference this instead of their own constant.
/// ★**Only one place pins the value itself**★ — `tests::the_new_agent_default_output_format_is_pinned_to_a_literal`; all other assertions compare relatively and would stay green if the value flipped.
pub const NEW_AGENT_OUTPUT_FORMAT: CoreAgentOutputFormat = CoreAgentOutputFormat::StreamJson;

// ── The creation doors and their harness check (ADR-0441 · ADR-0448) ───────────────────────────────────────────────
//
// ★No LLM creation policy★ — no door asks whether this surface creates a known harness: that check never refused anything
//   and was removed (ADR-0448 decision 3). A creation limit, if one is ever needed, is a caller-side design in a new ADR,
//   not a per-harness flag.
// ★Every door refuses an id the registry does not accept now★ — unknown, or an untrusted third-party plugin harness —
//   with the unknown-harness wording ([`crate::harness_lookup::unknown_id_text`]), before anything is registered and
//   with no wait (ADR-0441 decision 3 · ADR-0448 decision 4). The doors:
//   ① `agent.new` (`verb_new` in `new_agent.rs`).
//   ② the daemon `SpawnByCwd` arm (`engram-dashboard-daemon` `connection_core/activation.rs`) — checks, then hands its registry to
//      body ③. The shell `agent.spawnInto` and the front `slot.createAgentHere` · `agent.spawn` all send that packet.
//   ③ the one creation body [`create_and_start`] (`spawn.rs`; bus `agent.spawn --cwd`).
//   ④ `agent.duplicate` (`verb_duplicate` in `roster_edits.rs`) — with the original's harness id; a `Program` original is refused by its kind.
//   ⑤ the daemon `CreateProfile` arm (the front's reserved-node create doors) — it only stores.
// ★A known id that is loading, broken or switched off is not a door refusal★ — the profile is stored and the start (or a
//   later wake) fails with that reason (ADR-0441's activation path).
// ★No door creates an agent of a plain program★ (ADR-0603): a shell is opened as a terminal.

/// The id check every creation door runs first: folded like every entry, `Ok(id)` when the registry accepts it now, else
/// `INVALID_ARGUMENT` with the unknown-harness wording (an untrusted third-party plugin harness is refused the same way).
// ADR-0441
pub(super) fn door_id(harnesses: &dyn HarnessLookup, raw: &str) -> Result<String, CommandError> {
    let id = fold_harness_id(raw);
    match harnesses.known(&id) {
        Ok(()) => Ok(id),
        Err(_) => Err(CommandError::invalid_argument(unknown_id_text(
            raw.trim(),
            &door_ids(harnesses),
        ))),
    }
}

/// The mode a create runs `id` in — `given` when the harness launches in it now; unspecified = the harness's default (chat when
/// it has it — the built-ins' default, [`NEW_AGENT_OUTPUT_FORMAT`] — else its one mode). `Err` = why not, checked before
/// anything is stored: one clause naming the modes in the words the caller sends (`Terminal` · `StreamJson`), with no end
/// — each door adds what it did not do.
// ADR-0441
pub fn create_mode(
    harnesses: &dyn HarnessLookup,
    id: &str,
    given: Option<CoreAgentOutputFormat>,
) -> Result<CoreAgentOutputFormat, String> {
    let modes = harnesses
        .list()
        .into_iter()
        .find(|row| row.id == id)
        .map(|row| row.modes)
        .unwrap_or_default();
    let word = |mode: CoreAgentOutputFormat| match mode {
        CoreAgentOutputFormat::Terminal => "terminal",
        CoreAgentOutputFormat::StreamJson => "chat",
    };
    let launches = |mode| modes.iter().any(|m| m == word(mode));
    match given {
        Some(mode) if launches(mode) => Ok(mode),
        Some(mode) => {
            let available: Vec<String> = [
                CoreAgentOutputFormat::Terminal,
                CoreAgentOutputFormat::StreamJson,
            ]
            .into_iter()
            .filter(|m| launches(*m))
            .map(|m| format!("{m:?}"))
            .collect();
            Err(format!(
                "agent harness '{id}' does not launch in {mode:?} mode now (it launches in: {})",
                if available.is_empty() {
                    "none".to_owned()
                } else {
                    available.join(", ")
                }
            ))
        }
        None if launches(NEW_AGENT_OUTPUT_FORMAT) => Ok(NEW_AGENT_OUTPUT_FORMAT),
        None => modes
            .iter()
            .find_map(|m| match m.as_str() {
                "terminal" => Some(CoreAgentOutputFormat::Terminal),
                _ => None,
            })
            .ok_or_else(|| format!("agent harness '{id}' launches in no mode now")),
    }
}

/// `harness.list`'s word for the chat mode is another word for `StreamJson`, whose name stays in answers and on disk.
// ADR-0194
impl From<AgentModeWord> for AgentOutputFormat {
    fn from(word: AgentModeWord) -> Self {
        match word {
            AgentModeWord::Terminal => Self::Terminal,
            AgentModeWord::StreamJson | AgentModeWord::Chat => Self::StreamJson,
        }
    }
}

/// Declaration vocabulary → core vocabulary; unspecified stays unspecified (the harness's default is [`create_mode`]'s). Values outside
/// the vocabulary are rejected by deserialization as `INVALID_ARGUMENT` before reaching here (no silent fallback — the same discipline
/// as the frontend's `coerceOutputFormat`).
pub(super) fn output_format(given: Option<AgentModeWord>) -> Option<CoreAgentOutputFormat> {
    given.map(|given| match given.into() {
        AgentOutputFormat::Terminal => CoreAgentOutputFormat::Terminal,
        AgentOutputFormat::StreamJson => CoreAgentOutputFormat::StreamJson,
    })
}

pub(super) fn verb_harness_list(
    harnesses: &dyn HarnessLookup,
    args: HarnessListArgs,
) -> HarnessListOk {
    let icons = args.icons.unwrap_or(false);
    let rows = harnesses
        .list()
        .into_iter()
        .map(|listing| {
            let HarnessListing {
                id,
                name,
                source,
                selectable,
                selectable_why,
                modes,
                plugin,
                folder,
                state,
                icon,
            } = listing;
            let (state, error) = match state {
                HarnessListState::Loading => (HarnessStateWord::Loading, None),
                HarnessListState::Ready => (HarnessStateWord::Ready, None),
                HarnessListState::Error(why) => (HarnessStateWord::Error, Some(why)),
                HarnessListState::Disabled(why) => (HarnessStateWord::Disabled, Some(why)),
            };
            HarnessRow {
                id,
                name,
                source: match source {
                    HarnessSource::Builtin => HarnessSourceWord::Builtin,
                    HarnessSource::Plugin => HarnessSourceWord::Plugin,
                },
                selectable,
                selectable_why,
                modes,
                plugin,
                folder,
                state,
                error,
                icon: icon.filter(|_| icons).map(|icon| icon.to_string()),
            }
        })
        .collect();
    HarnessListOk { harnesses: rows }
}

/// The bus answer of a [`create_mode`] refusal — nothing was created.
pub(super) fn mode_refusal(reason: String) -> CommandError {
    CommandError::invalid_argument(format!("{reason} — nothing was created."))
}
