//! Registry-level AC7 against the test plugins under `tests/plugins/` (built by `node scripts/build-plugins.mjs`): good
//! plugins listed and answering, broken ones in error while the rest keep answering, a trapped call replaced by a new
//! instance, three counted traps disabling a plugin, the file-import cap exception, and the data-folder refusal; and the
//! runtime needs the scan reports — demands, keep set, lock errors and scan completeness.
// ADR-0438
// ADR-0439
// ADR-0469

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_plugin_host::{
    fail_scan_steps, CallError, HarnessRegistry, HarnessRow, HostEngine, LiveBearers, LockIssue,
    LockProblem, PluginFolders, PluginHarness, PluginState, ScanStep, Trust, BUILTIN_PLUGIN_FOLDER,
    CALL_CAP, NOT_TRUSTED, PLUGIN_LOCK_FILE,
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
        let registry =
            HarnessRegistry::scan(&self.folders, engram_dashboard_plugin_host::Trust::All);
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
    let registry = HarnessRegistry::scan(&layout.folders, engram_dashboard_plugin_host::Trust::All);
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
    let registry = HarnessRegistry::scan(&layout.folders, engram_dashboard_plugin_host::Trust::All);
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

fn write_manifest(dir: &Path, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("plugin.toml"), text).unwrap();
}

/// A manifest-only plugin with one harness `harness`, a terminal table and a chat table.
fn manifest_with_chat(plugin: &str, harness: &str) -> String {
    format!(
        "id = \"{plugin}\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"{harness}\"\nname = \"{harness}\"\ncli = \"x\"\n\
         [agent_harnesses.terminal]\nargs = []\n[agent_harnesses.chat]\nadapter = \"x-acp\"\n"
    )
}

/// The install folder's built-in plugin is admitted before every other plugin — even one whose folder sorts first — and
/// alone may hold a reserved id; the same folder name in the data folder is not the built-in one. Built-in or not, a
/// harness is the plugin harness alone and its chat goes over ACP (ADR-0436 · ADR-0441 · ADR-0475).
#[test]
fn the_builtin_plugin_is_admitted_first_and_alone_holds_reserved_ids() {
    let root =
        std::env::temp_dir().join(format!("engram-plugin-host-builtin-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let install = root.join("install").join("plugins");
    let data = root.join("data").join("plugins");
    write_manifest(&install.join("aaa"), &manifest_with_chat("aaa", "early"));
    write_manifest(
        &install.join(engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER),
        &manifest_with_chat("builtin-agent-harnesses", "claude"),
    );
    write_manifest(
        &install.join("thief"),
        &manifest_with_chat("thief", "claude"),
    );
    write_manifest(
        &data.join(engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER),
        &manifest_with_chat("data-builtin", "codex"),
    );
    let folders = PluginFolders {
        install: Some(install),
        data,
        data_root: root.join("data"),
    };
    let registry = HarnessRegistry::scan_reserving(
        &folders,
        &["claude", "codex"],
        engram_dashboard_plugin_host::Trust::All,
    );
    wire_bearers(&registry);
    let rows = registry.list();
    assert_eq!(
        rows[0].id, "claude",
        "the built-in row comes first: {rows:?}"
    );
    assert!(rows[0].builtin && rows[0].admitted && rows[0].state == PluginState::Ready);
    assert!(registry.is_builtin("claude"));
    assert!(!registry.is_builtin("early"));
    let early = row(&rows, "early");
    assert!(early.admitted && !early.builtin, "{early:?}");
    for refused in ["thief", "data-builtin"] {
        let refused_row = rows
            .iter()
            .find(|r| r.plugin == refused)
            .unwrap_or_else(|| panic!("{refused}: {rows:?}"));
        assert!(
            !refused_row.admitted
                && matches!(&refused_row.state, PluginState::Error(why) if why.contains("built-in")),
            "{refused_row:?}"
        );
    }
    assert!(
        registry.get("codex").is_none(),
        "the data folder's copy holds no reserved id"
    );

    assert_eq!(registry.launch_modes("claude"), ["terminal", "chat"]);
    assert_eq!(registry.launch_modes("early"), ["terminal", "chat"]);
    let chat = |id: &str| {
        engram_dashboard_agent::profile::AgentLaunch::harness(
            id,
            engram_dashboard_agent::profile::AgentOutputFormat::StreamJson,
            Vec::new(),
        )
    };
    for id in ["claude", "early"] {
        let harness = registry.agent_harness(id).expect("admitted");
        assert_eq!(
            harness.transport_shape(&chat(id)),
            engram_dashboard_agent::backend::TransportShape::Acp,
            "{id}: its chat goes over ACP"
        );
    }
    drop(registry);
    let _ = std::fs::remove_dir_all(&root);
}

/// A scan that trusts only the built-in plugin admits a third-party plugin with a module switched off ("not trusted")
/// from the scan on — never `Loading`, so a wait on it ends at once and the load never begins for it (the hold seam runs
/// at the start of every module load, before the module is read, started or asked for its `overrides()`) — while the
/// built-in plugin loads and answers (ADR-0453).
#[test]
fn a_builtin_only_scan_never_loads_a_third_party_module() {
    let layout = Layout::new(&[], &["trap-call"]);
    copy_plugin(
        "ok",
        &layout
            .folders
            .install
            .clone()
            .unwrap()
            .join(BUILTIN_PLUGIN_FOLDER),
    );
    let registry = HarnessRegistry::scan_reserving(&layout.folders, &[], Trust::BuiltinOnly);
    wire_bearers(&registry);
    let off = PluginState::Disabled(NOT_TRUSTED.to_owned());
    let third = registry.get("trap-call").expect("admitted, holding its id");
    assert_eq!(third.state(), off);
    let started = Instant::now();
    assert_eq!(
        registry.wait_while_loading("trap-call", soon()),
        Some(off.clone())
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "no loading wait: {:?}",
        started.elapsed()
    );
    let began = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = began.clone();
    assert!(registry.hold_loads(move |plugin| sink.lock().unwrap().push(plugin.to_owned())));
    registry.load_modules(&HostEngine::new(None).expect("engine"));
    assert_eq!(
        *began.lock().unwrap(),
        ["ok"],
        "only the built-in module loaded"
    );
    assert!(registry.is_builtin("ok-a"));
    assert_eq!(registry.get("ok-a").unwrap().state(), PluginState::Ready);
    assert_eq!(third.state(), off);
    let row = row(&registry.list(), "trap-call").clone();
    assert!(row.admitted && !row.builtin && row.state == off, "{row:?}");
}

/// Empty resume evidence holds nothing to classify: the answer is "no kind" without a guest call — so a plugin whose
/// queue is shut (every guest call fails) still answers it, while non-empty evidence reaches the shut queue and fails.
#[test]
fn empty_resume_evidence_is_answered_without_a_guest_call() {
    use engram_dashboard_agent::backend::{AgentHarness, CallCtx};
    let layout = Layout::new(&["trap-call"], &[]);
    let registry = layout.load();
    let harness = registry.get("trap-call").unwrap();
    assert_eq!(harness.state(), PluginState::Ready);
    registry.shutdown();
    let ctx = CallCtx::until(soon());
    assert!(
        AgentHarness::resume_failure_kind(&harness, "hello", &ctx).is_err(),
        "premise: a guest call fails once the queue is shut"
    );
    assert_eq!(
        AgentHarness::resume_failure_kind(&harness, "", &ctx),
        Ok(None)
    );
}

// ── Runtime needs: demands, keep set, lock errors, scan completeness, GC blocker (ADR-0469) ──

/// A valid npm lockfile with no dependencies, its bytes told apart by `name` (a package name).
fn lockfile(name: &str) -> Vec<u8> {
    format!(
        "{{\"name\":\"{name}\",\"lockfileVersion\":3,\"packages\":{{\"\":{{\"name\":\"{name}\",\"version\":\"1.0.0\"}}}}}}"
    )
    .into_bytes()
}

/// Writes plugin `id` into `dir/folder`: one harness `<id>-h` whose chat names adapter `<id>-acp`, a runtime lock naming
/// that adapter in `npm/`, and there a `package.json` and the [`lockfile`] named `name`. Returns the plugin folder.
fn adapter_plugin(dir: &Path, folder: &str, id: &str, name: &str) -> PathBuf {
    let folder = dir.join(folder);
    write_manifest(
        &folder,
        &format!(
            "id = \"{id}\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"{id}-h\"\nname = \"H\"\n\
             [agent_harnesses.chat]\nadapter = \"{id}-acp\"\n"
        ),
    );
    std::fs::write(
        folder.join(PLUGIN_LOCK_FILE),
        format!("[adapters.{id}-acp]\ndir = \"npm\"\nbin = \"node_modules/x/index.js\"\n"),
    )
    .unwrap();
    let npm = folder.join("npm");
    std::fs::create_dir_all(&npm).unwrap();
    std::fs::write(
        npm.join("package.json"),
        format!("{{\"name\":\"{name}\",\"version\":\"1.0.0\"}}"),
    )
    .unwrap();
    std::fs::write(npm.join("package-lock.json"), lockfile(name)).unwrap();
    folder
}

fn key(plugin: &str, adapter: &str) -> RuntimeKey {
    RuntimeKey::new(plugin, adapter).unwrap()
}

/// A layout with plugin `inst` as the install folder's built-in plugin and plugins `a` and `b` in the data folder.
fn three_adapter_plugins() -> Layout {
    let layout = Layout::new(&[], &[]);
    adapter_plugin(
        layout.folders.install.as_ref().unwrap(),
        BUILTIN_PLUGIN_FOLDER,
        "inst",
        "i",
    );
    adapter_plugin(&layout.folders.data, "a", "a", "a");
    adapter_plugin(&layout.folders.data, "b", "b", "b");
    layout
}

fn scan(layout: &Layout) -> HarnessRegistry {
    HarnessRegistry::scan(&layout.folders, Trust::All)
}

fn demand_of<'a>(registry: &'a HarnessRegistry, plugin: &str) -> &'a RuntimeDemand {
    let wanted = key(plugin, &format!("{plugin}-acp"));
    registry
        .runtime_demands()
        .iter()
        .find(|d| d.key == wanted)
        .unwrap_or_else(|| panic!("{plugin}: {:?}", registry.runtime_demands()))
}

#[test]
fn a_missing_data_plugins_folder_is_a_complete_scan() {
    let layout = Layout::new(&[], &[]);
    adapter_plugin(
        layout.folders.install.as_ref().unwrap(),
        BUILTIN_PLUGIN_FOLDER,
        "inst",
        "i",
    );
    assert!(!layout.folders.data.exists(), "premise");
    let registry = scan(&layout);
    assert!(registry.scan_complete());
    assert_eq!(registry.gc_blocker(), None);
    assert_eq!(
        registry.runtime_keep_set().get(&key("inst", "inst-acp")),
        Some(&LockHash::of(&lockfile("i")))
    );
}

/// Without the install folder the built-in plugin is never seen, so its adapters cannot be in the keep set.
#[test]
fn an_unknown_install_folder_makes_the_scan_incomplete() {
    let layout = Layout::new(&[], &[]);
    adapter_plugin(&layout.folders.data, "a", "a", "a");
    let folders = PluginFolders {
        install: None,
        ..layout.folders.clone()
    };
    let registry = HarnessRegistry::scan(&folders, Trust::All);
    assert!(registry.get("a-h").is_some());
    assert!(!registry.scan_complete());
    assert!(registry
        .gc_blocker()
        .is_some_and(|why| why.contains("incomplete")));
}

#[test]
fn a_plugins_folder_that_cannot_be_opened_makes_the_scan_incomplete() {
    let layout = Layout::new(&[], &[]);
    adapter_plugin(
        layout.folders.install.as_ref().unwrap(),
        "inst",
        "inst",
        "i",
    );
    // A file where the data plugins folder should be: opening it as a folder fails, and not with NotFound.
    std::fs::write(&layout.folders.data, "").unwrap();
    let registry = scan(&layout);
    assert!(!registry.scan_complete());
    assert!(
        registry.get("inst-h").is_some(),
        "the readable folder is still scanned"
    );
}

/// A regular file beside the plugin folders is not a plugin and no error, on this OS too.
#[test]
fn a_stray_file_in_a_plugins_folder_keeps_the_scan_complete() {
    let layout = three_adapter_plugins();
    let stray = layout.folders.data.join("notes.txt");
    std::fs::write(&stray, "x").unwrap();
    let kind = std::fs::metadata(stray.join("plugin.toml"))
        .unwrap_err()
        .kind();
    println!("metadata(<file>/plugin.toml) error kind on this OS: {kind:?}");
    assert!(
        matches!(
            kind,
            std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
        ),
        "{kind:?}"
    );
    let registry = scan(&layout);
    assert!(registry.scan_complete());
    assert!(registry.get("a-h").is_some());
}

/// A link whose target is gone — as a plugin folder entry, as a plugin's `plugin.toml`, or as the plugins folder itself —
/// is an unreadable entry, not "no plugin" or "no folder".
#[test]
fn a_link_to_a_missing_target_makes_the_scan_incomplete() {
    use engram_dashboard_platform::fs::{link_dir, unlink_dir};
    let layout = three_adapter_plugins();
    let gone = layout.root.join("gone");
    // A folder link to `gone`, which is then removed; `false` = links cannot be made here.
    let dangling = |link: &Path| {
        std::fs::create_dir_all(&gone).unwrap();
        if let Err(e) = link_dir(&gone, link) {
            println!("SKIPPED: cannot make a folder link here: {e}");
            return false;
        }
        std::fs::remove_dir(&gone).unwrap();
        true
    };

    let entry = layout.folders.data.join("lnk");
    if !dangling(&entry) {
        return;
    }
    assert!(!scan(&layout).scan_complete(), "a dangling entry link");
    unlink_dir(&entry).unwrap();
    assert!(
        scan(&layout).scan_complete(),
        "premise: complete once the link is gone"
    );

    let candidate = layout.folders.data.join("c");
    std::fs::create_dir_all(&candidate).unwrap();
    let manifest_link = candidate.join("plugin.toml");
    if !dangling(&manifest_link) {
        return;
    }
    assert!(
        !scan(&layout).scan_complete(),
        "a dangling plugin.toml link"
    );
    unlink_dir(&manifest_link).unwrap();
    assert!(
        scan(&layout).scan_complete(),
        "premise: a folder without plugin.toml"
    );

    let plugins = layout.root.join("linked-plugins");
    if !dangling(&plugins) {
        return;
    }
    let folders = PluginFolders {
        data: plugins.clone(),
        ..layout.folders.clone()
    };
    assert!(
        !HarnessRegistry::scan(&folders, Trust::All).scan_complete(),
        "a dangling plugins-folder link"
    );
    unlink_dir(&plugins).unwrap();
}

/// An entry the listing returned but that is gone at its `plugin.toml` check: the listing is stale, not "no plugin".
#[test]
fn an_entry_gone_after_the_listing_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    let entry = layout.folders.data.join("a");
    let manifest = entry.join("plugin.toml");
    let _race = fail_scan_steps(move |step, path| {
        if step == ScanStep::StatManifest && path == manifest {
            std::fs::remove_dir_all(&entry).unwrap();
        }
        false
    });
    let registry = scan(&layout);
    assert!(
        registry.get("a-h").is_none(),
        "premise: the entry was removed"
    );
    assert!(!registry.scan_complete());
}

#[test]
fn a_folder_entry_that_cannot_be_read_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    assert!(scan(&layout).scan_complete(), "premise: complete unfaulted");
    let data = layout.folders.data.clone();
    let _fault = fail_scan_steps(move |step, path| step == ScanStep::ListEntry && path == data);
    let registry = scan(&layout);
    assert!(!registry.scan_complete());
    assert!(registry.get("a-h").is_none() && registry.get("inst-h").is_some());
}

#[test]
fn a_plugin_toml_that_cannot_be_checked_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    let manifest = layout.folders.data.join("a").join("plugin.toml");
    let _fault =
        fail_scan_steps(move |step, path| step == ScanStep::StatManifest && path == manifest);
    let registry = scan(&layout);
    assert!(!registry.scan_complete());
    assert!(registry.get("a-h").is_none() && registry.get("b-h").is_some());
}

/// A manifest the OS failed to read makes the scan incomplete; a manifest read whole but not valid does not, yet its
/// plugin is in error at the scan, which blocks GC.
#[test]
fn a_manifest_read_error_makes_the_scan_incomplete_but_a_bad_manifest_does_not() {
    let layout = three_adapter_plugins();
    let manifest = layout.folders.data.join("a").join("plugin.toml");
    {
        let _fault =
            fail_scan_steps(move |step, path| step == ScanStep::ReadFile && path == manifest);
        let registry = scan(&layout);
        assert!(!registry.scan_complete());
        let row = registry
            .list()
            .into_iter()
            .find(|r| r.id == "a")
            .expect("a diagnostic row");
        assert!(matches!(row.state, PluginState::Error(_)), "{row:?}");
    }
    write_manifest(&layout.folders.data.join("a"), "id = 3");
    let registry = scan(&layout);
    assert!(registry.scan_complete());
    assert!(registry.get("a-h").is_none());
    assert!(
        registry
            .gc_blocker()
            .is_some_and(|why| why.contains("a was in error at the scan")),
        "{:?}",
        registry.gc_blocker()
    );
}

#[test]
fn a_runtime_lock_that_cannot_be_read_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    let lock = layout.folders.data.join("a").join(PLUGIN_LOCK_FILE);
    let _fault = fail_scan_steps(move |step, path| step == ScanStep::ReadFile && path == lock);
    let registry = scan(&layout);
    assert!(!registry.scan_complete());
    assert_eq!(
        registry.lock_errors(),
        [],
        "an I/O failure is not a lock error"
    );
    assert!(!registry.runtime_keep_set().contains_key(&key("a", "a-acp")));
    assert!(registry.runtime_keep_set().contains_key(&key("b", "b-acp")));
    assert!(
        matches!(&demand_of(&registry, "a").lock, DemandLock::Failed(why) if why.contains(PLUGIN_LOCK_FILE)),
        "{:?}",
        demand_of(&registry, "a")
    );
}

/// A plugin folder removed after the scan but before the locks are read: its lock is not "missing" — the scan's view is
/// stale, so it is incomplete.
#[test]
fn a_plugin_folder_gone_before_the_lock_read_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    let registry = scan(&layout);
    std::fs::remove_dir_all(layout.folders.data.join("a")).unwrap();
    assert!(!registry.scan_complete());
    assert_eq!(registry.lock_errors(), []);
    assert!(matches!(
        demand_of(&registry, "a").lock,
        DemandLock::Failed(_)
    ));
}

/// An npm file the OS failed to read — the lockfile injected, or missing, or the package.json missing — makes the scan
/// incomplete; the adapter is demanded as failed and the keep set has no folder for it.
#[test]
fn an_npm_file_that_cannot_be_read_makes_the_scan_incomplete() {
    let layout = three_adapter_plugins();
    let npm = layout.folders.data.join("a").join("npm");
    let check = |registry: &HarnessRegistry| {
        assert!(!registry.scan_complete());
        assert_eq!(registry.lock_errors(), []);
        assert!(!registry.runtime_keep_set().contains_key(&key("a", "a-acp")));
        assert!(registry.runtime_keep_set().contains_key(&key("b", "b-acp")));
        assert!(
            matches!(&demand_of(registry, "a").lock, DemandLock::Failed(_)),
            "{:?}",
            demand_of(registry, "a")
        );
    };
    {
        let target = npm.join("package-lock.json");
        let _fault =
            fail_scan_steps(move |step, path| step == ScanStep::ReadFile && path == target);
        check(&scan(&layout));
    }
    let lock = std::fs::read(npm.join("package-lock.json")).unwrap();
    std::fs::remove_file(npm.join("package-lock.json")).unwrap();
    check(&scan(&layout));
    std::fs::write(npm.join("package-lock.json"), lock).unwrap();
    std::fs::remove_file(npm.join("package.json")).unwrap();
    check(&scan(&layout));
}

/// An npm pair read whole but refused by the agent's validator: the adapter is demanded as failed and reported, but its
/// folder is known from the bytes, so it stays in the keep set and GC is not blocked.
#[test]
fn an_npm_pair_that_fails_validation_is_kept_and_reported_without_blocking_gc() {
    for (lock, why) in [
        (b"not json".to_vec(), "JSON"),
        (
            String::from_utf8(lockfile("a"))
                .unwrap()
                .replace("\"lockfileVersion\":3", "\"lockfileVersion\":2")
                .into_bytes(),
            "lockfileVersion",
        ),
    ] {
        let layout = three_adapter_plugins();
        std::fs::write(
            layout
                .folders
                .data
                .join("a")
                .join("npm")
                .join("package-lock.json"),
            &lock,
        )
        .unwrap();
        let registry = scan(&layout);
        assert!(registry.scan_complete(), "{why}");
        assert!(
            matches!(
                registry.lock_errors(),
                [LockIssue { plugin, problem: LockProblem::NpmRefused(text) }] if plugin == "a" && text.contains(why)
            ),
            "{why}: {:?}",
            registry.lock_errors()
        );
        assert_eq!(
            registry.runtime_keep_set().get(&key("a", "a-acp")),
            Some(&LockHash::of(&lock)),
            "{why}"
        );
        assert!(
            matches!(&demand_of(&registry, "a").lock, DemandLock::Failed(text) if text.contains(why)),
            "{why}"
        );
        assert_eq!(registry.gc_blocker(), None, "{why}");
    }
}

/// A lock read whole but refused or not valid is a lock error, not an incomplete scan: unknown key, the named adapter
/// missing, over the read cap, a folder in the lock's place.
#[test]
fn a_lock_that_is_not_valid_is_a_lock_error_and_the_scan_stays_complete() {
    let valid = "[adapters.a-acp]\ndir = \"npm\"\nbin = \"node_modules/x/index.js\"\n";
    for (case, why) in [
        (format!("{valid}extra = 1\n"), "unknown key"),
        (valid.replace("a-acp", "other"), "names no adapter"),
        (format!("{valid}#{}\n", "x".repeat(64 * 1024)), "limit"),
        (String::new(), "not a regular file"),
    ] {
        let layout = three_adapter_plugins();
        let lock = layout.folders.data.join("a").join(PLUGIN_LOCK_FILE);
        if case.is_empty() {
            std::fs::remove_file(&lock).unwrap();
            std::fs::create_dir_all(&lock).unwrap();
        } else {
            std::fs::write(&lock, &case).unwrap();
        }
        let registry = scan(&layout);
        assert!(registry.scan_complete(), "{why}");
        assert!(
            matches!(
                registry.lock_errors(),
                [LockIssue { plugin, problem: LockProblem::Invalid(text) }] if plugin == "a" && text.contains(why)
            ),
            "{why}: {:?}",
            registry.lock_errors()
        );
        assert!(
            !registry.runtime_keep_set().contains_key(&key("a", "a-acp")),
            "{why}"
        );
        assert!(
            matches!(demand_of(&registry, "a").lock, DemandLock::Failed(_)),
            "{why}"
        );
    }
}

/// A plugin that names an adapter but ships no lock is reported missing (which blocks GC), and its adapter demanded as
/// missing; a plugin whose chat is a command needs no lock.
#[test]
fn a_plugin_without_a_runtime_lock_is_missing_and_a_command_only_plugin_needs_none() {
    let layout = Layout::new(&[], &[]);
    let folder = adapter_plugin(&layout.folders.data, "a", "a", "a");
    std::fs::remove_file(folder.join(PLUGIN_LOCK_FILE)).unwrap();
    write_manifest(
        &layout.folders.data.join("c"),
        "id = \"c\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"c-h\"\nname = \"C\"\n\
         [agent_harnesses.chat]\ncommand = \"c-acp\"\n",
    );
    let registry = scan(&layout);
    assert!(registry.scan_complete());
    assert_eq!(
        registry.lock_errors(),
        [LockIssue {
            plugin: "a".to_owned(),
            problem: LockProblem::Missing
        }]
    );
    assert_eq!(
        registry.gc_blocker().as_deref(),
        Some("plugin a has no runtime lock")
    );
    assert!(registry.runtime_keep_set().is_empty());
    let demands = registry.runtime_demands();
    assert_eq!(demands.len(), 1, "{demands:?}");
    assert_eq!(demands[0].key, key("a", "a-acp"));
    assert_eq!(demands[0].lock, DemandLock::Missing);
}

/// A runtime lock that is a link to nothing, or a plugin folder removed between opening it and opening its lock, is a
/// broken or stale view (incomplete), not a plugin without a lock.
#[test]
fn a_lock_not_plainly_absent_makes_the_scan_incomplete_not_missing() {
    use engram_dashboard_platform::fs::link_dir;
    let layout = three_adapter_plugins();
    let folder = layout.folders.data.join("a");
    let lock = folder.join(PLUGIN_LOCK_FILE);
    {
        let target = lock.clone();
        let gone = folder.clone();
        let _race = fail_scan_steps(move |step, path| {
            if step == ScanStep::ReadFile && path == target {
                std::fs::remove_dir_all(&gone).unwrap();
            }
            false
        });
        let registry = scan(&layout);
        assert!(!registry.scan_complete(), "a folder gone at the lock read");
        assert_eq!(registry.lock_errors(), []);
    }

    let layout = three_adapter_plugins();
    let lock = layout.folders.data.join("a").join(PLUGIN_LOCK_FILE);
    let gone = layout.root.join("gone");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir_all(&gone).unwrap();
    if let Err(e) = link_dir(&gone, &lock) {
        println!("SKIPPED: cannot make a folder link here: {e}");
        return;
    }
    std::fs::remove_dir(&gone).unwrap();
    let registry = scan(&layout);
    assert!(!registry.scan_complete(), "a lock link to nothing");
    assert_eq!(registry.lock_errors(), []);
    engram_dashboard_platform::fs::unlink_dir(&lock).unwrap();
}

/// A complete scan that admitted no built-in plugin (an empty install folder) blocks GC: the built-in adapters would
/// otherwise be missing from the keep set.
#[test]
fn no_admitted_builtin_plugin_blocks_gc() {
    let layout = Layout::new(&[], &[]);
    std::fs::create_dir_all(layout.folders.install.as_ref().unwrap()).unwrap();
    adapter_plugin(&layout.folders.data, "a", "a", "a");
    let registry = scan(&layout);
    assert!(registry.scan_complete());
    assert_eq!(registry.lock_errors(), []);
    assert_eq!(
        registry.gc_blocker().as_deref(),
        Some("the scan admitted no built-in plugin")
    );
}

/// A follow-up probe that fails with anything but NotFound is a failed scan step, never "absent": the plugins folder, a
/// folder's `plugin.toml`, and a plugin's runtime lock.
#[test]
fn a_probe_that_fails_makes_the_scan_incomplete_not_absent() {
    let probe_fails = |target: PathBuf| {
        fail_scan_steps(move |step, path| step == ScanStep::Probe && path == target)
    };

    let layout = three_adapter_plugins();
    let missing = layout.root.join("no-plugins");
    let folders = PluginFolders {
        data: missing.clone(),
        ..layout.folders.clone()
    };
    assert!(
        HarnessRegistry::scan(&folders, Trust::All).scan_complete(),
        "premise"
    );
    {
        let _fault = probe_fails(missing);
        assert!(
            !HarnessRegistry::scan(&folders, Trust::All).scan_complete(),
            "plugins folder"
        );
    }

    std::fs::create_dir_all(layout.folders.data.join("c")).unwrap();
    assert!(scan(&layout).scan_complete(), "premise");
    {
        let _fault = probe_fails(layout.folders.data.join("c").join("plugin.toml"));
        assert!(!scan(&layout).scan_complete(), "plugin.toml");
    }

    let lock = layout.folders.data.join("a").join(PLUGIN_LOCK_FILE);
    std::fs::remove_file(&lock).unwrap();
    assert!(
        matches!(
            scan(&layout).lock_errors(),
            [LockIssue {
                problem: LockProblem::Missing,
                ..
            }]
        ),
        "premise"
    );
    let _fault = probe_fails(lock);
    let registry = scan(&layout);
    assert!(!registry.scan_complete(), "runtime lock");
    assert_eq!(registry.lock_errors(), []);
}

/// An npm file the read refuses (a folder in its place, or over the 4 MiB cap) is a blocking lock error: no keep entry,
/// so GC must not run.
#[test]
fn an_npm_file_refused_at_the_read_blocks_gc() {
    for why in ["not a regular file", "limit"] {
        let layout = three_adapter_plugins();
        let lockfile = layout
            .folders
            .data
            .join("a")
            .join("npm")
            .join("package-lock.json");
        if why == "limit" {
            std::fs::write(&lockfile, vec![b' '; 4 * 1024 * 1024 + 1]).unwrap();
        } else {
            std::fs::remove_file(&lockfile).unwrap();
            std::fs::create_dir_all(&lockfile).unwrap();
        }
        let registry = scan(&layout);
        assert!(registry.scan_complete(), "{why}");
        assert!(
            matches!(
                registry.lock_errors(),
                [LockIssue { plugin, problem: LockProblem::Invalid(text) }] if plugin == "a" && text.contains(why)
            ),
            "{why}: {:?}",
            registry.lock_errors()
        );
        assert!(
            !registry.runtime_keep_set().contains_key(&key("a", "a-acp")),
            "{why}"
        );
        assert!(
            registry
                .gc_blocker()
                .is_some_and(|w| w.contains("plugin a runtime lock")),
            "{why}: {:?}",
            registry.gc_blocker()
        );
    }
}

/// GC is blocked only by what the scan saw: a module load error after the scan leaves an admitted plugin's adapters in
/// the keep set and does not block it.
#[test]
fn a_module_load_error_after_the_scan_does_not_block_gc() {
    let layout = three_adapter_plugins();
    let folder = layout.folders.data.join("w");
    write_manifest(
        &folder,
        "id = \"w\"\nversion = \"1\"\napi = \"0.1.0\"\nwasm = \"plugin.wasm\"\n[[agent_harnesses]]\nid = \"w-h\"\nname = \"W\"\n",
    );
    let registry = scan(&layout);
    registry.fail_loading("test: the module did not load");
    assert!(matches!(
        registry.get("w-h").unwrap().state(),
        PluginState::Error(_)
    ));
    assert_eq!(registry.gc_blocker(), None);
}

/// The keep set holds every admitted plugin's current lockfile hash — a not-trusted plugin's too — while demands come
/// from trusted plugins only (ADR-0453), each carrying the same hash; a plugin refused for a taken id adds nothing.
#[test]
fn the_keep_set_covers_every_admitted_plugin_and_demands_come_only_from_trusted_ones() {
    let layout = Layout::new(&[], &[]);
    let builtin = adapter_plugin(
        layout.folders.install.as_ref().unwrap(),
        BUILTIN_PLUGIN_FOLDER,
        "bi",
        "builtin",
    );
    adapter_plugin(&layout.folders.data, "third", "third", "third");
    adapter_plugin(&layout.folders.data, "z-copy", "third", "copy");
    let registry = HarnessRegistry::scan(&layout.folders, Trust::BuiltinOnly);
    assert_eq!(
        registry.get("third-h").unwrap().state(),
        PluginState::Disabled(NOT_TRUSTED.to_owned())
    );
    assert!(registry.scan_complete());
    assert_eq!(registry.lock_errors(), []);
    assert_eq!(
        registry
            .runtime_keep_set()
            .clone()
            .into_iter()
            .collect::<Vec<_>>(),
        [
            (key("bi", "bi-acp"), LockHash::of(&lockfile("builtin"))),
            (key("third", "third-acp"), LockHash::of(&lockfile("third"))),
        ]
    );
    let demands = registry.runtime_demands();
    assert_eq!(demands.len(), 1, "{demands:?}");
    assert_eq!(demands[0].key, key("bi", "bi-acp"));
    assert_eq!(demands[0].plugin_dir, builtin);
    assert!(
        matches!(&demands[0].lock, DemandLock::Locked { adapter, lock_hash, .. }
            if adapter.dir == "npm" && adapter.omit_optional && *lock_hash == LockHash::of(&lockfile("builtin"))),
        "{demands:?}"
    );

    let all = HarnessRegistry::scan(&layout.folders, Trust::All);
    let keys: Vec<&RuntimeKey> = all.runtime_demands().iter().map(|d| &d.key).collect();
    assert_eq!(keys, [&key("bi", "bi-acp"), &key("third", "third-acp")]);
}

/// Told the run is a release, the registry marks the built-in plugin's demands bundled-only and no other plugin's; untold,
/// every demand may download. The marking holds even when the demands were read before it (ADR-0516).
#[test]
fn only_the_builtin_plugins_demands_are_bundled_only_and_only_when_told() {
    let layout = Layout::new(&[], &[]);
    adapter_plugin(
        layout.folders.install.as_ref().unwrap(),
        BUILTIN_PLUGIN_FOLDER,
        "bi",
        "builtin",
    );
    adapter_plugin(&layout.folders.data, "third", "third", "third");
    let sources = |registry: &HarnessRegistry| {
        registry
            .runtime_demands()
            .iter()
            .map(|d| (d.key.clone(), d.source))
            .collect::<Vec<_>>()
    };
    let (bi, third) = (key("bi", "bi-acp"), key("third", "third-acp"));
    assert_eq!(
        sources(&HarnessRegistry::scan(&layout.folders, Trust::All)),
        [
            (bi.clone(), DemandSource::MayDownload),
            (third.clone(), DemandSource::MayDownload)
        ]
    );
    let read_first = HarnessRegistry::scan(&layout.folders, Trust::All);
    assert_eq!(read_first.runtime_demands().len(), 2);
    assert_eq!(
        sources(&read_first.with_bundled_builtin(true)),
        [
            (bi, DemandSource::BundledOnly),
            (third, DemandSource::MayDownload)
        ]
    );
}

/// The built-in plugin as committed: every chat adapter its manifest names has a lock entry and an npm pair that passes
/// validation, so the daemon's scan demands and keeps each of them and GC is not blocked.
#[test]
fn every_chat_adapter_of_the_builtin_manifest_has_a_lock_entry_and_a_lockfile() {
    let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins");
    let builtin = plugins.join(BUILTIN_PLUGIN_FOLDER);
    let manifest = engram_dashboard_plugin_host::manifest::parse_manifest(
        &std::fs::read_to_string(builtin.join("plugin.toml")).unwrap(),
    )
    .unwrap();
    let named: std::collections::BTreeSet<&str> = manifest
        .agent_harnesses
        .iter()
        .filter_map(|h| h.chat.as_ref()?.adapter.as_deref())
        .collect();
    assert_eq!(named.len(), 2, "{named:?}");
    let scratch = Layout::new(&[], &[]);
    let folders = PluginFolders {
        install: Some(plugins),
        data: scratch.folders.data.clone(),
        data_root: scratch.folders.data_root.clone(),
    };
    let registry = HarnessRegistry::scan(&folders, Trust::BuiltinOnly);
    assert_eq!(registry.gc_blocker(), None);
    let demands = registry.runtime_demands();
    assert_eq!(
        demands
            .iter()
            .map(|d| d.key.adapter())
            .collect::<std::collections::BTreeSet<_>>(),
        named
    );
    for demand in demands {
        assert_eq!(demand.key.plugin(), manifest.id);
        let DemandLock::Locked {
            adapter, lock_hash, ..
        } = &demand.lock
        else {
            panic!("{demand:?}");
        };
        let lockfile = std::fs::read(builtin.join(&adapter.dir).join("package-lock.json")).unwrap();
        assert_eq!(*lock_hash, LockHash::of(&lockfile), "{demand:?}");
        assert_eq!(
            registry.runtime_keep_set().get(&demand.key),
            Some(lock_hash),
            "{demand:?}"
        );
    }
}
