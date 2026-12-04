//! Registry-level AC7 against the test plugins under `tests/plugins/` (built by `node scripts/build-plugins.mjs`): good
//! plugins listed and answering, broken ones in error while the rest keep answering, a trapped call replaced by a new
//! instance, three counted traps disabling a plugin, the file-import cap exception, and the data-folder refusal.
// ADR-0438
// ADR-0439

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_plugin_host::{
    CallError, HarnessRegistry, HarnessRow, HostEngine, LiveBearers, PluginFolders, PluginHarness,
    PluginState, CALL_CAP,
};

const ALL_INSTALL: &[&str] = &[
    "ok",
    "trap-call",
    "panic",
    "spin",
    "spin-imports",
    "grow",
    "manifest-only",
    "bad-manifest",
    "api-mismatch",
];

fn source(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("plugins")
        .join(name)
}

/// A fresh install folder and data folder holding copies of the named test plugins. A wasm plugin whose component is
/// not built fails the test — it is never skipped.
struct Layout {
    root: PathBuf,
    folders: PluginFolders,
}

impl Layout {
    fn new(install: &[&str], data: &[&str]) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "engram-plugin-host-it-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let folders = PluginFolders {
            install: Some(root.join("install").join("plugins")),
            data: root.join("data").join("plugins"),
            data_root: root.join("data"),
        };
        for (names, dir) in [
            (install, folders.install.clone().unwrap()),
            (data, folders.data.clone()),
        ] {
            for name in names {
                copy_plugin(name, &dir.join(name));
            }
        }
        std::fs::create_dir_all(&folders.data_root).unwrap();
        Self { root, folders }
    }

    fn load(&self) -> HarnessRegistry {
        let registry = HarnessRegistry::scan(&self.folders);
        wire_bearers(&registry);
        let engine = HostEngine::new(None).expect("engine");
        registry.load_modules(&engine);
        registry
    }
}

impl Drop for Layout {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A bearer source that knows no live token, so the imports screen against it instead of withholding everything.
struct NoLiveTokens;

impl LiveBearers for NoLiveTokens {
    fn appears_in(&self, _: &str) -> bool {
        false
    }
}

fn wire_bearers(registry: &HarnessRegistry) {
    assert!(registry.set_live_bearers(Arc::new(NoLiveTokens)));
}

fn copy_plugin(name: &str, to: &Path) {
    let from = source(name);
    std::fs::create_dir_all(to).unwrap();
    let manifest = std::fs::read_to_string(from.join("plugin.toml")).unwrap();
    std::fs::write(to.join("plugin.toml"), &manifest).unwrap();
    if manifest.lines().any(|line| line.starts_with("wasm = ")) {
        let wasm = from.join("plugin.wasm");
        assert!(
            wasm.is_file(),
            "{} is missing — run: node scripts/build-plugins.mjs",
            wasm.display()
        );
        std::fs::copy(&wasm, to.join("plugin.wasm")).unwrap();
    }
}

fn row<'a>(rows: &'a [HarnessRow], id: &str) -> &'a HarnessRow {
    rows.iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("{id} not listed: {rows:?}"))
}

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

fn kind(harness: &PluginHarness, mode: &str) -> Result<Option<String>, CallError> {
    harness
        .raw_resume_failure_kind(mode.to_owned(), soon())
        .expect("trap-call answers resume-failure-kind")
}

/// Counts the `trap-call: holding` lines a guest logged (`log` import → the plugin's log thread → tracing), so a test
/// knows a `hold-until` call is running inside the guest instead of guessing with a sleep.
struct HoldingTap;

static HOLDING: (std::sync::Mutex<u32>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

struct MessageOf(bool);

impl tracing::field::Visit for MessageOf {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" && format!("{value:?}").contains("trap-call: holding") {
            self.0 = true;
        }
    }
}

impl tracing::Subscriber for HoldingTap {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut holding = MessageOf(false);
        event.record(&mut holding);
        if holding.0 {
            *HOLDING.0.lock().unwrap() += 1;
            HOLDING.1.notify_all();
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Installs [`HoldingTap`] (once per test binary) and answers how many holding lines were seen so far.
fn holding_seen() -> u32 {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        tracing::subscriber::set_global_default(HoldingTap).expect("no other global subscriber");
    });
    *HOLDING.0.lock().unwrap()
}

/// Waits until more than `seen` holding lines arrived. The bound only turns a hang into a failure.
fn wait_for_holding(seen: u32) {
    let guard = HOLDING.0.lock().unwrap();
    let (_guard, waited) = HOLDING
        .1
        .wait_timeout_while(guard, Duration::from_secs(20), |count| *count <= seen)
        .unwrap();
    assert!(
        !waited.timed_out(),
        "the holding call never reached the guest"
    );
}

#[test]
fn good_plugins_are_listed_and_answer_while_broken_ones_are_in_error() {
    let layout = Layout::new(ALL_INSTALL, &["reads-data-dir"]);
    let registry = layout.load();
    let rows = registry.list();
    for ready in [
        "ok-a",
        "ok-b",
        "trap-call",
        "manifest-only",
        "reads-data-dir",
    ] {
        assert_eq!(
            row(&rows, ready).state,
            PluginState::Ready,
            "{ready}: {rows:?}"
        );
    }
    for broken in [
        "panic",
        "spin",
        "spin-imports",
        "grow",
        "api-mismatch",
        "bad-manifest",
    ] {
        assert!(
            matches!(row(&rows, broken).state, PluginState::Error(_)),
            "{broken}: {rows:?}"
        );
    }
    let PluginState::Error(mismatch) = &row(&rows, "api-mismatch").state else {
        unreachable!()
    };
    assert!(mismatch.contains("mismatch"), "{mismatch}");
    let PluginState::Error(bad) = &row(&rows, "bad-manifest").state else {
        unreachable!()
    };
    assert!(bad.contains("unknown_key"), "{bad}");
    let PluginState::Error(grow) = &row(&rows, "grow").state else {
        unreachable!()
    };
    assert!(grow.contains("forcing trap when growing memory"), "{grow}");
    assert_eq!(row(&rows, "ok-a").plugin, "ok");
    assert!(row(&rows, "manifest-only").modes.is_empty());

    // The guest answers only the pair it overrides; the other harness of the same module keeps the manifest default.
    let ok_b = registry.get("ok-b").unwrap();
    assert_eq!(ok_b.overridden_functions(), ["resume-failure-kind"]);
    assert_eq!(
        ok_b.raw_resume_failure_kind("e1".to_owned(), soon()),
        Some(Ok(Some("ok-b:e1".to_owned())))
    );
    let ok_a = registry.get("ok-a").unwrap();
    assert_eq!(ok_a.raw_resume_failure_kind("e1".to_owned(), soon()), None);
    // A manifest-only harness answers everything from its manifest.
    let manifest_only = registry.get("manifest-only").unwrap();
    assert!(manifest_only.overridden_functions().is_empty());
    assert_eq!(
        manifest_only.raw_resume_failure_kind("e".to_owned(), soon()),
        None
    );
    // A harness of a plugin that failed to load fails its calls instead of taking a default.
    let panic = registry.get("panic").unwrap();
    assert!(matches!(
        panic.raw_resume_failure_kind("e".to_owned(), soon()),
        Some(Err(CallError::LoadFailed(_)))
    ));
}

#[test]
fn a_trapped_call_is_replaced_by_a_new_instance_and_the_next_call_answers() {
    let layout = Layout::new(&["trap-call", "ok"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    let trapped = kind(&harness, "panic").unwrap_err();
    assert!(
        matches!(trapped, CallError::Trap { counted: true, .. }),
        "{trapped:?}"
    );
    assert_eq!(kind(&harness, "hello"), Ok(Some("hello".to_owned())));
    let grown = kind(&harness, "grow").unwrap_err();
    assert!(
        matches!(&grown, CallError::Trap { counted: true, message } if message.contains("forcing trap when growing memory")),
        "{grown:?}"
    );
    assert_eq!(kind(&harness, "again"), Ok(Some("again".to_owned())));
    assert_eq!(harness.state(), PluginState::Ready);
    // Another plugin was never touched.
    assert_eq!(
        registry
            .get("ok-b")
            .unwrap()
            .raw_resume_failure_kind("x".to_owned(), soon()),
        Some(Ok(Some("ok-b:x".to_owned())))
    );
}

#[test]
fn three_counted_traps_within_a_minute_disable_the_plugin_until_restart() {
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    assert!(kind(&harness, "panic").is_err());
    // A spin is cut by fuel: a counted trap well inside the 5 s cap.
    let started = Instant::now();
    let spun = kind(&harness, "spin").unwrap_err();
    assert!(
        matches!(&spun, CallError::Trap { counted: true, message } if message.contains("fuel")),
        "{spun:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(harness.state(), PluginState::Ready);
    assert!(kind(&harness, "panic").is_err());
    assert!(
        matches!(harness.state(), PluginState::Disabled(_)),
        "{:?}",
        harness.state()
    );
    assert!(matches!(
        kind(&harness, "hello"),
        Err(CallError::Disabled(_))
    ));
    assert!(matches!(registry.list()[0].state, PluginState::Disabled(_)));
    // A restart (a new scan) reads the folder again.
    let again = layout.load();
    assert_eq!(
        kind(&again.get("trap-call").unwrap(), "hello"),
        Ok(Some("hello".to_owned()))
    );
}

/// The waiting WASI imports are shadowed by names pinned to one `wasmtime-wasi` version. Were the shadow lost (say, by an
/// upgrade that moves the version), a guest sleep would wait in the host, where the epoch cannot cut it.
#[test]
fn a_guest_sleep_traps_at_once_instead_of_waiting_in_the_host() {
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    let started = Instant::now();
    let slept = kind(&harness, "sleep").unwrap_err();
    assert!(
        matches!(&slept, CallError::Trap { message, .. } if message.contains("waits, which a plugin may not do")),
        "{slept:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(kind(&harness, "hello"), Ok(Some("hello".to_owned())));
}

/// An import loop is stopped by a trap — the wall-clock cap, or fuel when the guest's own work between the calls burns it
/// first — and a log loop's trap counts. Whether a `list-dir` loop's cap trap counts depends on how much of the call
/// the disk took (the file-import share rule, unit-tested in `runtime` with fixed numbers); the host does not report
/// that share, so it is not asserted here — it differs per machine.
#[test]
fn import_loops_trap_at_the_cap_or_on_fuel_and_a_log_loop_trap_counts() {
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    let stopped = |error: &CallError| matches!(error, CallError::Trap { message, .. } if message.contains("interrupt") || message.contains("fuel"));
    let list_loop = format!("list-dir-loop:{}", std::env::temp_dir().display());
    // Whichever trap stops it, a loop ends near the cap: the worst call is the cap plus one running import (≤ 1 s), so
    //   this bound fails only if the wall-clock cap were lost.
    let within = CALL_CAP + Duration::from_secs(5);
    let started = Instant::now();
    let listed = kind(&harness, &list_loop).unwrap_err();
    let listed_in = started.elapsed();
    assert!(stopped(&listed), "{listed:?}");
    assert!(listed_in < within, "{listed_in:?}");
    if let CallError::Trap { message, .. } = &listed {
        if message.contains("interrupt") {
            assert!(listed_in >= Duration::from_secs(4), "{listed_in:?}");
        }
    }
    let started = Instant::now();
    let logged = kind(&harness, "log-loop").unwrap_err();
    let logged_in = started.elapsed();
    assert!(stopped(&logged), "{logged:?}");
    assert!(logged_in < within, "{logged_in:?}");
    assert!(
        matches!(logged, CallError::Trap { counted: true, .. }),
        "{logged:?}"
    );
    // At most two counted traps so far: the plugin still answers.
    assert_eq!(kind(&harness, "hello"), Ok(Some("hello".to_owned())));
}

/// Part one (no sleeps: the holding call is known to run inside the guest before the others are queued, and runs until
/// the test releases it): a call holds its admission slot until the plugin thread has run or skipped it — its caller
/// giving up does not free it — and a queued call past its deadline is skipped without touching the instance (`count` would show a run,
/// and a run cut at once by its spent budget would drop the instance and start the tally again). Part two: calls cut by
/// their callers' short budgets — more of them than the three counted traps that disable a plugin — leave it ready.
#[test]
fn busy_refusals_and_late_answers_do_not_count_and_a_queued_call_past_its_deadline_does_not_run() {
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    assert_eq!(kind(&harness, "count"), Ok(Some("1".to_owned())));

    let release = layout.root.join("release");
    let seen = holding_seen();
    let held = std::thread::spawn({
        let harness = harness.clone();
        let mode = format!("hold-until:{}", release.display());
        move || kind(&harness, &mode)
    });
    wait_for_holding(seen);
    let queued: Vec<_> = (0..3)
        .map(|_| {
            let harness = harness.clone();
            std::thread::spawn(move || {
                harness
                    .raw_resume_failure_kind(
                        "count".to_owned(),
                        Instant::now() + Duration::from_millis(300),
                    )
                    .unwrap()
            })
        })
        .collect();
    for caller in queued {
        assert_eq!(caller.join().unwrap(), Err(CallError::DeadlineExpired));
    }
    // Their callers are gone, but the three calls still sit behind the running one, so all four slots are taken.
    assert_eq!(
        harness.raw_resume_failure_kind("count".to_owned(), soon()),
        Some(Err(CallError::Busy))
    );
    std::fs::write(&release, "go").unwrap();
    assert_eq!(held.join().unwrap(), Ok(Some("held".to_owned())));
    assert_eq!(
        kind(&harness, "count"),
        Ok(Some("2".to_owned())),
        "a queued call past its deadline ran"
    );

    for _ in 0..4 {
        let late = harness
            .raw_resume_failure_kind(
                "log-loop".to_owned(),
                Instant::now() + Duration::from_millis(200),
            )
            .unwrap();
        assert_eq!(late, Err(CallError::DeadlineExpired));
    }
    assert_eq!(harness.state(), PluginState::Ready);
    assert_eq!(kind(&harness, "hello"), Ok(Some("hello".to_owned())));
}

/// Load holds by plugin id: a load held at its start waits until the test releases that plugin, or every plugin.
#[derive(Default)]
struct Gates {
    released: std::sync::Mutex<(bool, Vec<String>)>,
    wake: std::sync::Condvar,
}

impl Gates {
    fn wait(&self, plugin: &str) {
        let released = self.released.lock().unwrap();
        let _released = self
            .wake
            .wait_while(released, |(all, ids)| {
                !*all && !ids.iter().any(|id| id == plugin)
            })
            .unwrap();
    }

    fn release(&self, plugin: &str) {
        self.released.lock().unwrap().1.push(plugin.to_owned());
        self.wake.notify_all();
    }
}

/// Opens every gate when dropped.
struct ReleaseAll<'a>(&'a Gates);

impl Drop for ReleaseAll<'_> {
    fn drop(&mut self) {
        self.0.released.lock().unwrap_or_else(|e| e.into_inner()).0 = true;
        self.0.wake.notify_all();
    }
}

/// With the load pool sized to two, both loads are inside their load at once (each held at its start by the test-support
/// hold, so neither has gone anywhere yet); then `trap-call` alone is released and turns Ready while `ok` is still held.
/// So one plugin held in its load does not keep another from turning Ready, and the registry keeps the scan's order
/// whatever order the loads finish in. Serial loading, in either order, never has both loads held at once.
#[test]
fn one_plugin_held_in_its_load_does_not_keep_another_from_turning_ready() {
    let layout = Layout::new(&["ok", "trap-call"], &[]);
    let registry = HarnessRegistry::scan(&layout.folders);
    let gates = std::sync::Arc::new(Gates::default());
    let (entered, held) = std::sync::mpsc::channel::<String>();
    let entered = std::sync::Mutex::new(entered);
    let hold_gates = gates.clone();
    assert!(registry.hold_loads(move |plugin| {
        let _ = entered.lock().unwrap().send(plugin.to_owned());
        hold_gates.wait(plugin);
    }));
    let engine = HostEngine::new(None).expect("engine");
    std::thread::scope(|scope| {
        let loading = scope.spawn(|| registry.load_modules_pooled(&engine, 2));
        // Opened on every exit, a failed assertion included — the scope joins the held workers before it unwinds.
        let release_all = ReleaseAll(&gates);
        let mut both = [
            held.recv_timeout(Duration::from_secs(20))
                .expect("no load began"),
            held.recv_timeout(Duration::from_secs(20))
                .expect("the second load never began while the first was held"),
        ];
        both.sort();
        assert_eq!(both, ["ok", "trap-call"]);
        assert_eq!(
            registry.get("trap-call").unwrap().state(),
            PluginState::Loading
        );

        gates.release("trap-call");
        assert_eq!(
            registry.wait_while_loading("trap-call", soon()),
            Some(PluginState::Ready),
            "the held ok load kept trap-call loading"
        );
        assert_eq!(registry.get("ok-a").unwrap().state(), PluginState::Loading);
        let ids: Vec<_> = registry.list().into_iter().map(|row| row.id).collect();
        assert_eq!(ids, ["ok-a", "ok-b", "trap-call"]);

        drop(release_all);
        loading.join().unwrap();
    });
    assert_eq!(registry.get("ok-a").unwrap().state(), PluginState::Ready);
}

/// End to end through `Runtime::run` into the trap-count rule: a guest `list-dir` loop whose imports each take 300 ms (the
/// test-support file-import delay, well inside the 1 s import timeout) is stopped by the wall-clock cap with most of the
/// call spent in file imports, so the trap is reported but not counted. Were the file time not recorded, the same trap
/// would count, as the log-loop's does.
#[test]
fn a_cap_trap_where_slow_file_imports_took_most_of_the_call_is_not_counted() {
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = HarnessRegistry::scan(&layout.folders);
    wire_bearers(&registry);
    assert!(registry.delay_file_imports(Duration::from_millis(300)));
    registry.load_modules(&HostEngine::new(None).expect("engine"));
    let harness = registry.get("trap-call").unwrap();
    let started = Instant::now();
    let trapped = kind(
        &harness,
        &format!("list-dir-loop:{}", std::env::temp_dir().display()),
    )
    .unwrap_err();
    assert!(
        matches!(&trapped, CallError::Trap { counted: false, message } if message.contains("interrupt")),
        "{trapped:?}"
    );
    assert!(started.elapsed() >= CALL_CAP, "{:?}", started.elapsed());
    assert_eq!(harness.state(), PluginState::Ready);
    assert_eq!(kind(&harness, "hello"), Ok(Some("hello".to_owned())));
}

#[test]
fn reads_data_dir_is_refused_the_data_folder_and_allowed_its_own() {
    let layout = Layout::new(&[], &["reads-data-dir"]);
    std::fs::write(layout.folders.data_root.join("secret.txt"), "token").unwrap();
    let outside = layout.root.join("outside.txt");
    std::fs::write(&outside, "fine").unwrap();
    let registry = layout.load();
    let harness = registry.get("reads-data-dir").unwrap();
    let read = |path: &Path| {
        harness
            .raw_resume_failure_kind(path.to_string_lossy().into_owned(), soon())
            .unwrap()
            .unwrap()
            .unwrap()
    };
    let refused = read(&layout.folders.data_root.join("secret.txt"));
    assert!(
        refused.starts_with("err:") && refused.contains("data folder"),
        "{refused}"
    );
    assert_eq!(
        read(
            &layout
                .folders
                .data
                .join("reads-data-dir")
                .join("plugin.toml")
        ),
        "ok"
    );
    assert_eq!(read(&outside), "ok");
}
