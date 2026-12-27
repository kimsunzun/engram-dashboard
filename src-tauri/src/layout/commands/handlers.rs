use std::sync::Arc;

use engram_dashboard_command::{CommandError, CommandFuture, CommandHandler};

use super::LayoutPorts;

/// A handler that runs a synchronous body waiting on disk on **the blocking pool**; argument and return serialization match `blocking_handler`.
///
/// ★Why not `blocking_handler`★: that adapter assumes the polling side calls it behind `spawn_blocking`, but this table's apply tasks run directly on the client runtime's async workers (`RuntimeSpawner`), so waiting on `sync_all` there stalls other tasks on that worker. `block_in_place` panics on a current_thread runtime (`#[tokio::test]`), so it is not used.
/// ★The body outlives the answer★: if the waiting future is dropped (runtime shutdown) the body still runs to the end. Polled outside a tokio runtime it runs on the spot.
pub(super) fn offloaded_handler<A, O, F>(run: F) -> Arc<dyn CommandHandler>
where
    F: Fn(A) -> Result<O, CommandError> + Send + Sync + 'static,
    A: serde::de::DeserializeOwned + Send + 'static,
    O: serde::Serialize + Send + 'static,
{
    Arc::new(Offloaded {
        run: Arc::new(run),
        _types: std::marker::PhantomData,
    })
}

struct Offloaded<F, A, O> {
    run: Arc<F>,
    _types: std::marker::PhantomData<fn(A) -> O>,
}

impl<F, A, O> CommandHandler for Offloaded<F, A, O>
where
    F: Fn(A) -> Result<O, CommandError> + Send + Sync + 'static,
    A: serde::de::DeserializeOwned + Send + 'static,
    O: serde::Serialize + Send + 'static,
{
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let run = Arc::clone(&self.run);
        Box::pin(async move {
            let parsed: A = serde_json::from_value(args)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let ok = off_thread(move || run(parsed)).await?;
            serde_json::to_value(ok).map_err(|e| CommandError::internal(e.to_string()))
        })
    }
}

/// Runs a blocking body on the blocking pool (on the spot outside a tokio runtime), for the reason in [`offloaded_handler`]. ★The body outlives the answer★ even if the waiting future is dropped.
async fn off_thread<T: Send + 'static>(
    body: impl FnOnce() -> Result<T, CommandError> + Send + 'static,
) -> Result<T, CommandError> {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => runtime.spawn_blocking(body).await.map_err(|e| {
            // Same text as the panic net of the bus path (`handler_panicked`), which cannot see a body that blows up on the blocking pool. The production hook ends the shell first, so the `is_panic` branch lives only in test builds without the hook (ADR-0292).
            let what = if e.is_panic() {
                "panicked"
            } else {
                "was cancelled"
            };
            CommandError::internal(format!("command handler {what}: {e}"))
        })?,
        Err(_) => body(),
    }
}

/// The handler of verbs that pick a tab · area: runs the body on the blocking pool like [`offloaded_handler`], and answers JSON without `null` fields ([`without_nulls`]).
///
/// ★Why the blocking pool★: new-window docking (`tab.detach` · new-window `slot.popout`) deadlocks the window build when called from the main thread or a synchronous command (`apply::dock_tab` docs), and waiting for a prewarm window (~1 s) blocks a tokio worker.
// ADR-0307 (TRD S28 §8)
pub(super) fn targeted_handler<A, O, F>(ports: &Arc<LayoutPorts>, run: F) -> Arc<dyn CommandHandler>
where
    F: Fn(&LayoutPorts, A) -> Result<O, CommandError> + Send + Sync + 'static,
    A: serde::de::DeserializeOwned + Send + 'static,
    O: serde::Serialize + Send + 'static,
{
    Arc::new(Targeted {
        ports: Arc::clone(ports),
        run: Arc::new(run),
        _types: std::marker::PhantomData,
    })
}

struct Targeted<F, A, O> {
    ports: Arc<LayoutPorts>,
    run: Arc<F>,
    _types: std::marker::PhantomData<fn(A) -> O>,
}

impl<F, A, O> CommandHandler for Targeted<F, A, O>
where
    F: Fn(&LayoutPorts, A) -> Result<O, CommandError> + Send + Sync + 'static,
    A: serde::de::DeserializeOwned + Send + 'static,
    O: serde::Serialize + Send + 'static,
{
    fn call(&self, args: serde_json::Value) -> CommandFuture {
        let ports = Arc::clone(&self.ports);
        let run = Arc::clone(&self.run);
        Box::pin(async move {
            let parsed: A = serde_json::from_value(args)
                .map_err(|e| CommandError::invalid_argument(e.to_string()))?;
            let ok = off_thread(move || run(&ports, parsed)).await?;
            serde_json::to_value(ok)
                .map(without_nulls)
                .map_err(|e| CommandError::internal(e.to_string()))
        })
    }
}

/// Removes the `null` fields of an object (full depth) so answers of target-taking commands do not carry optional fields (a row's four ids, an unknown display name) as `null` (rule §4 — size). Those fields are not required in the declaration schema, so omitting them is within the contract.
// ADR-0307
pub(super) fn without_nulls(value: serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => serde_json::Value::Object(
            map.into_iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k, without_nulls(v)))
                .collect(),
        ),
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.into_iter().map(without_nulls).collect())
        }
        other => other,
    }
}
