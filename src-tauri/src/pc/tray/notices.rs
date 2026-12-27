//! The first-hide notice — the first time a person hides the windows, one box says the app keeps running in the tray. Once per
//! data folder: the flag lives in `<data>/shell/state/notices.json` (`{ "trayHide": true }`), internal, not a setting.
//! - Only a [`HideOrigin::User`] hide that hid at least one window counts; a command's hide neither shows nor uses it up.
//! - The flag is recorded (memory, then disk) before the box shows, so a crash while it is open never repeats it. A failed disk
//!   write still counts in memory: the notice shows once in this run and may show once more next run.
//! - The file is read once at setup; a missing, unreadable or unusable file reads as "not shown".
// ADR-0456 decisions 5–7

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use engram_dashboard_base::{file, sync};
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::file_hooks::OS_HOOKS;
use crate::layout::window_ctl::HideOrigin;
use crate::pc::ui_text;

const NOTICES_FILE: &str = "notices.json";
/// Far above the real size (≈20 bytes) — a bigger file is not ours.
const MAX_NOTICES_BYTES: u64 = 4096;

/// The notices already shown — ADR-0012 seam (production = [`Notices`], tests = a fake).
pub(crate) trait NoticeFlags {
    fn tray_hide_shown(&self) -> bool;
    /// Records the first-hide notice as shown. `Err` = the record did not reach the disk; this run still reads it as shown.
    fn mark_tray_hide_shown(&self) -> io::Result<()>;
}

/// Whether this hide shows the first-hide notice — `true` has already recorded it.
pub(crate) fn take_first_hide_notice(
    origin: HideOrigin,
    hid_any: bool,
    flags: &dyn NoticeFlags,
) -> bool {
    if origin != HideOrigin::User || !hid_any || flags.tray_hide_shown() {
        return false;
    }
    if let Err(e) = flags.mark_tray_hide_shown() {
        tracing::warn!(
            "[tray] {NOTICES_FILE} write failed; first-hide notice may show again next run: {e}"
        );
    }
    true
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct NoticesFile {
    #[serde(default)]
    tray_hide: bool,
}

/// The production [`NoticeFlags`] — the file's flag, held in memory after [`Notices::load`]. Called on the main thread (every hide
///   runs there), so the one write (≈20 bytes, once per data folder) happens there too.
pub(crate) struct Notices {
    path: PathBuf,
    tray_hide: Mutex<bool>,
}

impl Notices {
    /// Reads `<state_dir>/notices.json`.
    pub(crate) fn load(state_dir: &Path) -> Self {
        let path = state_dir.join(NOTICES_FILE);
        let tray_hide = match file::read_file_capped(&path, MAX_NOTICES_BYTES, OS_HOOKS) {
            Ok(text) => match serde_json::from_str::<NoticesFile>(&text) {
                Ok(read) => read.tray_hide,
                Err(e) => {
                    tracing::warn!("[tray] {NOTICES_FILE} unusable; read as nothing shown: {e}");
                    false
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => {
                tracing::warn!("[tray] {NOTICES_FILE} unreadable; read as nothing shown: {e}");
                false
            }
        };
        Self {
            path,
            tray_hide: Mutex::new(tray_hide),
        }
    }
}

impl NoticeFlags for Notices {
    fn tray_hide_shown(&self) -> bool {
        *sync::lock(&self.tray_hide)
    }

    fn mark_tray_hide_shown(&self) -> io::Result<()> {
        *sync::lock(&self.tray_hide) = true;
        let text = serde_json::to_string_pretty(&NoticesFile { tray_hide: true })
            .map_err(io::Error::other)?;
        file::write_atomic(&self.path, text.as_bytes(), OS_HOOKS)
    }
}

// ADR-0281: `show`, never `blocking_show` — the hide runs on the main thread.
pub(crate) fn show_tray_hide_notice(app: &AppHandle) {
    tracing::info!("[tray] first-hide notice shown");
    let lang = crate::ui_language::current(app);
    app.dialog()
        .message(ui_text::tray_hide_notice_body(
            lang,
            engram_dashboard_platform::tray::icon_click(),
        ))
        .title(ui_text::TRAY_HIDE_NOTICE_TITLE)
        .kind(MessageDialogKind::Info)
        .show(|_| {});
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[derive(Default)]
    struct FakeFlags {
        shown: Cell<bool>,
        marks: Cell<u32>,
        fail_write: bool,
    }

    impl NoticeFlags for FakeFlags {
        fn tray_hide_shown(&self) -> bool {
            self.shown.get()
        }

        fn mark_tray_hide_shown(&self) -> io::Result<()> {
            self.marks.set(self.marks.get() + 1);
            self.shown.set(true);
            if self.fail_write {
                return Err(io::Error::other("disk full"));
            }
            Ok(())
        }
    }

    #[test]
    fn the_first_user_hide_shows_the_notice_once_and_records_it() {
        let flags = FakeFlags::default();
        assert!(take_first_hide_notice(HideOrigin::User, true, &flags));
        assert_eq!(flags.marks.get(), 1, "recorded when it says to show");
        assert!(!take_first_hide_notice(HideOrigin::User, true, &flags));
        assert_eq!(
            flags.marks.get(),
            1,
            "a later hide neither shows nor records"
        );
    }

    #[test]
    fn a_command_hide_neither_shows_nor_uses_up_the_notice() {
        let flags = FakeFlags::default();
        assert!(!take_first_hide_notice(HideOrigin::Command, true, &flags));
        assert_eq!(flags.marks.get(), 0);
        assert!(
            take_first_hide_notice(HideOrigin::User, true, &flags),
            "the next person's hide still shows it"
        );
    }

    #[test]
    fn a_user_hide_that_hid_nothing_neither_shows_nor_uses_up_the_notice() {
        let flags = FakeFlags::default();
        assert!(!take_first_hide_notice(HideOrigin::User, false, &flags));
        assert_eq!(flags.marks.get(), 0);
    }

    #[test]
    fn a_failed_record_still_shows_the_notice_once_in_this_run() {
        let flags = FakeFlags {
            fail_write: true,
            ..FakeFlags::default()
        };
        assert!(take_first_hide_notice(HideOrigin::User, true, &flags));
        assert!(!take_first_hide_notice(HideOrigin::User, true, &flags));
    }

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("engram-notices-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_flag_survives_a_restart_in_the_same_data_folder() {
        let dir = temp_dir("restart").join("state");
        let first = Notices::load(&dir);
        assert!(
            !first.tray_hide_shown(),
            "a fresh data folder has shown nothing"
        );
        first.mark_tray_hide_shown().unwrap();
        let text = std::fs::read_to_string(dir.join(NOTICES_FILE)).unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text).unwrap(),
            serde_json::json!({ "trayHide": true })
        );
        assert!(
            Notices::load(&dir).tray_hide_shown(),
            "read back after a restart"
        );
    }

    // The real store, not the fake: memory is set before the disk write, so a failed write still reads as shown in this run.
    #[test]
    fn a_failed_disk_write_still_reads_as_shown_in_this_run() {
        let blocker = temp_dir("blocked").join("state");
        std::fs::write(&blocker, b"a file where the state folder should be").unwrap();
        let notices = Notices::load(&blocker);
        assert!(!notices.tray_hide_shown());
        assert!(
            notices.mark_tray_hide_shown().is_err(),
            "the folder is a file — the write fails"
        );
        assert!(notices.tray_hide_shown());
        assert!(
            !take_first_hide_notice(HideOrigin::User, true, &notices),
            "not shown twice in this run"
        );
    }

    #[test]
    fn an_unusable_file_reads_as_nothing_shown() {
        let dir = temp_dir("unusable");
        for text in ["{broken", r#"{"trayHide":"yes"}"#] {
            std::fs::write(dir.join(NOTICES_FILE), text).unwrap();
            assert!(!Notices::load(&dir).tray_hide_shown(), "{text}");
        }
        std::fs::write(dir.join(NOTICES_FILE), r#"{"other":1}"#).unwrap();
        assert!(
            !Notices::load(&dir).tray_hide_shown(),
            "absent key = not shown"
        );
    }
}
