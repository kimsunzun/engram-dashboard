//! The start-at-sign-in switch: reading it, setting it and inverting it, every write under one lock. The tray's check item and
//! the invokes `get_autostart` · `set_autostart` are its callers.

use std::sync::Mutex;

use engram_dashboard_base::sync;
use tauri::{AppHandle, Manager};

use super::SignIn;

/// Serializes the 「Start at sign-in」 writes — the toggle's read and write ([`toggle_autostart`]), and invoke `set_autostart`'s write.
// ADR-0444 decision 6: without it a toggle could read, an LLM `set_autostart` write, and the toggle write the inverse of a value that
//   no longer holds.
#[derive(Default)]
pub(crate) struct AutostartLock(Mutex<()>);

/// The start-at-sign-in entry — a seam so the toggle is tested without the registry (ADR-0012).
trait AutostartEntry {
    fn is_enabled(&self) -> Result<bool, String>;
    fn set(&self, enable: bool) -> Result<(), String>;
}

/// The entry setup decided ([`SignIn`] — the per-install value, or the plugin's on other systems).
// ADR-0455: every read and write of the entry — tray render, tray toggle, invoke — goes through here; nothing calls the plugin
//   directly.
struct ManagedAutostart<'a>(&'a AppHandle);

impl ManagedAutostart<'_> {
    fn with<T>(&self, use_entry: impl FnOnce(&SignIn) -> Result<T, String>) -> Result<T, String> {
        let entry = self
            .0
            .try_state::<SignIn>()
            .ok_or_else(|| "the sign-in entry is not set up".to_owned())?;
        use_entry(&entry)
    }
}

impl AutostartEntry for ManagedAutostart<'_> {
    fn is_enabled(&self) -> Result<bool, String> {
        self.with(SignIn::is_enabled)
    }

    fn set(&self, enable: bool) -> Result<(), String> {
        self.with(|entry| entry.set(enable, crate::ui_language::current(self.0)))
    }
}

/// Whether start at sign-in is on — the tray render and invoke `get_autostart`.
pub(crate) fn autostart_enabled(app: &AppHandle) -> Result<bool, String> {
    ManagedAutostart(app).is_enabled()
}

/// Reads whether the entry is registered and writes the inverse — the new value.
fn invert_autostart(entry: &dyn AutostartEntry) -> Result<bool, String> {
    let enabled = entry.is_enabled()?;
    entry.set(!enabled)?;
    Ok(!enabled)
}

/// Reads the entry and writes its inverse under [`AutostartLock`] — the new value.
// ADR-0444 decision 6
pub(crate) fn toggle_autostart(app: &AppHandle) -> Result<bool, String> {
    let lock = app.try_state::<AutostartLock>();
    let _one_at_a_time = lock.as_ref().map(|lock| sync::lock(&lock.0));
    invert_autostart(&ManagedAutostart(app))
}

/// invoke `set_autostart` — the LLM / cdp write of the same entry, under the toggle's lock; the tray's mark follows.
pub(crate) fn set_autostart(app: &AppHandle, enable: bool) -> Result<(), String> {
    let written = {
        let lock = app.try_state::<AutostartLock>();
        let _one_at_a_time = lock.as_ref().map(|lock| sync::lock(&lock.0));
        ManagedAutostart(app).set(enable)
    };
    // The tray's reaction: its check mark follows the entry.
    crate::pc::tray::post_render(app);
    written
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// An autostart entry in memory — `fail_read` / `fail_write` make that call fail.
    #[derive(Default)]
    struct Entry {
        enabled: Cell<bool>,
        writes: RefCell<Vec<bool>>,
        fail_read: bool,
        fail_write: bool,
    }

    impl AutostartEntry for Entry {
        fn is_enabled(&self) -> Result<bool, String> {
            if self.fail_read {
                return Err("read failed".into());
            }
            Ok(self.enabled.get())
        }

        fn set(&self, enable: bool) -> Result<(), String> {
            self.writes.borrow_mut().push(enable);
            if self.fail_write {
                return Err("write failed".into());
            }
            self.enabled.set(enable);
            Ok(())
        }
    }

    // ADR-0444 decision 6: the toggle writes the inverse of the entry it read, so two clicks end where they started — whatever mark
    //   muda flipped (the mark is not an input).
    #[test]
    fn the_sign_in_toggle_writes_the_inverse_of_the_entry_it_read() {
        let entry = Entry::default();
        assert_eq!(invert_autostart(&entry), Ok(true));
        assert_eq!(invert_autostart(&entry), Ok(false));
        assert_eq!(entry.writes.into_inner(), [true, false]);

        let unreadable = Entry {
            fail_read: true,
            ..Entry::default()
        };
        assert!(invert_autostart(&unreadable).is_err());
        assert!(
            unreadable.writes.into_inner().is_empty(),
            "no write without a read"
        );

        let unwritable = Entry {
            fail_write: true,
            ..Entry::default()
        };
        assert_eq!(invert_autostart(&unwritable), Err("write failed".into()));
    }
}
