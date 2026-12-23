//! The fake ACP agent (`src/bin/fake_acp`) against a hand-rolled JSON-RPC driver: each script feature at least once, so the
//!   link's tests can rely on the format. Real processes and real time: the delay and stall tests assert a lower bound of
//!   elapsed time, and the never-read test relies on the fake's own 300 ms between its reader and a rule thread; every
//!   other real-time limit is a hang guard.
#![cfg(feature = "test-support")]

mod support {
    pub mod fake_acp;
}

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ExitStatus};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use engram_dashboard_base::testing::wait_until;
use engram_dashboard_platform::process::{
    pid_alive, process_start, terminate_if_same, ProcessStart,
};
use serde_json::{json, Value};
use support::fake_acp::*;

const FAKE: &str = env!("CARGO_BIN_EXE_engram-fake-acp");

/// Hang guard for one awaited line or exit.
const GUARD: Duration = Duration::from_secs(20);

/// A folder of its own per test, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-fake-acp-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The stderr line prefix of a process the fake started.
const PID_LINE: &str = "fake-acp: pid ";

/// (pid, start) from `fake-acp: pid <tag> <pid> <start>`; none for a start the fake could not read (`-`), so that pid is
///   never ended.
fn reported_child(line: &str) -> Option<(u32, u64)> {
    let (rest, start) = line.strip_prefix(PID_LINE)?.rsplit_once(' ')?;
    let (_, pid) = rest.rsplit_once(' ')?;
    Some((pid.parse().ok()?, start.parse().ok()?))
}

/// The client side: writes lines to the fake, reads its stdout lines (JSON, or a string for a line that is not) and stderr.
struct Peer {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Value>,
    /// Every stdout line read so far.
    seen: Vec<Value>,
    stderr: Arc<Mutex<String>>,
    /// (pid, start time) of every process the fake reported on stderr with a start time its spawner read — ended on drop, so a
    ///   failing test leaves no child behind, and a pid reused since cannot be hit.
    children: Arc<Mutex<Vec<(u32, u64)>>>,
    _scratch: Scratch,
}

impl Peer {
    fn start(script: &Script) -> Self {
        let scratch = Scratch::new();
        Self::start_in(scratch, script)
    }

    fn start_in(scratch: Scratch, script: &Script) -> Self {
        let path = scratch.path("script.json");
        script.write_to(&path);
        let mut child = command(Path::new(FAKE), &path).spawn().unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { return };
                let value = serde_json::from_str(&line).unwrap_or(Value::String(line));
                if tx.send(value).is_err() {
                    return;
                }
            }
        });
        let stderr = Arc::new(Mutex::new(String::new()));
        let children = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&stderr);
        let started = Arc::clone(&children);
        let pipe = child.stderr.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(pipe).lines() {
                let Ok(line) = line else { return };
                if let Some(child) = reported_child(&line) {
                    started.lock().unwrap().push(child);
                }
                let mut text = sink.lock().unwrap();
                text.push_str(&line);
                text.push('\n');
            }
        });
        Self {
            child,
            stdin,
            lines,
            seen: Vec::new(),
            stderr,
            children,
            _scratch: scratch,
        }
    }

    fn send(&mut self, message: Value) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn send_raw(&mut self, text: &str) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        stdin.write_all(text.as_bytes()).unwrap();
        stdin.flush().unwrap();
    }

    /// The messages as lines in one write, so the fake finds them all in the pipe at once.
    fn send_together(&mut self, messages: &[Value]) {
        let text: String = messages.iter().map(|m| format!("{m}\n")).collect();
        self.send_raw(&text);
    }

    fn request(&mut self, id: i64, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    fn answer(&mut self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn next(&mut self) -> Value {
        let line = self
            .lines
            .recv_timeout(GUARD)
            .unwrap_or_else(|_| panic!("no line from the fake; stderr: {}", self.stderr()));
        self.seen.push(line.clone());
        line
    }

    /// Waits up to `limit` for the fake's stdout to end; the lines read meanwhile go to `seen`.
    fn stdout_ends_within(&mut self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => self.seen.push(line),
                Err(mpsc::RecvTimeoutError::Disconnected) => return true,
                Err(mpsc::RecvTimeoutError::Timeout) => return false,
            }
        }
    }

    /// Waits until stderr holds `text`.
    fn stderr_shows(&self, text: &str) -> bool {
        wait_until(GUARD, || self.stderr().contains(text))
    }

    /// The next line that answers request `id`; earlier lines are returned with it.
    fn until_response(&mut self, id: i64) -> (Vec<Value>, Value) {
        let mut before = Vec::new();
        loop {
            let line = self.next();
            if line.get("method").is_none() && line["id"] == json!(id) {
                return (before, line);
            }
            before.push(line);
        }
    }

    fn close_stdin(&mut self) {
        self.stdin = None;
    }

    fn wait_exit(&mut self) -> ExitStatus {
        let deadline = Instant::now() + GUARD;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "the fake did not exit; stderr: {}",
                self.stderr()
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn stderr(&self) -> String {
        self.stderr.lock().unwrap().clone()
    }

    /// The start time the fake reported for `pid`; panics when it reports none.
    fn reported_start(&self, pid: u32) -> u64 {
        let find = || {
            self.children
                .lock()
                .unwrap()
                .iter()
                .find(|(p, _)| *p == pid)
                .map(|(_, start)| *start)
        };
        assert!(
            wait_until(GUARD, || find().is_some()),
            "no start time reported for pid {pid}: {}",
            self.stderr()
        );
        find().unwrap()
    }

    /// Ends a reported child by its reported start time.
    fn end_child(&self, pid: u32) {
        let _ = terminate_if_same(pid, self.reported_start(pid));
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        for (pid, start) in self.children.lock().unwrap().iter() {
            let _ = terminate_if_same(*pid, *start);
        }
    }
}

fn caps() -> Value {
    capabilities(true, true, true, false, true)
}

#[test]
fn each_request_gets_its_scripted_result_error_delay_or_silence() {
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps()))])
        .on_nth("session/new", 1, vec![error(-32602, "bad params")])
        .on_nth(
            "session/new",
            2,
            vec![sleep(200), respond(new_session_result("s2"))],
        )
        .on("session/set_config_option", vec![])
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", None))],
        );
    let mut peer = Peer::start(&script);

    peer.request(1, "initialize", json!({ "protocolVersion": 1 }));
    let (_, init) = peer.until_response(1);
    assert_eq!(init["result"]["protocolVersion"], 1);
    assert_eq!(init["result"]["agentCapabilities"]["loadSession"], true);

    peer.request(
        2,
        "session/set_config_option",
        json!({ "sessionId": "s2", "configId": "m", "value": "v" }),
    );
    peer.request(3, "session/new", json!({ "cwd": ".", "mcpServers": [] }));
    let (_, first) = peer.until_response(3);
    assert_eq!(first["error"]["code"], -32602);
    assert_eq!(first["error"]["message"], "bad params");

    let sent = Instant::now();
    peer.request(4, "session/new", json!({ "cwd": ".", "mcpServers": [] }));
    let (_, second) = peer.until_response(4);
    assert!(
        sent.elapsed() >= Duration::from_millis(200),
        "answered after the scripted sleep"
    );
    assert_eq!(second["result"]["sessionId"], "s2");

    peer.request(
        5,
        "session/load",
        json!({ "sessionId": "s2", "cwd": ".", "mcpServers": [] }),
    );
    let (_, unmatched) = peer.until_response(5);
    assert_eq!(unmatched["error"]["code"], -32601, "an unmatched request");

    peer.request(
        6,
        "session/prompt",
        json!({ "sessionId": "s2", "prompt": [] }),
    );
    peer.until_response(6);
    peer.close_stdin();
    assert!(peer.stdout_ends_within(GUARD));
    assert!(
        peer.seen
            .iter()
            .all(|line| line.get("method").is_some() || line["id"] != json!(2)),
        "the config option, sent before every request answered since, stays unanswered: {:?}",
        peer.seen
    );
}

#[test]
fn a_stderr_action_writes_one_line_with_values() {
    let script = Script::new().on(
        "initialize",
        vec![
            stderr_line(concat(vec![json!("saw "), echo("/params/protocolVersion")])),
            respond(initialize_result(caps())),
        ],
    );
    let mut peer = Peer::start(&script);
    peer.request(1, "initialize", json!({ "protocolVersion": 1 }));
    peer.until_response(1);
    assert!(peer.stderr_shows("saw 1"), "{}", peer.stderr());
}

#[test]
fn only_the_first_run_to_claim_a_path_takes_the_then_branch() {
    let scratch = Scratch::new();
    let mark = scratch.path("mark");
    let script = Script::new().on(
        "session/prompt",
        vec![claim(
            &mark,
            vec![respond(prompt_result("end_turn", None))],
            vec![respond(prompt_result("refusal", None))],
        )],
    );
    let script_path = scratch.path("script.json");
    script.write_to(&script_path);
    let mut first = Peer::start_in(scratch, &script);
    first.request(
        1,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    assert_eq!(
        first.until_response(1).1["result"]["stopReason"],
        "end_turn"
    );
    // A second process on the same script, as a restarted adapter is.
    let mut second = command(Path::new(FAKE), &script_path).spawn().unwrap();
    let mut stdin = second.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "session/prompt", "params": { "sessionId": "s", "prompt": [] } })
    )
    .unwrap();
    drop(stdin);
    let mut line = String::new();
    BufReader::new(second.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let answer: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(answer["result"]["stopReason"], "refusal");
    assert!(second.wait().unwrap().success());
    first.request(
        2,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    assert_eq!(
        first.until_response(2).1["result"]["stopReason"],
        "refusal",
        "the path exists for the first run too"
    );
}

#[test]
fn a_rule_waits_for_its_gate_file() {
    let scratch = Scratch::new();
    let gate = scratch.path("gate");
    let script = Script::new().on(
        "session/prompt",
        vec![wait_file(&gate), respond(prompt_result("end_turn", None))],
    );
    let mut peer = Peer::start_in(scratch, &script);
    peer.request(
        1,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    peer.request(2, "session/load", json!({ "sessionId": "s" }));
    let (before, _) = peer.until_response(2);
    assert!(
        before.iter().all(|line| line["id"] != json!(1)),
        "the prompt is not answered while its gate is closed: {before:?}"
    );
    std::fs::write(&gate, b"").unwrap();
    let (_, answer) = peer.until_response(1);
    assert_eq!(answer["result"]["stopReason"], "end_turn");
}

#[test]
fn updates_go_out_before_and_after_a_response_in_script_order() {
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps()))])
        .on(
            "session/load",
            vec![
                update(user_chunk("earlier question")),
                update(message_chunk(json!("earlier answer"))),
                respond(json!({})),
                update(usage_update(json!({ "vendor": { "used": 3 } }))),
            ],
        )
        .on(
            "session/prompt",
            vec![
                update(mcp_startup_failed("engram")),
                update_in("explicit", thought_chunk("thinking")),
                respond(prompt_result("end_turn", Some((10, 4)))),
            ],
        );
    let mut peer = Peer::start(&script);
    peer.request(1, "initialize", json!({}));
    peer.until_response(1);

    peer.request(
        2,
        "session/load",
        json!({ "sessionId": "old-7", "cwd": ".", "mcpServers": [] }),
    );
    let (history, loaded) = peer.until_response(2);
    assert_eq!(loaded["result"], json!({}));
    let kinds: Vec<&Value> = history
        .iter()
        .map(|l| &l["params"]["update"]["sessionUpdate"])
        .collect();
    assert_eq!(
        kinds,
        [&json!("user_message_chunk"), &json!("agent_message_chunk")]
    );
    assert!(history
        .iter()
        .all(|l| l["method"] == "session/update" && l["params"]["sessionId"] == "old-7"));
    let after = peer.next();
    assert_eq!(after["params"]["update"]["sessionUpdate"], "usage_update");
    assert_eq!(after["params"]["update"]["_meta"]["vendor"]["used"], 3);

    peer.request(
        3,
        "session/prompt",
        json!({ "sessionId": "old-7", "prompt": [] }),
    );
    let (updates, done) = peer.until_response(3);
    assert_eq!(
        updates[0]["params"]["update"]["title"],
        "mcp__engram__startup"
    );
    assert_eq!(updates[0]["params"]["update"]["status"], "failed");
    assert_eq!(updates[1]["params"]["sessionId"], "explicit");
    assert_eq!(done["result"]["stopReason"], "end_turn");
    assert_eq!(done["result"]["usage"]["inputTokens"], 10);
}

#[test]
fn a_burst_of_agent_requests_is_numbered_and_the_answers_are_recorded() {
    let scratch = Scratch::new();
    let record = scratch.path("record.jsonl");
    let script = Script::new().record(&record).on(
        "session/prompt",
        vec![
            requests(
                "session/request_permission",
                permission_request(
                    echo("/params/sessionId"),
                    json!("call-1"),
                    &[("ok", "allow_once"), ("no", "reject_once")],
                ),
                3,
            ),
            wait_answers(3),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let mut peer = Peer::start_in(scratch, &script);
    peer.request(
        1,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    let asks: Vec<Value> = (0..3).map(|_| peer.next()).collect();
    for (n, ask) in asks.iter().enumerate() {
        assert_eq!(ask["method"], "session/request_permission");
        assert_eq!(ask["id"], json!(n + 1));
        assert_eq!(ask["params"]["sessionId"], "s");
        assert_eq!(ask["params"]["options"][1]["kind"], "reject_once");
    }
    for ask in &asks {
        peer.answer(
            &ask["id"],
            json!({ "outcome": { "outcome": "selected", "optionId": "ok" } }),
        );
    }
    let (between, done) = peer.until_response(1);
    assert!(between.is_empty(), "{between:?}");
    assert_eq!(done["result"]["stopReason"], "end_turn");

    let recorded: Vec<Value> = std::fs::read_to_string(&record)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        recorded.len(),
        4,
        "the prompt and three answers: {recorded:?}"
    );
    assert_eq!(recorded[0]["msg"]["method"], "session/prompt");
    for (n, entry) in recorded[1..].iter().enumerate() {
        assert_eq!(entry["n"], json!(n + 2));
        assert_eq!(entry["msg"]["id"], json!(n + 1));
        assert_eq!(entry["msg"]["result"]["outcome"]["optionId"], "ok");
    }
}

#[test]
fn a_rule_can_answer_an_earlier_request_or_wait_for_another_message() {
    let script = Script::new()
        .on_nth("session/prompt", 1, vec![])
        .on_nth(
            "session/prompt",
            2,
            vec![
                wait_for("session/cancel", 2),
                respond(prompt_result("end_turn", None)),
            ],
        )
        .on_nth(
            "session/cancel",
            1,
            vec![respond_to(
                "session/prompt",
                prompt_result("cancelled", None),
            )],
        );
    let mut peer = Peer::start(&script);
    peer.request(
        1,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    peer.notify("session/cancel", json!({ "sessionId": "s" }));
    let (_, cancelled) = peer.until_response(1);
    assert_eq!(cancelled["result"]["stopReason"], "cancelled");

    peer.request(
        2,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    peer.notify("session/cancel", json!({ "sessionId": "s" }));
    let (_, ended) = peer.until_response(2);
    assert_eq!(
        ended["result"]["stopReason"], "end_turn",
        "answered once the second cancel arrived"
    );
}

#[test]
fn the_reader_stays_away_from_stdin_for_the_scripted_time() {
    let script = Script::new()
        .stop_reading_ms(300)
        .rule(
            Rule::on("initialize")
                .stop_reading_ms(300)
                .actions(vec![respond(json!({}))]),
        )
        .on("session/new", vec![respond(new_session_result("s"))]);
    let started = Instant::now();
    let mut peer = Peer::start(&script);
    peer.request(1, "initialize", json!({}));
    peer.request(2, "session/new", json!({}));
    peer.until_response(1);
    assert!(
        started.elapsed() >= Duration::from_millis(300),
        "the first read waited for the top-level stall"
    );
    peer.until_response(2);
    assert!(
        started.elapsed() >= Duration::from_millis(600),
        "the line after initialize waited for the rule's stall as well"
    );
}

#[test]
fn a_peer_that_stops_reading_forever_reads_nothing_after_the_matched_line() {
    // Both requests and the EOF are in the pipe before the fake reads them. A reader that went on would answer the second
    //   request itself (-32601) at once, before the first rule's reply 300 ms later.
    let script = Script::new().rule(Rule::on("initialize").stop_reading_forever().actions(vec![
        sleep(300),
        respond(json!({})),
        sleep(300),
        exit(7),
    ]));
    let mut peer = Peer::start(&script);
    peer.send_together(&[
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "session/new", "params": {} }),
    ]);
    peer.close_stdin();
    assert_eq!(peer.next()["id"], 1, "the second request was not read");
    assert_eq!(
        peer.wait_exit().code(),
        Some(7),
        "stdin's end was not read either"
    );
    assert!(peer.stdout_ends_within(GUARD));
    assert!(
        peer.seen.iter().all(|line| line["id"] != json!(2)),
        "{:?}",
        peer.seen
    );
}

/// Long enough that no child ends by itself during a test; the tests end them by pid.
const CHILD_LIFE_MS: u64 = 120_000;

#[test]
fn children_grandchildren_and_programs_are_spawned_and_reported() {
    let fake = Path::new(FAKE);
    let life = CHILD_LIFE_MS.to_string();
    let program_plan = format!(r#"{{"sleep_ms":{life}}}"#);
    let script = Script::new().on(
        "session/new",
        vec![
            spawn_plan("long", plan(CHILD_LIFE_MS, vec![]), &[]),
            spawn_plan(
                "parent",
                plan(0, vec![plan_child("orphan", plan(CHILD_LIFE_MS, vec![]))]),
                &[],
            ),
            spawn_plan(
                "named",
                plan(CHILD_LIFE_MS, vec![]),
                &["codex.exe", "app-server"],
            ),
            spawn_program("program", fake, &["--child", &program_plan]),
            respond(json!({
                "sessionId": "s",
                "_meta": { "pids": {
                    "long": pid("long"), "parent": pid("parent"), "orphan": pid("orphan"),
                    "named": pid("named"), "program": pid("program"),
                } },
            })),
        ],
    );
    let mut peer = Peer::start(&script);
    peer.request(1, "session/new", json!({}));
    let (_, reply) = peer.until_response(1);
    let pids = &reply["result"]["_meta"]["pids"];
    let pid_of = |tag: &str| -> u32 {
        pids[tag]
            .as_u64()
            .unwrap_or_else(|| panic!("no pid for {tag}: {pids}")) as u32
    };
    for tag in ["long", "parent", "orphan", "named", "program"] {
        let line = format!("fake-acp: pid {tag} {} ", pid_of(tag));
        assert!(peer.stderr_shows(&line), "{line}: {}", peer.stderr());
    }
    assert!(
        wait_until(GUARD, || !pid_alive(pid_of("parent"))),
        "the parent exits once it has started its child"
    );
    for tag in ["long", "orphan", "named", "program"] {
        assert!(
            pid_alive(pid_of(tag)),
            "{tag} is alive, the orphan past its parent"
        );
        assert_eq!(
            process_start(pid_of(tag)),
            ProcessStart::Known(peer.reported_start(pid_of(tag))),
            "{tag}: the spawner reported the live process's start time"
        );
    }
    for tag in ["long", "orphan", "named", "program"] {
        peer.end_child(pid_of(tag));
        assert!(
            wait_until(GUARD, || !pid_alive(pid_of(tag))),
            "{tag} ended by pid"
        );
    }
}

#[test]
fn a_child_can_hold_the_clients_stdout_open_until_it_ends() {
    let script = Script::new().on(
        "initialize",
        vec![
            spawn_plan("long", plan(CHILD_LIFE_MS, vec![]), &[]),
            respond(json!({ "pid": pid("long") })),
            exit(0),
        ],
    );
    let mut peer = Peer::start(&script);
    peer.request(1, "initialize", json!({}));
    let (_, reply) = peer.until_response(1);
    let child = reply["result"]["pid"].as_u64().expect("the child's pid") as u32;
    assert_eq!(peer.wait_exit().code(), Some(0));
    let ended_first = peer.stdout_ends_within(Duration::from_millis(500));
    assert!(pid_alive(child), "the child outlived the check");
    // Measured, not asserted: on Windows the child inherits the fake's stdio handles, so stdout stays open while it lives.
    eprintln!("stdout ended within 500 ms of the fake's exit while its child lived: {ended_first}");
    peer.end_child(child);
    assert!(
        ended_first || peer.stdout_ends_within(GUARD),
        "stdout ends once the child is gone"
    );
}

#[test]
fn the_fake_exits_with_the_scripted_code_or_crashes_at_a_step() {
    let mut exits = Peer::start(&Script::new().on("initialize", vec![respond(json!({})), exit(5)]));
    exits.request(1, "initialize", json!({}));
    exits.until_response(1);
    assert_eq!(exits.wait_exit().code(), Some(5));

    let mut crashes = Peer::start(&Script::new().on("initialize", vec![crash()]));
    crashes.request(1, "initialize", json!({}));
    let status = crashes.wait_exit();
    assert!(!status.success(), "{status:?}");
    assert_ne!(
        status.code(),
        Some(2),
        "a crash, not a script error: {status:?}"
    );
}

#[test]
fn values_the_client_sent_are_echoed_into_payloads() {
    let marker = "MRK7issued-token";
    let script = Script::new()
        .on("session/new", vec![respond(new_session_result("s"))])
        .on(
            "session/prompt",
            vec![
                update(message_chunk(concat(vec![
                    json!("token="),
                    echo_from("session/new", "/params/mcpServers/0/headers/0/value"),
                    json!(" n="),
                    json!(3),
                ]))),
                error_with(
                    -32000,
                    concat(vec![
                        json!("rejected "),
                        echo_from("session/new", "/params/mcpServers/0/headers/0/value"),
                    ]),
                ),
            ],
        );
    let mut peer = Peer::start(&script);
    peer.request(
        1,
        "session/new",
        json!({ "cwd": ".", "mcpServers": [{ "type": "http", "name": "engram", "url": "http://x", "headers": [{ "name": "Authorization", "value": marker }] }] }),
    );
    peer.until_response(1);
    peer.request(
        2,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [] }),
    );
    let (updates, failed) = peer.until_response(2);
    assert_eq!(
        updates[0]["params"]["update"]["content"]["text"],
        format!("token={marker} n=3")
    );
    assert_eq!(failed["error"]["message"], format!("rejected {marker}"));
    assert_eq!(
        updates[0]["params"]["sessionId"], "s",
        "the trigger's session"
    );
}

#[test]
fn raw_lines_notifications_and_on_eof_actions_go_out_as_scripted() {
    let script = Script::new()
        .ignore_unmatched()
        .on_start(vec![notify("_fake/started", json!({ "n": 1 }))])
        .on(
            "initialize",
            vec![write_raw("not json\n"), respond(json!({}))],
        )
        .on_eof(vec![notify("_fake/eof", json!({}))]);
    let mut peer = Peer::start(&script);
    assert_eq!(peer.next()["method"], "_fake/started");
    peer.request(1, "session/load", json!({}));
    peer.request(2, "initialize", json!({}));
    let (before, _) = peer.until_response(2);
    assert_eq!(
        before,
        vec![Value::String("not json".into())],
        "no answer to the ignored request"
    );
    peer.close_stdin();
    assert_eq!(peer.next()["method"], "_fake/eof");
    assert_eq!(peer.wait_exit().code(), Some(0));
}

#[test]
fn the_record_hides_issued_values_wherever_they_appear_later() {
    let bearer = "MRK7issued-token";
    let env_value = "MRK7env-secret";
    let scratch = Scratch::new();
    let record = scratch.path("record.jsonl");
    let script = Script::new()
        .record(&record)
        .on(
            "session/new",
            vec![respond(json!({ "sessionId": "s", "_meta": {
                "header": echo("/params/mcpServers/0/headers/0/value"),
                "env": echo("/params/mcpServers/1/env/0/value"),
            } }))],
        )
        .on(
            "session/prompt",
            vec![respond(json!({ "stopReason": "end_turn", "_meta": { "text": echo("/params/prompt/0/text") } }))],
        );
    let mut peer = Peer::start_in(scratch, &script);
    peer.request(
        1,
        "session/new",
        json!({ "cwd": ".", "mcpServers": [
            { "type": "http", "name": "engram", "url": "http://x", "headers": [{ "name": "Authorization", "value": format!("Bearer {bearer}") }] },
            { "name": "local", "command": "x", "args": [], "env": [{ "name": "TOKEN", "value": env_value }] },
        ] }),
    );
    let (_, opened) = peer.until_response(1);
    assert_eq!(
        opened["result"]["_meta"]["header"],
        format!("Bearer {bearer}"),
        "the fake got the values as sent"
    );
    assert_eq!(opened["result"]["_meta"]["env"], env_value);
    peer.send_raw(&format!("not json {bearer}\n"));
    let text = format!("my token is {bearer}, the env one {env_value}");
    peer.request(
        2,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [{ "type": "text", "text": text }] }),
    );
    let (_, answered) = peer.until_response(2);
    assert_eq!(
        answered["result"]["_meta"]["text"], text,
        "the prompt reached the fake as sent"
    );

    let recorded = std::fs::read_to_string(&record).unwrap();
    assert!(
        !recorded.contains(bearer) && !recorded.contains(env_value),
        "{recorded}"
    );
    let lines: Vec<Value> = recorded
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let servers = &lines[0]["msg"]["params"]["mcpServers"];
    assert_eq!(servers[0]["headers"][0]["value"], "<redacted>");
    assert_eq!(servers[0]["headers"][0]["name"], "Authorization");
    assert_eq!(servers[1]["env"][0]["value"], "<redacted>");
    assert!(lines[1]["raw_bytes"].as_u64().is_some(), "{}", lines[1]);
    assert_eq!(
        lines[2]["msg"]["params"]["prompt"][0]["text"],
        "my token is <redacted>, the env one <redacted>"
    );
}

#[test]
fn redaction_rewrites_keys_without_losing_a_field() {
    let bearer = "MRK7issued-token";
    let scratch = Scratch::new();
    let record = scratch.path("record.jsonl");
    let script = Script::new()
        .record(&record)
        .on("session/new", vec![respond(new_session_result("s"))])
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", None))],
        );
    let mut peer = Peer::start_in(scratch, &script);
    peer.request(
        1,
        "session/new",
        json!({ "cwd": ".", "mcpServers": [
            { "type": "http", "name": "engram", "url": "http://x", "headers": [{ "name": "Authorization", "value": format!("Bearer {bearer}") }] },
            { "name": "local", "command": "x", "args": [], "env": [{ "name": "A", "value": "1" }, { "name": "B", "value": "2" }] },
        ] }),
    );
    peer.until_response(1);
    let mut meta = serde_json::Map::new();
    meta.insert("1".into(), json!("a"));
    meta.insert("2".into(), json!("b"));
    meta.insert(bearer.into(), json!("c"));
    meta.insert(format!("x {bearer}"), json!("d"));
    peer.request(
        2,
        "session/prompt",
        json!({ "sessionId": "s", "prompt": [], "_meta": meta }),
    );
    peer.until_response(2);
    let recorded = std::fs::read_to_string(&record).unwrap();
    assert!(!recorded.contains(bearer), "{recorded}");
    let prompt: Value = serde_json::from_str(recorded.lines().nth(1).unwrap()).unwrap();
    let kept = prompt["msg"]["params"]["_meta"].as_object().unwrap();
    let mut keys: Vec<&str> = kept.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        ["<redacted>", "<redacted>#2", "<redacted>#3", "x <redacted>"],
        "four fields, every key holding a learned value rewritten"
    );
    let mut values: Vec<&str> = kept.values().map(|v| v.as_str().unwrap()).collect();
    values.sort_unstable();
    assert_eq!(values, ["a", "b", "c", "d"], "no value lost");
}

#[test]
fn a_reply_scripted_before_stdin_ends_still_goes_out() {
    let script = Script::new()
        .on(
            "initialize",
            vec![sleep(300), respond(json!({ "late": true }))],
        )
        .on(
            "session/prompt",
            vec![
                wait_for("session/cancel", 1),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let mut peer = Peer::start(&script);
    peer.send_together(&[
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "session/prompt", "params": { "sessionId": "s", "prompt": [] } }),
    ]);
    peer.close_stdin();
    assert_eq!(peer.next()["result"]["late"], true);
    assert_eq!(
        peer.wait_exit().code(),
        Some(0),
        "a wait stdin's end left unmet ends its rule"
    );
    assert!(peer.stdout_ends_within(GUARD));
    assert!(
        peer.seen.iter().all(|line| line["id"] != json!(2)),
        "the waiting rule did not answer: {:?}",
        peer.seen
    );
    assert!(peer.stderr_shows("the rest of the rule is skipped"));
}

#[test]
fn a_plan_child_that_fails_fails_the_spawn() {
    let script = Script::new().on(
        "session/new",
        vec![
            spawn_plan(
                "outer",
                plan(
                    0,
                    vec![program_child(
                        "missing",
                        Path::new("no-such-program-engram-fake"),
                        &[],
                    )],
                ),
                &[],
            ),
            respond(new_session_result("s")),
        ],
    );
    let mut peer = Peer::start(&script);
    peer.request(1, "session/new", json!({}));
    assert_eq!(peer.wait_exit().code(), Some(2));
    assert!(
        peer.stderr_shows("fake-acp: spawn missing:"),
        "{}",
        peer.stderr()
    );
    assert!(
        peer.stderr_shows("spawn outer: the plan child ended before its report was done"),
        "{}",
        peer.stderr()
    );
    assert!(peer.stdout_ends_within(GUARD));
    assert!(peer.seen.is_empty(), "no reply: {:?}", peer.seen);
}

#[test]
fn a_note_on_a_program_child_is_refused() {
    let script = Script::new().on(
        "session/new",
        vec![json!({ "do": "spawn", "tag": "p", "program": FAKE, "args": ["--child", "{}"], "note": ["codex.exe"] })],
    );
    let mut peer = Peer::start(&script);
    peer.request(1, "session/new", json!({}));
    assert_eq!(peer.wait_exit().code(), Some(2));
    assert!(
        peer.stderr_shows("note goes with a plan child"),
        "{}",
        peer.stderr()
    );
}

#[test]
fn a_script_with_an_unknown_key_is_refused_with_code_2() {
    let scratch = Scratch::new();
    let path = scratch.path("script.json");
    std::fs::write(&path, r#"{"rules": [{"on": "initialize", "actoins": []}]}"#).unwrap();
    let output = command(Path::new(FAKE), &path).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("bad script"),
        "{output:?}"
    );
}

#[test]
fn a_unit_test_can_locate_the_built_fake() {
    let found = locate_bin("engram-fake-acp").expect("found next to the test executable");
    assert_eq!(
        dunce::canonicalize(found).unwrap(),
        dunce::canonicalize(FAKE).unwrap()
    );
}

#[test]
fn the_script_path_can_come_from_the_environment() {
    let scratch = Scratch::new();
    let path = scratch.path("script.json");
    Script::new()
        .on("initialize", vec![respond(json!({ "from": "env" }))])
        .write_to(&path);
    let mut child = std::process::Command::new(FAKE)
        .env("ENGRAM_FAKE_ACP_SCRIPT", &path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{}}}}"#
    )
    .unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let reply: Value =
        serde_json::from_slice(output.stdout.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(reply["result"]["from"], "env");
    assert_eq!(output.status.code(), Some(0));
}
