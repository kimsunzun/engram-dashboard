//! Test-only log capture — a subscriber that records each event's level and fields, for tests that pin a log line.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use tracing::Level;

/// One event: its level and every field (`message` included) as text — a Display field as its Display text.
pub(crate) type Line = (Level, BTreeMap<String, String>);

/// Runs `f` with every event of this thread recorded in `lines`.
pub(crate) fn capture<R>(lines: Arc<Mutex<Vec<Line>>>, f: impl FnOnce() -> R) -> R {
    with_subscriber(Capture(lines), f)
}

/// Runs `f` with `subscriber` as this thread's subscriber — every capture in this crate's tests goes through here.
///
/// ★Callsite interest is a process-wide cache★ (tracing-core 0.1.36 `callsite.rs`): while this subscriber is the only registered
///   dispatcher, a callsite that another thread reaches first is registered through that thread's own default (none) and cached
///   as "never", so this thread's event there is lost. The second dispatcher kept alive for the whole process makes every
///   registration ask all live dispatchers; rebuilding just before `f` closes the window in which the pin was the only one.
pub(crate) fn with_subscriber<R>(
    subscriber: impl tracing::Subscriber + Send + Sync + 'static,
    f: impl FnOnce() -> R,
) -> R {
    static PIN: std::sync::OnceLock<tracing::Dispatch> = std::sync::OnceLock::new();
    PIN.get_or_init(|| tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default()));
    tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        f()
    })
}

struct Capture(Arc<Mutex<Vec<Line>>>);

struct Fields<'a>(&'a mut BTreeMap<String, String>);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn fmt::Debug) {
        self.0
            .insert(field.name().to_string(), format!("{value:?}"));
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.insert(field.name().to_string(), value.to_string());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = BTreeMap::new();
        event.record(&mut Fields(&mut fields));
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((*event.metadata().level(), fields));
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A callsite that a thread without a subscriber reaches first is still recorded.
    #[test]
    fn a_callsite_another_thread_registers_first_is_recorded() {
        fn emit() {
            tracing::warn!("shared callsite");
        }
        let lines = Arc::new(Mutex::new(Vec::new()));
        capture(lines.clone(), || {
            std::thread::spawn(emit).join().expect("the other thread");
            emit();
        });
        assert_eq!(lines.lock().unwrap().len(), 1);
    }
}
