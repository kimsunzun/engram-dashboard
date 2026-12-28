use std::sync::Arc;

use engram_dashboard_base::path::normalize_spelling;
use engram_dashboard_command::{CommandError, CommandFuture, CommandHandler, ErrorCode};

use super::args::{
    optional_text, optional_window_label, spatial_token, text, uuid_arg_from, LAYOUT_IDS,
};
use super::handlers::without_nulls;
use super::layout_rows::layout_of;
use super::pick::Choice;
use super::refusals::{locate_error, not_applied};
use super::{
    AgentSpawnIntoArgs, AgentSpawnIntoOk, LaunchNoticeRow, LayoutPorts, SpawnIntoRuntimeRow,
    SpawnOutputFormat,
};
use crate::layout::apply::{self, SpawnAtError, SpawnRefusal, TargetError};
use crate::layout::{LayoutState, MAIN_WINDOW_LABEL};

/// The handler of `agent.spawnInto` — ★async, so [`blocking_handler`] cannot be used★. `layout` is JSON without `null` fields ([`without_nulls`] — the id fields of the layout rows).
/// ★Only `layout` is stripped★ — the `notices` rows keep the bus `agent.spawn` row shape (`"line": null` when a
/// notice names no line, and `args` as sent), so the two answers carry the same row.
///
/// The body must run inside the future, not inside `call` (the deadline stands on that form, as in `blocking_handler`). ★Unlike [`targeted_handler`] the apply is not moved to the blocking pool★: it is async and waits for the daemon spawn midway. (TRD S28 §5-2 · §8)
pub(super) struct SpawnInto {
    pub(super) ports: Arc<LayoutPorts>,
}

impl CommandHandler for SpawnInto {
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        Box::pin(async move {
            let args: AgentSpawnIntoArgs = serde_json::from_value(args)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let ok = verb_spawn_into(&ports, args).await?;
            let mut answer =
                serde_json::to_value(ok).map_err(|e| CommandError::internal(e.to_string()))?;
            // ADR-0348
            if let Some(layout) = answer.get_mut("layout") {
                *layout = without_nulls(layout.take());
            }
            Ok(answer)
        })
    }
}

async fn verb_spawn_into(
    ports: &LayoutPorts,
    args: AgentSpawnIntoArgs,
) -> Result<AgentSpawnIntoOk, CommandError> {
    // If omitted, the word version uses main and the id version uses view_id's window (the apply service picks before spawning).
    let window = optional_window_label(ports, "window", args.window.as_deref())?;
    // ★The same spelling rule as `agent.new` · `agent.spawn --cwd`★ — the daemon's creation body settles it again
    //   (WS `SpawnByCwd` → `commands::create_and_start` → `new_profile` → `normalize_spelling`). That pass is the one
    //   the roster depends on; this one is idempotent and kept so the folder the shell sends is already
    //   in the settled spelling, whichever entrance a person or an LLM typed it into.
    let cwd = normalize_spelling(text("cwd", &args.cwd)?);
    let tab = args
        .view_id
        .as_deref()
        .map(|raw| uuid_arg_from("view_id", raw, LAYOUT_IDS))
        .transpose()?;
    let slot = args
        .slot_id
        .as_deref()
        .map(|raw| uuid_arg_from("slot_id", raw, LAYOUT_IDS))
        .transpose()?;
    let at = optional_text("at", args.at.as_deref())?
        .map(|word| Ok::<_, CommandError>((spatial_token("at", word)?, word)))
        .transpose()?;
    // ★harness is passed on as given★: the apply service folds a blank one into "none chosen" ([`apply::SpawnChoice::of`]) and the daemon is the only place that refuses an id — a missing one with the missing-harness text, an unknown one with the unknown wording (ADR-0441 · ADR-0448).
    let placed = match at {
        // The word picks an area, so accepting it together with tab · area ids would leave it unknown which one wins.
        Some(_) if tab.is_some() || slot.is_some() => {
            return Err(CommandError::invalid_argument(
                "at picks a slot in window's shown tab — give it without view_id and slot_id",
            ))
        }
        Some((token, word)) => apply::spawn_into_at(
            &ports.state,
            ports.subs.as_ref(),
            ports.events.as_ref(),
            ports.spawner.as_ref(),
            window.as_deref().unwrap_or(MAIN_WINDOW_LABEL),
            token,
            args.harness,
            spawn_mode(args.mode),
            cwd,
        )
        .await
        .map_err(|error| {
            spawn_at_error(
                &ports.state,
                error,
                &Choice::spatial("at", "slot_id", None, word, token),
            )
        })?,
        None => apply::spawn_into_placed(
            &ports.state,
            ports.subs.as_ref(),
            ports.events.as_ref(),
            ports.spawner.as_ref(),
            window.as_deref(),
            tab,
            slot,
            args.harness,
            spawn_mode(args.mode),
            cwd,
        )
        .await
        .map_err(spawn_not_applied)?,
    };
    Ok(AgentSpawnIntoOk {
        agent_id: placed.out.id,
        layout: layout_of(placed.rows),
        notices: notice_rows(placed.out.notices),
        runtime: placed.out.runtime.map(|runtime| SpawnIntoRuntimeRow {
            plugin: runtime.plugin,
            adapter: runtime.adapter,
        }),
    })
}

/// The declared mode word → the wire mode the daemon reads.
// ADR-0441
fn spawn_mode(
    given: Option<SpawnOutputFormat>,
) -> Option<engram_dashboard_protocol::AgentOutputFormat> {
    given.map(|given| match given {
        SpawnOutputFormat::Terminal => engram_dashboard_protocol::AgentOutputFormat::Terminal,
        // ADR-0194: the wire and the stored launch keep the one name.
        SpawnOutputFormat::StreamJson | SpawnOutputFormat::Chat => {
            engram_dashboard_protocol::AgentOutputFormat::StreamJson
        }
    })
}

/// The daemon's notice rows as declared rows. A row that does not decode is dropped with a `warn` naming it — the
/// rest of the answer still stands.
// ADR-0348
fn notice_rows(raw: Vec<serde_json::Value>) -> Vec<LaunchNoticeRow> {
    raw.into_iter()
        .filter_map(|row| match serde_json::from_value(row.clone()) {
            Ok(decoded) => Some(decoded),
            Err(error) => {
                tracing::warn!(%row, %error, "agent.spawnInto: dropped a launch notice row that does not decode");
                None
            }
        })
        .collect()
}

/// The refusal of a word-version spawn → a bus error: [`locate_error`]'s code and text, with "nothing was started" appended if the word picked no area (including no window); other pre-spawn refusals (occupied) = CONFLICT; failures after spawn are as in the id version ([`spawn_not_applied`]).
// ADR-0307
fn spawn_at_error(state: &LayoutState, error: SpawnAtError, said: &Choice) -> CommandError {
    match error {
        SpawnAtError::Unplaced(TargetError::Locate(error)) => {
            let refused = locate_error(state, said, error);
            CommandError::of(
                refused.code(),
                format!("{} — nothing was spawned", refused.message()),
            )
        }
        unplaced @ SpawnAtError::Unplaced(_) => not_applied(unplaced.to_string()),
        SpawnAtError::Failed(detail) => spawn_not_applied(detail),
    }
}

/// Failures of `agent.spawnInto`: a failure the daemon answered as `CODE: text` (store refusal = `CONFLICT` · store write failure = `INTERNAL` — `store_error_text` of daemon `connection_core`) uses that code as the outer code and the prefix is stripped; the retry directive is that code's default.
/// ★Do not wrap `CONFLICT` around it again★: two codes (`CONFLICT: INTERNAL: …`) would make a write failure read as "a bounce where nothing was applied". Codes this command does not advertise or texts without a code prefix (placement failure · a daemon spawn refusal …) are [`not_applied`].
///
/// `args` = the refusal's structured part (ADR-0348): the daemon's launch-block object verbatim (`reasons`), plus
/// `agent_id` — the agent the daemon created that did not start (the same shape as bus `agent.spawn`), or the running
/// agent a placement failure left unplaced — plus `notices` when that spawn had any (M11), as the same declared rows
/// as the success answer ([`notice_rows`]). None of them = no `args`.
/// A created-asleep refusal also says in its text that the agent was not placed — the daemon's text is
/// `agent.spawn`'s, which has no slot to speak of.
// ADR-0291 R17 · ADR-0348
fn spawn_not_applied(refusal: SpawnRefusal) -> CommandError {
    let SpawnRefusal {
        message: detail,
        launch_blocked,
        created_agent_id,
        live_agent_id,
        notices,
    } = refusal;
    let mut args = launch_blocked.unwrap_or_default();
    let asleep = created_agent_id.map(|id| id.to_string());
    if let Some(id) = asleep.clone().or(live_agent_id) {
        args.insert("agent_id".to_string(), serde_json::Value::String(id));
    }
    let rows: Vec<serde_json::Value> = notice_rows(notices)
        .into_iter()
        .filter_map(|row| serde_json::to_value(row).ok())
        .collect();
    if !rows.is_empty() {
        args.insert("notices".to_string(), serde_json::Value::Array(rows));
    }
    let advertised = AgentSpawnIntoArgs::SPEC.advertised_errors();
    let (code, text) = match detail.split_once(": ").and_then(|(prefix, message)| {
        ErrorCode::from_wire(prefix)
            .filter(|code| advertised.contains(code))
            .map(|code| (code, message))
    }) {
        Some((code, message)) => (Some(code), message.to_string()),
        None => (None, detail),
    };
    let text = match asleep {
        Some(id) => format!(
            "{text} — it was not placed in a slot either: once it runs, place it with layout.setSlotContent <slot> --content Agent --assign {id}"
        ),
        None => text,
    };
    match code {
        Some(code) => CommandError::of(code, text),
        None => not_applied(text),
    }
    .with_args(args)
}
