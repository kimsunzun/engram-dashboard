//! Settings schema table — the canonical source of key · kind · default · description, plus the rules turning input into a canonical string (TRD §5-2). Adding one setting = one line in [`SETTINGS`]. It does not know the file (`store`).

pub(super) enum Kind {
    Choice(&'static [&'static str]),
    /// CSS length. The range is separate per unit — a single numeric range regardless of unit would let `48rem` pass. `px` is always accepted, and only keys where `rem` is `Some` accept rem·em with the same range. Both ends inclusive.
    CssLength {
        px: (f64, f64),
        rem: Option<(f64, f64)>,
    },
    CssNumber {
        range: (f64, f64),
    },
    /// A set of the listed ids. Canonical text = the table spellings, sorted, each once, joined with `,`; `""` = the empty set. An id
    /// is matched case-insensitively with the whitespace around it trimmed, and one unknown id refuses the whole value.
    // ADR-0493: never a silent drop of an unknown id — the refusal names them (`Refusal::UnknownIds` → the bus `args`)
    IdSet(&'static [&'static str]),
}

/// Why [`SettingDef::normalize`] refused — the message is shown to the caller as is (what is wrong + the expected format) and does
/// not include the received value: the sender already knows it, and an unbounded string would spread into the message and log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refusal {
    Format(String),
    /// An `IdSet` value named ids its kind does not list, for the bus `args`: `unknown` = the first [`UNKNOWN_IDS_ECHOED`] of them
    /// (input order, each once compared case-insensitively, first spelling kept, cut to [`UNKNOWN_ID_ECHO_CHARS`] characters) ·
    /// `unknown_count` = how many distinct unknown ids there were.
    UnknownIds {
        message: String,
        unknown: Vec<String>,
        unknown_count: usize,
    },
}

/// The echo of unknown ids is capped so a huge pasted value cannot make the refusal reply huge. Ids are de-duplicated (ASCII case-insensitive) before the cut, so two long ids sharing their first 64 characters echo as the same text.
pub(super) const UNKNOWN_IDS_ECHOED: usize = 10;
pub(super) const UNKNOWN_ID_ECHO_CHARS: usize = 64;

impl Refusal {
    pub fn message(&self) -> &str {
        match self {
            Refusal::Format(message) | Refusal::UnknownIds { message, .. } => message,
        }
    }
}

pub(super) struct SettingDef {
    pub key: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    pub desc: &'static str,
}

const FONT_PX: (f64, f64) = (8.0, 48.0);
const FONT_REM: (f64, f64) = (0.5, 3.0);
const SPACE_PX: (f64, f64) = (0.0, 200.0);
const SPACE_REM: (f64, f64) = (0.0, 12.5);
const OFFSET_PX: (f64, f64) = (-200.0, 200.0);
const OFFSET_REM: (f64, f64) = (-12.5, 12.5);

const fn spacing(key: &'static str, default: &'static str, desc: &'static str) -> SettingDef {
    SettingDef {
        key,
        kind: Kind::CssLength {
            px: SPACE_PX,
            rem: Some(SPACE_REM),
        },
        default,
        desc,
    }
}

/// All settings — this order is the answer order of `get`·`schema`.
/// `chat.style.*` is a temporary namespace (user decision 2026-10-02 · U2): the frontend's 11 keys and defaults were carried over as they are, due to be replaced by the chat area rewrite and the plugin layout; key names · bundling · ranges are not refined. Removing these keys from the table also takes on deleting the values left in the file — an unknown key stays in the file and cannot be deleted by a command (TRD §5-1).
/// ADR-0051: the `chat.style.*` defaults must equal the `--chat-*` fallback of `:root` in `src/styles/theme.css` — if only one changes, the first boot frame and the settings application diverge. No test measures that comparison (U2). The numbers are values the user settled by live tuning — do not "tidy up" them arbitrarily.
// ADR-0265
pub(super) const SETTINGS: &[SettingDef] = &[
    SettingDef {
        key: "theme.default",
        kind: Kind::Choice(&["dark", "light", "e-ink"]),
        default: "dark",
        desc: "theme of windows without a per-window override",
    },
    // ADR-0589 — the steps of `layout::zoom` as a person reads them; values and default are an LLM-facing contract once shipped
    SettingDef {
        key: "zoom.default",
        kind: Kind::Choice(&[
            "58", "69", "83", "100", "120", "144", "173", "207", "249", "299",
        ]),
        default: "100",
        desc: "default zoom in percent: Ctrl+0 (window.zoomReset) goes to it and a new window starts at it, one made from a tab or area of another window excepted; a change moves every window that stands at the old default, a window with another zoom keeps it",
    },
    // ADR-0372 — values and default are an LLM-facing contract once shipped
    SettingDef {
        key: "ui.language",
        kind: Kind::Choice(&["en", "ko"]),
        default: "en",
        desc: "UI language (en = English, ko = Korean) — applied live to every window, the tray, tab names, and window titles",
    },
    // ADR-0442 — values and default are an LLM-facing contract once shipped; a choice because the table has no boolean kind
    SettingDef {
        key: "daemon.startOnLaunch",
        kind: Kind::Choice(&["true", "false"]),
        default: "true",
        desc: "start the local daemon when the app starts (any launch mode): the string \"true\" or \"false\"; takes effect at the next app start",
    },
    // T-234, ADR-0513: every "Do not ask me again" goes into confirm.hidden under its own id — no confirmation keeps a setting of
    //   its own, so the Settings reset button (`src/slots/settings/agents/AgentsTab.tsx`) and `settings.reset confirm.hidden` bring
    //   every one back.
    // ADR-0493: the key and its ids are an LLM-facing contract once shipped.
    SettingDef {
        key: "confirm.hidden",
        kind: Kind::IdSet(&[
            "agent-stop",
            "app.quit",
            "detach-default",
            "mount-remove",
            "terminal-paste",
        ]),
        default: "",
        desc: "confirmations hidden by \"Do not ask me again\": a comma-separated list of confirmation ids — agent-stop (a person stopping an agent that works) · app.quit (the tray's Quit, which stops the daemon and every agent it runs too) · detach-default (detaching built-in/presets/default.yaml from an agent) · mount-remove (removing a mount on the library screen) · terminal-paste (pasting several lines into a terminal whose program does not take a paste as one); \"\" = none hidden; settings.reset brings every one back",
    },
    spacing(
        "chat.style.railRowPt",
        "0.8rem",
        "top margin of a chat rail row (row spacing)",
    ),
    spacing(
        "chat.style.plainRowPt",
        "0.7rem",
        "top margin of rows that are not chat rail rows (user bubbles · dividers)",
    ),
    spacing("chat.style.userPy", "7px", "vertical inner padding of a user bubble"),
    spacing(
        "chat.style.userPx",
        "0.9rem",
        "horizontal inner padding of a user bubble",
    ),
    spacing(
        "chat.style.userMy",
        "0.375rem",
        "vertical outer margin of a user bubble",
    ),
    spacing("chat.style.railGutter", "1.5rem", "chat rail gutter width"),
    SettingDef {
        key: "chat.style.railLineOffset",
        kind: Kind::CssLength {
            px: OFFSET_PX,
            rem: Some(OFFSET_REM),
        },
        default: "-1rem",
        desc: "top offset of the chat rail connector line (usually negative — it links to the row above)",
    },
    spacing(
        "chat.style.railDotTop",
        "0.5625rem",
        "top position of the chat rail dot marker",
    ),
    SettingDef {
        key: "chat.style.fontSize",
        kind: Kind::CssLength {
            px: FONT_PX,
            rem: Some(FONT_REM),
        },
        default: "13px",
        desc: "default chat font size",
    },
    SettingDef {
        key: "chat.style.lineHeight",
        kind: Kind::CssNumber { range: (0.5, 4.0) },
        default: "1.45",
        desc: "default chat line height (a multiple of the font size)",
    },
    spacing(
        "chat.style.waitStripH",
        "1.75rem",
        "height of the pending-indicator line above the input box",
    ),
];

pub(super) fn find(key: &str) -> Option<&'static SettingDef> {
    SETTINGS.iter().find(|def| def.key == key)
}

/// One exact key, or all keys covered by a prefix ending in `.` (table order); empty if none match.
pub(super) fn select(selector: &str) -> Vec<&'static SettingDef> {
    if selector.ends_with('.') {
        SETTINGS
            .iter()
            .filter(|def| def.key.starts_with(selector))
            .collect()
    } else {
        find(selector).into_iter().collect()
    }
}

impl SettingDef {
    /// Input → canonical string (TRD §5-2); all kinds accept leading and trailing whitespace. A number accepts only `[+-]? (digit+ (. digit+)? | . digit+)` — exponent notation · `inf` · `NaN` · `5.` are rejected. Canonical = shortest decimal (no exponent) · no `+` · `-0` becomes `0` · unit lowercase.
    /// `Err` = a message shown to the caller as is (what is wrong + the expected format). The received value is not included — the sender already knows it, and an unbounded string would spread into the error message and log.
    /// An `IdSet` names its unknown ids in [`Refusal::UnknownIds`]; every other refusal is [`Refusal::Format`].
    pub fn normalize(&self, input: &str) -> Result<String, Refusal> {
        let input = input.trim();
        let explain = |problem: &str| format!("{problem} — expected: {}", self.expected());
        let refuse = |problem: &str| Err(Refusal::Format(explain(problem)));
        match &self.kind {
            Kind::Choice(choices) => match choices.iter().find(|c| c.eq_ignore_ascii_case(input)) {
                Some(choice) => Ok((*choice).to_string()),
                None => refuse("not among the choices"),
            },
            Kind::CssLength { px, rem } => {
                let Some((value, unit)) = split_number(input) else {
                    return refuse("not a number");
                };
                let unit = unit.to_ascii_lowercase();
                let range = match (unit.as_str(), rem) {
                    ("px", _) => *px,
                    ("rem" | "em", Some(rem)) => *rem,
                    _ => return refuse("a unit that is not accepted"),
                };
                if !within(value, range) {
                    return refuse("out of range");
                }
                Ok(format!("{}{unit}", canonical_number(value)))
            }
            Kind::CssNumber { range } => match split_number(input) {
                Some((value, "")) if within(value, *range) => Ok(canonical_number(value)),
                Some((_, "")) => refuse("out of range"),
                _ => refuse("not a unit-less number"),
            },
            Kind::IdSet(known) => {
                if input.is_empty() {
                    return Ok(String::new());
                }
                let mut ids = Vec::new();
                let mut has_empty = false;
                let mut seen_unknown = std::collections::HashSet::new();
                let mut unknown = Vec::new();
                for item in input.split(',').map(str::trim) {
                    if item.is_empty() {
                        has_empty = true;
                        continue;
                    }
                    match known.iter().find(|id| id.eq_ignore_ascii_case(item)) {
                        Some(id) => ids.push(*id),
                        None => {
                            if seen_unknown.insert(item.to_ascii_lowercase())
                                && unknown.len() < UNKNOWN_IDS_ECHOED
                            {
                                unknown.push(item.chars().take(UNKNOWN_ID_ECHO_CHARS).collect());
                            }
                        }
                    }
                }
                // ADR-0493: an unknown id is reported (with its args) before an empty item, so a mistyped id never gets only the format text.
                if !seen_unknown.is_empty() {
                    let unknown_count = seen_unknown.len();
                    let problem = match unknown_count {
                        1 => "an unknown id".to_string(),
                        n => format!("{n} unknown ids"),
                    };
                    return Err(Refusal::UnknownIds {
                        message: explain(&problem),
                        unknown,
                        unknown_count,
                    });
                }
                if has_empty {
                    return refuse("an empty id between commas");
                }
                ids.sort_unstable();
                ids.dedup();
                Ok(ids.join(","))
            }
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Choice(_) => "choice",
            Kind::CssLength { .. } => "css-length",
            Kind::CssNumber { .. } => "css-number",
            Kind::IdSet(_) => "id-set",
        }
    }

    pub fn choices(&self) -> Option<Vec<String>> {
        match self.kind {
            Kind::Choice(choices) | Kind::IdSet(choices) => {
                Some(choices.iter().map(|c| c.to_string()).collect())
            }
            _ => None,
        }
    }

    /// (lower bound, upper bound) — canonical form strings. `CssLength` joins one value per accepted unit with `, ` (`"8px, 0.5rem, 0.5em"`); `Choice` · `IdSet` are `None` for both.
    pub fn bounds(&self) -> (Option<String>, Option<String>) {
        match &self.kind {
            Kind::Choice(_) | Kind::IdSet(_) => (None, None),
            Kind::CssLength { px, rem } => {
                let units = length_units(*px, *rem);
                let side = |pick: fn((f64, f64)) -> f64| {
                    units
                        .iter()
                        .map(|(unit, range)| format!("{}{unit}", canonical_number(pick(*range))))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                (Some(side(|r| r.0)), Some(side(|r| r.1)))
            }
            Kind::CssNumber { range } => (
                Some(canonical_number(range.0)),
                Some(canonical_number(range.1)),
            ),
        }
    }

    fn expected(&self) -> String {
        match &self.kind {
            Kind::Choice(choices) => format!("one of {} (case-insensitive)", choices.join(" · ")),
            Kind::CssLength { px, rem } => {
                let ranges = length_units(*px, *rem)
                    .iter()
                    .map(|(unit, (lo, hi))| {
                        format!("{unit} {}~{}", canonical_number(*lo), canonical_number(*hi))
                    })
                    .collect::<Vec<_>>()
                    .join(" · ");
                format!(
                    "a unit right after the number, no exponent notation — {ranges} (e.g. {})",
                    self.default
                )
            }
            Kind::CssNumber { range } => format!(
                "a unit-less number, no exponent notation — {}..{} (e.g. {})",
                canonical_number(range.0),
                canonical_number(range.1),
                self.default
            ),
            Kind::IdSet(ids) => format!(
                "a comma-separated list of ids among {} (case-insensitive; order and repeats do not matter; empty = none)",
                ids.join(" · ")
            ),
        }
    }
}

fn length_units(px: (f64, f64), rem: Option<(f64, f64)>) -> Vec<(&'static str, (f64, f64))> {
    let mut units = vec![("px", px)];
    if let Some(rem) = rem {
        units.push(("rem", rem));
        units.push(("em", rem));
    }
    units
}

fn within(value: f64, (lo, hi): (f64, f64)) -> bool {
    lo <= value && value <= hi
}

/// The leading number and the rest (the unit place); number grammar: the docs of [`SettingDef::normalize`]. Exponents need no separate block — the rest of `1e2px` is `e2px`, not a unit.
fn split_number(text: &str) -> Option<(f64, &str)> {
    let bytes = text.as_bytes();
    let digits_from = |start: usize| {
        bytes[start..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count()
    };
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let int_digits = digits_from(end);
    end += int_digits;
    let mut frac_digits = 0;
    if bytes.get(end) == Some(&b'.') {
        frac_digits = digits_from(end + 1);
        if frac_digits == 0 {
            return None;
        }
        end += 1 + frac_digits;
    }
    if int_digits + frac_digits == 0 {
        return None;
    }
    // A string that passed the grammar above is always accepted by the `f64` parser. A very long number rises to infinity and is caught by the range check.
    let value = text[..end].parse::<f64>().ok()?;
    Some((value, &text[end..]))
}

fn canonical_number(value: f64) -> String {
    let value = if value == 0.0 { 0.0 } else { value };
    format!("{value}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(key: &str) -> &'static SettingDef {
        find(key).expect("a key in the table")
    }

    fn ok(key: &str, input: &str) -> String {
        def(key)
            .normalize(input)
            .unwrap_or_else(|e| panic!("{key} = {input:?} was rejected: {e:?}"))
    }

    fn refused(key: &str, input: &str) -> String {
        match def(key).normalize(input) {
            Ok(v) => panic!("{key} = {input:?} passed as {v:?}"),
            Err(e) => e.message().to_string(),
        }
    }

    // ── table ──

    #[test]
    fn the_table_has_fifteen_unique_keys() {
        assert_eq!(SETTINGS.len(), 16);
        let mut keys: Vec<&str> = SETTINGS.iter().map(|d| d.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 16, "keys overlap");
    }

    #[test]
    fn every_default_is_already_canonical() {
        for d in SETTINGS {
            assert_eq!(
                d.normalize(d.default).as_deref(),
                Ok(d.default),
                "the default of {} is not canonical or is out of range",
                d.key
            );
        }
    }

    #[test]
    fn chat_style_defaults_match_the_frontend_values() {
        let expected = [
            ("railRowPt", "0.8rem"),
            ("plainRowPt", "0.7rem"),
            ("userPy", "7px"),
            ("userPx", "0.9rem"),
            ("userMy", "0.375rem"),
            ("railGutter", "1.5rem"),
            ("railLineOffset", "-1rem"),
            ("railDotTop", "0.5625rem"),
            ("fontSize", "13px"),
            ("lineHeight", "1.45"),
            ("waitStripH", "1.75rem"),
        ];
        for (name, default) in expected {
            assert_eq!(def(&format!("chat.style.{name}")).default, default);
        }
        assert_eq!(def("theme.default").default, "dark");
    }

    #[test]
    fn the_ui_language_is_en_or_ko_and_defaults_to_en() {
        let lang = def("ui.language");
        assert_eq!(lang.kind_name(), "choice");
        assert_eq!(lang.default, "en");
        assert_eq!(lang.choices(), Some(vec!["en".into(), "ko".into()]));
        assert_eq!(ok("ui.language", " KO "), "ko");
        let e = refused("ui.language", "fr");
        assert!(e.contains("en · ko"), "{e}");
        refused("ui.language", "en-US");
        refused("ui.language", "");
    }

    #[test]
    fn starting_the_daemon_on_launch_is_true_or_false_and_defaults_to_true() {
        let start = def("daemon.startOnLaunch");
        assert_eq!(start.kind_name(), "choice");
        assert_eq!(start.default, "true");
        assert_eq!(start.choices(), Some(vec!["true".into(), "false".into()]));
        assert!(
            start.desc.contains("\"true\"") && start.desc.contains("\"false\""),
            "the description names the two strings settings.set takes: {}",
            start.desc
        );
        assert_eq!(ok("daemon.startOnLaunch", " FALSE "), "false");
        refused("daemon.startOnLaunch", "off");
        refused("daemon.startOnLaunch", "");
    }

    // ADR-0493
    #[test]
    fn hidden_confirmations_are_an_id_set_of_the_known_confirmations_defaulting_to_none() {
        let hidden = def("confirm.hidden");
        assert_eq!(hidden.kind_name(), "id-set");
        assert_eq!(hidden.default, "");
        assert_eq!(
            hidden.choices(),
            Some(vec![
                "agent-stop".into(),
                "app.quit".into(),
                "detach-default".into(),
                "mount-remove".into(),
                "terminal-paste".into()
            ])
        );
        assert_eq!(hidden.bounds(), (None, None));
        assert!(
            hidden
                .choices()
                .unwrap()
                .iter()
                .all(|id| hidden.desc.contains(id.as_str())),
            "the description names the ids settings.set takes: {}",
            hidden.desc
        );
    }

    // ── IdSet ──

    #[test]
    fn id_set_canonical_text_is_sorted_deduplicated_trimmed_and_in_table_spelling() {
        let k = "confirm.hidden";
        assert_eq!(
            ok(k, "mount-remove,detach-default"),
            "detach-default,mount-remove"
        );
        assert_eq!(ok(k, "detach-default,detach-default"), "detach-default");
        assert_eq!(
            ok(k, "  mount-remove ,\tdetach-default  , mount-remove "),
            "detach-default,mount-remove"
        );
        assert_eq!(ok(k, "MOUNT-REMOVE"), "mount-remove");
        assert_eq!(ok(k, ""), "");
        assert_eq!(ok(k, "   "), "", "only whitespace = none hidden");
    }

    #[test]
    fn id_set_refuses_the_whole_value_on_an_unknown_id_and_names_each_unknown_once() {
        let refusal = def("confirm.hidden")
            .normalize("zeta, detach-default, discard-all, Zeta, ZETA")
            .unwrap_err();
        let Refusal::UnknownIds {
            message,
            unknown,
            unknown_count,
        } = &refusal
        else {
            panic!("not an unknown-id refusal: {refusal:?}");
        };
        assert_eq!(
            unknown,
            &["zeta".to_string(), "discard-all".to_string()],
            "case variants are one id, first spelling kept"
        );
        assert_eq!(*unknown_count, 2);
        assert!(message.contains("2 unknown ids"), "{message}");
        assert!(
            message.contains("detach-default · mount-remove"),
            "names the known ids: {message}"
        );
        assert!(
            !message.contains("zeta"),
            "does not echo the received value: {message}"
        );
        let one = def("confirm.hidden").normalize("nope").unwrap_err();
        assert!(one.message().contains("an unknown id"), "{}", one.message());
    }

    #[test]
    fn id_set_reports_an_unknown_id_before_an_empty_item() {
        for bad in [
            "mount-remvoe,",
            ",mount-remvoe",
            "detach-default,,mount-remvoe",
        ] {
            let refusal = def("confirm.hidden").normalize(bad).unwrap_err();
            assert!(
                matches!(&refusal, Refusal::UnknownIds { unknown, unknown_count: 1, .. } if unknown == &["mount-remvoe".to_string()]),
                "{bad:?}: {refusal:?}"
            );
        }
    }

    #[test]
    fn id_set_caps_the_echoed_unknown_ids_and_still_counts_them_all() {
        let long = "x".repeat(200);
        let mut items = vec![long.clone()];
        items.extend((1..=12).map(|n| format!("nope-{n}")));
        let refusal = def("confirm.hidden")
            .normalize(&items.join(","))
            .unwrap_err();
        let Refusal::UnknownIds {
            message,
            unknown,
            unknown_count,
        } = &refusal
        else {
            panic!("not an unknown-id refusal: {refusal:?}");
        };
        assert_eq!(*unknown_count, 13);
        assert_eq!(unknown.len(), UNKNOWN_IDS_ECHOED);
        assert_eq!(unknown[0], "x".repeat(UNKNOWN_ID_ECHO_CHARS));
        assert_eq!(unknown[1], "nope-1");
        assert!(message.contains("13 unknown ids"), "{message}");
        assert!(
            !message.contains("nope-"),
            "does not echo the received value: {message}"
        );
    }

    #[test]
    fn id_set_refuses_an_empty_id_between_commas() {
        for bad in [
            "detach-default,",
            ",mount-remove",
            "detach-default,,mount-remove",
            " , ",
        ] {
            let refusal = def("confirm.hidden").normalize(bad).unwrap_err();
            assert!(
                matches!(&refusal, Refusal::Format(m) if m.contains("empty id")),
                "{bad:?}: {refusal:?}"
            );
        }
    }

    // ── selector ──

    #[test]
    fn a_selector_is_an_exact_key_or_a_prefix_ending_in_a_dot() {
        assert_eq!(select("theme.default").len(), 1);
        assert_eq!(select("chat.style.").len(), 11);
        assert_eq!(select("chat.").len(), 11);
        assert!(
            select("chat.style").is_empty(),
            "a prefix without a dot is not a key"
        );
        assert!(select("theme.").iter().all(|d| d.key == "theme.default"));
        assert!(select("ui.").iter().map(|d| d.key).eq(["ui.language"]));
        assert!(select("").is_empty());
        assert!(select(".").is_empty());
        assert!(
            select("THEME.DEFAULT").is_empty(),
            "keys are case-sensitive"
        );
    }

    // ── Choice ──

    #[test]
    fn choice_ignores_case_and_surrounding_space_and_returns_the_table_spelling() {
        assert_eq!(ok("theme.default", "light"), "light");
        assert_eq!(ok("theme.default", "E-INK"), "e-ink");
        assert_eq!(ok("theme.default", "  Dark\t"), "dark");
        refused("theme.default", "eink");
        refused("theme.default", "");
        refused("theme.default", "dark light");
    }

    // ── CssLength ──

    #[test]
    fn length_canonical_form_is_shortest_decimal_with_lowercase_unit() {
        let k = "chat.style.fontSize";
        assert_eq!(ok(k, "15px"), "15px");
        assert_eq!(ok(k, "15.0px"), "15px");
        assert_eq!(ok(k, "015.50PX"), "15.5px");
        assert_eq!(ok(k, " 0.90Rem "), "0.9rem");
        assert_eq!(ok(k, ".5rem"), "0.5rem");
        assert_eq!(ok(k, "1EM"), "1em");
        assert_eq!(
            ok(k, "+13px"),
            "13px",
            "the + sign is accepted and dropped in the canonical form"
        );
    }

    #[test]
    fn length_range_is_per_unit_and_inclusive() {
        let k = "chat.style.fontSize";
        assert_eq!(ok(k, "8px"), "8px");
        assert_eq!(ok(k, "48px"), "48px");
        assert_eq!(ok(k, "0.5rem"), "0.5rem");
        assert_eq!(ok(k, "3rem"), "3rem");
        assert_eq!(ok(k, "3em"), "3em");
        refused(k, "7.999px");
        refused(k, "48.001px");
        refused(k, "48rem");
        refused(k, "3.1em");
        refused(k, "0.4rem");
    }

    #[test]
    fn spacing_keys_take_zero_and_reject_negatives() {
        let k = "chat.style.userPy";
        assert_eq!(ok(k, "0px"), "0px");
        assert_eq!(ok(k, "-0px"), "0px", "-0 folds to 0");
        assert_eq!(ok(k, "-0.0rem"), "0rem");
        assert_eq!(ok(k, "200px"), "200px");
        assert_eq!(ok(k, "12.5rem"), "12.5rem");
        refused(k, "-1px");
        refused(k, "200.5px");
        refused(k, "12.6rem");
        assert_eq!(ok("chat.style.waitStripH", "3rem"), "3rem");
    }

    #[test]
    fn the_rail_line_offset_takes_negatives_to_its_edges() {
        let k = "chat.style.railLineOffset";
        assert_eq!(ok(k, "-1rem"), "-1rem");
        assert_eq!(ok(k, "-200px"), "-200px");
        assert_eq!(ok(k, "-12.5rem"), "-12.5rem");
        assert_eq!(ok(k, "-.25em"), "-0.25em");
        refused(k, "-200.1px");
        refused(k, "-12.51rem");
        refused(k, "12.51rem");
    }

    #[test]
    fn length_refuses_malformed_numbers_and_units() {
        let k = "chat.style.fontSize";
        for bad in [
            "13", "px", "13 px", "13pt", "13%", "13px;", "1e1px", "1E1px", "1e+1px", "13.px",
            "13.", ".px", "-", "+", "+-13px", "--13px", "inf", "infpx", "NaNpx", "nanpx", "１３px",
            "13px px", "",
        ] {
            refused(k, bad);
        }
    }

    #[test]
    fn a_huge_number_is_out_of_range_not_infinite() {
        let huge = format!("1{}px", "0".repeat(400));
        let e = refused("chat.style.fontSize", &huge);
        assert!(e.contains("range"), "{e}");
    }

    #[test]
    fn the_refusal_names_the_expected_format_and_not_the_input() {
        let e = refused("chat.style.fontSize", "secret-token-48rem");
        assert!(e.contains("px 8~48"), "{e}");
        assert!(e.contains("rem 0.5~3"), "{e}");
        assert!(
            !e.contains("secret"),
            "does not echo the received value: {e}"
        );
        let e = refused("theme.default", "x");
        assert!(e.contains("dark · light · e-ink"), "{e}");
    }

    // ── CssNumber ──

    #[test]
    fn number_canonical_form_and_range() {
        let k = "chat.style.lineHeight";
        assert_eq!(ok(k, "1.45"), "1.45");
        assert_eq!(ok(k, " 1.450 "), "1.45");
        assert_eq!(ok(k, "+2"), "2");
        assert_eq!(ok(k, "0.5"), "0.5");
        assert_eq!(ok(k, "4"), "4");
        refused(k, "0.49");
        refused(k, "4.01");
        refused(k, "1.45px");
        refused(k, "1e0");
        refused(k, "NaN");
        refused(k, "inf");
        refused(k, "normal");
    }

    // ── schema ──

    #[test]
    fn schema_kinds_and_bounds() {
        let font = def("chat.style.fontSize");
        assert_eq!(font.kind_name(), "css-length");
        assert_eq!(
            font.bounds(),
            (
                Some("8px, 0.5rem, 0.5em".to_string()),
                Some("48px, 3rem, 3em".to_string())
            )
        );
        assert_eq!(
            def("chat.style.railLineOffset").bounds().0.as_deref(),
            Some("-200px, -12.5rem, -12.5em")
        );
        let line = def("chat.style.lineHeight");
        assert_eq!(line.kind_name(), "css-number");
        assert_eq!(
            line.bounds(),
            (Some("0.5".to_string()), Some("4".to_string()))
        );
        let theme = def("theme.default");
        assert_eq!(theme.kind_name(), "choice");
        assert_eq!(theme.bounds(), (None, None));
        assert_eq!(
            theme.choices(),
            Some(vec!["dark".into(), "light".into(), "e-ink".into()])
        );
        assert_eq!(font.choices(), None);
    }
}
