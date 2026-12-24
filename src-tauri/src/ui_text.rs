//! Shell-made UI text in both UI languages — tray menu labels and the tray's failure boxes, the first-hide notice and the Quit confirmation, the command-refusal box, the UI restart box, and the words of automatic tab names. Pure: every function takes the [`Lang`] explicitly; nothing here knows Tauri.
//! There is no process-global language: the layout's language is a `ViewManager` field (changed under the layout lock, bumping the version when an automatic tab name changes), and the tray and the refusal box read the effective `ui.language` setting when needed. A global would make parallel tests share one language and let a late settings hook apply an older value last.
//! The frontend has its own tables (`src/i18n/en.ts` · `ko.ts`) — the shell does not read them; the one word pinned equal on both sides is the `Foreign` tab-name word, by `layout::tab_name`'s test against `slot.foreignContent`.
//! The daemon keeps a third en/ko table, for the native approval dialogs it shows (`crates/engram-dashboard-daemon/src/link/peer/approvals/text.rs`;
//! the "N more waiting" line in its `ask_user.rs`). It never reads the shell's settings: the shell sends `AgentCommand::SetUiLanguage` on every
//! connection it opens and on each change (`daemon_client/connection.rs` `set_ui_language`).
// ADR-0372 — the shell keeps its own small en/ko table
// ADR-0373 — no process-global language

use engram_dashboard_platform::tray::IconClick;

use crate::daemon_client::refusal::RefusalSite;
use crate::settings::{SettingsService, UI_LANGUAGE};
use crate::tray::core::{DaemonItem, MenuAction, MenuView, UiView};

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

/// The tray menu label of `action` — `view` is read only for the two items whose label follows a state: the daemon item
///   ([`daemon_label`]) and the window item ([`window_label`]).
// ADR-0444 decision 1 · ADR-0460 decision 6
pub(crate) const fn tray_label(lang: Lang, action: MenuAction, view: MenuView) -> &'static str {
    match (lang, action) {
        (_, MenuAction::ToggleDaemon) => daemon_label(lang, view.daemon),
        (_, MenuAction::ToggleMainWindow) => window_label(lang, matches!(view.ui, UiView::Shown)),
        (Lang::En, MenuAction::CloseWindows) => "Close windows",
        (Lang::En, MenuAction::ToggleAutostart) => "Start at sign-in",
        (Lang::En, MenuAction::ToggleStartOnLaunch) => "Start daemon on launch",
        (Lang::En, MenuAction::QuitApp) => "Quit",
        (Lang::Ko, MenuAction::CloseWindows) => "창 닫기",
        (Lang::Ko, MenuAction::ToggleAutostart) => "로그인 시 시작",
        (Lang::Ko, MenuAction::ToggleStartOnLaunch) => "시작 시 데몬 켜기",
        (Lang::Ko, MenuAction::QuitApp) => "종료",
    }
}

/// The window item's label — `hides` = main is shown, so a click hides it.
pub(crate) const fn window_label(lang: Lang, hides: bool) -> &'static str {
    match (lang, hides) {
        (Lang::En, true) => "Hide main window",
        (Lang::En, false) => "Open main window",
        (Lang::Ko, true) => "메인 창 숨기기",
        (Lang::Ko, false) => "메인 창 열기",
    }
}

pub(crate) const fn daemon_label(lang: Lang, item: DaemonItem) -> &'static str {
    match (lang, item) {
        (Lang::En, DaemonItem::Start) => "Start daemon",
        (Lang::En, DaemonItem::Starting) => "Starting daemon…",
        (Lang::En, DaemonItem::Stop) => "Stop daemon",
        (Lang::En, DaemonItem::Stopping) => "Stopping daemon…",
        (Lang::Ko, DaemonItem::Start) => "데몬 켜기",
        (Lang::Ko, DaemonItem::Starting) => "데몬 켜는 중…",
        (Lang::Ko, DaemonItem::Stop) => "데몬 끄기",
        (Lang::Ko, DaemonItem::Stopping) => "데몬 끄는 중…",
    }
}

pub(crate) const fn start_failed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Engram — Daemon could not start",
        Lang::Ko => "Engram — 데몬을 켤 수 없음",
    }
}

/// The body of the tray Start failure box — `cause` is the start's error text, untranslated like band ①'s cause (ADR-0134 decision 4).
pub(crate) fn start_failed_body(lang: Lang, cause: &str) -> String {
    match lang {
        Lang::En => format!("The daemon could not be started.\n\nCause:\n{cause}"),
        Lang::Ko => format!("데몬을 켜지 못했습니다.\n\n원인:\n{cause}"), // hangul-ok: the Korean UI table
    }
}

pub(crate) const fn setting_failed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Engram — Setting not changed",
        Lang::Ko => "Engram — 설정을 바꾸지 못함",
    }
}

/// The body of a tray check item's write failure box — `item` = the item's label, `cause` = the write's error text.
pub(crate) fn setting_failed_body(lang: Lang, item: &str, cause: &str) -> String {
    match lang {
        Lang::En => format!("\"{item}\" could not be changed.\n\nCause:\n{cause}"),
        Lang::Ko => format!("「{item}」 설정을 바꾸지 못했습니다.\n\n원인:\n{cause}"), // hangul-ok: the Korean UI table
    }
}

/// Why a 「Start at sign-in」 write did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SignInFailure {
    /// Another install held the shared lock — nothing was written.
    Busy,
    /// Windows refused a write.
    NotSaved,
}

impl SignInFailure {
    #[cfg(test)]
    pub(crate) const ALL: [SignInFailure; 2] = [SignInFailure::Busy, SignInFailure::NotSaved];
}

// Bound to a name so the string and its marker stay on one line under rustfmt.
const KO_SIGN_IN_BUSY: &str =
    "로그인 시 시작 설정을 바꾸지 못했습니다. 잠시 뒤 다시 시도해 주세요."; // hangul-ok: the Korean UI table

/// The cause line of a 「Start at sign-in」 write failure — the tray box's cause and the invoke error. No detail (the log has it).
pub(crate) const fn sign_in_failed(lang: Lang, failure: SignInFailure) -> &'static str {
    match (lang, failure) {
        (Lang::En, SignInFailure::Busy) => {
            "Couldn't change the sign-in start setting. Try again in a moment."
        }
        (Lang::En, SignInFailure::NotSaved) => "Windows did not save the sign-in start setting.",
        (Lang::Ko, SignInFailure::Busy) => KO_SIGN_IN_BUSY,
        (Lang::Ko, SignInFailure::NotSaved) => {
            "Windows가 로그인 시 시작 설정을 저장하지 않았습니다." // hangul-ok: the Korean UI table
        }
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

/// The title of the first-hide notice — the product name, the same in both languages.
// ADR-0456 decision 7
pub(crate) const TRAY_HIDE_NOTICE_TITLE: &str = "Engram";

/// The body of the first-hide notice (shown once per data folder, after the first hide a person started). It says to click the
///   icon only where a click opens the window; elsewhere it names the menu items as [`window_label`] and [`tray_label`] do.
// ADR-0456 decision 7 · ADR-0541
pub(crate) const fn tray_hide_notice_body(lang: Lang, icon_click: IconClick) -> &'static str {
    match (lang, icon_click) {
        (Lang::En, IconClick::LeftOpensWindow) => {
            "Engram is still running in the tray. To open it again, click the tray icon. To quit, right-click the icon and choose Quit."
        }
        (Lang::Ko, IconClick::LeftOpensWindow) => {
            "Engram이 트레이에서 계속 실행 중입니다. 다시 열려면 트레이 아이콘을 클릭하세요. 종료하려면 아이콘을 오른쪽 클릭하고 종료를 선택하세요." // hangul-ok: the Korean UI table
        }
        (Lang::En, IconClick::OpensMenu | IconClick::MenuOnly) => {
            "Engram is still running in the tray. To open it again, choose Open main window from the tray menu. To quit, choose Quit from the same menu."
        }
        (Lang::Ko, IconClick::OpensMenu | IconClick::MenuOnly) => {
            "Engram이 트레이에서 계속 실행 중입니다. 다시 열려면 트레이 메뉴에서 메인 창 열기를 선택하세요. 종료하려면 같은 메뉴에서 종료를 선택하세요." // hangul-ok: the Korean UI table
        }
    }
}

/// The Quit confirmation's texts — `heading` is the dialog's large first line, `check` the opt-out check's label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct QuitConfirmText {
    pub title: &'static str,
    pub heading: &'static str,
    pub body: &'static str,
    pub confirm: &'static str,
    pub cancel: &'static str,
    pub check: &'static str,
}

// ADR-0456 decision 2
// ADR-0471: the title bar is the program name, not the heading again
pub(crate) const fn quit_confirm_text(lang: Lang) -> QuitConfirmText {
    match lang {
        Lang::En => QuitConfirmText {
            title: "Engram",
            heading: "Quit Engram?",
            body: "The daemon and every agent it runs will stop too.",
            confirm: "Quit",
            cancel: "Cancel",
            check: "Don't ask again",
        },
        Lang::Ko => QuitConfirmText {
            title: "Engram",
            heading: "Engram을 종료할까요?", // hangul-ok: the Korean UI table
            body: "데몬과 데몬이 실행 중인 모든 에이전트도 함께 종료됩니다.", // hangul-ok: the Korean UI table
            confirm: "종료",         // hangul-ok: the Korean UI table
            cancel: "취소",          // hangul-ok: the Korean UI table
            check: "다시 묻지 않기", // hangul-ok: the Korean UI table
        },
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
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn assert_distinct_and_filled(texts: &[&str], what: &str) {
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

    fn menu_view(daemon: DaemonItem, ui: UiView) -> MenuView {
        MenuView {
            ui,
            copy_open: false,
            daemon,
            sign_in: false,
            start_on_launch: false,
        }
    }

    // ADR-0444 decision 1 · ADR-0460 decision 6: every item, every daemon state and both window labels have their own label in each
    //   language, and the languages share none.
    #[test]
    fn every_tray_label_exists_in_both_languages() {
        let mut all = Vec::new();
        for lang in Lang::ALL {
            let mut labels: Vec<&str> = MenuAction::ALL
                .iter()
                .filter(|&&a| a != MenuAction::ToggleDaemon && a != MenuAction::ToggleMainWindow)
                .map(|&a| tray_label(lang, a, menu_view(DaemonItem::Start, UiView::Shown)))
                .collect();
            labels.extend(DaemonItem::ALL.iter().map(|&item| daemon_label(lang, item)));
            labels.extend([window_label(lang, true), window_label(lang, false)]);
            for item in DaemonItem::ALL {
                assert_eq!(
                    tray_label(
                        lang,
                        MenuAction::ToggleDaemon,
                        menu_view(item, UiView::Shown)
                    ),
                    daemon_label(lang, item)
                );
            }
            for ui in UiView::ALL {
                assert_eq!(
                    tray_label(
                        lang,
                        MenuAction::ToggleMainWindow,
                        menu_view(DaemonItem::Start, ui)
                    ),
                    window_label(lang, ui == UiView::Shown),
                    "{lang:?} {ui:?}"
                );
            }
            assert_distinct_and_filled(&labels, &format!("{lang:?} tray"));
            all.extend(labels);
        }
        assert_distinct_and_filled(&all, "both languages");
        let any = menu_view(DaemonItem::Start, UiView::Shown);
        assert_eq!(tray_label(Lang::En, MenuAction::QuitApp, any), "Quit");
        assert_eq!(
            tray_label(Lang::Ko, MenuAction::QuitApp, any),
            "종료" // hangul-ok: the Korean UI table
        );
        assert_eq!(
            (
                window_label(Lang::En, true),
                window_label(Lang::En, false),
                tray_label(Lang::En, MenuAction::CloseWindows, any)
            ),
            ("Hide main window", "Open main window", "Close windows")
        );
        assert_eq!(
            (
                window_label(Lang::Ko, true),
                window_label(Lang::Ko, false),
                tray_label(Lang::Ko, MenuAction::CloseWindows, any)
            ),
            ("메인 창 숨기기", "메인 창 열기", "창 닫기") // hangul-ok: the Korean UI table
        );
    }

    #[test]
    fn the_tray_failure_boxes_exist_in_both_languages_and_carry_the_cause() {
        for lang in Lang::ALL {
            assert_distinct_and_filled(
                &[start_failed_title(lang), setting_failed_title(lang)],
                &format!("{lang:?} tray box titles"),
            );
            assert!(start_failed_body(lang, "CAUSE").ends_with("\nCAUSE"));
            let body = setting_failed_body(lang, "ITEM", "CAUSE");
            assert!(body.contains("ITEM") && body.ends_with("\nCAUSE"), "{body}");
        }
        assert_ne!(start_failed_title(Lang::En), start_failed_title(Lang::Ko));
        assert_ne!(
            start_failed_body(Lang::En, "x"),
            start_failed_body(Lang::Ko, "x")
        );
        assert_ne!(
            setting_failed_body(Lang::En, "i", "x"),
            setting_failed_body(Lang::Ko, "i", "x")
        );
    }

    #[test]
    fn every_sign_in_failure_exists_in_both_languages() {
        let mut all = Vec::new();
        for lang in Lang::ALL {
            let lines: Vec<&str> = SignInFailure::ALL
                .iter()
                .map(|&failure| sign_in_failed(lang, failure))
                .collect();
            assert_distinct_and_filled(&lines, &format!("{lang:?} sign-in failures"));
            all.extend(lines);
        }
        assert_distinct_and_filled(&all, "both languages");
        assert!(all.iter().all(|line| !line.contains('(')), "{all:?}");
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
    fn the_first_hide_notice_exists_in_both_languages() {
        let bodies = Lang::ALL.map(|lang| tray_hide_notice_body(lang, IconClick::LeftOpensWindow));
        assert_distinct_and_filled(&bodies, "first-hide notice bodies");
        assert_eq!(
            tray_hide_notice_body(Lang::En, IconClick::LeftOpensWindow),
            "Engram is still running in the tray. To open it again, click the tray icon. To quit, right-click the icon and choose Quit."
        );
        assert_eq!(
            tray_hide_notice_body(Lang::Ko, IconClick::LeftOpensWindow),
            "Engram이 트레이에서 계속 실행 중입니다. 다시 열려면 트레이 아이콘을 클릭하세요. 종료하려면 아이콘을 오른쪽 클릭하고 종료를 선택하세요." // hangul-ok: the Korean UI table
        );
        assert_eq!(TRAY_HIDE_NOTICE_TITLE, "Engram");
    }

    #[test]
    fn the_first_hide_notice_names_the_menu_items_where_a_click_does_not_open_the_window() {
        for icon_click in [IconClick::OpensMenu, IconClick::MenuOnly] {
            assert_eq!(
                tray_hide_notice_body(Lang::En, icon_click),
                "Engram is still running in the tray. To open it again, choose Open main window from the tray menu. To quit, choose Quit from the same menu."
            );
            assert_eq!(
                tray_hide_notice_body(Lang::Ko, icon_click),
                "Engram이 트레이에서 계속 실행 중입니다. 다시 열려면 트레이 메뉴에서 메인 창 열기를 선택하세요. 종료하려면 같은 메뉴에서 종료를 선택하세요." // hangul-ok: the Korean UI table
            );
            for lang in Lang::ALL {
                let body = tray_hide_notice_body(lang, icon_click);
                let quit = tray_label(
                    lang,
                    MenuAction::QuitApp,
                    menu_view(DaemonItem::Start, UiView::Hidden),
                );
                for label in [window_label(lang, false), quit] {
                    assert!(body.contains(label), "{lang:?} {icon_click:?}: {label}");
                }
            }
        }
    }

    #[test]
    fn the_quit_confirmation_exists_in_both_languages() {
        let fields =
            |t: QuitConfirmText| [t.title, t.heading, t.body, t.confirm, t.cancel, t.check];
        let mut all = Vec::new();
        for lang in Lang::ALL {
            let texts = fields(quit_confirm_text(lang));
            assert_distinct_and_filled(&texts, &format!("{lang:?} quit confirmation"));
            // ADR-0471: the title is the untranslated program name, so it stays out of the cross-language set.
            assert_eq!(texts[0], "Engram", "{lang:?} quit confirmation title");
            all.extend(&texts[1..]);
        }
        assert_distinct_and_filled(&all, "both languages");
        let en = quit_confirm_text(Lang::En);
        assert_eq!(
            (en.heading, en.body, en.check),
            (
                "Quit Engram?",
                "The daemon and every agent it runs will stop too.",
                "Don't ask again"
            )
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
