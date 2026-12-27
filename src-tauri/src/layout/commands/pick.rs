use engram_dashboard_command::CommandError;
use uuid::Uuid;

use super::args::{
    agent_arg, optional_text, optional_window_arg, spatial_token, uuid_arg_from, window_label,
    LAYOUT_IDS,
};
use super::LayoutPorts;
use crate::layout::spatial::SpatialToken;
use crate::layout::target::Target;

// ── Verbs taking a target ──────────────────────────────────────
//
// Order: argument check (no lock) → resolve the window argument + apply, the whole body on the blocking pool ([`targeted_handler`]). The daemon already turned agent fields into ids ([`agent_arg`], ADR-0308). The target (id · agent · word → tab · area) is resolved by the apply service **inside the same lock that changes it**, and the answer's window · tab · layout rows are captured in the lock that builds the outcome (`apply::dock_target` · `DockOutcome::rows` · `apply::Wrote`).
// ADR-0307

// ── The chosen words ──

/// The words that chose a tab · area — exactly one from one line of arguments choosing the same thing. `arg` · `word` = the received argument name and value (the error text echoes them) · `id_arg` = the line's id argument (where candidates go when ambiguous; per tab for a tab line) · `agent_arg` = the line's agent-choosing argument (recommended when the word picked no area; `None` if absent).
pub(super) struct Choice {
    pub(super) arg: &'static str,
    pub(super) id_arg: &'static str,
    pub(super) agent_arg: Option<&'static str>,
    pub(super) word: String,
    pub(super) by: ChoiceBy,
}

#[derive(Clone, Copy)]
pub(super) enum ChoiceBy {
    Id(Uuid),
    /// The tab · area holding that agent — the agent id the daemon put in place of the name (ADR-0308).
    Agent(Uuid),
    At(SpatialToken),
}

impl Choice {
    pub(super) fn spatial(
        arg: &'static str,
        id_arg: &'static str,
        agent_arg: Option<&'static str>,
        word: &str,
        token: SpatialToken,
    ) -> Self {
        Choice {
            arg,
            id_arg,
            agent_arg,
            word: word.to_string(),
            by: ChoiceBy::At(token),
        }
    }

    pub(super) fn names_a_tab(&self) -> bool {
        matches!(self.id_arg, "tab" | "after_tab" | "view_id")
    }

    pub(super) fn tab_target(&self) -> Result<Target, CommandError> {
        match self.by {
            ChoiceBy::Id(id) => Ok(Target::Tab(id)),
            ChoiceBy::Agent(agent) => Ok(Target::TabOf(agent)),
            ChoiceBy::At(_) => Err(CommandError::internal(format!(
                "{} cannot name a tab",
                self.arg
            ))),
        }
    }

    // `window` = the window to read the word in (an already resolved label · `None` = main).
    pub(super) fn slot_target(
        &self,
        whole: bool,
        window: Option<String>,
    ) -> Result<Target, CommandError> {
        match self.by {
            ChoiceBy::Id(slot) => Ok(Target::Slot { view: None, slot }),
            // Attaching to the outer edge of the whole tab makes the tab the reference, so it is not ambiguous even if up in several areas of that tab.
            ChoiceBy::Agent(agent) if whole => Ok(Target::TabOf(agent)),
            ChoiceBy::Agent(agent) => Ok(Target::SlotOf(agent)),
            ChoiceBy::At(token) => Ok(Target::At { token, window }),
        }
    }
}

/// The line choosing a tab — exactly one of `id_arg` (the command's tab id argument) · `tab_of`. `what` = what the line chooses (for the text) · `source` = the command that returns that id (the bounce text points to it).
fn tab_line(
    id_arg: &'static str,
    what: &str,
    source: &str,
    id: Option<&str>,
    tab_of: Option<&str>,
) -> Result<Choice, CommandError> {
    let (index, arg, word) = one_of(&[(id_arg, id), ("tab_of", tab_of)], what)?;
    let by = match index {
        0 => ChoiceBy::Id(id_choice(
            arg,
            word,
            source,
            "tab_of (an agent shown in that tab)",
        )?),
        _ => ChoiceBy::Agent(agent_arg(arg, word)?),
    };
    Ok(Choice {
        arg,
        id_arg,
        agent_arg: Some("tab_of"),
        word: word.to_string(),
        by,
    })
}

pub(super) fn tab_choice(tab: Option<&str>, tab_of: Option<&str>) -> Result<Choice, CommandError> {
    tab_line(
        "tab",
        "the tab to move",
        "tab.list / layout.get with ids",
        tab,
        tab_of,
    )
}

pub(super) fn view_choice(
    view_id: Option<&str>,
    tab_of: Option<&str>,
) -> Result<Choice, CommandError> {
    tab_line("view_id", "the tab", LAYOUT_IDS, view_id, tab_of)
}

/// The 「right after that tab」 line (`after_tab` · `after_tab_of`) — `None` if neither (the rest of the destination line is `to_window` · `index`).
pub(super) fn after_choice(
    after_tab: Option<&str>,
    after_tab_of: Option<&str>,
) -> Result<Option<Choice>, CommandError> {
    let after_tab = optional_text("after_tab", after_tab)?;
    let after_tab_of = optional_text("after_tab_of", after_tab_of)?;
    let (arg, word, by) = match (after_tab, after_tab_of) {
        (None, None) => return Ok(None),
        (Some(_), Some(_)) => {
            return Err(CommandError::invalid_argument(
                "give only one of to_window, after_tab, after_tab_of — they all say where the tab goes, got after_tab and after_tab_of",
            ))
        }
        (Some(word), None) => (
            "after_tab",
            word,
            ChoiceBy::Id(id_choice(
                "after_tab",
                word,
                "tab.list / layout.get with ids",
                "after_tab_of (an agent shown in that tab)",
            )?),
        ),
        (None, Some(word)) => (
            "after_tab_of",
            word,
            ChoiceBy::Agent(agent_arg("after_tab_of", word)?),
        ),
    };
    Ok(Some(Choice {
        arg,
        id_arg: "after_tab",
        agent_arg: Some("after_tab_of"),
        word: word.to_string(),
        by,
    }))
}

pub(super) fn beside_choice(
    slot: Option<&str>,
    agent: Option<&str>,
    at: Option<&str>,
) -> Result<Choice, CommandError> {
    let (index, arg, word) = one_of(
        &[("beside_slot", slot), ("beside", agent), ("beside_at", at)],
        "the slot to attach beside",
    )?;
    let by = match index {
        0 => ChoiceBy::Id(id_choice(
            arg,
            word,
            "layout.get with ids",
            "beside (an agent shown in that slot) or beside_at (a spatial word)",
        )?),
        1 => ChoiceBy::Agent(agent_arg(arg, word)?),
        _ => ChoiceBy::At(spatial_token(arg, word)?),
    };
    Ok(Choice {
        arg,
        id_arg: "beside_slot",
        agent_arg: Some("beside"),
        word: word.to_string(),
        by,
    })
}

/// The line choosing an area (`slot_id` · `slot_of` · `at`) and its side arguments, shared by the widened area verbs. `view` = the `view_id` given with `slot_id` (it must be an area of that tab) · `window` = the window to read `at` in (shape-checked only; resolved to a model window right before applying). (TRD S28 §7)
pub(super) struct SlotPick {
    pub(super) said: Choice,
    view: Option<Uuid>,
    window: Option<String>,
}

impl SlotPick {
    pub(super) fn read(
        view_id: Option<&str>,
        slot_id: Option<&str>,
        slot_of: Option<&str>,
        at: Option<&str>,
        window: Option<&str>,
    ) -> Result<Self, CommandError> {
        // The tab id is checked first — the same check order as the id callers before widening.
        let view = optional_text("view_id", view_id)?
            .map(|raw| uuid_arg_from("view_id", raw, LAYOUT_IDS))
            .transpose()?;
        let (index, arg, word) = one_of(
            &[("slot_id", slot_id), ("slot_of", slot_of), ("at", at)],
            "the slot",
        )?;
        let by = match index {
            0 => ChoiceBy::Id(id_choice(
                arg,
                word,
                LAYOUT_IDS,
                "slot_of (an agent shown in that slot) or at (a spatial word)",
            )?),
            1 => ChoiceBy::Agent(agent_arg(arg, word)?),
            _ => ChoiceBy::At(spatial_token(arg, word)?),
        };
        if view.is_some() && !matches!(by, ChoiceBy::Id(_)) {
            return Err(CommandError::invalid_argument(
                "view_id only goes with slot_id — it names the tab that slot is in",
            ));
        }
        let window = optional_window_arg("window", window)?;
        if window.is_some() && !matches!(by, ChoiceBy::At(_)) {
            return Err(CommandError::invalid_argument(
                "window only goes with at — it names the window whose shown tab the word is read in",
            ));
        }
        Ok(SlotPick {
            said: Choice {
                arg,
                id_arg: "slot_id",
                agent_arg: Some("slot_of"),
                word: word.to_string(),
                by,
            },
            view,
            window,
        })
    }

    pub(super) fn target(&self, ports: &LayoutPorts) -> Result<Target, CommandError> {
        if let ChoiceBy::Id(slot) = self.said.by {
            return Ok(Target::Slot {
                view: self.view,
                slot,
            });
        }
        let window = self
            .window
            .as_deref()
            .map(|given| window_label(ports, "window", given))
            .transpose()?;
        self.said.slot_target(false, window)
    }
}

/// The agent to put in the area — one of `assign` | `agent_id`, both `#[agent_ref]` (the daemon resolves them against the roster and refuses itself if absent — ADR-0308). `arg` = the received argument name (for the text).
pub(super) struct Assignee {
    pub(super) arg: &'static str,
    pub(super) id: Uuid,
}

impl Assignee {
    pub(super) fn read(
        agent_id: Option<&str>,
        assign: Option<&str>,
    ) -> Result<Option<Self>, CommandError> {
        let agent_id = optional_text("agent_id", agent_id)?;
        let assign = optional_text("assign", assign)?;
        let (arg, word) = match (agent_id, assign) {
            (None, None) => return Ok(None),
            (Some(_), Some(_)) => return Err(CommandError::invalid_argument(
                "give only one of assign, agent_id — they both name the agent to put in the slot",
            )),
            (Some(word), None) => ("agent_id", word),
            (None, Some(word)) => ("assign", word),
        };
        Ok(Some(Assignee {
            arg,
            id: agent_arg(arg, word)?,
        }))
    }
}

/// An id argument; if not a UUID, appends the paired name · word argument (`alternative`) to the bounce of [`uuid_arg_from`], so a call that put a name into the id field can fix it.
fn id_choice(
    field: &str,
    given: &str,
    source: &str,
    alternative: &str,
) -> Result<Uuid, CommandError> {
    uuid_arg_from(field, given, source).map_err(|error| {
        CommandError::invalid_argument(format!(
            "{} — to name it another way, use {alternative}",
            error.message()
        ))
    })
}

/// Exactly one from one line of arguments choosing the same thing — (position in the line, argument name, value). An empty value is bounced like [`optional_text`]. `what` = what the line chooses (for the text).
fn one_of<'a>(
    fields: &[(&'static str, Option<&'a str>)],
    what: &str,
) -> Result<(usize, &'static str, &'a str), CommandError> {
    let mut given = Vec::new();
    for (index, (field, value)) in fields.iter().enumerate() {
        if let Some(value) = optional_text(field, *value)? {
            given.push((index, *field, value));
        }
    }
    let all = || {
        fields
            .iter()
            .map(|(field, _)| *field)
            .collect::<Vec<_>>()
            .join(", ")
    };
    match given.as_slice() {
        [one] => Ok(*one),
        [] => Err(CommandError::invalid_argument(format!(
            "{what} is missing — give one of {}",
            all()
        ))),
        many => Err(CommandError::invalid_argument(format!(
            "give only one of {} — they all name {what}, got {}",
            all(),
            many.iter()
                .map(|(_, field, _)| *field)
                .collect::<Vec<_>>()
                .join(" and ")
        ))),
    }
}
