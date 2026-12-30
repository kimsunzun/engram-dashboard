//! The PC's shell-made UI text in both UI languages — tray menu labels and the tray's failure boxes, 「Start at sign-in」 failures, the first-hide notice, the titles of the UI restart box and of the launch-block window, and the Quit confirmation. The rules are `crate::ui_text`'s: pure, and every function takes the [`Lang`] explicitly.
// ADR-0372 — the shell keeps its own small en/ko table
// ADR-0373 — no process-global language

use engram_dashboard_platform::tray::IconClick;

use crate::pc::tray::core::{DaemonItem, MenuAction, MenuView, UiView};
use crate::ui_text::Lang;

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

/// The title of the restart box after the UI build failed; its body is `crate::ui_text::ui_failed_body`.
// ADR-0443 decision 8
pub(crate) const fn ui_failed_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Engram — Window could not open",
        Lang::Ko => "Engram — 창을 열 수 없음", // hangul-ok: the Korean UI table
    }
}

/// The OS title of an agent's block window — "Launch blocked - <agent> - Engram" (PRD SD42: the content first, the app name
/// last). Set at the build and again after a language change or a rename (`LightWindows::retitle_all`).
pub(crate) fn launch_blocked_title(lang: Lang, agent: &str) -> String {
    let content = match lang {
        Lang::En => "Launch blocked",
        Lang::Ko => "실행 막힘",
    };
    format!("{content} - {agent} - Engram")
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_text::tests::assert_distinct_and_filled;
    use crate::ui_text::ui_failed_body;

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
}
