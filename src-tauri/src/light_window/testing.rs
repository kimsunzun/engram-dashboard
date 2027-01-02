//! A light window host without windows, for the tests of the ledger and of the kinds on it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use engram_dashboard_base::sync;

use super::{
    CloseAsk, LedgerStep, LightWindowHost, LightWindowKey, OpenLightWindow, PortFuture, TitleStep,
};
use crate::layout::window_ctl::OsWindowState;
use crate::layout::LayoutState;

#[derive(Default)]
pub(crate) struct FakeHost {
    pub(crate) no_ui: AtomicBool,
    pub(crate) fail_open: AtomicBool,
    /// `raise` finds the window gone — a close or `Destroyed` came first.
    pub(crate) gone_on_raise: AtomicBool,
    /// Keeps a destroy back until [`FakeHost::run_destroys`], as one posted to a busy main thread waits.
    pub(crate) hold_destroys: AtomicBool,
    held_destroys: Mutex<Vec<(String, LedgerStep)>>,
    /// A window not in here is on screen without the focus. `open` puts its window in, waiting for its first paint.
    pub(crate) states: Mutex<HashMap<String, OsWindowState>>,
    /// Runs once inside `open`, before the window waits for its first paint, with its label.
    pub(crate) while_building: Mutex<Option<Box<dyn FnOnce(&str) + Send>>>,
    pub(crate) zooms: Mutex<HashMap<String, i8>>,
    /// Its agent names are the ones the windows are titled after.
    pub(crate) layout: LayoutState,
    pub(crate) opened: Mutex<Vec<OpenLightWindow>>,
    /// The label, kind and name of each title set.
    pub(crate) retitled: Mutex<Vec<(String, LightWindowKey, String)>>,
    pub(crate) raised: Mutex<Vec<(String, bool)>>,
    pub(crate) asked_close: Mutex<Vec<(String, CloseAsk)>>,
    pub(crate) destroyed: Mutex<Vec<String>>,
    /// Every call that shows a window, in order.
    pub(crate) shows: Mutex<Vec<String>>,
}

impl FakeHost {
    pub(crate) fn run_destroys(&self) {
        let held = std::mem::take(&mut *sync::lock(&self.held_destroys));
        for (label, leaves) in held {
            self.destroy_now(label, leaves);
        }
    }

    fn destroy_now(&self, label: String, leaves: LedgerStep) {
        if leaves() {
            sync::lock(&self.destroyed).push(label);
        }
    }
}

impl LightWindowHost for FakeHost {
    fn require_ui(&self) -> Result<(), String> {
        if self.no_ui.load(Ordering::SeqCst) {
            Err("no UI".into())
        } else {
            Ok(())
        }
    }

    fn zoom_level(&self, window: &str) -> i8 {
        sync::lock(&self.zooms)
            .get(window)
            .copied()
            .unwrap_or_default()
    }

    fn agent_name(&self, agent: &str) -> Option<String> {
        crate::agent_presets_window::name_of(&self.layout, agent)
    }

    fn os_state(&self, window: &str) -> Option<OsWindowState> {
        let on_screen = OsWindowState {
            visible: true,
            ..OsWindowState::default()
        };
        Some(
            sync::lock(&self.states)
                .get(window)
                .copied()
                .unwrap_or(on_screen),
        )
    }

    fn raise_owner(&self, owner: &str) -> Result<(), String> {
        sync::lock(&self.shows).push(format!("owner {owner}"));
        Ok(())
    }

    fn open(&self, request: &OpenLightWindow) -> Result<(), String> {
        if self.fail_open.load(Ordering::SeqCst) {
            return Err("build failed".into());
        }
        sync::lock(&self.shows).push("open".into());
        sync::lock(&self.opened).push(request.clone());
        let page = sync::lock(&self.while_building).take();
        if let Some(page) = page {
            page(&request.label);
        }
        sync::lock(&self.states).insert(
            request.label.clone(),
            OsWindowState {
                awaiting_first_paint: true,
                ..OsWindowState::default()
            },
        );
        Ok(())
    }

    fn raise<'a>(&'a self, label: &'a str, focus: bool, held: LedgerStep) -> PortFuture<'a, bool> {
        sync::lock(&self.shows).push("raise".into());
        sync::lock(&self.raised).push((label.to_owned(), focus));
        let raised = held() && !self.gone_on_raise.load(Ordering::SeqCst);
        Box::pin(async move { raised })
    }

    fn retitle(&self, label: &str, named: TitleStep) {
        if let Some((key, name)) = named() {
            sync::lock(&self.retitled).push((label.to_owned(), key, name));
        }
    }

    fn ask_close(&self, label: &str, ask: CloseAsk) {
        sync::lock(&self.asked_close).push((label.to_owned(), ask));
    }

    fn destroy(&self, label: &str, leaves: LedgerStep) {
        if self.hold_destroys.load(Ordering::SeqCst) {
            sync::lock(&self.held_destroys).push((label.to_owned(), leaves));
        } else {
            self.destroy_now(label.to_owned(), leaves);
        }
    }
}
