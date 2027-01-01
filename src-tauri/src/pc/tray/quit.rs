//! Quit with a confirmation — unless `app.quit` is in `confirm.hidden`, the tray's Quit opens a confirmation that the daemon
//! and every agent and terminal it runs stop too, with a "Don't ask again" check. The dialog runs on a thread of its own, never the main thread
//! (ADR-0281); a second Quit click while it is open is ignored. Confirm → if checked, `app.quit` is added to `confirm.hidden` (a
//! failed write is logged and does not stop the quit) → [`app_exit::quit_app`] on the main thread. Cancel → nothing; the
//! check is not saved. With `app.quit` hidden, Quit runs at once.
//! Reached only from the tray menu — Quit stays off the LLM surface (ADR-0451); the hidden set is reachable through `settings.*`.
//! A quit that [`app_exit::quit_app`] holds for preset drafts (unwritten, or saves still out) keeps [`ASKING`] set
//! ([`app_exit::hold`]) until the hold ends and the quit runs again; [Cancel] in the main window clears it ([`app_exit::rearm`]), so
//! the next Quit asks again. While main asks about those drafts, a Quit click brings main forward: the person may have hidden it.
// ADR-0456 decisions 1–4 · T-234, ADR-0513
// ADR-0338 decision 10

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use engram_dashboard_platform::dialog::{self, ConfirmAnswer, ConfirmTexts};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

use crate::pc::app_exit::{self, ASKING};
use crate::pc::commands::quit_drafts;
use crate::pc::ui_text::{self, QuitConfirmText};
use crate::settings::{hide_confirm_and_notify, SettingsService, CONFIRM_HIDDEN, QUIT_CONFIRM_ID};
use crate::theme::EffectiveThemes;

/// What a Quit click does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuitClick {
    /// Quit's confirmation is hidden — quit at once.
    Now,
    /// Open the confirmation; `asking` is now set.
    Ask,
    /// The confirmation is already open, or the quit is under way or waits unasked for draft saves.
    Ignored,
    /// The quit is held and main asks about its drafts — bring that question forward.
    ShowDraftQuestion,
}

// The open dialog is checked before the hidden set: an `app.quit` hidden while it is open must not let a second click quit past
//   it.
pub(crate) fn quit_click(confirm_quit: bool, asking: &AtomicBool) -> QuitClick {
    if asking.load(Ordering::Acquire) {
        QuitClick::Ignored
    } else if !confirm_quit {
        QuitClick::Now
    } else if asking.swap(true, Ordering::AcqRel) {
        QuitClick::Ignored
    } else {
        QuitClick::Ask
    }
}

/// [`quit_click`] with this app's settings — no settings service = ask. `draft_question_up` = main asks about a held quit's drafts
///   ([`quit_drafts::quit_question_up`]); a click that would be ignored then shows that question.
pub(crate) fn quit_click_for(
    settings: Option<&SettingsService>,
    draft_question_up: bool,
    asking: &AtomicBool,
) -> QuitClick {
    match quit_click(settings.is_none_or(SettingsService::confirms_quit), asking) {
        QuitClick::Ignored if draft_question_up => QuitClick::ShowDraftQuestion,
        click => click,
    }
}

/// What the confirmation needs from the outside — ADR-0012 seam (production = [`TauriQuitPorts`], tests = a fake).
pub(crate) trait QuitPorts {
    /// The confirmation with the check — `Unsupported` when this process has no such dialog.
    fn ask(&self) -> io::Result<ConfirmAnswer>;
    /// The fallback: a plain OK/Cancel box, no check — `true` = confirmed.
    fn ask_plain(&self) -> bool;
    /// Adds `app.quit` to `confirm.hidden`.
    fn stop_asking(&self) -> Result<(), String>;
    /// Hands the quit to the main thread.
    fn quit(&self) -> Result<(), String>;
}

/// Runs the confirmation and, when confirmed, the quit — on the confirmation's own thread. `true` = the quit was handed over;
///   every other outcome clears `asking` so the next click asks again (after a hand-over it stays set: clicks during the quit are
///   ignored).
pub(crate) fn ask_then_quit(ports: &dyn QuitPorts, asking: &AtomicBool) -> bool {
    let quitting = confirm_and_quit(ports);
    if !quitting {
        asking.store(false, Ordering::Release);
    }
    quitting
}

fn confirm_and_quit(ports: &dyn QuitPorts) -> bool {
    let answer = match ports.ask() {
        Ok(answer) => answer,
        Err(e) => {
            if e.kind() == io::ErrorKind::Unsupported {
                tracing::info!("[tray] quit confirmation: no task dialog; plain box");
            } else {
                tracing::warn!("[tray] quit confirmation failed to open; plain box: {e}");
            }
            ConfirmAnswer {
                confirmed: ports.ask_plain(),
                checked: false,
            }
        }
    };
    if !answer.confirmed {
        tracing::info!("[tray] quit cancelled");
        return false;
    }
    if answer.checked {
        if let Err(e) = ports.stop_asking() {
            tracing::warn!(
                "[tray] adding {QUIT_CONFIRM_ID} to {CONFIRM_HIDDEN} failed; quitting anyway: {e}"
            );
        }
    }
    match ports.quit() {
        Ok(()) => true,
        Err(e) => {
            tracing::error!("[tray] quit_app could not reach the main thread; not quitting: {e}");
            false
        }
    }
}

/// The tray's Quit item — on the main thread.
pub(crate) fn quit_clicked(app: &AppHandle) {
    let settings = app.try_state::<Arc<SettingsService>>();
    let click = quit_click_for(
        settings.as_ref().map(|s| s.inner().as_ref()),
        quit_drafts::quit_question_up(app),
        &ASKING,
    );
    match click {
        QuitClick::Now => app_exit::quit_app(app),
        QuitClick::Ignored => {
            tracing::info!("[tray] quit already asked or under way; click ignored")
        }
        QuitClick::ShowDraftQuestion => {
            tracing::info!("[tray] quit held for drafts; its question shown again");
            quit_drafts::show_quit_question(app);
        }
        QuitClick::Ask => {
            let ports = TauriQuitPorts {
                app: app.clone(),
                text: ui_text::quit_confirm_text(crate::ui_language::current(app)),
            };
            let spawned = std::thread::Builder::new()
                .name("quit-confirm".into())
                .spawn(move || {
                    ask_then_quit(&ports, &ASKING);
                });
            if let Err(e) = spawned {
                ASKING.store(false, Ordering::Release);
                tracing::error!("[tray] quit-confirm thread spawn failed; not quitting: {e}");
            }
        }
    }
}

struct TauriQuitPorts {
    app: AppHandle,
    text: QuitConfirmText,
}

impl QuitPorts for TauriQuitPorts {
    fn ask(&self) -> io::Result<ConfirmAnswer> {
        let t = &self.text;
        dialog::confirm_with_opt_out(&ConfirmTexts {
            title: t.title,
            heading: t.heading,
            body: t.body,
            confirm: t.confirm,
            cancel: t.cancel,
            check: t.check,
        })
    }

    // `blocking_show` is fine here: this is the confirmation's own thread; the plugin hands the box to the main thread and waits.
    fn ask_plain(&self) -> bool {
        let t = &self.text;
        self.app
            .dialog()
            .message(format!("{}\n\n{}", t.heading, t.body))
            .title(t.title)
            .buttons(MessageDialogButtons::OkCancelCustom(
                t.confirm.to_owned(),
                t.cancel.to_owned(),
            ))
            .blocking_show()
    }

    fn stop_asking(&self) -> Result<(), String> {
        let (Some(settings), Some(themes)) = (
            self.app.try_state::<Arc<SettingsService>>(),
            self.app.try_state::<Arc<EffectiveThemes>>(),
        ) else {
            return Err("no settings service or theme state".to_owned());
        };
        let events = crate::commands::settings::TauriSettingsEvents::new(
            self.app.clone(),
            crate::commands::settings::theme_control(self.app.clone(), themes.inner().clone()),
        );
        hide_confirm_and_notify(&settings, &events, QUIT_CONFIRM_ID)
            .map(drop)
            .map_err(|e| e.to_string())
    }

    fn quit(&self) -> Result<(), String> {
        let app = self.app.clone();
        self.app
            .run_on_main_thread(move || app_exit::quit_app(&app))
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::pc::app_exit::{hold_flag, rearm_flag};

    struct FakePorts {
        answer: Result<ConfirmAnswer, io::ErrorKind>,
        plain: bool,
        write_fails: bool,
        quit_fails: bool,
        calls: RefCell<Vec<&'static str>>,
    }

    impl FakePorts {
        fn answering(confirmed: bool, checked: bool) -> Self {
            Self {
                answer: Ok(ConfirmAnswer { confirmed, checked }),
                plain: false,
                write_fails: false,
                quit_fails: false,
                calls: RefCell::new(Vec::new()),
            }
        }

        fn unsupported(plain: bool) -> Self {
            Self {
                answer: Err(io::ErrorKind::Unsupported),
                plain,
                ..Self::answering(false, false)
            }
        }

        fn calls(&self) -> Vec<&'static str> {
            self.calls.borrow().clone()
        }
    }

    impl QuitPorts for FakePorts {
        fn ask(&self) -> io::Result<ConfirmAnswer> {
            self.calls.borrow_mut().push("ask");
            self.answer.map_err(io::Error::from)
        }

        fn ask_plain(&self) -> bool {
            self.calls.borrow_mut().push("ask_plain");
            self.plain
        }

        fn stop_asking(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("stop_asking");
            if self.write_fails {
                return Err("disk full".to_owned());
            }
            Ok(())
        }

        fn quit(&self) -> Result<(), String> {
            self.calls.borrow_mut().push("quit");
            if self.quit_fails {
                return Err("event loop gone".to_owned());
            }
            Ok(())
        }
    }

    // T-234, ADR-0513: the tray's own decision reads `confirm.hidden` through the settings service, and its reset brings the
    //   dialog back.
    #[test]
    fn a_quit_click_follows_the_hidden_set_and_its_reset() {
        let dir = std::env::temp_dir().join(format!(
            "engram-quit-click-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let settings = SettingsService::load_from_dir(&dir);
        settings.enable_writes();
        let decide = |settings| quit_click_for(settings, false, &AtomicBool::new(false));

        assert_eq!(decide(Some(&settings)), QuitClick::Ask, "asks by default");
        settings.set(CONFIRM_HIDDEN, QUIT_CONFIRM_ID).unwrap();
        assert_eq!(decide(Some(&settings)), QuitClick::Now);
        settings.reset(CONFIRM_HIDDEN).unwrap();
        assert_eq!(decide(Some(&settings)), QuitClick::Ask);
        assert_eq!(decide(None), QuitClick::Ask, "no settings service = ask");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn with_quit_hidden_quit_runs_at_once_without_a_dialog() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(false, &asking), QuitClick::Now);
        assert!(!asking.load(Ordering::Acquire), "no dialog is marked open");
    }

    #[test]
    fn a_second_click_while_the_dialog_is_open_is_ignored() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
        assert_eq!(quit_click(true, &asking), QuitClick::Ignored);
        asking.store(false, Ordering::Release);
        assert_eq!(
            quit_click(true, &asking),
            QuitClick::Ask,
            "asks again once it closed"
        );
    }

    #[test]
    fn a_click_while_the_dialog_is_open_is_ignored_even_after_quit_was_hidden() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
        assert_eq!(
            quit_click(false, &asking),
            QuitClick::Ignored,
            "\"Don't ask again\" written elsewhere must not quit past the open dialog"
        );
    }

    #[test]
    fn cancel_clears_the_open_mark_so_a_later_click_asks_again() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
        assert!(!ask_then_quit(&FakePorts::answering(false, false), &asking));
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
    }

    #[test]
    fn a_quit_that_cannot_reach_the_main_thread_clears_the_open_mark() {
        let asking = AtomicBool::new(true);
        let ports = FakePorts {
            quit_fails: true,
            ..FakePorts::answering(true, false)
        };
        assert!(!ask_then_quit(&ports, &asking));
        assert!(!asking.load(Ordering::Acquire));
    }

    #[test]
    fn a_handed_over_quit_keeps_further_clicks_ignored() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
        assert!(ask_then_quit(&FakePorts::answering(true, false), &asking));
        assert_eq!(quit_click(true, &asking), QuitClick::Ignored);
        assert_eq!(quit_click(false, &asking), QuitClick::Ignored);
    }

    // ADR-0338 decision 10: a quit held for drafts ignores clicks; its [Cancel] makes the next Quit ask again.
    #[test]
    fn a_held_quit_cancelled_asks_again_on_the_next_quit() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
        assert!(ask_then_quit(&FakePorts::answering(true, false), &asking));
        hold_flag(&asking);
        assert_eq!(quit_click(true, &asking), QuitClick::Ignored, "held");
        rearm_flag(&asking);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);

        // With the confirmation hidden the click quits at once; the hold still ignores clicks until [Cancel].
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click(false, &asking), QuitClick::Now);
        hold_flag(&asking);
        assert_eq!(quit_click(false, &asking), QuitClick::Ignored, "held");
        rearm_flag(&asking);
        assert_eq!(quit_click(true, &asking), QuitClick::Ask);
    }

    // The person may have hidden main with the question up; a click ignored for any other reason shows nothing.
    #[test]
    fn a_click_while_main_asks_about_the_drafts_shows_that_question_again() {
        let asking = AtomicBool::new(false);
        assert_eq!(quit_click_for(None, false, &asking), QuitClick::Ask);
        assert_eq!(
            quit_click_for(None, false, &asking),
            QuitClick::Ignored,
            "the confirmation is open"
        );
        assert!(ask_then_quit(&FakePorts::answering(true, false), &asking));
        hold_flag(&asking);
        assert_eq!(
            quit_click_for(None, false, &asking),
            QuitClick::Ignored,
            "held for saves in flight, nothing asked"
        );
        for _ in 0..2 {
            assert_eq!(
                quit_click_for(None, true, &asking),
                QuitClick::ShowDraftQuestion
            );
        }
        assert!(asking.load(Ordering::Acquire), "the quit stays held");
        rearm_flag(&asking);
        assert_eq!(quit_click_for(None, false, &asking), QuitClick::Ask);
    }

    #[test]
    fn confirm_quits_without_saving_the_unchecked_choice() {
        let ports = FakePorts::answering(true, false);
        assert!(ask_then_quit(&ports, &AtomicBool::new(true)));
        assert_eq!(ports.calls(), ["ask", "quit"]);
    }

    #[test]
    fn confirm_with_the_check_saves_it_before_the_quit() {
        let ports = FakePorts::answering(true, true);
        assert!(ask_then_quit(&ports, &AtomicBool::new(true)));
        assert_eq!(ports.calls(), ["ask", "stop_asking", "quit"]);
    }

    #[test]
    fn a_failed_save_does_not_stop_the_quit() {
        let ports = FakePorts {
            write_fails: true,
            ..FakePorts::answering(true, true)
        };
        assert!(ask_then_quit(&ports, &AtomicBool::new(true)));
        assert_eq!(ports.calls(), ["ask", "stop_asking", "quit"]);
    }

    #[test]
    fn cancel_does_nothing_and_does_not_save_the_check() {
        let ports = FakePorts::answering(false, true);
        assert!(!ask_then_quit(&ports, &AtomicBool::new(true)));
        assert_eq!(ports.calls(), ["ask"]);
    }

    #[test]
    fn without_the_task_dialog_a_plain_box_asks_and_saves_nothing() {
        let confirmed = FakePorts::unsupported(true);
        assert!(ask_then_quit(&confirmed, &AtomicBool::new(true)));
        assert_eq!(confirmed.calls(), ["ask", "ask_plain", "quit"]);

        let cancelled = FakePorts::unsupported(false);
        assert!(!ask_then_quit(&cancelled, &AtomicBool::new(true)));
        assert_eq!(cancelled.calls(), ["ask", "ask_plain"]);
    }

    #[test]
    fn a_dialog_that_fails_to_open_also_falls_back_to_the_plain_box() {
        let ports = FakePorts {
            answer: Err(io::ErrorKind::Other),
            plain: true,
            ..FakePorts::answering(false, false)
        };
        assert!(ask_then_quit(&ports, &AtomicBool::new(true)));
        assert_eq!(ports.calls(), ["ask", "ask_plain", "quit"]);
    }
}
