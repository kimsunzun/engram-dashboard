//! What the phone's invokes answer, apart from Tauri (`invokes.rs`).

use engram_dashboard_command::{CommandError, ErrorCode};

use crate::commands::daemon_link::DaemonStatusDto;
use crate::daemon_client::{ConnectionState, DaemonClient};
use crate::layout::apply::ShowSlotError;
use crate::tab_drop::plan::{InputNow, TopAt};
use crate::window_facts::{CaptionChrome, WindowFrame, WindowRole, WindowRoleReply, NO_INSETS};

use super::link::PhoneLink;

pub(super) fn status_of(state: ConnectionState) -> DaemonStatusDto {
    DaemonStatusDto {
        alive: state == ConnectionState::Connected,
        pid: None,
        port: None,
    }
}

/// `daemon_start`: a person asks the PC now — the band's button, `connection.reconnect`, the page's console. One new ask and its own answer, where an ordinary attach (`daemon_ensure`)
/// would only repeat the refusal the phone stands at; an endpoint that failed is made again first. Nothing is asked when the link is up (`Ok`, as for the `daemon_connect` the page sends after a
/// good answer) or no PC is stored (`Err` says so).
// ADR-0346 · ADR-0554
pub(super) async fn ask_the_pc(link: &PhoneLink, client: &DaemonClient) -> Result<(), String> {
    link.retry_failed_endpoint();
    client.connect().await.map_err(|e| e.to_string())
}

/// `show_agent_presets`: no place for the slot is `CONFLICT` and a shown slot not brought forward `INTERNAL`, as on the bus (`crate::bus`), with the
/// service's own words.
pub(super) fn presets_refused(error: ShowSlotError) -> CommandError {
    match error {
        ShowSlotError::NotRaised(text) => CommandError::internal(text),
        refused @ (ShowSlotError::Target(_) | ShowSlotError::View(_)) => {
            CommandError::of(ErrorCode::Conflict, refused.to_string())
        }
    }
}

pub(super) const ROLE: WindowRoleReply = WindowRoleReply {
    role: WindowRole::Model,
    generation: None,
};

/// The page asks as it loads, which it does on screen: `focused` is true and no `window:frame` follows.
pub(super) const FRAME: WindowFrame = WindowFrame {
    restored: None,
    maximized: false,
    fullscreen: false,
    insets: NO_INSETS,
    focused: true,
    caption: CaptionChrome {
        buttons: false,
        leading_inset: 0.0,
        snap_overlay: false,
    },
    zoom: 1.0,
};

/// Plants `data-device="phone"` on `<html>` before the page's own scripts run — for what the page cannot measure: that it cannot open a window and has invokes only a phone has. Same form as the theme's start script (`webview_env`).
// ADR-0551
pub(super) const DEVICE_SCRIPT: &str = "(function(){\
     var r=document.documentElement;if(r){r.dataset.device='phone';return;}\
     new MutationObserver(function(_,o){var e=document.documentElement;if(e){e.dataset.device='phone';o.disconnect();}})\
     .observe(document,{childList:true});})();";

/// No cursor and no key to read: a drop onto the tab bar or a split applies, and every form of "a new window" ends without one (`tab_drop::plan::decide`).
pub(super) const NO_POINTER: InputNow = InputNow {
    cursor: None,
    primary_down: false,
    escape_down: false,
    top: TopAt::Unknown,
    scale: 1.0,
};

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::layout::apply::TargetError;
    use crate::tab_drop::plan::{decide, Decision};
    use crate::tab_drop::wire::{EndEffect, NewWindowBy};

    #[test]
    fn a_refused_preset_slot_keeps_the_services_words() {
        // As `apply::open_agent_presets` refuses with no empty slot in the visible tab.
        let full = TargetError::Apply("no empty slot in this tab".into());
        let refused = presets_refused(full.into());
        assert_eq!(refused.code(), ErrorCode::Conflict);
        assert_eq!(refused.message(), "no empty slot in this tab");

        let refused = presets_refused(ShowSlotError::NotRaised("no window".into()));
        assert_eq!(refused.code(), ErrorCode::Internal);
        assert_eq!(refused.message(), "no window");
    }

    // The words the page reads (`src/api/daemonControl.ts`, `spareMode.ts`, the title row).
    #[test]
    fn the_page_reads_a_tab_window_without_caption_buttons_and_no_daemon() {
        assert_eq!(
            serde_json::to_value(ROLE).unwrap(),
            json!({ "role": "model", "generation": null })
        );
        let frame = serde_json::to_value(FRAME).unwrap();
        assert_eq!(frame["caption"]["buttons"], json!(false));
        assert_eq!(frame["maximized"], json!(false));
        assert_eq!(
            serde_json::to_value(status_of(ConnectionState::Down)).unwrap(),
            json!({ "alive": false, "pid": null, "port": null })
        );
    }

    // The other end is `src/device/phone.ts`.
    #[test]
    fn the_device_script_plants_the_word_the_page_reads() {
        assert_eq!(
            DEVICE_SCRIPT.matches(".dataset.device='phone';").count(),
            2,
            "both when the root element exists and when it attaches"
        );
        assert!(include_str!("../../../src/device/phone.ts")
            .contains("document.documentElement.dataset.device === 'phone'"));
    }

    #[test]
    fn no_drop_places_a_new_window() {
        for by in [
            NewWindowBy::Drop,
            NewWindowBy::DragEnd {
                effect: EndEffect::None,
            },
            NewWindowBy::DragEnd {
                effect: EndEffect::Move,
            },
        ] {
            assert!(
                !matches!(decide(&by, &NO_POINTER), Decision::Place(_)),
                "{by:?}"
            );
        }
    }

    #[test]
    fn only_a_connected_link_reads_as_a_live_daemon() {
        for (state, alive) in [
            (ConnectionState::Connected, true),
            (ConnectionState::Reconnecting, false),
            (ConnectionState::Down, false),
        ] {
            assert_eq!(status_of(state).alive, alive, "{state:?}");
        }
    }
}
