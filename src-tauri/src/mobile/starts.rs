//! Whether this start of the app settled, and how many starts in a row before it did not ([`Starts`]) — what decides whether the saved screen comes back without a question.
//! - The count stands in a file beside the screen state. It is read at boot and raised at once, so a start that ends at any later moment has counted.
//! - A start settles (count 0) once main shows its tabs with no restore question open: after [`SETTLE_AFTER`] of that, or as soon as the app is suspended. A screen that failed never settles.
//! - The count is a guard, not data: one that cannot be read is 0, and one that cannot be written stops nothing.
// ADR-0557 · ADR-0561

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use engram_dashboard_base::{file, sync};
use tokio::sync::Notify;
use tokio::time::Instant;

use crate::file_hooks::OS_HOOKS;
use crate::state::boot::UncleanEnd;

pub(crate) const COUNT_FILE: &str = "unsettled-starts";
const COUNT_READ_CAP: u64 = 64;
/// From this many unsettled starts in a row on, the question is asked (ADR-0561 decision 1).
const ASK_FROM: u32 = 3;
/// Unverified value.
pub(crate) const SETTLE_AFTER: Duration = Duration::from_secs(10);

/// What main shows, as the page reports it — the words of `src/device/startReport.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PageShows {
    Tabs,
    TabsNotLoaded,
    ErrorPage,
}

#[derive(Default)]
struct Progress {
    shows: Option<PageShows>,
    suspended: bool,
    /// Since when main shows its tabs with no question open.
    good_since: Option<Instant>,
    settled: bool,
}

/// This start of the app — one per process.
pub(crate) struct Starts {
    file: PathBuf,
    question_open: Box<dyn Fn() -> bool + Send + Sync>,
    /// While it is held, `question_open` is asked and the count is written; nothing else.
    progress: Mutex<Progress>,
    changed: Notify,
}

impl Starts {
    /// `question_open` = whether the restore question is open now; [`Self::question_changed`] says when to ask it again.
    pub(crate) fn new(
        state_dir: &Path,
        question_open: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            file: state_dir.join(COUNT_FILE),
            question_open: Box::new(question_open),
            progress: Mutex::default(),
            changed: Notify::new(),
        }
    }

    /// Counts this start and answers what it does with a state without a clean-exit mark. Call it once, before the state is read. `writable` = whether the data folder can be written: where it cannot, no start counts and none asks.
    pub(crate) fn begin(&self, writable: bool) -> UncleanEnd {
        if !writable {
            self.progress().settled = true;
            return UncleanEnd::Restore;
        }
        let unsettled = self.read();
        if let Err(e) = self.write(unsettled.saturating_add(1)) {
            tracing::warn!(
                module = "mobile",
                "unsettled start count not raised; the start goes on: {e}"
            );
        }
        if unsettled < ASK_FROM {
            return UncleanEnd::Restore;
        }
        tracing::warn!(
            module = "mobile",
            unsettled,
            "starts in a row did not settle; asking before the restore"
        );
        UncleanEnd::Ask
    }

    pub(crate) fn page_shows(&self, shows: PageShows) {
        if shows != PageShows::Tabs {
            tracing::warn!(module = "mobile", ?shows, "main does not show its tabs");
        }
        self.update(|progress| progress.shows = Some(shows));
    }

    /// The restore question opened or closed.
    pub(crate) fn question_changed(&self) {
        self.update(|_| {});
    }

    pub(crate) fn set_suspended(&self, suspended: bool) {
        self.update(|progress| progress.suspended = suspended);
    }

    /// Settles the start when [`SETTLE_AFTER`] is over. Ends once the start has settled, either way.
    pub(crate) async fn settle_in_time(&self) {
        loop {
            let due = {
                let progress = self.progress();
                if progress.settled {
                    return;
                }
                progress.good_since.map(|since| since + SETTLE_AFTER)
            };
            let Some(due) = due else {
                self.changed.notified().await;
                continue;
            };
            tokio::select! {
                _ = tokio::time::sleep_until(due) => {
                    let mut progress = self.progress();
                    // What was good may have ended while this waited for the lock.
                    if progress.good_since.is_some_and(|since| since + SETTLE_AFTER <= Instant::now()) {
                        self.settle(&mut progress);
                    }
                }
                _ = self.changed.notified() => {}
            }
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        sync::lock(&self.progress)
    }

    fn update(&self, change: impl FnOnce(&mut Progress)) {
        {
            let mut progress = self.progress();
            change(&mut progress);
            let good = progress.shows == Some(PageShows::Tabs) && !(self.question_open)();
            progress.good_since = match progress.good_since {
                Some(since) if good => Some(since),
                None if good => Some(Instant::now()),
                _ => None,
            };
            if good && progress.suspended {
                self.settle(&mut progress);
            }
        }
        self.changed.notify_one();
    }

    fn settle(&self, progress: &mut Progress) {
        if progress.settled {
            return;
        }
        match self.write(0) {
            Ok(()) => {
                progress.settled = true;
                tracing::info!(module = "mobile", "start settled");
            }
            Err(e) => {
                // Tried again after the next change, not in a loop.
                progress.good_since = None;
                tracing::warn!(
                    module = "mobile",
                    "unsettled start count not cleared; the next starts may ask: {e}"
                );
            }
        }
    }

    fn read(&self) -> u32 {
        let text = match file::read_file_capped(&self.file, COUNT_READ_CAP, OS_HOOKS) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return 0,
            Err(e) => {
                tracing::warn!(
                    module = "mobile",
                    "unsettled start count not read; counting from 0: {e}"
                );
                return 0;
            }
        };
        text.trim().parse().unwrap_or_else(|e| {
            tracing::warn!(
                module = "mobile",
                "unsettled start count unusable; counting from 0: {e}"
            );
            0
        })
    }

    // Written in place: a torn number reads as 0, and a temp file would stay behind when the app is ended during the write.
    fn write(&self, count: u32) -> io::Result<()> {
        if let Some(dir) = self.file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.file, count.to_string())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use super::*;

    struct Rig {
        dir: tempfile::TempDir,
        question: Arc<AtomicBool>,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                dir: tempfile::tempdir().unwrap(),
                question: Arc::default(),
            }
        }

        fn after(count: &str) -> Self {
            let rig = Self::new();
            std::fs::write(rig.dir.path().join(COUNT_FILE), count).unwrap();
            rig
        }

        /// A new process in the same folder.
        fn starts(&self) -> Arc<Starts> {
            let question = self.question.clone();
            Arc::new(Starts::new(self.dir.path(), move || {
                question.load(Ordering::SeqCst)
            }))
        }

        fn ask(&self, starts: &Starts, open: bool) {
            self.question.store(open, Ordering::SeqCst);
            starts.question_changed();
        }

        fn count(&self) -> String {
            std::fs::read_to_string(self.dir.path().join(COUNT_FILE)).unwrap()
        }
    }

    const ALMOST: Duration = SETTLE_AFTER.saturating_sub(Duration::from_millis(1));

    // The clock is paused and runs on only while every task waits, so what is due inside the slept time has run when the sleep ends.
    async fn pass(time: Duration) {
        tokio::time::sleep(time).await;
    }

    #[test]
    fn the_count_is_raised_at_once_and_asks_from_three_on() {
        for (before, rule, after) in [
            (None, UncleanEnd::Restore, "1"),
            (Some("0"), UncleanEnd::Restore, "1"),
            (Some("1"), UncleanEnd::Restore, "2"),
            (Some("2"), UncleanEnd::Restore, "3"),
            (Some("3"), UncleanEnd::Ask, "4"),
            (Some("4294967295"), UncleanEnd::Ask, "4294967295"),
            // Unreadable: torn, no number, too long.
            (Some(""), UncleanEnd::Restore, "1"),
            (Some("two"), UncleanEnd::Restore, "1"),
            (Some(&"9".repeat(100)), UncleanEnd::Restore, "1"),
        ] {
            let rig = before.map_or_else(Rig::new, Rig::after);
            assert_eq!(rig.starts().begin(true), rule, "{before:?}");
            assert_eq!(rig.count(), after, "{before:?}");
        }
    }

    #[test]
    fn a_folder_that_cannot_be_written_counts_nothing_and_never_asks() {
        let rig = Rig::after("5");
        let starts = rig.starts();

        assert_eq!(starts.begin(false), UncleanEnd::Restore);
        starts.page_shows(PageShows::Tabs);
        starts.set_suspended(true);

        assert_eq!(rig.count(), "5", "not touched");
    }

    #[test]
    fn a_count_that_cannot_be_written_does_not_stop_the_start() {
        let rig = Rig::new();
        // A folder in the file's place.
        std::fs::create_dir(rig.dir.path().join(COUNT_FILE)).unwrap();
        let starts = rig.starts();

        assert_eq!(starts.begin(true), UncleanEnd::Restore);
        starts.page_shows(PageShows::Tabs);
        starts.set_suspended(true);
    }

    #[tokio::test(start_paused = true)]
    async fn tabs_shown_for_the_whole_time_settle_the_start_and_a_repeated_report_does_not_restart_it(
    ) {
        let rig = Rig::after("1");
        let starts = rig.starts();
        starts.begin(true);
        let waiting = tokio::spawn({
            let starts = starts.clone();
            async move { starts.settle_in_time().await }
        });
        pass(SETTLE_AFTER * 2).await;
        assert_eq!(rig.count(), "2", "nothing is shown yet");

        starts.page_shows(PageShows::Tabs);
        pass(ALMOST).await;
        starts.page_shows(PageShows::Tabs);
        assert_eq!(rig.count(), "2");
        pass(Duration::from_millis(2)).await;

        assert_eq!(rig.count(), "0");
        waiting.await.expect("the wait ends with the settling");
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_screen_never_settles_and_takes_back_the_time_of_the_tabs_before_it() {
        for failed in [PageShows::TabsNotLoaded, PageShows::ErrorPage] {
            let rig = Rig::new();
            let starts = rig.starts();
            starts.begin(true);
            tokio::spawn({
                let starts = starts.clone();
                async move { starts.settle_in_time().await }
            });
            starts.page_shows(PageShows::Tabs);
            pass(ALMOST).await;
            starts.page_shows(failed);
            pass(SETTLE_AFTER * 3).await;
            starts.set_suspended(true);
            assert_eq!(rig.count(), "1", "{failed:?}");

            // The page recovered (redraw): counted anew.
            starts.set_suspended(false);
            starts.page_shows(PageShows::Tabs);
            pass(ALMOST).await;
            assert_eq!(rig.count(), "1", "{failed:?}");
            pass(Duration::from_millis(2)).await;
            assert_eq!(rig.count(), "0", "{failed:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_question_holds_the_time_until_it_is_answered() {
        let rig = Rig::after("3");
        let starts = rig.starts();
        assert_eq!(starts.begin(true), UncleanEnd::Ask);
        rig.ask(&starts, true);
        tokio::spawn({
            let starts = starts.clone();
            async move { starts.settle_in_time().await }
        });
        starts.page_shows(PageShows::Tabs);
        pass(SETTLE_AFTER * 3).await;
        starts.set_suspended(true);
        starts.set_suspended(false);
        assert_eq!(rig.count(), "4");

        rig.ask(&starts, false);
        pass(ALMOST).await;
        assert_eq!(rig.count(), "4");
        pass(Duration::from_millis(2)).await;
        assert_eq!(rig.count(), "0");
    }

    #[test]
    fn a_suspended_app_settles_only_while_its_tabs_are_shown() {
        let rig = Rig::new();
        let starts = rig.starts();
        starts.begin(true);
        starts.set_suspended(true);
        assert_eq!(rig.count(), "1", "suspended before the tabs came");

        starts.set_suspended(false);
        starts.page_shows(PageShows::Tabs);
        assert_eq!(rig.count(), "1");
        starts.set_suspended(true);
        assert_eq!(rig.count(), "0", "however short they were shown");
    }

    #[test]
    fn the_page_reports_with_these_words() {
        for (word, shows) in [
            ("tabs", PageShows::Tabs),
            ("tabs_not_loaded", PageShows::TabsNotLoaded),
            ("error_page", PageShows::ErrorPage),
        ] {
            assert_eq!(
                serde_json::from_value::<PageShows>(word.into()).unwrap(),
                shows
            );
            assert!(
                include_str!("../../../src/device/startReport.ts").contains(&format!("'{word}'")),
                "{word}"
            );
        }
    }
}
