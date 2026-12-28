//! Shell-made UI text in both UI languages — the command-refusal box, the UI restart box, the launch-block window's title, and the words of automatic tab names (the texts only a PC has — tray, start at sign-in, first-hide notice, Quit confirmation — are in `pc/ui_text.rs`, under the same rules). Pure: every function takes the [`Lang`] explicitly; nothing here knows Tauri.
//! There is no process-global language: the layout's language is a `ViewManager` field (changed under the layout lock, bumping the version when an automatic tab name changes), and the tray and the refusal box read the effective `ui.language` setting when needed. A global would make parallel tests share one language and let a late settings hook apply an older value last.
//! The frontend has its own tables (`src/i18n/en.ts` · `ko.ts`) — the shell does not read them; the one word pinned equal on both sides is the `Foreign` tab-name word, by `layout::tab_name`'s test against `slot.foreignContent`.
//! The daemon keeps a third en/ko table, for the native approval dialogs it shows (`crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs`;
//! the "N more waiting" line in its `ask_user.rs`). It never reads the shell's settings: the shell sends `AgentCommand::SetUiLanguage` on every
//! connection it opens and on each change (`daemon_client/connection.rs` `set_ui_language`).
// ADR-0372 — the shell keeps its own small en/ko table
// ADR-0373 — no process-global language

use crate::daemon_client::refusal::RefusalSite;
use crate::settings::{SettingsService, UI_LANGUAGE};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    En,
    Ko,
}

impl Lang {
    pub const ALL: [Lang; 2] = [Lang::En, Lang::Ko];

    pub const fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        Lang::ALL.into_iter().find(|lang| lang.code() == code)
    }

    /// The effective `ui.language` now. The service holds only values from the key's choice list, which equals [`Lang::ALL`] (a test pins that), so the default is reached only if that pin breaks.
    pub fn from_settings(settings: &SettingsService) -> Lang {
        settings
            .effective(UI_LANGUAGE)
            .and_then(|code| Lang::from_code(&code))
            .unwrap_or_default()
    }
}

pub(crate) const fn refusal_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Engram — Command registration refused",
        Lang::Ko => "Engram — 명령 등록 거절",
    }
}

/// The first paragraph of the command-refusal box — what was refused at `site` and what the LLM loses.
pub(crate) const fn refusal_lead(lang: Lang, site: RefusalSite) -> &'static str {
    match (lang, site) {
        (Lang::En, RefusalSite::Register) => {
            "The daemon refused all of this shell's command registrations.\nThe LLM cannot use any window, tab, or slot command until the cause is fixed."
        }
        (Lang::En, RefusalSite::Update) => {
            "The daemon refused to update the list of screen commands.\nThe LLM cannot use the changed screen commands. If the shell reconnects before the cause is fixed, the daemon may refuse all of its command registrations."
        }
        (Lang::Ko, RefusalSite::Register) => {
            "데몬이 이 셸의 명령 등록을 통째로 거절했습니다.\nLLM 이 창 · 탭 · 슬롯 명령을 하나도 쓸 수 없습니다(원인이 고쳐질 때까지)." // hangul-ok: the Korean UI table
        }
        (Lang::Ko, RefusalSite::Update) => {
            "데몬이 화면 명령 명단 갱신을 거절했습니다.\n바뀐 화면 명령을 LLM 이 쓸 수 없고, 원인을 고치지 않은 채 재연결하면 이 셸의 명령 등록 전체가 거절될 수 있습니다." // hangul-ok: the Korean UI table
        }
    }
}

/// The body of the command-refusal box — `lead`, then the daemon's text verbatim, then what to do.
pub(crate) fn refusal_body(lang: Lang, lead: &str, daemon_message: &str) -> String {
    match lang {
        Lang::En => format!(
            "{lead}\n\nDaemon reply:\n{daemon_message}\n\nFix the command declaration that caused it, then rebuild."
        ),
        Lang::Ko => format!(
            "{lead}\n\n데몬 답:\n{daemon_message}\n\n원인이 된 명령 선언을 고친 뒤 다시 빌드하세요." // hangul-ok: the Korean UI table
        ),
    }
}

pub(crate) const fn ui_failed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Engram — Window could not open",
        Lang::Ko => "Engram — 창을 열 수 없음", // hangul-ok: the Korean UI table
    }
}

/// The restart box after the UI build failed — the English sentence is also the error an LLM show gets in that state.
// ADR-0443 decision 8
pub(crate) const fn ui_failed_body(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "The Engram window could not be opened in this session. Restart Engram.",
        Lang::Ko => "이번 세션에서는 Engram 창을 열 수 없습니다. Engram을 다시 시작하세요.", // hangul-ok: the Korean UI table
    }
}

/// The OS title of an agent's block window — "Launch blocked - <agent> - Engram" (PRD SD42: the content first, the app name
/// last). Built once, when the window opens.
pub(crate) fn launch_blocked_title(lang: Lang, agent: &str) -> String {
    let content = match lang {
        Lang::En => "Launch blocked",
        Lang::Ko => "실행 막힘",
    };
    format!("{content} - {agent} - Engram")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabWord {
    EmptySlot,
    AgentUnknown,
    AgentTree,
    Usage,
    ReferenceGraph,
    /// The settings slot, whatever tab it shows (ADR-0462).
    Settings,
    /// A library slot — the tab name adds its number ("Library 1").
    Library,
    /// An agent preset slot — the tab name adds the agent ("Presets - <agent>", PRD SD42: content first).
    Presets,
    /// A slot holding content this build does not know — not a `SlotContent` variant (the in-memory content is `Empty`, the
    /// raw value sits in a side table).
    Foreign,
}

impl TabWord {
    // Add a new variant here too — a word missing from this list passes `tab_name::is_word` and is seeded as an agent name.
    pub const ALL: [TabWord; 9] = [
        TabWord::EmptySlot,
        TabWord::AgentUnknown,
        TabWord::AgentTree,
        TabWord::Usage,
        TabWord::ReferenceGraph,
        TabWord::Settings,
        TabWord::Library,
        TabWord::Presets,
        TabWord::Foreign,
    ];
}

/// The text of `word` — the `Foreign` word equals `slot.foreignContent` of the frontend table of the same language.
// ADR-0301 — tab names and OS titles (user decision T2 for the Korean words)
pub const fn tab_word(lang: Lang, word: TabWord) -> &'static str {
    match (lang, word) {
        (Lang::En, TabWord::EmptySlot) => "Empty slot",
        (Lang::En, TabWord::AgentUnknown) => "Agent",
        (Lang::En, TabWord::AgentTree) => "Agent tree",
        (Lang::En, TabWord::Usage) => "Usage",
        (Lang::En, TabWord::ReferenceGraph) => "Reference graph",
        (Lang::En, TabWord::Settings) => "Settings",
        (Lang::En, TabWord::Library) => "Library",
        (Lang::En, TabWord::Presets) => "Presets",
        (Lang::En, TabWord::Foreign) => "Unknown content",
        (Lang::Ko, TabWord::EmptySlot) => "빈 칸",
        (Lang::Ko, TabWord::AgentUnknown) => "에이전트",
        (Lang::Ko, TabWord::AgentTree) => "에이전트 트리",
        (Lang::Ko, TabWord::Usage) => "사용량",
        (Lang::Ko, TabWord::ReferenceGraph) => "참조 그래프",
        (Lang::Ko, TabWord::Settings) => "설정",
        (Lang::Ko, TabWord::Library) => "라이브러리",
        (Lang::Ko, TabWord::Presets) => "프리셋",
        (Lang::Ko, TabWord::Foreign) => "알 수 없는 내용",
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::HashSet;

    pub(crate) fn assert_distinct_and_filled(texts: &[&str], what: &str) {
        assert!(
            texts.iter().all(|t| !t.trim().is_empty()),
            "{what}: {texts:?}"
        );
        let unique: HashSet<&&str> = texts.iter().collect();
        assert_eq!(unique.len(), texts.len(), "{what}: {texts:?}");
    }

    #[test]
    fn lang_codes_round_trip_and_nothing_else_parses() {
        for lang in Lang::ALL {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        for other in ["", "EN", "Ko", "fr", " en", "en-US"] {
            assert_eq!(Lang::from_code(other), None, "{other:?}");
        }
        assert_eq!(Lang::default(), Lang::En);
    }

    #[test]
    fn every_refusal_text_exists_in_both_languages() {
        for lang in Lang::ALL {
            let leads = [
                refusal_lead(lang, RefusalSite::Register),
                refusal_lead(lang, RefusalSite::Update),
            ];
            assert_distinct_and_filled(&leads, &format!("{lang:?} refusal leads"));
            assert!(!refusal_title(lang).trim().is_empty());
            let body = refusal_body(lang, "LEAD", "DAEMON");
            assert!(body.starts_with("LEAD\n\n"), "{lang:?}: {body}");
            assert!(body.contains(":\nDAEMON\n\n"), "{lang:?}: {body}");
        }
        assert_ne!(refusal_title(Lang::En), refusal_title(Lang::Ko));
    }

    #[test]
    fn the_ui_restart_box_exists_in_both_languages() {
        for lang in Lang::ALL {
            assert_distinct_and_filled(
                &[ui_failed_title(lang), ui_failed_body(lang)],
                &format!("{lang:?} restart box"),
            );
        }
        assert_ne!(ui_failed_title(Lang::En), ui_failed_title(Lang::Ko));
        assert_ne!(ui_failed_body(Lang::En), ui_failed_body(Lang::Ko));
        assert_eq!(
            ui_failed_body(Lang::En),
            "The Engram window could not be opened in this session. Restart Engram."
        );
    }

    #[test]
    fn every_tab_word_exists_in_both_languages_and_the_languages_do_not_share_a_word() {
        let mut all = Vec::new();
        for lang in Lang::ALL {
            let words: Vec<&str> = TabWord::ALL.iter().map(|&w| tab_word(lang, w)).collect();
            assert_distinct_and_filled(&words, &format!("{lang:?} tab words"));
            all.extend(words);
        }
        assert_distinct_and_filled(&all, "both languages");
    }

    // PRD SD42: content first, the agent next, the app name last — in both languages.
    #[test]
    fn the_block_window_title_reads_content_agent_then_app() {
        assert_eq!(
            launch_blocked_title(Lang::En, "reviewer"),
            "Launch blocked - reviewer - Engram"
        );
        let ko = launch_blocked_title(Lang::Ko, "reviewer");
        assert!(ko.ends_with(" - reviewer - Engram"), "{ko}");
        assert_ne!(ko, launch_blocked_title(Lang::En, "reviewer"));
    }
}
